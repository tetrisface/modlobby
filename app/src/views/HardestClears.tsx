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
import { Ask } from '../components/Ask'
import { openExternal } from '../components/Linkify'
import { MapPicture } from '../components/MapPicture'
import { Segmented } from '../components/Segmented'
import { Thinking } from '../components/Thinking'
import { WatchButton } from '../components/WatchButton'
import { Glyph } from '../components/icons'
import type { EngineProgress } from '../ipc/bindings/EngineProgress'
import type { ListedClear } from '../ipc/bindings/ListedClear'
import type { Plan } from '../ipc/bindings/Plan'
import { api, describeError } from '../ipc/client'
import { tenths } from '../lib/challenge'
import {
	LOBBY,
	MODES,
	RECENT,
	listHelp,
	listLabel,
	lobbyClears,
	playedOn,
	remoteWatchStep,
	replayPage,
} from '../lib/hardest'
import { CLEAR_TILE } from '../lib/maps'
import { GAME_SECTIONS, loadOutcome, startBoxesKept } from '../lib/presets'
import type { Row } from '../lib/pve'
import { pushNotice } from '../store/chat'
import { lobby, myRoom } from '../store/lobby'
import { LoadClear, type LoadTarget } from './LoadClear'

/**
 * The hardest games won against each opponent the service keeps lists for,
 * and the lobby's own best, each one a Watch away; who won a game is on the
 * line under it.
 *
 * The service keeps one list for the last 365 days and one per calendar
 * year, and never ranks one year against another: the game changes, and the
 * hardest lobbies of 2024 were won far more often than today's at the same
 * challenge. A list holds only challenges that rest on plenty of games. The
 * lobby's list comes from its people's records, which are against the
 * lobby's own opponent only.
 */
export function HardestClears(props: {
	/** The service's name for the lobby's opponent: Raptors, Scavengers or Barbarian. */
	mode: string
	/** The people whose own best clears make the lobby's list, in the lobby's order. */
	rows: readonly Row[]
	me: string | null
}) {
	const own = () => MODES.find((mode) => mode === props.mode)
	const [picked, setPicked] = createSignal<string | null>(null)
	/** The opponent picked, else the lobby's, else the first the service knows. */
	const mode = () => picked() ?? own() ?? MODES[0]
	const [clears] = createResource(mode, (mode) => api.pveHardestClears(mode))
	/** The answer, or nothing while there is none: a failed resource throws on reading. */
	const answer = () => (clears.error ? undefined : clears())
	const lists = () => answer()?.lists ?? []
	const [chosen, setChosen] = createSignal(RECENT)
	const lobbyShown = () => chosen() === LOBBY && mode() === own()
	const list = createMemo(
		() => lists().find((held) => held.key === chosen()) ?? lists()[0],
	)
	const ours = createMemo(() => lobbyClears(props.rows))
	const periods = () => [
		{
			value: LOBBY,
			label: listLabel(LOBBY),
			title:
				mode() === own()
					? listHelp(LOBBY)
					: `This lobby’s records are against ${own() ?? 'its own opponent'} only`,
			disabled: mode() !== own(),
		},
		...lists().map((held) => ({
			value: held.key,
			label: listLabel(held.key),
			title: listHelp(held.key),
		})),
	]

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
					await api.remoteReplayApply(clear.gameId, GAME_SECTIONS),
					true,
				)
				return
			}
			if (lobby.skirmish === null) await api.skirmishOpen(null, null, null)
			said(
				clear,
				await api.skirmishRemoteReplayApply(clear.gameId, GAME_SECTIONS),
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
					disabled={lobby.engine.state === 'running' || watching() !== null}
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

	const Clears = (held: { clears: readonly ListedClear[] }) => (
		<table class='widget-table pve-table pve-clears'>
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
						>
							<td class='pve-place'>
								<span
									class='pve-rank'
									data-medal={clear.rank <= 3 ? clear.rank : undefined}
								>
									{clear.rank}
								</span>
							</td>
							<td class='num pve-challenge'>{tenths(clear.challenge)}</td>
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
								<div class='pve-map'>{clear.map ?? ''}</div>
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
					value={mode()}
					options={MODES.map((held) => ({
						value: held,
						label: held,
						title: `The hardest games won against ${held}`,
					}))}
					onChange={setPicked}
				/>
				<span class='spacer' />
				<Segmented
					label='Which list'
					value={lobbyShown() ? LOBBY : (list()?.key ?? RECENT)}
					options={periods()}
					onChange={setChosen}
				/>
			</div>
			<div class='pve-hardest-scroll'>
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
					<Match when={answer() !== undefined}>
						<p class='pve-line muted'>No hardest clears for this mode yet.</p>
					</Match>
				</Switch>
			</div>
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
				only, and holds only challenges that rest on plenty of games.
			</p>
		</div>
	)
}
