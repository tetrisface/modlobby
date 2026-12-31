import { HashRouter, Route } from '@solidjs/router'
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { PlayerMenu, showPlayerMenu } from '../components/PlayerMenu'
import { clearChat, privateRoom, pushLine } from '../store/chat'
import { emptyLobby, setLobby } from '../store/lobby'
import { TEST_SERVER, seedSession } from '../store/testing'
import { Chat } from './Chat'
import { user } from './room/fixture'

vi.mock('@tauri-apps/api/core', () => ({
	invoke: vi.fn(async () => null),
	convertFileSrc: (path: string) => path,
}))

/** A name with what an address has to escape in it. */
const ODD = '[A&B]alice+1'

beforeEach(() => {
	setLobby(emptyLobby())
	clearChat()
	const idle = { battleId: null, battleStatus: null }
	seedSession({
		phase: 'ready',
		me: 'me',
		users: {
			me: user('me', idle),
			bob: user('bob', idle),
			[ODD]: user(ODD, idle),
		},
	})
	// Unread, so it is what the page opens on when nobody was picked.
	pushLine({
		seq: 1,
		room: privateRoom(TEST_SERVER, 'bob'),
		from: 'bob',
		text: 'hi',
		kind: 'private',
		mention: false,
		at: 100,
	})
})

afterEach(() => {
	cleanup()
	history.replaceState(null, '', '#')
})

const settle = () => new Promise((done) => setTimeout(done, 20))

async function openAt(address: string) {
	history.replaceState(null, '', address)
	const { container } = render(() => (
		<>
			<HashRouter>
				<Route path='/room' component={() => <p>the lobby</p>} />
				<Route path='/chat' component={Chat} />
			</HashRouter>
			<PlayerMenu />
		</>
	))
	await settle()
	return () => container.querySelector('.chat-head h1')?.textContent
}

async function message(name: string) {
	showPlayerMenu(name, new MouseEvent('contextmenu'))
	fireEvent.click(await screen.findByText('Message'))
	await settle()
}

describe('Message, from the player menu', () => {
	test('opens the conversation with that player from another page', async () => {
		const opened = await openAt('#/room')
		await message(ODD)
		expect(opened()).toBe(ODD)
	})

	test('opens it with the chat already on another conversation', async () => {
		const opened = await openAt('#/chat')
		expect(opened()).toBe('bob')
		await message(ODD)
		expect(opened()).toBe(ODD)
		await message('bob')
		expect(opened()).toBe('bob')
	})
})

test('the Chat tab, pressed in the chat, stays on the open conversation', async () => {
	const opened = await openAt('#/chat')
	await message(ODD)
	location.hash = '#/chat'
	await settle()
	expect(opened()).toBe(ODD)
	expect(new URLSearchParams(location.hash.split('?')[1]).get('room')).toBe(
		privateRoom(TEST_SERVER, ODD),
	)
})
