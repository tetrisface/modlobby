import { invoke } from '@tauri-apps/api/core'
import { beforeEach, expect, test, vi } from 'vitest'
import { chat, setChat } from '../store/chat'
import { offerRunOutside } from './sandbox'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
const asked = vi.mocked(invoke)

beforeEach(() => {
	asked.mockReset()
	asked.mockResolvedValue(null)
	setChat('notices', [])
})

test('the refusal offers running the game outside the sandbox', () => {
	offerRunOutside('mcl', 'MechCommander: Legacy', 'the probe failed')
	const notice = chat.notices.at(-1)
	expect(notice?.text).toBe('the probe failed')
	expect(notice?.action?.label).toBe(
		'Run MechCommander: Legacy outside the sandbox',
	)
	notice?.action?.run()
	expect(asked).toHaveBeenCalledWith('run_game_outside_sandbox', {
		game: 'mcl',
		label: 'MechCommander: Legacy',
	})
})
