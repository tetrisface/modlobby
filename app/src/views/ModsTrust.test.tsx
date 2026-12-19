import { MemoryRouter, Route, createMemoryHistory } from '@solidjs/router'
import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import {
	afterEach,
	beforeAll,
	beforeEach,
	describe,
	expect,
	test,
	vi,
} from 'vitest'
import type { Settings } from '../ipc/bindings/Settings'
import { setSandboxReason } from '../store/sandbox'
import { applySettings } from '../store/settings'
import { blankSettings, SettingsView } from './Settings'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
const asked = vi.mocked(invoke)

const SHA = '9108a17078f79d09925edc305ec83bc06c3a7cb3'
const OTHER = '0000000000000000000000000000000000000000'
const SINCE = '2026-10-22T10:00:00Z'

function open() {
	const history = createMemoryHistory()
	history.set({ value: '/?section=mods' })
	return render(() => (
		<MemoryRouter history={history}>
			<Route path='/' component={SettingsView} />
		</MemoryRouter>
	))
}

const section = (root: HTMLElement) =>
	root.querySelector<HTMLElement>('#settings-mods')!

/** A repository's row in the table, by its name. */
function repository(root: HTMLElement, name: string): HTMLElement {
	const found = [
		...section(root).querySelectorAll<HTMLElement>('.mod-trust'),
	].find((row) => row.querySelector('.mod-trust-repo')?.textContent === name)
	if (!found) throw new Error(`no row for ${name}`)
	return found
}

/** A choice by what it chooses, as a screen reader names it. */
function group(root: Element, label: string): HTMLElement {
	const found = root.querySelector<HTMLElement>(
		`[role="group"][aria-label="${label}"]`,
	)
	if (!found) throw new Error(`no ${label} choice`)
	return found
}

/** The segment lit in a choice. */
const lit = (root: Element, label: string) =>
	group(root, label).querySelector('button.on')?.textContent

function button(root: Element, text: string): HTMLButtonElement {
	const found = [...root.querySelectorAll('button')].find(
		(candidate) => candidate.textContent?.trim() === text,
	)
	if (!found) throw new Error(`no ${text} button`)
	return found
}

/** The mods settings as the last save sent them. */
function saved(): Settings['mods'] {
	const calls = asked.mock.calls.filter(
		([command]) => command === 'update_settings',
	)
	const last = calls.at(-1)?.[1] as { settings: Settings } | undefined
	return (
		last?.settings.mods ?? {
			trusted: [],
			newPerCommit: false,
			sandboxBar: false,
			openGames: [],
		}
	)
}

function withTrust() {
	applySettings({
		...blankSettings(),
		mods: {
			trusted: [
				{
					repo: 'dev/sphere',
					commit: null,
					perCommit: false,
					allowedAt: SHA,
					sandboxed: true,
					since: SINCE,
				},
				{
					repo: 'dev/tiny',
					commit: SHA,
					perCommit: false,
					sandboxed: false,
					since: SINCE,
				},
			],
			newPerCommit: false,
			sandboxBar: false,
			openGames: [],
		},
	})
}

beforeAll(() => {
	Element.prototype.scrollIntoView = () => {}
})

beforeEach(() => {
	asked.mockReset()
	asked.mockImplementation(async (command: string, args?: unknown) => {
		if (command === 'update_settings')
			return structuredClone((args as { settings: Settings }).settings)
		return null
	})
	applySettings(blankSettings())
})

afterEach(() => cleanup())

describe('the mods section', () => {
	test('lists games run outside the sandbox, each with Revoke', async () => {
		applySettings({
			...blankSettings(),
			mods: {
				trusted: [],
				newPerCommit: false,
				sandboxBar: false,
				openGames: [
					{
						game: 'mechcommander: legacy',
						label: 'MechCommander: Legacy',
						since: SINCE,
					},
				],
			},
		})
		const { container } = open()
		const game = section(container).querySelector<HTMLElement>('.open-game')!
		expect(game.textContent).toContain('MechCommander: Legacy')
		expect(game.textContent).toContain('runs outside the sandbox')
		fireEvent.click(button(game, 'Revoke'))
		await vi.waitFor(() => expect(saved().openGames).toEqual([]))
	})

	test('says once when the machine has no sandbox', async () => {
		asked.mockImplementation(async (command: string) =>
			command === 'sandbox_unavailable' ? 'this is an X11 session' : null,
		)
		setSandboxReason(undefined)
		const { container } = open()
		await vi.waitFor(() =>
			expect(section(container).textContent).toContain(
				'This machine has no sandbox (this is an X11 session): games other than BAR run with your own access.',
			),
		)
	})

	test('reads each repository as its entries say: allowed whole, or a commit at a time', () => {
		withTrust()
		const { container } = open()
		const sphere = repository(container, 'dev/sphere')
		expect(lit(sphere, 'Commits of dev/sphere')).toBe('Any commit')
		expect(sphere.textContent).toContain(
			'Allowed at 9108a17. Anyone who can push to it changes what runs.',
		)
		expect(sphere.textContent).not.toContain('outside the sandbox')
		// Known only by a commit: per commit, that commit on its own line.
		const tiny = repository(container, 'dev/tiny')
		expect(lit(tiny, 'Commits of dev/tiny')).toBe('Per commit')
		expect(lit(tiny, 'Sandbox of dev/tiny at 9108a17')).toBe('Unprotected')
		expect(tiny.textContent).toContain(
			'This commit runs outside the sandbox, with the same access as modlobby. Only for mods you have read.',
		)
	})

	test('a repository turned per commit keeps the commit it was allowed at', async () => {
		withTrust()
		const { container } = open()
		fireEvent.click(
			button(
				group(repository(container, 'dev/sphere'), 'Commits of dev/sphere'),
				'Per commit',
			),
		)
		await vi.waitFor(
			() =>
				expect(
					saved().trusted.filter((entry) => entry.repo === 'dev/sphere'),
				).toEqual([
					expect.objectContaining({ commit: null, perCommit: true }),
					expect.objectContaining({
						commit: SHA,
						sandboxed: true,
						since: SINCE,
					}),
				]),
			{ timeout: 3000 },
		)
	})

	test('revoking a repository takes its commits with it; revoking a commit takes that one', async () => {
		applySettings({
			...blankSettings(),
			mods: {
				trusted: [
					{
						repo: 'dev/sphere',
						commit: null,
						perCommit: true,
						sandboxed: true,
						since: SINCE,
					},
					{
						repo: 'dev/sphere',
						commit: SHA,
						perCommit: false,
						sandboxed: true,
						since: SINCE,
					},
					{
						repo: 'dev/sphere',
						commit: OTHER,
						perCommit: false,
						sandboxed: true,
						since: SINCE,
					},
					{
						repo: 'dev/tiny',
						commit: null,
						perCommit: false,
						sandboxed: true,
						since: SINCE,
					},
				],
				newPerCommit: false,
				sandboxBar: false,
				openGames: [],
			},
		})
		const { container } = open()
		const commit = repository(
			container,
			'dev/sphere',
		).querySelector<HTMLElement>('.mod-trust-commit')!
		fireEvent.click(button(commit, 'Revoke'))
		await vi.waitFor(
			() =>
				expect(saved().trusted.map((entry) => entry.commit ?? null)).toEqual([
					null,
					OTHER,
					null,
				]),
			{ timeout: 3000 },
		)
		const sphere = repository(container, 'dev/sphere')
		fireEvent.click(button(sphere.querySelector('.mod-trust-line')!, 'Revoke'))
		await vi.waitFor(
			() =>
				expect(saved().trusted.map((entry) => entry.repo)).toEqual([
					'dev/tiny',
				]),
			{ timeout: 3000 },
		)
	})

	test('a repository allowed whole, taken out of the sandbox, says every new commit runs outside', async () => {
		withTrust()
		const { container } = open()
		const sphere = () => repository(container, 'dev/sphere')
		fireEvent.click(
			button(group(sphere(), 'Sandbox of dev/sphere'), 'Unprotected'),
		)
		expect(sphere().textContent).toContain(
			'Every new commit runs outside the sandbox, with the same access as modlobby, read or not.',
		)
		await vi.waitFor(() => expect(saved().trusted[0]?.sandboxed).toBe(false), {
			timeout: 3000,
		})
	})

	test('the default for new repositories changes none already listed', async () => {
		withTrust()
		const { container } = open()
		fireEvent.click(
			button(
				group(section(container), 'New repositories start at'),
				'Per commit',
			),
		)
		await vi.waitFor(() => expect(saved().newPerCommit).toBe(true), {
			timeout: 3000,
		})
		expect(saved().trusted[0]).toEqual(
			expect.objectContaining({ perCommit: false }),
		)
	})

	test('the add row starts at the default, allows with its choices and refuses a listed repository', async () => {
		withTrust()
		const { container } = open()
		fireEvent.click(
			button(
				group(section(container), 'New repositories start at'),
				'Per commit',
			),
		)
		const add =
			section(container).querySelector<HTMLElement>('.mods-trust-add')!
		const field = add.querySelector('input')!
		const allow = () => button(add, 'Allow')
		expect(lit(add, 'Commits of the repository to allow')).toBe('Per commit')
		fireEvent.input(field, { target: { value: 'DEV/Sphere' } })
		expect(allow().disabled).toBe(true)
		expect(allow().title).toBe('DEV/Sphere is listed already')
		fireEvent.input(field, { target: { value: 'dev/new' } })
		fireEvent.click(allow())
		await vi.waitFor(
			() =>
				expect(saved().trusted[2]).toEqual({
					repo: 'dev/new',
					commit: null,
					perCommit: true,
					sandboxed: true,
					since: expect.any(String),
				}),
			{ timeout: 3000 },
		)
		expect(repository(container, 'dev/new').textContent).toContain(
			"No commit allowed yet: a lobby's Mods tab asks at each new one.",
		)
	})

	test('the BAR switch saves mods.sandboxBar', async () => {
		setSandboxReason(null)
		const { container } = open()
		const box = [
			...section(container).querySelectorAll<HTMLInputElement>(
				'input[type="checkbox"]',
			),
		].find((input) =>
			input.parentElement?.textContent?.includes('Run BAR in the sandbox too'),
		)!
		expect(section(container).textContent).toContain(
			"BAR keeps its settings, replays and widgets where they are. Paste into chat and BAR's restart after some options changes do not work inside.",
		)
		fireEvent.click(box)
		await vi.waitFor(() => expect(saved().sandboxBar).toBe(true), {
			timeout: 3000,
		})
	})

	test('the BAR switch is not offered where there is no sandbox', async () => {
		setSandboxReason('this is an X11 session')
		const { container } = open()
		expect(section(container).textContent).not.toContain(
			'Run BAR in the sandbox too',
		)
	})
})
