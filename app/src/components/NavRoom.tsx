import { A } from '@solidjs/router'
import { Show } from 'solid-js'
import type { BattleView } from '../ipc/bindings/BattleView'
import type { VoteView } from '../ipc/bindings/VoteView'
import { TILES } from '../lib/maps'
import { tally } from '../lib/vote'
import type { Unread } from '../store/chat'
import { Glyph } from './icons'
import { MapPicture } from './MapPicture'

/** What the card cuts or leaves out, in the room page's own words. */
export function glance(b: BattleView, spectators: number): string {
	return `${b.title}\n${b.mapName}\n${b.playerCount} players · ${spectators} spectators`
}

/**
 * As much of a vote's command as a tooltip takes: a tweak runs to thousands of
 * characters without a break, and GTK crashes on a tooltip that wide.
 */
const COMMAND_SHOWN = 80

/**
 * The room you are in, as a nav item: a way there and a glance at it.
 *
 * The count is the battle list's, since that is where you came from: the
 * players over the seats, and the people watching where there are any. The
 * nav row measures itself, so the card growing by a count costs nothing
 * (`NavTabs`).
 *
 * What was said there unread is counted here rather than on the Chat tab, and
 * quietly: a lobby talks all the time. It brightens once a line names you.
 *
 * An open vote is marked beside the players rather than counted with the chat:
 * it is the lobby's business, and gone once it is settled.
 */
export function NavRoom(props: {
	battle: BattleView
	/** The people watching, the autohost left out; see `lib/battles`. */
	spectators: number
	unread: Unread
	/** The vote it is holding, if any. */
	vote: VoteView | null
	/** Whether we have a player's seat: most votes are only the players'. */
	seated: boolean
	/** The card's own element, for a row that measures what it holds. */
	ref?: HTMLAnchorElement | ((el: HTMLAnchorElement) => void)
}) {
	const title = () => {
		const { count } = props.unread
		const lines = [glance(props.battle, props.spectators)]
		if (props.vote)
			lines.push(`vote open: ${props.vote.command.slice(0, COMMAND_SHOWN)}`)
		if (count > 0) lines.push(`${count} unread in its chat`)
		return lines.join('\n')
	}
	return (
		<A href='/room' class='nav-room' title={title()} ref={props.ref}>
			<MapPicture
				class='nav-room-pic'
				mapName={props.battle.mapName}
				width={TILES.nav.width}
				height={TILES.nav.height}
			/>
			<span class='nav-room-text'>
				<span class='nav-room-title'>{props.battle.title}</span>
				<span class='nav-room-count'>
					{props.battle.playerCount}/{props.battle.maxPlayers}
					<Show when={props.spectators > 0}>
						<span class='nav-room-spectators'> +{props.spectators}</span>
					</Show>
					<Show when={props.vote}>
						{(vote) => (
							<span class='nav-room-vote' classList={{ ours: props.seated }}>
								<Glyph id='act-vote' />
								{tally(vote().yes, vote().yesNeeded)}
							</span>
						)}
					</Show>
					<Show when={props.unread.count > 0}>
						<span
							class='nav-room-unread'
							classList={{ named: props.unread.named }}
						>
							<Glyph id='act-chat' />
							{props.unread.count}
						</span>
					</Show>
				</span>
			</span>
		</A>
	)
}
