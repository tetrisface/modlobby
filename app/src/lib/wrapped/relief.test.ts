import { afterEach, expect, test, vi } from 'vitest'
import type { BuildOrder } from '../../ipc/bindings/BuildOrder'
import type { BuildOrders } from '../../ipc/bindings/BuildOrders'
import { blur } from './blur'
import type { Ctx } from './paint'
import { type Landing, Relief, countUntil } from './relief'

afterEach(() => vi.unstubAllGlobals())

test('the count under the relief takes in the orders of the frame itself', () => {
	const times = [30, 30, 90, 400]
	const counts = [0, 30, 89, 90, 1000].map((frame) => countUntil(times, frame))
	expect(counts).toEqual([0, 2, 2, 3, 4])
})

test('a blurred light stays in its place, as bright in all and even to each side', () => {
	const [width, height] = [64, 48]
	const plane = new Float32Array(width * height)
	plane[20 * width + 30] = 1000
	const lit = blur(plane, width, height)
	const at = (x: number, y: number) => lit[y * width + x]!
	expect(lit.reduce((sum, light) => sum + light, 0)).toBeCloseTo(1000, 0)
	expect(Math.max(...lit)).toBe(at(30, 20))
	expect(at(24, 20)).toBeCloseTo(at(36, 20), 4)
	expect(at(30, 14)).toBeCloseTo(at(30, 26), 4)
	expect(at(24, 20)).toBeCloseTo(at(30, 14), 4)
})

/** A canvas that takes every stroke. */
const strokes: unknown = new Proxy(() => strokes, { get: () => strokes })
class Canvas {
	constructor(
		readonly width: number,
		readonly height: number,
	) {}
	getContext = () => strokes
}

/** What stands on a board as of `frame`: each one's place and size. */
function standing(relief: Relief, frame: number, landing?: Landing) {
	const drawn: { x: number; y: number; width: number; height: number }[] = []
	const model = ({ width, height }: Canvas, x: number, y: number) =>
		drawn.push({ x, y, width, height })
	const ctx = new Proxy(
		{},
		{
			get: (_, name) => (name === 'drawImage' ? model : () => strokes),
			set: () => true,
		},
	)
	relief.draw(ctx as Ctx, frame, 1, landing)
	return drawn
}

/** Two orders out of sight, which hold the board's scale. */
const AROUND: BuildOrder[] = [
	[1, 0, 0, true, 99, 0],
	[2, 8000, 8000, true, 99, 0],
]
const boardOf = (orders: BuildOrder[], sizes: BuildOrders['sizes'] = {}) =>
	Relief.of({ colour: null, orders: [...AROUND, ...orders], sizes })!
const WALL = 1
const FACTORY = 2
const SIZES: BuildOrders['sizes'] = { [WALL]: [32, 32], [FACTORY]: [144, 96] }

test('a block is as large as its building, and one of no known size is the tower it always was', () => {
	vi.stubGlobal('OffscreenCanvas', Canvas)
	const at = (unit: number, turns = 0): BuildOrder => {
		const middle = unit === FACTORY ? 4008 : 4000
		return [10, middle, middle, true, unit, turns]
	}
	const middle = (order: BuildOrder, sizes?: BuildOrders['sizes']) => {
		const [block, ...others] = standing(boardOf([order], sizes), 9000)
		expect(others).toHaveLength(0)
		return block!
	}
	const tower = middle(at(WALL))
	expect(middle(at(WALL), SIZES).width).toBeLessThan(tower.width)
	expect(middle(at(FACTORY), SIZES).width).toBeGreaterThan(tower.width)
	expect(middle(at(WALL), { [FACTORY]: [144, 96] })).toEqual(tower)
	const turned = middle(at(FACTORY, 1), SIZES)
	expect(turned).toEqual(middle(at(FACTORY), { [FACTORY]: [96, 144] }))
})

test('a building stands until something else is ordered in its place', () => {
	vi.stubGlobal('OffscreenCanvas', Canvas)
	const board = boardOf(
		[
			[10, 4000, 4000, true, WALL, 0],
			// Told to a second builder, and one that touches it.
			[12, 4000, 4000, true, WALL, 0],
			[14, 4032, 4000, true, WALL, 0],
			[30, 4008, 4016, true, FACTORY, 0],
		],
		SIZES,
	)
	const counts = [5, 11, 13, 20, 31].map(
		(frame) => standing(board, frame).length,
	)
	expect(counts).toEqual([0, 1, 1, 2, 1])
})

test('a board that has come down to a shot moves on with its camera', () => {
	vi.stubGlobal('OffscreenCanvas', Canvas)
	const relief = Relief.of({
		colour: null,
		orders: [
			[10, 2000, 2000, true, 1, 0],
			[20, 6000, 3000, true, 1, 0],
		],
		sizes: {},
	})!
	/** Where its towers are drawn with the camera `through` its shot. */
	const towers = (through: number) => {
		const shot = { x: 4000, z: 2500 }
		return standing(relief, 9000, { shot, map: [8192, 8192], through })
	}
	expect(towers(0)).toHaveLength(2)
	expect(towers(0)).toEqual(towers(0))
	expect(towers(0.1)).not.toEqual(towers(0))
})

test.each([
	['north-east', 12000, 2000],
	['south-east', 12000, 6000],
	['south-west', 4000, 6000],
	['north-west', 4000, 2000],
])(
	'the board turns the way the camera of a shot in the %s goes on turning',
	(_, x, z) => {
		vi.stubGlobal('OffscreenCanvas', Canvas)
		const relief = Relief.of({
			colour: null,
			orders: [[10, 8000, 4000, true, 1, 0]],
			sizes: {},
		})!
		const map = [16384, 8192] as const
		/** The board's angle with the camera `through` its shot, or before it. */
		const angle = (through: number) => {
			const landing: Landing = { shot: { x, z }, map, through }
			return relief.camera(Math.min(1, 1 + through), landing).angle
		}
		const turns = (from: number, to: number) =>
			Array.from({ length: 60 }, (_, i) => {
				const step = (to - from) / 60
				return angle(from + (i + 1) * step) - angle(from + i * step)
			})

		// `capture.lua` has the wide camera at the direction from the map's middle
		// to the shot plus 0.7, and at plus 0.16 when its shot ends. The board
		// counts its angle the other way round.
		const bearing = Math.atan2(map[0] / 2 - x, z - map[1] / 2)
		expect(angle(0)).toBeCloseTo(-(bearing + 0.7))
		expect(angle(1)).toBeCloseTo(-(bearing + 0.16))
		// On its way to the shot it turns that same way, and nowhere back.
		expect(Math.min(...turns(-1, 0), ...turns(0, 1))).toBeGreaterThan(0)
		// Where it meets the camera it turns as fast as the camera does.
		const [last, first] = [angle(0) - angle(-0.001), angle(0.001) - angle(0)]
		expect(last / first).toBeCloseTo(1, 1)
	},
)
