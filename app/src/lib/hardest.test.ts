import { describe, expect, test } from 'vitest'
import type { BestClear } from '../ipc/bindings/BestClear'
import type { Player } from '../ipc/bindings/Player'
import {
	isReplayId,
	listHelp,
	listLabel,
	playedOn,
	remoteWatchStep,
	replayPage,
	roomBest,
	winnersText,
} from './hardest'
import type { Row } from './pve'

const GAME = 'e0b78b6ae2f7c5e070e5fb79809e7971'
const idle = { state: 'idle' } as const

function clear(gameId: string, challenge: number): BestClear {
	return {
		gameId,
		challenge,
		playedAt: '2024-10-05T00:58:55Z',
		teamSize: 4,
		map: 'To Kill The Middle',
	}
}

function row(name: string, bestClears: BestClear[]): Row {
	return {
		name,
		player: {
			accomplishments: { challenges: { bestClears } },
		} as unknown as Player,
	}
}

describe('replay ids and pages', () => {
	test('only a replay id gets a page', () => {
		expect(isReplayId(GAME)).toBe(true)
		expect(replayPage(GAME)).toBe(
			`https://www.beyondallreason.info/replays?gameId=${GAME}`,
		)
		for (const wrong of [
			'',
			GAME.toUpperCase(),
			`${GAME}&x=1`,
			'javascript:alert(1)',
		]) {
			expect(replayPage(wrong)).toBeNull()
		}
	})
})

describe('list names', () => {
	test('the recent list is named for its window and a year for itself', () => {
		expect(listLabel('recent')).toBe('Last 365 days')
		expect(listLabel('2024')).toBe('2024')
		expect(listHelp('2024')).toContain('ranked against 2024 only')
	})
})

describe('what a row says', () => {
	test('the day played, as the service dated it', () => {
		expect(playedOn('2026-08-24T03:17:52Z')).toBe('2026-08-24')
		expect(playedOn('soon')).toBe('')
	})

	test('winners read as a sentence', () => {
		expect(winnersText([])).toBe('')
		expect(winnersText(['A'])).toBe('Won by A')
		expect(winnersText(['A', 'B'])).toBe('Won by A and B')
		expect(winnersText(['A', 'B', 'C'])).toBe('Won by A, B and C')
	})
})

describe('the room’s own best', () => {
	test('each person’s clears in the room’s order, their name on the first only', () => {
		const rows = [
			row('tetrisface', [
				clear(GAME, 32.7),
				clear('871d9c66d6b61cc6e66f708d70e7b7f0', 32.6),
			]),
			row('newcomer', []),
			{ name: 'unasked', player: null },
			row('other', [
				clear('not-a-replay', 33.9),
				clear('ca471967d2efdb45634ae5b541b189b7', 30),
			]),
		]

		expect(
			roomBest(rows).map((held) => [
				held.name,
				held.first,
				held.clear.challenge,
			]),
		).toEqual([
			['tetrisface', true, 32.7],
			['tetrisface', false, 32.6],
			['other', true, 30],
		])
	})
})

describe('a Watch of somebody else’s replay', () => {
	test('fetches the replay first, then goes the way of any Watch', () => {
		expect(remoteWatchStep(null, idle)).toMatchObject({
			label: 'Replay',
			fraction: null,
		})
		expect(
			remoteWatchStep({ phase: 'downloading', got: 21e6, total: 48e6 }, idle),
		).toMatchObject({ label: 'Engine 44%' })
		expect(
			remoteWatchStep({ phase: 'done', version: '2026.07.04' }, idle),
		).toMatchObject({
			label: 'Starting',
		})
	})
})
