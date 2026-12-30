import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Film } from '../lib/wrapped/film'
import {
	HIDE_MS,
	type Playback,
	Player,
	REACH,
	WrappedFilm,
} from './WrappedFilm'

const musicFile = vi.hoisted(() => vi.fn())
vi.mock('../lib/wrapped/music', () => ({ musicFile, RISE: 0.1 }))
vi.mock('../lib/wrapped/fonts', () => ({ pageFonts: async () => {} }))
const ended = vi.fn()

beforeEach(() => {
	vi.useFakeTimers()
	ended.mockClear()
})
afterEach(() => {
	cleanup()
	vi.useRealTimers()
	vi.unstubAllGlobals()
	Reflect.deleteProperty(HTMLElement.prototype, 'requestFullscreen')
	Reflect.deleteProperty(document, 'exitFullscreen')
	Reflect.deleteProperty(document, 'fullscreenElement')
})

async function show(onSkip?: () => void) {
	let controls!: Playback
	const page = render(() => (
		<WrappedFilm
			film={{ seconds: 60 } as Film}
			label='The film'
			onEnd={ended}
			onSkip={onSkip}
			ref={(playback) => {
				controls = playback
			}}
		/>
	))
	await vi.advanceTimersByTimeAsync(0)
	const position = page.getByLabelText('Position') as HTMLInputElement
	const second = () => position.valueAsNumber / 30
	const screen = page.container.querySelector('.wr-screen')!
	const bar = page.container.querySelector('.wr-bar')!
	return {
		page,
		second,
		position,
		controls,
		screen,
		bar,
		/** Whether the bar is out of the way. */
		gone: () => screen.classList.contains('wr-idle'),
	}
}

/** A film without music, playing, its bar gone. */
async function playing() {
	musicFile.mockRejectedValue(new Error('gone'))
	const film = await show()
	fireEvent.click(film.page.getByLabelText('Play film'))
	await vi.advanceTimersByTimeAsync(HIDE_MS)
	return film
}
const later = () => vi.advanceTimersByTimeAsync(HIDE_MS)

test('a film whose music is not here plays, pauses, seeks and ends without it', async () => {
	musicFile.mockRejectedValue(new Error('gone'))
	const { page, second, position } = await show()
	expect(page.getByRole('status').textContent).toMatch(/without sound/)

	fireEvent.click(page.getByLabelText('Play film'))
	await vi.advanceTimersByTimeAsync(2000)
	expect(second()).toBeCloseTo(2, 0)

	fireEvent.click(page.getByLabelText('Pause'))
	const held = second()
	await vi.advanceTimersByTimeAsync(2000)
	expect(second()).toBe(held)

	fireEvent.input(position, { target: { value: 50 * 30 } })
	fireEvent.click(page.getByLabelText('Play'))
	await vi.advanceTimersByTimeAsync(5000)
	expect(second()).toBeCloseTo(55, 0)
	expect(ended).not.toHaveBeenCalled()
	await vi.advanceTimersByTimeAsync(6000)
	expect(position.value).toBe(position.max)
	expect(ended).toHaveBeenCalled()
	expect(page.getByLabelText('Play')).toBeTruthy()
})

test('music that fails while it plays leaves the film running from there', async () => {
	musicFile.mockResolvedValue(new Blob())
	const { page, second } = await show()
	const music = page.container.querySelector('audio')!
	expect(page.queryByRole('status')).toBeNull()
	fireEvent.click(page.getByLabelText('Play film'))
	music.currentTime = 10

	fireEvent.error(music)
	await vi.advanceTimersByTimeAsync(3000)
	expect(second()).toBeCloseTo(13, 0)
	expect(page.getByLabelText('Pause')).toBeTruthy()
})

test('asked to, the film fills the screen itself, and lets go of it only when it has it', async () => {
	musicFile.mockRejectedValue(new Error('gone'))
	const ask = vi.fn(async () => {})
	const leave = vi.fn(async () => {})
	HTMLElement.prototype.requestFullscreen = ask
	document.exitFullscreen = leave
	const { page, controls } = await show()
	const screen = page.container.querySelector('.wr-screen')

	await controls.fill(true)
	expect(ask.mock.contexts).toEqual([screen])
	await controls.fill(false)
	expect(leave).not.toHaveBeenCalled()
	Object.defineProperty(document, 'fullscreenElement', {
		configurable: true,
		value: screen,
	})
	await controls.fill(false)
	expect(leave).toHaveBeenCalledTimes(1)
})

test('full screen that is refused leaves the film running in its place, and nothing is said', async () => {
	musicFile.mockRejectedValue(new Error('gone'))
	HTMLElement.prototype.requestFullscreen = () =>
		Promise.reject(new TypeError('not granted'))
	const { page, second, controls } = await show()
	const said = page.container.textContent

	await controls.fill(true)
	fireEvent.click(page.getByLabelText('Play film'))
	await vi.advanceTimersByTimeAsync(2000)
	expect(second()).toBeCloseTo(2, 0)
	expect(page.container.textContent?.replace(/\d\d:\d\d/g, '')).toBe(
		said?.replace(/\d\d:\d\d/g, ''),
	)
})

test('where the film can be left unseen the way is in its bar, right of the timeline, by its name', async () => {
	musicFile.mockRejectedValue(new Error('gone'))
	const skip = vi.fn()
	const { page, position, bar } = await show(skip)
	const control = page.getByLabelText('Skip to summary')
	expect(bar.contains(control)).toBe(true)
	expect(
		position.compareDocumentPosition(control) &
			Node.DOCUMENT_POSITION_FOLLOWING,
	).toBeTruthy()
	expect(control.textContent).toBe('Skip')
	expect(control.title).toBe('Skip to summary')
	fireEvent.click(control)
	expect(skip).toHaveBeenCalledTimes(1)
	cleanup()

	const without = await show()
	expect(without.page.queryByLabelText('Skip to summary')).toBeNull()
})

test('the bar goes when the film plays and nothing asks for it, and stays while paused, pointed at, reached by a key or held', async () => {
	musicFile.mockRejectedValue(new Error('gone'))
	const { page, position, bar, gone } = await show()
	await later()
	expect(gone()).toBe(false)
	fireEvent.click(page.getByLabelText('Play film'))
	await vi.advanceTimersByTimeAsync(HIDE_MS - 1)
	expect(gone()).toBe(false)
	await vi.advanceTimersByTimeAsync(1)
	expect(gone()).toBe(true)

	fireEvent.click(page.getByLabelText('Pause'))
	await later()
	expect(gone()).toBe(false)
	fireEvent.click(page.getByLabelText('Play'))
	await later()
	expect(gone()).toBe(true)

	fireEvent.pointerEnter(bar)
	await later()
	expect(gone()).toBe(false)
	fireEvent.pointerLeave(bar)
	await later()
	expect(gone()).toBe(true)

	// The focus a key brings holds the bar; the focus a press brings does not.
	fireEvent.focusIn(position)
	await later()
	expect(gone()).toBe(false)
	fireEvent.focusOut(position)
	await later()
	expect(gone()).toBe(true)

	// The slider dragged: the press holds it wherever the pointer goes.
	fireEvent.pointerDown(position)
	fireEvent.focusIn(position)
	await later()
	expect(gone()).toBe(false)
	fireEvent.pointerUp(window)
	await later()
	expect(gone()).toBe(true)

	// A key that acts on the film shows it for a while.
	fireEvent.keyDown(position, { key: 'ArrowRight' })
	expect(gone()).toBe(false)
	fireEvent.keyDown(position, { key: 'a' })
	await later()
	expect(gone()).toBe(true)
})

test('a hand not quite still, a bump and a drift do not bring the bar back; a movement meant does', async () => {
	const { screen, gone } = await playing()
	const to = (x: number, y: number) =>
		fireEvent.pointerMove(screen, { clientX: x, clientY: y })
	expect(gone()).toBe(true)

	// A second of trembling, then a jolt just short of the distance.
	for (let i = 0; i < 20; i++) {
		to(400 + 3 * (i % 2), 300 + (i % 3))
		await vi.advanceTimersByTimeAsync(50)
	}
	to(400 + REACH.px - 1, 300)
	expect(gone()).toBe(true)

	// Far, but not in the time: twice the distance in four times as long.
	await vi.advanceTimersByTimeAsync(1000)
	for (let i = 0; i <= 16; i++) {
		to(500 + (i * REACH.px) / 8, 300)
		await vi.advanceTimersByTimeAsync(REACH.ms / 4)
	}
	expect(gone()).toBe(true)

	await vi.advanceTimersByTimeAsync(1000)
	to(100, 100)
	await vi.advanceTimersByTimeAsync(REACH.ms)
	to(100 + REACH.px * 0.6, 100 + REACH.px * 0.8)
	expect(gone()).toBe(false)
	await later()
	expect(gone()).toBe(true)
})

test('one video plays at a time, and one that rests has its button again at its end', async () => {
	const film = await playing()
	const page = render(() => (
		<Player
			rests
			video={{ seconds: 6, poster: 78, prepare: () => null, draw: () => {} }}
			label='A battle'
			start='Play battle'
		/>
	))
	// A silent video has no volume, and nothing is said of its silence.
	expect(page.queryByLabelText('Volume')).toBeNull()
	expect(page.container.querySelector('p')).toBeNull()

	fireEvent.click(page.getByLabelText('Play battle'))
	await vi.advanceTimersByTimeAsync(1000)
	expect(page.getByLabelText('Pause')).toBeTruthy()
	expect(film.page.getByLabelText('Play')).toBeTruthy()
	expect(page.queryByLabelText('Play battle')).toBeNull()
	await vi.advanceTimersByTimeAsync(5500)
	expect(page.getByLabelText('Play battle')).toBeTruthy()

	fireEvent.click(page.getByLabelText('Play battle'))
	film.controls.play(20)
	await vi.advanceTimersByTimeAsync(1000)
	expect(film.page.getByLabelText('Pause')).toBeTruthy()
	expect(page.getByLabelText('Play')).toBeTruthy()
})

test('a video from the middle of its music begins there, comes up and fades with it, and begins there again', async () => {
	musicFile.mockResolvedValue(new Blob())
	const page = render(() => (
		<Player
			rests
			video={{
				seconds: 18,
				poster: 78,
				from: 30,
				prepare: () => null,
				draw: () => {},
			}}
			music={musicFile}
			label='A battle'
			start='Play battle'
		/>
	))
	await vi.advanceTimersByTimeAsync(0)
	const position = page.getByLabelText('Position') as HTMLInputElement
	const music = page.container.querySelector('audio')!
	const at = async (seconds: number) => {
		music.currentTime = seconds
		await vi.advanceTimersByTimeAsync(20)
	}
	fireEvent.click(page.getByLabelText('Play battle'))
	expect([music.currentTime, music.volume]).toEqual([30, 0])
	await at(36)
	expect(position.valueAsNumber).toBe(6 * 30)
	const full = music.volume
	expect(full).toBeGreaterThan(0)
	await at(47.5)
	expect(music.volume).toBeCloseTo(full / 2)

	fireEvent.input(position, { target: { value: 12 * 30 } })
	expect(music.currentTime).toBe(42)
	await at(48)
	fireEvent.click(page.getByLabelText('Play battle'))
	expect(music.currentTime).toBe(30)
})
