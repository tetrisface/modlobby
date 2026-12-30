import {
	cleanup,
	fireEvent,
	render,
	screen,
	within,
} from '@solidjs/testing-library'
import { createSignal } from 'solid-js'
import { reconcile } from 'solid-js/store'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { App } from '../App'
import type { Resumed } from '../ipc/bindings/Resumed'
import { newServer } from '../lib/servers'
import { blankSettings } from '../views/Settings'
import { battle, myBattle, user } from '../views/room/fixture'
import { claimArrival, leftRoom } from './join'
import { emptyLobby, setLobby } from './lobby'
import { resume } from './resume'
import { setSettingsSignal } from './settings'
import { seedSession } from './testing'
import { setUpdate } from './update'
import { filmBattles } from './wrapped'

const invoke = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({
	invoke,
	Channel: class {},
	convertFileSrc: (path: string, scheme: string) => `${scheme}://${path}`,
}))
vi.mock('@tauri-apps/api/event', () => ({
	listen: vi.fn(async () => () => {}),
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }))
// The start's logins are made once a run; here each test has a start.
const [starting, setStarting] = createSignal(true)
vi.mock('./session', async (original) => ({
	...(await original<typeof import('./session')>()),
	starting: () => starting(),
	autoLogin: async () => {},
}))

const SERVER = 'server.example.com'
const GLITTERS = { server: SERVER, id: 1, title: 'Glitters' }

/** What Rust answers to each command. */
let answers: Record<string, unknown> = {}
/** Says how the way back to the lobby went, as Rust does once it is over. */
let wentBack = (_notice: string | null) => {}

beforeEach(() => {
	setStarting(true)
	const settings = blankSettings()
	settings.account.rememberPassword = true
	settings.account.autoLogin = true
	settings.servers = [
		{ ...newServer(SERVER), username: 'me', channels: ['main'] },
	]
	setSettingsSignal(settings)
	answers = {
		engine_def_tags: { weapon: [] },
		get_settings: settings,
		pve_listed_scores: {},
		remembered_battle: { server: SERVER, id: 1 },
		rejoined: new Promise((resolve) => (wentBack = resolve)),
	}
	invoke.mockReset()
	invoke.mockImplementation(async (command: string) => answers[command] ?? null)
})

afterEach(async () => {
	wentBack('')
	await settle()
	cleanup()
	history.replaceState(null, '', '#')
	leftRoom(SERVER)
	setLobby(reconcile(emptyLobby()))
	setSettingsSignal(null)
})

async function settle() {
	for (let turn = 0; turn < 3; turn++)
		await new Promise((done) => setTimeout(done))
}

/** The page as a start opens it, with what Rust handed over to resume. */
async function open(resumed: Omit<Resumed, 'generation'> | null) {
	if (resumed) void resume({ ...resumed, generation: null })
	const { container } = render(() => <App />)
	const text = (part: string) => container.querySelector(part)?.textContent
	const first = text('.main')
	await settle()
	return { first, text }
}

/** The login lands, on a server where the lobby is open. */
async function logIn() {
	seedSession(
		{
			phase: 'ready',
			me: 'me',
			users: { me: user('me', { battleStatus: null }) },
			battles: { 1: battle({ title: 'Glitters', founder: 'host' }) },
		},
		SERVER,
	)
	setStarting(false)
	await settle()
}

describe('the view', () => {
	test('is the one left from the first draw on, and Rust is told it', async () => {
		const page = await open({ view: '/news', lobby: null })

		expect(page.first).toMatch(/^News/)
		expect(location.hash).toBe('#/news')
		expect(invoke).toHaveBeenCalledWith('note_view', { view: '/news' })
	})

	test.each([
		['an ordinary start', null],
		['a view this version does not have', '/gone'],
		['an address nothing here wrote', '/%zz'],
	])('is the default one after %s', async (_, view) => {
		await open(view === null ? null : { view, lobby: null })
		expect(location.hash).toBe('#/battles')
	})

	test('comes with the channel that was open, ahead of the login', async () => {
		const room = encodeURIComponent(`${SERVER} main`)
		const page = await open({ view: `/chat?room=${room}`, lobby: null })
		expect(page.text('.chat-head h1')).toBe('main')

		// Logged in, and the channel not joined again yet.
		await logIn()
		expect(page.text('.chat-head h1')).toBe('main')
	})
})

describe('the lobby', () => {
	test('is waited for on its own page, which it then fills', async () => {
		const page = await open({ view: '/room', lobby: GLITTERS })
		expect(page.first).toBe('Rejoining Glitters…')

		// Rust's answer may be ahead of the lobby itself.
		await logIn()
		wentBack(null)
		await settle()
		expect(page.text('.main')).toBe('Rejoining Glitters…')

		seedSession({ myBattle: myBattle() }, SERVER)
		await settle()
		expect(location.hash).toBe('#/room')
		expect(page.text('.room-card')).toContain('Glitters')
		expect(page.text('.main')).not.toContain('Rejoining')
	})

	test('that kept us out is named, and offered in the list', async () => {
		const page = await open({ view: '/room', lobby: GLITTERS })
		await logIn()
		wentBack('Could not rejoin Glitters: Battle locked')
		await settle()

		expect(location.hash).toBe('#/battles')
		expect(page.text('.notices')).toBe(
			'Could not rejoin Glitters: Battle locked',
		)
		expect(page.text('.rejoin-what')).toContain('Glitters')
	})

	test('is not offered by the list while it is on its way back', async () => {
		const page = await open({ view: '/battles', lobby: GLITTERS })
		await logIn()
		expect(page.text('.rejoin-what')).toBeUndefined()
	})

	test('is not waited for on its page with no login to come', async () => {
		await open({ view: '/room', lobby: GLITTERS })
		setStarting(false)
		await settle()
		expect(location.hash).toBe('#/battles')
	})

	test('on the local network is waited for with every login over', async () => {
		const page = await open({
			view: '/room',
			lobby: { ...GLITTERS, server: 'lan' },
		})
		await logIn()
		expect(page.text('.main')).toBe('Rejoining Glitters…')
	})

	test('is arrived in as what we were, whatever the seat setting says', async () => {
		await open({ view: '/news', lobby: GLITTERS })
		expect(claimArrival(SERVER, 1)).toBe(false)

		// Left and joined by hand, it is a lobby like any other.
		leftRoom(SERVER)
		expect(claimArrival(SERVER, 1)).toBe(true)
	})
})

test('a page loaded again hears of a generation under way ahead of the lobby', async () => {
	answers.wrapped_filming = { account: 1, battles: [] }
	answers.wrapped_film = []
	await open(null)
	const asked = invoke.mock.calls.map(([command]) => command)
	expect(asked).toContain('wrapped_film')
	expect(asked.indexOf('wrapped_film')).toBeLessThan(asked.indexOf('subscribe'))
})

test('an update asks before it ends a generation, which Rust then knows to take along', async () => {
	let stop = () => {}
	const generation = { account: 1, battles: [] }
	answers.app_version = { version: '0.1.0' }
	answers.wrapped_footage = { battles: [], stages: [], whole: false }
	answers.wrapped_film = new Promise((_, reject) => {
		stop = () => reject({ code: 'stopped' })
	})
	await open(null)
	setUpdate({ phase: 'ready', version: '0.2.0' })
	void filmBattles(1, [])

	const press = async (name: string) => {
		fireEvent.click(screen.getByText(name))
		await settle()
	}
	const answer = async (words: string, yes: string) => {
		const question = within(screen.getByRole('dialog'))
		expect(question.getByText(words)).toBeTruthy()
		invoke.mockClear()
		fireEvent.click(question.getByText(yes))
		stop()
		await settle()
		const asked = invoke.mock.calls.map(([command]) => command)
		const at = asked.indexOf('install_update')
		const [, noted] = invoke.mock.calls[asked.lastIndexOf('note_generation')]!
		expect(asked.lastIndexOf('note_generation')).toBeLessThan(at)
		expect(noted).toEqual({ generation })
	}
	await press('Restart to Update')
	expect(invoke).not.toHaveBeenCalledWith('install_update')
	await answer(
		'Updating pauses the Wrapped generation.',
		'Pause generation and update',
	)

	// It came to no restart. What was paused for it goes on by itself.
	setUpdate({ phase: 'ready', version: '0.2.0' })
	await press('Restart to Update')
	await answer(
		'Updating restarts modlobby. The Wrapped generation goes on by itself after that.',
		'Update',
	)
})
