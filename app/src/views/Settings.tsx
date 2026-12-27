import { useSearchParams } from '@solidjs/router'
import {
	For,
	Show,
	createEffect,
	createSignal,
	onCleanup,
	type ParentProps,
	untrack,
} from 'solid-js'
import { createStore, reconcile, unwrap } from 'solid-js/store'
import { AboutRows } from '../components/AboutRows'
import { padCard } from '../components/CardGrips'
import { PlayerFiles } from '../components/PlayerFiles'
import { SearchBox } from '../components/SearchBox'
import { Segmented } from '../components/Segmented'
import { Select } from '../components/Select'
import { Heading, Query, Row } from '../components/SettingRow'
import type { Alert } from '../ipc/bindings/Alert'
import type { Settings } from '../ipc/bindings/Settings'
import { api, describeError } from '../ipc/client'
import { pushNotice } from '../store/chat'
import { PADDING } from '../lib/card'
import { REPO, SUPPORT } from '../lib/links'
import { createOverview } from '../lib/overview'
import { languageName } from '../lib/translate/detect'
import { fingerprint, rebase } from '../lib/rebase'
import { bounds } from '../lib/scale'
import { IS_WINDOWS, MOD, shortcut } from '../lib/platform'
import {
	applySettings,
	resetScale,
	setScale,
	settings,
	uiScale,
} from '../store/settings'
import { sources, targets } from '../store/translation'
import { busy as updating, checkUpdate, checking } from '../store/update'
import { GameOverrideRows } from './Games'
import { ModdedGamesRows } from './ModdedGames'
import { ModsTrustRows } from './ModsTrust'
import { ServerRows } from './Servers'

/** Long enough that typing a hostname is one write rather than twelve. */
const SAVE_AFTER = 600

/** Where an alert is raised, if anywhere. */
const ALERT_WHERE = [
	{ value: 'off', label: 'Off' },
	{ value: 'lobby', label: 'In lobby' },
	{ value: 'desktop', label: 'Desktop' },
] as const

/** Whether `where` lights `place`'s segment; Off only when neither is. */
const lights = (where: Alert, place: Alert) =>
	where === place || (where === 'both' && place !== 'off')

/** `where` after a press on `place`: Off clears both, the others flip alone. */
function pressed(where: Alert, place: Alert): Alert {
	if (place === 'off') return 'off'
	const lobby = lights(where, 'lobby') !== (place === 'lobby')
	const desktop = lights(where, 'desktop') !== (place === 'desktop')
	if (lobby && desktop) return 'both'
	if (lobby) return 'lobby'
	return desktop ? 'desktop' : 'off'
}

const JOIN_AS = [
	{ value: 'remember', label: 'Remember last' },
	{ value: 'spectator', label: 'Always spectator' },
	{ value: 'player', label: 'Always player' },
] as const

/**
 * Every section, in the order the page shows them, by the name its heading,
 * the overview and a `?section=` link know it by; the overview is drawn
 * in this order, so it has to match the page's.
 */
const SECTIONS = {
	account: 'Account',
	notifications: 'Notifications',
	room: 'Room',
	interface: 'Interface',
	overlay: 'Overlay',
	updates: 'Updates',
	servers: 'Servers',
	games: 'Games',
	mods: 'Mods',
	modded: 'Other games and mods',
	connection: 'Connection',
	files: 'Files and logs',
	chat: 'Chat',
	about: 'About',
} as const

type SectionId = keyof typeof SECTIONS

const SECTION_IDS = Object.keys(SECTIONS) as SectionId[]

/** A section's element id, which is also what `?section=` names. */
const anchor = (id: SectionId) => `settings-${id}`

/**
 * How far below the top of the page a section's heading has to have scrolled
 * for the overview to call that section the one being read.
 */
const READ_LINE = 48

/** How long a setting a link names stays lit: the `set-lit` blinks, in ms. */
const LIT_FOR = 2400

/**
 * A number field's value, or `null` while it is not one yet.
 *
 * `Number('')` is `0`, and with a save button that only ever showed as a
 * momentary zero on screen. Saving on its own, it would be written to the file
 * the instant you cleared the field to type a new port.
 */
function counted(text: string): number | null {
	const value = Number(text)
	return text.trim() === '' || !Number.isFinite(value) || value <= 0
		? null
		: value
}

/** Like `counted`, for a field where zero is a choice rather than a blank. */
function wholeNumber(text: string): number | null {
	const value = Number(text)
	return text.trim() === '' || !Number.isInteger(value) || value < 0
		? null
		: value
}

/**
 * One titled part of the page: its heading out on the left over a rule
 * across the page, and its rows set in beneath. No box: the rule is what
 * parts one section from the next, and the heading is what the eye runs
 * down the page by.
 */
function Section(props: ParentProps<{ id: SectionId }>) {
	return (
		<Heading.Provider value={SECTIONS[props.id]}>
			<section id={anchor(props.id)} class='set-section'>
				<h2>{SECTIONS[props.id]}</h2>
				<div class='set-rows'>{props.children}</div>
			</section>
		</Heading.Provider>
	)
}

/** Languages by name, each a chip that a click takes out of its list. */
function LanguageChips(props: {
	codes: string[]
	title: (name: string) => string
	onRemove: (code: string) => void
}) {
	return (
		<For each={props.codes}>
			{(code) => (
				<button
					type='button'
					class='chip-choice on'
					title={props.title(languageName(code))}
					onClick={() => props.onRemove(code)}
				>
					{languageName(code)} ✕
				</button>
			)}
		</For>
	)
}

export function SettingsView() {
	const [draft, setDraft] = createStore<Settings>(
		structuredClone(unwrap(settings())) ?? blankSettings(),
	)
	const [state, setState] = createSignal<'clean' | 'saving' | 'saved'>('clean')
	const [params] = useSearchParams()
	const [query, setQuery] = createSignal('')
	const searching = () => query().trim() !== ''
	let page: HTMLFormElement | undefined
	/**
	 * The notification rows while Do not disturb is on: shown as off, since
	 * nothing they say happens, yet still set as they were and still theirs to
	 * change for when it is switched back.
	 */
	const silenced = () =>
		draft.notifications.doNotDisturb ? 'silenced' : undefined

	/** The overview's mark; the page opens on the first section. */
	const overview = createOverview({
		page: () => page,
		ids: () => SECTION_IDS,
		start: (id) => page?.querySelector<HTMLElement>(`#${anchor(id)}`),
		sectionOf: (target) => {
			const id = target.closest('.set-section')?.id.replace(/^settings-/, '')
			return id !== undefined && id in SECTIONS ? (id as SectionId) : null
		},
		line: READ_LINE,
	})

	/** Drawn as it is typed, so a lobby over a game shows what it will be. */
	function pad(side: 'paddingX' | 'paddingY', text: string) {
		const pixels = wholeNumber(text)
		if (pixels === null) return
		setDraft('overlay', side, pixels)
		padCard(draft.overlay.paddingX, draft.overlay.paddingY)
	}

	/** How far the slider goes here: a bigger screen earns a bigger range. */
	const limits = () => bounds(window.screen.width, window.screen.height)

	/**
	 * The corner notices link straight to a section, so a link has to be able
	 * to say which one it means.
	 */
	createEffect(() => {
		const wanted = Array.isArray(params.section)
			? params.section[0]
			: params.section
		if (wanted && wanted in SECTIONS)
			overview.jump(wanted as SectionId, 'instant')
	})

	/**
	 * A link can name one setting too, by its row's `setting`: the page goes
	 * to it, gives it the focus and lights it for a moment.
	 */
	createEffect(() => {
		const wanted = Array.isArray(params.setting)
			? params.setting[0]
			: params.setting
		if (!wanted || !/^\w+$/.test(wanted)) return
		const row = page?.querySelector<HTMLElement>(`[data-setting='${wanted}']`)
		if (!row) return
		row.scrollIntoView({ block: 'center' })
		row
			.querySelector<HTMLElement>('input, select, button')
			?.focus({ preventScroll: true })
		row.classList.add('lit')
		setTimeout(() => row.classList.remove('lit'), LIT_FOR)
	})

	/**
	 * The look on demand, shared with the corner of the nav. Said here as well,
	 * since a button that does nothing visible looks broken.
	 */
	async function checkNow() {
		await checkUpdate()
		pushNotice(
			'info',
			'Looked. If there is a newer version, the nav offers it.',
		)
	}

	/** What is in the file, as far as we know. */
	let saved = fingerprint(unwrap(settings()) ?? blankSettings())
	/** What the draft's edits are edits of. */
	let base = structuredClone(unwrap(draft))
	let pending: ReturnType<typeof setTimeout> | undefined

	createEffect(() => {
		const current = settings()
		if (!current) return
		// An edit made in the file, another part of the app writing -- the wheel
		// sizing the interface -- or our own write coming back. Either way this
		// is now what the file says, and edits still waiting to be saved go on
		// top of it rather than being lost.
		const theirs = structuredClone(unwrap(current))
		saved = fingerprint(theirs)
		const mine = untrack(() => structuredClone(unwrap(draft)))
		const next = rebase(base, theirs, mine)
		base = theirs
		// Reconciled, not replaced: our own save comes back through here while
		// its field is still being typed in, and a server card made anew for a
		// list that only looks new takes the focus and the half-typed ports away.
		setDraft(reconcile(next))
	})

	// Reading the whole draft is what subscribes this to every field in it.
	createEffect(() => {
		const now = fingerprint(draft)
		if (now === saved) return
		clearTimeout(pending)
		pending = setTimeout(() => void save(), SAVE_AFTER)
	})

	onCleanup(() => clearTimeout(pending))

	/**
	 * Writes what is waiting to be written, now. For what cannot act on a
	 * draft: logging in to a server added a moment ago asks Rust about a
	 * server the file does not have yet.
	 */
	async function settle() {
		clearTimeout(pending)
		if (fingerprint(draft) !== saved) await save()
	}

	async function save() {
		setState('saving')
		const sent = structuredClone(unwrap(draft))
		try {
			const written = await api.updateSettings(sent)
			// The answer is to what was sent: whatever the app made of it is
			// taken, and only what was typed since stays waiting to be saved.
			base = sent
			saved = fingerprint(written)
			applySettings(written)
			setState('saved')
		} catch (error) {
			// The draft keeps the rejected value so it can be corrected rather than
			// silently reverted; the file still holds the last good one. A warning:
			// a value typed wrong is not the app's bug.
			setState('clean')
			pushNotice('warning', describeError(error))
		}
	}

	return (
		<form
			ref={page}
			class='settings'
			onSubmit={(event) => event.preventDefault()}
			onScroll={overview.spy}
			onScrollEnd={overview.settle}
			onWheel={overview.settle}
		>
			{/* The whole page at a glance, out in the margin: every section, the
          one being read marked, and so how far there is still to go. While
          searching, the page itself is the list of what matched. */}
			<Show when={!searching()}>
				<nav class='settings-overview' aria-label='Settings sections'>
					<For each={SECTION_IDS}>
						{(id) => (
							<button
								type='button'
								classList={{ on: overview.marked() === id }}
								aria-current={overview.marked() === id ? 'location' : undefined}
								onClick={() => overview.jump(id, 'smooth')}
							>
								{SECTIONS[id]}
							</button>
						)}
					</For>
				</nav>
			</Show>
			<Query.Provider value={query}>
				<div
					class='settings-body'
					onMouseOver={overview.point}
					onMouseLeave={overview.leave}
				>
					<header class='settings-head'>
						<div>
							<h1>
								Settings
								<Show when={state() !== 'clean'}>
									<span class='saved-mark'>
										{state() === 'saving' ? 'saving…' : 'saved'}
									</span>
								</Show>
							</h1>
							<p class='muted'>
								Stored as JSONC you can edit by hand; the app reloads it live
								and keeps your comments.{' '}
								<button type='button' onClick={() => api.openSettingsFile()}>
									Open settings file
								</button>
							</p>
						</div>
						<SearchBox
							placeholder='Search settings'
							value={query()}
							onInput={setQuery}
						/>
					</header>
					<p class='muted settings-none'>Nothing here matches that.</p>

					<Section id='account'>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.account.rememberPassword}
									onChange={(e) => {
										setDraft(
											'account',
											'rememberPassword',
											e.currentTarget.checked,
										)
										if (!e.currentTarget.checked)
											setDraft('account', 'autoLogin', false)
									}}
								/>
								Remember passwords (OS keyring)
							</label>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.account.autoLogin}
									disabled={!draft.account.rememberPassword}
									onChange={(e) =>
										setDraft('account', 'autoLogin', e.currentTarget.checked)
									}
								/>
								Log in automatically on startup
							</label>
							<p class='muted'>
								For every server at once: each keeps its own account and
								password, and these decide whether any of them are kept and used
								at startup. A server's own <b>Auto login</b>, under Servers,
								logs it in at startup or not whatever this says; set the same as
								this, it follows this again once this changes. A password never
								goes in the settings file. Forgettable on the server's setting.
							</p>
						</Row>
					</Section>

					<Section id='notifications'>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.notifications.doNotDisturb}
									onChange={(e) =>
										setDraft(
											'notifications',
											'doNotDisturb',
											e.currentTarget.checked,
										)
									}
								/>
								Do not disturb
							</label>
							<p class='muted'>
								Silences every row below without changing any of them, for when
								the lobby is open beside something that matters more. The corner
								still shows what modlobby itself has to say — an error, a
								download — since that is an answer to something you did.
							</p>
						</Row>
						<Row class={silenced()}>
							<p class='muted'>
								<b>In lobby</b> puts a line in the corner of this window.{' '}
								<b>Desktop</b> raises a notification from your operating system
								and flashes modlobby in the taskbar, while it is in the
								background — and nothing at all while you are looking at it,
								since you are already here. With both on, it is the corner while
								you look and the desktop while you do not. The two never both
								happen.
							</p>
						</Row>
						<For
							each={
								[
									[
										'privateMessage',
										'A direct message',
										'Someone sends you a private message. Your own messages never count.',
									],
									[
										'mention',
										'Someone says my name',
										'Your name appears in a channel or in your battle room, as a word rather than inside a longer one.',
									],
									[
										'ring',
										'Someone rings me',
										'Someone in your room rings you, which is how a host says the game is waiting on you.',
									],
									[
										'friendOnline',
										'A friend comes online',
										'Someone on your friends list logs in. Never raised for the crowd that arrives when you log in yourself.',
									],
									[
										'friendRequest',
										'Someone asks to be friends',
										'Someone sends you a friend request, or one is waiting when you log in. Said once per request each time modlobby starts.',
									],
									[
										'party',
										'Party invitations and news',
										'Someone invites you to a party, someone joins yours, or yours goes to a lobby you are not in.',
									],
									[
										'vote',
										'A vote opens in my room',
										'A vote is called in the room you are in — a map change, a balance, a start.',
									],
									[
										'gameStarting',
										"My room's game starts",
										'The host of your room goes in-game, which is the moment you can connect to it.',
									],
									[
										'gameEnded',
										"My room's game finishes",
										'The host comes back out of the game, which is when the room starts filling for the next one.',
									],
								] as const
							}
						>
							{([key, label, hint]) => (
								<Row class={silenced()}>
									<div class='choice-row'>
										<span>{label}</span>
										<Segmented
											label={label}
											value={draft.notifications[key]}
											options={ALERT_WHERE}
											on={(place) => lights(draft.notifications[key], place)}
											onChange={(place) =>
												setDraft('notifications', key, (where) =>
													pressed(where, place),
												)
											}
										/>
									</div>
									<p class='muted'>{hint}</p>
								</Row>
							)}
						</For>
						<Row class={silenced()}>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.notifications.widgetUpdates}
									onChange={(e) =>
										setDraft(
											'notifications',
											'widgetUpdates',
											e.currentTarget.checked,
										)
									}
								/>
								Count widget updates
							</label>
							<p class='muted'>
								A number on the Widgets tab when a widget you installed has an
								update, until you open the page. Nothing is installed by it.
								Off, the lobby does not look for updates at all; the page still
								shows them when you open it.
							</p>
						</Row>
					</Section>

					<Section id='room'>
						<Row>
							<div class='choice-row'>
								<span>Join rooms as</span>
								<Segmented
									label='Join rooms as'
									value={draft.play.joinAs}
									options={JOIN_AS}
									onChange={(how) => setDraft('play', 'joinAs', how)}
								/>
							</div>
							<p class='muted'>
								Clicking a room in the list joins it, and this is what that
								means. Remember last does what you did in the room before this
								one — take a seat and it plays, spectate and it watches.
							</p>
						</Row>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.play.autoDownload}
									onChange={(e) =>
										setDraft('play', 'autoDownload', e.currentTarget.checked)
									}
								/>
								Download what a room needs automatically
							</label>
							<p class='muted'>
								Engine, game and map, as soon as you join a room that lacks
								them; mods only once you have allowed them in the Mods tab. Off
								leaves a button in the room for each, for a metered connection
								or a disk being kept small.
							</p>
						</Row>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.play.autoLaunch}
									onChange={(e) =>
										setDraft('play', 'autoLaunch', e.currentTarget.checked)
									}
								/>
								Start the game automatically
							</label>
							<p class='muted'>
								When your room's game starts, the engine starts with it — while
								spectating too, which is otherwise the case that means watching
								the room and pressing a button. Never without the content on
								disk.
							</p>
						</Row>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.play.pveStats}
									onChange={(e) =>
										setDraft('play', 'pveStats', e.currentTarget.checked)
									}
								/>
								Show what a PvE room scores (pve.bar)
							</label>
							<p class='muted'>
								Asks the pve.bar stats service — the one the in-game widget uses
								— for a challenge score and win chance, and lists the room among
								the games being played. Sends the map, the settings and the team
								size; never a name or an account. Off hides the panel and sends
								nothing.
							</p>
						</Row>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.play.showLeaversPve}
									onChange={(e) =>
										setDraft('play', 'showLeaversPve', e.currentTarget.checked)
									}
								/>
								Show players who left a running game, in PvE rooms
							</label>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.play.showLeaversPvp}
									onChange={(e) =>
										setDraft('play', 'showLeaversPvp', e.currentTarget.checked)
									}
								/>
								…and in every other room
							</label>
							<p class='muted'>
								A player gone from a game you walk into is drawn faded on their
								team, and their menu offers to take the seat with joinas. That
								only goes through in a room with AIs, which is why other rooms
								start off.
							</p>
						</Row>
					</Section>

					<Section id='interface'>
						<Row>
							<label class='row'>
								Size
								<input
									type='range'
									min={limits().min}
									max={limits().max}
									step={5}
									value={uiScale()}
									onInput={(e) => setScale(Number(e.currentTarget.value))}
								/>
								<output>{uiScale()}%</output>
							</label>
							<p class='muted'>
								Holding {MOD} and turning the mouse wheel does this anywhere in
								the window, and {shortcut('0')} puts it back. Each screen is
								remembered on its own, so plugging in a monitor does not resize
								the laptop.
							</p>
							<button type='button' onClick={() => resetScale()}>
								Reset
							</button>
						</Row>
					</Section>

					<Section id='overlay'>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.overlay.enabled}
									onChange={(e) =>
										setDraft('overlay', 'enabled', e.currentTarget.checked)
									}
								/>
								Raise the lobby over a running game
							</label>
							<label>
								Shortcut
								<input
									value={draft.overlay.hotkey}
									placeholder='Alt+Shift+L'
									disabled={!draft.overlay.enabled}
									onInput={(e) =>
										setDraft('overlay', 'hotkey', e.currentTarget.value)
									}
								/>
							</label>
							<p class='muted'>
								Held only while a game runs, so the lobby never owns a key while
								it sits idle. While held it does beat the game, so a combination
								BAR uses would be taken away from it. The default was picked on
								that basis: BAR binds <code>L</code> plain and with Shift, and
								binds only two Alt+Shift combinations in the whole game, neither
								of them this one.
							</p>
							<p class='muted'>
								A lobby on a monitor of its own covers no game, so there the key
								only passes the keyboard between the two windows and the lobby
								keeps its shape. Moved onto another monitor from over a game, it
								is an ordinary window there from the next press on.
							</p>
							<p class='muted'>
								Back in the game, the lobby waits behind it and stays on the
								taskbar, so you can always click your way back to it.
							</p>
							<p class='muted'>
								Nothing can be drawn over an exclusive full-screen game, so if
								your engine is set that way, modlobby launches it against its
								own copy of your settings with borderless full screen instead.
								Your <code>springsettings.cfg</code> is never written to — not
								by modlobby, and not by the game it starts — so Chobby finds it
								exactly as you left it.
							</p>
						</Row>
						<Row setting='overlayPadding'>
							<label>
								Padding left and right, in pixels
								<input
									type='number'
									min='0'
									step='10'
									value={draft.overlay.paddingX}
									disabled={!draft.overlay.enabled}
									onInput={(e) => pad('paddingX', e.currentTarget.value)}
								/>
							</label>
							<label>
								Padding above and below, in pixels
								<input
									type='number'
									min='0'
									step='10'
									value={draft.overlay.paddingY}
									disabled={!draft.overlay.enabled}
									onInput={(e) => pad('paddingY', e.currentTarget.value)}
								/>
							</label>
							<p class='muted'>
								How much of the game shows around the lobby. Over a game, drag
								the lobby by its title bar to move it, and by its edges to size
								it. Near the edge of the screen it stops, and pulling on makes
								it smaller. Double-click the title bar to come back to this
								padding.
							</p>
						</Row>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.overlay.returnFocusToGame}
									disabled={!draft.overlay.enabled}
									onChange={(e) =>
										setDraft(
											'overlay',
											'returnFocusToGame',
											e.currentTarget.checked,
										)
									}
								/>
								Put the game back in front when I dismiss it
							</label>
						</Row>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.overlay.inGameEscape}
									disabled={!draft.overlay.enabled}
									onChange={(e) =>
										setDraft('overlay', 'inGameEscape', e.currentTarget.checked)
									}
								/>
								Escape in a game opens the lobby
							</label>
							<p class='muted'>
								Only the game knows what Escape should mean once it is running,
								so this writes a small widget into <code>LuaUI/Widgets</code> in
								the data directory modlobby writes — its own, unless you have
								pointed <code>paths.dataDir</code> at another lobby's install.
								It draws nothing, it comes back out when modlobby closes, and it
								only takes the key when modlobby answers — so a game you start
								from Chobby keeps its own Escape. Escape with units selected
								still deselects them, as always. While a game is loading the
								widget cannot hear the key yet, so modlobby watches for it
								instead, and leaves it for the game as well. Where a game has
								user widgets switched off modlobby cannot tell what one press
								would do, so there two quick presses open the lobby.
							</p>
						</Row>
						<Show when={IS_WINDOWS}>
							<Row setting='edgeLine'>
								<label class='row'>
									<input
										type='checkbox'
										checked={draft.overlay.edgeLine}
										disabled={!draft.overlay.enabled}
										onChange={(e) =>
											setDraft('overlay', 'edgeLine', e.currentTarget.checked)
										}
									/>
									Leave a 1-pixel black edge on the right of the game
								</label>
								<p class='muted'>
									Some displays go black for a second whenever you switch away
									from a game that fills the screen exactly. This draws the game
									one pixel narrower so that does not happen, and the taskbar
									still stays hidden.
								</p>
							</Row>
						</Show>
					</Section>

					<Section id='updates'>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.updates.automatic}
									onChange={(e) =>
										setDraft('updates', 'automatic', e.currentTarget.checked)
									}
								/>
								Look for a newer version once a day
							</label>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.updates.download}
									onChange={(e) =>
										setDraft('updates', 'download', e.currentTarget.checked)
									}
								/>
								Download a newer version as soon as one is found
							</label>
							<p class='muted'>
								One small request when the app opens, at most once a day. A
								newer version puts a button beside the version in the nav. With
								downloading on it is fetched in the background and kept, nothing
								is installed, and the button restarts into it; the next start
								installs it if you do not. Off, nothing is fetched until you
								click, and the click fetches first. After a session that ended
								badly the look comes round more often for a while — hourly at
								first, easing back to daily — so a fix reaches you sooner;
								nothing about the failure is sent anywhere.{' '}
								<button
									type='button'
									disabled={updating()}
									onClick={() => void checkNow()}
								>
									{checking() ? 'Looking…' : 'Check now'}
								</button>
							</p>
						</Row>
					</Section>

					<Section id='servers'>
						<ServerRows draft={draft} setDraft={setDraft} settle={settle} />
					</Section>

					<Section id='games'>
						<GameOverrideRows draft={draft} setDraft={setDraft} />
					</Section>

					<Section id='mods'>
						<ModsTrustRows draft={draft} setDraft={setDraft} />
					</Section>

					<Section id='modded'>
						<ModdedGamesRows />
					</Section>

					<Section id='connection'>
						<Row>
							<label>
								Disconnect after this many minutes without a key or click (0
								never)
								<input
									type='number'
									min='0'
									value={draft.connection.idleDisconnectMinutes}
									onInput={(e) => {
										const minutes = wholeNumber(e.currentTarget.value)
										if (minutes !== null)
											setDraft('connection', 'idleDisconnectMinutes', minutes)
									}}
								/>
							</label>
							<p class='muted'>
								A lost connection comes back on its own, which is right while
								you are here and wrong for a window you forgot: it keeps a seat
								in a room for nobody. Past this the connection is dropped and
								stays dropped; the window stays, one click from logging in
								again. A running game never counts as idle.
							</p>
						</Row>
					</Section>

					<Section id='files'>
						<Row>
							<label>
								BAR data directory to write (blank = modlobby's own; the
								launcher's and bar-lobby's are always read)
								<input
									value={draft.paths.dataDir ?? ''}
									onInput={(e) =>
										setDraft('paths', 'dataDir', e.currentTarget.value || null)
									}
								/>
							</label>
							<button type='button' onClick={() => api.openDataDir()}>
								Open data directory
							</button>
						</Row>
						<Row>
							<PlayerFiles />
						</Row>
						<Row>
							<p class='muted'>
								Logs: both the Rust side and the webview console write one
								JSON-per-line file per day, kept across restarts. What is
								written is the <code>logging.filter</code> in the settings file.
							</p>
							<button type='button' onClick={() => api.openLogDir()}>
								Open log folder
							</button>
						</Row>
					</Section>

					<Section id='chat'>
						<Row>
							<label class='row'>
								<input
									type='checkbox'
									checked={draft.chat.filterHostChatter}
									onChange={(e) =>
										setDraft(
											'chat',
											'filterHostChatter',
											e.currentTarget.checked,
										)
									}
								/>
								Filter bot chatter
							</label>
							<p class='muted'>
								SPADS rides the room's state on battle chat as
								<code> BarManager|&#123;…&#125;</code>, which this reads and
								turns into the room you see. Its greeting to everyone who joins
								only names the preset, which the room shows too. Off, those
								lines are shown as they arrive.
							</p>
						</Row>
						<Row>
							<label>
								Lines kept in each chat log
								<input
									type='number'
									value={draft.chat.maxLines}
									onInput={(e) => {
										const lines = counted(e.currentTarget.value)
										if (lines !== null) setDraft('chat', 'maxLines', lines)
									}}
								/>
							</label>
						</Row>
						<Row>
							<div class='row'>
								<label class='row'>
									<input
										type='checkbox'
										checked={draft.chat.translate}
										onChange={(e) =>
											setDraft('chat', 'translate', e.currentTarget.checked)
										}
									/>
									Translate chat into
								</label>
								<Select
									aria-label='Language to translate chat into'
									disabled={!draft.chat.translate}
									value={draft.chat.translateInto}
									onChange={(e) =>
										setDraft('chat', 'translateInto', e.currentTarget.value)
									}
								>
									<For
										each={
											targets().length > 0
												? targets()
												: [draft.chat.translateInto]
										}
									>
										{(code) => (
											<option value={code}>{languageName(code)}</option>
										)}
									</For>
								</Select>
							</div>
							<p class='muted'>
								Lines in other languages offer a translation into this. One with
								no model straight into it goes through English, and fetches
								both. Off, no line is read for its language and nothing is
								fetched.
							</p>
						</Row>
						<Row>
							<div class='row'>
								Translate only from
								<LanguageChips
									codes={draft.chat.translateFrom}
									title={(name) => `Leave ${name} lines alone`}
									onRemove={(code) =>
										setDraft('chat', 'translateFrom', (list) =>
											list.filter((one) => one !== code),
										)
									}
								/>
								<Select
									aria-label='Language to translate chat from'
									disabled={!draft.chat.translate}
									value=''
									onChange={(e) => {
										const code = e.currentTarget.value
										e.currentTarget.value = ''
										setDraft('chat', 'translateFrom', (list) => [...list, code])
									}}
								>
									<option value=''>
										{draft.chat.translateFrom.length > 0
											? 'Another language'
											: 'Any language'}
									</option>
									<For
										each={sources().filter(
											(code) => !draft.chat.translateFrom.includes(code),
										)}
									>
										{(code) => (
											<option value={code}>{languageName(code)}</option>
										)}
									</For>
								</Select>
							</div>
							<p class='muted'>
								Choose the languages to look for, and a line in any other offers
								nothing. Lobby slang is sometimes taken for another language;
								Chinese, Japanese and Korean are told by their script.
							</p>
						</Row>
						<Show when={draft.chat.alwaysTranslate.length > 0}>
							<Row>
								<div class='row'>
									Always translated
									<LanguageChips
										codes={draft.chat.alwaysTranslate}
										title={(name) => `Offer ${name} line by line again`}
										onRemove={(code) =>
											setDraft('chat', 'alwaysTranslate', (list) =>
												list.filter((one) => one !== code),
											)
										}
									/>
								</div>
								<p class='muted'>
									Lines in these languages arrive translated. The language's tag
									beside a translated line sets this too.
								</p>
							</Row>
						</Show>
						<Show when={draft.chat.neverTranslate.length > 0}>
							<Row>
								<div class='row'>
									Never offered
									<LanguageChips
										codes={draft.chat.neverTranslate}
										title={(name) => `Offer to translate ${name} again`}
										onRemove={(code) =>
											setDraft('chat', 'neverTranslate', (list) =>
												list.filter((one) => one !== code),
											)
										}
									/>
								</div>
								<p class='muted'>
									Lines in these languages show no Translate? beside them.
								</p>
							</Row>
						</Show>
					</Section>

					<Section id='about'>
						<AboutRows repo={REPO} support={SUPPORT} />
					</Section>
				</div>
			</Query.Provider>
		</form>
	)
}

/**
 * A whole settings object with nothing chosen in it.
 *
 * Exported because it is the one place the shape is written out in full, and
 * a test that needs a settings object needs this one rather than a copy that
 * drifts from it.
 */
export function blankSettings(): Settings {
	return {
		$schema: null,
		lan: { enabled: false },
		games: { overrides: [] },
		mods: {
			trusted: [],
			newPerCommit: false,
			sandboxBar: false,
			openGames: [],
		},
		servers: [],
		account: { rememberPassword: false, autoLogin: false },
		connection: { idleDisconnectMinutes: 60 },
		paths: { dataDir: null },
		play: {
			joinAs: 'remember',
			lastWasPlayer: true,
			lastSide: 0,
			autoLaunch: true,
			autoDownload: true,
			pveStats: true,
			showLeaversPve: true,
			showLeaversPvp: false,
		},
		notifications: {
			privateMessage: 'desktop',
			mention: 'desktop',
			ring: 'desktop',
			friendOnline: 'off',
			friendRequest: 'both',
			party: 'both',
			vote: 'lobby',
			gameStarting: 'desktop',
			gameEnded: 'desktop',
			doNotDisturb: false,
			widgetUpdates: true,
		},
		battleList: {
			showPassworded: true,
			showLocked: true,
			showEmpty: true,
			showRunning: true,
			friendsOnly: false,
			mode: 'all',
			sort: 'relevance',
			sortDescending: false,
		},
		chat: {
			filterHostChatter: true,
			maxLines: 3000,
			muted: ['main'],
			translate: true,
			translateInto: 'en',
			translateFrom: [],
			alwaysTranslate: [],
			neverTranslate: [],
		},
		overlay: {
			enabled: true,
			hotkey: 'Alt+Shift+L',
			returnFocusToGame: true,
			inGameEscape: true,
			edgeLine: false,
			paddingX: PADDING,
			paddingY: PADDING,
		},
		tweaks: { styluaConfig: null, defaultSlot: 'tweakdefs1' },
		logging: { filter: 'info' },
		updates: { automatic: true, download: true },
		ui: { scale: {} },
	}
}
