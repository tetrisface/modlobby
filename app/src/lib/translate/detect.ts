/**
 * Which language a chat line is in, when that is plain.
 *
 * A wrong guess costs more than a missed one: an offer on a line in the
 * reader's own language would sit beside every "gg" in the log. So a line
 * written in Han, kana or Hangul is told by its script, and any other line
 * only when the detector calls its own answer reliable and it is plainly not
 * lobby English -- or when the language its speaker writes in scores about as
 * well as the detector's guess, which is how "but" and "in tech" are told at
 * all. "lol", "XD" and `!cv start` are offered nothing.
 */

import { SHORTCODES } from '../emoji/emoji'

/** The detector this takes, so a test can hand it the same one. */
export type Detector = {
	detect(text: string): {
		language: string
		isReliable(): boolean
		getScores(): Record<string, number>
	}
}

/** A line's language, and whether the line alone shows it. */
export type Detected = { code: string; sure: boolean }

const KANA = /[぀-ヿ]/
const HANGUL = /[가-힯ᄀ-ᇿ]/
const HAN = /\p{Script=Han}/gu

/**
 * Forms only Traditional Chinese writes, and their Simplified twins: common
 * enough that a line of chat holds one or the other.
 */
const TRADITIONAL =
	'們這個說會為國對時過還進後麼嗎開關點戰隊讓給學樣實發現經頭與無幾邊見長馬東車門問間題體電話機場線買賣錢輸贏樂聽覺應從來圖幫擊'
const SIMPLIFIED =
	'们这个说会为国对时过还进后么吗开关点战队让给学样实发现经头与无几边见长马东车门问间题体电话机场线买卖钱输赢乐听觉应从来图帮击'

/** Where the detector's code and the model registry's differ. */
const REGISTRY: Record<string, string> = { no: 'nb' }
const DETECTOR = Object.fromEntries(
	Object.entries(REGISTRY).map(([detector, registry]) => [registry, detector]),
)

/**
 * How far below the detector's guess the speaker's language may score and
 * still be taken. Measured on chat: English trails Dutch by 0.001 on "in
 * tech", Polish by 0.021 on "go eco", Portuguese by 0.040 on "no"; on ":D"
 * it trails Lithuanian by 0.079.
 */
const ABOUT_AS_LIKELY = 0.05

/** A letter English does not write: `ü`, `ł`, `я`. */
const FOREIGN_LETTER = /(?!\p{ASCII})\p{L}/u

/**
 * Whether a line is plainly not lobby English, which the detector reliably
 * takes for anything: "let noob do noob" for Czech, "Pls dont sell me" for
 * French. Measured on 31 000 lines of game chat, these two bounds leave 55 of
 * 1067 offers, nearly all of them on lines in another language. Four words
 * would let "yeah im dead lol" through as German.
 */
function plainlyForeign(said: string, aheadOfEnglish: number): boolean {
	if (FOREIGN_LETTER.test(said)) return true
	const words = said.match(/\p{L}+/gu) ?? []
	return words.length >= 5 && aheadOfEnglish >= 0.25
}

/**
 * `text`'s language by the model registry's code, or null for a guess.
 * `usual` is the language its speaker, or else the room, was last plainly
 * heard in.
 */
export function detectLanguage(
	text: string,
	detector: Detector,
	usual: string | null = null,
): Detected | null {
	const said = text.replace(SHORTCODES, ' ').trim()
	// A host command reads as a word or two of something.
	if (said.startsWith('!') || said.startsWith('$')) return null
	if (KANA.test(said)) return { code: 'ja', sure: true }
	if (HANGUL.test(said)) return { code: 'ko', sure: true }
	const han = said.match(HAN) ?? []
	if (han.length >= 2) return { code: chinese(han), sure: true }

	const found = detector.detect(said)
	const guess = found.language
		? (REGISTRY[found.language] ?? found.language)
		: null
	const scores = found.getScores()
	const top = Math.max(0, ...Object.values(scores))
	const sure =
		guess !== null &&
		found.isReliable() &&
		(guess === 'en' || plainlyForeign(said, top - (scores.en ?? 0)))
	const own = usual === null ? undefined : scores[DETECTOR[usual] ?? usual]
	if (own !== undefined && top - own <= ABOUT_AS_LIKELY)
		return { code: usual!, sure: sure && guess === usual }
	return sure ? { code: guess, sure } : null
}

/** Traditional when its own forms outnumber the Simplified ones, which most chat is. */
function chinese(han: string[]): string {
	let lean = 0
	for (const char of han) {
		if (TRADITIONAL.includes(char)) lean += 1
		else if (SIMPLIFIED.includes(char)) lean -= 1
	}
	return lean > 0 ? 'zh-Hant' : 'zh-Hans'
}

/** The detector, loaded the first time a line asks: it is a megabyte of n-grams. */
let loading: Promise<Detector> | undefined
export function loadDetector(): Promise<Detector> {
	loading ??= load()
	return loading
}

async function load(): Promise<Detector> {
	const { eld } = await import('eld/extrasmall')
	return eld
}

const names = new Intl.DisplayNames(['en'], { type: 'language' })
/** `zh-Hans` as "Simplified Chinese". */
export const languageName = (code: string) => names.of(code) ?? code
