import { MemoryRouter, Route } from '@solidjs/router'
import {
	cleanup,
	fireEvent,
	render,
	screen,
	within,
} from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import { type Component, createSignal } from 'solid-js'
import { reconcile } from 'solid-js/store'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import type { GameRunningView } from '../../ipc/bindings/GameRunningView'
import type { Settings } from '../../ipc/bindings/Settings'
import type { VoteView } from '../../ipc/bindings/VoteView'
import { GenerationAsk } from '../../components/EngineButton'
import { WatchButton } from '../../components/WatchButton'
import { PlayerMenu, showPlayerMenu } from '../../components/PlayerMenu'
import { lanCaps } from '../../lan/lan'
import { LanHostForm } from '../../lan/LanHostForm'
import { LanServerCard } from '../../lan/LanServerCard'
import { newServer } from '../../lib/servers'
import { clearChat } from '../../store/chat'
import { leftRoom } from '../../store/join'
import { emptyLobby, setLobby } from '../../store/lobby'
import { setSettingsSignal } from '../../store/settings'
import { TEST_SERVER, seedSession } from '../../store/testing'
import {
	filmBattles,
	filming,
	goesOn,
	pauseGeneration,
} from '../../store/wrapped'
import { BattleList } from '../BattleList'
import { Chat } from '../Chat'
import { Mods } from '../Mods'
import { Room } from '../Room'
import {
	ALONE,
	type Calls,
	SERVED,
	battle,
	bot,
	fakeRoom,
	myBattle,
	recordingIo,
	status,
	user,
} from './fixture'
import { type RoomModel, RoomProvider } from './model'
import { moveTo } from './move'
import { RoomHost, RoomServer } from './Rehost'

/**
 * The lobby while battles are filmed for Wrapped, which a game would end:
 * nothing looks different, and what would bring the engine up asks first. The
 * filming is the store's own: only Tauri's answers are made up.
 */
vi.mock('@tauri-apps/api/core', () => ({
	invoke: vi.fn(),
	convertFileSrc: (path: string, scheme: string) => `${scheme}://${path}`,
	Channel: class {},
}))

const settle = () => new Promise((done) => setTimeout(done))
const invoked = (command: string) =>
	vi.mocked(invoke).mock.calls.filter(([name]) => name === command).length

/** What was asked of the lobby, less what it reads to draw itself. */
const asked = (calls: Calls) => calls.filter(([name]) => name !== 'startBoxes')

/** Ends the filming under way, as Rust does some time after it is told to. */
let end = () => {}
/** How Rust answers a cancel. */
let cancel = async () => end()

beforeEach(() => {
	cancel = async () => end()
	vi.mocked(invoke).mockImplementation(async (command: string) => {
		if (command === 'wrapped_film')
			return new Promise((_, reject) => {
				end = () => reject({ code: 'stopped', message: 'stopped' })
			})
		if (command === 'wrapped_film_cancel') return cancel()
		if (command === 'engine_def_tags') return { weapon: [] }
		if (command === 'host_choices')
			return [{ cluster: 'Host[US1]', rttMs: 118 }]
		if (command === 'skirmish_options')
			return { engines: ['e'], games: ['g'], maps: ['m'] }
		if (command === 'pve_listed_scores') return {}
		return command === 'game_ais' ? [] : null
	})
})
afterEach(async () => {
	end()
	await settle()
	cleanup()
	vi.clearAllMocks()
	setSettingsSignal(null)
	leftRoom(TEST_SERVER)
	setLobby(reconcile(emptyLobby()))
	clearChat()
})

async function open(model: RoomModel, view: Component = Room) {
	const { container } = render(() => (
		<MemoryRouter
			root={(props) => (
				<RoomProvider value={model}>
					{props.children}
					<PlayerMenu />
					<GenerationAsk />
				</RoomProvider>
			)}
		>
			<Route path='/*' component={view} />
		</MemoryRouter>
	))
	await settle()
	const button = (where: string, name: string) =>
		within(container.querySelector(where) as HTMLElement).getByRole('button', {
			name,
		})
	const press = async (where: string, name: string) => {
		fireEvent.click(button(where, name))
		await settle()
	}
	const question = () => container.querySelector('[role=dialog]')
	/** What is asked, and what may be answered. */
	const words = () =>
		[...(question()?.querySelectorAll('p, button') ?? [])].map(
			(part) => part.textContent,
		)
	const box = () =>
		container.querySelector('.chat-input textarea') as HTMLTextAreaElement
	/** Types a line into the lobby's chat, and presses Enter. */
	const say = async (line: string) => {
		box().focus()
		fireEvent.input(box(), { target: { value: line } })
		fireEvent.keyDown(box(), { key: 'Enter' })
		await settle()
	}
	const answer = (name: string) => press('[role=dialog]', name)
	return { container, button, press, question, words, answer, box, say }
}

const GAME: GameRunningView = {
	id: 1,
	ip: '',
	port: 0,
	added: true,
	playingWith: null,
	vacated: [],
}

const watching = (calls: Calls, over: Partial<RoomModel> = {}) =>
	fakeRoom({
		caps: SERVED,
		users: () => ({
			me: user('me', { battleStatus: status({ player: false }) }),
		}),
		io: recordingIo(calls),
		...over,
	})

const VOTE: VoteView = {
	command: 'start',
	by: 'alice',
	proposal: { type: 'other' },
	yes: 1,
	yesNeeded: 2,
	no: 0,
	noNeeded: 2,
	remainingSecs: 24,
}

/** The store with a server to host on, and the lobby we are in there. */
function online() {
	setSettingsSignal({
		servers: [{ ...newServer(TEST_SERVER), builtin: 'mods' }],
		lan: { enabled: true },
		play: {},
		battleList: { sort: 'relevance', mode: 'all' },
		chat: { muted: [] },
	} as unknown as Settings)
	seedSession({
		phase: 'ready',
		me: 'me',
		users: { me: user('me') },
		battles: { 1: battle() },
		myBattle: myBattle(),
	})
}

/** A press that would end the filming, and what it asks of whom. */
type Way = {
	/** The model it is drawn with; the store's lobby where there is none. */
	room?: (calls: Calls) => RoomModel
	view?: Component
	/** The button that opens the menu it is in. */
	opener?: string
	at: [where: string, name: string]
	/** The question, less what every one of them says. */
	asks: [doing: string, verb: string]
	does: string
}
const DRAFT = {
	servers: [newServer('lan')],
	lan: { enabled: true },
} as unknown as Settings

const WAYS: Record<string, Way> = {
	'the running game': {
		room: (calls) => watching(calls, { running: () => GAME }),
		at: ['.card-actions', 'Spectate the game'],
		asks: ['Spectating the game', 'spectate'],
		does: 'launch',
	},
	'the running game, playing': {
		room: (calls) =>
			watching(calls, { running: () => ({ ...GAME, playingWith: [] }) }),
		at: ['.card-actions', 'Play the game'],
		asks: ['Playing', 'play'],
		does: 'launch',
	},
	Play: {
		room: watching,
		at: ['.posture', 'Play'],
		asks: ['Playing', 'play'],
		does: 'takeSeat',
	},
	'Ready from watching': {
		room: watching,
		at: ['.posture', 'Ready'],
		asks: ['Getting ready', 'ready up'],
		does: 'takeSeat',
	},
	'Ready in a seat': {
		room: (calls) =>
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ intent: 'play' }),
				io: recordingIo(calls),
			}),
		at: ['.posture', 'Ready'],
		asks: ['Getting ready', 'ready up'],
		does: 'setReady',
	},
	'a team': {
		room: watching,
		at: ['.team .team-head', 'Join'],
		asks: ['Joining', 'join'],
		does: 'takeSeat',
	},
	'the queue': {
		room: (calls) =>
			watching(calls, {
				battle: () => battle({ members: ['me', 'bob'], queue: ['bob'] }),
				users: () => ({
					me: user('me', { battleStatus: status({ player: false }) }),
					bob: user('bob', { battleStatus: status({ player: false }) }),
				}),
			}),
		at: ['.watchers.queue .team-head', 'Join'],
		asks: ['Joining', 'join'],
		does: 'sayBattle',
	},
	'a vote to start': {
		room: (calls) =>
			fakeRoom({
				my: () => myBattle({ intent: 'ready' }),
				users: () => ({
					me: user('me', { battleStatus: status({ ready: true }) }),
				}),
				io: recordingIo(calls),
			}),
		at: ['.card-actions', 'Vote to start'],
		asks: ['Voting to start', 'vote'],
		does: 'sayBattle',
	},
	'a forced start': {
		room: (calls) => fakeRoom({ io: recordingIo(calls) }),
		at: ['.host-bar', 'Force start'],
		asks: ['Force starting', 'force start'],
		does: 'sayBattle',
	},
	'a yes to starting our game': {
		room: () => fakeRoom({ my: () => myBattle({ vote: VOTE }) }),
		at: ['.vote-cast', 'Yes 1/2'],
		asks: ['Voting yes', 'vote yes'],
		does: 'vote',
	},
	"a skirmish's seat": {
		room: (calls) => watching(calls, { caps: ALONE }),
		at: ['.posture', 'Play'],
		asks: ['Playing', 'play'],
		does: 'takeSeat',
	},
	"a skirmish's team": {
		room: (calls) => watching(calls, { caps: ALONE }),
		at: ['.team .team-head', 'Join'],
		asks: ['Joining', 'join'],
		does: 'takeSeat',
	},
	"a skirmish's Start": {
		room: (calls) => watching(calls, { caps: ALONE }),
		at: ['.card-actions', 'Start'],
		asks: ['Starting', 'start'],
		does: 'launch',
	},
	'a public host': {
		at: ['.seat', 'Host a public room'],
		asks: ['Hosting', 'host'],
		does: 'host_public',
	},
	'a private host': {
		at: ['.seat', 'Private room'],
		asks: ['Hosting', 'host'],
		does: 'request_private_host',
	},
	"the battle list's server": {
		view: BattleList,
		opener: 'Host battle',
		at: ['.host-menu', `on ${TEST_SERVER}`],
		asks: ['Hosting', 'host'],
		does: 'host_public',
	},
	"the battle list's autohost": {
		view: BattleList,
		opener: 'Choose where to host',
		at: ['.host-menu', 'US1 118 ms'],
		asks: ['Hosting', 'host'],
		does: 'host_public',
	},
	'the mods pane': {
		view: Mods,
		at: ['.mods-ways', 'Host a lobby'],
		asks: ['Hosting', 'host'],
		does: 'host_public',
	},
	"the lobby card's hosts": {
		view: () => <RoomHost server={TEST_SERVER} founder='Host[EU6][012]' />,
		opener: 'EU6',
		at: ['.host-menu', 'US1 118 ms'],
		asks: ['Hosting', 'host'],
		does: 'host_public',
	},
	"the lobby card's servers": {
		view: () => <RoomServer server='elsewhere' />,
		opener: 'elsewhere',
		at: ['.host-menu', TEST_SERVER],
		asks: ['Hosting', 'host'],
		does: 'host_public',
	},
	'the LAN form': {
		view: LanHostForm,
		at: ['form', 'Open the room'],
		asks: ['Hosting', 'host'],
		does: 'lan_host',
	},
	'the LAN card': {
		view: () => (
			<LanServerCard
				draft={DRAFT}
				setDraft={() => {}}
				settle={async () => void (await invoke('settled'))}
			/>
		),
		at: ['.server-actions', 'Host a room'],
		asks: ['Hosting', 'host'],
		does: 'settled',
	},
	'a replay': {
		view: () => (
			<p>
				<WatchButton
					step={null}
					disabled={false}
					onClick={() => void invoke('play_replay')}
				/>
			</p>
		),
		at: ['p', 'Watch'],
		asks: ['Watching a replay', 'watch'],
		does: 'play_replay',
	},
}

/** The page a way in is on, its menu open, and how often it was taken. */
async function wayIn({ room, view, opener, does }: Way) {
	if (!room) online()
	const calls: Calls = []
	const page = await open(room?.(calls) ?? fakeRoom(), view)
	if (opener)
		fireEvent.click(
			within(page.container).queryByRole('button', { name: opener }) ??
				within(page.container).getByText(opener),
		)
	await settle()
	const done = () =>
		calls.filter(([name]) => name === does).length + invoked(does)
	return { ...page, calls, done }
}

describe.each(Object.entries(WAYS))('%s', (_, way) => {
	test('looks as ever while filming, and a press only asks', async () => {
		const { container, press, words, done } = await wayIn(way)
		const idle = container.innerHTML
		void filmBattles(1, [])
		await settle()
		expect(container.innerHTML).toBe(idle)

		await press(...way.at)
		const [doing, verb] = way.asks
		expect(words()).toEqual([
			`${doing} pauses the Wrapped generation.`,
			`Pause generation and ${verb}`,
			'Not now',
		])
		expect(done()).toBe(0)
		expect(invoked('wrapped_film_cancel')).toBe(0)
	})

	test('the yes pauses the generation, then does it once', async () => {
		const { press, question, answer, done } = await wayIn(way)
		void filmBattles(1, [])
		await press(...way.at)
		// Rust is told, and the engines take a moment to go.
		cancel = async () => {}
		await answer(`Pause generation and ${way.asks[1]}`)
		expect(invoked('wrapped_film_cancel')).toBe(1)
		expect(done()).toBe(0)

		end()
		await settle()
		expect(filming().phase).toBe('idle')
		expect(done()).toBe(1)
		expect(question()).toBeNull()
		// Paused for this, it goes on when that is over.
		expect(goesOn()).not.toBeNull()
	})

	test('does it at the press while nothing is filmed', async () => {
		const { press, question, done } = await wayIn(way)
		await press(...way.at)
		expect(done()).toBe(1)
		expect(question()).toBeNull()
	})
})

/** A lobby being watched, its Play pressed while battles are filmed. */
async function questioned() {
	void filmBattles(1, [])
	const calls: Calls = []
	const page = await open(watching(calls))
	const play = page.button('.posture', 'Play')
	play.focus()
	fireEvent.click(play)
	return { ...page, calls, play }
}

test.each<[string, () => void]>([
	['Not now', () => fireEvent.click(screen.getByText('Not now'))],
	['Escape', () => fireEvent.keyDown(document.body, { key: 'Escape' })],
	['a press elsewhere', () => fireEvent.pointerDown(document.body)],
])('%s leaves it, with nothing sent and the filming on', async (_, leave) => {
	const { question, calls, play } = await questioned()
	expect(question()).not.toBeNull()
	leave()
	expect(question()).toBeNull()
	// Back where the keyboard was.
	expect(document.activeElement).toBe(play)
	await settle()
	expect(asked(calls)).toEqual([])
	expect(invoked('wrapped_film_cancel')).toBe(0)
	expect(filming().phase).toBe('busy')
})

test('it leaves with the filming it asks about, and is not back with the next', async () => {
	const { question, calls } = await questioned()
	end()
	await settle()
	expect(question()).toBeNull()
	void filmBattles(1, [])
	expect(question()).toBeNull()
	expect(asked(calls)).toEqual([])
})

test('the focus is on neither answer, so a second Enter gives none', async () => {
	const { question } = await questioned()
	expect(document.activeElement).toBe(question())
})

test('a filming that does not stop leaves it undone, and says why', async () => {
	const { words, answer, calls } = await questioned()
	cancel = () => Promise.reject(new Error('the engine is stuck'))
	await answer('Pause generation and play')
	expect(words()).toContain('the engine is stuck')
	expect(asked(calls)).toEqual([])

	// The answer can be given again.
	cancel = async () => end()
	await answer('Pause generation and play')
	expect(asked(calls).map(([name]) => name)).toEqual(['takeSeat'])
})

test('a yes taken back while the filming stops does nothing', async () => {
	const { answer, calls } = await questioned()
	cancel = async () => {}
	await answer('Pause generation and play')
	await answer('Not now')
	end()
	await settle()
	expect(filming().phase).toBe('idle')
	expect(asked(calls)).toEqual([])
	expect(goesOn()).not.toBeNull()
})

test('the menu it is asked from stays open behind it', async () => {
	const { container, press, question } = await wayIn(
		WAYS["the battle list's server"]!,
	)
	void filmBattles(1, [])
	await press('.host-menu', `on ${TEST_SERVER}`)
	fireEvent.pointerDown(question()!.querySelector('button')!)
	expect(container.querySelector('.host-menu')).not.toBeNull()
})

test('a team picked asks as well, and is the one we get', async () => {
	void filmBattles(1, [])
	const calls: Calls = []
	const { container, words, answer } = await open(watching(calls))
	const picker = container.querySelector('.seat select') as HTMLSelectElement
	expect(picker.disabled).toBe(false)
	fireEvent.change(picker, { target: { value: '1' } })
	expect(words()[0]).toBe('Joining pauses the Wrapped generation.')
	expect(picker.value).toBe('')

	await answer('Pause generation and join')
	expect(asked(calls)).toEqual([['takeSeat', [0, 1, false]]])
})

test('our row asks: its ready mark, and a drop on a team', async () => {
	void filmBattles(1, [])
	const calls: Calls = []
	const { container, words, answer } = await open(
		fakeRoom({ caps: SERVED, io: recordingIo(calls) }),
	)
	fireEvent.pointerDown(container.querySelector('.status-act')!, { button: 0 })
	fireEvent.pointerUp(window)
	expect(words()[0]).toBe('Getting ready pauses the Wrapped generation.')
	await answer('Not now')

	// The host stood us up while the row was held.
	await moveTo(watching(calls), { kind: 'me' }, 1)
	expect(words()[0]).toBe('Joining pauses the Wrapped generation.')
	expect(asked(calls)).toEqual([])
	await answer('Pause generation and join')
	expect(asked(calls).map(([name]) => name)).toEqual(['takeSeat'])
})

test("joining a game on somebody's ID asks as well", async () => {
	online()
	seedSession({
		phase: 'ready',
		me: 'me',
		users: {
			me: user('me'),
			alice: {
				...user('alice', { battleStatus: status() }),
				status: { ...user('alice').status, inGame: true },
			},
		},
		battles: { 1: battle({ members: ['me', 'alice'], bots: [bot('BARb')] }) },
		myBattle: myBattle(),
		gameRunning: { ...GAME, added: false },
	})
	void filmBattles(1, [])
	const { press, answer } = await open(fakeRoom(), () => null)
	showPlayerMenu('alice', new MouseEvent('contextmenu'))
	await press('.player-menu', 'joinas - share their ID')
	expect(invoked('say_battle')).toBe(0)
	await answer('Pause generation and join')
	expect(invoked('say_battle')).toBe(1)
})

test('a seat already held can be stepped back from without a question', async () => {
	void filmBattles(1, [])
	const calls: Calls = []
	const { press, question } = await open(
		fakeRoom({
			caps: SERVED,
			my: () => myBattle({ intent: 'ready' }),
			users: () => ({
				me: user('me', { battleStatus: status({ ready: true }) }),
			}),
			io: recordingIo(calls),
		}),
	)
	await press('.posture', 'Ready')
	expect(question()).toBeNull()
	expect(calls).toContainEqual(['setReady', [false]])
	expect(filming().phase).toBe('busy')
})

/** The settings of somebody who played last time, and plays by default. */
const PLAYS = {
	play: { joinAs: 'remember', lastWasPlayer: true },
} as unknown as Settings

test.each([
	['an online lobby', SERVED],
	['a LAN game of our own', lanCaps(() => true)],
	['a skirmish', ALONE],
])(
	'arriving in %s seats nobody while filming, and as ever after',
	async (_, caps) => {
		setSettingsSignal(PLAYS)
		void filmBattles(1, [])
		const calls: Calls = []
		const model = watching(calls, { caps })
		const { question } = await open(model)
		expect(question()).toBeNull()
		// Nor once the filming is stopped: that is no arrival.
		await pauseGeneration()
		await settle()
		expect(asked(calls)).toEqual([])
		expect(invoked('remember_played')).toBe(0)

		cleanup()
		leftRoom(TEST_SERVER)
		await open(model)
		expect(asked(calls).map(([name]) => name)).toEqual(['takeSeat'])
	},
)

test('a boss who watches starts the game for the others, and is asked before joining it', async () => {
	void filmBattles(1, [])
	const calls: Calls = []
	const [running, setRunning] = createSignal<GameRunningView | null>(null)
	const { press, question, words } = await open(
		watching(calls, { my: () => myBattle({ boss: 'me' }), running }),
	)
	await press('.card-actions', 'Start the game')
	expect(question()).toBeNull()
	expect(calls).toContainEqual(['sayBattle', ['!start']])

	// Our engine does not come up, so there is no launch to wait for.
	setRunning(GAME)
	await press('.card-actions', 'Spectate the game')
	expect(words()[0]).toBe('Spectating the game pauses the Wrapped generation.')
	expect(filming().phase).toBe('busy')
})

test('a yes to somebody else playing, and any no, is cast at once', async () => {
	void filmBattles(1, [])
	const vote = { my: () => myBattle({ vote: VOTE }) }
	const page = await open(watching([], vote))
	await page.press('.vote-cast', 'Yes 1/2')
	expect(page.question()).toBeNull()
	expect(invoked('vote')).toBe(1)

	cleanup()
	const seated = await open(fakeRoom(vote))
	await seated.press('.vote-cast', 'No 0/2')
	expect(seated.question()).toBeNull()
	expect(invoked('vote')).toBe(2)
})

test('a typed start is sent once, after the filming was stopped for it', async () => {
	void filmBattles(1, [])
	const calls: Calls = []
	const { words, question, answer, box, say } = await open(
		fakeRoom({ io: recordingIo(calls) }),
	)
	// A message goes out a line at a time, so any of its lines asks.
	await say('glhf\n!cv start')
	expect(words()).toEqual([
		'Sending this pauses the Wrapped generation.',
		'Pause generation and send',
		'Not now',
	])
	expect(asked(calls)).toEqual([])
	expect(box().value).toBe('glhf\n!cv start')

	await answer('Pause generation and send')
	expect(filming().phase).toBe('idle')
	expect(question()).toBeNull()
	expect(asked(calls)).toEqual([['sayBattle', ['glhf\n!cv start']]])
	expect(box().value).toBe('')
})

test('a typed start not sent stays in the box; other lines are sent as ever', async () => {
	void filmBattles(1, [])
	const calls: Calls = []
	const { question, answer, box, say } = await open(
		fakeRoom({ io: recordingIo(calls) }),
	)
	await say('!start')
	await answer('Not now')
	expect(box().value).toBe('!start')
	expect(document.activeElement).toBe(box())

	await say('one minute')
	expect(question()).toBeNull()
	expect(asked(calls)).toEqual([['sayBattle', ['one minute']]])
	expect(filming().phase).toBe('busy')
})

test('a typed start is sent as ever while nothing is filmed', async () => {
	const calls: Calls = []
	const { say } = await open(fakeRoom({ io: recordingIo(calls) }))
	await say('!start')
	expect(asked(calls)).toEqual([['sayBattle', ['!start']]])
})

test('a start typed on the chat page asks as well', async () => {
	online()
	void filmBattles(1, [])
	const { box, say, question } = await open(fakeRoom(), Chat)
	await say('!start')
	expect(question()).not.toBeNull()
	expect(box().value).toBe('!start')
	expect(invoked('say_battle')).toBe(0)
})
