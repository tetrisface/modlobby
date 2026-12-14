import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import { afterEach, expect, test, vi } from 'vitest'
import type { HostChoice } from '../../ipc/bindings/HostChoice'
import { RoomHost } from './Rehost'

vi.mock('@tauri-apps/api/core', async () => ({ invoke: vi.fn() }))

afterEach(() => {
	cleanup()
	vi.mocked(invoke).mockReset()
})

test('picking another cluster leaves for a new lobby there, asked by its full name', async () => {
	const choices: HostChoice[] = [
		{ cluster: 'Host[EU6]', rttMs: 24 },
		{ cluster: 'Host[US1]', rttMs: 118 },
		{ cluster: 'Host[AU1]', rttMs: null },
	]
	const asked = vi.mocked(invoke)
	asked.mockImplementation(async (command: string) =>
		command === 'host_choices' ? choices : command === 'host_public' ? 7 : null,
	)
	const { container, getByText } = render(() => (
		<RoomHost server='bar' founder='Host[EU6][012]' />
	))

	fireEvent.click(getByText('EU6'))
	const row = (label: string) =>
		[...container.querySelectorAll<HTMLButtonElement>('.host-choice')].find(
			(button) => button.textContent?.startsWith(label),
		)
	await waitFor(() => expect(row('US1')).toBeDefined())
	expect(row('EU6')?.disabled).toBe(true)
	expect(row('EU6')?.textContent).toContain('this lobby')
	expect(row('AU1')?.textContent).toContain('–')

	fireEvent.click(row('US1')!)
	await waitFor(() =>
		expect(asked).toHaveBeenCalledWith('host_public', {
			server: 'bar',
			cluster: 'Host[US1]',
		}),
	)
	expect(container.querySelector('.popover')).toBeNull()
})
