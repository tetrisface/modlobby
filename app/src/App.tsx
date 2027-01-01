import { HashRouter, Route, useLocation, useNavigate } from '@solidjs/router'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
	For,
	Show,
	createEffect,
	createMemo,
	createSignal,
	lazy,
	on,
	onCleanup,
	onMount,
	type ParentProps,
} from 'solid-js'
import { AccountMenu } from './components/AccountMenu'
import { CardGrips } from './components/CardGrips'
import { Emojis } from './components/Emojis'
import { GameActions } from './components/GameActions'
import { Glyph, IconSprite } from './components/icons'
import { Thinking } from './components/Thinking'
import { NavParty } from './components/NavParty'
import { NavTabs } from './components/NavTabs'
import { EngineButton, GenerationAsk } from './components/EngineButton'
import { PlayerMenu } from './components/PlayerMenu'
import { TranslationMenu } from './components/Translation'
import {
	CloseGlyph,
	FullscreenGlyph,
	MinimizeGlyph,
} from './components/WindowGlyphs'
import { boot } from './ipc/boot'
import { connectChannel } from './ipc/channel'
import { milestone, reportStart } from './ipc/logging'
import { ACTIVITY_EVENTS, activityReporter } from './lib/activity'
import { spectators } from './lib/battles'
import { type Size, onceOnDisplay, pageSize } from './lib/onDisplay'
import { localStore } from './lib/resize'
import { headCount, rememberSeen } from './lib/seen'
import { serverId } from './lib/servers'
import { wrappedOffered } from './lib/wrapped/season'
import {
	clickAway,
	fieldToLeave,
	roomOnScreen,
	unclaimedEscape,
} from './lib/overlay'
import { api, describeError, errorCode } from './ipc/client'
import { raise } from './ipc/alerts'
import { LAN, lanRoom } from './lan/lan'
import { onlineRoom } from './views/room/online'
import { readiness } from './views/room/readiness'
import type { Settings } from './ipc/bindings/Settings'
import { build, setBuild } from './store/build'
import {
	battleUnread,
	chat,
	countedRooms,
	countedWhere,
	dropNotice,
	holdNotices,
	pushNotice,
	roomKey,
	unreadTotal,
} from './store/chat'
import {
	allAway,
	anyConnected,
	lobby,
	mainSession,
	myRoom,
	roomServer,
	roomSession,
	sessions,
	severalServers,
	soonestRetry,
} from './store/lobby'
import { loadNews, unreadNews } from './store/news'
import {
	loadWidgetUpdates,
	unseenUpdates,
	watchWidgetUpdates,
} from './store/widgets'
import { watchLaunch } from './store/launch'
import {
	followGeneration,
	watchPlay,
	wrappedCount,
	wrappedMark,
} from './store/wrapped'
import { declineEdgeLine, offersEdgeLine, over, setOver } from './store/overlay'
import { watchGames } from './store/running'
import { autoLogin, loginHold, noticeLoginFailure } from './store/session'
import {
	applySettings,
	nudgeScale,
	resetScale,
	serverLabel,
	settings,
	turnOnEdgeLine,
} from './store/settings'
import {
	available,
	busy as updating,
	checkUpdate,
	checking,
	downloading,
	failure,
	installUpdate,
	waiting,
	watchUpdates,
} from './store/update'
import { LanHostForm } from './lan/LanHostForm'
import { BattleList } from './views/BattleList'
import { Chat } from './views/Chat'
import { Home } from './views/Home'
import { Login } from './views/Login'
import { News } from './views/News'
import { PresetsPage } from './views/PresetsPage'
import { Replays } from './views/Replays'
import { OnlineRoom } from './views/room/OnlineRoom'
import { SkirmishRoom } from './views/room/SkirmishRoom'
import { SettingsView } from './views/Settings'
import { Widgets } from './views/Widgets'

/** The film's code and fonts are no part of the first screen. */
const Wrapped = lazy(async () => ({
	default: (await import('./views/Wrapped')).Wrapped,
}))

type SettingsEvent = { changed: Settings } | { invalid: string }

/**
 * The corner while nobody is logged in. A button, because the one thing to do
 * from here is try again: the runtime retries a dropped connection by itself,
 * but on a timer sized for a server that dropped everyone at once, and a
 * person watching the corner need not wait for it.
 */
function Reconnect() {
	const navigate = useNavigate()
	const connecting = () => anyConnected()
	/** Learned from the runtime: there is nothing to reconnect with. */
	const [needsLogin, setNeedsLogin] = createSignal(false)
	/**
	 * Seconds until the next attempt that is going to happen without a click:
	 * the runtime's own retry after a drop or a refusal, or the auto-login the
	 * throttle is holding back. `null` when nothing is coming.
	 */
	const [left, setLeft] = createSignal<number | null>(null)
	createEffect(() => {
		const at = soonest(soonestRetry(), loginHold())
		if (at === null) {
			setLeft(null)
			return
		}
		const tick = () => setLeft(Math.max(0, Math.ceil((at - Date.now()) / 1000)))
		tick()
		const timer = setInterval(tick, 1000)
		onCleanup(() => clearInterval(timer))
	})

	/** Every server that is not connected, tried again at once. */
	async function reconnect() {
		const idle = (settings()?.servers ?? [])
			.map((entry) => serverId(entry.host))
			.filter((server) => (lobby.servers[server]?.phase ?? null) === null)
		const tried = await Promise.all(
			idle.map((server) =>
				api.reconnect(server).then(
					() => null,
					(error: unknown) => ({ server, error }),
				),
			),
		)
		const failed = tried.filter((failure) => failure !== null)
		// Nothing a retry can fix anywhere: this run never logged in, logged
		// out of everything, or had its accounts turned away.
		if (
			failed.length === idle.length &&
			failed.every(({ error }) => noCredentials(error) || denied(error))
		) {
			setNeedsLogin(true)
			const turnedAway = failed.find(({ error }) => denied(error))
			navigate(
				turnedAway
					? `/login?server=${encodeURIComponent(turnedAway.server)}`
					: '/login',
			)
			return
		}
		for (const { server, error } of failed)
			if (!noCredentials(error))
				noticeLoginFailure(
					server,
					errorCode(error),
					describeError(error),
					'could not reconnect to',
				)
	}

	const label = () => {
		if (connecting()) return 'connecting'
		if (needsLogin()) return 'log in'
		const seconds = left()
		return seconds ? `retrying in ${seconds}s` : 'not logged in'
	}
	const title = () => {
		if (connecting()) return 'Connecting'
		if (left()) return 'Logging in again when the count ends. Click to try now.'
		return 'Reconnect'
	}

	return (
		<button
			type='button'
			class='reconnect'
			disabled={connecting()}
			title={title()}
			onClick={() => void reconnect()}
		>
			<Glyph id='act-reconnect' />
			{label()}
		</button>
	)
}

const noCredentials = (error: unknown) => errorCode(error) === 'noCredentials'
const denied = (error: unknown) => errorCode(error) === 'loginDenied'

/** The earlier of two moments, either of which may be missing. */
function soonest(a: number | null, b: number | null): number | null {
	if (a === null) return b
	if (b === null) return a
	return Math.min(a, b)
}

function Layout(props: ParentProps) {
	/**
	 * Everything unread but the lobby's, which its card counts. A notification
	 * is only raised while the window is in the background, so without this a
	 * message that arrives while you are reading the battle list leaves no mark
	 * at all. Muted rooms stay out of it until they name you. A friend request
	 * waits on you as surely as a message does, so each counts too.
	 */
	const muted = () => settings()?.chat.muted ?? []
	const requests = () =>
		sessions().reduce(
			(total, [, session]) => total + session.friends.requests.length,
			0,
		)
	const unread = () => unreadTotal(muted()) + requests()
	const named = () => countedRooms(muted()).some(([room]) => chat.named[room])
	/** The count on the Chat tab, in words, for its tooltip. */
	const unreadWhere = () =>
		[
			...countedWhere(muted(), serverLabel),
			...(requests() > 0
				? [`${requests()} friend request${requests() > 1 ? 's' : ''}`]
				: []),
		].join(' · ')

	/**
	 * Whether widget updates are looked for and counted (Settings →
	 * Notifications). A memo, so another setting changing does not start the
	 * looking over; unknown until the settings are in, so a reloaded page does
	 * not look before it knows.
	 */
	const widgetUpdatesOn = createMemo(
		() => settings()?.notifications.widgetUpdates === true,
	)
	/** The Widgets tab's count, which Do not disturb hides like the rest. */
	const widgetBadge = () =>
		widgetUpdatesOn() && !settings()?.notifications.doNotDisturb
			? unseenUpdates()
			: 0

	/** The room card's count: the people watching our room, if we are in one. */
	const roomSpectators = () => {
		const battle = myRoom()
		return battle ? spectators(battle, roomSession()?.users ?? {}) : 0
	}
	const seated = () => {
		const session = roomSession()
		const me = session?.me
		return (me && session?.users[me]?.battleStatus?.player) || false
	}

	/**
	 * A room waiting on us alone rings, once, as it starts to. Here rather
	 * than in the room, which is not drawn while another tab is open -- and a
	 * ring is how a host says the same thing, so it goes by the ring setting.
	 */
	// A memo, so the effect below hears a change of answer and not every
	// roster update behind it.
	const waitedOn = createMemo(() => {
		const room = roomServer() === LAN ? lanRoom() : onlineRoom()
		// A ready already on its way is an answer the room will have shortly.
		return readiness(room) === 'waiting' && room.my()?.readyOnItsWay !== true
	})
	createEffect(
		on(
			waitedOn,
			(waiting) => {
				if (waiting)
					void raise(
						'ring',
						'Everyone else is ready; the room is waiting on you',
					)
			},
			{ defer: true },
		),
	)

	/**
	 * The window controls in the nav's corner.
	 *
	 * They earn their place because the OS title bar is not a given here — a
	 * transparent window on Windows can lose its frame, and fullscreen has no
	 * chrome at all — and a window that cannot be un-fullscreened or closed from
	 * inside itself is a trap.
	 */
	const [fullscreen, setFullscreen] = createSignal(false)
	onMount(
		() =>
			void api
				.isFullscreen()
				.then(setFullscreen)
				.catch(() => {}),
	)

	/**
	 * Which version this is, in the corner where the brand is. Clicking it looks
	 * for a newer one; found, a button beside it offers the restart into it.
	 */
	onMount(() => {
		// Handed over with the page on an ordinary start (`main.tsx`).
		if (build() === null)
			void api
				.appVersion()
				.then(setBuild)
				.catch(() => {})
		onCleanup(watchUpdates())
		onCleanup(watchLaunch())
		onCleanup(watchPlay(() => route.pathname === '/skirmish'))
	})
	/** Why the last look failed, said in the tooltip for a while, not forever. */
	const [failedFor, setFailedFor] = createSignal<string | null>(null)
	createEffect(() => {
		const reason = failure()
		setFailedFor(reason)
		if (reason === null) return
		const timer = setTimeout(() => setFailedFor(null), 60_000)
		onCleanup(() => clearTimeout(timer))
	})
	const versionTitle = () => {
		if (checking()) return 'Looking for a newer version…'
		const reason = failedFor()
		if (reason) return `Could not look for an update: ${reason}`
		return 'The version running. Click to look for a newer one.'
	}
	/** Found, fetching or fetched: while any of them, the button is there. */
	const hasUpdate = () =>
		available() !== null || downloading() !== null || waiting() !== null
	const updateTitle = () => {
		const next = waiting()
		if (next !== null) return `Version ${next} is downloaded. Restart into it.`
		const percent = downloading()
		if (percent !== null) return `Downloading the update — ${percent}%`
		return `Version ${available()} is out. Fetch it and restart into it.`
	}

	/** What the servers say about us, which is what everyone else can see. */
	const away = allAway

	/** Which page is up: a room page carries the game buttons itself. */
	const route = useLocation()
	const navigate = useNavigate()
	createEffect(
		() => void api.noteView(route.pathname + route.search).catch(() => {}),
	)

	/**
	 * Some displays go black on every switch away from a game that covers them
	 * exactly, which shows here as a slow switch to the lobby. The offer takes
	 * you to the setting and turns it on.
	 */
	function switched(ms: number) {
		if (!offersEdgeLine(ms)) return
		pushNotice(
			'info',
			`Switching to the lobby took ${(ms / 1000).toFixed(1)} s. If your screen goes black when you switch, the edge line can stop that from your next game.`,
			null,
			{
				label: 'Turn on the edge line',
				run: async () => {
					navigate('/settings?setting=edgeLine')
					await turnOnEdgeLine()
				},
				later: declineEdgeLine,
			},
		)
	}

	/**
	 * Over a game the page dresses as a modal: a centred card on a see-through
	 * scrim, and every way out a modal has — Esc, or a click on the scrim —
	 * hands the game back. `over` lives in `store/overlay`; it is seeded here
	 * by asking, because a webview that reloads mid-overlay was not there for
	 * the event.
	 */
	onMount(() => {
		let stopWaiting = () => {}
		const answerOnceSeen = (size: Size) => {
			stopWaiting()
			stopWaiting = onceOnDisplay(
				size,
				() => void api.overlayPainted().catch(() => {}),
			)
		}
		void api.overlayActive().then((active) => {
			setOver(active)
			// The page before this one may have been asked and never answered.
			if (active) answerOnceSeen(pageSize())
		})
		const pending = listen<boolean>('overlay', (event) =>
			setOver(event.payload),
		)
		onCleanup(() => void pending.then((unlisten) => unlisten()))
		/**
		 * Raised over a game the window is shown transparent, so that its first
		 * frames -- whatever the webview last had, at the old size -- are never
		 * seen. Told the size it now has, the page answers once the display
		 * shows it at that size, in the overlay dress.
		 */
		const veiled = listen<Size>('overlay-veiled', (event) => {
			const asked = performance.now()
			answerOnceSeen(event.payload)
			requestAnimationFrame(() =>
				requestAnimationFrame(() => switched(performance.now() - asked)),
			)
		})
		onCleanup(() => {
			stopWaiting()
			void veiled.then((unlisten) => unlisten())
		})

		const keys = (event: KeyboardEvent) => {
			const field = fieldToLeave(event)
			if (field) field.blur()
			else if (over() && unclaimedEscape(event)) void api.overlayToggle()
		}
		const away = clickAway(() => {
			if (over()) void api.overlayToggle()
		})
		/**
		 * Ctrl+wheel sizes the interface, Ctrl+0 puts it back -- Cmd on a Mac.
		 *
		 * Not passive: the whole point is to take the gesture off the browser,
		 * which would otherwise zoom the webview itself and leave the two
		 * fighting over the same wheel.
		 */
		const zoom = (event: WheelEvent) => {
			if (!event.ctrlKey && !event.metaKey) return
			event.preventDefault()
			if (event.deltaY !== 0) nudgeScale(event.deltaY < 0 ? 1 : -1)
		}
		const reset = (event: KeyboardEvent) => {
			if ((event.ctrlKey || event.metaKey) && event.key === '0') {
				event.preventDefault()
				resetScale()
			}
		}
		window.addEventListener('keydown', keys)
		window.addEventListener('keydown', reset)
		window.addEventListener('mousedown', away.press)
		window.addEventListener('mouseup', away.release)
		window.addEventListener('wheel', zoom, { passive: false })
		// The idle disconnect counts from the last of these. Passive: none of
		// them is prevented, and a scroll must not wait on IPC.
		const touch = activityReporter(() => void api.activity().catch(() => {}))
		for (const event of ACTIVITY_EVENTS)
			window.addEventListener(event, touch, { passive: true })
		onCleanup(() => {
			window.removeEventListener('keydown', keys)
			window.removeEventListener('keydown', reset)
			window.removeEventListener('mousedown', away.press)
			window.removeEventListener('mouseup', away.release)
			window.removeEventListener('wheel', zoom)
			for (const event of ACTIVITY_EVENTS)
				window.removeEventListener(event, touch)
		})
	})
	createEffect(() =>
		document.documentElement.classList.toggle('overlay', over()),
	)

	/**
	 * Channels are rejoined once a session.
	 *
	 * The server forgets your channels the moment you disconnect, so a client
	 * that does not remember them leaves you rejoining `#main` by hand on every
	 * launch. The list is read from the file here rather than from the settings
	 * signal: this runs the instant the lobby is ready, and a signal that has
	 * not arrived yet looks exactly like a user with no channels.
	 *
	 * What gets written back is driven by joining and leaving, never by a diff
	 * of what happens to be open — that would save an empty list in the moment
	 * between asking to join and being let in, which is precisely when this
	 * effect fires.
	 */
	const restored = new Set<string>()

	createEffect(() => {
		for (const [server, session] of sessions()) {
			// A session that ends takes its channel membership with it. Without
			// this reset, logging out and back in within one run leaves you in
			// none of your channels, because the restore had already happened.
			if (session.phase === null) restored.delete(server)
			if (session.phase !== 'ready' || restored.has(server)) continue
			restored.add(server)
			void restoreChannels(server)
		}
	})

	// Here rather than in the battle list, which only its own tab draws.
	watchGames()

	// Each ready server's head count, kept for its card while not logged in.
	createEffect(() => {
		for (const [server, session] of sessions())
			if (session.phase === 'ready')
				rememberSeen(localStore(), server, {
					...headCount(session),
					at: Math.floor(Date.now() / 1000),
				})
	})

	async function restoreChannels(server: string) {
		try {
			const saved = await api.getSettings()
			const entry = saved.servers.find((held) => serverId(held.host) === server)
			for (const name of entry?.channels ?? []) {
				if (!(roomKey(server, name) in chat.channels))
					await api.joinChannel(server, name, null)
			}
		} catch (error) {
			pushNotice('warning', describeError(error))
		}
	}

	// A download an earlier run kept has been installed or let go by now:
	// `AfterUpdate`, around the app, draws none of this until it has.
	onMount(async () => {
		milestone('shell mounted')
		try {
			// On an ordinary start the settings came with the page and are in
			// place already (`main.tsx`); a reloaded page asks for them.
			const start = boot()
			if (!start) {
				applySettings(await api.getSettings())
				// Ahead of the lobby, where arriving takes a seat.
				await followGeneration()
			}
			// A settings file this build could not parse was kept and started
			// past; the user hears it once, here.
			const recovered = start ? start.recovered : await api.settingsRecovered()
			if (recovered) pushNotice('warning', recovered)
			await connectChannel()
			milestone('channel connected')
			reportStart()
			void autoLogin()
			// The count belongs to the nav, which is here whether or not the News
			// tab ever is, so the feed is asked for from the shell. Rust answers
			// from its own cache for the hour it trusts one, so most launches make
			// no request at all, and nothing is scheduled.
			void loadNews()
		} catch (error) {
			pushNotice('error', describeError(error))
		}
	})
	// The Widgets tab counts updates to what is installed, so the shell asks
	// too, while the setting says so. The ledger is local; the document is
	// fetched only when something is installed. Then hourly, so a lobby left
	// open across the weekly rebuild still counts the updates it brought: a
	// few bytes an hour, see `recheckWidgetUsage`. Off stops both.
	createEffect(() => {
		if (!widgetUpdatesOn()) return
		void loadWidgetUpdates()
		onCleanup(watchWidgetUpdates())
	})
	onMount(() => {
		// `listen` resolves after a round trip. Registering the cleanup on the
		// promise keeps it inside this component's owner — awaiting first would
		// leave the owner behind and the listener would never be removed.
		const pending = listen<SettingsEvent>('settings', (event) => {
			if ('changed' in event.payload) {
				applySettings(event.payload.changed)
				pushNotice('info', 'settings reloaded')
			} else {
				pushNotice(
					'warning',
					`settings file not applied: ${event.payload.invalid}`,
				)
			}
		})
		onCleanup(() => void pending.then((unlisten) => unlisten()))
	})

	return (
		<div class='shell'>
			<IconSprite />
			<Show when={over()}>
				<CardGrips />
			</Show>
			{/* The nav doubles as the title bar, because the transparent window
          has none: empty nav space drags the window, double-click maximizes.
          Not in fullscreen, which is not a thing to drag around, nor over a
          game: the window is the scrim there, and the nav sizes the card in
          it instead (`CardGrips`). */}
			<nav
				class='nav'
				data-tauri-drag-region={!fullscreen() && !over() ? true : undefined}
			>
				<span class='brand'>
					modlobby
					<span class='stage' title='Alpha — Expect rough edges.'>
						alpha
					</span>
				</span>
				{/* The pages, folding into a menu as the window narrows. The row
            takes whatever is between the brand and the account, so the room
            card's coming and going moves nothing else. The way in is among
            them while there is no session: the corner's reconnect button
            resumes one that dropped; that link is for not having one. The
            room is gated on the phase like the lobby views are: a reconnect
            keeps myBattle. */}
				<NavTabs
					room={roomSession()?.phase === 'ready' ? myRoom() : undefined}
					spectators={roomSpectators()}
					roomUnread={battleUnread(muted())}
					roomVote={roomSession()?.myBattle?.vote ?? null}
					seated={seated()}
					loggedOut={!anyConnected()}
					unread={unread()}
					named={named()}
					unreadWhere={unreadWhere()}
					news={unreadNews()}
					widgets={widgetBadge()}
					generated={wrappedCount()}
					mark={wrappedMark()}
					wrapped={wrappedOffered()}
					drag={!fullscreen() && !over()}
				/>
				{/* Small and out of the way, level with the account: the
            version is worth a glance, not a place in the row. An update
            puts its button beside it; the version itself never changes. */}
				<span class='version-slot'>
					<Show when={build()}>
						{(found) => (
							<>
								<Show when={hasUpdate()}>
									<EngineButton
										type='button'
										class='primary'
										verb='update'
										title={updateTitle()}
										disabled={downloading() !== null}
										onClick={installUpdate}
									>
										{/* Says what the click costs: fetched already, it only
                        restarts; otherwise it fetches first. */}
										{waiting() ? 'Restart to Update' : 'Update and Restart'}
										<Show when={downloading() !== null}>
											{' '}
											· {downloading()}%
										</Show>
									</EngineButton>
								</Show>
								<button
									type='button'
									class='version'
									classList={{ steady: downloading() !== null }}
									title={versionTitle()}
									disabled={updating()}
									onClick={() => void checkUpdate()}
								>
									{found().version}
									<Show when={checking()}>
										<Thinking title='Looking for a newer version' />
									</Show>
								</button>
							</>
						)}
					</Show>
				</span>
				<Show when={mainSession()?.me} fallback={<Reconnect />}>
					<NavParty />
					<AccountMenu name={mainSession()?.me ?? ''} />
					{/* The server keeps this bit, so what it says is what everyone else
              sees — no local guess to drift out of step with it. */}
					<button
						class='chip-choice'
						classList={{ on: away() }}
						title={
							(away()
								? 'Everyone sees you as away'
								: 'Tell everyone you have stepped out') +
							(severalServers() ? ', on every server' : '')
						}
						onClick={() => void api.setAway(!away())}
					>
						Away
					</button>
					<button
						title={
							severalServers()
								? 'Log out of every server. Your name has each one on its own.'
								: 'Log out'
						}
						onClick={() => api.logout(null)}
					>
						Log out
					</button>
				</Show>
				{/* Not over a game. The page is a modal there, and its ways out are
            Back to game and the guarded Quit; a close in this corner would
            end the lobby under a game that still depends on it, and it sits
            exactly where a hand expects "back to game". */}
				<Show when={!over()}>
					<div class='win-controls'>
						<button
							class='win-btn'
							title='Minimize'
							aria-label='Minimize'
							onClick={() =>
								void getCurrentWindow()
									.minimize()
									.catch((error) => pushNotice('warning', describeError(error)))
							}
						>
							<MinimizeGlyph />
						</button>
						<button
							class='win-btn'
							title={fullscreen() ? 'Windowed' : 'Full screen'}
							aria-label={fullscreen() ? 'Windowed' : 'Full screen'}
							onClick={() =>
								void api
									.toggleFullscreen()
									.then(setFullscreen)
									.catch((error) => pushNotice('warning', describeError(error)))
							}
						>
							<FullscreenGlyph full={fullscreen()} />
						</button>
						<button
							class='win-btn close'
							title='Close modlobby (a running game keeps going)'
							aria-label='Close modlobby'
							onClick={() => void api.shutdown()}
						>
							<CloseGlyph />
						</button>
					</div>
				</Show>
			</nav>
			<main class='main'>{props.children}</main>
			<Notices />
			<PlayerMenu />
			<GenerationAsk />
			<TranslationMenu />
			{/* The ways out, for the pages that have no room card: the card draws
          these itself, in its own column, so they are never in two corners
          at once. In the order you are likely to want them: carry on in the
          lobby (already true, so no button), stop playing, or go back. */}
			<Show when={over() && !roomOnScreen(route.pathname)}>
				<div class='overlay-chrome'>
					<GameActions />
					<button
						class='primary'
						title='Or press Escape'
						onClick={() => void api.overlayToggle()}
					>
						Back to game
					</button>
				</div>
			</Show>
		</div>
	)
}

function Notices() {
	const navigate = useNavigate()
	return (
		// Held while the pointer is in here, so that reading one does not race
		// its own timer -- which is the whole complaint about a corner like this.
		<div
			class='notices'
			onPointerEnter={() => holdNotices(true)}
			onPointerLeave={() => holdNotices(false)}
		>
			<For each={chat.notices.slice(-3)}>
				{(notice) => (
					<div class={`notice ${notice.level}`}>
						<span class='notice-text'>
							{/* Which server said it, once there is more than one to have. */}
							<Show when={severalServers() && notice.server}>
								{(server) => <b>{serverLabel(server())}: </b>}
							</Show>
							<Emojis text={notice.text} />
							<Show when={notice.action}>
								{(action) => (
									<span class='notice-actions'>
										<button
											type='button'
											onClick={() => {
												dropNotice(notice.seq)
												action().run()
											}}
										>
											{action().label}
										</button>
										<button
											type='button'
											class='link'
											onClick={() => {
												dropNotice(notice.seq)
												action().later?.()
											}}
										>
											Not now
										</button>
									</span>
								)}
							</Show>
						</span>
						{/* The way out of the corner: which of these appear, and where. */}
						<button
							class='notice-settings'
							title='Which notifications appear, and where'
							aria-label='Notification settings'
							onClick={() => navigate('/settings?section=notifications')}
						>
							<Glyph id='act-gear' />
						</button>
					</div>
				)}
			</For>
		</div>
	)
}
export function App() {
	return (
		<HashRouter root={Layout}>
			<Route path='/' component={Home} />
			<Route path='/login' component={Login} />
			<Route path='/battles' component={BattleList} />
			<Route path='/lan/host' component={LanHostForm} />
			<Route path='/chat' component={Chat} />
			<Route path='/news' component={News} />
			<Route path='/widgets' component={Widgets} />
			<Route path='/replays' component={Replays} />
			<Route path='/wrapped' component={Wrapped} />
			<Route path='/presets' component={PresetsPage} />
			<Route path='/skirmish' component={SkirmishRoom} />
			<Route path='/room' component={OnlineRoom} />
			{/* The tweak editor lives inside the room's setup pane, which is where
          the slots it edits are listed. It was reachable here as well, drawing
          the same component with none of that around it. */}
			<Route path='/room/tweaks' component={OnlineRoom} />
			<Route path='/settings' component={SettingsView} />
			{/* An update's restart may name a view this version does not have. */}
			<Route path='*' component={Home} />
		</HashRouter>
	)
}
