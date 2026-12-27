import { Show, createMemo } from 'solid-js'
import type { ChatLine } from '../ipc/bindings/ChatLine'
import { type Entry, keep, segment } from '../lib/hostTable'
import { Emojis } from './Emojis'
import { Linkify } from './Linkify'
import { Translation } from './Translation'

/** A log's lines as it draws them: host tables gathered, each kept while unchanged. */
export function createEntries(lines: () => readonly ChatLine[]) {
	return createMemo<Entry[]>((previous) => keep(previous, segment(lines())), [])
}

/**
 * What a line says, or the table it opens. A table keeps SPADS's padding in
 * a fixed-width face, which is what lines its columns up, and scrolls rather
 * than wraps when the log is narrower. A line in another language than
 * English offers its translation beside it; one of our own never does.
 */
export function ChatText(props: {
	line: ChatLine
	rows?: string[]
	mine?: boolean
}) {
	return (
		<Show
			when={props.rows}
			fallback={
				<>
					<span class='text'>
						<Linkify
							text={props.line.text}
							plain={(text) => <Emojis text={text} />}
						/>
					</span>
					<Translation line={props.line} mine={props.mine} />
				</>
			}
		>
			{(rows) => <pre class='text host-table'>{rows().join('\n')}</pre>}
		</Show>
	)
}
