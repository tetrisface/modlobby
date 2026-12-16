import { describe, expect, it } from 'vitest'
import { createAnnouncer } from './friendRequests'

describe('announcing friend requests', () => {
	it('says each request once per server, however often the listing comes', () => {
		const said: string[][] = []
		const announce = createAnnouncer((server, names) =>
			said.push([server, ...names]),
		)
		// A login lists the friends before the requests, so an empty listing
		// comes first; a reconnect starts empty again.
		announce('bar', [])
		announce('bar', ['alice'])
		announce('bar', [])
		announce('bar', ['alice', 'bob'])
		announce('other', ['alice'])
		expect(said).toEqual([
			['bar', 'alice'],
			['bar', 'bob'],
			['other', 'alice'],
		])
	})
})
