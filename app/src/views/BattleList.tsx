import { A, useNavigate } from '@solidjs/router'
import { createVirtualizer } from '@tanstack/solid-virtual'
import {
	For,
	Match,
	Show,
	Switch,
	createEffect,
	createMemo,
	createSignal,
	onCleanup,
	onMount,
} from 'solid-js'
import type { BattleList as Filters } from '../ipc/bindings/BattleList'
import type { BattleSort } from '../ipc/bindings/BattleSort'
import type { BattleOn } from '../ipc/bindings/BattleOn'
import type { UserView } from '../ipc/bindings/UserView'
import type { ModeFilter } from '../ipc/bindings/ModeFilter'
import { Ghost, createCompletion } from '../components/completion'
import { dismiss, keepInView } from '../components/dismiss'
import { EngineButton } from '../components/EngineButton'
import { createHover } from '../components/hover'
import { Chevrons, Glyph, RankIcon } from '../components/icons'
import { HostChoices } from '../components/HostChoices'
import { ListedChallenge } from '../components/ListedChallenge'
import { MapPicture } from '../components/MapPicture'
import { Thinking } from '../components/Thinking'
import { api, describeError } from '../ipc/client'
import { LAN } from '../lan/lan'
import { heardRows, watchLan } from '../lan/store'
import { elapsed } from '../lib/running'
import { listed as listedScores, watchListedScores } from '../store/listed'
import {
	asking as askingAbout,
	askAboutGame,
	noteRunning,
	recheckGames,
	running as runningGames,
} from '../store/running'
import {
	MODES,
	SORTS,
	arrange,
	band,
	barred,
	battleKey,
	fixed,
	isModded,
	layoutLabel,
	medianChevron,
	regrouped,
	searchKeys,
	spectators,
	stabilize,
	type Row,
} from '../lib/battles'
import { searchSuggestions } from '../lib/compose'
import { LIST_TILE, shownMapNames, warmMapPictures } from '../lib/maps'
import { listed as named, oursAmong } from '../lib/party'
import { remPx } from '../lib/rem'
import { move, ordered } from '../lib/reorder'
import { sticky } from '../lib/sticky'
import { pushNotice } from '../store/chat'
import { gateRefusals, joinRoom } from '../store/gates'
import { joinMilestone, markJoinAsked } from '../store/join'
import { rejoining } from '../store/resume'
import { loginUnattended } from '../store/session'
import {
	anyReady,
	lobby,
	readyServers,
	roomServer,
	roomSession,
	sessions,
	severalServers,
} from '../store/lobby'
import { serverId } from '../lib/servers'
import { applySettings, serverLabel, settings } from '../store/settings'

/** A row's height, in rem so that sizing the interface sizes the list too. */
const ROW_REM = 3

const DEFAULTS: Filters = {
	showPassworded: true,
	showLocked: true,
	showEmpty: true,
	showRunning: true,
	friendsOnly: false,
	mode: 'all',
	sort: 'relevance',
	sortDescending: false,
}

/**
 * Servers whose rooms are kept out of the list, for this run only: which
 * server to look at is tonight's question, not a setting.
 */
const [leftOut, setLeftOut] = createSignal<ReadonlySet<string>>(new Set())

function toggleServer(server: string) {
	const next = new Set(leftOut())
	if (!next.delete(server)) next.add(server)
	setLeftOut(next)
}

const SERVERS_KEY = 'modlobby.battleServers'
/** A press that travels this far along the servers is a drag, not a click. */
const DRAG_SLOP = 4
/** How long the sort list and the servers row wait for the pointer to come back. */
const SORT_LINGER_MS = 280
const SERVERS_LINGER_MS = 320

/** With Alt held, the keys that move a server one place along. */
const NUDGE: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1 }

export function BattleList() {
	const navigate = useNavigate()
	const [search, setSearch] = createSignal('')
	let scrollRef: HTMLDivElement | undefined

	const filters = (): Filters => settings()?.battleList ?? DEFAULTS

	/** Filters live in settings so the list looks the same next launch. */
	async function update(patch: Partial<Filters>) {
		const current = settings()
		if (!current) return
		try {
			applySettings(
				await api.updateSettings({
					...current,
					battleList: { ...filters(), ...patch },
				}),
			)
		} catch (error) {
			pushNotice('warning', describeError(error))
		}
	}

	// Rooms on the network are heard for as long as this list is on screen.
	onCleanup(watchLan())
	// And what rooms last scored is asked for as long, too.
	onCleanup(watchListedScores())

	/** The mods server, whose rooms all play with mods. */
	const modsServer = () => {
		const entry = settings()?.servers.find((held) => held.builtin === 'mods')
		return entry ? serverId(entry.host) : null
	}
	/** BAR's own server: the one whose rooms need no saying where they are. */
	const barServer = () => {
		const entry = settings()?.servers.find((held) => held.builtin === 'bar')
		return entry ? serverId(entry.host) : null
	}

	/** Who of our party is in a room, said in words; nothing where nobody is. */
	const ours = (row: Row): string | undefined => {
		const session = lobby.servers[row.server]
		const names = oursAmong(
			session?.parties,
			session?.me ?? null,
			row.battle.members,
		)
		if (names.length === 0) return undefined
		const are = names.length > 1 ? 'are' : 'is'
		return `${named(names)} of your party ${are} here`
	}

	/** Every server's rooms, each read against its own server's people. */
	const all = createMemo<Row[]>(() => [
		...sessions().flatMap(([server, session]) => {
			const known = new Set(session.friends.friends)
			return Object.values(session.battles).map((battle) => ({
				server,
				key: battleKey(server, battle.id),
				battle,
				running: session.users[battle.founder]?.status.inGame ?? false,
				hasFriend: battle.members.some((name) => known.has(name)),
				refusedAtGate: gateRefusals().has(battleKey(server, battle.id)),
				chev: chev(battle.members, session.users),
				modded: isModded(battle, server, modsServer()),
				spectators: spectators(battle, session.users),
			}))
		}),
		...heardRows(),
	])
	/**
	 * Every server there is something to leave out of: the ones logged in to,
	 * and any other with a room in the list. The second half is the LAN, whose
	 * rooms are heard off the network with no session behind them -- it had
	 * rows here and no chip to hide them with. Read off `all`, before anything
	 * is left out, so a server switched off keeps the chip that switches it
	 * back on.
	 */
	const listed = createMemo(
		() => [...new Set([...readyServers(), ...all().map((row) => row.server)])],
		[],
		{ equals: (a, b) => a.join('\n') === b.join('\n') },
	)
	const included = createMemo(() =>
		all().filter((row) => !leftOut().has(row.server)),
	)
	/**
	 * The servers as the reader dragged them, kept between runs: in each band
	 * of the two made orders the first one's rooms come first. Empty until a
	 * first drag, and until then the servers mix by size.
	 */
	const [serverOrder, setServerOrder] = sticky<string[]>(SERVERS_KEY, [])
	/** The listed servers in that order, one never placed after the rest. */
	const servers = createMemo(() => ordered(listed(), serverOrder()))
	/** How many rooms each server has, left out or not. */
	const roomsOn = createMemo(() => {
		const counts = new Map<string, number>()
		for (const row of all())
			counts.set(row.server, (counts.get(row.server) ?? 0) + 1)
		return counts
	})
	const sorted = createMemo(() =>
		arrange(included(), filters(), search(), serverOrder()),
	)
	const completion = createCompletion({
		text: search,
		setText: setSearch,
		suggest: (text, caret) =>
			searchSuggestions(text, caret, () =>
				searchKeys(included(), filters(), text, caret, shownMapNames),
			),
	})

	/**
	 * The order held still while the pointer is inside the list, as battle keys.
	 *
	 * On a busy evening the sort keys change every few seconds, and the room
	 * you are reaching for jumps away as you reach. So entering the list pins
	 * the order and leaving it lets the fresh sort through; rows keep updating
	 * their contents in place the whole time. Changing what is asked for —
	 * sort, filters, search, the servers' order — releases the pin too, because
	 * then the reader asked for the movement. So does the window losing focus:
	 * an alt-tab can leave without a `pointerleave`, and the pin would outlive
	 * the visit.
	 *
	 * A room whose band changes under the pin — its game started, it locked —
	 * moves to where the order puts it now; see `regrouped`.
	 */
	const [held, setHeld] = createSignal<{
		order: string[]
		bands: Map<string, number>
	} | null>(null)
	const hold = () =>
		setHeld({
			order: sorted().map((row) => row.key),
			bands: new Map(sorted().map((row) => [row.key, band(row)])),
		})
	createEffect(() => {
		filters()
		search()
		leftOut()
		serverOrder()
		setHeld(null)
	})
	const release = () => setHeld(null)
	window.addEventListener('blur', release)
	onCleanup(() => window.removeEventListener('blur', release))

	const rows = createMemo(() => {
		const pinned = held()
		if (pinned === null) return sorted()
		const moved = fixed(filters().sort)
			? regrouped(sorted(), pinned.bands)
			: undefined
		return stabilize(sorted(), pinned.order, moved)
	})

	// The maps on show, top first, so the rooms most likely to be joined have
	// their pictures ready. Keyed on the names, not the rows: player counts
	// change every few seconds and must not re-ask.
	const mapsShown = createMemo(
		() => [...new Set(rows().map((row) => row.battle.mapName))],
		[],
		{ equals: (a, b) => a.join('\n') === b.join('\n') },
	)
	createEffect(() => void warmMapPictures(mapsShown()))

	/**
	 * Each map's name as the list shows it: less its version, unless the
	 * list holds two versions of one map, which keep their full names.
	 */
	const mapLabels = createMemo(() => shownMapNames(mapsShown()))

	/**
	 * Whether any listed room is off BAR's server. While one is, every row
	 * carries the server column, so the tags line up and push nothing.
	 */
	const marked = createMemo(() =>
		rows().some((row) => row.server !== barServer()),
	)

	/**
	 * Whether any listed room has a score to show. While one does, every row
	 * carries the challenge column, so the maps line up; while none does, the
	 * title keeps the room -- which is most of the time, with the setting off
	 * or nobody here having sat in a PvE room lately.
	 */
	const scored = createMemo(() =>
		rows().some((row) => listedScores()[row.key] !== undefined),
	)

	// How long each running game has been going. The store holds it, because a
	// host can also tell us outright — see `store/running`.
	const [now, setNow] = createSignal(Date.now())
	/**
	 * The servers whose rooms have been looked at while logged in. Anything
	 * running at a server's first look was already running before it, and a
	 * server whose session dropped looks for the first time again when it is
	 * back: its games kept going while we were away.
	 */
	let looked = new Set<string>()

	createEffect(() => {
		const rows = all().filter((row) => row.running)
		const going = new Set(rows.map((row) => row.key))
		const serverOf = new Map(rows.map((row) => [row.key, row.server]))
		const before = looked
		noteRunning(going, (key) => before.has(serverOf.get(key) ?? ''))
		looked = new Set(readyServers())
	})

	// A minute is the resolution the label has, so it is the rate it needs.
	const tick = setInterval(() => {
		setNow(Date.now())
		recheckGames(sorted())
	}, 30_000)
	onCleanup(() => clearInterval(tick))
	// Games are only watched from here, so coming back is when a restart was
	// likeliest missed.
	onMount(() => recheckGames(sorted()))

	// Measured, not assumed: the virtualiser positions rows in pixels, and the
	// stylesheet draws them in rem.
	const rowHeight = remPx(ROW_REM)

	const virtualizer = createVirtualizer({
		get count() {
			return rows().length
		},
		getScrollElement: () => scrollRef ?? null,
		estimateSize: () => rowHeight(),
		overscan: 10,
	})

	// Sizing the interface changes every row at once, and the sizes the
	// virtualiser cached were the old ones.
	createEffect(() => {
		rowHeight()
		virtualizer.measure()
	})

	/**
	 * A passworded room asks first.
	 *
	 * Not with `window.prompt`: it stops the whole page until it is answered —
	 * chat, the battle list and every timer with it — and WebKitGTK, which is
	 * the webview everywhere that is not Windows, refuses it outright and hands
	 * back `null`, so a passworded room could never be joined there at all.
	 */
	async function join(row: Row) {
		if (row.battle.passworded) return setAsking(row)
		await enter(row, null)
	}

	async function enter(row: Row, password: string | null) {
		try {
			markJoinAsked()
			await joinRoom(row.server, row.battle.id, password)
			joinMilestone('accepted')
			navigate('/room')
		} catch (error) {
			pushNotice('warning', describeError(error))
		}
	}

	/** Biggest and most experienced first: that is what these are sorted for. */
	const sortBy = (key: BattleSort) =>
		update({ sort: key, sortDescending: key === 'players' || key === 'rank' })

	/**
	 * A room of your own without joining one first: the same empty autohost
	 * the Seat bar takes over from inside a room. The runtime answers with the
	 * room it picked as soon as it has asked to join, so the walk to the room
	 * waits for the host to let us in — going there earlier would only be
	 * bounced straight back here.
	 */
	const [hosting, setHosting] = createSignal<BattleOn | null>(null)
	const [hostBusy, setHostBusy] = createSignal(false)
	createEffect(() => {
		const wanted = hosting()
		// Only arriving settles the wait. Hosting while already in another room
		// leaves `myBattle` pointing at the old one for the whole round trip --
		// the implicit leave is not projected to the front end -- so a mismatch
		// here means "not there yet", never "went somewhere else".
		if (
			wanted === null ||
			roomServer() !== wanted.server ||
			roomSession()?.myBattle?.id !== wanted.id
		)
			return
		setHosting(null)
		navigate('/room')
	})

	/**
	 * What the host menu asks: which server, while there is more than one,
	 * or, behind the arrow, which cluster as well.
	 */
	const [choosing, setChoosing] = createSignal<'server' | 'cluster' | null>(
		null,
	)
	/** The LAN is a server you are on, not one you host on: it has its own entry. */
	const hostable = () => readyServers().filter((server) => server !== LAN)
	const lanOn = () => settings()?.lan.enabled ?? false
	/** The one place to host, where there is nothing to choose. */
	const sole = () =>
		hostable().length === 1 && !lanOn() ? hostable()[0] : undefined
	let hostPick: HTMLDivElement | undefined
	createEffect(() => {
		if (choosing())
			dismiss(
				() => hostPick,
				() => setChoosing(null),
			)
	})

	async function host(server: string | undefined, cluster?: string) {
		setChoosing(null)
		setHostBusy(true)
		try {
			if (server === undefined) throw new Error('not logged in')
			setHosting({ server, id: await api.hostPublic(server, cluster) })
		} catch (error) {
			pushNotice('warning', `host a room: ${describeError(error)}`)
		} finally {
			setHostBusy(false)
		}
	}

	const hidden = createMemo(() => all().length - rows().length)

	/**
	 * The room we were in when the app last stopped without leaving it. Offered
	 * only while it is still open — a room that closed while we were away is
	 * nothing to go back to.
	 */
	const [remembered, setRemembered] = createSignal<BattleOn | null>(null)
	/** The room the pointer rests on, whose people the card shows. */
	const [peek, setPeek] = createSignal<Peek | null>(null)
	/**
	 * Where the pointer is, kept apart from `peek` on purpose: rolling it into
	 * that object would make the card's name list re-sort on every mouse move,
	 * for a change that only moves a box sideways.
	 */
	const [pointerX, setPointerX] = createSignal(0)
	const [asking, setAsking] = createSignal<Row | null>(null)
	onMount(async () => {
		try {
			setRemembered(await api.rememberedBattle())
		} catch {
			// Never having an offer is a fine outcome; it is not worth a notice.
		}
	})
	const rejoinable = createMemo((): Row | undefined => {
		const held = remembered()
		if (held === null || roomServer() !== undefined) return undefined
		// Already on its way back, after an update's restart.
		if (rejoining() !== null) return undefined
		return all().find(
			(row) => row.battle.id === held.id && row.server === held.server,
		)
	})

	async function forget() {
		setRemembered(null)
		try {
			await api.forgetBattle()
		} catch {
			// Dismissed either way; the file is not worth a warning.
		}
	}

	return (
		<section class='battles'>
			<header class='toolbar'>
				<div class='battle-filters'>
					<div class='battle-search'>
						<Glyph id='act-search' />
						<input
							ref={completion.ref}
							class='search'
							placeholder='Search title, map, player, host, game'
							value={search()}
							onInput={completion.typed}
							onKeyUp={completion.track}
							onMouseUp={completion.track}
							onKeyDown={completion.keyDown}
						/>
						<Ghost picture={completion.shadow()} />
					</div>

					<div class='filter-box pick' role='group' aria-label='Mode'>
						<For each={MODES}>
							{(mode) => (
								<button
									classList={{ on: filters().mode === mode.key }}
									aria-pressed={filters().mode === mode.key}
									onClick={() => update({ mode: mode.key as ModeFilter })}
								>
									{mode.label}
								</button>
							)}
						</For>
					</div>

					{/* Each says what it lets through, so an unlit one is a room type
            you have switched off. */}
					<div class='filter-box' role='group' aria-label='Show rooms that are'>
						<span class='filter-label'>Show</span>
						<Include
							label='Passworded'
							on={filters().showPassworded}
							onClick={() =>
								update({ showPassworded: !filters().showPassworded })
							}
						/>
						<Include
							label='Locked'
							on={filters().showLocked}
							onClick={() => update({ showLocked: !filters().showLocked })}
						/>
						<Include
							label='Running'
							on={filters().showRunning}
							onClick={() => update({ showRunning: !filters().showRunning })}
						/>
						<Include
							label='Empty'
							on={filters().showEmpty}
							onClick={() => update({ showEmpty: !filters().showEmpty })}
						/>
					</div>

					{/* Shown while it is on even with no friends loaded: hiding the
            control that is emptying the list would strand the reader. */}
					<Show
						when={
							filters().friendsOnly ||
							sessions().some(
								([, session]) => session.friends.friends.length > 0,
							)
						}
					>
						<div class='filter-box'>
							<button
								class='friends'
								classList={{ on: filters().friendsOnly }}
								aria-pressed={filters().friendsOnly}
								onClick={() => update({ friendsOnly: !filters().friendsOnly })}
							>
								<Glyph id='mark-friends' />
								Friends only
							</button>
						</div>
					</Show>

					<div class='filter-box'>
						<span class='filter-label'>Sort</span>
						<SortPick sort={filters().sort} onPick={sortBy} />
						{/* The two made orders run one way, so there is nothing to flip. */}
						<button
							class='flip'
							aria-label='Flip the sort'
							title='Flip the sort'
							disabled={fixed(filters().sort)}
							onClick={() =>
								update({ sortDescending: !filters().sortDescending })
							}
						>
							{filters().sortDescending ? '↓' : '↑'}
						</button>
					</div>

					{/* Only once there is a choice: with one server there is nothing
            to leave out or to put first. Last of the boxes, so that the room
            kept for it to open into runs on into the gap before the count. */}
					<Show when={listed().length > 1}>
						<Servers
							servers={servers()}
							rooms={roomsOn()}
							leftOut={leftOut()}
							onToggle={toggleServer}
							onReorder={setServerOrder}
						/>
					</Show>

					<span class='spacer' />
					<span class='muted count'>
						{rows().length} rooms
						<Show when={hidden() > 0}> · {hidden()} hidden</Show> ·{' '}
						{sessions().reduce(
							(total, [, session]) => total + Object.keys(session.users).length,
							0,
						)}{' '}
						users
					</span>
				</div>
				<div class='host-pick host-split' ref={hostPick}>
					<EngineButton
						class='primary host-main'
						verb='host'
						starts={sole() !== undefined}
						disabled={hostBusy() || (hostable().length === 0 && !lanOn())}
						aria-expanded={choosing() === 'server'}
						title='Take over an empty autohost near you and become its boss, or open a room on your network'
						onClick={() => {
							const server = sole()
							if (server !== undefined) return host(server)
							setChoosing(choosing() === 'server' ? null : 'server')
						}}
					>
						Host battle
					</EngineButton>
					<button
						class='primary host-more'
						disabled={hostBusy() || hostable().length === 0}
						aria-expanded={choosing() === 'cluster'}
						aria-label='Choose where to host'
						title='Choose the autohost to host on'
						onClick={() =>
							setChoosing(choosing() === 'cluster' ? null : 'cluster')
						}
					>
						<Glyph id='act-expand' />
					</button>
					<Show when={choosing() === 'cluster'}>
						<div class='popover host-menu' ref={keepInView}>
							<For each={hostable()}>
								{(server) => (
									<>
										<Show when={hostable().length > 1}>
											<span class='muted'>{serverLabel(server)}</span>
										</Show>
										<EngineButton
											type='button'
											class='host-choice'
											verb='host'
											onClick={() => host(server)}
											title='A nearby autohost with room to spare'
										>
											Any nearby
										</EngineButton>
										<HostChoices
											server={server}
											onPick={(cluster) => void host(server, cluster)}
										/>
									</>
								)}
							</For>
						</div>
					</Show>
					<Show when={choosing() === 'server'}>
						<div class='popover host-menu' ref={keepInView}>
							<For each={hostable()}>
								{(server) => (
									<EngineButton
										type='button'
										verb='host'
										onClick={() => host(server)}
									>
										on {serverLabel(server)}
									</EngineButton>
								)}
							</For>
							<Show when={lanOn()}>
								<EngineButton
									type='button'
									verb='host'
									onClick={() => {
										setChoosing(null)
										navigate('/lan/host')
									}}
								>
									on the LAN
								</EngineButton>
							</Show>
						</div>
					</Show>
				</div>
			</header>

			<Show when={rejoinable()}>
				{(row) => (
					<div class='rejoin'>
						<span class='rejoin-what'>
							You were in <b>{row().battle.title}</b> when modlobby last closed.
						</span>
						<button
							class='primary'
							onClick={() => {
								// Read the room before clearing: clearing unmounts this
								// block, and with it the accessor the value came from.
								const room = row()
								setRemembered(null)
								void join(room)
							}}
						>
							Rejoin
						</button>
						<button onClick={forget}>Not now</button>
					</div>
				)}
			</Show>

			<div
				class='list'
				ref={scrollRef}
				onPointerEnter={hold}
				onPointerLeave={release}
			>
				<Show
					when={rows().length > 0}
					fallback={<EmptyList total={all().length} hidden={hidden()} />}
				>
					<div
						style={{
							height: `${virtualizer.getTotalSize()}px`,
							position: 'relative',
						}}
						onMouseLeave={() => setPeek(null)}
						onMouseMove={(event) => setPointerX(event.clientX)}
					>
						<For each={virtualizer.getVirtualItems()}>
							{(item) => {
								const row = () => rows()[item.index]
								return (
									<Show when={row()}>
										{(r) => (
											<div
												class='battle-row'
												classList={{
													running: r().running,
													locked: r().battle.locked,
													marked: marked(),
													scored: scored(),
												}}
												style={{
													position: 'absolute',
													top: `${item.start}px`,
													height: `${rowHeight()}px`,
													width: '100%',
												}}
												role='button'
												tabindex={0}
												onClick={() => join(r())}
												onKeyDown={(event) => {
													if (event.key === 'Enter' || event.key === ' ') {
														event.preventDefault()
														join(r())
													}
												}}
												onMouseEnter={(event) => {
													setPointerX(event.clientX)
													setPeek({
														server: r().server,
														id: r().battle.id,
														top: event.currentTarget.getBoundingClientRect()
															.top,
													})
													// Resting on a running room is what asks its host
													// how long the game has been going.
													if (r().running)
														askAboutGame(
															r().server,
															r().key,
															r().battle.founder,
														)
												}}
											>
												<MapPicture
													class='col-thumb'
													mapName={r().battle.mapName}
													width={LIST_TILE.width}
													height={LIST_TILE.height}
													whole
													lazy
												/>
												<span class='col-players'>
													<span>{r().battle.playerCount}</span>
													<span>/</span>
													<span>
														{r().battle.maxPlayers}
														{/* Nothing where nobody watches: `+0` says so
														    at the cost of a glance. */}
														<Show when={r().spectators > 0}>
															<small> +{r().spectators}</small>
														</Show>
													</span>
												</span>
												<span class='col-chev'>
													{/* A median of 0 is the first chevron, not no room. */}
													<Show when={r().chev !== null}>
														<RoomRank median={r().chev!} />
													</Show>
												</span>
												<span class='col-layout'>
													{layoutLabel(r().battle)}
												</span>
												<span class='col-title'>{r().battle.title}</span>
												{/* Its own column, before the map, so the tags line
												    up and never push a map name; BAR's rooms are the
												    rule and go unmarked. */}
												<Show when={marked()}>
													<span class='col-server'>
														<Show when={r().server !== barServer()}>
															<span class='server-mark'>
																{serverLabel(r().server)}
															</span>
														</Show>
													</span>
												</Show>
												{/* Against the map, right-aligned, so the figure
												    reads as the setup's and lines up down the list.
												    Empty for a room nobody here has asked about. */}
												<Show when={scored()}>
													<span class='col-challenge'>
														<ListedChallenge
															score={listedScores()[r().key]}
															players={r().battle.playerCount}
															now={now()}
														/>
													</span>
												</Show>
												<span class='col-map'>
													{mapLabels().get(r().battle.mapName) ??
														r().battle.mapName}
												</span>
												<span class='col-mods'>
													<Show when={r().modded}>
														<span
															class='mods-mark'
															title='Plays with mods on top of the game'
														>
															mod
														</span>
													</Show>
												</span>
												<span class='col-flags'>
													<Show when={ours(r())}>
														{(names) => (
															<span
																class='party-here'
																role='img'
																aria-label={names()}
																title={names()}
															>
																<Glyph id='mark-friends' />
															</span>
														)}
													</Show>
													{/* The host is being asked how long its game has
                              been going; without this the answer arrives out
                              of nowhere a second later. */}
													<Show when={askingAbout() === r().key}>
														<span class='running-for'>
															<Thinking title='asking the host how long this game has been running' />
														</span>
													</Show>
													<Show when={r().running && runningGames()[r().key]}>
														{(going) => (
															<span
																class='running-for'
																title='How long this game has been running. A + means it was already going when you logged in, so this is the least it can be.'
															>
																{elapsed(going(), now())}
															</span>
														)}
													</Show>
													{r().running ? '▶ ' : ''}
													{r().battle.locked ? '🔒 ' : ''}
													<Show when={barred(r())}>
														<span title='Friends only: this lobby turned you away. It lets in friends of anyone inside.'>
															{'👥 '}
														</span>
													</Show>
													{r().battle.passworded ? '🔑' : ''}
												</span>
											</div>
										)}
									</Show>
								)
							}}
						</For>
					</div>
				</Show>

				<Occupants peek={peek()} now={now()} x={pointerX()} />

				<Show when={asking()}>
					{(row) => (
						<PasswordDialog
							title={row().battle.title}
							onCancel={() => setAsking(null)}
							onEnter={(password) => {
								setAsking(null)
								void enter(row(), password)
							}}
						/>
					)}
				</Show>
			</div>

			{/* The way to the modded rooms for whoever has not been in a room,
			    where the Mods tab says it: one line while there is something
			    to say, gone once modded rooms are listed. */}
			<Show when={anyReady() && modsServer()}>
				{(mods) => (
					<Switch>
						<Match when={lobby.servers[mods()]?.phase !== 'ready'}>
							<p class='muted list-note'>
								Rooms with mods are on {serverLabel(mods())}.{' '}
								<A href={`/login?server=${encodeURIComponent(mods())}`}>
									Log in
								</A>
							</p>
						</Match>
						<Match when={!rows().some((row) => row.modded)}>
							<p class='muted list-note'>
								No rooms with mods right now.{' '}
								<button
									class='link'
									disabled={hostBusy()}
									onClick={() => void host(mods())}
								>
									Host one
								</button>
							</p>
						</Match>
					</Switch>
				)}
			</Show>
		</section>
	)
}

/**
 * Who is already in a room, shown while the pointer rests on it.
 *
 * The counts answer "is there room"; this answers "is it worth joining" —
 * which is the question you actually have, and the one that otherwise costs a
 * join and a leave to answer. Only names are knowable from outside a room:
 * the server sends battle status for the room you are in and no other, so
 * there is no way to say who here is playing and who is watching.
 */
type Peek = { server: string; id: number; top: number }

/** Kept in step with `.occupants` in the stylesheet. */
const CARD_WIDTH = 300
/** Chobby's own tooltip offset (`gui_tooltip.lua:1262`). */
const CARD_GAP = 20

/**
 * Where the card goes for a pointer at `x`.
 *
 * Beside the pointer, as Chobby's tooltip does, rather than pinned to an edge:
 * a row spans the whole window, so an edge-pinned card always covers half of
 * what is being read, and flipping between the two edges moves it further than
 * the eye wants to travel.
 *
 * One deliberate difference from Chobby, which clamps to the right edge when
 * the tooltip would overflow (`gui_tooltip.lua:1276`): clamping leaves the card
 * sitting under the cursor near that edge, which is the covering-things
 * complaint this set out to fix. It opens to the left of the pointer instead.
 */
export function cardLeft(x: number, viewport: number): number {
	const right = x + CARD_GAP
	if (right + CARD_WIDTH <= viewport - CARD_GAP) return right
	return Math.max(CARD_GAP, x - CARD_GAP - CARD_WIDTH)
}

/**
 * Why the list is empty, which is three different things and used to read as
 * one. Without a session there are rooms — we simply cannot see them, and
 * saying "no rooms open right now" to somebody who is not logged in is a lie
 * that looks like a broken server.
 */
function EmptyList(props: { total: number; hidden: number }) {
	const navigate = useNavigate()
	const [going, setGoing] = createSignal(false)
	/**
	 * Goes in wherever that needs no asking, and opens the login page only
	 * with nowhere like that: the press that used to be a link there.
	 */
	async function logIn() {
		setGoing(true)
		const saved = settings()
		const went = saved !== null && (await loginUnattended(saved))
		setGoing(false)
		if (!went) navigate('/login')
	}
	return (
		<p class='muted empty-list'>
			<Switch fallback='No rooms open right now.'>
				<Match when={!anyReady()}>
					<button class='link' disabled={going()} onClick={() => void logIn()}>
						{going() ? 'Logging in…' : 'Log in'}
					</button>{' '}
					to see the rooms people are playing in.
				</Match>
				<Match when={props.total > 0}>
					Nothing matches. {props.hidden} rooms are hidden by the filters above.
				</Match>
			</Switch>
		</p>
	)
}

function Occupants(props: { peek: Peek | null; now: number; x: number }) {
	/** The server the room is on, whose people these are. */
	const session = () =>
		props.peek === null ? undefined : lobby.servers[props.peek.server]
	const battle = () =>
		props.peek === null ? undefined : session()?.battles[props.peek.id]

	/**
	 * How long this room's game has been going, when it is going.
	 *
	 * Worth having here as well as in the row, because the answer usually
	 * arrives after you have moved on: the host is asked at most once every
	 * 400ms and only about the room the pointer settled on, so the reply lands
	 * a moment later. Coming back to the row is how you read it, and the `+`
	 * falling away is how you know the host answered rather than that we are
	 * still counting from when we first looked.
	 */
	const running = () => {
		const peek = props.peek
		if (peek === null) return undefined
		const held = runningGames()[battleKey(peek.server, peek.id)]
		if (
			!held ||
			!(session()?.users[battle()?.founder ?? '']?.status.inGame ?? false)
		)
			return undefined
		return elapsed(held, props.now)
	}

	/**
	 * Friends first, then everyone else. An autohost is not a person, and the
	 * room's own spectator list is where it still shows; somebody hosting
	 * their own room is one of the people in it.
	 */
	const people = createMemo(() => {
		const room = battle()
		if (!room) return []
		const friends = new Set(session()?.friends.friends)
		const hostBot =
			session()?.users[room.founder]?.status.bot === true ? room.founder : null
		return room.members
			.filter((name) => name !== hostBot)
			.sort((a, b) => {
				const known = Number(friends.has(b)) - Number(friends.has(a))
				return known || a.localeCompare(b)
			})
	})

	return (
		<Show when={props.peek && people().length > 0}>
			<aside
				class='occupants'
				style={{
					// Kept clear of the bottom edge; the pointer is on the row, so the
					// card can sit anywhere that does not cover it.
					top: `${Math.min(props.peek!.top, window.innerHeight - 320)}px`,
					left: `${cardLeft(props.x, window.innerWidth)}px`,
				}}
			>
				<div class='occupants-head'>
					{people().length} here
					<Show when={running()}>
						{(going) => (
							<span
								class='occupants-running'
								title='How long this game has been running. A + means the host has not answered yet, so this is only as long as we have been watching.'
							>
								{' · running '}
								{going()}
							</span>
						)}
					</Show>
					<Show when={severalServers() && props.peek}>
						{(peek) => (
							<span class='muted'> · on {serverLabel(peek().server)}</span>
						)}
					</Show>
				</div>
				<div class='occupants-names'>
					<For each={people().slice(0, 28)}>
						{(name) => (
							<span
								classList={{
									friend: session()?.friends.friends.includes(name) ?? false,
									me: name === session()?.me,
								}}
							>
								{/* The chevron is the one thing about a stranger everybody
                    already reads, and it is the difference between a room
                    worth joining and one you will be carried through. */}
								<Show when={session()?.users[name]}>
									{(who) => <RankIcon status={who().status} />}
								</Show>
								{name}
							</span>
						)}
					</For>
				</div>
				<Show when={people().length > 28}>
					<div class='muted'>and {people().length - 28} more</div>
				</Show>
			</aside>
		</Show>
	)
}

/** Asks for a room's password without stopping the rest of the lobby. */
function PasswordDialog(props: {
	title: string
	onEnter: (password: string) => void
	onCancel: () => void
}) {
	const [password, setPassword] = createSignal('')
	let field: HTMLInputElement | undefined

	onMount(() => field?.focus())

	return (
		<div class='sheet' onMouseDown={props.onCancel}>
			<form
				class='sheet-card'
				onMouseDown={(event) => event.stopPropagation()}
				onSubmit={(event) => {
					event.preventDefault()
					props.onEnter(password())
				}}
			>
				<h2>{props.title}</h2>
				<p class='muted'>This room needs a password.</p>
				<input
					ref={field}
					type='password'
					value={password()}
					placeholder='Password'
					onInput={(event) => setPassword(event.currentTarget.value)}
					onKeyDown={(event) => {
						if (event.key === 'Escape') props.onCancel()
					}}
				/>
				<div class='sheet-actions'>
					<button type='button' onClick={props.onCancel}>
						Cancel
					</button>
					<button class='primary' type='submit'>
						Join
					</button>
				</div>
			</form>
		</div>
	)
}

/** A room type the list lets through, its mark lit while it does. */
function Include(props: { label: string; on: boolean; onClick: () => void }) {
	const what = () => props.label.toLowerCase()
	return (
		<button
			classList={{ off: !props.on }}
			aria-pressed={props.on}
			title={props.on ? `Hide ${what()} rooms` : `Show ${what()} rooms`}
			onClick={props.onClick}
		>
			<span class='led' classList={{ on: props.on }} />
			{props.label}
		</button>
	)
}

/**
 * The sort, with every other dropped down under it while the pointer or the
 * keyboard is on it: a platform select opens on a press, never on a hover.
 * The box holds every name in one cell, so it is as wide as the longest and
 * keeps its width when the sort changes.
 */
function SortPick(props: {
	sort: BattleSort
	onPick: (sort: BattleSort) => void
}) {
	const hover = createHover(SORT_LINGER_MS)
	return (
		<div
			class='sort-pick'
			classList={{ hover: hover.open() }}
			onPointerEnter={hover.enter}
			onPointerLeave={hover.leave}
		>
			<span class='sort-shown' aria-hidden='true'>
				<For each={SORTS}>
					{(sort) => (
						<span classList={{ on: sort.key === props.sort }}>
							{sort.label}
						</span>
					)}
				</For>
			</span>
			<Glyph id='act-expand' />
			<div class='sort-menu' role='group' aria-label='Sort by'>
				<For each={SORTS}>
					{(sort) => (
						<button
							classList={{ on: sort.key === props.sort }}
							aria-pressed={sort.key === props.sort}
							title={sort.tip}
							onClick={() => {
								hover.close()
								props.onPick(sort.key)
							}}
						>
							{sort.label}
						</button>
					)}
				</For>
			</div>
		</div>
	)
}

/**
 * The servers with rooms in the list, first to last: a click leaves one out,
 * a drag puts it somewhere else in the order.
 *
 * Folded to one mark a server until the pointer or the keyboard is on them,
 * and then drawn over the room kept free to their right, so nothing in the
 * bar moves or is covered when they open.
 *
 * Dragged by pointer events, not the platform's drag and drop: Tauri's
 * file-drop handler, on unless a window turns it off, takes that from the
 * page on Windows.
 */
function Servers(props: {
	servers: string[]
	/** How many rooms each has. */
	rooms: ReadonlyMap<string, number>
	leftOut: ReadonlySet<string>
	onToggle: (server: string) => void
	/** Called with the new order when a drag or an arrow key moves one. */
	onReorder: (servers: string[]) => void
}) {
	let fold: HTMLDivElement | undefined
	let open: HTMLDivElement | undefined
	/** Where the press began: which server, and how far along. */
	let pressed: { at: number; x: number } | null = null
	/** Whether the press travelled, so that the click ending it leaves nothing out. */
	let travelled = false
	const [dragging, setDragging] = createSignal<number | null>(null)
	const [over, setOver] = createSignal<number | null>(null)
	const hover = createHover(SERVERS_LINGER_MS)
	/**
	 * How far the open row reaches past the folded box: kept free after it, so
	 * the box wraps to the next line together with that room.
	 */
	const [reach, setReach] = createSignal(0)
	onMount(() => {
		if (!fold || !open || typeof ResizeObserver === 'undefined') return
		const [folded, row] = [fold, open]
		const watching = new ResizeObserver(() =>
			setReach(Math.max(0, row.offsetWidth - folded.offsetWidth)),
		)
		watching.observe(folded)
		watching.observe(row)
		onCleanup(() => watching.disconnect())
	})

	/** The server under a point along the row; past either end, the end one. */
	function serverAt(x: number): number {
		const chips = [...(open?.children ?? [])]
		const at = chips.findIndex((chip) => x < chip.getBoundingClientRect().right)
		return at === -1 ? chips.length - 1 : at
	}

	function travel(event: PointerEvent) {
		if (pressed === null) return
		if (!travelled && Math.abs(event.clientX - pressed.x) < DRAG_SLOP) return
		travelled = true
		setDragging(pressed.at)
		setOver(serverAt(event.clientX))
	}

	function release() {
		const from = dragging()
		const to = over()
		pressed = null
		setDragging(null)
		setOver(null)
		if (from !== null && to !== null && to !== from)
			props.onReorder(move(props.servers, from, to))
	}

	function nudge(event: KeyboardEvent, at: number) {
		const step = NUDGE[event.key]
		if (!event.altKey || step === undefined) return
		const to = at + step
		if (to < 0 || to >= props.servers.length) return
		event.preventDefault()
		const chip = event.currentTarget as HTMLElement
		props.onReorder(move(props.servers, at, to))
		// The button moves with its server, and moving it can drop the focus.
		chip.focus()
	}

	return (
		<div
			class='filter-box servers'
			classList={{ drag: dragging() !== null, hover: hover.open() }}
			style={{ 'margin-right': `${reach()}px` }}
			role='group'
			aria-label='Servers, first to last'
			onPointerEnter={hover.enter}
			onPointerLeave={hover.leave}
		>
			<span class='filter-label'>Servers</span>
			<div class='servers-fold' ref={fold}>
				<div class='servers-marks' aria-hidden='true'>
					<For each={props.servers}>
						{(server) => (
							<span
								class='led'
								classList={{ on: !props.leftOut.has(server) }}
							/>
						)}
					</For>
				</div>
				<div class='servers-open' ref={open}>
					<For each={props.servers}>
						{(server, at) => {
							const on = () => !props.leftOut.has(server)
							return (
								<button
									classList={{
										off: !on(),
										dragging: dragging() === at(),
										// The side it would land on, by the way it travels.
										before: over() === at() && at() < (dragging() ?? 0),
										after: over() === at() && at() > (dragging() ?? 0),
									}}
									aria-pressed={on()}
									title={`${on() ? 'Hide' : 'Show'} ${serverLabel(server)} rooms. Drag it, or press Alt and an arrow key, to change whose rooms come first.`}
									onClick={() => {
										if (!travelled) props.onToggle(server)
										travelled = false
									}}
									onPointerDown={(event) => {
										if (event.button !== 0) return
										pressed = { at: at(), x: event.clientX }
										travelled = false
										event.currentTarget.setPointerCapture(event.pointerId)
									}}
									onPointerMove={travel}
									onPointerUp={release}
									onPointerCancel={release}
									onKeyDown={(event) => nudge(event, at())}
								>
									<Glyph id='act-grip' />
									{serverLabel(server)}
									<span class='server-rooms'>
										{props.rooms.get(server) ?? 0}
									</span>
								</button>
							)
						}}
					</For>
				</div>
			</div>
		</div>
	)
}

/**
 * A room's median chevron, over the people in it whose status we hold.
 *
 * The host bot is not a person and its rank is whatever its account happens
 * to be, so it is left out; so is anyone the server has not sent an ADDUSER
 * for yet. Players and spectators count alike -- who is which is only known
 * inside a room.
 */
function chev(
	members: readonly string[],
	users: Record<string, UserView | undefined>,
): number | null {
	return medianChevron(
		members.flatMap((name) => {
			const who = users[name]
			return who && !who.status.bot ? who.status.rank : []
		}),
	)
}

/**
 * The room's median as one rank icon, the exact figure on hover.
 *
 * An even split lands on a half, which no icon can draw; it shows the lower
 * of the two, and the tooltip says the half.
 */
function RoomRank(props: { median: number }) {
	// Chobby numbers ranks 1-8 where the wire has 0-7; `RankIcon` does the same.
	const label = () =>
		`Median rank ${props.median + 1}. Rank counts hours played and contributor role, not skill: no rating reaches a client outside the room it is in.`
	return <Chevrons rank={Math.floor(props.median)} label={label()} />
}
