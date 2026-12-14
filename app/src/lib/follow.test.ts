import { createRoot, createSignal } from 'solid-js'
import { afterEach, expect, test } from 'vitest'
import { followLog } from './follow'

let dispose = () => {}
afterEach(() => dispose())

/**
 * A log 200 px tall of lines 20 px each, drawn from the bottom; happy-dom has
 * no layout. The margin it follows within is 2.5rem, 40 px.
 */
function mount() {
	const [lines, setLines] = createSignal(Array<string>(30).fill('gg'))
	const [room, setRoom] = createSignal('main')
	const el = document.createElement('div')
	let top = 0
	Object.defineProperty(el, 'clientHeight', { get: () => 200 })
	Object.defineProperty(el, 'scrollHeight', { get: () => lines().length * 20 })
	Object.defineProperty(el, 'scrollTop', {
		get: () => top,
		set: (to: number) => {
			top = Math.max(0, Math.min(to, el.scrollHeight - el.clientHeight))
		},
	})
	el.scrollTo = ((options: ScrollToOptions) => {
		el.scrollTop = options.top ?? 0
	}) as typeof el.scrollTo
	createRoot((done) => {
		dispose = done
		followLog(lines, room)(el)
	})
	return {
		el,
		say: () => setLines((all) => [...all, 'gg']),
		setRoom,
		/** The reader scrolling to `below` px above the foot. */
		scroll(below: number) {
			el.scrollTop = el.scrollHeight - el.clientHeight - below
			el.dispatchEvent(new Event('scroll'))
		},
		below: () => el.scrollHeight - el.clientHeight - el.scrollTop,
	}
}

test('reading back holds, even a line above the foot', () => {
	const log = mount()
	log.scroll(0)
	log.scroll(20)
	log.say()
	expect(log.below()).toBe(40)
})

test('back near the foot, the log follows again', () => {
	const log = mount()
	log.scroll(300)
	log.scroll(30)
	log.say()
	expect(log.below()).toBe(0)
})

test('another conversation opens on its newest line', () => {
	const log = mount()
	log.scroll(300)
	log.setRoom('#newbies')
	expect(log.below()).toBe(0)
})
