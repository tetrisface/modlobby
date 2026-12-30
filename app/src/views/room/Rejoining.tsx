import { Show } from 'solid-js'
import { rejoining } from '../../store/resume'

/** What the room page shows while an update's restart is putting us back in. */
export function Rejoining() {
	return (
		<Show when={rejoining()}>
			{(lobby) => <p class='rejoining muted'>Rejoining {lobby().title}…</p>}
		</Show>
	)
}
