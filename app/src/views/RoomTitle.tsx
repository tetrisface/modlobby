import { Show, createSignal } from 'solid-js'
import { ActionCell, CellButton } from '../components/ActionCell'
import { Ask } from '../components/Ask'

/**
 * The tags teiserver puts after a room's name, each after ` | `. Only these
 * go: a name may hold a ` | ` of its own (`lobby_lib.ex` `name_chars_valid?`).
 */
const TAGS = [
	// SPADS's teaser (`barmanager.py` `buildBattleTeaser`).
	'(?:FFA|Duel|Team|Coop|Custom) vs (?:AI|Raptors|Scavengers)',
	String.raw`FFA|Duel|Coop|Tourney|\d+(?:v\d+)*`,
	// The lobby's own restrictions (`lobby_server.ex` `generate_name`).
	String.raw`(?:Max|Min) (?:chev|rating): \d+|Chev between: \d+ - \d+`,
	String.raw`Rating: \d+-\d+|Unranked|Quantum`,
]
const TRAILING_TAGS = new RegExp(String.raw`(?: \| (?:${TAGS.join('|')}))+$`)

/** The name `!rename` sets, which the server tags again after renaming. */
export function baseTitle(title: string): string {
	return title.replace(TRAILING_TAGS, '')
}

/**
 * The room's name, with a pen beside it in the tweak slots' look.
 *
 * Renaming is what Chobby does when its title button is pressed: `!rename`,
 * a SPADS command sent as chat. The pen is drawn only when `canRename` says
 * the command would be taken rather than refused.
 */
export function RoomTitle(props: {
	title: string
	canRename: boolean
	onRename: (name: string) => void
}) {
	const [asking, setAsking] = createSignal(false)
	const base = () => baseTitle(props.title)

	return (
		<div class='room-title'>
			<h1 title={props.title}>{props.title}</h1>
			<Show when={props.canRename}>
				<ActionCell>
					<CellButton
						icon='act-pen'
						title='Rename room'
						onClick={() => setAsking(true)}
					/>
				</ActionCell>
			</Show>
			<Show when={asking()}>
				<Ask
					title='Rename room'
					initial={base()}
					confirm='Rename'
					onCancel={() => setAsking(false)}
					onAnswer={(name) => {
						setAsking(false)
						if (name !== base()) props.onRename(name)
					}}
				/>
			</Show>
		</div>
	)
}
