import { createEffect, createSignal } from 'solid-js'
import { recall, remember, suggestions, type Vocabulary } from '../lib/compose'
import { Ghost, createCompletion } from './completion'

/**
 * The box you type a line into.
 *
 * Shared by the channels and the battle room because the two behaviours worth
 * having — walking back through what you sent, and finishing a word with Tab —
 * are worth having in both, and are the sort of thing that quietly diverges
 * when written twice.
 *
 * The history is per-box and per-session: a lobby is not a shell, and nobody
 * expects yesterday's `!bSet` back.
 *
 * It is a textarea rather than an input so a pasted block keeps its line
 * breaks: the runtime sends one message per line, and an input would have
 * glued a whole preset into one line the server refuses. Enter sends;
 * Shift+Enter is a line break.
 */
export function Composer(props: {
	placeholder: string
	/** What Tab may finish. Read on each press, never cached. */
	vocabulary: () => Vocabulary
	onSend: (text: string) => void
}) {
	const [text, setText] = createSignal('')
	const [history, setHistory] = createSignal<string[]>([])
	const [at, setAt] = createSignal(-1)
	let mirror: HTMLDivElement | undefined
	/** What was half-typed when the walk back started. */
	let draft = ''

	const completion = createCompletion({
		text,
		setText,
		suggest: (line, caret) => suggestions(line, caret, props.vocabulary()),
	})
	const { shadow, put, track } = completion

	// The ghost is only drawn with the caret at the end, where the textarea is
	// scrolled to its bottom, so past eight lines the copy is pinned there too.
	createEffect(() => {
		shadow()
		if (mirror) mirror.scrollTop = mirror.scrollHeight
	})

	function walk(step: -1 | 1, event: KeyboardEvent) {
		if (history().length === 0) return
		event.preventDefault()
		if (at() === -1) draft = text()
		const found = recall(history(), at(), step, draft)
		setAt(found.at)
		put(found.text, found.text.length)
	}

	function onEnter(event: KeyboardEvent) {
		if (event.shiftKey) return
		submit(event)
	}

	function submit(event: Event) {
		event.preventDefault()
		const line = text()
		if (!line.trim()) return
		setHistory(remember(history(), line))
		setAt(-1)
		draft = ''
		put('', 0)
		props.onSend(line)
	}

	return (
		<form class='chat-input' onSubmit={submit}>
			<div class='composer-field' classList={{ merged: shadow()?.merged }}>
				<textarea
					ref={completion.ref}
					rows={1}
					value={text()}
					placeholder={props.placeholder}
					onInput={(event) => {
						completion.typed(event)
						// Typing ends the walk back too.
						setAt(-1)
					}}
					onKeyUp={track}
					onMouseUp={track}
					onKeyDown={(event) => {
						if (event.key === 'Enter') return onEnter(event)
						if (completion.keyDown(event)) return
						// Tab with nothing to finish stays in the box all the same.
						if (event.key === 'Tab' && !event.shiftKey)
							return event.preventDefault()
						if (event.key === 'ArrowUp') return walk(1, event)
						if (event.key === 'ArrowDown') return walk(-1, event)
					}}
				/>
				<Ghost picture={shadow()} ref={mirror} />
			</div>
			<button type='submit'>Send</button>
		</form>
	)
}
