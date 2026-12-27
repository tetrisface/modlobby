import { For, Show, createEffect, createSignal } from 'solid-js'
import type { BotView } from '../ipc/bindings/BotView'
import { api, describeError } from '../ipc/client'
import { ensureRoom, privateRoom, pushNotice } from '../store/chat'
import { lobby, mainServer, roomServer, roomSession } from '../store/lobby'
import { partyAct, visit } from '../store/party'
import { hideLeavers, showsLeavers } from '../store/settings'
import { isVsAi } from '../lib/battles'
import { asked, askedBy, partied } from '../lib/party'
import { isBoss } from '../lib/roster'
import { dismiss } from './dismiss'

/**
 * What you can do about a person, reachable from wherever their name appears.
 *
 * Until this existed, messaging, friending and ignoring were all things you
 * could only do by typing someone's name exactly — which is no use when the
 * name you want is `[Crd]XxStormKittyxX`.
 */

/**
 * Where a row may be sent, handed in by the room rather than worked out here.
 *
 * This menu knows about people, not about rooms: which teams exist, and what
 * moving somebody costs, are the room's questions -- and a skirmish answers
 * them differently from a room on the server. Absent where a row cannot move.
 */
export type Moves = {
	/** Ally team indices to offer, in the order the room draws them. */
	teams: number[]
	/** Where they are now, so it is not offered as somewhere to go. */
	on: number | null
	to: (allyTeam: number) => Promise<void>
}

/**
 * A resource bonus a row may be given, handed in by the room like `Moves`.
 * Apart from them because more people may ask for one: SPADS puts a seated
 * player's bonus to a vote, while only a boss moves other people's rows.
 */
export type Bonus = {
	set: (percent: number) => Promise<void>
	/** What the row has now, which the panel opens on. */
	now: number
}

type Target =
	| {
			kind: 'user'
			name: string
			/** The server they were seen on; the room's when not said. */
			server?: string
			moves?: Moves
			bonus?: Bonus
			x: number
			y: number
	  }
	/** One of our own AIs: what may be done about it, where it may be done. */
	| {
			kind: 'bot'
			bot: BotView
			remove: () => Promise<void>
			/** Opens what the AI is told about itself; absent where nothing is. */
			edit?: () => void
			moves?: Moves
			bonus?: Bonus
			x: number
			y: number
	  }
	/**
	 * A whole team: the same menu, run over everybody on it in turn.
	 *
	 * The rows are gathered by whoever opened it, already filtered to the ones
	 * we may act on -- which is the same question a single row asks, asked
	 * once per row.
	 */
	| {
			kind: 'team'
			/** `Team 2`: the heading, and what `name()` reads off a target. */
			name: string
			/** What the actions would touch, said under the heading. */
			holds: string
			moves?: Moves
			bonus?: Bonus
			/** Opens the Add AI sheet on this team. */
			addAi?: () => void
			/** Our own AIs on it, cleared in one go. */
			removeBots?: () => Promise<void>
			x: number
			y: number
	  }

const [openFor, setOpenFor] = createSignal<Target | null>(null)

/** Opens the menu for a name at the pointer. */
export function showPlayerMenu(
	name: string,
	event: MouseEvent,
	where: { moves?: Moves; bonus?: Bonus; server?: string } = {},
): void {
	event.preventDefault()
	event.stopPropagation()
	setOpenFor({
		kind: 'user',
		name,
		...where,
		x: event.clientX,
		y: event.clientY,
	})
}

/**
 * Opens the menu for an AI of ours at the pointer. Only ours: the server
 * refuses `REMOVEBOT` from anyone but the owner, the host and moderators, so
 * for another player's AI there would be nothing in the menu.
 */
export function showBotMenu(
	bot: BotView,
	remove: () => Promise<void>,
	event: MouseEvent,
	what: { moves?: Moves; bonus?: Bonus; edit?: () => void } = {},
): void {
	event.preventDefault()
	event.stopPropagation()
	setOpenFor({
		kind: 'bot',
		bot,
		remove,
		...what,
		x: event.clientX,
		y: event.clientY,
	})
}

/**
 * Opens the menu for a whole team at the pointer.
 *
 * `holds` says what the actions would touch -- `2 players · 3 AIs` -- because
 * a batch that names no size is one you have to count yourself.
 */
export function showTeamMenu(
	allyTeam: number,
	holds: string,
	event: MouseEvent,
	what: {
		moves?: Moves
		bonus?: Bonus
		addAi?: () => void
		removeBots?: () => Promise<void>
	} = {},
): void {
	event.preventDefault()
	event.stopPropagation()
	setOpenFor({
		kind: 'team',
		name: `Team ${allyTeam + 1}`,
		holds,
		...what,
		x: event.clientX,
		y: event.clientY,
	})
}

export function PlayerMenu() {
	/** Whether the menu shows the bonus panel in place of its entries. */
	const [picking, setPicking] = createSignal(false)
	const close = () => {
		setOpenFor(null)
		setPicking(false)
	}

	let root: HTMLDivElement | undefined

	// Any press elsewhere, or Escape, dismisses it — the usual bargain for
	// something that floats above everything. Only while it is open: the menu
	// is mounted for good, and the page's own Escape -- back to the game, back
	// to the battle list -- skips one that is already claimed.
	createEffect(() => {
		if (openFor()) dismiss(() => root, close)
	})

	/** A SPADS command, sent the way anyone would type it into the room. */
	const say = (command: string) => api.sayBattle(command)

	async function act(what: string, run: () => Promise<void>) {
		// Started before closing: an entry reads its target as it starts, and a
		// closed menu has no target left to read (a stale `<Show>` read).
		const running = run()
		close()
		try {
			await running
		} catch (error) {
			pushNotice('warning', `${what}: ${describeError(error)}`)
		}
	}

	return (
		<Show when={openFor()}>
			{(target) => {
				const bot = () => {
					const t = target()
					return t.kind === 'bot' ? t : undefined
				}
				const team = () => {
					const t = target()
					return t.kind === 'team' ? t : undefined
				}
				const name = () => {
					const t = target()
					return t.kind === 'bot' ? t.bot.name : t.name
				}
				/** Which server's person this is: a name means someone else elsewhere. */
				const server = () => {
					const t = target()
					return (
						(t.kind === 'user' ? t.server : undefined) ??
						roomServer() ??
						mainServer()
					)
				}
				const session = () => {
					const at = server()
					return at === undefined ? undefined : lobby.servers[at]
				}
				const isFriend = () =>
					session()?.friends.friends.includes(name()) ?? false
				const isIgnored = () =>
					session()?.friends.ignored.includes(name()) ?? false
				const isMe = () => name() === session()?.me

				const user = () => (bot() ? undefined : session()?.users[name()])
				/** Whether they are in the room we are in. */
				const together = () =>
					server() === roomServer() &&
					user()?.battleId !== null &&
					user()?.battleId === roomSession()?.myBattle?.id
				/**
				 * The room they are in, when it is one we can see and not the one we
				 * are already standing in — where they are is only news if it is
				 * somewhere else.
				 */
				const theirRoom = () => {
					const id = user()?.battleId
					if (id === null || id === undefined || together()) return undefined
					return session()?.battles[id]
				}

				/** Whether SPADS would take our word for it in this room. */
				const bossing = () => {
					const room = roomSession()
					return isBoss(room?.myBattle?.boss, room?.me)
				}
				/** Whether we sit in the room: a player may call SPADS votes. */
				const playing = () => {
					const room = roomSession()
					const me = room?.me
					if (!room || !me) return false
					return room.users[me]?.battleStatus?.player ?? false
				}
				/**
				 * Whether they left our room's running game with nobody on their ID
				 * since, in the room or not.
				 */
				const leftSeat = () =>
					server() === roomServer() &&
					(roomSession()?.gameRunning?.vacated.some(
						(seat) => seat.name === name(),
					) ??
						false)
				/**
				 * Whether SPADS would put us in the running game on their ID.
				 *
				 * Only while it has not put us in already -- we were not here at
				 * the start and have not connected since -- and only onto someone
				 * playing in it, or a seat somebody left. teiserver turns `!joinas
				 * <name>` into `!joinas spec`, and a vote for it too unless the room
				 * has AIs (`chat_lib.ex`), so it goes as a vote and only where there
				 * are.
				 */
				const sharesId = () => {
					const game = roomSession()?.gameRunning
					if (!game || game.added || bot() || isMe()) return false
					const hasAis = (roomSession()?.battles[game.id]?.bots.length ?? 0) > 0
					const them = user()
					const inTheGame =
						together() &&
						(them?.status.inGame ?? false) &&
						(them?.battleStatus?.player ?? false)
					return hasAis && (inTheGame || leftSeat())
				}

				/**
				 * `stay`: the entry opens something in the menu, so it stays.
				 * `title`: what it does, on hover, where the label cannot say.
				 * `waiting`: why it cannot be pressed yet, greyed with that on hover.
				 */
				type Entry = [
					string,
					() => Promise<void> | void,
					/** `after`: drawn right under that entry, where the menu has it. */
					{ stay?: boolean; title?: string; after?: string; waiting?: string }?,
				]

				/** Where a friendship with them stands, as the one thing to do next. */
				const friendship = (on: string): Entry => {
					const friends = session()?.friends
					if (isFriend())
						return [
							'Remove friend',
							() => api.friendAction(on, 'remove', name()),
						]
					if (friends?.requests.includes(name()))
						return [
							'Accept friend request',
							() => api.friendAction(on, 'accept', name()),
						]
					if (friends?.sent.includes(name()))
						return [
							'Request sent',
							() => {},
							{ waiting: 'Waiting on their answer' },
						]
					return ['Add friend', () => api.friendAction(on, 'request', name())]
				}

				/**
				 * What can be done about a party with them. Nothing where the
				 * server has no parties, and nothing an invitation cannot reach:
				 * the server asks only people who are online, never an autohost.
				 */
				const partying = (on: string): Entry[] => {
					const parties = session()?.parties
					const them = user()
					if (!parties || !them || them.status.bot) return []
					const theirs = askedBy(parties, name())
					const entries: Entry[] = theirs
						? [['Accept party invite', () => partyAct(on, 'accept', theirs.id)]]
						: []
					if (asked(parties, name()))
						entries.push([
							'Cancel party invite',
							() => partyAct(on, 'cancel', name()),
						])
					else if (!partied(parties, name(), session()?.me ?? null))
						entries.push([
							'Invite to party',
							() => partyAct(on, 'invite', name()),
						])
					return entries
				}

				/**
				 * Where this row can be sent, as words.
				 *
				 * The same rows a drag produces, said out loud: dragging is quicker
				 * once you know it is there, and nothing tells you that it is.
				 */
				const placings = (moves: Moves | undefined): Entry[] => {
					if (!moves) return []
					return moves.teams
						.filter((ally) => ally !== moves.on)
						.map((ally) => [`Move to team ${ally + 1}`, () => moves.to(ally)])
				}

				/** Where the room handed over a bonus, the way into its panel. */
				const bonusing = (): Entry[] =>
					openFor()?.bonus
						? [
								[
									'Bonus',
									() => {
										setPicking(true)
									},
									{ stay: true },
								],
							]
						: []

				const items = () => {
					const whole = team()
					if (whole) {
						const add = whole.addAi
						const clear = whole.removeBots
						return [
							...placings(openFor()?.moves),
							...bonusing(),
							...(add ? [['Add AI', add] as Entry] : []),
							...(clear ? [['Remove the AIs', clear] as Entry] : []),
						]
					}
					const ai = bot()
					if (ai) {
						const edit = ai.edit
						return [
							...placings(openFor()?.moves),
							...bonusing(),
							...(edit ? [['Edit', edit] as Entry] : []),
							['Remove', ai.remove] as Entry,
						]
					}
					const entries: Entry[] = [
						[
							'Message',
							() => {
								const at = server()
								if (at !== undefined) ensureRoom(privateRoom(at, name()))
								location.hash = '#/chat'
							},
						],
					]
					// In the same room, and it is ours to run: SPADS takes these as
					// chat, so they need nothing but the words a host would type.
					const alongside = together() && !isMe()
					// Through SPADS, as Chobby does: it rings as the bot, past ignore
					// lists, and says so in the room and the game, where a bare RING
					// is silent to us and dropped by an in-game Chobby.
					if (alongside) {
						entries.push(['Ring', () => say(`!ring ${name()}`)])
						entries.push(...placings(openFor()?.moves))
					}
					// Our own row too: the room hands one over only where it may be asked.
					entries.push(...bonusing())
					if (alongside && bossing()) {
						entries.push(['Move to spectators', () => say(`!spec ${name()}`)])
						entries.push(['Kick from the room', () => say(`!kick ${name()}`)])
					}
					const joinas = leftSeat()
						? 'joinas - take their seat'
						: 'joinas - share their ID'
					if (sharesId()) {
						const left = leftSeat()
						entries.push([
							joinas,
							() => say(`!cv joinas ${name()}`),
							{
								title:
									(left
										? 'Calls a vote to put you in the running game on the ID ' +
											'they left. '
										: 'Calls a vote to put you in the running game on their ID, ' +
											'playing their team alongside them. ') +
									'Launch only once SPADS says it is adding you: connecting ' +
									'before that makes you a spectator for the rest of the game.',
							},
						])
					}
					const running = roomSession()?.gameRunning
					const ours = running && roomSession()?.battles[running.id]
					if (leftSeat() && ours && showsLeavers(ours)) {
						entries.push([
							'Hide leavers',
							() => hideLeavers(ours),
							{
								after: joinas,
								title: `Stops drawing the players who left a running game in ${
									isVsAi(ours) ? 'PvE rooms' : 'other rooms'
								}. Settings brings them back.`,
							},
						])
					}
					// Yourself included: `!boss me` takes a room nobody runs, and
					// `!unboss me` hands it back. A boss's word is final, a player's
					// calls a vote, and a spectator's is refused (`commands_*.conf`).
					if (together() && (bossing() || playing())) {
						entries.push(
							isBoss(roomSession()?.myBattle?.boss, name())
								? ['Unboss', () => say(`!unboss ${name()}`)]
								: ['Boss', () => say(`!boss ${name()}`)],
						)
					}

					const room = theirRoom()
					if (room) {
						entries.push([
							'Go to their room',
							async () => {
								const at = server()
								if (at !== undefined) await visit(at, room)
							},
						])
					}
					if (isMe()) return entries
					const on = server()
					if (on === undefined) return entries
					entries.push(friendship(on))
					entries.push(...partying(on))
					entries.push(
						isIgnored()
							? [
									'Stop ignoring',
									() => api.friendAction(on, 'unignore', name()),
								]
							: ['Ignore', () => api.friendAction(on, 'ignore', name())],
					)
					return entries
				}

				/**
				 * One order, whoever the menu is for: a place you can learn once
				 * rather than a list that changes shape with what is on the row.
				 * Numeric, so `team 10` comes after `team 9` and not after `team 1`.
				 * An entry given `after` sits under that one instead.
				 */
				const sorted = () => {
					const all = items()
					const follows = (entry: Entry) =>
						all.some(([label]) => label === entry[2]?.after)
					return all
						.filter((entry) => !follows(entry))
						.sort(([a], [b]) =>
							a.localeCompare(b, undefined, { numeric: true }),
						)
						.flatMap((entry) => [
							entry,
							...all.filter((other) => other[2]?.after === entry[0]),
						])
				}

				return (
					<div
						ref={root}
						class='player-menu'
						style={{ left: `${target().x}px`, top: `${target().y}px` }}
					>
						{/* A person's row already says who, where, and at what rank. */}
						<Show when={bot() || team()}>
							<div class='player-menu-name'>{name()}</div>
						</Show>
						<Show when={bot()}>
							{(ai) => (
								<div class='player-menu-about muted'>
									{ai().bot.ai} · {ai().bot.owner}
								</div>
							)}
						</Show>
						<Show when={team()}>
							{(whole) => (
								<div class='player-menu-about muted'>{whole().holds}</div>
							)}
						</Show>
						<Show when={user()?.status.inGame || user()?.status.away}>
							<div class='player-menu-about'>
								<Show when={user()?.status.inGame}>
									<span class='chip warn'>in game</span>
								</Show>
								<Show when={user()?.status.away}>
									<span class='chip'>away</span>
								</Show>
							</div>
						</Show>
						<Show when={theirRoom()}>
							{(room) => (
								<div class='player-menu-about muted' title={room().title}>
									in {room().title}
								</div>
							)}
						</Show>
						<Show
							when={!picking()}
							fallback={
								<BonusPanel
									now={target().bonus?.now ?? 0}
									apply={(percent) => {
										// Taken before `act` closes the menu: once it has, the
										// target is gone and there is nothing to read it off.
										const bonus = target().bonus
										void act('bonus', async () => {
											await bonus?.set(percent)
										})
									}}
									cancel={close}
								/>
							}
						>
							<For each={sorted()}>
								{([label, run, how]) => (
									<button
										title={how?.waiting ?? how?.title}
										disabled={how?.waiting !== undefined}
										onClick={() =>
											how?.stay
												? void run()
												: void act(
														label.toLowerCase(),
														async () => void (await run()),
													)
										}
									>
										{label}
									</button>
								)}
							</For>
						</Show>
					</div>
				)
			}}
		</Show>
	)
}

/**
 * A resource bonus, to the percent, in the menu's place: 100% is double the
 * normal income, and SPADS takes nothing higher.
 */
function BonusPanel(props: {
	now: number
	apply: (percent: number) => void
	cancel: () => void
}) {
	const [value, setValue] = createSignal(props.now)
	const take = (text: string) => {
		const n = Number(text)
		if (Number.isFinite(n)) setValue(Math.max(0, Math.min(100, Math.round(n))))
	}
	return (
		<form
			class='bonus-pick'
			onSubmit={(event) => {
				event.preventDefault()
				props.apply(value())
			}}
		>
			<label>
				Bonus
				<input
					type='range'
					min={0}
					max={100}
					step={1}
					value={value()}
					onInput={(e) => take(e.currentTarget.value)}
				/>
				<input
					type='number'
					min={0}
					max={100}
					value={value()}
					onInput={(e) => take(e.currentTarget.value)}
				/>
				%
			</label>
			<div class='sheet-actions'>
				<button type='button' onClick={props.cancel}>
					Cancel
				</button>
				<button type='submit' class='primary'>
					Set
				</button>
			</div>
		</form>
	)
}
