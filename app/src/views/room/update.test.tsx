import { MemoryRouter, Route } from '@solidjs/router'
import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { Room } from '../Room'
import {
	ALONE,
	type Calls,
	battle,
	fakeRoom,
	myBattle,
	recordingIo,
} from './fixture'
import { type RoomModel, RoomProvider } from './model'

vi.mock('@tauri-apps/api/core', () => ({
	invoke: vi.fn(),
	convertFileSrc: (path: string, scheme: string) => `${scheme}://${path}`,
}))

const NEWER = 'Beyond All Reason test-31452-0a1b2c3'

beforeEach(() => {
	vi.mocked(invoke).mockImplementation(async (command: string) => {
		switch (command) {
			case 'newer_game':
				return NEWER
			case 'newer_engine':
				return '2026.09.03'
			case 'game_modoptions':
				return { version: null, installed: true, options: [] }
			case 'game_ais':
			case 'game_unit_names':
				return []
			case 'engine_def_tags':
				return { weapon: [] }
			default:
				return null
		}
	})
})

afterEach(() => {
	cleanup()
	vi.clearAllMocks()
})

function show(room: RoomModel) {
	return render(() => (
		<MemoryRouter
			root={(props) => (
				<RoomProvider value={room}>{props.children}</RoomProvider>
			)}
		>
			<Route path='/' component={Room} />
		</MemoryRouter>
	)).container
}

/** The update offered for the room's game or engine, once it is there. */
const offered = (container: HTMLElement, what: 'game' | 'engine') =>
	waitFor(() => {
		const found = container.querySelector<HTMLButtonElement>(
			`[aria-label^="Update the ${what}"]`,
		)
		if (!found) throw new Error(`no ${what} update offered`)
		return found
	})

test('on a mods host, the update says it rehosts the lobby, then asks for it', async () => {
	const calls: Calls = []
	const room = fakeRoom({
		battle: () => battle({ gameName: 'Beyond All Reason test-31368-8379d65' }),
		// A spectator: whether it applies, votes or refuses is the host's call.
		my: () => myBattle({ scriptTags: { 'game/mutatorhost': '1' } }),
		io: recordingIo(calls),
	})
	const container = show(room)
	const update = await offered(container, 'game')
	expect(update.title).toContain('rehosts the lobby')
	// The engine is the host's, and nothing here can change it.
	expect(
		container.querySelector('[aria-label^="Update the engine"]'),
	).toBeNull()

	const said = () => calls.filter(([name]) => name === 'sayBattle')
	fireEvent.click(update)
	expect(update.textContent).toBe('Rehost the lobby?')
	expect(said()).toEqual([])

	fireEvent.click(update)
	await waitFor(() =>
		expect(said()).toEqual([['sayBattle', ['!gameVersion byar:test']]]),
	)
})

test('a skirmish on an old engine is offered the one BAR plays on', async () => {
	const calls: Calls = []
	const container = show(
		fakeRoom({
			caps: ALONE,
			battle: () => battle({ engineVersion: '2026.09.02' }),
			io: recordingIo(calls),
		}),
	)
	const update = await offered(container, 'engine')
	expect(invoke).toHaveBeenCalledWith('newer_engine', { engine: '2026.09.02' })

	fireEvent.click(update)
	await waitFor(() =>
		expect(calls).toContainEqual(['sayBattle', ['!engine 2026.09.03']]),
	)
})
