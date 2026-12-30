import { invoke } from '@tauri-apps/api/core'
import { createSignal } from 'solid-js'
import { expect, test, vi } from 'vitest'
import { fakeRoom } from '../views/room/fixture'
import { tweakspaceFor } from './tweakspaceInstance'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

async function settle() {
	for (let turn = 0; turn < 8; turn++) await Promise.resolve()
}

test("the game's own units are asked for once a download brings it", async () => {
	// A plain flag, so that only `content` tells the workspace, as in the app.
	let onDisk = false
	vi.mocked(invoke).mockImplementation(async (command: string) => {
		if (command === 'game_unit_names') return onDisk ? ['newunit'] : ['armcom']
		return command === 'engine_def_tags' ? { weapon: [] } : null
	})
	const [game, setGame] = createSignal(false)
	const space = tweakspaceFor(
		fakeRoom({
			log: '#units-after-download',
			content: () => ({ engine: true, game: game(), map: true, held: false }),
		}),
	)
	await settle()
	expect(space.assist().units).toEqual(['armcom'])

	onDisk = true
	setGame(true)
	await settle()
	expect(space.assist().units).toEqual(['newunit'])
})
