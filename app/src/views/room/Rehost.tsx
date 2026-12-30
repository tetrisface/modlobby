import { For, type JSX, Show, createEffect, createSignal } from 'solid-js'
import { EngineButton } from '../../components/EngineButton'
import { HostChoices } from '../../components/HostChoices'
import { dismiss, keepInView } from '../../components/dismiss'
import { api, describeError } from '../../ipc/client'
import { LAN } from '../../lan/lan'
import { clusterLabel, clusterOf } from '../../lib/hosting'
import { pushNotice } from '../../store/chat'
import { readyServers } from '../../store/lobby'
import { serverLabel } from '../../store/settings'

/**
 * Leaves this lobby for a new one of your own on `server`, in `cluster`
 * where one is named. The old lobby stays on screen until the host lets us
 * in, so the wait is said out loud.
 */
async function rehost(server: string, cluster?: string) {
	try {
		await api.hostPublic(server, cluster)
		pushNotice('info', 'took a lobby; opening it when the host answers')
	} catch (error) {
		pushNotice('warning', `host a lobby: ${describeError(error)}`)
	}
}

/**
 * A value of the room card that is also somewhere else to host: pressed, it
 * lists the alternatives, and a pick leaves this lobby for a new one there.
 */
function Rehost(props: {
	label: string
	value: string
	children: (close: () => void) => JSX.Element
}) {
	const [open, setOpen] = createSignal(false)
	let root: HTMLSpanElement | undefined
	createEffect(() => {
		if (open())
			dismiss(
				() => root,
				() => setOpen(false),
			)
	})
	return (
		<span class='host-pick' ref={root}>
			{props.label}{' '}
			<b
				class='chat-link'
				title='Leave and host a new lobby elsewhere'
				aria-expanded={open()}
				onClick={() => setOpen(!open())}
			>
				{props.value}
			</b>
			<Show when={open()}>
				<div class='popover host-menu' ref={keepInView}>
					<span class='muted'>Leave and host a new lobby on…</span>
					{props.children(() => setOpen(false))}
				</div>
			</Show>
		</span>
	)
}

/** The lobby's server, and the others you are logged in to, to host on instead. */
export function RoomServer(props: { server: string }) {
	const hostable = () => readyServers().filter((server) => server !== LAN)
	return (
		<Rehost label='Server' value={serverLabel(props.server)}>
			{(close) => (
				<For each={hostable()}>
					{(server) => (
						<EngineButton
							type='button'
							class='host-choice'
							verb='host'
							starts={server !== props.server}
							disabled={server === props.server}
							onClick={() => {
								close()
								void rehost(server)
							}}
						>
							<span>{serverLabel(server)}</span>
							<Show when={server === props.server}>
								<span class='muted'>this lobby</span>
							</Show>
						</EngineButton>
					)}
				</For>
			)}
		</Rehost>
	)
}

/** The cluster the lobby's autohost runs on, and the others with a room free. */
export function RoomHost(props: { server: string; founder: string }) {
	const cluster = () => clusterOf(props.founder)
	return (
		<Rehost label='Host' value={clusterLabel(cluster())}>
			{(close) => (
				<HostChoices
					server={props.server}
					current={cluster()}
					onPick={(picked) => {
						close()
						void rehost(props.server, picked)
					}}
				/>
			)}
		</Rehost>
	)
}
