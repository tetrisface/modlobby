import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library'
import { afterEach, describe, expect, test, vi } from 'vitest'
import type { BestClear } from '../ipc/bindings/BestClear'
import type { HardestClears as Lists } from '../ipc/bindings/HardestClears'
import type { Player } from '../ipc/bindings/Player'
import type { Row } from '../lib/pve'
import { HardestClears } from './HardestClears'

const invoke = vi.fn()
vi.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => invoke(...args),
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

function answering(lists: Lists | null | Error) {
	invoke.mockImplementation(async (command: string) => {
		if (command !== 'pve_hardest_clears') return undefined
		if (lists instanceof Error) throw lists
		return lists
	})
}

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

describe('hardest clears', () => {
	test('asks for the room’s mode and shows the last 365 days first', async () => {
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
		const row = container.querySelector('tbody tr')
		expect(row?.getAttribute('title')).toBe('Won by LucyGoesAir')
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
		expect(row?.getAttribute('title')).toBe('Won by A, tetrisface and C')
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

	test('the room’s own best clears come first, each a Watch away', async () => {
		answering(LISTS)
		const { container } = open([mine()])
		await waitFor(() =>
			expect(container.textContent).toContain('This room’s hardest clears'),
		)

		expect(container.textContent).toContain('To Kill The Middle')
		expect(container.textContent).toContain('32.7')
		click(container, 'Watch', 0)
		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('play_remote_replay', {
				gameId: MINE,
			}),
		)
	})

	test('a service without the lists says so rather than showing nothing', async () => {
		answering(new Error('pve stats answered 404'))
		const { container } = open()

		await waitFor(() =>
			expect(container.textContent).toContain(
				'The hardest clears are unavailable right now.',
			),
		)
		expect(container.textContent).not.toContain('This room’s')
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
