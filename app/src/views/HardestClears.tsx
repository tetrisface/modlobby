import { listen } from '@tauri-apps/api/event'
import {
	For,
	Match,
	Show,
	Switch,
	createEffect,
	createMemo,
	createResource,
	createSignal,
	onCleanup,
	onMount,
} from 'solid-js'
import { Ask } from '../components/Ask'
import { openExternal } from '../components/Linkify'
import { MapPicture } from '../components/MapPicture'
import { Segmented } from '../components/Segmented'
import { Select } from '../components/Select'
import { Thinking } from '../components/Thinking'
import { WatchButton } from '../components/WatchButton'
import { Glyph } from '../components/icons'
import type { ClearSetup } from '../ipc/bindings/ClearSetup'
import type { EngineProgress } from '../ipc/bindings/EngineProgress'
import type { ListedClear } from '../ipc/bindings/ListedClear'
import type { Plan } from '../ipc/bindings/Plan'
import { api, describeError } from '../ipc/client'
import { tenths } from '../lib/challenge'
import { progressHelp, progressText } from '../lib/familyProgress'
import { fitCount } from '../lib/fold'
import {
	LOBBY,
	MONTH,
	type Opponent,
	RECENT,
	SKIRMISH,
	type ShownClear,
	listHelp,
	listLabel,
	lobbyClears,
	opponentKey,
	opponents,
	ownFamily,
	playedOn,
	remoteWatchStep,
	replayPage,
	tierHelp,
	tierMark,
} from '../lib/hardest'
import { CLEAR_TILE } from '../lib/maps'
import { CLEAR_SECTIONS, loadOutcome, startBoxesKept } from '../lib/presets'
import type { Row } from '../lib/pve'
import { pushNotice } from '../store/chat'
import { lobby, myRoom } from '../store/lobby'
import { ClearSetupCard } from './ClearSetupCard'
import { LoadClear, type LoadTarget } from './LoadClear'

/** The Earlier menu's width before it is first drawn, in rem. */
const EARLIER_REM = 5

/** The opponents on tabs; the rarer ones past them are under Others. */
const OPPONENT_TABS = 15

/**
 * The hardest games won against each opponent the service keeps lists for,
 * and the lobby's own best, each one a Watch away; who won a game is on the
 * line under it.
 *
 * The service keeps one list for the last 365 days and one per calendar
 * year, and never ranks one year against another: the game changes, and the
 * hardest lobbies of 2024 were won far more often than today's at the same
 * challenge. Each skirmish AI has lists of its own: the busy ones first on
 * tabs, the rarer past the fifteenth under Others, and one with no win chance
 * yet says how far it is from one. A challenge that rests on fewer games says so. The
 * lobby's list comes from its people's records, which are against the
 * lobby's own opponent only.
 */
export function HardestClears(props: {
	/** The service's name for the lobby's opponent: Raptors, Scavengers or Barbarian. */
	mode: string
	/** The lobby's AI family when the service named one (`SMRTBARb`). */
	family?: string | null
	/** The people whose own best clears make the lobby's list, in the lobby's order. */
	rows: readonly Row[]
	me: string | null
	/** The room's game, whose option table words a clear's settings. */
	game?: string | null
}) {
	// The skirmish answer names its families, so it decides the tabs whatever is shown.
	const [skirmish] = createResource(() => api.pveHardestClears(SKIRMISH))
	const all = createMemo(() =>
		opponents(skirmish.error ? [] : (skirmish()?.families ?? [])),
	)
	const own = () =>
		all().find((held) => held.key === opponentKey(props.mode, props.family)) ??
		all().find((held) => held.key === props.mode)
	const [picked, setPicked] = createSignal<string | null>(null)
	/** The opponent picked, else the lobby's, else the first the service knows. */
	const opponent = (): Opponent =>
		all().find((held) => held.key === picked()) ??
		own() ??
		all()[0] ?? {
			key: 'Raptors',
			mode: 'Raptors',
			family: ownFamily('Raptors'),
			label: 'Raptors',
		}
	const tabs = () => all().slice(0, OPPONENT_TABS)
	const others = () => all().slice(OPPONENT_TABS)
	const otherShown = () => others().some((held) => held.key === opponent().key)
	const mode = () => opponent().mode
	const [clears] = createResource(mode, (mode) => api.pveHardestClears(mode))
	/** The answer, or nothing while there is none: a failed resource throws on reading. */
	const answer = () => (clears.error ? undefined : clears())
	const family = () =>
		answer()?.families.find((held) => held.family === opponent().family)
	/** The family's lists; a service from before families has the mode's own only. */
	const lists = () =>
		family()?.lists ??
		(opponent().family === ownFamily(mode()) ? (answer()?.lists ?? []) : [])
	const progress = () => family()?.progress ?? null
	const [chosen, setChosen] = createSignal(MONTH)
	const lobbyShown = () => chosen() === LOBBY && opponent().key === own()?.key
	const list = createMemo(
		() => lists().find((held) => held.key === chosen()) ?? lists()[0],
	)
	// Rows are tagged against the lobby's own opponent, not the mode's usual one.
	const ours = createMemo(() =>
		lobbyClears(props.rows, props.mode, props.family ?? ownFamily(props.mode)),
	)
	/** The years' lists, newest first: those past the row's room fold into one menu. */
	const years = () =>
		lists().filter((held) => held.key !== MONTH && held.key !== RECENT)
	const [kept, setKept] = createSignal(Number.POSITIVE_INFINITY)
	const folded = () => years().slice(kept())
	const foldedShown = () =>
		!lobbyShown() && folded().some((held) => held.key === list()?.key)
	const periods = () => [
		{
			value: LOBBY,
			label: listLabel(LOBBY),
			title:
				opponent().key === own()?.key
					? listHelp(LOBBY)
					: `This lobby’s records are against ${own()?.label ?? 'its own opponent'} only`,
			disabled: opponent().key !== own()?.key,
		},
		...lists()
			.filter((held) => !folded().includes(held))
			.map((held) => ({
				value: held.key,
				label: listLabel(held.key),
				title: listHelp(held.key),
			})),
	]

	// Measured as the nav's tabs are (`lib/fold`): a year keeps the width it
	// was last drawn at, and one never drawn is as wide as the widest year.
	let periodRow!: HTMLDivElement
	let earlier: HTMLSelectElement | undefined
	const widths = new Map<string, number>()
	function fit() {
		const choice = periodRow.querySelector<HTMLElement>('.choice')
		if (!choice) return
		const shown = periods()
		const buttons = choice.querySelectorAll<HTMLElement>('button')
		shown.forEach((period, at) => {
			const width = buttons[at]?.offsetWidth
			if (width) widths.set(period.value, width)
		})
		const keys = years().map((held) => held.key)
		const widest = Math.max(0, ...keys.map((key) => widths.get(key) ?? 0))
		const drawnYears = shown
			.filter((period) => keys.includes(period.value))
			.reduce((sum, period) => sum + (widths.get(period.value) ?? 0), 0)
		const rem =
			parseFloat(getComputedStyle(document.documentElement).fontSize) || 16
		const gap = parseFloat(getComputedStyle(periodRow).columnGap) || 0
		setKept(
			fitCount(
				keys.map((key) => widths.get(key) ?? widest),
				periodRow.clientWidth - (choice.offsetWidth - drawnYears),
				0,
				(earlier?.offsetWidth || EARLIER_REM * rem) + gap,
			),
		)
	}
	createEffect(fit)
	onMount(() => {
		void document.fonts?.ready.then(fit)
		if (typeof ResizeObserver === 'undefined') return
		const watching = new ResizeObserver(fit)
		watching.observe(periodRow)
		onCleanup(() => watching.disconnect())
	})

	// A Watch is the replay from BAR's archive, then its engine, game and map.
	const [watching, setWatching] = createSignal<string | null>(null)
	const [engine, setEngine] = createSignal<EngineProgress | null>(null)
	onMount(() => {
		const pending = listen<EngineProgress>('engine-download', (event) =>
			setEngine(event.payload),
		)
		onCleanup(() => void pending.then((unlisten) => unlisten()))
	})
	async function watch(gameId: string) {
		if (watching() !== null) return
		setEngine(null)
		setWatching(gameId)
		try {
			await api.playRemoteReplay(gameId)
		} catch (error) {
			pushNotice('warning', describeError(error))
		} finally {
			setWatching(null)
		}
	}

	// A listed clear's setup, beside the pointer while it rests on the row.
	const [catalogue] = createResource(
		() => props.game ?? undefined,
		(game) => api.gameModOptions(game).catch(() => []),
	)
	const [peek, setPeek] = createSignal<{
		setup: ClearSetup
		top: number
		x: number
	} | null>(null)

	// A Load is the replay from BAR's archive too, read for its setup.
	const [loading, setLoading] = createSignal<string | null>(null)
	const [naming, setNaming] = createSignal<ListedClear | null>(null)
	const noLobby = () =>
		myRoom() === undefined ? 'You are not in a BAR lobby' : null
	const said = (clear: ListedClear, plan: Plan, spads: boolean) => {
		pushNotice('info', `${clear.map ?? 'game'}: ${loadOutcome(plan, spads)}`)
		if (plan.startBoxesUnsent) pushNotice('warning', startBoxesKept(spads))
	}
	async function load(clear: ListedClear, target: LoadTarget) {
		if (target === 'preset') return void setNaming(clear)
		setLoading(clear.gameId)
		try {
			if (target === 'lobby') {
				said(
					clear,
					await api.remoteReplayApply(clear.gameId, CLEAR_SECTIONS),
					true,
				)
				return
			}
			if (lobby.skirmish === null) await api.skirmishOpen(null, null, null)
			said(
				clear,
				await api.skirmishRemoteReplayApply(clear.gameId, CLEAR_SECTIONS),
				false,
			)
			location.hash = '#/skirmish'
		} catch (error) {
			pushNotice('warning', `load: ${describeError(error)}`)
		} finally {
			setLoading(null)
		}
	}
	async function keep(clear: ListedClear, name: string) {
		setNaming(null)
		setLoading(clear.gameId)
		try {
			await api.remoteReplayToPreset(clear.gameId, name)
			pushNotice('info', `saved ${name}; it is under Presets in the room`)
		} catch (error) {
			pushNotice('warning', `save: ${describeError(error)}`)
		} finally {
			setLoading(null)
		}
	}

	const Actions = (held: { clear: ListedClear }) => (
		<td class='pve-actions'>
			<div>
				<WatchButton
					step={
						watching() === held.clear.gameId
							? remoteWatchStep(engine(), lobby.download)
							: null
					}
					disabled={watching() !== null}
					onClick={() => void watch(held.clear.gameId)}
				/>
				<LoadClear
					loading={loading() === held.clear.gameId}
					disabled={loading() !== null}
					noLobby={noLobby()}
					onLoad={(target) => void load(held.clear, target)}
				/>
				<Show when={replayPage(held.clear.gameId)}>
					{(page) => (
						<button
							type='button'
							class='link-button'
							title='This replay on beyondallreason.info'
							aria-label='Open the replay page'
							onClick={() => void openExternal(page())}
						>
							<Glyph id='act-external' />
						</button>
					)}
				</Show>
			</div>
		</td>
	)

	const Clears = (held: { clears: readonly ShownClear[] }) => (
		<table
			class='widget-table pve-table pve-clears'
			onMouseLeave={() => setPeek(null)}
		>
			<thead>
				<tr>
					<th class='pve-place'>#</th>
					<th class='num'>Challenge</th>
					<th />
					<th>Players</th>
					<th class='num'>Team</th>
					<th>Played</th>
					<th />
				</tr>
			</thead>
			<tbody>
				<For each={held.clears}>
					{(clear) => (
						<tr
							classList={{
								own: props.me !== null && clear.winners.includes(props.me),
							}}
							onMouseEnter={(event) => {
								const setup = clear.setup
								setPeek(
									setup && {
										setup,
										top: event.currentTarget.getBoundingClientRect().top,
										x: event.clientX,
									},
								)
							}}
						>
							<td class='pve-place'>
								<span
									class='pve-rank'
									data-medal={clear.rank <= 3 ? clear.rank : undefined}
								>
									{clear.rank}
								</span>
							</td>
							<td class='num pve-challenge'>
								{tenths(clear.challenge)}
								<Show when={tierMark(clear.confidenceLevel)}>
									{(mark) => (
										<span
											class='pve-tier'
											data-tier={mark()}
											title={tierHelp(mark())}
										>
											{mark()}
										</span>
									)}
								</Show>
							</td>
							<td class='pve-thumb'>
								<MapPicture
									mapName={clear.map ?? ''}
									width={CLEAR_TILE.width}
									height={CLEAR_TILE.height}
									lazy
								/>
							</td>
							<td class='pve-game'>
								<div class='pve-winners'>
									<For each={clear.winners}>
										{(name, index) => (
											<>
												{index() > 0 ? ' · ' : ''}
												<span classList={{ me: name === props.me }}>
													{name}
												</span>
											</>
										)}
									</For>
								</div>
								<div class='pve-map'>
									{clear.map ?? ''}
									<Show when={clear.aiFamily}>
										{(other) => <span class='pve-family'> · {other()}</span>}
									</Show>
								</div>
							</td>
							<td class='num'>{clear.teamSize}</td>
							<td class='pve-played'>{playedOn(clear.playedAt)}</td>
							<Actions clear={clear} />
						</tr>
					)}
				</For>
			</tbody>
		</table>
	)

	return (
		<div class='pve-hardest'>
			<div class='pve-hardest-head'>
				<Segmented
					label='Which opponent'
					value={opponent().key}
					options={tabs().map((held) => ({
						value: held.key,
						label: held.label,
						title: `The hardest games won against ${held.label}`,
					}))}
					onChange={setPicked}
				/>
				<Show when={others().length > 0}>
					<Select
						aria-label='Other opponents'
						title='The rarer AIs, each with its own lists once it has a win chance'
						classList={{ on: otherShown() }}
						value={otherShown() ? opponent().key : ''}
						onChange={(event) => setPicked(event.currentTarget.value || null)}
					>
						<option value='' disabled>
							Others
						</option>
						<For each={others()}>
							{(held) => <option value={held.key}>{held.label}</option>}
						</For>
					</Select>
				</Show>
			</div>
			<div class='pve-hardest-head' ref={periodRow}>
				<Segmented
					label='Which list'
					value={lobbyShown() ? LOBBY : (list()?.key ?? RECENT)}
					options={periods()}
					onChange={setChosen}
				/>
				<Show when={folded().length > 0}>
					<Select
						ref={earlier}
						aria-label='Earlier years'
						title='The years the row has no room for'
						classList={{ on: foldedShown() }}
						value={foldedShown() ? (list()?.key ?? '') : ''}
						onChange={(event) => setChosen(event.currentTarget.value)}
					>
						<option value='' disabled>
							Earlier
						</option>
						<For each={folded()}>
							{(held) => (
								<option value={held.key}>{listLabel(held.key)}</option>
							)}
						</For>
					</Select>
				</Show>
			</div>
			<div class='pve-hardest-scroll' onScroll={() => setPeek(null)}>
				<Switch>
					<Match when={lobbyShown()}>
						<Show
							when={ours().length > 0}
							fallback={
								<p class='pve-line muted'>
									Nobody in this lobby has a clear on record yet.
								</p>
							}
						>
							<Clears clears={ours()} />
						</Show>
					</Match>
					<Match when={clears.loading}>
						<p class='pve-line'>
							<Thinking title='asking for the hardest clears' />
						</p>
					</Match>
					<Match when={clears.error}>
						<p class='pve-line muted'>
							The hardest clears are unavailable right now.
						</p>
					</Match>
					<Match when={list()} keyed>
						{(shown) => <Clears clears={shown.clears} />}
					</Match>
					<Match when={progress() && progressText(progress()!)}>
						<p class='pve-line muted' title={progressHelp(progress()!)}>
							{progressText(progress()!)}
						</p>
					</Match>
					<Match when={answer() !== undefined}>
						<p class='pve-line muted'>
							No hardest clears for this opponent yet.
						</p>
					</Match>
				</Switch>
			</div>
			<Show when={peek()}>
				{(held) => (
					<ClearSetupCard
						setup={held().setup}
						catalogue={catalogue() ?? []}
						mode={mode()}
						top={held().top}
						x={held().x}
					/>
				)}
			</Show>
			<Show when={naming()}>
				{(clear) => (
					<Ask
						title='Save as preset'
						hint={`The map, the settings, the room size, the start boxes and the AIs of this game on ${clear().map ?? 'its map'}.`}
						initial={`${clear().map ?? 'Game'} ${playedOn(clear().playedAt)}`}
						confirm='Save'
						onCancel={() => setNaming(null)}
						onAnswer={(name) => void keep(clear(), name)}
					/>
				)}
			</Show>
			<p class='pve-caption'>
				Challenge is today’s rating of the setup. Each list ranks its own period
				only; medium and low mark challenges that rest on fewer games.
			</p>
		</div>
	)
}
