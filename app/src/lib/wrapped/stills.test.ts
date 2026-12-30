import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { BuildOrder } from '../../ipc/bindings/BuildOrder'
import type { FilmedShot } from '../../ipc/bindings/FilmedShot'
import type { Footage } from '../../ipc/bindings/Footage'
import type { WrappedSeason } from '../../ipc/bindings/WrappedSeason'
import { battleClip, clipVideo } from './clip'
import {
	type Film,
	type Material,
	draw,
	frames,
	makeFilm,
	prepare,
} from './film'
import type { Ctx } from './paint'
import { Relief } from './relief'
import { FPS, VICTORIES_AT, VICTORY_SECONDS } from './season'
import seasons from './seasons.sample.json'
import { Stills } from './stills'

const asked: string[] = []
const closed: string[] = []
beforeEach(() => {
	asked.length = 0
	closed.length = 0
	vi.stubGlobal('fetch', async (address: string) => {
		asked.push(address)
		return { ok: !address.includes('gone'), blob: async () => address }
	})
	vi.stubGlobal('createImageBitmap', async (address: string) => ({
		address,
		close: () => closed.push(address),
	}))
})
afterEach(() => vi.unstubAllGlobals())

const settled = () => new Promise((resolve) => setTimeout(resolve))

test('a late still is stood in for by the one before it, of its own shot only', async () => {
	const stills = new Stills('at/')
	stills.want(new Set(['b/one/0', 'b/one/1']))
	await stills.ready('b/one/0')
	expect(stills.show('b/one/0')).toMatchObject({ address: 'at/b/one/0' })

	stills.want(new Set(['b/one/2', 'b/two/0']))
	expect(stills.show('b/one/2')).toMatchObject({ address: 'at/b/one/0' })
	expect(stills.show('b/two/0')).toBeNull()
	expect(closed).not.toContain('at/b/one/0')

	await stills.ready('b/one/2')
	expect(stills.show('b/one/2')).toMatchObject({ address: 'at/b/one/2' })
	expect(closed).toEqual(['at/b/one/1', 'at/b/one/0'])
})

test('a still is asked for once while it is wanted, and one that is gone says so', async () => {
	const stills = new Stills('at/')
	stills.want(new Set(['b/one/0', 'b/gone/0']))
	stills.want(new Set(['b/one/0', 'b/gone/0']))
	expect(asked).toHaveLength(2)
	await expect(stills.ready('b/gone/0')).rejects.toThrow(/missing/)
	expect(stills.ready('b/one/0')).toBeNull()
})

test('a still that comes when it is no longer wanted is not kept', async () => {
	const stills = new Stills('at/')
	stills.want(new Set(['b/one/0']))
	stills.want(new Set(['b/one/9']))
	await settled()
	expect(closed).toEqual(['at/b/one/0'])
	expect(stills.ready('b/one/9')).toBeNull()
})

/** A canvas that takes every stroke, and whose text has no size. */
class Canvas {
	getContext(): unknown {
		const strokes: unknown = new Proxy(() => strokes, { get: () => strokes })
		const stroke = (_: object, name: string | symbol) =>
			name === 'measureText' ? () => ({}) : () => strokes
		return new Proxy({}, { get: stroke, set: () => true })
	}
}

const shot = (over: Partial<FilmedShot>): FilmedShot => ({
	key: over.moment!,
	start: 1000,
	x: 0,
	z: 0,
	moment: 'wide',
	card: null,
	hits: [],
	origin: null,
	...over,
})

/**
 * A film of three victories: the first two were filmed, and the first has
 * orders, so a `board`, unless that is left out. The first can miss shots.
 * Its base is by its first fight, or as `far` from that to the south.
 */
function filmed(
	board = true,
	missing: FilmedShot['key'][] = [],
	far = 0,
): Film {
	vi.stubGlobal('OffscreenCanvas', Canvas)
	const season = seasons[0] as unknown as WrappedSeason
	const of = (battle: string, shots: FilmedShot[]): Footage => ({
		battle,
		map: [8192, 8192],
		shots,
		metal: [],
		damage: [],
		bossKills: 0,
	})
	const orders = {
		colour: null,
		orders: Array.from(
			{ length: 20 },
			(_, i): BuildOrder => [10 + 40 * i, 100 * i, far, true, 1, 0],
		),
		sizes: {},
	}
	const material: Material = {
		orders: board ? [orders] : [],
		footage: [
			of(
				'main',
				[
					shot({ moment: 'close' }),
					shot({ moment: 'wide' }),
					shot({ moment: 'damage', hits: [[1100, 5]] }),
					shot({ moment: 'kills', hits: [[1100, 1]] }),
					shot({ key: 'end', moment: 'bossDown', card: 1 }),
				].filter(({ key }) => !missing.includes(key)),
			),
			of('second', [
				shot({
					key: 'boss',
					moment: 'boss',
					card: 2,
					hits: [
						[1010, 5],
						[1149, 5],
					],
				}),
			]),
			null,
		],
		stills: '',
	}
	return makeFilm(season, 'Sample_Commander', material)
}

/** The numbers of the stills `film` asks for between two seconds, by their shot. */
async function between(film: Film, from: number, to: number) {
	asked.length = 0
	for (let n = from * FPS; n < to * FPS; n++) void prepare(film, n, 0)
	await settled()
	const numbers: Record<string, number[]> = {}
	for (const address of asked) {
		const [, name, number] = /^(.*)\/(\d+)$/.exec(address)!
		numbers[name!] = [...(numbers[name!] ?? []), Number(number)]
	}
	return numbers
}

const SECOND = VICTORIES_AT + VICTORY_SECONDS

test('the film asks only for stills a shot has, each scene from its own shot', async () => {
	const film = filmed()
	const asks = (from: number, to: number) => between(film, from, to)
	const whole = Object.values(await asks(0, frames(film) / FPS)).flat()
	expect([Math.min(...whole), Math.max(...whole)]).toEqual([0, 179])
	expect(Object.keys(await asks(0, 5))).toEqual(['main/close'])
	// The battle is asked for when it begins to come up through the board, on
	// the melody's note. Its six seconds fill the eight up to the first burst.
	expect(await asks(5, 28)).toEqual({})
	const all = Array.from({ length: 180 }, (_, i) => i)
	expect(await asks(28, 36)).toEqual({ 'main/wide': all })
	expect((await asks(35, 36))['main/wide']).toEqual(all.slice(157))
	expect(await asks(36, 42)).toEqual({ 'main/damage': all })
	expect(Object.keys(await asks(42, 48))).toEqual(['main/kills'])

	// The boss is seen at half speed, up to a moment after the last hit on it.
	const second = await asks(SECOND, SECOND + VICTORY_SECONDS)
	expect(second['second/boss']![0]).toBe(30)
	expect(second['second/boss']!.at(-1)).toBe(149)
	expect(await asks(SECOND + VICTORY_SECONDS, frames(film) / FPS)).toEqual({})
})

test('without a board the battle comes on the beat, at the speed it was filmed', async () => {
	const film = filmed(false)
	expect(await between(film, 5, 30)).toEqual({})
	expect(await between(film, 30, 36)).toEqual({
		'main/wide': Array.from({ length: 180 }, (_, i) => i),
	})
})

test('a card has its own shot alone, which rests on its end', async () => {
	const film = filmed()
	expect(await between(film, SECOND - 1, SECOND)).toEqual({
		'main/end': [176, 177, 178, 179],
	})
})

test.each<[missing: string[], shown: string[], from: number]>([
	[[], ['wide', 'damage', 'kills'], 30],
	[['damage'], ['wide', 'kills'], 30],
	[['wide'], ['damage', 'kills'], 36],
	[['wide', 'damage'], ['kills'], 36],
])(
	'the featured battle by itself, without %j, is %j, and the music is where the film has it with them',
	(missing, shown, from) => {
		const clip = battleClip(filmed(true, missing), '')!
		const video = clipVideo(clip)
		expect(video).toMatchObject({ from, seconds: 6 * shown.length })
		for (let n = 0; n < video.seconds * FPS; n++) void video.prepare(n, 1)
		// Every still of a shot, and then the next shot's.
		const stills = (key: string) =>
			Array.from({ length: 180 }, (_, i) => `main/${key}/${i}`)
		expect(asked).toEqual(shown.flatMap(stills))
	},
)

test('the approach without the fight it leads to is no battle by itself, and neither is nothing', () => {
	expect(battleClip(filmed(true, ['damage', 'kills']), '')).toBeNull()
	expect(battleClip(makeFilm(filmed().season, ''), '')).toBeNull()
})

test('only where the board dissolves into its battle are two pictures in a frame, and never stills of two shots', async () => {
	const board = vi.spyOn(Relief.prototype, 'draw').mockReturnValue()
	const want = vi.spyOn(Stills.prototype, 'want')
	const film = filmed()
	const ctx = new Canvas().getContext() as Ctx
	/** The frames that have the board and a still of the battle. */
	const both: number[] = []
	for (let n = 0; n < frames(film); n++) {
		board.mockClear()
		await prepare(film, n, 0)
		draw(ctx, n, film)
		const stills = want.mock.lastCall![0].size
		expect(stills).toBeLessThan(2)
		if (stills > 0 && board.mock.calls.length > 0) both.push(n)
	}
	vi.restoreAllMocks()

	expect(both).toEqual(Array.from({ length: 3 * FPS }, (_, i) => 28 * FPS + i))
})

test('the board stays over a base that is out of sight from the first fight, and never stops', () => {
	const board = vi.spyOn(Relief.prototype, 'draw').mockReturnValue()
	const ctx = new Canvas().getContext() as Ctx
	const seen = (film: Film) => {
		board.mockClear()
		for (let n = 25 * FPS; n < 31 * FPS; n++) draw(ctx, n, film)
		return board.mock.calls.map(([, , come, landing]) => ({ come, landing }))
	}
	const near = seen(filmed())
	const far = seen(filmed(true, [], 7000))
	vi.restoreAllMocks()

	expect(near.every(({ landing }) => landing)).toBe(true)
	expect(far.some(({ landing }) => landing)).toBe(false)
	expect(far).toHaveLength(6 * FPS)
	expect(far.every(({ come }, i) => i === 0 || come > far[i - 1]!.come)).toBe(
		true,
	)
	expect(far.at(-1)!.come).toBeLessThanOrEqual(1)
})

/** A canvas, and what is written on it. */
function written() {
	const told: string[] = []
	class Page extends Canvas {
		getContext(): unknown {
			const write = (text: string) => told.push(text)
			return new Proxy(super.getContext() as object, {
				get: (strokes, name) =>
					name === 'fillText'
						? write
						: name === 'measureText'
							? (text: string) => ({
									width: 10 * text.length,
									actualBoundingBoxLeft: 0,
									actualBoundingBoxRight: 10 * text.length,
									actualBoundingBoxAscent: 10,
									actualBoundingBoxDescent: 0,
								})
							: Reflect.get(strokes, name),
				set: () => true,
			})
		}
	}
	vi.stubGlobal('OffscreenCanvas', Page)
	const ctx = new Page().getContext() as Ctx
	return { ctx, told }
}

test('a victory without a team is called solo', () => {
	const { season } = filmed()
	const { ctx, told } = written()
	const says = (size: number) => {
		told.length = 0
		const picks = season.picks.map((pick) => ({ ...pick, size }))
		const film = makeFilm({ ...season, picks }, 'Sample_Commander')
		for (let t = 50; t < film.seconds; t += 4) draw(ctx, t * FPS, film)
		return told.join('').toUpperCase()
	}
	const team = says(8)
	expect(team).toContain('8 ON YOUR TEAM')
	expect(team).toContain('OTHER TEAMS')
	const solo = says(1)
	expect(solo).toContain('SOLO')
	expect(solo).not.toMatch(/YOUR TEAM|OTHER TEAMS/)
})

test('the featured battle by itself says where it is from and against whom, without its map, in each of its shots', async () => {
	const { ctx, told } = written()
	const film = filmed()
	const video = clipVideo(battleClip(film, '')!)
	for (const n of [90, 270, 450]) {
		told.length = 0
		await video.prepare(n, 0)
		video.draw(ctx, n)
		const says = told.join('').toUpperCase()
		const { map, opponent } = film.season.picks[0]!
		for (const word of ['PVE.BAR', opponent, 'BEST MOMENTS'])
			expect(says).toContain(word.toUpperCase())
		expect(says).not.toContain(map.toUpperCase())
	}
})

test.each<[missing: string[]]>([
	[[]],
	[['wide']],
	[['damage']],
	[['damage', 'kills']],
])(
	'the featured battle says once where it is from, at every moment, without %j too',
	async (missing) => {
		const { ctx, told } = written()
		const film = filmed(true, missing)
		vi.spyOn(Relief.prototype, 'draw').mockReturnValue()
		for (let t = 24; t < 48; t++) {
			told.length = 0
			await prepare(film, t * FPS, 0)
			draw(ctx, t * FPS, film)
			expect(told.join('').split('pve.bar Wrapped')).toHaveLength(2)
		}
		vi.restoreAllMocks()
	},
)

test('the board moves on while it dissolves into the battle, and the two have one camera', async () => {
	const board = vi.spyOn(Relief.prototype, 'draw').mockReturnValue()
	const want = vi.spyOn(Stills.prototype, 'want')
	const film = filmed()
	const ctx = new Canvas().getContext() as Ctx
	/**
	 * The frames the board is drawn in: how far it has come, how far through
	 * the shot its camera is, and the still of the battle with it.
	 */
	const boards: { n: number; come: number; through: number; still: number }[] =
		[]
	for (let n = 27 * FPS; n < 32 * FPS; n++) {
		board.mockClear()
		void prepare(film, n, 0)
		draw(ctx, n, film)
		const [, , come, landing] = board.mock.calls[0] ?? []
		const [name] = want.mock.lastCall![0]
		const still = name === undefined ? -1 : Number(name.split('/').at(-1))
		if (landing)
			boards.push({ n, come: come!, through: landing.through, still })
	}
	vi.restoreAllMocks()

	// It is there in every frame until it is gone, three seconds after the note.
	expect(boards.map(({ n }) => n)).toEqual(
		Array.from({ length: 4 * FPS }, (_, i) => 27 * FPS + i),
	)
	// Its camera moves on in every frame.
	const rising = (values: number[], apart = 1) =>
		values.every((value, i) => i < apart || value > values[i - apart]!)
	expect(rising(boards.map(({ through }) => through))).toBe(true)
	// It has come to the battle's camera when the battle is first seen, and
	// from there the two are at the same still of the shot.
	const alone = boards.filter(({ still }) => still < 0)
	const shared = boards.filter(({ still }) => still >= 0)
	expect(alone.every(({ come }) => come < 1)).toBe(true)
	expect(shared[0]).toMatchObject({ n: 28 * FPS, come: 1, still: 0 })
	expect(shared.map(({ through }) => Math.floor(through * 179 + 1e-6))).toEqual(
		shared.map(({ still }) => still),
	)
	// The battle moves on too: no still of it stays for more than two frames.
	expect(
		rising(
			shared.map(({ still }) => still),
			2,
		),
	).toBe(true)
})
