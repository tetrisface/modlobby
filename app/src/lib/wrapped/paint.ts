/**
 * The film's brushes. Positions are in its 1920 × 1080 picture, and an `alpha`
 * goes from 0 to 255.
 */

export const WIDTH = 1920
export const HEIGHT = 1080
export const GOLD = '#ffbb58'
export const PAPER = '#fff6e3'
export const ICE = '#a7c2ce'
export const RED = '#ff7759'
export const DARK = '#03070a'

/** The page's canvas while it plays, a worker's while it is saved. */
export type Ctx = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D

type Point = readonly [x: number, y: number]

/** The film's own names for its two fonts; see `fonts.ts`. */
export const TEXT_FONT = 'Wrapped Text'
export const DISPLAY_FONT = 'Wrapped Display'
/** Text from this size on is set in the display font, and shaded. */
const DISPLAY_FROM = 65

export const clamp = (value: number, least: number, most: number) =>
	Math.max(least, Math.min(most, value))

/** Fast at first, slow at the end, over `value` from 0 to 1. */
export const ease = (value: number) => 1 - (1 - clamp(value, 0, 1)) ** 3

/** `#rrggbb` at an alpha. */
export const fade = (color: string, alpha: number) =>
	color +
	Math.round(clamp(alpha, 0, 255))
		.toString(16)
		.padStart(2, '0')

/** A canvas nobody sees, for what is drawn once and used in every frame. */
export function surface(width: number, height: number) {
	const canvas = new OffscreenCanvas(width, height)
	const ctx = canvas.getContext('2d')
	if (!ctx) throw new Error('This device cannot draw the film.')
	return { canvas, ctx }
}

type Piece = { text: string; x: number }
/** Text's letters, and the box their ink fills. */
type Ink = {
	font: string
	pieces: Piece[]
	left: number
	ascent: number
	width: number
	height: number
}

function inkOf(ctx: Ctx, text: string, size: number, space: number): Ink {
	const face = size >= DISPLAY_FROM ? DISPLAY_FONT : TEXT_FONT
	const font = `${size}px "${face}", sans-serif`
	ctx.font = font
	const pieces: Piece[] = []
	let [left, right, ascent, descent] = [Infinity, -Infinity, 0, 0]
	let x = 0
	// Spaced letters stand alone, so no pair of them is kerned.
	for (const part of space ? text : [text]) {
		const box = ctx.measureText(part)
		if (box.actualBoundingBoxLeft + box.actualBoundingBoxRight > 0) {
			pieces.push({ text: part, x })
			left = Math.min(left, x - box.actualBoundingBoxLeft)
			right = Math.max(right, x + box.actualBoundingBoxRight)
			ascent = Math.max(ascent, box.actualBoundingBoxAscent)
			descent = Math.max(descent, box.actualBoundingBoxDescent)
		}
		x += box.width + space
	}
	const width = Math.max(0, right - left)
	return { font, pieces, left, ascent, width, height: ascent + descent }
}

const SHADED: Record<string, string> = { [GOLD]: '#d48328', [PAPER]: '#bcc4c4' }
const ALIGN = { left: 0, center: 0.5, right: 1 }

export type Label = {
	color?: string
	align?: keyof typeof ALIGN
	/** Between letters. */
	space?: number
	/** The widest it may be; longer text is drawn smaller. */
	width?: number
	scale?: number
	/** How much of it shows, from the left. */
	reveal?: number
}

/** Text whose ink starts, or ends, at `x` and is centred on `y`. */
export function label(
	ctx: Ctx,
	x: number,
	y: number,
	text: string | number,
	size: number,
	{
		color = PAPER,
		align = 'left',
		space = 0,
		width = 1650,
		scale = 1,
		reveal = 1,
	}: Label = {},
) {
	const ink = inkOf(ctx, String(text), size, space)
	if (ink.width === 0 || reveal <= 0) return
	const ratio = Math.min(scale, width / ink.width)
	ctx.save()
	ctx.translate(
		x - ink.width * ratio * ALIGN[align],
		y - (ink.height * ratio) / 2,
	)
	ctx.scale(ratio, ratio)
	if (reveal < 1) {
		ctx.beginPath()
		ctx.rect(0, 0, ink.width * reveal, ink.height)
		ctx.clip()
	}
	ctx.fillStyle = color
	if (size >= DISPLAY_FROM) {
		const shade = ctx.createLinearGradient(0, 0, 0, ink.height)
		shade.addColorStop(0, color)
		shade.addColorStop(1, SHADED[color] ?? color)
		ctx.fillStyle = shade
	}
	ctx.font = ink.font
	for (const piece of ink.pieces)
		ctx.fillText(piece.text, piece.x - ink.left, ink.ascent)
	ctx.restore()
}

/** Steps of a gradient whose alpha is not a straight line. */
const STOPS = 24

/** Fills with `color`, its alpha read off `alpha`: 0 in the middle, 1 at the box's corners. */
function radial(
	ctx: Ctx,
	x: number,
	y: number,
	width: number,
	height: number,
	color: string,
	alpha: (radius: number) => number,
) {
	ctx.save()
	ctx.translate(x, y)
	ctx.scale(width / 2, height / 2)
	const gradient = ctx.createRadialGradient(0, 0, 0, 0, 0, Math.SQRT2)
	for (let i = 0; i <= STOPS; i++)
		gradient.addColorStop(i / STOPS, fade(color, alpha(i / STOPS)))
	ctx.fillStyle = gradient
	ctx.fillRect(-1, -1, 2, 2)
	ctx.restore()
}

/** A soft light, or with a dark colour, a soft shadow. */
export function glow(
	ctx: Ctx,
	x: number,
	y: number,
	width: number,
	height: number,
	color: string,
	alpha: number,
) {
	radial(ctx, x, y, width, height, color, (r) => alpha * (1 - r) ** 2)
}

/** Darkens the picture's corners and leaves its middle open. */
export function vignette(ctx: Ctx) {
	radial(ctx, WIDTH / 2, HEIGHT / 2, WIDTH, HEIGHT, DARK, (r) =>
		Math.min(111, 119 * r ** 2),
	)
}

/** Darkens towards the bottom, for text over a picture. */
export function dusk(ctx: Ctx) {
	const gradient = ctx.createLinearGradient(0, 0, 0, HEIGHT)
	gradient.addColorStop(0, fade(DARK, 5))
	gradient.addColorStop(1, fade(DARK, 171))
	ctx.fillStyle = gradient
	ctx.fillRect(0, 0, WIDTH, HEIGHT)
}

/** Darkens the top and the bottom of a battle, for a card's text over it. */
export function lintels(ctx: Ctx) {
	const gradient = ctx.createLinearGradient(0, 0, 0, HEIGHT)
	for (const [at, alpha] of [
		[0.149, 203],
		[0.276, 0],
		[0.478, 0],
		[0.605, 203],
	] as const)
		gradient.addColorStop(at, fade(DARK, alpha))
	ctx.fillStyle = gradient
	ctx.fillRect(0, 0, WIDTH, HEIGHT)
}

/** Darkens the foot of a battle, and its top where that has titles too. */
export function edges(ctx: Ctx, headed: boolean) {
	const gradient = ctx.createLinearGradient(0, 0, 0, HEIGHT)
	for (const [at, alpha] of [
		[0.149, headed ? 203 : 0],
		[0.3, 0],
		[0.84, 0],
		[0.945, 203],
	] as const)
		gradient.addColorStop(at, fade(DARK, alpha))
	ctx.fillStyle = gradient
	ctx.fillRect(0, 0, WIDTH, HEIGHT)
}

/** Covers the whole picture. */
export function cover(ctx: Ctx, color: string) {
	ctx.fillStyle = color
	ctx.fillRect(0, 0, WIDTH, HEIGHT)
}

export function trace(ctx: Ctx, points: Iterable<Point>) {
	ctx.beginPath()
	for (const [x, y] of points) ctx.lineTo(x, y)
}

export function polygon(ctx: Ctx, color: string, points: Iterable<Point>) {
	trace(ctx, points)
	ctx.closePath()
	ctx.fillStyle = color
	ctx.fill()
}

export function line(
	ctx: Ctx,
	color: string,
	width: number,
	points: Iterable<Point>,
) {
	trace(ctx, points)
	ctx.strokeStyle = color
	ctx.lineWidth = width
	ctx.stroke()
}

export function disc(
	ctx: Ctx,
	color: string,
	x: number,
	y: number,
	radius: number,
) {
	ctx.beginPath()
	ctx.arc(x, y, radius, 0, 2 * Math.PI)
	ctx.fillStyle = color
	ctx.fill()
}

/** A slanted bar, the film's underline. */
export function rule(
	ctx: Ctx,
	x: number,
	y: number,
	width: number,
	color = GOLD,
) {
	polygon(ctx, color, [
		[x, y],
		[x + width, y],
		[x + width - 5, y + 5],
		[x - 5, y + 5],
	])
}

export function medal(ctx: Ctx, x: number, y: number) {
	polygon(ctx, GOLD, [
		[x - 19, y - 25],
		[x + 19, y - 25],
		[x + 8, y - 4],
		[x - 8, y - 4],
	])
	disc(ctx, GOLD, x, y + 9, 17)
	disc(ctx, '#85501c', x, y + 9, 12)
	polygon(ctx, PAPER, [
		[x, y],
		[x + 8, y + 9],
		[x, y + 18],
		[x - 8, y + 9],
	])
}

/** A slanted shutter crossing a cut, `t` seconds from it. */
export function wipe(ctx: Ctx, t: number) {
	const x = 960 + 8500 * t
	polygon(ctx, DARK, [
		[x - 1230, 0],
		[x + 1530, 0],
		[x + 1230, HEIGHT],
		[x - 1530, HEIGHT],
	])
	for (const edge of [x - 1230, x + 1530]) {
		line(ctx, GOLD, 12, [
			[edge, 0],
			[edge - 300, HEIGHT],
		])
		line(ctx, GOLD, 2, [
			[edge + 36, 0],
			[edge - 264, HEIGHT],
		])
	}
}

/** A dark contour field, of no map in particular, behind the cards. */
export function landscape(ctx: Ctx) {
	cover(ctx, '#07131d')
	glow(ctx, 1550, 550, 2550, 1900, '#1c5162', 185)
	for (let i = -10; i < 95; i++) {
		const path: Point[] = []
		for (let x = -10; x < 1940; x += 12) {
			const hill = 205 * Math.exp(-(((x - 1490) / 250) ** 2))
			const waves =
				45 * Math.sin(x / 140 + i / 10) + 92 * Math.cos(x / 370 - i / 12)
			path.push([x, i * 16 - hill * Math.sin(0.026 * i + 0.6) + waves])
		}
		const bold = i % 5 === 0
		line(ctx, fade('#6ab2bd', bold ? 44 : 17), bold ? 2 : 1, path)
	}
	ctx.fillStyle = fade('#aac5c4', 140)
	for (let x = 0; x < WIDTH; x += 80)
		for (let y = 60; y < 1060; y += 80) ctx.fillRect(x, y, 1, 1)
}

type Spark = {
	speed: number
	x: number
	y: number
	color: string
	width: number
}

/** The same sparks for every film and every frame. */
const SPARKS: Spark[] = (() => {
	// A Lehmer generator: chance enough for sparks, and the same each time.
	let state = 26
	const between = (least: number, most: number) => {
		state = (state * 48271) % 2147483647
		return least + ((most - least) * state) / 2147483647
	}
	return Array.from({ length: 105 }, () => ({
		speed: between(14, 86),
		x: between(0, WIDTH),
		y: between(0, 960),
		color: fade('#ffab42', between(35, 180)),
		width: Math.round(between(0.5, 3.5)),
	}))
})()

/** Sparks rising, `t` seconds in. */
export function sparks(ctx: Ctx, t: number) {
	for (const { speed, x, y, color, width } of SPARKS) {
		const left = (x + t * speed * 0.42) % WIDTH
		const top = 1010 - ((y + t * speed) % 960)
		line(ctx, color, width, [
			[left, top],
			[left + speed * 0.04, top - speed * 0.08],
		])
	}
}
