import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import { createSignal } from 'solid-js'
import { afterEach, describe, expect, test, vi } from 'vitest'
import type { ModOption } from '../../ipc/bindings/ModOption'
import { NO_NOTE, rowsOf, type Row, type RowNote } from '../../lib/setup'
import {
	ALONE,
	fakeRoom,
	myBattle,
	recordingIo,
	type Calls,
} from '../room/fixture'
import { RoomProvider, type RoomModel } from '../room/model'
import { Rows, SectionReset } from './Rows'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

afterEach(() => {
	cleanup()
	vi.mocked(invoke).mockReset()
})

const MAX_UNITS: ModOption = {
	key: 'maxunits',
	name: 'Max Units',
	desc: 'How many',
	type: 'number',
	def: 2000,
	min: 500,
	max: 32000,
	step: 1,
}

const MODE: ModOption = {
	key: 'deathmode',
	name: 'Game End Mode',
	type: 'list',
	def: 'com',
	items: [
		{ key: 'com', name: 'Kill all Commanders' },
		{ key: 'killall', name: 'Kill everything' },
	],
}

const rowOf = (option: ModOption, current: string | null = null): Row =>
	rowsOf(
		{ name: '', options: [option] },
		current === null ? {} : { [option.key]: current },
	)[0]!

/** Rows in a room where we may set things, recording what they send. */
function draw(
	rows: Row[],
	over: {
		room?: Partial<RoomModel>
		editable?: boolean
		note?: (row: Row) => RowNote
	} = {},
) {
	const calls: Calls = []
	const room = fakeRoom({ io: recordingIo(calls), ...over.room })
	const { container } = render(() => (
		<RoomProvider value={room}>
			<Rows rows={rows} editable={over.editable ?? true} note={over.note} />
		</RoomProvider>
	))
	const row = (key: string) =>
		container.querySelector<HTMLElement>(`[data-key="${key}"]`)!
	const reset = (key: string) =>
		row(key).querySelector<HTMLButtonElement>('.act-cell button')!
	return { calls, container, row, reset }
}

describe('a row that moves', () => {
	const row = (key: string, name: string, changed = false): Row => ({
		option: { key, name, type: 'number', def: 1 } as ModOption,
		current: null,
		changed,
	})

	test('takes its input with it, so a commit lands on its own setting', () => {
		const metal = row('startmetal', 'Starting Metal')
		const energy = row('startenergy', 'Starting Energy')
		const [rows, setRows] = createSignal([metal, energy])
		const set = vi.fn(async () => {})
		const { getByText } = render(() => (
			<RoomProvider value={fakeRoom()}>
				<Rows rows={rows()} editable set={set} />
			</RoomProvider>
		))
		const inputOf = (name: string) =>
			getByText(name).closest('.opt')!.querySelector('input')!
		const input = inputOf('Starting Energy')

		// Somebody else's change sorts energy to the top while it is being typed in.
		setRows([{ ...energy, changed: true }, metal])

		expect(inputOf('Starting Energy')).toBe(input)
		fireEvent.change(input, { target: { value: '5000' } })
		expect(set).toHaveBeenCalledWith('startenergy', '5000')
	})
})

describe('the default beside a value', () => {
	test('a changed row says what it left, in the words the row uses', () => {
		const { row } = draw([rowOf(MAX_UNITS, '10000'), rowOf(MODE, 'killall')])
		expect(row('maxunits').querySelector('.opt-default')?.textContent).toBe(
			'default: 2000',
		)
		expect(row('deathmode').querySelector('.opt-default')?.textContent).toBe(
			'default: Kill all Commanders',
		)
	})

	test('a row on its default has nothing to add', () => {
		const { row } = draw([rowOf(MAX_UNITS)])
		expect(row('maxunits').querySelector('.opt-default')).toBeNull()
	})
})

describe('going back to the default', () => {
	test('sends the default', () => {
		const { calls, reset } = draw([rowOf(MAX_UNITS, '10000')])
		fireEvent.click(reset('maxunits'))
		expect(calls).toEqual([['setOption', ['maxunits', '2000']]])
	})

	test('is greyed on a row already there, and says so', () => {
		const { reset } = draw([rowOf(MAX_UNITS)])
		expect(reset('maxunits').disabled).toBe(true)
		expect(reset('maxunits').title).toBe('Already on its default')
	})

	test('names the default it goes back to', () => {
		const { reset } = draw([rowOf(MAX_UNITS, '10000')])
		expect(reset('maxunits').disabled).toBe(false)
		expect(reset('maxunits').title).toBe('Back to its default, 2000')
	})

	test('is greyed for somebody the host would refuse, with the reason', () => {
		const { reset } = draw([rowOf(MAX_UNITS, '10000')], {
			editable: false,
			room: { my: () => myBattle({ boss: 'Alice', preset: 'custom' }) },
		})
		expect(reset('maxunits').disabled).toBe(true)
		expect(reset('maxunits').title).toBe(
			'Only the room’s boss can change settings',
		)
	})

	test('clears an empty text with a 0 where a host would skip an empty value', () => {
		const lava: ModOption = { key: 'lava', type: 'string', def: '' }
		const { calls, reset } = draw([rowOf(lava, 'abc')])
		fireEvent.click(reset('lava'))
		expect(calls).toEqual([['setOption', ['lava', '0']]])
	})

	test('empties an empty text where nobody is there to skip it', () => {
		const lava: ModOption = { key: 'lava', type: 'string', def: '' }
		const { calls, reset } = draw([rowOf(lava, 'abc')], {
			room: { caps: ALONE },
		})
		fireEvent.click(reset('lava'))
		expect(calls).toEqual([['setOption', ['lava', '']]])
	})
})

describe("a heading's reset", () => {
	const TWEAK: ModOption = { key: 'tweakdefs', type: 'string', def: '' }
	const MAP_STARTS: ModOption = {
		key: 'mapmetadata_startpos',
		type: 'string',
		def: '',
	}

	function drawReset(rows: Row[], editable = true) {
		const calls: Calls = []
		const room = fakeRoom({ io: recordingIo(calls) })
		const { container } = render(() => (
			<RoomProvider value={room}>
				<SectionReset rows={rows} editable={editable} />
			</RoomProvider>
		))
		return { calls, button: container.querySelector('button')! }
	}

	test("sends each setting its default and clears a tweak as its editor does, leaving the map's own table", async () => {
		const { calls, button } = drawReset([
			rowOf(MAX_UNITS, '10000'),
			rowOf(TWEAK, 'abc'),
			rowOf(MAP_STARTS, 'xyz'),
			rowOf(MODE, 'killall'),
		])
		fireEvent.click(button)
		await vi.waitFor(() => expect(calls).toHaveLength(3))
		expect(calls).toEqual([
			['setOption', ['maxunits', '2000']],
			['tweakClear', [{ kind: 'defs', index: 0 }]],
			['setOption', ['deathmode', 'com']],
		])
		expect(button.title).toBe('Back to their defaults, but what the map sets')
	})

	test("is greyed with only the map's own table changed, saying what changes it", () => {
		const { button } = drawReset([rowOf(MAX_UNITS), rowOf(MAP_STARTS, 'xyz')])
		expect(button.disabled).toBe(true)
		expect(button.title).toBe('Set by the map; pick another map to change it')
	})
})

describe('a number being edited', () => {
	const input = (row: HTMLElement) =>
		row.querySelector<HTMLInputElement>('input[type="number"]')!

	test('shows its default when emptied and names its range', () => {
		const { row } = draw([rowOf(MAX_UNITS, '10000')])
		expect(input(row('maxunits')).placeholder).toBe('2000')
		expect(input(row('maxunits')).title).toBe(
			'min 500 · max 32000 · step 1 · default 2000',
		)
	})

	test('a typo it cannot read as a number goes back to what it held, and sends nothing', () => {
		const { calls, row } = draw([rowOf(MAX_UNITS, '10000')])
		const field = input(row('maxunits'))
		// What a number field reports for "1e": an empty value, and this.
		Object.defineProperty(field, 'validity', { value: { badInput: true } })
		fireEvent.change(field, { target: { value: '' } })
		expect(calls).toEqual([])
		expect(field.value).toBe('10000')
	})

	test('past its range is held to the nearer end, in the field and in what it sends', () => {
		const { calls, row } = draw([rowOf(MAX_UNITS, '32000')])
		const field = input(row('maxunits'))
		fireEvent.change(field, { target: { value: '99999' } })
		expect(calls).toEqual([])
		expect(field.value).toBe('32000')
		fireEvent.change(field, { target: { value: '100' } })
		expect(calls).toEqual([['setOption', ['maxunits', '500']]])
		expect(field.value).toBe('500')
	})

	test('left empty goes back to that default rather than sending nothing', () => {
		const { calls, row } = draw([rowOf(MAX_UNITS, '10000')])
		fireEvent.change(input(row('maxunits')), { target: { value: '' } })
		expect(calls).toEqual([['setOption', ['maxunits', '2000']]])
	})
})

describe('a list being edited', () => {
	const WORDY: ModOption = {
		...MODE,
		items: [
			{ key: 'com', name: 'Kill all Commanders', desc: 'No commanders left' },
			{ key: 'killall', name: 'Kill everything' },
		],
	}

	afterEach(() => {
		vi.unstubAllGlobals()
	})

	test('says what each choice does, where the webview can draw that', () => {
		vi.stubGlobal('CSS', { supports: () => true })
		const { row } = draw([rowOf(WORDY)])
		const options = row('deathmode').querySelectorAll('option')
		expect(options[0]!.querySelector('.select-note')?.textContent).toBe(
			'No commanders left',
		)
		expect(options[1]!.querySelector('.select-note')).toBeNull()
		// What keeps those words out of the closed box.
		expect(row('deathmode').querySelector('select > button')).not.toBeNull()
	})

	test('keeps to their names where it cannot, since a native list would run the words together', () => {
		vi.stubGlobal('CSS', { supports: () => false })
		const { row } = draw([rowOf(WORDY)])
		const options = row('deathmode').querySelectorAll('option')
		expect(options[0]!.textContent).toBe('Kill all Commanders')
		expect(row('deathmode').querySelector('select > button')).toBeNull()
	})

	test('shows a value that is not among its choices, for as long as it holds it', () => {
		const [held, setHeld] = createSignal<string | null>(null)
		const { container } = render(() => (
			<RoomProvider value={fakeRoom()}>
				<Rows rows={[rowOf(MODE, held())]} editable />
			</RoomProvider>
		))
		const shown = () => {
			const { selectedIndex, options } = container.querySelector('select')!
			return [options[selectedIndex]?.textContent, options.length]
		}
		// Twice, since the list and its choices take turns at which updates first.
		for (const _ of ['a first time', 'and again']) {
			setHeld('assassination')
			expect(shown()).toEqual(['assassination', 3])
			setHeld('own_com')
			expect(shown()).toEqual(['own_com', 3])
			setHeld('killall')
			expect(shown()).toEqual(['Kill everything', 2])
		}
	})
})

describe("an option's link", () => {
	const LINK = {
		url: 'https://discord.com/channels/1/2',
		desc: 'Discord discussion about Max Units',
		host: 'discord.com',
	}
	const linked = (link = LINK) => ({ ...NO_NOTE, links: [link] })

	test('is an icon that opens it in the system browser', () => {
		vi.mocked(invoke).mockResolvedValue(undefined)
		const { row } = draw([rowOf(MAX_UNITS)], { note: () => linked() })
		fireEvent.click(row('maxunits').querySelector('.opt-link')!)
		expect(invoke).toHaveBeenCalledWith('open_url', { url: LINK.url })
	})

	test('prints neither its address nor a label on the row', () => {
		const { row } = draw([rowOf(MAX_UNITS)], { note: () => linked() })
		expect(row('maxunits').textContent).not.toContain('discord')
		expect(row('maxunits').textContent).not.toContain('Discord')
	})

	test('says what it is and where it goes on hover, never the whole address', () => {
		const { row } = draw([rowOf(MAX_UNITS)], { note: () => linked() })
		const link = row('maxunits').querySelector<HTMLButtonElement>('.opt-link')!
		expect(link.title).toBe(
			'Discord discussion about Max Units\nOpens discord.com',
		)
		expect(link.getAttribute('aria-label')).toBe(LINK.desc)
	})

	test('that no lobby should open is greyed, saying why', () => {
		const { row } = draw([rowOf(MAX_UNITS)], {
			note: () => linked({ ...LINK, url: 'javascript:alert(1)', host: '' }),
		})
		const link = row('maxunits').querySelector<HTMLButtonElement>('.opt-link')!
		expect(link.disabled).toBe(true)
		expect(link.title).toBe('Only web links open from here')
	})

	test('leaves the value and the reset where they are', () => {
		const { row } = draw([rowOf(MAX_UNITS, '10000')], {
			editable: false,
			note: () => linked(),
		})
		expect(row('maxunits').querySelector('.opt-value .v')?.textContent).toBe(
			'10000',
		)
		expect(row('maxunits').querySelectorAll('.act-cell button')).toHaveLength(1)
	})

	test('a row with none has no icon', () => {
		const { row } = draw([rowOf(MAX_UNITS)])
		expect(row('maxunits').querySelector('.opt-link')).toBeNull()
	})
})

describe('what the pane knows about a row', () => {
	test('a change a moment ago lights it', () => {
		const { row } = draw([rowOf(MAX_UNITS, '10000'), rowOf(MODE)], {
			note: (r) => ({ ...NO_NOTE, recent: r.option.key === 'maxunits' }),
		})
		expect(row('maxunits').classList.contains('recent')).toBe(true)
		expect(row('deathmode').classList.contains('recent')).toBe(false)
	})

	test('a vote under way says what it would set', () => {
		const { row } = draw([rowOf(MAX_UNITS, '10000'), rowOf(MODE)], {
			note: (r) => ({
				...NO_NOTE,
				vote: r.option.key === 'maxunits' ? '32000' : null,
			}),
		})
		expect(row('maxunits').querySelector('.opt-vote')?.textContent).toBe(
			'vote 32000',
		)
		expect(row('deathmode').querySelector('.opt-vote')).toBeNull()
	})

	test('an option held off by another stays, dimmed and saying by what', () => {
		const { row } = draw([rowOf(MAX_UNITS, '10000')], {
			note: () => ({
				...NO_NOTE,
				lock: { by: 'Game End Mode', value: 'Dominion' },
			}),
		})
		expect(row('maxunits').classList.contains('off')).toBe(true)
		const tag = row('maxunits').querySelector<HTMLElement>('.opt-off')
		expect(tag?.textContent).toBe('off')
		expect(tag?.title).toBe('Not in force while Game End Mode is Dominion')
	})

	test('the pinned row is marked', () => {
		const { row } = draw([rowOf(MAX_UNITS)], {
			note: () => ({ ...NO_NOTE, on: true }),
		})
		expect(row('maxunits').classList.contains('on')).toBe(true)
	})
})
