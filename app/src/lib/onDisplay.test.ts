import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { onceOnDisplay } from './onDisplay'

/** What the browser says when the mark got to the display. */
let report = () => {}

class Observer {
	static supportedEntryTypes = ['element']
	constructor(private told: () => void) {}
	observe() {
		// The browser only ever reports a mark that is in the page.
		report = () => mark() && this.told()
	}
	disconnect() {
		report = () => {}
	}
}

const mark = () => document.querySelector('[elementtiming]')

function resize(width: number, height: number) {
	Object.assign(window, { innerWidth: width, innerHeight: height })
	window.dispatchEvent(new Event('resize'))
}

beforeEach(() => {
	vi.stubGlobal('PerformanceObserver', Observer)
	Object.assign(window, { devicePixelRatio: 1.5 })
	resize(2560, 1392)
})
afterEach(() => vi.unstubAllGlobals())

const whole = { width: 3840, height: 2160 }

test('a page still laid out for the old window is not waited for', () => {
	const then = vi.fn()
	onceOnDisplay(whole, then)
	report()
	expect(then).not.toHaveBeenCalled()

	resize(2560, 1440)
	expect(then).not.toHaveBeenCalled()
	report()
	expect(then).toHaveBeenCalledOnce()
	expect(mark()).toBeNull()
})

test('a wait that was stopped never answers', () => {
	const then = vi.fn()
	const stop = onceOnDisplay(whole, then)
	stop()
	resize(2560, 1440)
	report()
	expect(then).not.toHaveBeenCalled()
	expect(mark()).toBeNull()
})
