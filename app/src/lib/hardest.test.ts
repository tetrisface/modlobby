import { describe, expect, test } from 'vitest'
import type { BestClear } from '../ipc/bindings/BestClear'
import type { FamilyClears } from '../ipc/bindings/FamilyClears'
import type { Player } from '../ipc/bindings/Player'
import {
	LOBBY,
	isReplayId,
	listHelp,
	listLabel,
	lobbyClears,
	opponentKey,
	opponents,
	playedOn,
	remoteWatchStep,
	replayPage,
	tierHelp,
	tierMark,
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
		confidenceLevel: 'high',
		aiFamily: null,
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
		expect(listLabel('30 days')).toBe('Last 30 days')
		expect(listHelp('30 days')).toContain(
			'30 days up to the newest recorded game',
		)
		expect(listLabel('2024')).toBe('2024')
		expect(listLabel(LOBBY)).toBe('This lobby')
		expect(listHelp('2024')).toContain('ranked against 2024 only')
	})
})

describe('what a row says', () => {
	test('the day played, as the service dated it', () => {
		expect(playedOn('2026-08-24T03:17:52Z')).toBe('2026-08-24')
		expect(playedOn('soon')).toBe('')
	})
})

describe('the lobby’s own list', () => {
	test('each game the lobby won once, hardest first, with who here won it', () => {
		const SHARED = '871d9c66d6b61cc6e66f708d70e7b7f0'
		const THIRD = 'ca471967d2efdb45634ae5b541b189b7'
		const rows = [
			row('tetrisface', [clear(GAME, 32.7), clear(SHARED, 32.6)]),
			row('newcomer', []),
			{ name: 'unasked', player: null },
			row('other', [
				clear('not-a-replay', 33.9),
				clear(SHARED, 32.6),
				clear(THIRD, 30),
			]),
		]

		expect(
			lobbyClears(rows).map((held) => [
				held.rank,
				held.gameId,
				held.challenge,
				held.winners,
			]),
		).toEqual([
			[1, GAME, 32.7, ['tetrisface']],
			[2, SHARED, 32.6, ['tetrisface', 'other']],
			[3, THIRD, 30, ['other']],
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

describe('opponents', () => {
	const family = (name: string, placement: string): FamilyClears => ({
		family: name,
		placement,
		progress: null,
		lists: [],
	})

	test('the modes first, then each busy skirmish AI, the rarer ones under Others', () => {
		const held = opponents([
			family('BARb', 'tab'),
			family('SMRTBARb', 'tab'),
			family('Apex', 'others'),
			family('Devil(Bot)', 'others'),
		])

		expect(held.tabs.map((opponent) => opponent.key)).toEqual([
			'Raptors',
			'Scavengers',
			'Barbarian',
			'Barbarian/SMRTBARb',
		])
		expect(held.others.map((opponent) => opponent.label)).toEqual([
			'Apex',
			'Devil(Bot)',
		])
		expect(opponents([]).tabs).toHaveLength(3)
		expect(opponents([]).others).toEqual([])
	})

	test('a mode’s own AI is the mode itself', () => {
		expect(opponentKey('Barbarian', 'BARb')).toBe('Barbarian')
		expect(opponentKey('Barbarian', null)).toBe('Barbarian')
		expect(opponentKey('Barbarian', 'SMRTBARb')).toBe('Barbarian/SMRTBARb')
		expect(opponentKey('Raptors', 'RaptorsAI')).toBe('Raptors')
	})
})

describe('confidence on a list', () => {
	test('only a challenge on fewer games carries a word', () => {
		expect(tierMark('high')).toBeNull()
		expect(tierMark(null)).toBeNull()
		expect(tierMark('medium')).toBe('medium')
		expect(tierMark('low')).toBe('low')
		expect(tierHelp('low')).toMatch(/^Low confidence/)
		expect(tierHelp('medium')).toMatch(/^Medium confidence/)
	})
})
