import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { createSignal } from 'solid-js'
import { afterEach, expect, test, vi } from 'vitest'
import { EngineButton } from './EngineButton'

afterEach(cleanup)

test('a pressed button reads nothing once it is gone', () => {
	const [seated, setSeated] = createSignal(true)
	const reads = vi.fn(seated)
	const { getByText, unmount } = render(() => (
		<EngineButton verb='start' starts={reads() && seated()} onClick={() => {}}>
			Start
		</EngineButton>
	))
	fireEvent.click(getByText('Start'))
	unmount()
	reads.mockClear()
	setSeated(false)
	expect(reads).not.toHaveBeenCalled()
})
