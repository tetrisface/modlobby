import { MemoryRouter, Route, createMemoryHistory } from '@solidjs/router'
import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import {
	afterEach,
	beforeAll,
	beforeEach,
	describe,
	expect,
	test,
	vi,
} from 'vitest'
import type { ModSetView } from '../ipc/bindings/ModSetView'
import { applySettings } from '../store/settings'
import { blankSettings, SettingsView } from './Settings'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
const asked = vi.mocked(invoke)

const AT = new Date(Date.now() - 2 * 3_600_000).toISOString()

function sphereAndTiny(): ModSetView {
	return {
		id: '0123456789abcdef',
		game: null,
		repos: ['dev/sphere', 'dev/tiny'],
		order: ['dev/tiny', 'dev/sphere'],
		at: AT,
		engine: [
			{ key: 'Fullscreen', before: '1', after: '0', plain: true },
			{ key: 'LogFile', before: null, after: 'x', plain: false },
		],
		widgets: [{ widget: 'Chat', on: true }],
		settings: [
			{
				widget: 'Top Bar',
				key: 'autoHideButtons',
				before: 'false',
				after: 'true',
			},
			{ widget: 'Top Bar', key: 'scale', before: null, after: '1.2' },
		],
		settingsMore: 3,
		keybinds: {
			added: ['"active": "b"'],
			removed: ['"active": "a"'],
			more: 0,
		},
		hotkeys: null,
		blueprints: null,
	}
}

function open() {
	const history = createMemoryHistory()
	history.set({ value: '/?section=modded' })
	return render(() => (
		<MemoryRouter history={history}>
			<Route path='/' component={SettingsView} />
		</MemoryRouter>
	))
}

const section = (root: HTMLElement) =>
	root.querySelector<HTMLElement>('#settings-modded')!

function button(root: Element, text: string): HTMLButtonElement {
	const found = [...root.querySelectorAll('button')].find(
		(candidate) => candidate.textContent?.trim() === text,
	)
	if (!found) throw new Error(`no ${text} button`)
	return found
}

function checkbox(root: Element, label: string): HTMLInputElement {
	const found = [...root.querySelectorAll('label')].find((candidate) =>
		candidate.textContent?.includes(label),
	)
	const box = found?.querySelector<HTMLInputElement>('input[type=checkbox]')
	if (!box) throw new Error(`no ${label} checkbox`)
	return box
}

/** What the backend was asked, by command, with the arguments. */
const calls = (command: string) =>
	asked.mock.calls.filter(([name]) => name === command).map(([, args]) => args)

let sets: ModSetView[] = []

beforeAll(() => {
	Element.prototype.scrollIntoView = () => {}
})

beforeEach(() => {
	sets = []
	asked.mockReset()
	asked.mockImplementation(async (command: string) => {
		if (command === 'mod_settings') return sets
		if (command === 'fold_in_mod_settings') return []
		if (command === 'discard_mod_settings') return []
		return null
	})
	applySettings(blankSettings())
})

afterEach(() => cleanup())

describe('the modded games section', () => {
	test('nothing to show says so', async () => {
		const { container } = open()
		await vi.waitFor(() =>
			expect(section(container).textContent).toContain(
				'No game in the sandbox has left settings behind yet. Settings changed inside another game or a modded game are kept with it and listed here.',
			),
		)
	})

	test('a game set names its game first and offers running it outside the sandbox', async () => {
		sets = [
			{
				...sphereAndTiny(),
				id: 'fedcba9876543210',
				game: 'MechCommander: Legacy',
			},
			sphereAndTiny(),
		]
		const { container } = open()
		await vi.waitFor(() =>
			expect(section(container).textContent).toContain('MechCommander'),
		)
		const [mcl, bar] = [...section(container).querySelectorAll('.mod-set')]
		expect(mcl?.querySelector('summary')?.textContent?.trim()).toMatch(
			/^MechCommander: Legacy/,
		)
		expect(
			[...bar!.querySelectorAll('button')].some(
				(found) => found.textContent?.trim() === 'Run outside the sandbox',
			),
		).toBe(false)
		fireEvent.click(button(mcl!, 'Run outside the sandbox'))
		expect(calls('run_game_outside_sandbox')).toEqual([
			{ label: 'MechCommander: Legacy' },
		])
	})

	test('the page and each set open their own folder', async () => {
		sets = [sphereAndTiny()]
		const { container } = open()
		await vi.waitFor(() =>
			expect(section(container).textContent).toContain('dev/sphere'),
		)
		const folders = [...section(container).querySelectorAll('button')].filter(
			(candidate) => candidate.textContent?.trim() === 'Open folder',
		)
		expect(folders).toHaveLength(2)
		for (const folder of folders) fireEvent.click(folder)
		expect(calls('open_mod_settings_dir')).toEqual([
			{ id: undefined },
			{ id: '0123456789abcdef' },
		])
	})

	test('a set is one line, its changes counted, and stays open over a fold-in', async () => {
		sets = [
			sphereAndTiny(),
			{
				...sphereAndTiny(),
				id: 'fedcba9876543210',
				repos: ['name:Tiny Mod'],
				engine: [],
				widgets: [],
				settings: [],
				settingsMore: 0,
				keybinds: null,
			},
		]
		const { container } = open()
		await vi.waitFor(() =>
			expect(section(container).textContent).toContain('dev/sphere'),
		)
		const rows = () => [
			...section(container).querySelectorAll<HTMLDetailsElement>('.mod-set'),
		]
		const line = (row: HTMLDetailsElement) =>
			[...row.querySelectorAll('summary > span')].map(
				(part) => part.textContent,
			)
		expect(rows().map((row) => row.open)).toEqual([false, false])
		expect(rows().map(line)).toEqual([
			[
				'dev/spheredev/tiny',
				'2 engine settings, 1 widget, 5 widget settings, keybinds',
				'2h ago',
			],
			['Tiny Mod', 'nothing changed', '2h ago'],
		])
		rows()[0]!.open = true
		await vi.waitFor(() => expect(calls('mod_settings')).toHaveLength(1))
		asked.mockImplementation(async (command: string) =>
			command === 'fold_in_mod_settings'
				? [{ ...sphereAndTiny(), engine: [] }]
				: null,
		)
		await new Promise((resolve) => setTimeout(resolve))
		fireEvent.click(button(rows()[0]!, 'Fold in'))
		await vi.waitFor(() => expect(rows()).toHaveLength(1))
		expect(line(rows()[0]!)[1]).toBe('1 widget, 5 widget settings, keybinds')
		expect(rows()[0]!.open).toBe(true)
	})

	test('a set lists its changes, greys a text key, and folds the chosen kinds in', async () => {
		sets = [sphereAndTiny()]
		const { container } = open()
		await vi.waitFor(() =>
			expect(section(container).textContent).toContain('dev/sphere'),
		)
		const text = section(container).textContent ?? ''
		expect(text).toContain('loaded as dev/tiny, dev/sphere')
		expect(text).toContain('Fullscreen: 1 → 0')
		expect(text).toContain('Chat: off → on')
		expect(text).toContain('Top Bar · autoHideButtons: false → true')
		expect(text).toContain('Top Bar · scale: — → 1.2')
		expect(text).toContain('and 3 more')
		expect(text).toContain('+ "active": "b"')
		expect(text).toContain('− "active": "a"')
		expect(text).not.toContain('Hotkeys')
		const logFile = [...section(container).querySelectorAll('li')].find((li) =>
			li.textContent?.trim().startsWith('LogFile'),
		)
		expect(logFile?.classList.contains('by-hand')).toBe(true)
		expect(logFile?.textContent).toContain('set by hand')
		// Keybinds are not wanted this time; the rest fold in.
		fireEvent.click(checkbox(section(container), 'Keybinds'))
		fireEvent.click(button(section(container), 'Fold in'))
		await vi.waitFor(() =>
			expect(calls('fold_in_mod_settings')).toEqual([
				{
					id: '0123456789abcdef',
					kinds: {
						engine: true,
						widgets: true,
						settings: true,
						keybinds: false,
						hotkeys: false,
						blueprints: false,
					},
				},
			]),
		)
		// Folded in, the list is what the backend says it is now: nothing.
		await vi.waitFor(() =>
			expect(section(container).textContent).toContain(
				'No game in the sandbox has left settings behind yet.',
			),
		)
	})

	test('discard asks for the set to be forgotten', async () => {
		sets = [sphereAndTiny()]
		const { container } = open()
		await vi.waitFor(() =>
			expect(section(container).textContent).toContain('dev/sphere'),
		)
		fireEvent.click(button(section(container), 'Discard'))
		await vi.waitFor(() =>
			expect(calls('discard_mod_settings')).toEqual([
				{ id: '0123456789abcdef' },
			]),
		)
	})
})
