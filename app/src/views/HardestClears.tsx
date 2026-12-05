import { listen } from '@tauri-apps/api/event'
import {
	For,
	Match,
	Show,
	Switch,
	createMemo,
	createResource,
	createSignal,
	onCleanup,
	onMount,
} from 'solid-js'
import { openExternal } from '../components/Linkify'
import { Segmented } from '../components/Segmented'
import { Thinking } from '../components/Thinking'
import { WatchButton } from '../components/WatchButton'
import { Glyph } from '../components/icons'
import type { BestClear } from '../ipc/bindings/BestClear'
import type { EngineProgress } from '../ipc/bindings/EngineProgress'
import { api, describeError } from '../ipc/client'
import { tenths } from '../lib/challenge'
import {
	RECENT,
	listHelp,
	listLabel,
	playedOn,
	remoteWatchStep,
	replayPage,
	roomBest,
	winnersText,
} from '../lib/hardest'
import type { Row } from '../lib/pve'
import { pushNotice } from '../store/chat'
import { lobby } from '../store/lobby'

/**
 * The hardest games won against the room's opponent, and the room's own
 * best, each one a Watch away.
 *
 * The service keeps one list for the last 365 days and one per calendar
 * year, and never ranks one year against another: the game changes, and the
 * hardest lobbies of 2024 were won far more often than today's at the same
 * challenge. A list holds only challenges that rest on plenty of games.
 * Winners' names are in each row's tooltip.
 */
export function HardestClears(props: {
	/** The service's name for the room's mode: Raptors, Scavengers or Barbarian. */
	mode: string
	/** The people whose own best clears are shown, in the room's order. */
	rows: readonly Row[]
	me: string | null
}) {
	const [clears] = createResource(
		() => props.mode || undefined,
		(mode) => api.pveHardestClears(mode),
	)
	/** The answer, or nothing while there is none: a failed resource throws on reading. */
	const answer = () => (clears.error ? undefined : clears())
	const lists = () => answer()?.lists ?? []
	const [chosen, setChosen] = createSignal(RECENT)
	const list = createMemo(
		() => lists().find((held) => held.key === chosen()) ?? lists()[0],
	)
	const own = createMemo(() => roomBest(props.rows))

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

	const Actions = (held: { clear: BestClear }) => (
		<td class='pve-actions'>
			<WatchButton
				step={
					watching() === held.clear.gameId
						? remoteWatchStep(engine(), lobby.download)
						: null
				}
				disabled={lobby.engine.state === 'running' || watching() !== null}
				onClick={() => void watch(held.clear.gameId)}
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
		</td>
	)

	const Game = (held: { clear: BestClear }) => (
		<>
			<td class='num'>{tenths(held.clear.challenge)}</td>
			<td class='pve-map'>{held.clear.map ?? ''}</td>
			<td class='num'>{held.clear.teamSize}</td>
			<td class='pve-played'>{playedOn(held.clear.playedAt)}</td>
			<Actions clear={held.clear} />
		</>
	)

	return (
		<div class='pve-hardest'>
			<Show when={own().length > 0}>
				<h3 class='pve-subhead'>This room’s hardest clears</h3>
				<table class='widget-table pve-table pve-clears'>
					<thead>
						<tr>
							<th>Player</th>
							<th class='num'>Challenge</th>
							<th>Map</th>
							<th class='num'>Team</th>
							<th>Played</th>
							<th />
						</tr>
					</thead>
					<tbody>
						<For each={own()}>
							{(held) => (
								<tr classList={{ own: held.name === props.me }}>
									<td class='pve-name'>{held.first ? held.name : ''}</td>
									<Game clear={held.clear} />
								</tr>
							)}
						</For>
					</tbody>
				</table>
			</Show>

			<div class='pve-subhead pve-hardest-head'>
				<h3>Hardest clears</h3>
				<Show when={lists().length > 1}>
					<Segmented
						label='Which period'
						value={list()?.key ?? RECENT}
						options={lists().map((held) => ({
							value: held.key,
							label: listLabel(held.key),
							title: listHelp(held.key),
						}))}
						onChange={setChosen}
					/>
				</Show>
			</div>
			<Switch>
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
					{(shown) => (
						<table class='widget-table pve-table pve-clears'>
							<thead>
								<tr>
									<th class='num'>#</th>
									<th class='num'>Challenge</th>
									<th>Map</th>
									<th class='num'>Team</th>
									<th>Played</th>
									<th />
								</tr>
							</thead>
							<tbody>
								<For each={shown.clears}>
									{(held) => (
										<tr
											classList={{
												own:
													props.me !== null && held.winners.includes(props.me),
											}}
											title={winnersText(held.winners)}
										>
											<td class='num'>{held.rank}</td>
											<Game clear={held} />
										</tr>
									)}
								</For>
							</tbody>
						</table>
					)}
				</Match>
				<Match when={answer() !== undefined}>
					<p class='pve-line muted'>No hardest clears for this mode yet.</p>
				</Match>
			</Switch>
			<p class='pve-caption'>
				Challenge is today’s rating of the setup. Each list ranks its own period
				only, and holds only challenges that rest on plenty of games.
			</p>
		</div>
	)
}
