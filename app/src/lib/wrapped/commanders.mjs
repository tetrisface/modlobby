// A perspective view of two articulated commanders, each built by the other.
const { sin, cos, atan2 } = Math
/** Over the antennas: a build that has come this high is done. */
const TOP = 4.2
/** A whole build at its fastest, so one that is here at once is still seen. */
export const BUILD_MS = 2400
const copper = [232, 136, 49]
const blue = [49, 172, 201]
const steel = [101, 121, 130]
const graphite = [40, 56, 68]
const ivory = [221, 217, 195]
/** What is not built yet, and where the build is. */
const FRAME = 'frame'
const LINE = 'line'
/** The frame's sides, dark enough to hide what is behind them. */
const VEIL = '#0a1822b8'

function project([x, y, z]) {
	const depth = 14 - z * 0.93 + (1.55 - y) * 0.368
	return [
		560 + (1380 * x) / depth,
		390 + (1380 * ((1.55 - y) * 0.93 + z * 0.368)) / depth,
		depth,
	]
}

function path(ctx, points) {
	ctx.beginPath()
	for (const point of points) ctx.lineTo(point[0], point[1])
}

/** Twice what the `shape` covers on the canvas: below zero where it faces us. */
function area(shape) {
	return shape.reduce((sum, [x, y], i) => {
		const [nx, ny] = shape[(i + 1) % shape.length]
		return sum + x * ny - nx * y
	}, 0)
}

/** The part of the flat `shape` under the height `y`, or over it for `side` 1. */
function part(shape, y, side = -1) {
	const kept = []
	shape.forEach((a, i) => {
		const b = shape[(i + 1) % shape.length]
		const [da, db] = [side * (a[1] - y), side * (b[1] - y)]
		if (da >= 0) kept.push(a)
		if (da * db < 0)
			kept.push(a.map((p, j) => p + ((b[j] - p) * da) / (da - db)))
	})
	return kept
}

/**
 * A commander as BAR and Total Annihilation build a unit: all of it a glowing
 * frame, and the body solid from the ground up to the line the build is at.
 * `built` is how much of it is done, from 0 to 1.
 */
function commander(ctx, t, index, built) {
	const a = t * 0.44 + Math.PI * index + 0.2
	const side = index ? -1 : 1
	const paint = index ? blue : copper
	const light = index ? '#6cfaff' : '#ffc262'
	const beat = t * 4.4 + index * Math.PI
	const bounce = 0.12 * Math.abs(sin(beat))
	const yaw = atan2(-cos(a), -sin(a)) + 0.23 * sin(beat * 0.5)
	const high = built * TOP
	const faces = []
	function add(points, color) {
		if (points.length < 3) return
		const flat = points.map(project)
		// The frame shows the sides that face us, as the body will.
		if (color === FRAME && area(flat) > 0) return
		const depth = flat.reduce((sum, p) => sum + p[2], 0) / flat.length
		faces.push({ depth, points: flat, color })
	}
	function world(x, y, z) {
		return [
			3 * cos(a) + x * cos(yaw) + z * sin(yaw),
			y,
			3 * sin(a) - x * sin(yaw) + z * cos(yaw),
		]
	}

	// Bevelled armour with a narrower cap, parted where the build is. Sort
	// projected facets back to front.
	function block(x, y, z, w, h, d, material, tilt = 0) {
		const cut = Math.min(w, d) * 0.19
		const outline = [
			[-w / 2 + cut, -d / 2],
			[w / 2 - cut, -d / 2],
			[w / 2, -d / 2 + cut],
			[w / 2, d / 2 - cut],
			[w / 2 - cut, d / 2],
			[-w / 2 + cut, d / 2],
			[-w / 2, d / 2 - cut],
			[-w / 2, -d / 2 + cut],
		]
		function ring(level, scale) {
			return outline.map(([u, v]) =>
				world(
					x + u * scale,
					y + level * cos(tilt) - v * scale * sin(tilt),
					z + v * scale * cos(tilt) + level * sin(tilt),
				),
			)
		}
		const low = ring(-h / 2, 1),
			top = ring(h / 2, 0.88)
		/** Where the build line goes around this block. */
		const lid = []
		function face(points, shade) {
			const color =
				typeof material === 'string'
					? material
					: 'rgb(' + material.map((c) => Math.round(c * shade)).join(',') + ')'
			const done = part(points, high)
			lid.push(...done.filter((p) => Math.abs(p[1] - high) < 1e-6))
			add(done, color)
			add(part(points, high, 1), FRAME)
		}
		for (let i = 0; i < 8; i++) {
			const j = (i + 1) % 8
			face(
				[low[i], low[j], top[j], top[i]],
				0.64 + 0.32 * cos((i * Math.PI) / 4 - yaw + 2.6),
			)
		}
		face(top, 1.18)
		face([...low].reverse(), 0.35)
		if (!lid.length) return
		// Its points in turn around their middle are the block's own outline there.
		const [mx, mz] = [0, 2].map(
			(j) => lid.reduce((sum, p) => sum + p[j], 0) / lid.length,
		)
		const turn = (p) => atan2(p[2] - mz, p[0] - mx)
		add(
			lid.sort((l, r) => turn(l) - turn(r)),
			LINE,
		)
	}

	for (const sign of [-1, 1]) {
		const x = sign * 0.47
		const stride = sign * sin(beat)
		const lift = 0.34 * Math.max(0, sign * cos(beat))
		block(x, lift + 0.22, 0.15, 0.74, 0.36, 0.95, graphite)
		block(x, lift + 0.36, 0.34, 0.69, 0.26, 0.7, steel)
		block(x, 0.78 + lift, 0.06, 0.55, 0.72, 0.56, paint)
		block(x, 1.11 + lift, 0.07, 0.45, 0.28, 0.45, graphite)
		block(x, 1.3 + lift * 0.5, 0.12, 0.38, 0.6, 0.4, steel)
		block(x, 1.12 + lift, 0.38, 0.44, 0.28, 0.22, ivory)
		block(x, 0.75 + lift, 0.37, 0.11, 0.44, 0.08, light)
		block(x, 1.61 + bounce, 0.04, 0.48, 0.41, 0.58, graphite)
		block(sign * 0.54, 2.38 + bounce, -0.54, 0.48, 1.28, 0.6, steel)
		block(sign * 0.54, 3.08 + bounce, -0.54, 0.34, 0.26, 0.38, graphite)
		block(sign * 0.54, 3.24 + bounce, -0.54, 0.25, 0.07, 0.29, light)
		const arm = sign === side ? 0.33 : 0.04
		block(sign * 1.03, 2.67 + bounce, 0.03, 0.77, 0.71, 0.99, paint)
		block(sign * 1.03, 2.99 + bounce, 0.03, 0.78, 0.15, 0.98, ivory)
		block(sign * 1.03, 2.66 + bounce, 0.54, 0.48, 0.12, 0.07, graphite)
		block(sign * 1.11, 2.18 + bounce, 0.06, 0.45, 0.51, 0.5, graphite)
		block(
			sign * 1.13,
			2.04 + arm + bounce + stride * 0.16,
			0.71,
			0.59,
			0.56,
			1.15,
			steel,
			0.14 * stride,
		)
		block(sign * 1.13, 2.04 + arm + bounce, 0.91, 0.62, 0.58, 0.52, paint)
		block(sign * 1.13, 2.04 + arm + bounce, 1.33, 0.41, 0.4, 0.35, graphite)
		block(sign * 1.13, 2.04 + arm + bounce, 1.53, 0.29, 0.26, 0.07, light)
	}
	block(0, 1.68 + bounce, 0, 1.33, 0.4, 0.75, steel)
	block(0, 1.96 + bounce, 0, 0.84, 0.48, 0.65, graphite)
	block(0, 2.45 + bounce, 0, 1.45, 0.86, 1.04, paint)
	block(0, 2.56 + bounce, 0.52, 1.12, 0.42, 0.29, graphite)
	block(0, 2.55 + bounce, 0.68, 0.62, 0.1, 0.07, light)
	block(0, 2.99 + bounce, 0, 0.58, 0.27, 0.54, graphite)
	block(0, 3.28 + bounce, 0.12, 0.87, 0.54, 0.83, ivory)
	block(0, 3.29 + bounce, 0.49, 0.8, 0.29, 0.19, graphite)
	block(0, 3.31 + bounce, 0.59, 0.66, 0.09, 0.04, light)
	block(-0.29, 3.68 + bounce, -0.12, 0.055, 0.49, 0.055, steel)
	block(-0.29, 3.94 + bounce, -0.12, 0.065, 0.09, 0.065, light)

	// A fill, then edges as colour and width: a wide faint one under a thin
	// bright one glows.
	const looks = {
		[FRAME]: [VEIL, [light + '30', 4], [light + 'd8', 1]],
		[LINE]: [light + 'd8', [light + '58', 6], ['#fff', 1.6]],
	}
	ctx.lineJoin = 'round'
	for (const face of faces.sort((l, r) => r.depth - l.depth)) {
		const [fill, ...edges] = looks[face.color] ?? [
			face.color,
			['#0915207a', 0.75],
		]
		path(ctx, face.points)
		ctx.closePath()
		ctx.fillStyle = fill
		ctx.fill()
		for (const [stroke, width] of edges) {
			ctx.strokeStyle = stroke
			ctx.lineWidth = width
			ctx.stroke()
		}
	}
	return {
		emitter: world(side * 1.13, 2.37 + bounce, 1.54),
		target: world(0, high, 0.44),
		light,
	}
}

function nano(ctx, t, source, target) {
	const a = source.emitter,
		b = target.target
	ctx.save()
	ctx.globalCompositeOperation = 'lighter'
	ctx.fillStyle = source.light
	ctx.strokeStyle = source.light + '55'
	ctx.lineWidth = 1.3
	path(ctx, [project(a), project(b)])
	ctx.stroke()
	for (let i = 0; i < 128; i++) {
		const u = (i * 0.618 + t * 1.18) % 1
		const radius = 0.015 + u * u * 0.26
		const [x, y] = project(
			a.map(
				(p, j) => p + (b[j] - p) * u + radius * sin(i * 12.98 + j * 2 + t * 9),
			),
		)
		ctx.fillRect(x, y, 1 + (i % 3), 1 + (i % 3))
	}
	for (const end of [a, b]) {
		const [x, y] = project(end)
		const g = ctx.createRadialGradient(x, y, 0, x, y, 60)
		g.addColorStop(0, '#e1eaff')
		g.addColorStop(0.15, source.light + 'a0')
		g.addColorStop(1, source.light + '00')
		ctx.fillStyle = g
		ctx.fillRect(x - 60, y - 60, 120, 120)
	}
	ctx.restore()
}

/**
 * Draws the commanders at rest and not yet built. The answer sets them dancing,
 * or stops them, and says how much of them is built, from 0 to 1.
 */
export function orbit(canvas) {
	const ctx = canvas.getContext('2d')
	if (!ctx) return () => {}
	const calm = matchMedia('(prefers-reduced-motion: reduce)').matches
	let t = 0
	let previous = 0
	let next = 0
	let dancing = false
	/** How much is built, and how much of that is drawn so far. */
	let built = 0
	let level = 0
	function draw() {
		ctx.clearRect(0, 0, 1120, 800)
		const far = sin(t * 0.44 + 0.2) > 0 ? 1 : 0
		const a = commander(ctx, t, far, level)
		const b = commander(ctx, t, 1 - far, level)
		if (!dancing || level >= 1) return
		nano(ctx, t, a, b)
		nano(ctx, t, b, a)
	}
	function step(ms) {
		if (!canvas.isConnected) return
		const passed = ms - previous
		if (passed > (document.hasFocus() ? 32 : 125)) {
			previous = ms
			// Scrolled away, they wait, and what was built meanwhile is there
			// when they are seen again.
			if (canvas.getBoundingClientRect().bottom > 0) {
				t += Math.min(passed, 125) / 1000
				level = Math.min(built, level + Math.min(passed, 125) / BUILD_MS)
				draw()
			} else level = built
		}
		next = requestAnimationFrame(step)
	}
	draw()
	let first = true
	return (dance, share) => {
		cancelAnimationFrame(next)
		built = share
		dancing = dance && !calm
		// What is here when they are first seen is not built before the eyes, and
		// at rest the build is where it is: that is state, not motion.
		if (first || !dancing) level = built
		first = false
		draw()
		if (dancing) next = requestAnimationFrame(step)
	}
}
