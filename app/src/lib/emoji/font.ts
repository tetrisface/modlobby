import { EMOJI, SHORTCODES } from './emoji'

/** Named, so the canvas asks the fonts the page draws with. */
export const FONT =
	"'Apple Color Emoji', 'Segoe UI Emoji', 'Noto Color Emoji', sans-serif"

const answers = new Map<string, boolean>()

/** Whether this machine's fonts draw `emoji`, asked once for each. */
export function inFont(emoji: string): boolean {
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
 * A text for where only text goes, such as the desktop's own notifications.
 * An emoji the font has not stays a shortcode: a picture cannot stand in.
 */
export const plainEmoji = (text: string) =>
	text.replace(SHORTCODES, (code, name: string) =>
		inFont(EMOJI[name]!) ? EMOJI[name]! : code,
	)
