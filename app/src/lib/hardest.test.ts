import { describe, expect, test } from 'vitest'
import type { BestClear } from '../ipc/bindings/BestClear'
import type { ClearSetup } from '../ipc/bindings/ClearSetup'
import type { FamilyClears } from '../ipc/bindings/FamilyClears'
import type { ModOption } from '../ipc/bindings/ModOption'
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
	setupLines,
	setupSummary,
	tierHelp,
	tierMark,
	tweakLines,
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
			lobbyClears(rows, 'Barbarian', 'BARb').map((held) => [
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

describe('the family a lobby row names', () => {
	const SMRT_GAME = '4d1c0b2a9e8f7d6c5b4a39281706f5e4'
	// As the service sends them: the BARb game unnamed, the SMRTBARb one named.
	const rows = [
		row('tetrisface', [
			clear(GAME, 20),
			{ ...clear(SMRT_GAME, 19), aiFamily: 'SMRTBARb' },
		]),
	]
	const named = (mode: string, family: string) =>
		Object.fromEntries(
			lobbyClears(rows, mode, family).map((held) => [
				held.gameId,
				held.aiFamily,
			]),
		)

	test('a SMRTBARb lobby names the BARb games among its players’ clears', () => {
		// The service leaves BARb, the mode's own, unnamed (2026-12-10: a BARb
		// clear read as SMRTBARb under the SMRTBARb tab).
		expect(named('Barbarian', 'SMRTBARb')).toEqual({
			[GAME]: 'BARb',
			[SMRT_GAME]: null,
		})
	})

	test('a BARb lobby names the other families and not its own', () => {
		expect(named('Barbarian', 'BARb')).toEqual({
			[GAME]: null,
			[SMRT_GAME]: 'SMRTBARb',
		})
	})

	test('a scenario lobby names nothing: its clears are all its own', () => {
		expect(
			lobbyClears(
				[row('tetrisface', [clear(GAME, 20)])],
				'Raptors',
				'RaptorsAI',
			).map((held) => held.aiFamily),
		).toEqual([null])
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
	const family = (
		name: string,
		placement: string,
		lists: FamilyClears['lists'] = [],
	): FamilyClears => ({
		family: name,
		placement,
		progress: null,
		lists,
	})
	const listed = [{ key: 'recent', clears: [] }]

	test('the modes first, then the skirmish AIs with lists, each group busy before rarer', () => {
		const held = opponents([
			family('BARb', 'tab', listed),
			family('Apex', 'others'),
			family('SMRTBARb', 'tab', listed),
			family('ReaperAI', 'others', listed),
			family('Devil(Bot)', 'others'),
		])

		expect(held.map((opponent) => opponent.key)).toEqual([
			'Raptors',
			'Scavengers',
			'Barbarian',
			'Barbarian/SMRTBARb',
			'Barbarian/ReaperAI',
			'Barbarian/Apex',
			'Barbarian/Devil(Bot)',
		])
		expect(opponents([])).toHaveLength(3)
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

describe('a clear’s setup', () => {
	const catalogue: ModOption[] = [
		{ key: 'startenergy', name: 'Starting energy', type: 'number', def: 1000 },
		{
			key: 'experimentallegionfaction',
			name: 'Legion',
			type: 'bool',
			def: true,
		},
		{ key: 'map_waterlevel', name: 'Water level', type: 'number', def: 0 },
	]
	const setting = (
		key: string,
		value: string,
		defaultNow: string,
		defaultThen: string,
	) => ({ key, value, defaultNow, defaultThen })
	const setup = (settings: ClearSetup['settings']): ClearSetup => ({
		enemyAiCount: 16,
		aiBonusPercent: 70,
		customTweaks: true,
		settings,
		tweaks: [],
	})

	test('each setting says how it stands to the defaults, by its name', () => {
		const lines = setupLines(
			setup([
				setting('startenergy', '10000', '1000', '1000'),
				setting('experimentallegionfaction', '0', '0', '1'),
				setting('map_waterlevel', '-255', '0', '-255'),
				setting('retired_option', '3', '1', '1'),
			]),
			catalogue,
		)
		// What a load has to set first, then what is BAR's default by now.
		expect(lines.map((line) => [line.name, line.value, line.note])).toEqual([
			// An option this game no longer has keeps its key and its text.
			['retired_option', '3', '1'],
			// Chosen by the players, and still what a lobby must set.
			['Starting energy', '10000', '1000'],
			// The default when it was played: nobody chose it.
			['Water level', '-255', '0 (was -255)'],
			// Chosen then, and the default since: a load changes nothing.
			['Legion', 'off', 'off (was on)'],
		])
	})

	test('a number is the same number however it is written', () => {
		const [line] = setupLines(
			setup([setting('startenergy', '1000.0', '1000', '1000.0')]),
			catalogue,
		)
		expect([line?.set, line?.note]).toEqual([false, '1000'])
	})

	test('a tweak takes a setting’s columns, and a cleared slot is left out', () => {
		const tweaks: ClearSetup['tweaks'] = [
			{ slot: 'tweakunits3', name: 'Boss no repair', bytes: 324 },
			{ slot: 'tweakdefs5', name: null, bytes: 15047 },
			// `0`, as SPADS clears a slot: the same as the empty default.
			{ slot: 'tweakunits4', name: null, bytes: 2 },
		]
		const slots: ModOption[] = [
			{ key: 'tweakunits3', name: 'Tweak Units 3', type: 'string', def: '' },
		]
		const lines = tweakLines({ ...setup([]), tweaks }, slots)
		expect(
			lines.map((line) => [line.name, line.tweak, line.size, line.note]),
		).toEqual([
			['Tweak Units 3', 'Boss no repair', '0.3 KB', '""'],
			// A slot the game's table does not have keeps its key.
			['tweakdefs5', null, '14.7 KB', '""'],
		])
		expect(setupSummary({ ...setup([]), tweaks }, 'Barbarian')).toBe(
			'16 AIs · 70% bonus · 2 tweaks',
		)
		// Only cleared slots: no tweaks ran, which is not "custom tweaks".
		expect(
			setupSummary({ ...setup([]), tweaks: tweaks.slice(2) }, 'Barbarian'),
		).toBe('16 AIs · 70% bonus')
	})

	test('the opponent goes first, then how many tweaks it ran', () => {
		const tweak = { slot: 'tweakdefs', name: null, bytes: 10 }
		const tweaked = {
			...setup([]),
			tweaks: [tweak, { ...tweak, slot: 'tweakdefs1' }],
		}
		expect(setupSummary(tweaked, 'Barbarian')).toBe(
			'16 AIs · 70% bonus · 2 tweaks',
		)
		// Raptors and Scavengers play as one side, however many AIs hold it.
		expect(setupSummary({ ...tweaked, aiBonusPercent: null }, 'Raptors')).toBe(
			'2 tweaks',
		)
		// A service from before tweaks were listed only says there were some.
		expect(setupSummary(setup([]), 'Barbarian')).toBe(
			'16 AIs · 70% bonus · custom tweaks',
		)
		expect(
			setupSummary(
				{
					enemyAiCount: 1,
					aiBonusPercent: null,
					customTweaks: false,
					settings: [],
					tweaks: [],
				},
				'Barbarian',
			),
		).toBe('1 AI')
	})
})
