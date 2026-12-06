import { invoke } from '@tauri-apps/api/core'
import { beforeEach, expect, test, vi } from 'vitest'
import { chat, setChat } from '../store/chat'
import { applySettings, settings } from '../store/settings'
import { blankSettings } from '../views/Settings'
import { offerRunOutside } from './sandbox'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
const asked = vi.mocked(invoke)

const OUTSIDE = {
	game: 'mechcommander: legacy',
	label: 'MechCommander: Legacy',
	since: '2026-12-05T10:00:00Z',
}

beforeEach(() => {
	asked.mockReset()
	asked.mockImplementation(async (command: string) => {
		if (command !== 'run_game_outside_sandbox') return null
		const written = blankSettings()
		written.mods.openGames = [OUTSIDE]
		return written
	})
	applySettings(blankSettings())
	setChat('notices', [])
})

test('the refusal offers running the game outside the sandbox', async () => {
	offerRunOutside('MechCommander: Legacy', 'the probe failed')
	const notice = chat.notices.at(-1)
	expect(notice?.text).toBe('the probe failed')
	expect(notice?.action?.label).toBe(
		'Run MechCommander: Legacy outside the sandbox',
	)
	notice?.action?.run()
	expect(asked).toHaveBeenCalledWith('run_game_outside_sandbox', {
		label: 'MechCommander: Legacy',
	})
	// What the backend wrote is what the app holds: a later save of the
	// settings page must not drop it.
	await vi.waitFor(() => expect(settings()?.mods.openGames).toEqual([OUTSIDE]))
})
