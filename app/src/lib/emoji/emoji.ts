/**
 * The emoji Chobby draws for a `:shortcode:`, by name.
 *
 * These names and no more: a shortcode goes over the wire as it is typed, so
 * one Chobby does not know is only text to most of the room. The table is
 * `chat_emojis.lua` in BYAR-Chobby.
 */
export const EMOJI: Readonly<Record<string, string>> = {
	'100': '💯',
	angry: '😠',
	broken_heart: '💔',
	checkmark: '✅',
	clap: '👏',
	confused: '😕',
	cookie: '🍪',
	cool: '😎',
	cry: '😢',
	facepalm: '🤦',
	fire: '🔥',
	gg: '🤝',
	goat: '🐐',
	grin: '😁',
	heart: '❤️',
	joy: '😂',
	joy_cat: '😹',
	laughing: '😆',
	mouse: '🐭',
	ok_hand: '👌',
	party: '🥳',
	pensive: '😔',
	pleading: '🥺',
	pray: '🙏',
	raised_eyebrow: '🤨',
	rofl: '🤣',
	salute: '🫡',
	shrug: '🤷',
	slight_smile: '🙂',
	smile: '😄',
	smiley: '😃',
	sob: '😭',
	skull: '💀',
	thinking: '🤔',
	thumbsdown: '👎',
	thumbsup: '👍',
	tada: '🎉',
	wave: '👋',
	wink: '😉',
	x: '❌',
}

/** Every known shortcode in a text, colons and all. */
export const SHORTCODES = new RegExp(`:(${Object.keys(EMOJI).join('|')}):`, 'g')

const PICTURES = import.meta.glob<string>('./vendor/*.svg', {
	eager: true,
	query: '?url',
	import: 'default',
})

/** The address of our own picture of an emoji. */
export const picture = (name: string) => PICTURES[`./vendor/${name}.svg`]

type Piece = { text: string; name?: string }

/** A text cut at its shortcodes, each of which carries its name. */
export function split(text: string): Piece[] {
	const pieces: Piece[] = []
	let at = 0
	for (const match of text.matchAll(SHORTCODES)) {
		if (match.index > at) pieces.push({ text: text.slice(at, match.index) })
		pieces.push({ text: match[0], name: match[1] })
		at = match.index + match[0].length
	}
	if (at < text.length) pieces.push({ text: text.slice(at) })
	return pieces
}
