/**
 * Which language a chat line is in, when it is plainly not English.
 *
 * A wrong guess costs more than a missed one: an offer on an English line
 * would sit beside every "gg" in the log. So a line written in Han, kana or
 * Hangul is told by its script, and any other line only when the detector
 * calls its own answer reliable. "lol", "t2 con plz" and `!cv start` are
 * offered nothing.
 */

/** The detector this takes, so a test can hand it the same one. */
export type Detector = {
	detect(text: string): { language: string; isReliable(): boolean }
}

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

/** The model registry's code for `text`'s language, or null for English or a guess. */
export function detectLanguage(
	text: string,
	detector: Detector,
): string | null {
	const said = text.trim()
	// A host command reads as a word or two of something.
	if (said.startsWith('!') || said.startsWith('$')) return null
	if (KANA.test(said)) return 'ja'
	if (HANGUL.test(said)) return 'ko'
	const han = said.match(HAN) ?? []
	if (han.length >= 2) return chinese(han)
	const found = detector.detect(said)
	if (!found.isReliable() || !found.language || found.language === 'en')
		return null
	return REGISTRY[found.language] ?? found.language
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
