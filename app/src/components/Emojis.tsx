import { For, Show } from 'solid-js'
import { EMOJI, picture, split } from '../lib/emoji/emoji'
import { FONT, inFont } from '../lib/emoji/font'

/**
 * Text with its shortcodes drawn: in the machine's emoji font, or from our own
 * pictures where that has none -- Linux need not have one at all, and an older
 * font lacks the newer emoji.
 */
export function Emojis(props: { text: string }) {
	return (
		<For each={split(props.text)}>
			{({ text, name }) =>
				name ? (
					<Show
						when={inFont(EMOJI[name]!)}
						fallback={
							<img class='emoji' src={picture(name)} alt={text} title={text} />
						}
					>
						<span class='emoji' style={{ 'font-family': FONT }} title={text}>
							{EMOJI[name]}
						</span>
					</Show>
				) : (
					text
				)
			}
		</For>
	)
}
