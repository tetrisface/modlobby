import {
	For,
	type JSX,
	Match,
	Show,
	Switch,
	createMemo,
	createSignal,
} from 'solid-js'
import { FigurePair } from '../components/FigurePair'
import { Segmented } from '../components/Segmented'
import { TabStrip } from '../components/TabStrip'
import { Thinking } from '../components/Thinking'
import type { Score } from '../ipc/bindings/Score'
import { challengePair, chance, percentRank, tenths } from '../lib/challenge'
import {
	BY_NAME,
	type Column,
	type Measure,
	type Row,
	TABS,
	TICKS,
	TOP,
	type Tab,
	bars,
	bestEffortText,
	caption,
	cascade,
	confidenceHelp,
	confidenceText,
	cell,
	columns,
	dataWindow,
	diagnosticRows,
	guides,
	headline,
	histogramHelp,
	leadingSort,
	matchHelp,
	matchLine,
	matchText,
	opponentText,
	ownPlayer,
	roster,
	sortRows,
} from '../lib/pve'
import { sticky } from '../lib/sticky'
import { HardestClears } from './HardestClears'
import { useRoom } from './room/model'

/**
 * A figure as seated, then with every seat taken, the way the room's row
 * writes it; `absent` where the service gave none.
 */
function paired(
	now: number | null,
	full: number | null | undefined,
	format: (value: number) => string,
	absent: string,
): JSX.Element {
	return now == null ? (
		absent
	) : (
		<FigurePair parts={challengePair(now, full ?? null, format)} />
	)
}

const MEASURES = [
	{
		value: 'count',
		label: 'count',
		title: 'How many eligible games were played at each challenge score',
	},
	{
		value: 'winrate',
		label: 'win rate',
		title: 'How often human teams won the games at each challenge score',
	},
] as const

/**
 * The in-game widget's whole panel, in the lobby.
 *
 * The widget cannot be kept working, so this is where its view lives on: the
 * same five figures, the histogram with your clears over everyone's games,
 * the data window, the match evidence, and each person's record under the
 * widget's four tabs, with its Diagnostics as a fifth. Nothing moves when a
 * control is used: every view scrolls inside one box, sized for the biggest
 * record tab with everyone in it, so spectator rows and tab changes never
 * resize the card.
 */
export function PveStats(props: {
	score: Score | null | undefined
	waiting: boolean
	failure: string | null
	/** Who is in the room now, bots aside, as the service is told. */
	present: readonly string[]
	/** Who was in it when `score` was asked for. */
	asked: readonly string[]
	onClose: () => void
}) {
	const room = useRoom()
	/** The record tabs, plus the widget's Diagnostics as a view of its own. */
	const [view, setView] = createSignal<Tab | 'diagnostics'>('achievements')
	/** The hardest clears, laid over the panel while on. */
	const [board, setBoard] = createSignal(false)
	const [tab, setTab] = createSignal<Tab>('achievements')
	/** The column clicked, while one has been since the tab opened. */
	const [chosen, setChosen] = createSignal<number | typeof BY_NAME | null>(null)
	const [descending, setDescending] = createSignal(true)
	/** Watchers' records under the players, kept across openings and restarts. */
	const [spectatorsHeld, setSpectators] = sticky<boolean>(
		'pve.spectators',
		false,
	)
	const spectators = () => spectatorsHeld() === true
	/** What the histogram's bars measure, kept from one opening to the next. */
	const [held, setMeasure] = sticky<Measure>('pve.measure', 'count')
	const measure = (): Measure => (held() === 'winrate' ? 'winrate' : 'count')

	const ai = () => props.score?.aiType ?? ''
	/** The header's name for the opponent: the family when it is not the mode's usual one. */
	const opponent = () => (props.score ? opponentText(props.score) : '')
	const me = () => (props.score ? ownPlayer(props.score, room.me()) : undefined)

	/** The histogram bar under the pointer, which the reading lines follow. */
	const [hovered, setHovered] = createSignal<number | null>(null)
	/**
	 * The score the chart and its caption speak for: every seat taken, the
	 * figure in full colour beside the muted seated one above them.
	 */
	const lead = createMemo(() => (props.score ? headline(props.score) : null))
	const shown = createMemo(() => {
		const score = lead()
		return score ? bars(score, me(), measure()) : []
	})
	const reading = () => {
		const at = hovered()
		return at === null ? null : guides(shown(), at)
	}
	const cols = createMemo(() =>
		props.score ? columns(tab(), props.score) : [],
	)
	/** Every record tab's columns, which the sizer lays out in one place. */
	const everyTab = createMemo(() => {
		const score = props.score
		return score ? TABS.map((held) => columns(held.key, score)) : []
	})
	/** Seated people and watchers, in the order the service listed them. */
	const split = createMemo(() => {
		const users = room.users()
		const watching = (name: string) =>
			users[name]?.battleStatus?.player === false
		const all = props.score
			? roster(props.score, props.present, props.asked)
			: []
		return {
			players: all.filter((row) => !watching(row.name)),
			watchers: all.filter((row) => watching(row.name)),
		}
	})

	const sort = createMemo(
		() =>
			chosen() ??
			leadingSort(
				tab(),
				ai(),
				[...split().players, ...split().watchers],
				cols(),
			),
	)

	const pick = (next: Tab | 'diagnostics') => {
		setView(next)
		if (next === 'diagnostics') return
		setTab(next)
		setChosen(null)
		setDescending(true)
	}
	const sortBy = (by: number | typeof BY_NAME) => {
		if (sort() === by) setDescending(!descending())
		else setDescending(by !== BY_NAME)
		setChosen(by)
	}
	const mark = (by: number | typeof BY_NAME) =>
		sort() === by ? (descending() ? 'descending' : 'ascending') : 'none'

	/** Seated people and watchers, each sorted the same way. */
	const groups = createMemo(() => {
		const order = (held: Row[]) =>
			sortRows(held, cols(), sort(), descending(), cascade(tab(), ai()))
		return {
			players: order(split().players),
			watchers: order(split().watchers),
		}
	})

	/** Under a figure's explanation, once it has two: which is which. */
	const seats = () => {
		const full = props.score?.full
		if (!full) return ''
		const seated = props.score?.seated
		const now =
			seated == null ? 'as seated now' : `with the ${seated} seated now`
		return `\n\nThe muted figure is the room ${now}; the other, with all ${full.players} seats taken.`
	}

	/** The setting served is not this room's own, so its columns carry a mark. */
	const inexact = () => {
		const source = props.score?.setup?.source
		return !!source && source !== 'exact'
	}

	const Figure = (held: {
		label: string
		value: JSX.Element
		help: string
		class?: string
	}) => (
		<div class='pve-metric' title={held.help}>
			<span class='pve-label'>{held.label}</span>
			<span class={`pve-figure ${held.class ?? ''}`}>{held.value}</span>
		</div>
	)

	const Heads = (held: { columns: Column[] }) => (
		<tr>
			<th aria-sort={mark(BY_NAME)}>
				<button type='button' class='sort-head' onClick={() => sortBy(BY_NAME)}>
					Player
					<span class='sort-mark' aria-hidden='true'>
						{sort() === BY_NAME ? (descending() ? '↓' : '↑') : ''}
					</span>
				</button>
			</th>
			<For each={held.columns}>
				{(column, index) => (
					<th
						class='num'
						classList={{ 'pve-setup': column.setup }}
						aria-sort={mark(index())}
						title={column.help}
					>
						{/* The mark leads, so it rides a wrapped label's first line. */}
						<button
							type='button'
							class='sort-head'
							onClick={() => sortBy(index())}
						>
							<span class='sort-mark' aria-hidden='true'>
								{sort() === index() ? (descending() ? '↓' : '↑') : ''}
							</span>
							{column.label}
							{inexact() && column.setup ? '*' : ''}
						</button>
					</th>
				)}
			</For>
		</tr>
	)

	const Table = (held: { rows: Row[]; columns: Column[]; empty: string }) => (
		<Show
			when={held.rows.length > 0}
			fallback={
				<tr class='pve-empty'>
					<td colspan={held.columns.length + 1}>{held.empty}</td>
				</tr>
			}
		>
			<For each={held.rows}>
				{(row) => (
					<tr classList={{ own: row.name === room.me() }}>
						<td class='pve-name'>{row.name}</td>
						<For each={held.columns}>
							{(column) => (
								<td class='num' classList={{ 'pve-setup': column.setup }}>
									{/* Still dots where a newcomer's figures will land,
									    while there is an ask to land them. */}
									<Show
										when={row.pending && !props.failure}
										fallback={row.player ? cell(column.value(row.player)) : ''}
									>
										<Thinking still title={`asking for ${row.name}’s record`} />
									</Show>
								</td>
							)}
						</For>
					</tr>
				)}
			</For>
		</Show>
	)

	/** A record table's body: the players, then the watchers when asked for. */
	const Body = (held: {
		columns: Column[]
		groups: { players: Row[]; watchers: Row[] }
		spectators: boolean
	}) => (
		<tbody>
			<Table
				rows={held.groups.players}
				columns={held.columns}
				empty='No player records'
			/>
			<Show when={held.spectators && held.groups.watchers.length > 0}>
				<tr class='pve-group'>
					<td colspan={held.columns.length + 1}>Spectators</td>
				</tr>
				<Table
					rows={held.groups.watchers}
					columns={held.columns}
					empty='No spectator records'
				/>
			</Show>
		</tbody>
	)

	return (
		<div class='sheet' onMouseDown={props.onClose}>
			<div
				class='sheet-card pve-stats'
				onMouseDown={(event) => event.stopPropagation()}
			>
				<header class='ed-head'>
					<h2>
						PvE stats <span class='muted'>{opponent()}</span>
					</h2>
					<span class='spacer' />
					<button
						type='button'
						classList={{ on: board() }}
						aria-pressed={board()}
						title='The hardest games won against each opponent, and this lobby’s own, each with its replay'
						onClick={() => setBoard(!board())}
					>
						Leaderboard
					</button>
					<button
						type='button'
						classList={{ on: spectators() }}
						title='Records of the people watching, under the players'
						onClick={() => setSpectators(!spectators())}
					>
						Spectators
					</button>
					<button type='button' onClick={props.onClose}>
						Close
					</button>
				</header>

				{/* The leaderboard lies over the panel, which stays laid out
				    beneath it, so the card keeps its size either way. */}
				<div class='pve-under' classList={{ board: board() }}>
					<div class='pve-page'>
						<Show
							when={props.score}
							fallback={
								<Show
									when={!props.waiting && props.failure}
									fallback={
										<Thinking still title='asking how hard this setup is' />
									}
								>
									{(why) => <p class='muted'>Unavailable: {why()}</p>}
								</Show>
							}
						>
							{(score) => (
								<>
									<div class='pve-summary'>
										<Figure
											label='Win chance'
											value={paired(
												score().winChance,
												score().full?.winChance,
												chance,
												'—',
											)}
											help={`Estimated chance a representative current BAR human team wins this map and setup. The people in this room are not part of that estimate.${seats()}`}
										/>
										<Figure
											label='Challenge'
											value={paired(
												score().challenge,
												score().full?.challenge,
												tenths,
												'Unplaced',
											)}
											help={`Difficulty on a 0-34 scale, rated for a room of regular players, so it does not depend on who usually plays the setup; higher is harder. The win chance is for the average room that plays this setup. Harder than is its place among played games.${seats()}`}
										/>
										<Figure
											label='Harder than'
											value={paired(
												score().percentile,
												score().full?.percentile,
												percentRank,
												'Unplaced',
											)}
											help={`Share of eligible played ${ai()} games whose setup had a lower Challenge than this one. A relative placement, not the Challenge score itself.${seats()}`}
										/>
										<Figure
											label='Confidence'
											value={confidenceText(score())}
											help={confidenceHelp(score(), ai())}
											class={
												score().confidence
													? `confidence-${score().confidence!.level}`
													: ''
											}
										/>
										<Figure
											label='Match'
											value={matchText(score())}
											help={matchHelp(score())}
											class={
												score().matched.status === 'exact'
													? 'exact'
													: bestEffortText(score())
														? 'best-effort'
														: ''
											}
										/>
									</div>

									<Show when={score().histogram.length > 0}>
										<div class='pve-hist'>
											<div
												class='pve-bars'
												classList={{ rate: measure() === 'winrate' }}
												onMouseLeave={() => setHovered(null)}
											>
												<Show when={measure() === 'winrate'}>
													<i class='pve-half' />
													<Show
														when={
															lead()?.winChance != null &&
															lead()?.challenge != null
														}
													>
														<i
															class='pve-predicted'
															style={{
																left: `${(Math.min(lead()!.challenge!, TOP) / TOP) * 100}%`,
																bottom: `${lead()!.winChance! * 100}%`,
															}}
														/>
													</Show>
												</Show>
												<For each={shown()}>
													{(bar, index) => (
														<div
															class='pve-bar'
															classList={{
																current: bar.current,
																// Near an edge the panel opens inward, so it is never
																// cut off by the card.
																start: bar.left + bar.width / 2 < 1 / 3,
																end: bar.left + bar.width / 2 > 2 / 3,
															}}
															style={{
																left: `${bar.left * 100}%`,
																width: `${bar.width * 100}%`,
															}}
															onMouseEnter={() => setHovered(index())}
														>
															<i
																class='pop'
																style={{
																	height: `${bar.popHeight}%`,
																	'--sure': bar.sure,
																}}
															/>
															<Show when={bar.ownHeight > 0}>
																<i
																	class='own'
																	style={{ height: `${bar.ownHeight}%` }}
																/>
															</Show>
															{/* The bin's place on the axis, over the ticks while
													    hovered, then the widget's panel below the axis:
													    instant and styled, unlike a native title. */}
															<span class='pve-at'>{bar.mid}</span>
															<span class='pve-tip' role='tooltip'>
																{bar.help}
															</span>
														</div>
													)}
												</For>
												{/* Reading lines for the hovered bar: from each of its
										    bars' tops to the quieter edge, the value written there. */}
												<Show when={reading()}>
													{(read) => (
														<For each={read().lines}>
															{(line) => (
																<div
																	class='pve-guide'
																	classList={{
																		own: line.own,
																		below: line.below,
																		right: read().side === 'right',
																	}}
																	style={{
																		left: `${read().from * 100}%`,
																		width: `${(read().to - read().from) * 100}%`,
																		bottom: `${line.height}%`,
																	}}
																>
																	<span>{line.text}</span>
																</div>
															)}
														</For>
													)}
												</Show>
											</div>
											<div class='pve-scale'>
												<For each={TICKS}>
													{(at) => (
														<span
															class='pve-tick'
															style={{ left: `${(at / TOP) * 100}%` }}
														>
															{at}
														</span>
													)}
												</For>
											</div>
											<div class='pve-legend-row'>
												<div
													class='pve-legend'
													title={histogramHelp(lead()!, me(), measure())}
												>
													<Show
														when={measure() === 'winrate'}
														fallback={
															<>
																<span>
																	<i class='pve-swatch pop' />
																	Everyone's played games
																</span>
																<span>
																	<i class='pve-swatch own' />
																	Your clears
																</span>
															</>
														}
													>
														<span>
															<i class='pve-swatch pop' />
															Human win rate
														</span>
														<Show
															when={
																(me()?.accomplishments.challenges.playHistogram
																	.length ?? 0) > 0
															}
														>
															<span>
																<i class='pve-swatch own' />
																Your win rate
															</span>
														</Show>
														<Show
															when={
																lead()?.winChance != null &&
																lead()?.challenge != null
															}
														>
															<span>
																<i class='pve-swatch predicted' />
																Predicted
															</span>
														</Show>
													</Show>
													<span>
														<i class='pve-swatch current' />
														Current
													</span>
												</div>
												<Segmented
													label='Bar height'
													value={measure()}
													options={MEASURES}
													onChange={setMeasure}
												/>
											</div>
											<p class='pve-caption'>{caption(lead()!, me())}</p>
										</div>
									</Show>

									<Show when={dataWindow(score())}>
										{(window) => (
											<div
												class='pve-line'
												title='The games the service rests on: the oldest to how long ago the newest was played. Games after that are not part of these numbers yet.'
											>
												<span class='pve-label'>Data</span>
												<span>{window()}</span>
											</div>
										)}
									</Show>
									<Show when={matchLine(score())}>
										{(line) => <p class='pve-line muted'>{line()}</p>}
									</Show>
									<Show when={bestEffortText(score())}>
										{(text) => <p class='pve-line warn'>{text()}</p>}
									</Show>

									<section class='pve-players'>
										<TabStrip
											tabs={[
												...TABS.map((held) => ({ ...held })),
												{
													key: 'diagnostics',
													label: 'Diagnostics',
													title:
														'Field differences, request coverage, match details and ids',
												},
											]}
											active={view()}
											onSelect={(key) => pick(key as Tab | 'diagnostics')}
										/>
										<div class='pve-frame'>
											{/* Every record tab with everyone in it, laid out but never
									    seen: the frame takes the biggest one's size up front, so
									    no tab or spectator row resizes it later. */}
											<div class='pve-sizer' aria-hidden='true'>
												<For each={everyTab()}>
													{(tabColumns) => (
														<table class='widget-table pve-table'>
															<thead>
																<Heads columns={tabColumns} />
															</thead>
															<Body
																columns={tabColumns}
																groups={split()}
																spectators
															/>
														</table>
													)}
												</For>
											</div>
											<div class='pve-scroll'>
												<Switch
													fallback={
														<table class='widget-table pve-table'>
															<thead>
																<Heads columns={cols()} />
															</thead>
															<Body
																columns={cols()}
																groups={groups()}
																spectators={spectators()}
															/>
														</table>
													}
												>
													<Match when={view() === 'diagnostics'}>
														<div class='pve-diag'>
															<For each={diagnosticRows(score())}>
																{(row) => (
																	<div class='pve-diag-row'>
																		<span class='pve-label'>{row.label}</span>
																		<span>{row.value}</span>
																	</div>
																)}
															</For>
															<Show when={score().matched.diffs.length > 0}>
																<table class='widget-table pve-table pve-diffs'>
																	<thead>
																		<tr>
																			<th>Field</th>
																			<th>Current</th>
																			<th>
																				{score().matched.method ===
																				'raw_fallback'
																					? 'Fallback'
																					: 'Similar'}
																			</th>
																		</tr>
																	</thead>
																	<tbody>
																		<For each={score().matched.diffs}>
																			{(diff) => (
																				<tr>
																					<td>{diff.column}</td>
																					<td>{diff.current}</td>
																					<td>{diff.closest}</td>
																				</tr>
																			)}
																		</For>
																	</tbody>
																</table>
															</Show>
														</div>
													</Match>
												</Switch>
											</div>
										</div>
									</section>
								</>
							)}
						</Show>
					</div>
					<Show when={board()}>
						<div class='pve-board'>
							<HardestClears
								mode={ai()}
								family={props.score?.aiFamily ?? null}
								rows={[
									...groups().players,
									...(spectators() ? groups().watchers : []),
								]}
								me={room.me()}
								game={room.battle()?.gameName ?? null}
							/>
						</div>
					</Show>
				</div>
			</div>
		</div>
	)
}
