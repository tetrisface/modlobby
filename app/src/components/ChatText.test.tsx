import { cleanup, render } from '@solidjs/testing-library'
import { afterEach, expect, test, vi } from 'vitest'
import type { ChatLine } from '../ipc/bindings/ChatLine'
import { ChatText } from './ChatText'

const said = (text: string): ChatLine => ({
	seq: 1,
	room: '#battle',
	from: 'kun',
	text,
	kind: 'chat',
	mention: false,
	at: 0,
})

/** A canvas on which every emoji comes out in this one colour. */
function fontDraws(red: number, green: number, blue: number) {
	vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
		fillText: () => {},
		getImageData: () => ({
			data: new Uint8ClampedArray([0, 0, 0, 0, red, green, blue, 255]),
		}),
	} as unknown as RenderingContext)
}

afterEach(() => {
	cleanup()
	vi.restoreAllMocks()
})

// What a font can draw is asked once per emoji, so each test has its own.

test('a shortcode is drawn in the emoji font, and named on hover', () => {
	fontDraws(255, 200, 60)
	const { container } = render(() => (
		<ChatText line={said('oh :pensive: ok')} />
	))
	expect(container.textContent).toBe('oh 😔 ok')
	expect(container.querySelector('[title=":pensive:"]')).not.toBeNull()
	expect(container.querySelector('img')).toBeNull()
})

test('where the font has only an empty box, our picture stands in', () => {
	fontDraws(0, 0, 0)
	const { getByAltText } = render(() => <ChatText line={said(':facepalm:')} />)
	expect(getByAltText(':facepalm:').getAttribute('src')).toContain(
		'facepalm.svg',
	)
})

test('a link keeps its address, and a host table its padding', () => {
	const link = render(() => (
		<ChatText line={said('https://example.com/:wave:/x')} />
	))
	expect(link.container.textContent).toBe('https://example.com/:wave:/x')
	const table = render(() => (
		<ChatText line={said('a')} rows={['a  :wave:  b']} />
	))
	expect(table.container.textContent).toBe('a  :wave:  b')
})
