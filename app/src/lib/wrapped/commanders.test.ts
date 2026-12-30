import { afterEach, expect, test, vi } from 'vitest'
import { orbit } from './commanders.mjs'

afterEach(() => {
	vi.unstubAllGlobals()
})

// The glow goes up with the build: from the feet of the one in front to over
// the head of the one at the back.
test.each([0, 0.999])(
	'built to %d, a whole turn of the dance stays on the canvas',
	(built) => {
		let [left, top, right, bottom] = [Infinity, Infinity, -Infinity, -Infinity]
		const mark = (x: number, y: number, w = 0, h = 0) => {
			left = Math.min(left, x)
			top = Math.min(top, y)
			right = Math.max(right, x + w)
			bottom = Math.max(bottom, y + h)
		}
		const wipe = vi.fn()
		const calls: Record<string | symbol, unknown> = {
			clearRect: wipe,
			lineTo: mark,
			fillRect: mark,
			createRadialGradient: () => ({ addColorStop() {} }),
		}
		const ctx = new Proxy(calls, {
			get: (_, name) => calls[name] ?? (() => {}),
		})
		let step = (_ms: number) => {}
		vi.stubGlobal('requestAnimationFrame', (next: typeof step) => {
			step = next
		})
		const canvas = {
			isConnected: true,
			getContext: () => ctx,
			getBoundingClientRect: () => ({ bottom: 1 }),
		}
		orbit(canvas as unknown as HTMLCanvasElement)(true, built)
		const turn = (2000 * Math.PI) / 0.44
		for (let ms = 0; ms <= turn + 126; ms += 126) step(ms)

		const [, , width, height] = wipe.mock.lastCall!
		expect(left).toBeGreaterThan(0)
		expect(top).toBeGreaterThan(0)
		expect(right).toBeLessThan(width)
		expect(bottom).toBeLessThan(height)
	},
)
