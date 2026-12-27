import { For, Show, createEffect, createMemo, createSignal, on } from 'solid-js'
import { raise } from '../ipc/alerts'
import type { Whereabouts } from '../lib/party'
import {
	arrivals,
	friendsToAsk,
	listed,
	matchesToAsk,
	oursAmong,
	placeOf,
	whereabouts,
} from '../lib/party'
import { lobby, mainServer, sessions } from '../store/lobby'
import { partyAct, visit } from '../store/party'
import { serverLabel } from '../store/settings'
import { dismiss } from './dismiss'
import { Flag, Glyph, RankIcon } from './icons'
import { showPlayerMenu } from './PlayerMenu'
import { Select } from './Select'

/** How many friends get a chip of their own; the rest fold into a dropdown. */
const CHIPS = 10

/**
 * Your party, in the corner beside your name: a mark while there is none, a
 * count while there is one, and behind it who is in it, where each of them
 * is, and who else to ask.
 *
 * Drawn only where a server has parties, which are teiserver's. There is no
 * making an empty one: a party starts with its first invitation, from here or
 * from anybody's name.
 */
export function NavParty() {
	/** Every server logged in to that has parties, in the settings' order. */
	const held = createMemo(
		() =>
			sessions()
				.filter(
					([, session]) =>
						session.phase === 'ready' && session.parties !== null,
				)
				.map(([server]) => server),
		[],
		{ equals: (a, b) => a.join() === b.join() },
	)
	const parties = () => held().map((server) => lobby.servers[server]?.parties)
	const count = () =>
		parties().reduce(
			(sum, there) => sum + (there?.mine?.members.length ?? 0),
			0,
		)
	const waiting = () =>
		parties().reduce((sum, there) => sum + (there?.invites.length ?? 0), 0)
	const title = () => {
		const asks =
			waiting() > 0
				? ` · ${waiting()} invitation${waiting() > 1 ? 's' : ''}`
				: ''
		const names = parties().flatMap((there) => there?.mine?.members ?? [])
		return (names.length > 0 ? `Your party: ${listed(names)}` : 'Party') + asks
	}

	/**
	 * The servers the panel is about: each with a party of ours or one asking
	 * us in. With none anywhere, the one the lobby means, which is where a
	 * party would start; another server's starts from a name on it.
	 */
	const shown = () => {
		const busy = held().filter((server) => {
			const there = lobby.servers[server]?.parties
			return there?.mine || there?.invites.length
		})
		if (busy.length > 0) return busy
		const main = mainServer()
		return main !== undefined && held().includes(main)
			? [main]
			: held().slice(0, 1)
	}

	const [open, setOpen] = createSignal(false)
	let root: HTMLDivElement | undefined
	createEffect(() => {
		if (open())
			dismiss(
				() => root,
				() => setOpen(false),
			)
	})

	return (
		<Show when={held().length > 0}>
			<div class='nav-party' ref={root}>
				<For each={held()}>{(server) => <Following server={server} />}</For>
				<button
					type='button'
					class='party-chip'
					classList={{ on: count() > 0 }}
					aria-label={title()}
					aria-expanded={open()}
					title={title()}
					onClick={() => setOpen(!open())}
				>
					<Glyph id='mark-friends' />
					<Show when={count() > 0}>
						<span class='party-count'>{count()}</span>
					</Show>
					<Show when={waiting() > 0}>
						<span class='badge named'>{waiting()}</span>
					</Show>
				</button>
				<Show when={open()}>
					<div class='popover party-panel'>
						<For each={shown()}>
							{(server) => (
								<PartyOn server={server} tagged={held().length > 1} />
							)}
						</For>
					</div>
				</Show>
			</div>
		</Show>
	)
}

/**
 * Says where the party went: the first of ours to walk into a lobby we are
 * not in, with the way there for as long as it leads to someone of ours. Not
 * what was so when the page opened, which is on the panel; only what changes
 * while it is.
 */
function Following(props: { server: string }) {
	const session = () => lobby.servers[props.server]
	const where = createMemo<Whereabouts>(
		() =>
			whereabouts(
				session()?.parties?.mine,
				session()?.me ?? null,
				session()?.users ?? {},
			),
		{},
		{ equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
	)
	createEffect(
		on(where, (now, before) => {
			const held = session()
			// The first look has nothing before it to have changed from.
			if (!held || before === undefined) return
			const mine = held.myBattle?.id ?? null
			for (const { battle, names } of arrivals(before, now, mine)) {
				const room = held.battles[battle]
				if (!room) continue
				const are = names.length > 1 ? 'are' : 'is'
				void raise('party', `${listed(names)} ${are} in ${room.title}`, {
					server: props.server,
					action: {
						label: 'Join',
						run: () => void visit(props.server, room),
						still: () => leadsToOurs(props.server, battle),
					},
				})
			}
		}),
	)
	return null
}

/** Whether a lobby holds someone of ours and not us: worth a way there. */
function leadsToOurs(server: string, battle: number): boolean {
	const session = lobby.servers[server]
	const room = session?.battles[battle]
	return (
		room !== undefined &&
		session?.myBattle?.id !== battle &&
		oursAmong(session?.parties, session?.me ?? null, room.members).length > 0
	)
}

/** One server's parties: who asks us in, ours, and who else to ask. */
function PartyOn(props: { server: string; tagged: boolean }) {
	const session = () => lobby.servers[props.server]
	const parties = () => session()?.parties ?? null
	const mine = () => parties()?.mine ?? null
	const me = () => session()?.me ?? null
	const friendList = () => session()?.friends.friends ?? []

	const [typed, setTyped] = createSignal('')
	const friends = createMemo(() =>
		friendsToAsk(friendList(), session()?.users ?? {}, parties(), me()),
	)
	const found = createMemo(() =>
		matchesToAsk(
			typed(),
			session()?.users ?? {},
			friendList(),
			parties(),
			me(),
		),
	)
	const invite = (name: string) => {
		setTyped('')
		void partyAct(props.server, 'invite', name)
	}

	return (
		<section class='party-on'>
			<Show when={props.tagged}>
				<div class='party-server'>{serverLabel(props.server)}</div>
			</Show>

			<For each={parties()?.invites ?? []}>
				{(party) => (
					<div class='party-asks'>
						<span class='party-asks-who'>
							<b>{listed(party.members)}</b> invited you
						</span>
						<button
							type='button'
							class='primary'
							title={mine() ? 'Leaves your party for theirs' : undefined}
							onClick={() => void partyAct(props.server, 'accept', party.id)}
						>
							Accept
						</button>
						<button
							type='button'
							onClick={() => void partyAct(props.server, 'decline', party.id)}
						>
							Decline
						</button>
					</div>
				)}
			</For>

			<Show when={!mine() && !parties()?.invites.length}>
				<p class='party-note'>
					Party up, and the balance tries to keep you on one team.
				</p>
			</Show>
			<Show when={mine()}>
				{(party) => (
					<>
						<div class='party-head'>
							<span class='filter-label'>Your party</span>
							<span class='party-size'>{party().members.length}</span>
							<button
								type='button'
								class='link'
								onClick={() => void partyAct(props.server, 'leave')}
							>
								Leave
							</button>
						</div>
						<For each={party().members}>
							{(name) => <Member server={props.server} name={name} />}
						</For>
						<For each={party().invited}>
							{(name) => <Member server={props.server} name={name} invited />}
						</For>
					</>
				)}
			</Show>

			<div class='party-head'>
				<span class='filter-label'>{mine() ? 'Invite' : 'Start a party'}</span>
			</div>
			<Show when={friends().length > 0}>
				<div class='chips party-friends'>
					<For each={friends().slice(0, CHIPS)}>
						{(name) => (
							<button
								type='button'
								class='chip-choice'
								title={`Invite ${name}`}
								onClick={() => invite(name)}
							>
								{name}
							</button>
						)}
					</For>
					<Show when={friends().length > CHIPS}>
						<Select
							aria-label='More friends'
							value=''
							onChange={(event) => {
								const name = event.currentTarget.value
								event.currentTarget.value = ''
								if (name) invite(name)
							}}
						>
							<option value=''>More friends</option>
							<For each={friends().slice(CHIPS)}>
								{(name) => <option value={name}>{name}</option>}
							</For>
						</Select>
					</Show>
				</div>
			</Show>
			{/* Everyone online is in the store already, so asking someone who is
          no friend is a filter and a press, not a name typed exactly. */}
			<form
				class='party-ask'
				onSubmit={(event) => {
					event.preventDefault()
					const first = found()[0]
					if (first) invite(first)
				}}
			>
				<input
					class='party-find'
					placeholder='Invite by name'
					aria-label='Invite by name'
					value={typed()}
					onInput={(event) => setTyped(event.currentTarget.value)}
				/>
				<Show when={found().length > 0}>
					<div class='party-found'>
						<For each={found()}>
							{(name) => (
								<button type='button' onClick={() => invite(name)}>
									{name}
								</button>
							)}
						</For>
					</div>
				</Show>
			</form>
		</section>
	)
}

/** One of ours, or someone asked in: who, and where they are. */
function Member(props: { server: string; name: string; invited?: boolean }) {
	const session = () => lobby.servers[props.server]
	const user = () => session()?.users[props.name]
	const isMe = () => props.name === session()?.me
	const place = () =>
		placeOf(user(), session()?.battles ?? {}, session()?.myBattle?.id ?? null)
	/** The lobby they are in, when it is another than ours. */
	const elsewhere = () => {
		const at = place()
		return at.kind === 'lobby' ? at.battle : undefined
	}
	const playing = () => !props.invited && (user()?.status.inGame ?? false)
	const where = () => {
		if (props.invited) return 'invited'
		if (isMe()) return 'you'
		if (place().kind === 'here') return 'here'
		const room = elsewhere()
		if (room) return room.title
		return user()?.status.away ? 'away' : 'not in a lobby'
	}

	return (
		<div class='party-row' classList={{ asked: props.invited }}>
			<Show
				when={user()}
				fallback={
					<>
						<span />
						<span />
					</>
				}
			>
				{(known) => (
					<>
						<Flag country={known().country} />
						<RankIcon status={known().status} />
					</>
				)}
			</Show>
			<button
				type='button'
				class='pname'
				classList={{
					me: isMe(),
					friend: session()?.friends.friends.includes(props.name),
				}}
				onClick={(event) =>
					showPlayerMenu(props.name, event, { server: props.server })
				}
			>
				{props.name}
			</button>
			<span
				class='party-where'
				title={playing() ? `${where()} · in a game` : elsewhere()?.title}
			>
				<Show when={playing()}>
					<svg class='icon status ingame' aria-hidden='true'>
						<use href='#st-swords' />
					</svg>
				</Show>
				<span class='party-place'>{where()}</span>
			</span>
			<Show when={props.invited}>
				<button
					type='button'
					class='link'
					title='Take the invitation back'
					onClick={() => void partyAct(props.server, 'cancel', props.name)}
				>
					Cancel
				</button>
			</Show>
			<Show when={props.invited ? undefined : elsewhere()}>
				{(room) => (
					<button
						type='button'
						title={`Join ${room().title}`}
						onClick={() => void visit(props.server, room())}
					>
						Join
					</button>
				)}
			</Show>
		</div>
	)
}
