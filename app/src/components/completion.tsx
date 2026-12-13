import { type Accessor, For, Show, createMemo, createSignal } from 'solid-js'
import {
	type Completion,
	type Piece,
	type Preview,
	complete,
	preview,
} from '../lib/compose'

type Field = HTMLInputElement | HTMLTextAreaElement

/**
 * Finishing the word under the caret: Tab puts in the best match and each
 * further press the next, Right takes the ghost, and the ghost is what the
 * first press would add, drawn faintly over the box.
 *
 * Shared by the line you send and the battle list's search, because it is the
 * sort of thing that quietly diverges when written twice.
 */
export function createCompletion(props: {
	text: Accessor<string>
	setText: (text: string) => void
	/** What may finish the word at `caret`, best first. Read on each press, never cached. */
	suggest: (text: string, caret: number) => Completion[]
}) {
	const [caret, setCaret] = createSignal(0)
	let field: Field | undefined
	/**
	 * A run of Tab presses on one word. Kept whole so each press can rebuild
	 * from the original word rather than from the one the last press inserted.
	 */
	let cycle: {
		base: string
		baseCaret: number
		index: number
		produced: string
		producedCaret: number
	} | null = null

	/**
	 * What the first Tab would add. Only at the end of the line: drawn
	 * mid-line it would sit on top of what follows.
	 */
	const shadow = createMemo(() => {
		const value = props.text()
		if (caret() !== value.length) return null
		const first = props.suggest(value, value.length)[0]
		return first ? preview(value, value.length, first) : null
	})

	/** Solid owns the value, so the caret has to be placed after it lands. */
	function put(next: string, at: number) {
		props.setText(next)
		setCaret(at)
		queueMicrotask(() => field?.setSelectionRange(at, at))
	}

	/** Where the caret went, for the ghost: keys and clicks move it too. */
	const track = (event: { currentTarget: Field }) =>
		setCaret(event.currentTarget.selectionStart ?? 0)

	/** Typing ends the run of completions. */
	function typed(event: { currentTarget: Field }) {
		props.setText(event.currentTarget.value)
		track(event)
		cycle = null
	}

	/** Whether there was anything to finish the word with. */
	function tab(): boolean {
		if (!field) return false
		const caret = field.selectionStart ?? field.value.length

		const again =
			cycle !== null &&
			field.value === cycle.produced &&
			caret === cycle.producedCaret
		const base = again ? cycle!.base : field.value
		const baseCaret = again ? cycle!.baseCaret : caret

		const options = props.suggest(base, baseCaret)
		if (options.length === 0) return false
		const index = again ? cycle!.index + 1 : 0
		const filled = complete(base, baseCaret, options[index % options.length]!)

		cycle = {
			base,
			baseCaret,
			index,
			produced: filled.text,
			producedCaret: filled.caret,
		}
		put(filled.text, filled.caret)
		return true
	}

	/** Tab, and Right over a ghost. True when the key finished a word. */
	function keyDown(event: KeyboardEvent): boolean {
		const finishing =
			(event.key === 'Tab' && !event.shiftKey) ||
			// Right takes the ghost, as in a shell; with none drawn it moves the
			// caret, and with a modifier it selects or jumps a word.
			(event.key === 'ArrowRight' && shadow() !== null && !modified(event))
		if (!finishing || !tab()) return false
		event.preventDefault()
		return true
	}

	return {
		shadow,
		put,
		track,
		typed,
		keyDown,
		ref: (element: Field) => {
			field = element
		},
	}
}

const modified = (event: KeyboardEvent) =>
	event.shiftKey || event.ctrlKey || event.altKey || event.metaKey

/**
 * The line again over the box, so the ghost lands where the caret is. Merged,
 * the copy is what shows and the caret is drawn in it; otherwise the typed
 * part is see-through over the box's own.
 */
export function Ghost(props: {
	picture: Preview | null
	ref?: HTMLDivElement | ((element: HTMLDivElement) => void)
}) {
	return (
		<Show when={props.picture}>
			{(picture) => (
				<div class='composer-ghost' ref={props.ref} aria-hidden='true'>
					<Pieces of={picture().head} />
					<span class='composer-caret' />
					<Pieces of={picture().tail} />
				</div>
			)}
		</Show>
	)
}

function Pieces(props: { of: Piece[] }) {
	return (
		<For each={props.of}>
			{(piece) => (
				<span classList={{ 'composer-typed': !piece.ghost }}>{piece.text}</span>
			)}
		</For>
	)
}
