import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { afterEach, describe, expect, test, vi } from 'vitest'
import { RoomTitle, baseTitle } from './RoomTitle'

afterEach(cleanup)

describe('RoomTitle', () => {
	test('the pen is drawn only when renaming would be taken', () => {
		const { queryByLabelText, unmount } = render(() => (
			<RoomTitle title='Rookies' canRename={false} onRename={() => {}} />
		))
		expect(queryByLabelText('Rename room')).toBeNull()
		unmount()

		const { getByLabelText } = render(() => (
			<RoomTitle title='Rookies' canRename onRename={() => {}} />
		))
		expect(getByLabelText('Rename room')).toBeTruthy()
	})

	test('the pen asks for a name, starting from the current one untagged', () => {
		const onRename = vi.fn()
		const { getByLabelText, getByText, container } = render(() => (
			<RoomTitle
				title='Rookies | Coop vs Raptors | Unranked'
				canRename
				onRename={onRename}
			/>
		))
		fireEvent.click(getByLabelText('Rename room'))

		const field = container.querySelector(
			'.sheet-card input',
		) as HTMLInputElement
		expect(field.value).toBe('Rookies')

		fireEvent.input(field, { target: { value: 'Veterans' } })
		fireEvent.click(getByText('Rename'))
		expect(onRename).toHaveBeenCalledWith('Veterans')
		expect(container.querySelector('.sheet')).toBeNull()
	})

	test('answering with the name it already has sends nothing', () => {
		const onRename = vi.fn()
		const { getByLabelText, getByText, container } = render(() => (
			<RoomTitle title='Rookies | 8v8' canRename onRename={onRename} />
		))
		fireEvent.click(getByLabelText('Rename room'))
		fireEvent.click(getByText('Rename'))
		expect(onRename).not.toHaveBeenCalled()
		expect(container.querySelector('.sheet')).toBeNull()
	})
})

describe('baseTitle', () => {
	test.each([
		['1V1 NOOOOB ACADEMY | Coop vs Raptors', '1V1 NOOOOB ACADEMY'],
		['Rookies | 4v4v4 | Max chev: 3 | Rating: 10-30', 'Rookies'],
		['Rookies | Unranked | Quantum', 'Rookies'],
		['Be nice | no rush | Duel', 'Be nice | no rush'],
		[
			'Rookies | Coop vs Raptors | own words',
			'Rookies | Coop vs Raptors | own words',
		],
	])('%s names %s', (title, base) => {
		expect(baseTitle(title)).toBe(base)
	})
})
