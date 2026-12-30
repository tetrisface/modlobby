/**
 * A lit relief map of a battle's build orders. A block as large as its building
 * stands where it was ordered. Where that size is not known, a tower does, and
 * grows with the orders given around it.
 */
import type { BuildOrders } from '../../ipc/bindings/BuildOrders'
import { blur } from './blur'
import {
	type Ctx,
	HEIGHT,
	PAPER,
	WIDTH,
	clamp,
	disc,
	fade,
	label,
	line,
	polygon,
	surface,
	trace,
} from './paint'

type Rgb = readonly [number, number, number]

const STEEL: Rgb = [98, 151, 177]
const AMBER: Rgb = [255, 183, 66]
/** The board's half width, in cells. */
const REACH = 68
/** The lights are blurred at a quarter of the film's size. */
const GLOW = 4
/** A square of the build grid, in elmos (the engine's length unit). */
const SQUARE = 16
/** The size of a large block's rims and storeys, in elmos: half five squares. */
const GRAIN = 40

const tint = ([r, g, b]: Rgb, gain = 1, lift = 0): Rgb => {
	const shift = (v: number) => Math.min(255, Math.trunc(v * gain + lift))
	return [shift(r), shift(g), shift(b)]
}
const css = ([r, g, b]: Rgb) =>
	`#${((r << 16) | (g << 8) | b).toString(16).padStart(6, '0')}`

/** How many of the sorted `times` are at or before `frame`. */
export function countUntil(times: readonly number[], frame: number): number {
	let [low, high] = [0, times.length]
	while (low < high) {
		const middle = (low + high) >> 1
		if (times[middle]! <= frame) low = middle + 1
		else high = middle
	}
	return low
}

/** An octagon's corners, cut at the edges. */
const CORNERS = [
	[-0.68, -1],
	[0.68, -1],
	[1, -0.68],
	[1, 0.68],
	[0.68, 1],
	[-0.68, 1],
	[-1, 0.68],
	[-1, -0.68],
] as const

/** What stands on the board. */
type Model = {
	color: Rgb
	tier: number
	/** What its rims and storeys are measured in, in pixels. */
	radius: number
	/** From its middle to its sides, in radii. */
	reach: readonly [across: number, down: number]
}

/** How much further than a tower's a model's corners are from its middle. */
const beyond = ([across, down]: Model['reach']) =>
	Math.hypot(across, down) - Math.SQRT2

/** A model `2 + beyond` radii to each side of its foot and `5 + beyond` high. */
function build(
	{ color, tier, radius, reach }: Model,
	heading: number,
	pitch: number,
): OffscreenCanvas {
	const more = beyond(reach)
	const [middle, ground] = [2 + more, 5 + more]
	const { canvas, ctx } = surface(
		Math.ceil(2 * middle * radius),
		Math.ceil((ground + middle) * radius),
	)
	const [c, s] = [Math.cos(heading), Math.sin(heading)]
	const corners = CORNERS.map(([x, z]) => [c * x - s * z, s * x + c * z])
	const edge = Math.max(0.5, radius / 10)

	const ring = (size: number, height: number) =>
		CORNERS.map(([cornerX, cornerZ]) => {
			const x = cornerX * size + Math.sign(cornerX) * (reach[0] - 1)
			const z = cornerZ * size + Math.sign(cornerZ) * (reach[1] - 1)
			return [
				(middle + c * x - s * z) * radius,
				(ground + (s * x + c * z) * pitch - height) * radius,
			] as const
		})
	/** One storey: the sides that face us, then its roof. */
	function course(size: number, foot: number, height: number, color: Rgb) {
		const [low, top] = [ring(size, foot), ring(size, foot + height)]
		corners.forEach(([x, z], i) => {
			const before = (i + 7) % 8
			const [x0, z0] = corners[before]!
			if (x! >= x0!) return
			const light = 0.26 + 0.38 * Math.max(0, z! - z0!)
			polygon(ctx, css(tint(color, light, 9)), [
				low[before]!,
				low[i]!,
				top[i]!,
				top[before]!,
			])
		})
		polygon(ctx, css(color), top)
		line(ctx, css(tint(color, 0.84, 59)), edge, [...top, top[0]!])
	}

	ctx.beginPath()
	ctx.ellipse(
		(middle - 0.04) * radius,
		(ground + 0.5) * radius,
		(1.84 + more) * radius,
		(1.15 + more * pitch) * radius,
		0,
		0,
		2 * Math.PI,
	)
	ctx.fillStyle = fade('#010812', 150)
	ctx.fill()
	course(1.05, 0, 0.24, [41, 69, 81])
	const height = 0.6 + tier * 0.58
	course(0.81, 0.24, height, color)
	for (let n = 0; n < tier; n++)
		course(0.84, 0.55 + n * 0.58, 0.09, tint(color, 0.8, 53))
	course(0.91, height + 0.24, 0.17, color)
	polygon(ctx, css(tint(color, 0.26, 16)), ring(0.65, height + 0.42))
	if (tier >= 2) {
		course(0.47, height + 0.42, 0.36, tint(color, 1, 25))
		line(ctx, '#c4f6ff', edge, [
			[middle * radius, (ground - 0.78 - height) * radius],
			[middle * radius, (ground - 1.35 - height) * radius],
		])
	} else polygon(ctx, css(tint(color, 1, 48)), ring(0.41, height + 0.44))
	return canvas
}

/** The shot the board comes down to, on a map of this width and height. */
export type Landing = {
	shot: { x: number; z: number }
	map: readonly [number, number]
	/** How far through the shot its camera is, from 0 to 1: below 0 before it. */
	through: number
}

type Cell = { x: number; z: number; mine: boolean; times: number[] }

/** A building of a known size, from its order to one that takes its place. */
type Block = {
	x: number
	z: number
	mine: boolean
	from: number
	until: number
	/** From its middle to its sides, in elmos. */
	reach: readonly [across: number, down: number]
}

/** A block's storeys: none on a wall, one on a wind generator, two on a factory. */
const storeys = ([across, down]: Block['reach']) =>
	clamp(Math.round(Math.min(across, down) / SQUARE) - 1, 0, 2)

export class Relief {
	/** The frame of the last order. */
	readonly last: number
	/** When the player gave each of their own. */
	readonly personal: number[]
	readonly #color: Rgb
	readonly #allies: boolean
	readonly #cells: Cell[]
	readonly #blocks: Block[] = []
	/** Where the board's middle is on the map, and how wide its squares are. */
	readonly #middle: { x: number; z: number }
	readonly #unit: number
	/** Models as last drawn: each looks the same until the board turns. */
	readonly #models = new Map<string, OffscreenCanvas>()
	#facing = ''
	readonly #halo = surface(WIDTH / GLOW, HEIGHT / GLOW)

	private constructor({ colour, orders, sizes }: BuildOrders) {
		this.last = Math.max(1, orders.at(-1)![0])
		this.#color = colour ?? AMBER
		this.personal = orders.filter(([, , , mine]) => mine).map(([at]) => at)
		this.#allies = this.personal.length < orders.length
		const span = (values: number[]) => {
			const least = values.reduce((a, b) => Math.min(a, b))
			const most = values.reduce((a, b) => Math.max(a, b))
			return { middle: (least + most) / 2, width: most - least }
		}
		const [across, down] = [
			span(orders.map(([, x]) => x)),
			span(orders.map(([, , z]) => z)),
		]
		const unit = Math.max(across.width, down.width, 1024) / 74
		this.#middle = { x: across.middle, z: down.middle }
		this.#unit = unit
		const cells = new Map<string, Cell>()
		/** What was last ordered on each square of the build grid. */
		const ground = new Map<number, Block>()
		for (const [at, east, south, mine, building, turns] of orders) {
			const size = sizes[building]
			if (size) {
				const [wide, deep] = turns % 2 ? [size[1], size[0]] : size
				const block: Block = {
					x: (east - across.middle) / unit,
					z: (south - down.middle) / unit,
					mine,
					from: at,
					until: Infinity,
					reach: [wide / 2, deep / 2],
				}
				for (let x = east - wide / 2; x < east + wide / 2; x += SQUARE)
					for (let z = south - deep / 2; z < south + deep / 2; z += SQUARE) {
						const before = ground.get(x * 65536 + z)
						if (before) before.until = Math.min(before.until, at)
						ground.set(x * 65536 + z, block)
					}
				this.#blocks.push(block)
				continue
			}
			const x = Math.round((east - across.middle) / unit)
			const z = Math.round((south - down.middle) / unit)
			const key = `${x} ${z} ${mine}`
			const cell = cells.get(key) ?? { x, z, mine, times: [] }
			cell.times.push(at)
			cells.set(key, cell)
		}
		this.#cells = [...cells.values()]
	}

	/** The map of `orders`, or nothing when none is the player's own. */
	static of(orders: BuildOrders | null | undefined): Relief | null {
		return orders?.orders.some(([, , , mine]) => mine)
			? new Relief(orders)
			: null
	}

	/**
	 * Where the board is seen from as `u` goes from 0 to 1. With a `landing` it
	 * comes down to the camera of that shot and then moves as that does, so the
	 * battle can come in over a board that never stops.
	 */
	camera(u: number, landing?: Landing) {
		let angle = -0.85 + u * 1.14
		let pitch = 0.48 + 0.16 * u
		let zoom = 20 + 4 * u
		let nearing = 1 / 143
		let push = 0
		let [toX, toZ] = [0, 0]
		if (landing) {
			// The wide camera of `capture.lua` at the ground, 50 degrees tall, on
			// its way through the shot. Before the shot it is at its first pace.
			const { shot, map, through } = landing
			const within = Math.max(0, through)
			const moved = 0.35 * through + 0.65 * within ** 2 * (3 - 2 * within)
			const [back, up] = [2460 - 600 * moved, 2100 - 900 * moved]
			const distance = Math.hypot(back, up)
			const focal = HEIGHT / 2 / Math.tan((25 * Math.PI) / 180)
			// Slow at its end, so the board meets the camera at the camera's pace.
			push = u ** 2 * (3 - 2 * u)
			// On its way the board is further back on the camera's own turn about
			// the shot, by up to 1.38 shots, and comes along it. So it turns the
			// way the camera goes on turning, wherever the shot is, and at the
			// camera's rate where the two meet: the eye is carried from the one
			// into the other.
			const along = moved - 1.38 * (1 - push)
			const bearing = Math.atan2(map[0] / 2 - shot.x, shot.z - map[1] / 2)
			toX = ((shot.x - this.#middle.x) / this.#unit) * push
			toZ = ((shot.z - this.#middle.z) / this.#unit) * push
			angle = -(bearing + 0.7 - 0.54 * along)
			pitch += push * (up / distance - pitch)
			zoom += push * ((this.#unit * focal) / distance - zoom)
			nearing += push * ((this.#unit * back) / distance ** 2 - nearing)
		}
		return { angle, pitch, zoom, nearing, push, toX, toZ }
	}

	/** `camera`, and where it has a place on the board in the picture. */
	#lens(u: number, landing?: Landing) {
		const camera = this.camera(u, landing)
		const { angle, pitch, zoom, nearing, push, toX, toZ } = camera
		const [sin, cos] = [Math.sin(angle), Math.cos(angle)]
		const project = (east: number, south: number) => {
			const [x, z] = [east - toX, south - toZ]
			const depth = z * cos + x * sin
			const scale = zoom / Math.max(0.3, 1 - depth * nearing)
			return {
				x: WIDTH / 2 + 120 * (1 - push) + scale * (x * cos - z * sin),
				y: 515 + 35 * push + depth * scale * pitch,
				scale,
			}
		}
		return { ...camera, project }
	}

	/** How much that stands at `frame` is in sight from a `landing`. */
	inSight(frame: number, landing: Landing): number {
		const { project } = this.#lens(1, landing)
		const standing = [
			...this.#cells.filter(({ times }) => times[0]! <= frame),
			...this.#blocks.filter(
				({ from, until }) => from <= frame && frame < until,
			),
		]
		return standing.filter(({ x, z }) => {
			const at = project(x, z)
			return at.x > 0 && at.x < WIDTH && at.y > 0 && at.y < HEIGHT
		}).length
	}

	/** The board as of `frame`, seen from where `camera` says. */
	draw(ctx: Ctx, frame: number, u: number, landing?: Landing) {
		const { angle, pitch, zoom, project } = this.#lens(u, landing)
		this.#grid(ctx, project, zoom / 0.3)
		const towers = this.#cells.flatMap(({ x, z, mine, times }) => {
			const count = countUntil(times, frame)
			if (count === 0) return []
			const at = project(x, z)
			return {
				...at,
				mine,
				since: times[count - 1]!,
				tier: Math.min(4, 31 - Math.clz32(count)),
				radius: Math.max(4, Math.round(at.scale * (mine ? 0.48 : 0.38))),
				reach: [1, 1] as const,
				beam: 1,
			}
		})
		const blocks = this.#blocks.flatMap(
			({ x, z, mine, from, until, reach }) => {
				if (frame < from || frame >= until) return []
				const at = project(x, z)
				const grain = Math.min(...reach, GRAIN)
				return {
					...at,
					mine,
					since: from,
					tier: storeys(reach),
					// In halves, so a small one does not grow by jumps, and never lost.
					radius: Math.max(
						2,
						Math.round((2 * at.scale * grain) / this.#unit) / 2,
					),
					reach: [reach[0] / grain, reach[1] / grain] as const,
					// A wall is many orders: each has a small light.
					beam: grain / GRAIN,
				}
			},
		)
		const tiles = [...towers, ...blocks]
			.filter(({ x, y }) => x > -80 && x < 2000 && y > 0 && y < 1250)
			.sort((a, b) => a.y - b.y || a.x - b.x)
		const heading = Math.round(angle * 16) / 16
		const tilt = Math.round(pitch * 16) / 16
		this.#face(`${heading} ${tilt}`)
		const lights: Light[] = []
		for (const { x, y, mine, since, tier, radius, reach, beam } of tiles) {
			const color = mine ? this.#color : STEEL
			const more = beyond(reach)
			ctx.drawImage(
				this.#model({ color, tier, radius, reach }, heading, tilt),
				Math.round(x - (2 + more) * radius),
				Math.round(y - (5 + more) * radius),
			)
			const age = frame - since
			const hot = 1 - age / (this.last / 38)
			if (hot <= 0) continue
			const top = y - (1 + tier * 0.58) * radius
			line(ctx, fade(css(tint(color, 0.65, 95)), 210 * hot), mine ? 2 : 1, [
				[x, top],
				[x, top - hot * beam * (mine ? 154 : 61)],
			])
			disc(ctx, PAPER, x, top, 2 * beam)
			lights.push({ x: x / GLOW, y: top / GLOW, color: tint(color, hot, 55) })
		}
		this.#shine(ctx, lights)
	}

	#grid(
		ctx: Ctx,
		project: (x: number, z: number) => { x: number; y: number; scale: number },
		nearest: number,
	) {
		const rail = (x: number, z: number, dx: number, dz: number) => {
			const points: [number, number][] = []
			for (let step = -REACH; step <= REACH; step += 4) {
				const at = project(x + step * dx, z + step * dz)
				if (at.scale < nearest) points.push([at.x, at.y])
			}
			trace(ctx, points)
			ctx.stroke()
		}
		ctx.lineWidth = 1
		for (let n = -65; n <= 65; n += 2) {
			ctx.strokeStyle = fade('#79cede', n % 5 === 0 ? 72 : 21)
			rail(n, 0, 0, 1)
			rail(0, n, 1, 0)
		}
		const mark = fade('#9ce5e7', 173)
		for (let x = -40; x <= 40; x += 10)
			for (let z = -40; z <= 40; z += 10) {
				const at = project(x, z)
				line(ctx, mark, 1, [
					[at.x - 4, at.y],
					[at.x + 4, at.y],
				])
				line(ctx, mark, 1, [
					[at.x, at.y - 4],
					[at.x, at.y + 4],
				])
			}
	}

	#face(facing: string) {
		if (this.#facing !== facing) this.#models.clear()
		this.#facing = facing
	}

	#model(model: Model, heading: number, pitch: number) {
		const key = `${model.color} ${model.tier} ${model.radius} ${model.reach}`
		const known = this.#models.get(key)
		if (known) return known
		const made = build(model, heading, pitch)
		this.#models.set(key, made)
		return made
	}

	/** The light the newest orders throw around them. */
	#shine(ctx: Ctx, lights: Light[]) {
		if (lights.length === 0) return
		const { canvas, ctx: halo } = this.#halo
		halo.putImageData(
			new ImageData(
				glare(lights, canvas.width, canvas.height),
				canvas.width,
				canvas.height,
			),
			0,
			0,
		)
		ctx.drawImage(canvas, 0, 0, WIDTH, HEIGHT)
	}

	/** Whose towers are whose. */
	legend(ctx: Ctx) {
		const rows: [number, string, Rgb][] = [[128, 'YOU', this.#color]]
		if (this.#allies) rows.push([182, 'ALLIES', STEEL])
		for (const [y, who, color] of rows) {
			label(ctx, 1716, y, who, 24, { align: 'right', space: 4 })
			const swatch = [
				[1745, y + 12],
				[1758, y - 12],
				[1800, y - 12],
				[1787, y + 12],
				[1745, y + 12],
			] as const
			polygon(ctx, css(color), swatch)
			line(ctx, PAPER, 2, swatch)
		}
	}
}

export type Light = { x: number; y: number; color: Rgb }

/** How far a light reaches before it is blurred, and how far it is blurred. */
const LAMP = 5

/**
 * The lights as blurred discs, in RGBA: the brighter a spot, the more it
 * covers. Worked out here because WebKit's canvas has no blur of its own.
 */
export function glare(
	lights: readonly Light[],
	width: number,
	height: number,
): Uint8ClampedArray<ArrayBuffer> {
	const planes = [0, 1, 2].map(() => new Float32Array(width * height))
	for (const { x, y, color } of lights)
		for (let row = Math.ceil(y - LAMP); row <= y + LAMP; row++)
			for (let column = Math.ceil(x - LAMP); column <= x + LAMP; column++) {
				const outside =
					row < 0 ||
					row >= height ||
					column < 0 ||
					column >= width ||
					(row - y) ** 2 + (column - x) ** 2 > LAMP ** 2
				if (outside) continue
				for (const plane of [0, 1, 2] as const)
					planes[plane]![row * width + column] = color[plane]
			}
	const [red, green, blue] = planes.map((plane) => blur(plane, width, height))
	const pixels = new Uint8ClampedArray(4 * width * height)
	for (let at = 0; at < red!.length; at++) {
		const [r, g, b] = [red![at]!, green![at]!, blue![at]!]
		pixels[4 * at] = r
		pixels[4 * at + 1] = g
		pixels[4 * at + 2] = b
		pixels[4 * at + 3] = 0.299 * r + 0.587 * g + 0.114 * b
	}
	return pixels
}
