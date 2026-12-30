import {
	Show,
	createEffect,
	createSignal,
	on,
	onCleanup,
	onMount,
} from 'solid-js'
import { describeError } from '../ipc/client'
import { dismiss } from './dismiss'

/**
 * A question about what a press on `at` does, hung there. Its yes runs `act`,
 * and where that fails it says why and can be given again. Everything else
 * closes it.
 */
export function PressAsk(props: {
	at: Element
	what: string
	yes: string
	act: () => Promise<void>
	close: () => void
}) {
	const { at, close } = props
	const [busy, setBusy] = createSignal(false)
	const [problem, setProblem] = createSignal<string | null>(null)
	let root!: HTMLDivElement
	// Its button pressed again asks again, without a blink.
	const button = at.closest('button')
	dismiss(
		() => ({
			contains: (node) => root.contains(node) || !!button?.contains(node),
		}),
		close,
	)

	// The box itself has the focus, not the button that says yes: a second Enter
	// meant for the control that was pressed answers nothing.
	const before = document.activeElement
	const place = at.getBoundingClientRect()
	const holdFocus = () => root.focus({ preventScroll: true })
	onMount(holdFocus)
	createEffect(on(problem, () => hang(root, place)))
	onCleanup(() => {
		if (root.contains(document.activeElement) && before instanceof HTMLElement)
			before.focus({ preventScroll: true })
	})

	// It does not follow what it hangs from.
	const onScroll = (event: Event) => {
		if ((event.target as Node).contains(at)) close()
	}
	document.addEventListener('scroll', onScroll, true)
	window.addEventListener('resize', close)
	onCleanup(() => {
		document.removeEventListener('scroll', onScroll, true)
		window.removeEventListener('resize', close)
	})

	async function act() {
		holdFocus()
		setBusy(true)
		setProblem(null)
		try {
			await props.act()
		} catch (error) {
			setProblem(describeError(error))
			setBusy(false)
		}
	}

	return (
		<div
			ref={root}
			class='popover generation-ask'
			role='dialog'
			aria-label={props.what}
			tabindex={-1}
			// A menu it was asked from stays open under it.
			on:pointerdown={(event) => event.stopPropagation()}
		>
			<p>{props.what}</p>
			<Show when={problem()}>{(why) => <p class='error'>{why()}</p>}</Show>
			<div class='generation-answers'>
				<button
					type='button'
					class='primary'
					disabled={busy()}
					onClick={() => void act()}
				>
					{props.yes}
				</button>
				<button type='button' onClick={close}>
					Not now
				</button>
			</div>
		</div>
	)
}

/**
 * Hangs `el` under what was pressed, or over it where the window ends, from
 * its left edge or else its right one, and always whole in the window.
 */
function hang(el: HTMLElement, at: DOMRect) {
	const gap = 4
	const edge = 8
	const { width, height } = el.getBoundingClientRect()
	const right = window.innerWidth - width - edge
	const low = window.innerHeight - height - edge
	const left = at.left <= right ? at.left : at.right - width
	const top = at.bottom + gap <= low ? at.bottom + gap : at.top - gap - height
	el.style.left = `${Math.round(Math.max(edge, Math.min(left, right)))}px`
	el.style.top = `${Math.round(Math.max(edge, Math.min(top, low)))}px`
}
