import { MemoryRouter, Route, createMemoryHistory } from '@solidjs/router'
import { cleanup, render } from '@solidjs/testing-library'
import { createStore } from 'solid-js/store'
import { afterEach, describe, expect, test, vi } from 'vitest'
import type { BattleView } from '../ipc/bindings/BattleView'
import type { VoteView } from '../ipc/bindings/VoteView'
import { NavRoom, glance } from './NavRoom'

vi.mock('@tauri-apps/api/core', () => ({
	convertFileSrc: (path: string, scheme: string) =>
		`${scheme}://${encodeURIComponent(path)}`,
}))

const battle = (over: Partial<BattleView> = {}): BattleView => ({
	id: 7,
	founder: '[teh]host',
	ip: '',
	port: 0,
	maxPlayers: 16,
	passworded: false,
	locked: false,
	mapHash: '',
	mapName: 'Supreme Isthmus v2.1',
	engineName: '',
	engineVersion: '',
	title: 'EU 8v8 Rookies Only Please',
	gameName: '',
	members: [],
	spectatorCount: 3,
	playerCount: 12,
	layout: null,
	bots: [],
	startRects: [],
	queue: [],
	...over,
})

const vote = (over: Partial<VoteView> = {}): VoteView => ({
	command: 'set map Supreme Isthmus',
	by: 'Brisk',
	proposal: { type: 'other' },
	yes: 2,
	yesNeeded: 4,
	no: 0,
	noNeeded: 4,
	remainingSecs: 40,
	...over,
})

/** Lets a router transition reach the DOM. */
async function settle() {
	for (let turn = 0; turn < 8; turn++) await Promise.resolve()
}

/**
 * Mounted at `at`, fed a store node the way Layout feeds it a row of
 * `lobby.battles`. `A` refuses to render outside a router, so the card sits
 * under a memory router with its history set before the first render.
 */
function mount(
	at: string,
	b: BattleView,
	spectators = b.spectatorCount,
	unread = { count: 0, named: false },
	ask: { vote: VoteView | null; seated: boolean } = {
		vote: null,
		seated: false,
	},
) {
	const history = createMemoryHistory()
	history.set({ value: at })
	const [room, setRoom] = createStore(b)
	const rendered = render(() => (
		<MemoryRouter history={history}>
			<Route
				path='*'
				component={() => (
					<NavRoom
						battle={room}
						spectators={spectators}
						unread={unread}
						vote={ask.vote}
						seated={ask.seated}
					/>
				)}
			/>
		</MemoryRouter>
	))
	return { ...rendered, history, setRoom }
}

afterEach(cleanup)

describe('NavRoom', () => {
	test('shows the map, the title and the count in the list form', () => {
		const { container } = mount('/battles', battle())
		expect(
			container.querySelector('.nav-room-pic img')?.getAttribute('src'),
		).toBe('thumb://40x28%2FSupreme%20Isthmus%20v2.1')
		expect(container.querySelector('.nav-room-title')?.textContent).toBe(
			'EU 8v8 Rookies Only Please',
		)
		expect(container.querySelector('.nav-room-count')?.textContent).toBe(
			'12/16 +3',
		)
	})

	test('the DOM never cuts; the tooltip names the map and the whole title', () => {
		const long = battle({ title: 'x'.repeat(93), spectatorCount: 0 })
		const { container } = mount('/battles', long)
		const a = container.querySelector('a.nav-room') as HTMLAnchorElement
		expect(container.querySelector('.nav-room-title')?.textContent).toBe(
			long.title,
		)
		expect(a.title).toBe(glance(long, 0))
		expect(a.title).toContain('Supreme Isthmus v2.1')
		expect(a.title).toContain('12 players · 0 spectators')
	})

	test('nobody watching is said by saying nothing, not by +0', () => {
		const { container } = mount('/battles', battle({ spectatorCount: 0 }))
		expect(container.querySelector('.nav-room-count')?.textContent).toBe(
			'12/16',
		)
		expect(container.querySelector('.nav-room-spectators')).toBeNull()
	})

	test("the count shown is the one given, not the server's own", () => {
		// Three on the server's count, one of them the autohost.
		const { container } = mount('/battles', battle({ spectatorCount: 3 }), 2)
		expect(container.querySelector('.nav-room-count')?.textContent).toBe(
			'12/16 +2',
		)
		expect(
			(container.querySelector('a.nav-room') as HTMLAnchorElement).title,
		).toContain('12 players · 2 spectators')
	})

	test('what was said there unread is a count, louder once it names you', () => {
		const card = (count: number, named: boolean) =>
			mount('/battles', battle(), 3, { count, named }).container
		const mark = (container: HTMLElement) =>
			container.querySelector('.nav-room-unread')
		expect(mark(card(0, false))).toBeNull()
		const quiet = card(2, false)
		expect(mark(quiet)?.textContent).toBe('2')
		expect(mark(quiet)?.classList).not.toContain('named')
		expect(
			(quiet.querySelector('a.nav-room') as HTMLAnchorElement).title,
		).toContain('2 unread')
		expect(mark(card(2, true))?.classList).toContain('named')
	})

	test('an open vote shows how far yes has come, louder where we have a seat', () => {
		const mark = (open: VoteView | null, seated: boolean) =>
			mount('/battles', battle(), 3, undefined, {
				vote: open,
				seated,
			}).container.querySelector('.nav-room-vote')
		expect(mark(null, true)).toBeNull()
		expect(mark(vote(), true)?.textContent).toBe('2/4')
		expect(mark(vote(), true)?.classList).toContain('ours')
		expect(mark(vote(), false)?.classList).not.toContain('ours')
	})

	test('the tooltip says what the vote is for, but never a whole tweak', () => {
		// WebKitGTK crashes on a tooltip thousands of characters wide.
		const title = (command: string) =>
			(
				mount('/battles', battle(), 3, undefined, {
					vote: vote({ command }),
					seated: true,
				}).container.querySelector('a.nav-room') as HTMLAnchorElement
			).title
		expect(title('set map Supreme Isthmus')).toContain(
			'vote open: set map Supreme Isthmus',
		)
		const tweak = title(`bSet tweakdefs1 ${'QUJD'.repeat(4000)}`)
		expect(tweak).toContain('vote open: bSet tweakdefs1 QUJD')
		expect(tweak.length).toBeLessThan(250)
	})

	test('is the active link on the room page and its tweak page only', async () => {
		const { container, history } = mount('/room/tweaks', battle())
		expect(container.querySelector('a.nav-room.active')).not.toBeNull()
		history.set({ value: '/chat' })
		await settle()
		expect(container.querySelector('a.nav-room.active')).toBeNull()
	})

	test('a count ticking over changes the digits and nothing else', () => {
		const { container, setRoom } = mount('/room', battle())
		const before = container.querySelector('a.nav-room')
		setRoom('playerCount', 13)
		expect(container.querySelector('a.nav-room')).toBe(before)
		expect(container.querySelector('.nav-room-count')?.textContent).toBe(
			'13/16 +3',
		)
	})
})
