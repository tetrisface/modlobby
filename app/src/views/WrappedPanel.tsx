import { A } from '@solidjs/router'
import { convertFileSrc } from '@tauri-apps/api/core'
import {
	For,
	Index,
	type JSX,
	Match,
	Show,
	Switch,
	createEffect,
	createMemo,
	createResource,
	createSignal,
	onCleanup,
	onMount,
	untrack,
} from 'solid-js'
import { Portal } from 'solid-js/web'
import { PressAsk } from '../components/PressAsk'
import { EngineButton } from '../components/EngineButton'
import type { BattleStages } from '../ipc/bindings/BattleStages'
import type { FootageMoment } from '../ipc/bindings/FootageMoment'
import type { FootageNeeds } from '../ipc/bindings/FootageNeeds'
import type { WrappedPick } from '../ipc/bindings/WrappedPick'
import type { WrappedSeason } from '../ipc/bindings/WrappedSeason'
import { mb } from '../lib/download'
import { IS_WINDOWS } from '../lib/platform'
import { BUILD_MS, orbit } from '../lib/wrapped/commanders.mjs'
import { type Clip, battleClip } from '../lib/wrapped/clip'
import { clipWays, videoFile } from '../lib/wrapped/encoding'
import { type Material, makeFilm } from '../lib/wrapped/film'
import {
	type BattleStage,
	type Working,
	about,
	doneOf,
	stagesOf,
	timeLeft,
} from '../lib/wrapped/generation'
import { saveCard, saveFilm } from '../lib/wrapped/save'
import {
	clock,
	count,
	filmSeconds,
	plural,
	victories,
	victoryAt,
} from '../lib/wrapped/season'
import {
	type Player,
	addOrders,
	askEngines,
	barServer,
	battleStages,
	begunOf,
	cancelSave,
	deleteFootage,
	engines,
	fetching,
	filmBattles,
	filmedAll,
	filming,
	footageBytes,
	footageNeeds,
	footageOf,
	goesOn,
	madeOf,
	makeVideo,
	markSeen,
	markWatched,
	missingOrders,
	openYear,
	openedOf,
	ordersOf,
	pauseGeneration,
	save,
	saving,
	savingOf,
	seasonOf,
	settle,
	unseenOf,
	watchedOf,
	yearOf,
} from '../store/wrapped'
import { type Playback, WrappedFilm, pauseVideo } from './WrappedFilm'
import { SaveStatus, Victory } from './WrappedVictory'
import './wrapped.css'

const month = 'Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec'.split(' ')
const day = (s: string) =>
	`${Number(s.slice(8))} ${month[Number(s.slice(5, 7)) - 1]}`

type Replays = { watch: (id: string) => void; watching: boolean }

export function WrappedPanel(props: Replays & { player: Player | null }) {
	return (
		<div class='wrapped'>
			<Show
				when={props.player}
				keyed
				fallback={
					<Stage dancing={false} built={0}>
						<p>Log in to BAR to see your year.</p>
						<A
							class='wr-action'
							href={`/login?server=${encodeURIComponent(barServer() ?? '')}`}
						>
							Log in
						</A>
					</Stage>
				}
			>
				{(player) => (
					<Year player={player} watch={props.watch} watching={props.watching} />
				)}
			</Show>
		</div>
	)
}

/** The way in, with the commanders beside it. `built` is how much of them is done. */
function Stage(props: {
	dancing: boolean
	built: number
	children: JSX.Element
}) {
	let canvas!: HTMLCanvasElement
	onMount(() => {
		const dance = orbit(canvas)
		createEffect(() => dance(props.dancing, props.built))
	})
	return (
		<div class='wr-stage'>
			<div class='wr-commanders' aria-hidden='true'>
				<canvas ref={canvas} width={1120} height={800} />
			</div>
			<section class='wr-pane'>
				<small>Happy New Year from tetrisface!</small>
				<h1>
					pve.bar 2026 <em>Wrapped</em>
				</h1>
				{props.children}
			</section>
		</div>
	)
}

/** The year's part of the fetching; the recordings share the rest. */
const YEAR_SHARE = 0.4
/** The fetching's part of the commanders; the generation builds the rest. */
const FETCH_SHARE = 0.1

/** How much of what the film is made of is here, from 0 to 1. */
function fetched(account: number): number {
	const year = yearOf(account)
	if (year?.phase === 'asking') {
		const { got = 0, total = null } = year.progress ?? {}
		return total ? (YEAR_SHARE * got) / total : 0
	}
	const season = seasonOf(account)
	if (!season) return 0
	if (openedOf(account) === 'done') return 1
	const recordings = Math.max(0, fetching() - 1) / season.picks.length
	return YEAR_SHARE + (1 - YEAR_SHARE) * recordings
}

/**
 * The first viewing is one scene: the way in, the fetching, the generation, the
 * offer and the film follow each other in one place, over the summary. Once the
 * film has been seen to its end it has a place of its own, and the page opens at
 * the summary.
 */
function Year(props: Replays & { player: Player }) {
	const account = props.player.account
	const opened = () => openedOf(account)
	const watched = () => watchedOf(account)
	createEffect(() => {
		if (unseenOf(account)) markSeen(account)
	})
	const season = createMemo(() =>
		opened() === 'done' ? seasonOf(account) : null,
	)
	const work = generationOf(account, () => season()?.picks ?? [])
	const made = () => season() !== null && madeOf(account)
	// Between two recordings nothing is being fetched: the line stays where it was.
	const share = createMemo<number>(
		(before) =>
			Math.max(fetched(account), opened() === 'fetching' ? before : 0),
		0,
	)
	let summary!: HTMLElement
	const [playback, setPlayback] = createSignal<Playback>()
	/** The lights are down while the film is seen for the first time. */
	const [dark, setDark] = createSignal(false)

	/** When the year was asked for here. */
	let asked = -Infinity
	const make = () => {
		asked = performance.now()
		void makeVideo(account)
	}
	// Who has a film, or one begun, asked for all of it before: the tab opens
	// with it.
	const returning = watched() || madeOf(account) || begunOf(account)
	onMount(() => {
		if (returning && !opened()) void openYear(account)
	})
	// With everything here already, the fetching is still seen, and a second
	// press meant for the first button does nothing else.
	const [fetchSeen, setFetchSeen] = createSignal(false)
	createEffect(() => {
		const wait = season() ? asked + BUILD_MS - performance.now() : Infinity
		setFetchSeen(wait <= 0)
		if (wait <= 0 || !season()) return
		const timer = setTimeout(() => setFetchSeen(true), wait)
		onCleanup(() => clearTimeout(timer))
	})
	const offer = () => (fetchSeen() && made() ? season() : null)
	const fetches = () => opened() === 'fetching' || (season() && !fetchSeen())
	const built = () =>
		made() ? 1 : FETCH_SHARE * share() + (1 - FETCH_SHARE) * work.done()

	function start(seconds: number) {
		if (!watched()) setDark(true)
		playback()?.play(seconds)
		// The first time the film has the whole screen, where this press may
		// ask for it. The music is started first: the asking uses the press up.
		if (!watched()) void playback()?.fill(true)
	}
	/** The first viewing ended here, at the film's end or past it: the lights come up. */
	const [ended, setEnded] = createSignal(false)
	async function end() {
		if (watched()) return
		// The film lets go of the screen first, untouched. The page changes
		// after that, at the size the tab then has.
		await playback()?.fill(false)
		if (watched()) return
		const page = summary.closest('.wrapped')!
		/** How far into the summary the player has scrolled on already. */
		const read = page.scrollTop - summary.offsetTop
		setEnded(read <= 0)
		setDark(false)
		markWatched(account)
		if (read > 0) {
			page.scrollTo({ top: summary.offsetTop + read, behavior: 'instant' })
			return
		}
		toSummary()
		// A window may take its size back a moment after the screen was let go
		// of: the summary is at the top of that tab too.
		addEventListener('resize', toSummary)
		setTimeout(() => removeEventListener('resize', toSummary), 1000)
	}
	const toSummary = () => summary.scrollIntoView({ behavior: 'instant' })
	onCleanup(() => removeEventListener('resize', toSummary))
	createEffect(() => {
		// A film that is made while its generation is looked at moves nothing.
		if (season() && untrack(() => watched() && made())) toSummary()
	})

	return (
		<div
			class='wr-year'
			classList={{
				'wr-first': !watched(),
				'wr-dark': dark(),
				'wr-ended': ended(),
				'wr-opening': returning && opened() !== 'done',
			}}
		>
			<Stage
				dancing={!dark() && (opened() === 'fetching' || made() || work.busy())}
				built={built()}
			>
				<Told
					account={account}
					offer={offer()}
					work={work}
					under={fetchSeen() && !made() && work.under()}
					known={fetchSeen() && !work.under()}
				/>
				<div class='wr-act'>
					<Switch
						fallback={
							<button type='button' class='wr-action' onClick={make}>
								Generate video
							</button>
						}
					>
						<Match when={offer()}>
							{/* Its music is a moment behind it. */}
							<Show when={playback()?.ready()}>
								<button
									type='button'
									class='wr-action'
									onClick={() => start(0)}
								>
									Start the film
								</button>
							</Show>
						</Match>
						<Match when={yearOf(account)?.phase === 'failed'}>
							<button type='button' class='wr-action' onClick={make}>
								Try again
							</button>
						</Match>
						<Match when={fetches()}>
							<Fetching account={account} share={share()} />
						</Match>
						<Match when={season() && !made()}>
							<Generate work={work} />
							<Show
								when={work.failed().length > 0}
								fallback={
									<Discard account={account} picks={season()?.picks ?? []} />
								}
							>
								<button type='button' onClick={() => settle(account)}>
									Make it without footage
								</button>
							</Show>
						</Match>
						<Match when={opened()}>{null}</Match>
					</Switch>
				</div>
				<div class='wr-work'>
					<Show when={fetchSeen() && !made()}>
						<Stages work={work} />
					</Show>
				</div>
			</Stage>
			<Show when={seasonOf(account)} keyed>
				{(season) => (
					<Season
						season={season}
						player={props.player}
						watch={props.watch}
						watching={props.watching}
						watched={watched()}
						made={made()}
						work={work}
						onEnd={end}
						play={start}
						playback={setPlayback}
						summary={(el) => {
							summary = el
						}}
					/>
				)}
			</Show>
		</div>
	)
}

const megabytes = (bytes: number) => (bytes / 1e6).toFixed(1)

/**
 * What the button does, and in its place what comes of it. One lies over the
 * other, so the place is as high as the taller and nothing under it moves.
 */
function Told(props: {
	account: number
	offer: WrappedSeason | null
	work: Work
	/** Whether the generation is what there is to say. */
	under: boolean
	/** Whether what the button does can be told of this year's battles. */
	known: boolean
}) {
	const year = () => yearOf(props.account)
	const answer = () => {
		const held = year()
		return held?.phase === 'answered' ? held.answer : null
	}
	const empty = () => {
		const held = answer()
		return held?.state === 'noBattles' ? held : null
	}
	const failed = () => {
		const held = year()
		return held?.phase === 'failed' ? held : null
	}
	/** Whether there is more to say than what the button does. */
	const more = () =>
		props.offer !== null ||
		failed() !== null ||
		props.under ||
		(answer() !== null && answer()?.state !== 'season')

	return (
		<div class='wr-told' role='status'>
			<p classList={{ 'wr-off': more() }}>
				<Show
					when={IS_WINDOWS}
					fallback={
						<>
							In-game engine footage needs Windows. Here your film is drawn from
							your battles' build orders, with the same music.
							<small>
								Downloads your year from pve.bar, 8 MB, and the recordings of
								its battles from BAR, usually 4 to 5 MB each.
							</small>
						</>
					}
				>
					Your battles are played again out of sight, and their best moments
					become your film. This takes a while:{' '}
					{(props.known && props.work.left()) || 'often about an hour'}, and 1
					GB on your disk. It waits while you play.
					<small>
						<Downloads needs={props.known ? props.work.needs() : null} />
					</small>
				</Show>
			</p>
			<Show when={more()}>
				<p>
					<Switch>
						<Match when={props.offer}>
							{(season) => (
								<>
									<b>Your film is ready</b>
									It runs {clock(filmSeconds(season()))} and has music.
									<Failed work={props.work} />
								</>
							)}
						</Match>
						<Match when={failed()}>
							{(held) => (
								<>
									<b>Your year did not arrive</b>
									{held().reason}
								</>
							)}
						</Match>
						<Match when={props.under}>
							<Show when={props.work.busy()}>
								<b>Making your film</b>
							</Show>
							<Show when={props.work.failed().length > 0}>
								<b>Your battles could not be filmed</b>
							</Show>
							<Words work={props.work} />
						</Match>
						<Match when={answer()?.state === 'notReady'}>
							<b>Not ready yet</b>
							The season is still being counted. Look here again in January.
						</Match>
						<Match when={answer()?.state === 'needsUpdate'}>
							<b>Update modlobby to see your Wrapped</b>
						</Match>
						<Match when={empty()}>
							{(held) => (
								<>
									<b>No finished battles were found for {held().year}</b>
									Counted through {day(held().through)}.
								</>
							)}
						</Match>
					</Switch>
				</p>
			</Show>
		</div>
	)
}

/** How the fetching goes, where the button was: the year, then its recordings. */
function Fetching(props: { account: number; share: number }) {
	const downloaded = () => {
		const held = yearOf(props.account)
		return held?.phase === 'asking' ? held : null
	}

	return (
		<div class='wr-fetching wr-caption'>
			<Show
				when={downloaded()}
				fallback={
					<>
						<span>Fetching your battles</span>
						<Show when={fetching() > 0}>
							<span>
								{fetching()} of {seasonOf(props.account)?.picks.length}
							</span>
						</Show>
					</>
				}
			>
				{(held) => (
					<>
						<span>Fetching your year</span>
						<Show when={held().progress}>
							{(progress) => (
								<span>
									{megabytes(progress().got)}
									<Show when={progress().total}>
										{(total) => <> of {megabytes(total())}</>}
									</Show>{' '}
									MB
								</span>
							)}
						</Show>
					</>
				)}
			</Show>
			<progress aria-label='Download' value={props.share} />
		</div>
	)
}

const BEST: Partial<Record<FootageMoment, string>> = {
	damage: 'Most damage',
	kills: 'Most kills',
}
const bests = ({ cuts }: Clip) =>
	cuts.flatMap(({ shot }) => BEST[shot.moment] ?? [])

function Season(
	props: Replays & {
		season: WrappedSeason
		player: Player
		/** Whether the first viewing is over. */
		watched: boolean
		/** Whether there is a film to see. */
		made: boolean
		work: Work
		/** The film came to its end, or the player went past it. */
		onEnd: () => void
		/** Plays the film from a scene of it. */
		play: (seconds: number) => void
		playback: (controls: Playback) => void
		summary: (content: HTMLElement) => void
	},
) {
	const won = () => victories(props.season)
	const [pressed, setPressed] = createSignal(0)
	const material = createMemo(
		(): Material => ({
			orders: ordersOf(props.player.account, props.season.picks),
			footage: footageOf(props.player.account),
			stills: convertFileSrc('', 'footage'),
		}),
	)
	const film = createMemo(() =>
		makeFilm(props.season, props.player.name, material()),
	)
	const [silent] = createResource(() => clipWays(false))
	const [sounding] = createResource(() => clipWays(true))
	const clipOf = (index: number): Clip | null => {
		const cut = props.made && film().cards[index]
		const { season } = props
		return cut
			? { season, index, cuts: [cut], stills: material().stills }
			: null
	}
	/** The first victory has a card more, after all of the victories' own. */
	const battle = createMemo(() =>
		props.made ? battleClip(film(), material().stills) : null,
	)
	/** The card pressed last, while it is there. */
	const chosen = () => (battle() || pressed() < won().length ? pressed() : 0)
	/** The victory whose details are shown. */
	const selected = () => chosen() % won().length
	let playback: Playback | undefined

	return (
		<>
			<Show when={props.made}>
				<section class='wr-pane wr-film'>
					<WrappedFilm
						film={film()}
						label={`${props.player.name} · pve.bar ${props.season.year} Wrapped`}
						onEnd={props.onEnd}
						onSkip={
							props.watched
								? undefined
								: () => {
										playback?.pause()
										props.onEnd()
									}
						}
						ref={(controls) => {
							playback = controls
							props.playback(controls)
						}}
					/>
					<Save
						video={(kind) => (progress, signal) =>
							saveFilm(
								{
									season: props.season,
									player: props.player.name,
									material: material(),
									kind,
								},
								progress,
								signal,
							)
						}
						card={() => saveCard(film())}
					>
						<Discard
							account={props.player.account}
							picks={props.season.picks}
						/>
					</Save>
					<Orders account={props.player.account} picks={props.season.picks} />
					<Combat work={props.work} />
				</section>
			</Show>
			<div class='wr-content' ref={props.summary}>
				<Summary season={props.season} player={props.player.name} />
				<Show when={won().length}>
					<h3 class='wr-caption'>Notable victories</h3>
					<div class='wr-choices'>
						<For each={won()}>
							{(win, i) => (
								<Victory
									clip={clipOf(i())}
									player={props.player.name}
									battle={`${win.map} ${day(win.day)}`}
									ways={silent() ?? null}
									chosen={chosen() === i()}
									choose={() => setPressed(i())}
								>
									<span class='wr-caption'>
										0{i() + 1}　/　{day(win.day)}
									</span>
									<strong>{win.map}</strong>
									{win.opponent}　·　{clock(win.seconds)}
								</Victory>
							)}
						</For>
						<Show when={battle()}>
							{(clip) => {
								const { map, day: date } = won()[0]!
								const place = won().length
								return (
									<Victory
										clip={clip()}
										player={props.player.name}
										battle={`${map} ${day(date)} best moments`}
										ways={sounding() ?? null}
										chosen={chosen() === place}
										choose={() => setPressed(place)}
									>
										<span class='wr-caption'>Best moments</span>
										<strong>{map}</strong>
										{[day(date), ...bests(clip())].join(' · ')}
									</Victory>
								)
							}}
						</Show>
					</div>
					<Show when={won()[selected()]} keyed>
						{(win) => (
							<Battle
								win={win}
								season={props.season}
								watch={(id) => {
									pauseVideo()
									props.watch(id)
								}}
								watching={props.watching}
								jump={
									props.made
										? () => props.play(victoryAt(selected()))
										: undefined
								}
							/>
						)}
					</Show>
				</Show>
			</div>
		</>
	)
}

/** Says which battles have no build orders, and tries those again. */
function Orders(props: { account: number; picks: WrappedPick[] }) {
	const missing = () => missingOrders(props.account, props.picks)

	return (
		<Show when={missing()}>
			{(n) => (
				<div class='wr-controls'>
					<button
						type='button'
						disabled={fetching() > 0}
						onClick={() => void addOrders(props.account, props.picks)}
					>
						Try again
					</button>
					<small role='status'>
						{n()} {plural(n(), 'recording', 'recordings')} could not be used.
						The film keeps its drawn scenes there.
					</small>
				</div>
			)}
		</Show>
	)
}

/** What is said of a battle's stages by how they stand. */
const SAID = {
	search: {
		waits: 'Search waits',
		busy: 'Searching',
		done: 'Searched',
		failed: 'Search failed',
	},
	film: {
		waits: 'Filming waits',
		busy: 'Filming',
		done: 'Filmed',
		failed: 'Not filmed',
	},
}
/** What is done before a stage gets anywhere. */
const FIRST: Partial<Record<Working['work'], string>> = {
	fetching: 'Downloading',
	waiting: 'Waiting for your match to end',
	loading: 'Starting the engine',
}

function shotsSaid({ planned, filmed }: BattleStages): string {
	if (planned === null) return ''
	return `, ${filmed} of ${planned} ${plural(planned, 'shot', 'shots')}`
}

/** A stage with its words, which say how far it is while it is under way. */
function said(words: string, stage: BattleStage, work?: Working) {
	if (stage.state !== 'busy' || !work) return { ...stage, words }
	const share = `${words}, ${Math.floor(stage.share * 100)}%`
	return { ...stage, words: FIRST[work.work] ?? share }
}

/** How the generation of `account`'s film stands. */
function generationOf(account: number, picks: () => readonly WrappedPick[]) {
	/** The generation there is, where it is this account's. */
	const mine = () => {
		const held = filming()
		return held.phase !== 'idle' && held.account === account ? held : null
	}
	const busy = () => mine()?.phase === 'busy'
	/** Another account's runs. */
	const others = () => filming().phase === 'busy' && !busy()
	/** What each battle that failed says of it. */
	const failed = () => {
		const held = mine()
		return held?.phase === 'failed'
			? held.reasons.map(
					({ battle, reason }) => `${picks()[battle]?.map}: ${reason}. `,
				)
			: []
	}
	/** How many engines search side by side, once that is known. */
	const engineCount = () => {
		const held = mine()
		return (held?.phase === 'busy' && held.engines) || engines()
	}
	const battles = createMemo(() => {
		const held = mine()
		const progress = held?.phase === 'busy' ? held.progress : []
		const all = picks().map((_, place) => battleStages(account, place))
		const searches = all.filter(({ searched }) => !searched).length
		const searching = Math.min(engineCount() ?? 1, searches)
		return picks().map(({ map, seconds }, place) => {
			const stages = all[place]!
			const work = progress.find(({ battle }) => battle === place)
			const { search, film } = stagesOf(place, seconds, stages, work, searching)
			const filmed = stages.unfit
				? `Not filmed: ${stages.unfit}`
				: stages.planned === 0
					? 'Nothing to film'
					: SAID.film[film.state] + shotsSaid(stages)
			return {
				map,
				seconds,
				search: said(SAID.search[search.state], search, work),
				film: said(filmed, film, work),
			}
		})
	})
	const waits = createMemo(
		() => picks().length > 0 && !busy() && !filmedAll(account),
	)
	createEffect(() => {
		if (waits()) void askEngines(picks().length)
	})
	const left = () => {
		const count = engineCount()
		return count && battles().length > 0
			? about(timeLeft(battles(), count))
			: null
	}
	/** What a pause costs. */
	const again = () => {
		const searching = battles().some(({ search }) => search.state !== 'done')
		return `the ${searching ? 'search' : 'shot'} under way starts again`
	}
	return {
		busy,
		others,
		failed,
		battles,
		left,
		again,
		done: () => doneOf(battles()),
		needs: () => footageNeeds(account),
		/** It was begun, or another account's is in its way. */
		under: () => picks().length > 0 && (begunOf(account) || others()),
		/** Nothing is left to be filmed. */
		whole: () => filmedAll(account),
		begun: () => begunOf(account),
		/** It goes on by itself when the player is done. */
		goesOn: () => goesOn()?.account === account,
		press: () =>
			busy() ? void pauseGeneration() : void filmBattles(account, picks()),
	}
}
type Work = ReturnType<typeof generationOf>

/** Has the generation begin, pause and go on. */
function Generate(props: { work: Work }) {
	return (
		<button type='button' class='wr-action' onClick={() => props.work.press()}>
			{props.work.busy()
				? 'Pause generation'
				: props.work.begun()
					? 'Continue generation'
					: 'Generate video'}
		</button>
	)
}

/** Which battles failed, and why. */
function Failed(props: { work: Work }) {
	return <For each={props.work.failed()}>{(why) => <> {why}</>}</For>
}

/** What is said of a generation that was begun, or that another one is before. */
function Words(props: { work: Work }) {
	return (
		<Switch>
			<Match when={props.work.busy()}>
				This takes a while
				<Show when={props.work.left()}>{(time) => <>: {time()} left</>}</Show>.
				It waits while you play. A pause keeps what is finished, and{' '}
				{props.work.again()}.
			</Match>
			<Match when={props.work.others()}>
				Another account's generation is running. Starting yours pauses it, and
				takes {props.work.left() ?? 'a while'} and 1 GB on your disk in all.
			</Match>
			<Match when={props.work.begun()}>
				<Show when={props.work.failed().length > 0} fallback={<b>Paused. </b>}>
					<Failed work={props.work} />
				</Show>
				What is left takes {props.work.left() ?? 'a while'}. What is finished is
				kept
				<Show when={props.work.failed().length === 0}>
					, and {props.work.again()}
				</Show>
				.
				<Show when={props.work.goesOn()}>
					{' '}
					It goes on by itself when your game is over and you have left your
					seat.
				</Show>
			</Match>
		</Switch>
	)
}

/** How far each battle is. */
function Stages(props: { work: Work }) {
	return (
		<ul class='wr-stages'>
			<Index each={props.work.battles()}>
				{(battle) => (
					<li>
						<span>{battle().map}</span>
						<StageLine {...battle().search} />
						<StageLine {...battle().film} />
					</li>
				)}
			</Index>
		</ul>
	)
}

/** Under a film that has footage of some battles only: the rest of it. */
function Combat(props: { work: Work }) {
	return (
		<Show when={props.work.busy() || !props.work.whole()}>
			<Show
				when={IS_WINDOWS}
				fallback={
					<div class='wr-controls'>
						<small>In-game engine footage needs Windows.</small>
					</div>
				}
			>
				<div class='wr-combat'>
					<div class='wr-controls'>
						<Generate work={props.work} />
						<small role='status'>
							<Words work={props.work} />
						</small>
					</div>
					<Stages work={props.work} />
				</div>
			</Show>
		</Show>
	)
}

function StageLine(props: BattleStage & { words: string }) {
	return (
		<span class={`wr-stage-${props.state}`}>
			{props.words}
			<progress aria-hidden='true' value={props.share} />
		</span>
	)
}

/** What is downloaded for the film: by name, once the battles are known. */
function Downloads(props: { needs: FootageNeeds | null }) {
	const things = () => {
		const { engines = [], games = [], maps = [] } = props.needs ?? {}
		return [
			...engines.map((version) => `engine ${version} (about 25 MB)`),
			...games,
			...maps.map((name) => `the map ${name}`),
		]
	}
	return (
		<Show
			when={props.needs}
			fallback={
				<>
					Downloads your year from pve.bar, 8 MB, the recordings of its battles
					from BAR, usually 4 to 5 MB each, and the engines, games and maps they
					were played with that are not here.
				</>
			}
		>
			<Show when={things().length > 0}>
				It first downloads {things().join(', ')}.
			</Show>
		</Show>
	)
}

/** Deletes the battles' own pictures, which it asks about first. */
function Discard(props: { account: number; picks: WrappedPick[] }) {
	const [asked, setAsked] = createSignal<Element | null>(null)
	const size = () => {
		const bytes = footageBytes(props.account)
		return bytes < 1_000_000 ? 'less than 1 MB' : mb(bytes)
	}
	const close = () => setAsked(null)
	async function act() {
		await deleteFootage(props.account, props.picks)
		close()
	}
	return (
		<Show when={filming().phase !== 'busy' && footageBytes(props.account) > 0}>
			<button
				type='button'
				class='wr-link'
				onClick={(event) => setAsked(event.currentTarget)}
			>
				Delete footage, {size()}
			</button>
			<Show when={asked()}>
				{(at) => (
					<Portal>
						<PressAsk
							at={at()}
							what={`Delete the footage of your battles? It frees ${size()}. The film goes with it; you can generate it again.`}
							yes='Delete footage'
							act={act}
							close={close}
						/>
					</Portal>
				)}
			</Show>
		</Show>
	)
}

/** What the file is of that `Save` saves. */
const FILM = 'film'

type Job = Parameters<typeof save>[1]
type Kind = NonNullable<Awaited<ReturnType<typeof videoFile>>>

function Save(props: {
	video: (kind: Kind) => Job
	card: Job
	/** What else is at the end of its row. */
	children: JSX.Element
}) {
	const [kind] = createResource(videoFile)
	const busy = () => saving().phase === 'busy'
	/** How much of the film is done. The picture is saved at once. */
	const share = () => {
		const held = savingOf(FILM)
		return held.phase === 'busy' ? held.share : null
	}

	return (
		<div class='wr-controls'>
			<Show when={kind()}>
				{(kind) => (
					<button
						type='button'
						class='wr-action'
						disabled={busy() && share() === null}
						onClick={() =>
							share() === null
								? void save(FILM, props.video(kind()))
								: cancelSave()
						}
					>
						{share() === null ? 'Save video' : 'Cancel'}
					</button>
				)}
			</Show>
			<button
				type='button'
				disabled={busy()}
				onClick={() => void save(FILM, props.card)}
			>
				Save picture
			</button>
			<small role='status'>
				<SaveStatus of={FILM}>
					<Show when={kind() === null}>
						Video can't be saved on this device. The film plays here, and the
						picture can be saved.
					</Show>
				</SaveStatus>
			</small>
			{props.children}
		</div>
	)
}

function Summary(props: { season: WrappedSeason; player: string }) {
	const season = props.season
	const max = Math.max(1, ...season.months)
	const favourite = season.maps[0]
	const [details, setDetails] = createSignal(false)
	const stats: [number, string][] = [[season.wins, 'Wins']]
	if (season.awards)
		stats.push([
			season.awards.count,
			season.awards.complete ? 'Awards' : 'Verified awards',
		])
	stats.push([season.maps.length, 'Maps'])
	if (season.streak) stats.push([season.streak.wins, 'Best streak'])

	return (
		<section class='wr-summary'>
			<div class='wr-caption'>Season through {day(season.through)}</div>
			<h2>{props.player}</h2>
			<dl>
				<For each={stats}>
					{([n, label]) => (
						<div>
							<dt>{label}</dt>
							<dd>{count(n)}</dd>
						</div>
					)}
				</For>
			</dl>
			<div class='wr-months' role='group' aria-label='Battles by month'>
				<For each={season.months}>
					{(battles, i) => (
						<div classList={{ peak: battles === max }}>
							<Show when={details()}>{battles}</Show>
							<svg
								aria-hidden='true'
								viewBox='0 0 10 60'
								preserveAspectRatio='none'
							>
								<rect
									x='0'
									width='10'
									y={60 - (60 * battles) / max}
									height={(60 * battles) / max}
									fill='currentColor'
								/>
							</svg>
							{month[i()]}
						</div>
					)}
				</For>
			</div>
			<Show when={favourite}>
				{(favourite) => (
					<details class='wr-maps'>
						<summary>
							Most played　<b>{favourite().name}</b>
							<Show when={details()}>
								　·　{count(favourite().battles)}{' '}
								{plural(favourite().battles, 'battle', 'battles')}
							</Show>
						</summary>
						<div>
							<For each={season.maps}>
								{(map) => (
									<div>
										<span>{map.name}</span>
										<svg
											aria-hidden='true'
											viewBox='0 0 100 8'
											preserveAspectRatio='none'
										>
											<rect
												x='0'
												y='0'
												width={(100 * map.battles) / favourite().battles}
												height='8'
												fill='currentColor'
											/>
										</svg>
									</div>
								)}
							</For>
						</div>
					</details>
				)}
			</Show>
			<button
				type='button'
				class='wr-link'
				aria-expanded={details()}
				onClick={() => setDetails(!details())}
			>
				{details() ? 'Hide' : 'Show'} battles
			</button>
			<Show when={details()}>
				<p>
					{count(season.battles)} {plural(season.battles, 'battle', 'battles')}
				</p>
			</Show>
		</section>
	)
}

function Battle(
	props: Replays & {
		win: WrappedPick
		season: WrappedSeason
		/** Shows its scene, where there is a film. */
		jump?: () => void
	},
) {
	const win = props.win
	const scope =
		win.mode === 'Raptors' || win.mode === 'Scavengers'
			? 'difficulty'
			: 'team sizes and bonuses'
	return (
		<section class='wr-battle'>
			<div>
				<Show when={win.comparison} fallback={<h2>{win.opponent}</h2>}>
					{(c) => (
						<>
							<div class='wr-caption'>Harder than</div>
							<h2>{c().percent}%</h2>
							of {count(c().peers)} other ranked {win.mode} wins
							<small>
								{props.season.year} rankings through {day(props.season.through)}
							</small>
						</>
					)}
				</Show>
			</div>
			<div>
				<Show when={win.settings.length}>
					<p class='wr-settings'>{win.settings.join('　/　')}</p>
				</Show>
				<Show
					when={win.comparison?.priorDefeats || win.comparison?.priorPlayers}
				>
					<p>
						<Show when={win.comparison?.priorDefeats}>
							{(n) => (
								<>
									Other teams made{' '}
									<b>
										{count(n())} failed {plural(n(), 'attempt', 'attempts')}
									</b>
									.{' '}
								</>
							)}
						</Show>
						<Show when={win.comparison?.priorPlayers}>
							{(n) => (
								<>
									<b>
										{count(n())} other {plural(n(), 'player', 'players')}
									</b>{' '}
									had lost without a win.{' '}
								</>
							)}
						</Show>
						<small>
							Earlier in {props.season.year} on this map with the same {scope}.
						</small>
					</p>
				</Show>
				<div class='wr-awards'>
					<Show when={win.size === 1}>
						<span>Solo victory</span>
					</Show>
					<For each={win.awards}>{(award) => <span>{award}</span>}</For>
				</div>
				<div class='wr-controls'>
					<EngineButton
						type='button'
						class='wr-action'
						verb='watch'
						starts={!props.watching}
						disabled={props.watching}
						onClick={() => props.watch(win.gameId)}
					>
						{props.watching ? 'Preparing replay…' : 'Watch replay'}
					</EngineButton>
					<Show when={props.jump}>
						{(jump) => (
							<button type='button' onClick={() => jump()()}>
								▶ Film scene
							</button>
						)}
					</Show>
				</div>
			</div>
			<div>
				<div class='wr-caption'>Winning team　/　{win.size}</div>
				<Show when={win.players.length}>
					<ul>
						<For each={win.players}>
							{(name, i) => (
								<li classList={{ featured: i() === win.seat }}>{name}</li>
							)}
						</For>
					</ul>
				</Show>
			</div>
		</section>
	)
}
