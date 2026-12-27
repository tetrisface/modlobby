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
		translate: async (from, to, text) => `[${from}>${to}] ${text}`,
	})
	vi.mocked(invoke).mockImplementation(async (command, args) => {
		if (command === 'translation_models')
			return {
				engine: 1_200_000,
				pairs: [
					{ from: 'zh-Hans', to: 'en', size: 47_597_117 },
					{ from: 'ru', to: 'en', size: 24_142_431 },
					{ from: 'en', to: 'sv', size: 14_340_000 },
				],
			}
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

	await view.findByText('[zh-Hans>en] 你们打得不错')
	expect(view.queryByText('Translate?')).toBeNull()
	view.getByText(`${CHINESE} ▾`)
})

test("game chat a host relays is translated without the player's name", async () => {
	const line = { ...said('<muddy> кто хочет играть'), from: 'Host[EU6][004]' }
	const view = render(() => <Translation line={line} />)

	fireEvent.click(await view.findByText('Translate?'))

	await view.findByText('[ru>en] кто хочет играть')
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
	await always.findByText('[zh-Hans>en] 再来一局吗')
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

test('with languages chosen, a line in any other offers nothing', async () => {
	const [chinese, russian] = [said('再来一局吗'), said('кто хочет играть')]
	setSettingsSignal(withChat({ translateFrom: ['zh-Hans'] }))
	const view = render(() => (
		<>
			<Translation line={russian} />
			<Translation line={chinese} />
		</>
	))

	// The Chinese line's offer is drawn once detection is done for both.
	await view.findByText(`${CHINESE} ▾`)
	expect(view.queryByText(`${languageName('ru')} ▾`)).toBeNull()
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
	await view.findByText('[zh-Hans>en] 有没有人会说中文')
})

test('lines go into the language set, through English where no model goes straight', async () => {
	const [english, russian, japanese] = [
		said('can we balance teams please'),
		said('кто хочет играть'),
		said('この地図は大きすぎる'),
	]
	setSettingsSignal(
		withChat({ translateInto: 'sv', alwaysTranslate: ['en', 'ru', 'ja'] }),
	)
	const view = render(() => (
		<>
			<Translation line={english} />
			<Translation line={russian} />
			<Translation line={japanese} />
		</>
	))

	await view.findByText('[en>sv] can we balance teams please')
	await view.findByText('[en>sv] [ru>en] кто хочет играть')
	// No model into English or Swedish in this registry.
	expect(view.queryByText(`${languageName('ja')} ▾`)).toBeNull()
})

test('a short line is read in the language its speaker was last plainly heard in', async () => {
	const [plain, short] = [
		{ ...said('can we balance teams please'), from: 'muddy' },
		{ ...said('in tech'), from: 'muddy' },
	]
	setSettingsSignal(withChat({ translateInto: 'sv', alwaysTranslate: ['en'] }))
	const view = render(() => (
		<>
			<Translation line={plain} />
			<Translation line={short} />
		</>
	))

	await view.findByText('[en>sv] in tech')
})

test('with translating off, no line offers or arrives translated, and turning it on brings them', async () => {
	const line = said('有没有人在线')
	const set = (translate: boolean) =>
		setSettingsSignal(withChat({ translate, alwaysTranslate: ['zh-Hans'] }))
	set(false)
	const view = render(() => <Translation line={line} />)
	expect(view.queryByText(`${CHINESE} ▾`)).toBeNull()

	set(true)
	await view.findByText('[zh-Hans>en] 有没有人在线')

	set(false)
	expect(view.queryByText('[zh-Hans>en] 有没有人在线')).toBeNull()
})

test('a shortcode is kept from the translator, which would translate it, and drawn', async () => {
	const line = said(':facepalm: кто хочет играть :pray: !!')
	const view = render(() => <Translation line={line} />)

	fireEvent.click(await view.findByText('Translate?'))

	await view.findByAltText(':facepalm:')
	view.getByAltText(':pray:')
	expect(view.container.querySelector('.translated')?.textContent).toBe(
		' [ru>en] кто хочет играть  !!',
	)
})
