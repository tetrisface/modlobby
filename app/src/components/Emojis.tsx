import { For, Show } from 'solid-js'
import { EMOJI, picture, split } from '../lib/emoji/emoji'

/** Named, so the canvas asks the fonts the page draws with. */
const FONT =
	"'Apple Color Emoji', 'Segoe UI Emoji', 'Noto Color Emoji', sans-serif"

const answers = new Map<string, boolean>()

/** Whether this machine's fonts draw `emoji`, asked once for each. */
function inFont(emoji: string): boolean {
	const known = answers.get(emoji)
	if (known !== undefined) return known
	const answer = drawnInColour(emoji)
	answers.set(emoji, answer)
	return answer
}

/**
 * The empty box of a missing glyph, and an outline from a text font, come out
 * in the pen's own black. Only an emoji font brings colours.
 */
function drawnInColour(emoji: string): boolean {
	const canvas = document.createElement('canvas')
	canvas.width = canvas.height = 32
	const pen = canvas.getContext('2d', { willReadFrequently: true })
	if (!pen) return false
	pen.font = `24px ${FONT}`
	pen.textBaseline = 'top'
	pen.fillText(emoji, 0, 0)
	return pen
		.getImageData(0, 0, 32, 32)
		.data.some((value, at) => at % 4 !== 3 && value > 64)
}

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
