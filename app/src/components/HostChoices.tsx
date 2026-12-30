import { For, Show, createSignal, onMount } from 'solid-js'
import type { HostChoice } from '../ipc/bindings/HostChoice'
import { api, describeError } from '../ipc/client'
import { clusterLabel, pingLabel } from '../lib/hosting'
import { EngineButton } from './EngineButton'

/**
 * Where on `server` a lobby could be hosted: the clusters with a room free,
 * nearest first, each with its ping. Measured when the list opens.
 */
export function HostChoices(props: {
	server: string
	/** The cluster the lobby you are in runs on: marked, and not offered. */
	current?: string
	onPick: (cluster: string) => void
}) {
	const [choices, setChoices] = createSignal<HostChoice[]>()
	const [failed, setFailed] = createSignal<string>()
	onMount(async () => {
		try {
			setChoices(await api.hostChoices(props.server))
		} catch (error) {
			setFailed(describeError(error))
		}
	})

	return (
		<Show
			when={choices()}
			fallback={<span class='muted'>{failed() ?? 'measuring…'}</span>}
		>
			{(listed) => (
				<Show
					when={listed().length > 0}
					fallback={<span class='muted'>no free autohost right now</span>}
				>
					<For each={listed()}>
						{(choice) => (
							<EngineButton
								type='button'
								class='host-choice'
								verb='host'
								starts={choice.cluster !== props.current}
								disabled={choice.cluster === props.current}
								onClick={() => props.onPick(choice.cluster)}
							>
								<span>
									{clusterLabel(choice.cluster)}
									<Show when={choice.cluster === props.current}>
										<span class='muted'> · this lobby</span>
									</Show>
								</span>
								<span class='muted'>{pingLabel(choice.rttMs)}</span>
							</EngineButton>
						)}
					</For>
				</Show>
			)}
		</Show>
	)
}
