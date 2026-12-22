import { beforeEach, describe, expect, test, vi } from 'vitest'
import { blankSettings } from '../views/Settings'

// The offer is made on Windows only.
vi.mock('../lib/platform', async (original) => ({
	...(await original<typeof import('../lib/platform')>()),
	IS_WINDOWS: true,
}))

/** Node's own `localStorage` hides the window's, so the test brings one. */
function storage() {
	const held = new Map<string, string>()
	Object.defineProperty(window, 'localStorage', {
		configurable: true,
		value: {
			getItem: (key: string) => held.get(key) ?? null,
			setItem: (key: string, value: string) => void held.set(key, value),
		},
	})
}

/** A run of the lobby: its stores loaded afresh over what the webview kept. */
async function aRun() {
	vi.resetModules()
	const { setSettingsSignal } = await import('./settings')
	setSettingsSignal(blankSettings())
	return import('./overlay')
}

const DAY = 24 * 60 * 60 * 1000
const SLOW = 900

describe('the edge line offer', () => {
	beforeEach(storage)

	test('"Not now" holds for two months, across runs', async () => {
		const declined = Date.UTC(2026, 11, 22)
		const first = await aRun()
		expect(first.offersEdgeLine(SLOW, declined)).toBe(false)
		expect(first.offersEdgeLine(SLOW, declined)).toBe(true)
		first.declineEdgeLine(declined)

		const monthLater = await aRun()
		monthLater.offersEdgeLine(SLOW, declined + 30 * DAY)
		expect(monthLater.offersEdgeLine(SLOW, declined + 30 * DAY)).toBe(false)

		const past = await aRun()
		past.offersEdgeLine(SLOW, declined + 62 * DAY)
		expect(past.offersEdgeLine(SLOW, declined + 62 * DAY)).toBe(true)
	})
})
