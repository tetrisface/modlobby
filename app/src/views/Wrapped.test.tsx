import {
	cleanup,
	fireEvent,
	render,
	screen,
	within,
} from '@solidjs/testing-library'
import { createEffect } from 'solid-js'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { BattleStages } from '../ipc/bindings/BattleStages'
import type { BuildOrders } from '../ipc/bindings/BuildOrders'
import type { Footage } from '../ipc/bindings/Footage'
import type { FootageProgress } from '../ipc/bindings/FootageProgress'
import type { MyBattleView } from '../ipc/bindings/MyBattleView'
import type { Reel } from '../ipc/bindings/Reel'
import type { UserView } from '../ipc/bindings/UserView'
import type { WrappedAnswer } from '../ipc/bindings/WrappedAnswer'
import type { WrappedSeason } from '../ipc/bindings/WrappedSeason'
import { BUILD_MS } from '../lib/wrapped/commanders.mjs'
import type { Material } from '../lib/wrapped/film'
import { victoryAt } from '../lib/wrapped/season'
import seasons from '../lib/wrapped/seasons.sample.json'

const api = vi.hoisted(() => ({
	wrappedSeason: vi.fn(),
	wrappedBuildOrders: vi.fn(),
	wrappedFootage: vi.fn(),
	wrappedFootageNeeds: vi.fn(),
	wrappedEngines: vi.fn(),
	wrappedFootageSize: vi.fn(),
	wrappedFootageDelete: vi.fn(),
	wrappedFilm: vi.fn(),
	wrappedFilmCancel: vi.fn(),
	wrappedFilming: vi.fn(),
	noteGeneration: vi.fn(),
	notedGeneration: vi.fn(),
	rejoined: vi.fn(),
	playRemoteReplay: vi.fn(),
}))
const film = vi.hoisted(() => ({
	play: vi.fn(),
	pause: vi.fn(),
	ready: () => true,
	/** Asked to fill the screen, or to let go of it. */
	fill: vi.fn(),
	/** The film comes to its end. */
	end: () => {},
	/** The way past the film in its bar, where it has one. */
	skip: undefined as (() => void) | undefined,
}))
vi.mock('@tauri-apps/api/core', () => ({
	Channel: class {},
	convertFileSrc: () => 'stills/',
}))
vi.mock('../ipc/client', () => ({ api, describeError: String }))
vi.mock('../store/settings', async (original) => ({
	...(await original<typeof import('../store/settings')>()),
	settings: () => ({ servers: [{ builtin: 'bar', host: 'bar.example' }] }),
}))
vi.mock('../lib/wrapped/encoding', () => ({
	videoFile: async () => null,
	clipWays: async () => ({ max: 'most', high: 'best', compressed: 'small' }),
}))
vi.mock('../lib/wrapped/fonts', () => ({ pageFonts: async () => {} }))
const saveClip = vi.hoisted(() => vi.fn())
vi.mock('../lib/wrapped/save', () => ({ saveClip }))
/** Battles are filmed on Windows only. */
const system = vi.hoisted(() => ({ windows: true }))
vi.mock('../lib/platform', async (original) => ({
	...(await original<typeof import('../lib/platform')>()),
	get IS_WINDOWS() {
		return system.windows
	},
}))
/** The year the build is of. */
const edition = vi.hoisted(() => ({ year: 2026 }))
vi.mock('../lib/wrapped/season', async (original) => ({
	...(await original<typeof import('../lib/wrapped/season')>()),
	get EDITION() {
		return edition.year
	},
}))
// Nothing is drawn here: a film says what each of its battles is made of.
vi.mock('../lib/wrapped/film', () => ({
	LIVE_AT: 30,
	ACTION_AT: 36,
	makeFilm: (
		season: WrappedSeason,
		_player: string,
		{ orders, footage }: Material,
	) => ({
		season,
		feature: footage[0] && {
			footage: footage[0],
			action: (footage[0].shots ?? [])
				.filter(({ card }) => card === null)
				.map((shot) => ({ battle: footage[0]!.battle, shot })),
		},
		made: orders
			.map((held, i) => {
				if (footage[i]) return 'filmed'
				if (!held) return 'drawn'
				return Object.keys(held.sizes).length > 0 ? 'sized' : 'orders'
			})
			.join(),
		cards: footage.map((held) => {
			const [shot] = held?.shots ?? []
			return held && shot ? { battle: held.battle, shot } : null
		}),
	}),
}))
vi.mock('./WrappedFilm', async (original) => ({
	...(await original<typeof import('./WrappedFilm')>()),
	pauseVideo: film.pause,
	WrappedFilm: (props: {
		film: { made: string }
		onEnd: () => void
		onSkip?: () => void
		ref: (playback: typeof film) => void
	}) => {
		film.end = props.onEnd
		createEffect(() => {
			film.skip = props.onSkip
		})
		props.ref(film)
		return <i>{props.film.made}</i>
	},
}))

const [commander, learner, newcomer, winner] =
	seasons as unknown as WrappedSeason[]
const answer = (season?: WrappedSeason): WrappedAnswer => ({
	state: 'season',
	season: season!,
})
const ORDERS: BuildOrders = {
	colour: null,
	orders: [[0, 0, 0, true, 1, 0]],
	sizes: {},
}

/** The page as `name` finds it, or with nobody logged in to BAR. */
async function open(name: string | null = 'Sample_Commander', account = 4242) {
	const { MemoryRouter, Route } = await import('@solidjs/router')
	const { seedSession } = await import('../store/testing')
	const { Wrapped } = await import('./Wrapped')
	if (name) {
		const user = { userId: account } as UserView
		seedSession({ me: name, users: { [name]: user } }, 'bar.example')
	}
	return render(() => (
		<MemoryRouter>
			<Route path='*' component={Wrapped} />
		</MemoryRouter>
	))
}

type Page = Awaited<ReturnType<typeof open>>

/** The page once `name` has asked for the year. */
async function ask(name?: string) {
	const page = await open(name)
	fireEvent.click(page.getByText('Generate video'))
	return page
}

/** Starts the film for the first time, from the button on. */
async function start(page: Page) {
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] })
	fireEvent.click(page.getByText('Generate video'))
	await page.findByText('Fetching your battles')
	await vi.advanceTimersByTimeAsync(BUILD_MS)
	fireEvent.click(page.getByText('Start the film'))
}

/** Sees the film to its end, from the button on. */
async function watch(page: Page) {
	await start(page)
	film.end()
	await lightsUp(page)
}

const lightsUp = (page: Page) =>
	vi.waitFor(() => expect(scene(page)).toEqual([]))

/** Which of the two layouts the page is in, and whether its lights are down. */
const scene = (page: Page) =>
	[...page.container.querySelector('.wr-year')!.classList].filter(
		(name) => name === 'wr-first' || name === 'wr-dark',
	)

/**
 * What the page keeps beyond a run, starting with `held`. Node's own
 * `localStorage` hides the page's, so a test brings one.
 */
function storage(held: Record<string, string> = {}) {
	const kept = new Map(Object.entries(held))
	Object.defineProperty(window, 'localStorage', {
		configurable: true,
		value: {
			getItem: (key: string) => kept.get(key) ?? null,
			setItem: (key: string, value: string) => void kept.set(key, value),
		},
	})
}

/** The page as `name` finds it after the film was seen: the year comes with it. */
async function show(name?: string) {
	const { markWatched } = await import('../store/wrapped')
	markWatched(4242)
	const page = await open(name)
	await opened(page)
	return page
}

/** The statistics are there first, and then what the film is made of. */
const opened = (page: Page) =>
	vi.waitFor(() =>
		expect(page.container.querySelector('.wr-opening')).toBeNull(),
	)

const NEW: BattleStages = { searched: false, planned: null, filmed: 0 }
const reel = (...battles: Reel['battles']): Reel => ({
	battles,
	stages: battles.map(() => NEW),
	whole: false,
})

/** All of it is filmed, unless a test says else. */
const FOOTAGE = { battle: 'a' } as Footage
const WHOLE: Reel = { ...reel(FOOTAGE, FOOTAGE, FOOTAGE), whole: true }

const scrolled = vi.fn()
beforeEach(() => {
	system.windows = true
	Element.prototype.scrollIntoView = function () {
		scrolled(this.className)
	}
	// The store holds a year for the run; each test is a run of its own.
	edition.year = 2026
	vi.resetModules()
	vi.resetAllMocks()
	api.wrappedSeason.mockResolvedValue(answer(commander))
	api.wrappedBuildOrders.mockResolvedValue(ORDERS)
	api.wrappedFootage.mockResolvedValue(WHOLE)
	api.wrappedFootageSize.mockResolvedValue(0)
	api.wrappedEngines.mockResolvedValue(1)
	api.wrappedFootageNeeds.mockResolvedValue({
		engines: ['2025.06.24'],
		games: [],
		maps: [],
	})
})
afterEach(() => {
	cleanup()
	vi.useRealTimers()
	// What one test kept is not the next one's to find.
	Reflect.deleteProperty(window, 'localStorage')
})

test('a full season: switching victories keeps team, comparison, replay and scene together', async () => {
	const page = await show()
	await page.findByText('Awards')
	expect(page.getByText('Season through 27 Dec')).toBeTruthy()
	expect(page.queryByText(/84 battles/)).toBeNull()
	fireEvent.click(page.getByText('Show battles'))
	expect(page.getByText(/84 battles/)).toBeTruthy()
	expect(page.getByText('97.5%')).toBeTruthy()

	fireEvent.click(page.getByText('Proving Grounds', { selector: 'strong' }))
	expect(page.queryByText('97.5%')).toBeNull()
	expect(page.getByText('94.7%')).toBeTruthy()
	expect(page.getByText('131 failed attempts')).toBeTruthy()
	expect(page.getByText('64 other players')).toBeTruthy()
	expect(page.getByText('4 bosses')).toBeTruthy()
	expect(page.queryByText('Ally_5')).toBeNull()
	expect(
		page.getByText('Sample_Commander', { selector: 'li' }).className,
	).toContain('featured')

	fireEvent.click(page.getByText(/Film scene/))
	expect(film.play).toHaveBeenCalledWith(62)
	fireEvent.click(page.getByText('Watch replay'))
	expect(film.pause).toHaveBeenCalled()
	expect(api.playRemoteReplay).toHaveBeenCalledWith(
		'ce773658a1793ff917bc5db8f4012799',
	)
})

/** Two of the battles have the shot of their card, the second has none. */
const shot = (battle: string) =>
	({ battle, shots: [{ key: 'boss', card: 1 }] }) as Footage
const SHOTS = reel(shot('a'), FOOTAGE, shot('c'))

test('a victory with its shot in the film is a video over its words, and any other its words alone', async () => {
	api.wrappedFootage.mockResolvedValue({ ...SHOTS, whole: true })
	api.wrappedFootageSize.mockResolvedValue(5_000_000)
	const page = await show()
	await page.findByText('Awards')
	const [first, second] = page.container.querySelectorAll('.wr-victory')
	expect(first!.querySelector('canvas')).toBeTruthy()
	expect(second!.querySelector('canvas')).toBeNull()
	expect(second!.querySelectorAll('button')).toHaveLength(1)

	// A video that is started has its battle shown below.
	fireEvent.click(page.getByLabelText('Play video, All That Glitters 25 Mar'))
	expect(page.getByText('94.6%')).toBeTruthy()

	api.wrappedFootage.mockResolvedValue(reel(null, null, null))
	fireEvent.click(page.getByText('Delete footage, 5 MB'))
	fireEvent.click(screen.getByText('Delete footage'))
	await vi.waitFor(() =>
		expect(page.container.querySelector('.wr-victory canvas')).toBeNull(),
	)
	expect(page.queryByLabelText(/^Download video/)).toBeNull()
	expect(page.getByText('94.6%')).toBeTruthy()
})

test("the arrow's menu saves a battle's video in each quality, one at a time", async () => {
	api.wrappedFootage.mockResolvedValue({ ...SHOTS, whole: true })
	const page = await show()
	const arrow = await page.findByLabelText(
		'Download video, Supreme Isthmus 19 May',
	)
	const other = page.getByLabelText(
		'Download video, All That Glitters 25 Mar',
	) as HTMLButtonElement
	const names = () =>
		page.queryAllByRole('menuitem').map((item) => item.textContent)
	fireEvent.click(arrow)
	expect(names()).toEqual([
		'Download Max',
		'Download High Quality',
		'Download Compressed',
	])
	fireEvent.keyDown(document, { key: 'Escape' })
	expect(names()).toEqual([])
	fireEvent.click(arrow)
	fireEvent.pointerDown(document.body)
	expect(names()).toEqual([])
	expect(saveClip).not.toHaveBeenCalled()

	let finish = (_path: string) => {}
	saveClip.mockImplementation((_order, progress, signal) => {
		progress(0.5)
		return new Promise((resolve, reject) => {
			finish = resolve
			signal.addEventListener('abort', reject)
		})
	})
	fireEvent.click(arrow)
	fireEvent.click(page.getByText('Download High Quality'))
	expect(names()).toEqual([])
	expect(page.getByText(/Saving… 50%/)).toBeTruthy()
	expect(other.disabled).toBe(true)
	finish('C:/clip.mp4')
	await page.findByText('Saved.')
	expect(page.getAllByText('Show in folder')).toHaveLength(1)

	fireEvent.click(arrow)
	fireEvent.click(page.getByText('Download Max'))
	finish('C:/clip.mp4')
	await page.findByText('Saved.')
	fireEvent.click(other)
	fireEvent.click(page.getByText('Download Compressed'))
	const orders = saveClip.mock.calls.map(([{ battle, way }]) => [battle, way])
	expect(orders).toEqual([
		['Supreme Isthmus 19 May', 'best'],
		['Supreme Isthmus 19 May max', 'most'],
		['All That Glitters 25 Mar compressed', 'small'],
	])
	fireEvent.click(page.getByText('Cancel'))
	await vi.waitFor(() => expect(page.queryByText(/^Saving/)).toBeNull())
	expect(page.queryByText(/^(Saved|Not saved)/)).toBeNull()
})

test("the first battle's best moments are a card of their own: played, saved and gone, it is not taken for the first", async () => {
	const moment = { key: 'most', moment: 'kills', card: null }
	const first = { ...shot('a'), shots: [...shot('a').shots, moment] } as Footage
	const footage = { ...reel(first, FOOTAGE, FOOTAGE), whole: true }
	api.wrappedFootage.mockResolvedValue(footage)
	api.wrappedFootageSize.mockResolvedValue(5_000_000)
	const page = await show()
	await page.findByText('Awards')
	const cards = () => [
		...page.container.querySelectorAll<HTMLElement>('.wr-victory'),
	]
	const lit = () =>
		cards().map((card) => card.querySelector('[aria-pressed=true]') !== null)
	expect(cards()).toHaveLength(4)
	expect(cards()[3]!.textContent).toContain('19 May · Most kills')

	fireEvent.click(page.getByText('Proving Grounds', { selector: 'strong' }))
	expect(page.getByText('94.7%')).toBeTruthy()
	fireEvent.click(
		page.getByLabelText('Play video, Supreme Isthmus 19 May best moments'),
	)
	expect(page.getByText('97.5%')).toBeTruthy()
	expect(lit()).toEqual([false, false, false, true])

	saveClip.mockResolvedValue('C:/clip.mp4')
	fireEvent.click(within(cards()[3]!).getByLabelText(/^Download video/))
	fireEvent.click(page.getByText('Download Compressed'))
	await within(cards()[3]!).findByText('Saved.')
	expect(page.getAllByText('Saved.')).toHaveLength(1)
	expect(saveClip.mock.calls[0]![0]).toMatchObject({
		battle: 'Supreme Isthmus 19 May best moments compressed',
		clip: { cuts: [{ shot: moment }], from: 36 },
	})

	api.wrappedFootage.mockResolvedValue(reel(null, null, null))
	fireEvent.click(page.getByText('Delete footage, 5 MB'))
	fireEvent.click(screen.getByText('Delete footage'))
	await vi.waitFor(() => expect(cards()).toHaveLength(3))
	expect(lit()).toEqual([true, false, false])
	expect(page.getByText('97.5%')).toBeTruthy()
})

test('a season without wins shows no victories, and nothing in place of what is missing', async () => {
	api.wrappedSeason.mockResolvedValue(answer(learner))
	const page = await show('Sample_Learner')
	await page.findByText('Wins')
	for (const missing of [/awards/i, 'Best streak', 'Notable victories'])
		expect(page.queryByText(missing)).toBeNull()
})

test('one battle, and awards that are not all known', async () => {
	api.wrappedSeason.mockResolvedValue(
		answer({ ...newcomer!, awards: { count: 2, complete: false } }),
	)
	const page = await show('Sample_Newcomer')
	await page.findByText('Verified awards')
	expect(page.getByText('Solo victory')).toBeTruthy()
	expect(page.queryByText('Harder than')).toBeNull()
	fireEvent.click(page.getByText('Show battles'))
	expect(page.getAllByText(/1 battle$/)).toHaveLength(2)
})

test('an unbroken run', async () => {
	api.wrappedSeason.mockResolvedValue(answer(winner))
	const page = await show('Sample_Winner')
	await page.findByText('Best streak')
	expect(page.getAllByText('6')).toHaveLength(2)
})

test.each<[string, WrappedAnswer]>([
	['Not ready yet', { state: 'notReady' }],
	['Update modlobby to see your Wrapped', { state: 'needsUpdate' }],
	[
		'No finished battles were found for 2026',
		{ state: 'noBattles', year: 2026, through: '2026-12-27' },
	],
])('without a season it says: %s', async (words, said) => {
	api.wrappedSeason.mockResolvedValue(said)
	const page = await ask()
	await page.findByText(words)
	expect(page.queryByText('Generate video')).toBeNull()
})

test('nobody logged in to BAR is asked to log in, and nothing is fetched', async () => {
	const page = await open(null)
	const way = await page.findByText('Log in')
	expect(way.getAttribute('href')).toBe('/login?server=bar.example')
	expect(api.wrappedSeason).not.toHaveBeenCalled()
})

test('the first viewing: nothing is fetched before the button, then the fetching is seen, then the offer starts the film', async () => {
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] })
	const page = await open()
	await page.findByText('Generate video')
	expect(api.wrappedSeason).not.toHaveBeenCalled()

	let arrive = (_: WrappedAnswer) => {}
	api.wrappedSeason.mockReturnValue(
		new Promise((resolve) => {
			arrive = resolve
		}),
	)
	fireEvent.click(page.getByText('Generate video'))
	await page.findByText('Fetching your year')
	expect(page.queryByText('Generate video')).toBeNull()
	expect(api.wrappedBuildOrders).not.toHaveBeenCalled()
	const [, progress] = api.wrappedSeason.mock.lastCall!
	progress.onmessage({ got: 4e6, total: 8e6 })
	expect(page.getByText('4.0 of 8.0 MB')).toBeTruthy()
	const line = page.getByLabelText('Download') as HTMLProgressElement
	expect(line.value).toBeCloseTo(0.2)

	// The statistics are there to scroll to from when the year is here.
	let read = (_: BuildOrders) => {}
	api.wrappedBuildOrders.mockReturnValue(
		new Promise((resolve) => {
			read = resolve
		}),
	)
	arrive(answer(commander))
	await page.findByText('Notable victories')
	expect(page.queryByText('filmed,filmed,filmed')).toBeNull()
	read(ORDERS)
	await page.findByText('filmed,filmed,filmed')
	expect(api.wrappedFilm).not.toHaveBeenCalled()
	// With all of it here at once the fetching is still seen: a second press
	// meant for the first button starts no film.
	expect(page.getByText('Fetching your battles')).toBeTruthy()
	expect(line.value).toBe(1)
	expect(page.queryByText('Start the film')).toBeNull()

	await vi.advanceTimersByTimeAsync(BUILD_MS)
	expect(page.queryByLabelText('Download')).toBeNull()
	expect(page.getByText('It runs 01:24 and has music.')).toBeTruthy()
	expect(scene(page)).toEqual(['wr-first'])
	fireEvent.click(page.getByText('Start the film'))
	expect(film.play).toHaveBeenCalledWith(0)
	// The lights go down on the one scene, and the press asks for the whole
	// screen, once. Nothing has moved the page.
	expect(scene(page)).toEqual(['wr-first', 'wr-dark'])
	expect(film.fill.mock.calls).toEqual([[true]])
	expect(page.getByText('Notable victories')).toBeTruthy()
	expect(scrolled).not.toHaveBeenCalled()
})

test("a scene of the film asked for from the statistics is the first viewing's too", async () => {
	const page = await ask()
	await page.findByText('filmed,filmed,filmed')
	fireEvent.click(page.getByText('▶ Film scene'))
	expect(film.play).toHaveBeenCalledWith(victoryAt(0))
	expect(scene(page)).toEqual(['wr-first', 'wr-dark'])
	expect(film.fill.mock.calls).toEqual([[true]])
})

test('who reads the statistics when the film ends is left where they are', async () => {
	const page = await open()
	await start(page)
	const wrapped = page.container.querySelector('.wrapped')!
	wrapped.scrollTop = 500
	const scrollTo = vi.fn()
	Object.assign(wrapped, { scrollTo })
	// The film gets a place of its own over the summary.
	vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockImplementation(() =>
		scene(page).length > 0 ? 400 : 1000,
	)
	film.end()
	await lightsUp(page)
	expect(scrollTo.mock.calls).toEqual([[{ top: 1100, behavior: 'instant' }]])
	window.dispatchEvent(new Event('resize'))
	expect(scrolled).not.toHaveBeenCalled()
	expect(page.container.querySelector('.wr-ended')).toBeNull()
})

test('the first viewing can be left for the summary: the film stops, and it counts as seen', async () => {
	const page = await open()
	await start(page)
	film.skip!()
	expect(film.pause).toHaveBeenCalled()
	await lightsUp(page)
	expect(film.fill.mock.calls).toEqual([[true], [false]])
	expect(scrolled.mock.calls).toEqual([['wr-content']])
	expect(scene(page)).toEqual([])
	expect(film.skip).toBeUndefined()
	page.unmount()

	scrolled.mockClear()
	const again = await open()
	await again.findByText('Notable victories')
	expect(scrolled.mock.calls).toEqual([['wr-content']])
})

test('after the first viewing the page scrolls: the film is over the summary, and starts in the light', async () => {
	const page = await show()
	const summary = await page.findByText('Notable victories')
	expect(scene(page)).toEqual([])
	const above = page.getByText('filmed,filmed,filmed')
	expect(
		above.compareDocumentPosition(summary) & Node.DOCUMENT_POSITION_FOLLOWING,
	).toBeTruthy()
	expect(film.skip).toBeUndefined()

	fireEvent.click(page.getByText('Start the film'))
	expect(film.play).toHaveBeenCalledWith(0)
	expect(scene(page)).toEqual([])
	// Its end there moves nothing, and the screen is the player's to fill.
	scrolled.mockClear()
	film.end()
	expect(scrolled).not.toHaveBeenCalled()
	expect(film.fill).not.toHaveBeenCalled()
})

test('a film seen to its end opens the summary, and from then on the tab opens there', async () => {
	const page = await open()
	// The film lets go of the screen before the page changes behind it.
	let behind: unknown = 'not asked'
	film.fill.mockImplementation(async (on: boolean) => {
		if (!on) behind = scene(page)
	})
	await watch(page)
	expect(film.fill.mock.calls).toEqual([[true], [false]])
	expect(behind).toEqual(['wr-first', 'wr-dark'])
	expect(scrolled.mock.calls).toEqual([['wr-content']])
	// A window that takes its size back a moment later finds the summary at
	// the top again; one resized after that is left where the player has it.
	window.dispatchEvent(new Event('resize'))
	expect(scrolled.mock.calls).toEqual([['wr-content'], ['wr-content']])
	await vi.advanceTimersByTimeAsync(1000)
	window.dispatchEvent(new Event('resize'))
	expect(scrolled).toHaveBeenCalledTimes(2)
	page.unmount()

	// The tab opened again is at the summary, and fetches nothing.
	scrolled.mockClear()
	const again = await open()
	await again.findByText('Notable victories')
	expect(scrolled.mock.calls).toEqual([['wr-content']])
	expect(api.wrappedSeason).toHaveBeenCalledTimes(1)
	expect(api.wrappedBuildOrders).toHaveBeenCalledTimes(3)
})

test('who has seen the film is kept beyond the run, for that account alone', async () => {
	storage()
	const page = await open()
	await watch(page)
	cleanup()

	// A new run: the year is fetched with the tab, which opens at the summary.
	vi.resetModules()
	vi.useRealTimers()
	scrolled.mockClear()
	const again = await open()
	await opened(again)
	expect(scrolled.mock.calls).toEqual([['wr-content']])
	expect(api.wrappedSeason).toHaveBeenCalledTimes(2)
	cleanup()

	const other = await open('Sample_Learner', 77)
	await other.findByText('Generate video')
	expect(api.wrappedSeason).toHaveBeenCalledTimes(2)
})

test('a film seen is the film of its year: the next edition is a first viewing again', async () => {
	storage()
	const page = await open()
	await watch(page)
	cleanup()

	edition.year = 2027
	vi.resetModules()
	vi.useRealTimers()
	const next = await open()
	await next.findByText('Generate video')
	expect(api.wrappedSeason).toHaveBeenCalledTimes(1)
	cleanup()

	// The year before is still seen.
	edition.year = 2026
	vi.resetModules()
	const again = await open()
	await again.findByText('Notable victories')
})

test("a list kept before the year was noted is read as 2026's", async () => {
	storage({ 'modlobby.wrappedWatched': '[4242]' })
	const page = await open()
	await page.findByText('Notable victories')
})

test('a failed download waits for the button, also when the tab is opened again', async () => {
	api.wrappedSeason.mockRejectedValueOnce('No connection')
	const first = await ask()
	await first.findByText('No connection')
	first.unmount()
	const page = await open()
	await page.findByText('No connection')
	expect(api.wrappedSeason).toHaveBeenCalledTimes(1)
	fireEvent.click(page.getByText('Try again'))
	await page.findByText('Fetching your battles')
	expect(page.queryByText('No connection')).toBeNull()
	expect(api.wrappedSeason).toHaveBeenCalledTimes(2)
})

const NOTHING_TO_FILM: Reel = { ...reel(null, null, null), whole: true }

test('a recording that fails leaves its drawn scene, and can be tried again alone', async () => {
	api.wrappedFootage.mockResolvedValue(NOTHING_TO_FILM)
	api.wrappedBuildOrders
		.mockResolvedValueOnce(ORDERS)
		.mockRejectedValueOnce('gone')
	const page = await show()
	await page.findByText('orders,drawn,orders')
	expect(page.getByText(/^1 recording could not be used/)).toBeTruthy()
	fireEvent.click(page.getByText('Try again'))
	await page.findByText('orders,orders,orders')
	expect(api.wrappedBuildOrders.mock.calls.map(([, id]) => id)).toEqual([
		commander!.picks[0]!.gameId,
		commander!.picks[1]!.gameId,
		commander!.picks[2]!.gameId,
		commander!.picks[1]!.gameId,
	])
	expect(page.queryByText('Try again')).toBeNull()
})

/** Each battle's line in the control, by its map. */
const lines = (page: Page) =>
	[...page.container.querySelectorAll('.wr-stages li')].map((line) =>
		[...line.children].map((part) => part.textContent),
	)
const SEARCHED: BattleStages = { ...NEW, searched: true }
/** The disk holds as much of the three battles as `stages` say. */
const kept = (...stages: BattleStages[]) =>
	api.wrappedFootage.mockResolvedValue({ ...reel(null, null, null), stages })

/**
 * The filming Rust does, of battles nothing was filmed of yet: what it says of
 * it, and how it ends.
 */
function filming(...stages: BattleStages[]) {
	kept(...(stages.length > 0 ? stages : [NEW, NEW, NEW]))
	let ends!: {
		with: (failures: (string | null)[]) => void
		stopped: () => void
	}
	api.wrappedFilm.mockImplementation(
		() =>
			new Promise((resolve, reject) => {
				ends = {
					with: resolve,
					stopped: () => reject({ code: 'stopped', message: 'stopped' }),
				}
			}),
	)
	api.wrappedFilmCancel.mockImplementation(async () => ends.stopped())
	const say = (heard: FootageProgress) =>
		api.wrappedFilm.mock.lastCall![2].onmessage(heard)
	return { say, end: (failures: (string | null)[]) => ends.with(failures) }
}

test('the generation says how long it takes, what it downloads, how far each battle is and which failed', async () => {
	// Of the first battle nothing is here; the second was searched before.
	const { say, end } = filming(NEW, SEARCHED, NEW)
	const page = await show()
	await page.findByText('Awards')
	const generate = page.getByText('Generate video')
	// Searches of 15 and 8 minutes; film runs of 25, 15 and 10.
	expect(page.getByText(/a while: about an hour, and 1 GB/)).toBeTruthy()
	expect(page.getByText(/first downloads engine 2025\.06\.24/)).toBeTruthy()
	expect(lines(page)).toEqual([
		['Supreme Isthmus', 'Search waits', 'Filming waits'],
		['Proving Grounds', 'Searched', 'Filming waits'],
		['All That Glitters', 'Search waits', 'Filming waits'],
	])

	fireEvent.click(generate)
	const [, battles] = api.wrappedFilm.mock.lastCall!
	expect(battles[1]).toEqual({
		gameId: commander!.picks[1]!.gameId,
		recording: commander!.picks[1]!.recording,
		won: true,
	})
	expect(page.getByText(/the search under way starts again/)).toBeTruthy()
	say({ battle: 0, work: 'fetching', share: 0 })
	await page.findByText('Downloading')
	// Battles are searched side by side.
	say({ battle: 2, work: 'searching', share: 0.257 })
	say({ battle: 0, work: 'waiting', share: 0 })
	await page.findByText('Waiting for your match to end')
	expect(lines(page)[2]![1]).toBe('Searching, 25%')

	const shots = (planned: number, filmed: number): BattleStages => ({
		searched: true,
		planned,
		filmed,
	})
	kept(shots(5, 0), shots(1, 0), shots(0, 0))
	say({ battle: 0, work: 'searching', share: 1 })
	say({ battle: 2, work: 'searching', share: 1 })
	await page.findByText('Nothing to film')
	expect(lines(page)).toEqual([
		['Supreme Isthmus', 'Searched', 'Filming waits, 0 of 5 shots'],
		['Proving Grounds', 'Searched', 'Filming waits, 0 of 1 shot'],
		['All That Glitters', 'Searched', 'Nothing to film'],
	])
	expect(page.getByText(/the shot under way starts again/)).toBeTruthy()
	// Both of those words sent us to the disk.
	await vi.waitFor(() => expect(api.wrappedFootage).toHaveBeenCalledTimes(3))

	kept(shots(5, 2), shots(1, 0), shots(0, 0))
	say({ battle: 0, work: 'filming', share: 0.5 })
	await page.findByText(/^Filming, 2 of 5 shots, \d+%$/)

	api.wrappedFootage.mockResolvedValue({
		...reel(FOOTAGE, null, null),
		stages: [shots(5, 5), shots(1, 0), shots(0, 0)],
	})
	end([null, 'the engine crashed', null])
	// What was filmed makes a film, and the rest can be tried again under it.
	await page.findByText('filmed,orders,orders')
	expect(page.getByText(/^It runs/).textContent).toMatch(
		/Proving Grounds: the engine crashed\./,
	)
	expect(page.getByText('Continue generation')).toBeTruthy()
	expect(lines(page)[0]![2]).toBe('Filmed, 5 of 5 shots')
})

test('the first press fetches the year and has the generation begin; the film is offered when it is made', async () => {
	storage()
	const { say, end } = filming()
	const page = await open()
	expect(page.getByText(/^Downloads your year from pve\.bar/)).toBeTruthy()
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] })
	fireEvent.click(page.getByText('Generate video'))
	await vi.waitFor(() => expect(api.wrappedFilm).toHaveBeenCalledTimes(1))
	// A second press meant for the first button does not pause it.
	expect(page.getByText('Fetching your battles')).toBeTruthy()
	expect(page.queryByText('Pause generation')).toBeNull()
	await vi.advanceTimersByTimeAsync(BUILD_MS)
	say({ battle: 0, work: 'searching', share: 0.5 })
	await page.findByText('Searching, 50%')
	// All of it is said beside the commanders, and there is no film to see yet.
	const scene = within(page.container.querySelector<HTMLElement>('.wr-stage')!)
	expect(scene.getByText('Pause generation')).toBeTruthy()
	expect(scene.getByText('Searching, 50%')).toBeTruthy()
	expect(page.container.querySelector('.wr-film')).toBeNull()

	api.wrappedFootage.mockResolvedValue(WHOLE)
	end([null, null, null])
	await page.findByText('Your film is ready')
	expect(lines(page)).toEqual([])
	fireEvent.click(page.getByText('Start the film'))
	expect(film.play).toHaveBeenCalledWith(0)
	cleanup()

	// Not seen to its end, it is offered again by the next run.
	vi.useRealTimers()
	vi.resetModules()
	api.wrappedSeason.mockClear()
	const again = await open()
	await again.findByText('Start the film')
	expect(api.wrappedFilm).toHaveBeenCalledTimes(1)
})

test('elsewhere than on Windows the page says what in-game engine footage needs, and makes the drawn film without trying for it', async () => {
	system.windows = false
	api.wrappedFootage.mockResolvedValue(reel(null, null, null))
	const needs = { engines: ['2026.07.04'], games: [], maps: [] }
	api.wrappedFootageNeeds.mockResolvedValue(needs)

	const page = await open()
	page.getByText(/In-game engine footage needs Windows/)
	expect(page.container.textContent).not.toMatch(/engines|1 GB|hour/)
	await watch(page)
	await page.findByText('Awards')
	page.getByText('orders,orders,orders')
	page.getByText('In-game engine footage needs Windows.')
	expect(page.queryByText(/generation|Generate/)).toBeNull()
	expect(api.wrappedFilm).not.toHaveBeenCalled()
})

test('where no battle could be filmed, the film without footage is made only when asked for', async () => {
	const { end } = filming()
	const page = await show()
	await page.findByText('Awards')
	fireEvent.click(page.getByText('Generate video'))
	end(['no recording', 'no recording', 'no recording'])
	await page.findByText('Your battles could not be filmed')
	expect(page.getByText(/All That Glitters: no recording\./)).toBeTruthy()
	expect(page.getByText('Continue generation')).toBeTruthy()
	expect(page.queryByText('orders,orders,orders')).toBeNull()

	fireEvent.click(page.getByText('Make it without footage'))
	await page.findByText('orders,orders,orders')
	expect(page.getByText('Start the film')).toBeTruthy()
})

test('a generation tells how large the buildings were, and only the battles that lack it are read again', async () => {
	const sized = { ...ORDERS, sizes: { 1: [48, 48] } }
	api.wrappedBuildOrders
		.mockResolvedValueOnce(ORDERS)
		.mockResolvedValueOnce(sized)
		.mockRejectedValueOnce('gone')
	const { end } = filming()
	const page = await show()
	await page.findByText('Awards')
	fireEvent.click(page.getByText('Generate video'))
	api.wrappedBuildOrders.mockResolvedValue(sized)
	api.wrappedFootage.mockResolvedValue(NOTHING_TO_FILM)
	end([null, null, null])
	await page.findByText('sized,sized,drawn')
	expect(api.wrappedBuildOrders).toHaveBeenCalledTimes(4)
})

test('how long it takes waits for how many engines there are, and is asked once', async () => {
	let answered = (_engines: number) => {}
	const asked = new Promise<number>((done) => (answered = done))
	api.wrappedEngines.mockReturnValue(asked)
	const { say } = filming()
	const page = await show()
	await page.findByText('Awards')
	expect(page.getByText(/a while: often about an hour/)).toBeTruthy()
	// Searches of 23, 19 and 12 minutes side by side, or of 15, 13 and 8 one
	// after the other; film runs of 15, 12 and 8.
	answered(3)
	await page.findByText(/a while: about an hour, and 1 GB/)
	expect(api.wrappedEngines.mock.calls).toEqual([[3]])

	fireEvent.click(page.getByText('Generate video'))
	expect(page.getByText(/about an hour left/)).toBeTruthy()
	// It got one.
	say({ battle: 0, work: 'searching', share: 0 })
	await page.findByText(/about 1¼ hours left/)
	expect(api.wrappedEngines).toHaveBeenCalledTimes(1)
})

test('nothing is said of a download where there is none', async () => {
	api.wrappedFootageNeeds.mockResolvedValue({
		engines: [],
		games: [],
		maps: [],
	})
	const { say } = filming()
	const page = await show()
	await page.findByText('Awards')
	expect(page.queryByText(/downloads/i)).toBeNull()
	fireEvent.click(page.getByText('Generate video'))
	say({ battle: 0, work: 'fetching', share: 0 })
	say({ battle: 1, work: 'loading', share: 0 })
	await page.findByText('Starting the engine')
	expect(lines(page)[0]![1]).toBe('Search waits')
})

test('a paused generation keeps what is finished, and only its button has it go on', async () => {
	storage()
	filming()
	const page = await show()
	await page.findByText('Awards')
	fireEvent.click(page.getByText('Generate video'))
	api.wrappedFootage.mockResolvedValue({
		...reel(FOOTAGE, null, null),
		stages: [SEARCHED, NEW, NEW],
	})
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
	const { watchPlay } = await import('../store/wrapped')
	const leave = watchPlay(() => false)
	fireEvent.click(page.getByText('Pause generation'))
	expect(api.wrappedFilmCancel).toHaveBeenCalled()
	// There is no film before all of it was tried.
	await page.findByText('Paused.')
	expect(page.queryByText('filmed,orders,orders')).toBeNull()
	expect(page.queryByText('Start the film')).toBeNull()
	expect(page.queryByText(/goes on by itself/)).toBeNull()
	expect(lines(page)[0]).toEqual([
		'Supreme Isthmus',
		'Searched',
		'Filming waits',
	])
	await vi.advanceTimersByTimeAsync(3_600_000)
	expect(api.wrappedFilm).toHaveBeenCalledTimes(1)

	fireEvent.click(page.getByText('Continue generation'))
	expect(api.wrappedFilm).toHaveBeenCalledTimes(2)
	expect(page.getByText('Pause generation')).toBeTruthy()
	leave()

	// The app is closed with that under way. The next run only offers it.
	cleanup()
	vi.resetModules()
	const again = await open()
	const next = (await import('../store/wrapped')).watchPlay(() => false)
	await again.findByText('Continue generation')
	expect(again.getByText('Paused.')).toBeTruthy()
	expect(lines(again)[0]![1]).toBe('Searched')
	await vi.advanceTimersByTimeAsync(3_600_000)
	expect(api.wrappedFilm).toHaveBeenCalledTimes(2)
	next()
})

/** The start after one that ended with a generation begun. */
async function next() {
	storage({
		'modlobby.wrappedBegun': JSON.stringify({ 2026: [4242] }),
	})
	filming()
	const page = await show()
	await page.findByText('Paused.')
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
	const store = await import('../store/wrapped')
	const stop = store.watchPlay(() => false)
	return { ...store, page, stop }
}

test("an update's restart keeps the promise that it goes on by itself", async () => {
	let wentBack = (_notice: null) => {}
	api.rejoined.mockReturnValue(new Promise((done) => (wentBack = done)))
	const { page, stop } = await next()
	const { resume } = await import('../store/resume')
	const generation = { account: 4242, battles: [] }
	void resume({ view: '/wrapped', lobby: null, generation })
	await vi.advanceTimersByTimeAsync(3_600_000)
	expect(api.wrappedFilm).not.toHaveBeenCalled()

	// The lobby is back, and our seat with it.
	const { seedSession } = await import('../store/testing')
	const sit = (intent: 'play' | 'spectate') =>
		seedSession({ myBattle: { intent } as MyBattleView }, 'lan')
	sit('play')
	wentBack(null)
	await vi.advanceTimersByTimeAsync(3_600_000)
	expect(page.getByText(/goes on by itself/)).toBeTruthy()
	expect(api.wrappedFilm).not.toHaveBeenCalled()

	sit('spectate')
	await vi.advanceTimersByTimeAsync(9_000)
	expect(api.wrappedFilm).not.toHaveBeenCalled()
	await vi.advanceTimersByTimeAsync(1_000)
	expect(api.wrappedFilm).toHaveBeenCalledTimes(1)
	expect(api.noteGeneration).toHaveBeenLastCalledWith(generation)
	stop()
})

test('a page loaded again keeps that promise too, unless the player had it go on', async () => {
	const { page, stop, followGeneration, goOnLater, pauseGeneration } =
		await next()
	const generation = { account: 4242, battles: [] }
	api.wrappedFilming.mockResolvedValue(null)
	api.notedGeneration.mockResolvedValue(generation)
	await followGeneration()
	await vi.advanceTimersByTimeAsync(10_000)
	expect(api.wrappedFilm).toHaveBeenCalledTimes(1)

	await pauseGeneration()
	expect(api.noteGeneration).toHaveBeenLastCalledWith(null)
	goOnLater(generation)
	expect(page.queryByText(/goes on by itself/)).toBeNull()
	stop()
})

test("another account's generation is said to run, and is no part of one's own", async () => {
	const { say, end } = filming()
	const { filmBattles } = await import('../store/wrapped')
	const other = filmBattles(7, commander!.picks)
	const page = await show()
	await page.findByText('Awards')
	const generate = page.getByText('Generate video')
	say({ battle: 0, work: 'searching', share: 0.5 })
	await page.findByText(/^Another account's generation is running\./)
	expect(api.wrappedEngines).toHaveBeenCalledTimes(1)
	expect(lines(page)[0]![1]).toBe('Search waits')

	end(['the engine crashed', null, null])
	await other
	expect(page.queryByText(/another account/i)).toBeNull()
	expect(page.queryByText(/the engine crashed/)).toBeNull()

	// Started while the other runs, one's own takes its place.
	void filmBattles(7, commander!.picks)
	fireEvent.click(generate)
	await page.findByText('Pause generation')
	expect(api.wrappedFilmCancel).toHaveBeenCalledTimes(1)
	expect(api.wrappedFilm.mock.calls.map(([account]) => account)).toEqual([
		7, 7, 4242,
	])
})

test('a generation that ends while its player is elsewhere is counted on the tab until that is opened', async () => {
	storage()
	const { end } = filming()
	const page = await show()
	const { pauseGeneration, wrappedCount } = await import('../store/wrapped')
	fireEvent.click(await page.findByText('Generate video'))
	// The tab is open: it says so itself.
	end([null, null, 'the engine crashed'])
	await page.findByText(/the engine crashed/)
	expect(wrappedCount()).toBe(0)

	fireEvent.click(page.getByText('Continue generation'))
	page.unmount()
	// Paused is not finished.
	await pauseGeneration()
	expect(wrappedCount()).toBe(0)

	const { filmBattles } = await import('../store/wrapped')
	const ended = filmBattles(4242, commander!.picks)
	end([null, null, null])
	await ended
	expect(wrappedCount()).toBe(1)

	// The app was closed before the player looked.
	vi.resetModules()
	const { seedSession } = await import('../store/testing')
	const again = await import('../store/wrapped')
	const users = {
		Other: { userId: 7 } as UserView,
		Sample_Commander: { userId: 4242 } as UserView,
	}
	seedSession({ me: 'Other', users }, 'bar.example')
	expect(again.wrappedCount()).toBe(0)
	seedSession({ me: 'Sample_Commander', users }, 'bar.example')
	expect(again.wrappedCount()).toBe(1)
	await open()
	expect(again.wrappedCount()).toBe(0)
})

test('the tab celebrates until a film is asked for, has dots while it is made, and never celebrates again', async () => {
	vi.useFakeTimers({ toFake: ['Date'], now: new Date('2027-01-01T12:00:00Z') })
	storage()
	const { end } = filming()
	const page = await open()
	const { filmBattles, pauseGeneration, wrappedMark } = await import(
		'../store/wrapped'
	)
	expect(wrappedMark()).toBe('party')

	api.wrappedSeason.mockRejectedValueOnce('offline')
	fireEvent.click(page.getByText('Generate video'))
	expect(wrappedMark()).toBe('dots')
	fireEvent.click(await page.findByText('Try again'))
	expect(wrappedMark()).toBe('dots')
	await vi.waitFor(() => expect(api.wrappedFilm).toHaveBeenCalled())
	expect(wrappedMark()).toBe('dots')
	await pauseGeneration()
	expect(wrappedMark()).toBeNull()

	const ended = filmBattles(4242, commander!.picks)
	expect(wrappedMark()).toBe('dots')
	end(['the engine crashed', null, null])
	await ended
	expect(wrappedMark()).toBeNull()

	// The app starts again, and nobody is logged in yet.
	vi.resetModules()
	const again = await import('../store/wrapped')
	expect(again.wrappedMark()).toBeNull()
})

test('the celebration lasts through the first visit to the tab, and no longer', async () => {
	vi.useFakeTimers({ toFake: ['Date'], now: new Date('2027-01-01T12:00:00Z') })
	storage()
	const { wrappedMark } = await import('../store/wrapped')
	expect(wrappedMark()).toBe('party')
	// A visit is one with nobody logged in, too.
	const page = await open(null)
	expect(wrappedMark()).toBe('party')

	// The app was closed with the tab open.
	vi.resetModules()
	const again = await import('../store/wrapped')
	expect(again.wrappedMark()).toBeNull()

	page.unmount()
	expect(wrappedMark()).toBeNull()
})

test('footage is offered while any of it is missing, and never after', async () => {
	api.wrappedFootage.mockResolvedValue(reel(FOOTAGE, FOOTAGE, FOOTAGE))
	const page = await show()
	await page.findByText('Awards')
	api.wrappedFilm.mockResolvedValue(['the engine crashed', null, null])
	fireEvent.click(page.getByText('Generate video'))
	await page.findByText('filmed,filmed,filmed')

	// A battle can have nothing worth filming.
	api.wrappedFootage.mockResolvedValue({
		...reel(FOOTAGE, null, FOOTAGE),
		whole: true,
	})
	api.wrappedFilm.mockResolvedValue([null, null, null])
	fireEvent.click(page.getByText('Continue generation'))
	await page.findByText('filmed,orders,filmed')
	expect(page.container.querySelector('.wr-combat')).toBeNull()
})

/** The page with all of the film filmed, and its control's question put. */
async function toDelete() {
	const whole = { ...reel(FOOTAGE, FOOTAGE, null), whole: true }
	api.wrappedFootage.mockResolvedValue(whole)
	api.wrappedFootageSize.mockResolvedValue(650_400_000)
	const page = await show()
	const control = await page.findByText('Delete footage, 650 MB')
	fireEvent.click(control)
	const press = (name: string) =>
		fireEvent.click(within(screen.getByRole('dialog')).getByText(name))
	return { page, control, press }
}

test('the footage is deleted once that was said twice, and can be made again', async () => {
	const { page, control, press } = await toDelete()
	expect(screen.getByRole('dialog').textContent).toMatch(/It frees 650 MB\./)
	press('Not now')
	expect(screen.queryByRole('dialog')).toBeNull()
	expect(api.wrappedFootageDelete).not.toHaveBeenCalled()

	fireEvent.click(control)
	api.wrappedFootageDelete.mockImplementation(async () => {
		api.wrappedFootage.mockResolvedValue(reel(null, null, null))
		api.wrappedFootageSize.mockResolvedValue(0)
	})
	press('Delete footage')
	// The film goes with it.
	await page.findByText('Generate video')
	expect(page.queryByText('Start the film')).toBeNull()
	expect(api.wrappedFootageDelete.mock.calls).toEqual([[4242]])
	expect(screen.queryByRole('dialog')).toBeNull()
	expect(page.queryByText(/^Delete footage/)).toBeNull()
	expect(page.container.querySelector('.wr-film')).toBeNull()
	expect(lines(page)[0]).toEqual([
		'Supreme Isthmus',
		'Search waits',
		'Filming waits',
	])
})

test('footage that will not go says why, and how much of it is left', async () => {
	const { control, press } = await toDelete()
	api.wrappedFootageDelete.mockRejectedValue('a file is in use')
	api.wrappedFootageSize.mockResolvedValue(200_000)
	press('Delete footage')
	await screen.findByText('a file is in use')
	expect(control.textContent).toBe('Delete footage, less than 1 MB')
	expect(screen.getByRole('dialog').textContent).toMatch(/frees less than 1 MB/)
})

test('a paused generation is no more to go on once its footage is deleted', async () => {
	api.wrappedFootageSize.mockResolvedValue(5_000_000)
	const { page, stop, ...store } = await next()
	expect(page.getByText('Delete footage, 5 MB')).toBeTruthy()
	void store.filmBattles(4242, commander!.picks)
	await page.findByText('Pause generation')
	expect(page.queryByText(/^Delete footage/)).toBeNull()
	await store.pauseGeneration()
	await store.pausedFor(() => {})
	expect(page.getByText(/goes on by itself/)).toBeTruthy()

	fireEvent.click(page.getByText('Delete footage, 5 MB'))
	fireEvent.click(screen.getByText('Delete footage'))
	await page.findByText('Generate video')
	expect(api.noteGeneration).toHaveBeenLastCalledWith(null)
	await vi.advanceTimersByTimeAsync(3_600_000)
	expect(api.wrappedFilm).toHaveBeenCalledTimes(1)
	stop()
})
