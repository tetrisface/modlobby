import { createMemo, createSignal, onCleanup } from 'solid-js'
import { api, describeError } from '../ipc/client'
import { pushNotice } from '../store/chat'
import { type Player, barPlayer, visitWrapped } from '../store/wrapped'
import { WrappedPanel } from './WrappedPanel'

const same = (a: Player | null, b: Player | null) =>
	a?.account === b?.account && a?.name === b?.name

export function Wrapped() {
	onCleanup(visitWrapped())
	const [watching, setWatching] = createSignal(false)
	// A dropped connection does not take away a film that is playing.
	const player = createMemo<Player | null>(
		(held) => barPlayer() ?? held,
		null,
		{
			equals: same,
		},
	)

	async function watch(gameId: string) {
		setWatching(true)
		try {
			await api.playRemoteReplay(gameId)
		} catch (error) {
			pushNotice('warning', describeError(error))
		} finally {
			setWatching(false)
		}
	}

	return <WrappedPanel player={player()} watch={watch} watching={watching()} />
}
