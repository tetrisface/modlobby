import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { ChatLine } from '../ipc/bindings/ChatLine'
import type { Settings } from '../ipc/bindings/Settings'
import { languageName } from '../lib/translate/detect'
import { setSettingsSignal } from '../store/settings'
import { setTranslator } from '../store/translation'
import { blankSettings } from '../views/Settings'
import { Translation, TranslationMenu } from './Translation'

vi.mock('@tauri-apps/api/core', async () => ({ invoke: vi.fn() }))

/** Translations stay for the run, so each test says its own lines. */
let seq = 0
const said = (text: string): ChatLine => ({
	seq: ++seq,
	room: '#battle',
	from: 'kun',
	text,
	kind: 'chat',
	mention: false,
	at: 0,
})

/** As the webview names it: Chromium and Node word it differently. */
const CHINESE = languageName('zh-Hans')

const withChat = (chat: Partial<Settings['chat']>): Settings => {
	const blank = blankSettings()
	return { ...blank, chat: { ...blank.chat, ...chat } }
}

beforeEach(() => {
	setTranslator({
		prepare: async () => {},
		translate: async (from, text) => `[${from}] ${text}`,
	})
	vi.mocked(invoke).mockImplementation(async (command, args) => {
		if (command === 'translation_languages')
			return [
				{ code: 'zh-Hans', size: 47_597_117 },
				{ code: 'ru', size: 24_142_431 },
			]
		if (command === 'update_settings')
			return (args as { settings: Settings }).settings
		throw new Error(`unexpected ${command}`)
	})
	setSettingsSignal(blankSettings())
})

afterEach(() => {
	cleanup()
	setSettingsSignal(null)
	vi.mocked(invoke).mockReset()
})

test('a click on the offer puts the translation in its place', async () => {
	const line = said('你们打得不错')
	const view = render(() => <Translation line={line} />)

	fireEvent.click(await view.findByText('Translate?'))

	await view.findByText('[zh-Hans] 你们打得不错')
	expect(view.queryByText('Translate?')).toBeNull()
	view.getByText(`${CHINESE} ▾`)
})

test('a language set to always translate needs no click, and one never offered shows nothing', async () => {
	// Made outside the render: a prop is read again on every access.
	const [again, refused, russian] = [
		said('再来一局吗'),
		said('再来一局吗'),
		said('кто хочет играть'),
	]
	setSettingsSignal(withChat({ alwaysTranslate: ['zh-Hans'] }))
	const always = render(() => <Translation line={again} />)
	await always.findByText('[zh-Hans] 再来一局吗')
	cleanup()

	setSettingsSignal(withChat({ neverTranslate: ['zh-Hans'] }))
	const never = render(() => (
		<>
			<Translation line={refused} />
			<Translation line={russian} />
		</>
	))
	// The Russian line's offer is drawn once detection is done for both.
	await never.findByText('Translate?')
	expect(never.queryByText(`${CHINESE} ▾`)).toBeNull()
})

test("the tag's menu sets the language to always translate, and the line on screen follows", async () => {
	const line = said('有没有人会说中文')
	const view = render(() => (
		<>
			<Translation line={line} />
			<TranslationMenu />
		</>
	))

	fireEvent.click(await view.findByText(`${CHINESE} ▾`))
	fireEvent.click(view.getByText(`Always translate ${CHINESE}`))

	await waitFor(() =>
		expect(invoke).toHaveBeenCalledWith('update_settings', {
			settings: expect.objectContaining({
				chat: expect.objectContaining({ alwaysTranslate: ['zh-Hans'] }),
			}),
		}),
	)
	await view.findByText('[zh-Hans] 有没有人会说中文')
})
