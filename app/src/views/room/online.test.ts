import { beforeEach, describe, expect, test, vi } from 'vitest'

vi.mock('../../ipc/client', () => ({
	api: { sayBattle: vi.fn(() => Promise.resolve()) },
}))
vi.mock('../../store/lobby', () => ({
	anyConnected: () => true,
	lobby: {},
	roomServer: () => undefined,
	roomSession: () => undefined,
	sessions: () => [],
	myRoom: () => ({
		bots: [
			{ name: 'BARb', options: { profile: 'easy', cheating: '1' } },
			{ name: 'BARb2', options: {} },
		],
	}),
}))
vi.mock('../../store/build', () => ({ playsOnline: () => true }))
vi.mock('../../store/resume', () => ({ rejoining: () => null }))
vi.mock('../../store/running', () => ({ running: () => ({}) }))

import { api } from '../../ipc/client'
import { onlineRoom } from './online'

const said = vi.mocked(api.sayBattle)

describe('telling an AI its options on a hosted room', () => {
	beforeEach(() => said.mockClear())

	test('sends the whole set, since the host keeps nothing of the last', async () => {
		await onlineRoom().io.setBotOption('BARb', 'profile', 'medium')
		expect(said).toHaveBeenLastCalledWith(
			'!aiProfile BARb {"cheating":"1","profile":"medium"}',
		)
	})

	test('an empty value takes the option out, back to its default', async () => {
		await onlineRoom().io.setBotOption('BARb', 'profile', '')
		expect(said).toHaveBeenLastCalledWith('!aiProfile BARb {"cheating":"1"}')
	})

	test('an AI told nothing so far is told just this', async () => {
		await onlineRoom().io.setBotOption('BARb2', 'profile', 'easy')
		expect(said).toHaveBeenLastCalledWith('!aiProfile BARb2 {"profile":"easy"}')
	})
})
