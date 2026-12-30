import { MemoryRouter, Route, createMemoryHistory } from '@solidjs/router'
import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library'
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
import type { Settings } from '../ipc/bindings/Settings'
import { CardGrips } from '../components/CardGrips'
import { languageName } from '../lib/translate/detect'
import { setBuild } from '../store/build'
import { applySettings } from '../store/settings'
import { SettingsView } from './Settings'

// The view talks to Rust when it saves. Nothing here waits for that, but the
// call must not be a missing import. The models and the sandbox are asked for
// once a run, by whichever test draws the view first.
vi.mock('@tauri-apps/api/core', () => ({
	invoke: vi.fn(async (command: string) => {
		if (command === 'sandbox_unavailable') return null
		if (command !== 'translation_models') throw new Error('not in this test')
		const pairs = ['zh-Hans', 'ru'].map((from) => ({ from, to: 'en', size: 1 }))
		return { engine: 1, pairs }
	}),
}))

// The edge line's row is drawn on Windows only.
vi.mock('../lib/platform', async (original) => ({
	...(await original<typeof import('../lib/platform')>()),
	IS_WINDOWS: true,
}))

function loaded(): Settings {
	return {
		$schema: null,
		lan: { enabled: false },
		games: { overrides: [] },
		mods: {
			trusted: [],
			newPerCommit: false,
			sandboxBar: false,
			openGames: [],
		},
		servers: [
			{
				builtin: 'bar',
				host: 'server4.beyondallreason.info',
				name: 'BAR',
				ports: [8200, 8201],
				allowUnencrypted: false,
				website: null,
				rapid: null,
				maps: null,
				username: 'me',
				channels: ['main'],
				autoLogin: null,
			},
		],
		account: { rememberPassword: false, autoLogin: false },
		connection: { idleDisconnectMinutes: 60 },
		paths: { dataDir: null },
		play: {
			joinAs: 'remember',
			lastWasPlayer: true,
			lastSide: 0,
			autoLaunch: true,
			autoDownload: true,
			pveStats: true,
			showLeaversPve: true,
			showLeaversPvp: false,
		},
		notifications: {
			privateMessage: 'desktop',
			mention: 'desktop',
			ring: 'desktop',
			friendOnline: 'off',
			friendRequest: 'both',
			party: 'both',
			vote: 'lobby',
			gameStarting: 'desktop',
			gameEnded: 'desktop',
			doNotDisturb: false,
			widgetUpdates: true,
		},
		battleList: {
			showPassworded: true,
			showLocked: true,
			showRunning: true,
			showEmpty: false,
			friendsOnly: false,
			mode: 'all',
			sort: 'relevance',
			sortDescending: false,
		},
		chat: {
			filterHostChatter: true,
			maxLines: 3000,
			muted: ['main'],
			translate: true,
			translateInto: 'en',
			translateFrom: [],
			alwaysTranslate: [],
			neverTranslate: [],
		},
		overlay: {
			enabled: true,
			hotkey: 'Alt+Shift+L',
			returnFocusToGame: true,
			inGameEscape: true,
			edgeLine: false,
			paddingX: 40,
			paddingY: 40,
		},
		tweaks: { styluaConfig: null, defaultSlot: 'tweakdefs1' },
		logging: { filter: 'info' },
		updates: { automatic: true, download: true },
		ui: { scale: {} },
	}
}

/** The three buttons of one notification row, by the row's label. */
function choiceFor(container: HTMLElement, label: string) {
	const row = [...container.querySelectorAll('.choice-row')].find((element) =>
		element.textContent?.startsWith(label),
	)
	if (!row) throw new Error(`no row for ${label}`)
	const buttons = [...row.querySelectorAll('button')]
	return {
		click: (name: string) => {
			const button = buttons.find((b) => b.textContent?.trim() === name)
			if (!button) throw new Error(`no ${name} button`)
			fireEvent.click(button)
		},
		lit: () =>
			buttons
				.filter((button) => button.classList.contains('on'))
				.map((button) => button.textContent?.trim()),
	}
}

function openAt(address: string) {
	const history = createMemoryHistory()
	history.set({ value: address })
	return render(() => (
		<MemoryRouter history={history}>
			<Route path='/' component={SettingsView} />
		</MemoryRouter>
	))
}

/**
 * The view scrolled to its notifications.
 *
 * Opened at the address rather than through the index, because that address
 * is the feature: the corner notices link straight to this section, and the
 * section is a search parameter so that a link can name it.
 */
const openNotifications = () => openAt('/?section=notifications')

/** The rows a search has left showing, by their first line of text. */
function shown(container: HTMLElement): string[] {
	return [...container.querySelectorAll('.set-row')]
		.filter((row) => !row.hasAttribute('hidden'))
		.map((row) => row.textContent?.trim().split('\n')[0] ?? '')
}

function search(container: HTMLElement, query: string) {
	const box = container.querySelector<HTMLInputElement>(
		'input[aria-label="Search settings"]',
	)
	if (!box) throw new Error('no search box')
	fireEvent.input(box, { target: { value: query } })
}

/** The ids of the elements asked to scroll into view, in order. */
const scrolledTo: string[] = []

beforeAll(() => {
	// happy-dom lays nothing out, so there is nothing to scroll; what was asked
	// for is what can be checked.
	Element.prototype.scrollIntoView = function (this: Element) {
		scrolledTo.push(this.id)
	}
})

describe('finding a setting', () => {
	beforeEach(() => {
		applySettings(loaded())
		scrolledTo.length = 0
	})

	test('a word from a description finds the row it describes', () => {
		const { container } = openAt('/')
		search(container, 'metered')
		expect(shown(container)).toHaveLength(1)
		expect(shown(container)[0]).toContain(
			'Download what a room needs automatically',
		)
	})

	test('the words of a label find it, in any order', () => {
		const { container } = openAt('/')
		search(container, 'chatter bot')
		expect(shown(container)).toHaveLength(1)
		expect(shown(container)[0]).toContain('Filter bot chatter')
	})

	test("a section's title finds every row in it", () => {
		const { container } = openAt('/')
		const overlay = container.querySelector('#settings-overlay')
		search(container, 'overlay')
		const rows = overlay?.querySelectorAll('.set-row') ?? []
		expect(rows.length).toBeGreaterThan(1)
		for (const row of rows) expect(row.hasAttribute('hidden')).toBe(false)
	})

	test('clearing the search brings every row back', () => {
		const { container } = openAt('/')
		const every = container.querySelectorAll('.set-row').length
		search(container, 'metered')
		search(container, '')
		expect(shown(container)).toHaveLength(every)
	})

	test('what a notification means is on the page, not in a tooltip', () => {
		const { container } = openAt('/')
		expect(container.textContent).toContain(
			'which is how a host says the game is waiting on you',
		)
		expect(container.querySelector('.choice-row[title]')).toBeNull()
	})

	test('a link naming a section scrolls to it', () => {
		openNotifications()
		expect(scrolledTo).toEqual(['settings-notifications'])
	})

	/** Where the offer after a slow switch to the lobby leads. */
	test('a link naming a setting focuses it and lights its row', () => {
		const { container } = openAt('/?setting=edgeLine')
		const row = container.querySelector('[data-setting="edgeLine"]')
		expect(row?.classList.contains('lit')).toBe(true)
		expect(document.activeElement).toBe(row?.querySelector('input'))
	})

	test('the overview jumps to the section it names, and marks it', () => {
		const { container } = openAt('/')
		const overview = container.querySelector('.settings-overview')
		const chat = [...(overview?.querySelectorAll('button') ?? [])].find(
			(button) => button.textContent === 'Chat',
		)
		if (!chat) throw new Error('no Chat entry')
		fireEvent.click(chat)
		expect(scrolledTo).toEqual(['settings-chat'])
		expect(chat.classList.contains('on')).toBe(true)
		expect(chat.getAttribute('aria-current')).toBe('location')
	})

	test('the overview marks the section under the pointer, then the scroll again', () => {
		const { container } = openAt('/')
		const marked = () =>
			container.querySelector('.settings-overview .on')?.textContent
		expect(marked()).toBe('Account')

		const chatRow = container.querySelector('#settings-chat .set-row')!
		fireEvent.mouseOver(chatRow)
		expect(marked()).toBe('Chat')

		// Crossing the space between two sections is not leaving them.
		fireEvent.mouseOver(container.querySelector('.settings-body')!)
		expect(marked()).toBe('Chat')

		fireEvent.mouseLeave(container.querySelector('.settings-body')!)
		expect(marked()).toBe('Account')
	})

	test('while searching, the page itself is the overview', () => {
		const { container } = openAt('/')
		search(container, 'metered')
		expect(container.querySelector('.settings-overview')).toBeNull()
	})

	test('every section is headed by its name, with its rows beneath', () => {
		const { container } = openAt('/')
		const chat = container.querySelector('#settings-chat')
		expect(chat?.querySelector(':scope > h2')?.textContent).toBe('Chat')
		expect(
			chat?.querySelectorAll(':scope > .set-rows > .set-row').length,
		).toBeGreaterThan(0)
		expect(container.querySelector('fieldset')).toBeNull()
	})
})

describe('choosing where a notification goes', () => {
	beforeEach(() => applySettings(loaded()))

	test('do not disturb greys the rows it silences, and they stay changeable', () => {
		const { container } = openNotifications()
		const section = container.querySelector('#settings-notifications')!
		const silenced = () => section.querySelectorAll('.set-row.silenced').length
		expect(silenced()).toBe(0)

		const dnd = [...section.querySelectorAll('label')].find((label) =>
			label.textContent?.includes('Do not disturb'),
		)!
		fireEvent.click(dnd.querySelector('input')!)
		// The nine kinds, the line saying what their places mean and the widget
		// update count; not the switch itself.
		expect(silenced()).toBe(11)
		expect(dnd.closest('.set-row')?.classList.contains('silenced')).toBe(false)
		expect(section.querySelector('.silenced button:disabled')).toBeNull()
	})

	test('in lobby and desktop toggle on their own, and off clears both', () => {
		const { container } = openNotifications()
		const mention = choiceFor(container, 'Someone says my name')

		expect(mention.lit()).toEqual(['Desktop'])

		mention.click('In lobby')
		expect(mention.lit()).toEqual(['In lobby', 'Desktop'])

		mention.click('Desktop')
		expect(mention.lit()).toEqual(['In lobby'])

		mention.click('In lobby')
		expect(mention.lit()).toEqual(['Off'])

		mention.click('Desktop')
		mention.click('In lobby')
		mention.click('Off')
		expect(mention.lit()).toEqual(['Off'])
	})

	test('a row is chosen on its own, leaving its neighbours alone', () => {
		const { container } = openNotifications()
		const mention = choiceFor(container, 'Someone says my name')
		const ring = choiceFor(container, 'Someone rings me')

		mention.click('In lobby')
		expect(ring.lit()).toEqual(['Desktop'])
	})
})

describe('a change made elsewhere while the page has one waiting', () => {
	beforeEach(() => {
		cleanup()
		applySettings(loaded())
	})
	afterEach(() => {
		cleanup()
		vi.useRealTimers()
		vi.mocked(invoke).mockImplementation(async () => {
			throw new Error('not in this test')
		})
	})

	test('keeps what is waiting to be saved', () => {
		const { container } = openNotifications()
		const mention = choiceFor(container, 'Someone says my name')
		mention.click('In lobby')
		// The wheel sizing the interface writes the settings meanwhile.
		applySettings({ ...loaded(), ui: { scale: { '1920x1080': 110 } } })
		expect(mention.lit()).toEqual(['In lobby', 'Desktop'])
	})

	test('takes what the app made of a save, rather than saving again', async () => {
		vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
		const saves: Settings[] = []
		vi.mocked(invoke).mockImplementation(async (_command, args) => {
			const sent = (args as { settings: Settings }).settings
			saves.push(sent)
			return {
				...sent,
				notifications: { ...sent.notifications, mention: 'off' },
			}
		})
		const { container } = openNotifications()
		choiceFor(container, 'Someone says my name').click('In lobby')
		await vi.advanceTimersByTimeAsync(5_000)
		expect(saves).toHaveLength(1)
		expect(choiceFor(container, 'Someone says my name').lit()).toEqual(['Off'])
	})
})

test("the overlay's padding is drawn as it is typed, over an edge dragged by hand", () => {
	applySettings(loaded())
	const grips = render(() => <CardGrips />).container
	const drawn = (side: string) =>
		document.documentElement.style.getPropertyValue(`--card-${side}`)
	const drag = (type: string, clientX: number) =>
		new MouseEvent(type, { clientX, bubbles: true })
	grips.querySelector('.card-grip.e')?.dispatchEvent(drag('pointerdown', 90))
	window.dispatchEvent(drag('pointermove', 80))
	window.dispatchEvent(drag('pointerup', 80))
	expect(drawn('right')).toBe('50px')

	const { container } = openAt('/')
	const field = container.querySelector<HTMLInputElement>(
		'[data-setting="overlayPadding"] input',
	)!
	fireEvent.input(field, { target: { value: '60' } })
	expect([drawn('left'), drawn('right')]).toEqual(['60px', '60px'])
	expect(drawn('top')).toBe('40px')

	// Cleared to type another number, it is not a padding of nothing.
	fireEvent.input(field, { target: { value: '' } })
	expect(drawn('left')).toBe('60px')
	cleanup()
})

describe('about', () => {
	beforeEach(() => {
		applySettings(loaded())
		setBuild({ version: '0.1.43', commit: 'a29589c', playsOnline: true })
	})

	test('the page ends in About, which carries the build once', () => {
		const { container } = openAt('/')
		const last = [...container.querySelectorAll('.set-section')].at(-1)
		expect(last?.id).toBe('settings-about')
		expect(last?.querySelector(':scope > h2')?.textContent).toBe('About')
		expect(last?.textContent).toContain('modlobby 0.1.43+a29589c')
		expect(
			container.textContent?.split('modlobby 0.1.43+a29589c'),
		).toHaveLength(2)
	})

	test('the overview lists About last', () => {
		const { container } = openAt('/')
		const names = [
			...container.querySelectorAll('.settings-overview button'),
		].map((button) => button.textContent)
		expect(names.at(-1)).toBe('About')
	})

	test('About offers the support page', () => {
		const { container } = openAt('/')
		const about = container.querySelector('#settings-about')
		const labels = [...(about?.querySelectorAll('button') ?? [])].map(
			(button) => button.textContent?.trim(),
		)
		expect(labels).toContain('Support modlobby')
	})
})

test('a language chosen to translate from is saved, and a click on it takes it out', async () => {
	applySettings(loaded())
	const view = openAt('/')
	const chinese = languageName('zh-Hans')
	await view.findByText(chinese)
	const saved: string[][] = []
	vi.mocked(invoke).mockImplementation(async (_command, args) => {
		const { settings } = args as { settings: Settings }
		saved.push(settings.chat.translateFrom)
		return settings
	})

	fireEvent.change(view.getByLabelText('Language to translate chat from'), {
		target: { value: 'zh-Hans' },
	})
	await waitFor(() => expect(saved.at(-1)).toEqual(['zh-Hans']))

	fireEvent.click(view.getByText(`${chinese} ✕`))
	await waitFor(() => expect(saved.at(-1)).toEqual([]))
})
