import { eld } from 'eld/extrasmall'
import { expect, test } from 'vitest'
import { detectLanguage } from './detect'

const detect = (text: string, usual: string | null = null) =>
	detectLanguage(text, eld, usual)?.code ?? null

test('chat noise is named nothing, and an English sentence English', () => {
	for (const line of [
		'gg wp',
		'lol',
		'brb',
		'ty all',
		't2 con plz',
		'!cv start',
		'$joinq',
	])
		expect(detect(line), line).toBeNull()
	for (const line of [
		'can we balance teams please',
		'i need more metal on the left',
	])
		expect(detect(line), line).toBe('en')
})

test('a sentence in another language is named by the model registry code', () => {
	expect(detect('Ich brauche Hilfe auf der linken Seite')).toBe('de')
	expect(detect('Potrzebuję pomocy na środku')).toBe('pl')
	expect(detect('кто хочет играть')).toBe('ru')
	expect(detect('Привіт, як справи')).toBe('uk')
})

test('Chinese goes to the model for its script, and kana makes it Japanese', () => {
	expect(detect('你们打得不错')).toBe('zh-Hans')
	expect(detect('gg 下次再见')).toBe('zh-Hans')
	expect(detect('這個地圖太大了，我們再來一局嗎')).toBe('zh-Hant')
	expect(detect('この地図は大きすぎる')).toBe('ja')
	expect(detect('안녕하세요')).toBe('ko')
})

test("a line too short to tell alone is read in its speaker's language, when that scores about as well", () => {
	expect(detect('in tech')).toBeNull()
	expect(detect('in tech', 'en')).toBe('en')
	expect(detect('and me', 'en')).toBe('en')
	for (const noise of ['XD', 'lol', 'gg wp', ':D'])
		expect(detect(noise, 'en'), noise).toBeNull()
	// A line plainly in another language stays in it.
	expect(detect('Ich brauche Hilfe auf der linken Seite', 'en')).toBe('de')
})

test('a shortcode is a picture, not a word of any language', () => {
	for (const usual of ['fr', 'de', 'ru', 'zh-Hans'])
		for (const line of [':pensive:', ':facepalm: :salute:', ':joy_cat:'])
			expect(detect(line, usual), `${line} from ${usual}`).toBeNull()
	expect(detect(':facepalm: кто хочет играть :pray:')).toBe('ru')
})

test('lobby English the detector reads as another language is named nothing', () => {
	for (const line of [
		'let noob do noob', // Czech
		'Pls dont sell me', // French
		'yeah im dead lol', // German, English not scored at all
		'sry i cant save u :(', // Croatian
	])
		expect(detect(line), line).toBeNull()
})

test('a short line with a letter English does not write is told alone', () => {
	expect(detect('tack så mycket')).toBe('sv')
	expect(detect('einheiten bitte zurück')).toBe('de')
	expect(detect('wir sprengen einfach nichts')).toBeNull()
	expect(detect('wir sprengen einfach nichts', 'de')).toBe('de')
})
