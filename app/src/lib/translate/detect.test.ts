import { eld } from 'eld/extrasmall'
import { expect, test } from 'vitest'
import { detectLanguage } from './detect'

const detect = (text: string) => detectLanguage(text, eld)

test('English and chat noise are offered nothing', () => {
	for (const line of [
		'gg wp',
		'lol',
		'brb',
		'ty all',
		't2 con plz',
		'!cv start',
		'$joinq',
		'can we balance teams please',
		'i need more metal on the left',
	])
		expect(detect(line), line).toBeNull()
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
