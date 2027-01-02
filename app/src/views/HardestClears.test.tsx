import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library'
import { afterEach, describe, expect, onTestFinished, test, vi } from 'vitest'
import type { BestClear } from '../ipc/bindings/BestClear'
import type { ClearSetup } from '../ipc/bindings/ClearSetup'
import type { HardestClears as Lists } from '../ipc/bindings/HardestClears'
import type { Plan } from '../ipc/bindings/Plan'
import type { Player } from '../ipc/bindings/Player'
import { CLEAR_SECTIONS } from '../lib/presets'
import type { Row } from '../lib/pve'
import { HardestClears } from './HardestClears'

const invoke = vi.fn()
vi.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => invoke(...args),
	convertFileSrc: (path: string, scheme: string) =>
		`${scheme}://${encodeURIComponent(path)}`,
}))
vi.mock('@tauri-apps/api/event', () => ({
	listen: vi.fn(async () => () => {}),
}))

afterEach(() => {
	cleanup()
	invoke.mockReset()
})

const RECENT_GAME = 'e0b78b6ae2f7c5e070e5fb79809e7971'
const OLD_GAME = '945ea26949d66259ed19198bebbf2954'
const MINE = '4f8f00670a39515470bad6acb1cda4fa'

const LISTS: Lists = {
	mode: 'Raptors',
	lists: [
		{
			key: 'recent',
			clears: [
				{
					rank: 1,
					gameId: RECENT_GAME,
					challenge: 33.132988,
					playedAt: '2026-08-24T03:17:52Z',
					teamSize: 1,
					map: 'Mithril Mountain',
					confidenceLevel: 'high',
					winners: ['LucyGoesAir'],
					setup: null,
				},
			],
		},
		{
			key: '2024',
			clears: [
				{
					rank: 1,
					gameId: OLD_GAME,
					challenge: 33.82,
					playedAt: '2024-04-15T10:00:00Z',
					teamSize: 3,
					map: 'Ancient Bastion Remake',
					confidenceLevel: 'high',
					winners: ['A', 'tetrisface', 'C'],
					setup: null,
				},
			],
		},
	],
	// A service from before families: the mode's own lists only.
	families: [],
}

const SMART_GAME = '5ac20d6a7d9db350c5752e9c35cde7ff'
const BARB_GAME = '5dc0cf697b77bba8cd80e7f92ad96090'

/** The skirmish answer of a service with families: BARb and SMRTBARb busy, Apex rarer. */
const SKIRMISH: Lists = {
	mode: 'Barbarian',
	lists: [],
	families: [
		{
			family: 'BARb',
			placement: 'tab',
			progress: null,
			lists: [
				{
					key: 'recent',
					clears: [
						{
							rank: 1,
							gameId: BARB_GAME,
							challenge: 32.807,
							playedAt: '2026-10-31T16:48:44Z',
							teamSize: 1,
							map: 'The Tartar Steppe',
							confidenceLevel: 'low',
							winners: ['Go_Ten'],
							setup: null,
						},
					],
				},
			],
		},
		{
			family: 'SMRTBARb',
			placement: 'tab',
			progress: null,
			lists: [
				{
					key: 'recent',
					clears: [
						{
							rank: 1,
							gameId: SMART_GAME,
							challenge: 27.73,
							playedAt: '2026-11-03T07:04:44Z',
							teamSize: 8,
							map: 'All That Glitters',
							confidenceLevel: 'high',
							winners: ['Someone'],
							setup: null,
						},
					],
				},
			],
		},
		{
			family: 'Apex',
			placement: 'others',
			progress: {
				family: 'Apex',
				stage: 'collecting',
				placement: 'others',
				recentGames: 767,
				games: 760,
				needed: 1498,
				expectedDay: '2027-01-17',
				asOf: '2026-12-05',
			},
			lists: [],
		},
	],
}

const LOADED: Plan = {
	lines: [],
	startBoxes: [],
	startBoxesUnsent: false,
	alreadySet: 0,
	bots: 1,
	botsRemoved: 0,
	botOptionsUnsent: false,
}

function answering(lists: Lists | null | Error, skirmish?: Lists) {
	invoke.mockImplementation(
		async (command: string, args?: { mode?: string }) => {
			if (command.endsWith('remote_replay_apply')) return LOADED
			if (command !== 'pve_hardest_clears') return undefined
			if (skirmish && args?.mode === 'Barbarian') return skirmish
			if (lists instanceof Error) throw lists
			return lists
		},
	)
}

/** The Load menu's choices, drawn over the page rather than in the list. */
const choices = () =>
	[...document.querySelectorAll('.load-menu button')] as HTMLButtonElement[]

function mine(): Row {
	const best: BestClear = {
		gameId: MINE,
		challenge: 32.739594,
		playedAt: '2024-10-05T00:58:55Z',
		teamSize: 4,
		map: 'To Kill The Middle',
		confidenceLevel: 'high',
		aiFamily: null,
	}
	return {
		name: 'tetrisface',
		player: {
			accomplishments: { challenges: { bestClears: [best] } },
		} as unknown as Player,
	}
}

function open(rows: Row[] = []) {
	return render(() => (
		<HardestClears mode='Raptors' rows={rows} me='tetrisface' />
	))
}

function click(container: HTMLElement, label: string, nth = 0) {
	const found = [...container.querySelectorAll('button')].filter(
		(button) =>
			button.textContent?.trim() === label ||
			button.getAttribute('aria-label') === label,
	)
	if (!found[nth]) throw new Error(`no ${label} button`)
	fireEvent.click(found[nth])
}

/** Who won the first clear on show: its main line, over the map. */
const winners = (container: HTMLElement) =>
	container.querySelector('tbody tr .pve-game .pve-winners')?.textContent

describe('hardest clears', () => {
	test('asks for the lobby’s opponent and, with no 30-day list, shows the last 365 days, its players heading each clear', async () => {
		answering(LISTS)
		const { container } = open()

		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
		expect(invoke).toHaveBeenCalledWith('pve_hardest_clears', {
			mode: 'Raptors',
		})
		expect(container.textContent).toContain('33.1')
		expect(container.textContent).toContain('2026-08-24')
		expect(container.textContent).not.toContain('Ancient Bastion Remake')
		expect(winners(container)).toBe('LucyGoesAir')
		const game = container.querySelector('tbody .pve-game')
		expect([...(game?.children ?? [])].map((line) => line.className)).toEqual([
			'pve-winners',
			'pve-map',
		])
		expect(container.querySelector('tbody [title^="Won by"]')).toBeNull()
		expect(container.querySelectorAll('tbody tr')).toHaveLength(1)
		// The map's picture between the challenge and who won it.
		const cells = [...container.querySelectorAll('tbody tr > td')]
		expect(cells.map((cell) => cell.className)).toEqual([
			'pve-place',
			'num pve-challenge',
			'pve-thumb',
			'pve-game',
			'num',
			'pve-played',
			'pve-actions',
		])
		expect(cells[2]?.querySelector('img')?.getAttribute('src')).toContain(
			'Mithril%20Mountain',
		)
		expect(
			container.querySelector('tbody .pve-rank')?.getAttribute('data-medal'),
		).toBe('1')
	})

	test('a year is its own list, and a game the viewer won is marked', async () => {
		answering(LISTS)
		const { container } = open()
		await waitFor(() =>
			expect(container.textContent).toContain('Last 365 days'),
		)

		click(container, '2024')

		await waitFor(() =>
			expect(container.textContent).toContain('Ancient Bastion Remake'),
		)
		const row = container.querySelector('tbody tr')
		expect(row?.classList.contains('own')).toBe(true)
		expect(winners(container)).toBe('A · tetrisface · C')
		expect(row?.querySelector('.pve-winners .me')?.textContent).toBe(
			'tetrisface',
		)
	})

	test('Watch fetches and plays the replay by its id; the link opens its page', async () => {
		answering(LISTS)
		const { container } = open()
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)

		click(container, 'Watch')
		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('play_remote_replay', {
				gameId: RECENT_GAME,
			}),
		)
		click(container, 'Open the replay page')
		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('open_url', {
				url: `https://www.beyondallreason.info/replays?gameId=${RECENT_GAME}`,
			}),
		)
	})

	test('resting on a clear shows what it was played with, in the game’s own words', async () => {
		const setup: ClearSetup = {
			enemyAiCount: 1,
			aiBonusPercent: null,
			customTweaks: true,
			settings: [
				{
					key: 'startenergy',
					value: '10000',
					defaultNow: '1000',
					defaultThen: '1000',
				},
			],
			tweaks: [
				{ slot: 'tweakunits3', name: 'Boss no repair/assist/ca', bytes: 324 },
				{ slot: 'tweakdefs5', name: null, bytes: 15047 },
				// `0`, as SPADS clears a slot.
				{ slot: 'tweakunits4', name: null, bytes: 2 },
			],
		}
		const first = LISTS.lists[0]!
		answering({
			...LISTS,
			lists: [{ ...first, clears: [{ ...first.clears[0]!, setup }] }],
		})
		const answered = invoke.getMockImplementation()
		invoke.mockImplementation(async (command: string, args?: unknown) =>
			command === 'game_modoptions'
				? {
						version: null,
						installed: true,
						options: [
							{ key: 'startenergy', name: 'Starting energy', type: 'number' },
						],
					}
				: answered?.(command, args),
		)
		const { container } = render(() => (
			<HardestClears mode='Raptors' rows={[]} me={null} game='BAR test-1' />
		))
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
		const card = () => document.querySelector('.clear-setup')

		fireEvent.mouseEnter(container.querySelector('tbody tr')!)

		await waitFor(() =>
			expect(card()?.textContent).toContain('Starting energy'),
		)
		// Against Raptors the AIs are not counted.
		expect(card()?.querySelector('.occupants-head')?.textContent).toBe(
			'2 tweaks',
		)
		// Default heads its column once, over the bare values.
		const lines = card()?.querySelector('.clear-setup-lines')
		expect(lines?.querySelector('.occupants-head')?.textContent).toBe('Default')
		// Then every tweak in the same columns: the slot, the tweak, the slot's
		// default. One without a name still counts; a cleared slot is its
		// default, and is left out.
		expect(lines?.textContent).toBe(
			'DefaultStarting energy100001000' +
				'TweaksDefault' +
				'tweakunits3Boss no repair/assist/ca 0.3 KB""' +
				'tweakdefs5unnamed 14.7 KB""',
		)
		fireEvent.mouseLeave(container.querySelector('table')!)
		expect(card()).toBeNull()

		// The tab picked, not the lobby's opponent: against the skirmish AIs
		// they are counted.
		click(container, 'Barbarian')
		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('pve_hardest_clears', {
				mode: 'Barbarian',
			}),
		)
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
		fireEvent.mouseEnter(container.querySelector('tbody tr')!)
		await waitFor(() =>
			expect(card()?.querySelector('.occupants-head')?.textContent).toBe(
				'1 AI · 2 tweaks',
			),
		)
	})

	test('Load offers a BAR lobby, a skirmish and a preset; outside a BAR lobby that one says why', async () => {
		answering(LISTS)
		const { container } = open()
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)

		click(container, 'Load')

		expect(choices().map((choice) => choice.textContent)).toEqual([
			'to BAR lobby',
			'to skirmish lobby',
			'to preset',
		])
		expect(choices()[0]?.disabled).toBe(true)
		expect(choices()[0]?.title).toContain('not in a BAR lobby')
	})

	test('to skirmish lobby opens one, loads the game into it and goes there', async () => {
		answering(LISTS)
		const { container } = open()
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
		click(container, 'Load')

		choices()[1]?.click()

		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('skirmish_remote_replay_apply', {
				gameId: RECENT_GAME,
				sections: CLEAR_SECTIONS,
			}),
		)
		expect(invoke).toHaveBeenCalledWith('skirmish_open', {
			game: null,
			map: null,
			engine: null,
		})
		await waitFor(() => expect(location.hash).toBe('#/skirmish'))
		expect(choices()).toHaveLength(0)
	})

	test('to preset asks for a name and keeps the game under it', async () => {
		answering(LISTS)
		const { container } = open()
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
		click(container, 'Load')

		choices()[2]?.click()

		const name = container.querySelector('form input') as HTMLInputElement
		expect(name.value).toBe('Mithril Mountain 2026-08-24')
		fireEvent.submit(name.closest('form')!)
		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('remote_replay_save_preset', {
				gameId: RECENT_GAME,
				name: 'Mithril Mountain 2026-08-24',
			}),
		)
	})

	test('This lobby, ahead of the periods, lists what the lobby won, each a Watch away', async () => {
		answering(LISTS)
		const { container } = open([mine()])
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
		const periods = container.querySelector('[aria-label="Which list"]')
		expect(periods?.querySelector('button')?.textContent).toBe('This lobby')

		click(container, 'This lobby')

		expect(container.textContent).toContain('To Kill The Middle')
		expect(container.textContent).toContain('32.7')
		expect(winners(container)).toBe('tetrisface')
		click(container, 'Watch', 0)
		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('play_remote_replay', {
				gameId: MINE,
			}),
		)
	})

	test('another opponent is asked for, and This lobby stays the lobby’s own', async () => {
		answering(LISTS)
		const { container } = open([mine()])
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
		click(container, 'This lobby')

		click(container, 'Scavengers')

		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('pve_hardest_clears', {
				mode: 'Scavengers',
			}),
		)
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
		const lobby = [...container.querySelectorAll('button')].find(
			(button) => button.textContent === 'This lobby',
		)
		expect(lobby?.disabled).toBe(true)
		expect(lobby?.title).toContain('Raptors')
	})

	test('a service without the lists says so rather than showing nothing', async () => {
		answering(new Error('pve stats answered 404'))
		const { container } = open()

		await waitFor(() =>
			expect(container.textContent).toContain(
				'The hardest clears are unavailable right now.',
			),
		)
	})

	test('a failed list can be asked for again', async () => {
		let failing = true
		invoke.mockImplementation(async (command: string) => {
			if (command !== 'pve_hardest_clears') return null
			if (failing) throw new Error('pve stats is busy')
			return LISTS
		})
		const { container } = open()
		await waitFor(() => expect(container.textContent).toContain('Try again'))

		failing = false
		click(container, 'Try again')

		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
		expect(container.textContent).not.toContain('unavailable right now')
	})

	test('the last 30 days sit before the 365 days and are the list shown first', async () => {
		const month = {
			key: '30 days',
			clears: [
				{
					rank: 1,
					gameId: OLD_GAME,
					challenge: 31.5,
					playedAt: '2026-12-01T10:00:00Z',
					teamSize: 6,
					map: 'Supreme Isthmus',
					confidenceLevel: 'medium',
					winners: ['Someone'],
					setup: null,
				},
			],
		}
		answering({ ...LISTS, lists: [month, ...LISTS.lists] })
		const { container } = open()
		await waitFor(() =>
			expect(container.textContent).toContain('Supreme Isthmus'),
		)

		const periods = [
			...container.querySelectorAll('[aria-label="Which list"] button'),
		]
		expect(periods.map((button) => button.textContent)).toEqual([
			'This lobby',
			'Last 30 days',
			'Last 365 days',
			'2024',
		])
		expect(
			periods.find((button) => button.getAttribute('aria-pressed') === 'true')
				?.textContent,
		).toBe('Last 30 days')
		click(container, 'Last 365 days')
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)
	})

	test('the years past the row’s room fold, newest kept, into one Earlier menu', async () => {
		// No layout here: each list button is 100 px, the menu 50 and the row
		// 370, which leaves room for one year beside the menu.
		const width = vi
			.spyOn(HTMLElement.prototype, 'offsetWidth', 'get')
			.mockImplementation(function (this: HTMLElement) {
				if (this.matches('.choice'))
					return 100 * this.querySelectorAll('button').length
				if (this.matches('button')) return 100
				return this.matches('select') ? 50 : 0
			})
		const room = vi
			.spyOn(HTMLElement.prototype, 'clientWidth', 'get')
			.mockImplementation(function (this: HTMLElement) {
				return this.matches('.pve-hardest-head') ? 370 : 0
			})
		onTestFinished(() => {
			width.mockRestore()
			room.mockRestore()
		})
		const [recent, old] = LISTS.lists
		const year = (key: string) => ({ ...old!, key })
		answering({ ...LISTS, lists: [recent!, year('2026'), year('2025'), old!] })
		const { container } = open()
		await waitFor(() =>
			expect(container.textContent).toContain('Mithril Mountain'),
		)

		expect(
			[...container.querySelectorAll('[aria-label="Which list"] button')].map(
				(button) => button.textContent,
			),
		).toEqual(['This lobby', 'Last 365 days', '2026'])
		const earlier = container.querySelector<HTMLSelectElement>(
			'select[aria-label="Earlier years"]',
		)!
		expect([...earlier.options].map((option) => option.text)).toEqual([
			'Earlier',
			'2025',
			'2024',
		])
		expect(earlier.classList.contains('on')).toBe(false)

		fireEvent.change(earlier, { target: { value: '2024' } })

		await waitFor(() =>
			expect(container.textContent).toContain('Ancient Bastion Remake'),
		)
		expect(earlier.classList.contains('on')).toBe(true)
	})

	test('a mode with no lists yet says that', async () => {
		answering({ mode: 'Raptors', lists: [], families: [] })
		const { container } = open()

		await waitFor(() =>
			expect(container.textContent).toContain(
				'No hardest clears for this opponent yet.',
			),
		)
	})
})

describe('one AI at a time', () => {
	const tabs = (container: HTMLElement) =>
		[...container.querySelectorAll('[aria-label="Which opponent"] button')].map(
			(button) => button.textContent,
		)
	test('every AI has a tab of its own, the rarer ones last', async () => {
		answering(LISTS, SKIRMISH)
		const { container } = open()
		await waitFor(() =>
			expect(tabs(container)).toEqual([
				'Raptors',
				'Scavengers',
				'Barbarian',
				'SMRTBARb',
				'Apex',
			]),
		)

		click(container, 'SMRTBARb')

		await waitFor(() =>
			expect(container.textContent).toContain('All That Glitters'),
		)
		expect(container.textContent).not.toContain('The Tartar Steppe')
	})

	test('the AIs past the row’s room are under Others, the rarer last', async () => {
		// No layout here: each tab is 100 px, the menu 50 and the row 570,
		// which leaves room for five tabs beside the menu.
		const width = vi
			.spyOn(HTMLElement.prototype, 'offsetWidth', 'get')
			.mockImplementation(function (this: HTMLElement) {
				if (this.matches('.choice'))
					return 100 * this.querySelectorAll('button').length
				if (this.matches('button')) return 100
				return this.matches('select') ? 50 : 0
			})
		const room = vi
			.spyOn(HTMLElement.prototype, 'clientWidth', 'get')
			.mockImplementation(function (this: HTMLElement) {
				return this.matches('.pve-hardest-head') ? 570 : 0
			})
		onTestFinished(() => {
			width.mockRestore()
			room.mockRestore()
		})
		const busy = ['AI0', 'AI1'].map((family) => ({
			family,
			placement: 'tab',
			progress: null,
			lists: [],
		}))
		answering(LISTS, {
			...SKIRMISH,
			families: [...SKIRMISH.families, ...busy],
		})
		const { container } = open()
		await waitFor(() =>
			expect(tabs(container)).toEqual([
				'Raptors',
				'Scavengers',
				'Barbarian',
				'SMRTBARb',
				'AI0',
			]),
		)
		const menu = container.querySelector<HTMLSelectElement>(
			'select[aria-label="Other opponents"]',
		)!
		expect([...menu.options].map((option) => option.text)).toEqual([
			'Others',
			'AI1',
			'Apex',
		])
		expect(menu.classList.contains('on')).toBe(false)

		fireEvent.change(menu, { target: { value: 'Barbarian/Apex' } })

		await waitFor(() =>
			expect(container.textContent).toContain('No win chance for Apex yet'),
		)
		expect(menu.classList.contains('on')).toBe(true)
	})

	test('an AI with no win chance yet says how far it is from one', async () => {
		answering(LISTS, SKIRMISH)
		const { container } = open()
		await waitFor(() => expect(tabs(container)).toContain('Apex'))

		click(container, 'Apex')

		await waitFor(() =>
			expect(container.textContent).toContain(
				'No win chance for Apex yet: 760 of the 1,498 games it needs (50%), about January 2027 at the current pace.',
			),
		)
		const line = [...container.querySelectorAll('p.pve-line')].find((p) =>
			p.textContent?.startsWith('No win chance for Apex'),
		)
		expect(line?.getAttribute('title')).toContain('a test, not a number')
	})

	test('a lobby against SMRTBARb opens on its tab', async () => {
		answering(LISTS, SKIRMISH)
		const { container } = render(() => (
			<HardestClears mode='Barbarian' family='SMRTBARb' rows={[]} me={null} />
		))

		await waitFor(() =>
			expect(container.textContent).toContain('All That Glitters'),
		)
	})

	test('a challenge that rests on fewer games says so; a solid one says nothing', async () => {
		answering(LISTS, SKIRMISH)
		const { container } = render(() => (
			<HardestClears mode='Barbarian' rows={[]} me={null} />
		))
		await waitFor(() =>
			expect(container.textContent).toContain('The Tartar Steppe'),
		)

		const mark = container.querySelector('tbody .pve-tier')
		expect(mark?.textContent).toBe('low')
		expect(mark?.getAttribute('title')).toMatch(/^Low confidence/)
		click(container, 'SMRTBARb')
		await waitFor(() =>
			expect(container.textContent).toContain('All That Glitters'),
		)
		expect(container.querySelector('tbody .pve-tier')).toBeNull()
	})
})
