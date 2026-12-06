import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library'
import { afterEach, describe, expect, test, vi } from 'vitest'
import type { BestClear } from '../ipc/bindings/BestClear'
import type { HardestClears as Lists } from '../ipc/bindings/HardestClears'
import type { Plan } from '../ipc/bindings/Plan'
import type { Player } from '../ipc/bindings/Player'
import { GAME_SECTIONS } from '../lib/presets'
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
					winners: ['LucyGoesAir'],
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
					winners: ['A', 'tetrisface', 'C'],
				},
			],
		},
	],
}

const LOADED: Plan = {
	lines: [],
	startBoxes: [],
	startBoxesUnsent: false,
	alreadySet: 0,
	bots: 1,
	botOptionsUnsent: false,
}

function answering(lists: Lists | null | Error) {
	invoke.mockImplementation(async (command: string) => {
		if (command.endsWith('remote_replay_apply')) return LOADED
		if (command !== 'pve_hardest_clears') return undefined
		if (lists instanceof Error) throw lists
		return lists
	})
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
	test('asks for the lobby’s opponent and shows the last 365 days first, its players heading each clear', async () => {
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
				sections: GAME_SECTIONS,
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

	test('a mode with no lists yet says that', async () => {
		answering({ mode: 'Raptors', lists: [] })
		const { container } = open()

		await waitFor(() =>
			expect(container.textContent).toContain(
				'No hardest clears for this mode yet.',
			),
		)
	})
})
