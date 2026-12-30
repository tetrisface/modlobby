import { cleanup, render } from '@solidjs/testing-library'
import { beforeEach, describe, expect, test } from 'vitest'
import { PADDING } from '../lib/card'
import { clickLeavesOverlay } from '../lib/overlay'
import { applySettings } from '../store/settings'
import { blankSettings } from '../views/Settings'
import { CardGrips } from './CardGrips'

function pointer(type: string, clientX: number, clientY = 0, detail = 1) {
	return new MouseEvent(type, {
		clientX,
		clientY,
		detail,
		bubbles: true,
		button: 0,
	})
}

/** Node's own `localStorage` hides jsdom's, so the test brings one. */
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

/** The card on a 2560×1440 monitor, under its title bar. */
function card() {
	Object.defineProperty(window, 'innerWidth', {
		value: 2560,
		configurable: true,
	})
	Object.defineProperty(window, 'innerHeight', {
		value: 1440,
		configurable: true,
	})
	return render(() => (
		<div class='shell'>
			<nav class='nav'>
				<a href='#/battles'>Battles</a>
			</nav>
			<CardGrips />
		</div>
	))
}

/** The right edge dragged 500px in. */
function narrowed(container: HTMLElement) {
	const edge = container.querySelector('.card-grip.e') as HTMLElement
	edge.dispatchEvent(pointer('pointerdown', 2520))
	window.dispatchEvent(pointer('pointermove', 2020))
	window.dispatchEvent(pointer('pointerup', 2020))
}

const page = document.documentElement.style

/** The card's distance from each edge of the window, as it is drawn. */
const edges = () =>
	['top', 'right', 'bottom', 'left'].map((side) =>
		Number.parseInt(page.getPropertyValue(`--card-${side}`), 10),
	)

describe('the card over a game', () => {
	beforeEach(() => applySettings(blankSettings()))

	test('drags in by its edge, stays the lobby, and is kept for next time', () => {
		storage()
		const { container } = card()
		expect(edges()).toEqual([PADDING, PADDING, PADDING, PADDING])

		// Pressed on the card's edge and released over the game, it is still a
		// press in the lobby: otherwise every resize would hand the game back.
		expect(clickLeavesOverlay(container.querySelector('.card-grip.e'))).toBe(
			false,
		)
		narrowed(container)
		const dragged = [PADDING, PADDING + 500, PADDING, PADDING]
		expect(edges()).toEqual(dragged)

		cleanup()
		card()
		expect(edges(), 'the next game').toEqual(dragged)
		cleanup()
	})

	test('its title bar moves it, and presses it smaller against the padding', () => {
		storage()
		const settings = blankSettings()
		settings.overlay.paddingX = 300
		settings.overlay.paddingY = 300
		applySettings(settings)
		const { container } = card()
		const nav = container.querySelector('nav') as HTMLElement
		nav.dispatchEvent(pointer('mousedown', 500, 160))
		window.dispatchEvent(pointer('pointermove', 600, 130))
		expect(edges(), 'moved, as large as it was').toEqual([270, 200, 330, 400])
		window.dispatchEvent(pointer('pointermove', 900, -240))
		expect(edges(), 'against two sides').toEqual([PADDING, PADDING, 700, 700])
		window.dispatchEvent(pointer('pointermove', 500, 160))
		expect(edges(), 'pulled back').toEqual([300, 300, 300, 300])
		window.dispatchEvent(pointer('pointermove', 9000, 9000))
		const smallest = [840 - PADDING, PADDING, PADDING, 1660 - PADDING]
		expect(edges(), 'as small as it gets').toEqual(smallest)
		window.dispatchEvent(pointer('pointerup', 9000, 9000))

		window.dispatchEvent(pointer('pointermove', 500, 160))
		expect(edges(), 'let go').toEqual(smallest)
		cleanup()
	})

	test('a press on a page in the title bar does not drag it', () => {
		storage()
		const { container } = card()
		const link = container.querySelector('a') as HTMLElement
		const before = edges()
		link.dispatchEvent(pointer('mousedown', 500, 60))
		window.dispatchEvent(pointer('pointermove', 600, 90))
		expect(edges()).toEqual(before)
		cleanup()
	})

	test('a double click on the title bar puts it back at the padding', () => {
		storage()
		const settings = blankSettings()
		settings.overlay.paddingX = 200
		settings.overlay.paddingY = 100
		applySettings(settings)
		const { container } = card()
		expect(edges()).toEqual([100, 200, 100, 200])
		narrowed(container)
		expect(edges()).toEqual([100, 700, 100, 200])

		const nav = container.querySelector('nav') as HTMLElement
		nav.dispatchEvent(pointer('mousedown', 500, 60, 2))
		expect(edges()).toEqual([100, 200, 100, 200])

		cleanup()
		card()
		expect(edges(), 'the next game').toEqual([100, 200, 100, 200])
		cleanup()
	})
})
