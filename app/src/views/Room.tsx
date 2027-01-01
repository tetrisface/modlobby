import { Select } from '../components/Select'
import { useNavigate } from '@solidjs/router'
import {
	For,
	Index,
	Match,
	Show,
	Switch,
	createEffect,
	createMemo,
	createResource,
	createSignal,
	onCleanup,
} from 'solid-js'
import { ChatText, createEntries } from '../components/ChatText'
import { Composer } from '../components/Composer'
import {
	EngineButton,
	type Verb,
	askFirst,
	generating,
} from '../components/EngineButton'
import { GameActions } from '../components/GameActions'
import { ContentChip } from '../components/ContentChip'
import { ModsChip } from '../components/ModsChip'
import { GetEngine } from '../components/GetEngine'
import { MapEditor } from '../components/MapEditor'
import {
	MapPicker,
	VersionPicker,
	gameLabel,
	installed,
	picked,
	published,
} from '../components/MapPicker'
import { BotOptions } from '../components/BotOptions'
import { MapPicture } from '../components/MapPicture'
import { showPlayerMenu, showTeamMenu } from '../components/PlayerMenu'
import type { Bonus, Moves } from '../components/PlayerMenu'
import {
	BotRow,
	EmptySeat,
	GhostRow,
	GuessedRow,
	PlayerRow,
	RatingHead,
} from '../components/PlayerRow'
import { ResizeHandle } from '../components/ResizeHandle'
import { Glyph, SyncIcon } from '../components/icons'
import type { BattleView } from '../ipc/bindings/BattleView'
import type { BotView } from '../ipc/bindings/BotView'
import type { ChatLine } from '../ipc/bindings/ChatLine'
import type { DownloadStatus } from '../ipc/bindings/DownloadStatus'
import type { StartRectView } from '../ipc/bindings/StartRectView'
import { api, describeError } from '../ipc/client'
import { clock } from '../lib/age'
import { layoutLabel, spectators } from '../lib/battles'
import { boxSignature, centre, outline } from '../lib/boxes'
import { createCatalogue } from '../lib/catalogue'
import {
	SKIRMISH_COMMANDS,
	SPADS_COMMANDS,
	settingKeys,
	type Vocabulary,
} from '../lib/compose'
import { downloadFraction } from '../lib/download'
import { followLog } from '../lib/follow'
import { isTable } from '../lib/hostTable'
import { TILES, mapFacts, mapSiteName } from '../lib/maps'
import {
	type Roster,
	arrange,
	emptySeats,
	freeTeam,
	isBoss,
	isGameMode,
	filled,
	unusedBotName,
	teamRows,
	type Team,
} from '../lib/roster'
import {
	dragHeight,
	localStore,
	readWidth,
	splitBounds,
	writeWidth,
} from '../lib/resize'
import { unclaimedEscape } from '../lib/overlay'
import { stopwatch } from '../lib/running'
import { losStrength, markOf } from '../lib/lava/display'
import { createLavaRoom, memberOf } from '../lib/lava/room'
import { readSkills, teamSkill, type Skill } from '../lib/skill'
import { refusedBySandbox } from '../lib/sandbox'
import { chat, pushNotice, watchRoom } from '../store/chat'
import { joinMilestone } from '../store/join'
import { lobby, roomServer, roomSession, severalServers } from '../store/lobby'
import { LAUNCH_WAIT_MS, launching } from '../store/launch'
import { over } from '../store/overlay'
import { settings, showsLeavers } from '../store/settings'
import { HostBar } from './HostBar'
import { PveScore } from './PveScore'
import { LavaPanel, TeamMeans } from './room/LavaPanel'
import { RoomTitle } from './RoomTitle'
import { useRoom, type RoomModel } from './room/model'
import { RosterRuler, UNMEASURED, teamColumns } from './room/Columns'
import { WatcherStack } from './room/Watchers'
import { Welcome } from './room/Welcome'
import { RoomHost, RoomServer } from './room/Rehost'
import { readiness } from './room/readiness'
import { isSeated, putsUsInGame } from './room/starts'
import { dragging } from '../lib/drag'
import { Seat, canAddAi, showAddAi, sitOn, standUp } from './Seat'
import {
	bonusable,
	bossing,
	movable,
	moveTo,
	unheard,
	setBonus,
	type Target,
} from './room/move'
import { hostsMods } from '../lib/mutators'
import { Setup } from './Setup'
import { VoteBar } from './VoteBar'

/** `startpostype`, by the names Chobby gives the three. */
const START_POS = [
	{ id: 2, label: 'In the boxes' },
	{ id: 0, label: "The map's own" },
	{ id: 1, label: 'Random' },
]

/** Where the roster's dragged height is remembered. */
const CAP_KEY = 'modlobby.rosterHeight'
/** The least a dragged roster keeps: its headers and a row or two. */
const ROSTER_MIN = 64

/**
 * SPADS refusing a start, with why, and the bypass it names when `!forceStart`
 * would make it anyway: uneven teams, an unbalanced room, unfixed colours, no
 * start boxes (`spads.pl:5540-5628`).
 */
const REFUSED = /Unable to start game, (.+?)( - use !forceStart to bypass)?$/

/** `alice, bob, and carol`. */
const NAMES = new Intl.ListFormat('en', { type: 'conjunction' })

export function Room() {
	const navigate = useNavigate()
	const room = useRoom()

	const battle = createMemo(room.battle)
	const lines = () => chat.rooms[room.log] ?? []
	const entries = createEntries(lines)
	// The log is on screen here, so it is read here.
	createEffect(() => onCleanup(watchRoom(room.log)))

	const friends = createMemo(() => new Set(roomSession()?.friends.friends))
	const isFriend = (name: string) => friends().has(name)
	/** Who is in our party, us among them: a server's room only has any. */
	const party = createMemo(() => new Set(roomSession()?.parties?.mine?.members))
	/** The mark is the others': our own row says who we are already. */
	const isPartied = (name: string) => name !== room.me() && party().has(name)

	/** SPADS keys its player tags by lowercased name. */
	const skills = createMemo(() => readSkills(room.my()?.scriptTags))
	const skillOf = (name: string): Skill | null =>
		skills()[name.toLowerCase()] ?? null

	/**
	 * lavabalance's ratings, where this is a lava room. Asked again when who is
	 * here, who bosses, or the room's tweaks change, and when a game starts or
	 * ends; only an online room has accounts to rate, so any other room is never
	 * asked about.
	 */
	const lava = createLavaRoom(
		() => {
			const tweaks = Object.entries(room.my()?.scriptTags ?? {})
				.filter(([key]) => key.startsWith('game/modoptions/tweak'))
				.map(([key, value]) => `${key}:${value.length}`)
			return [
				room.my()?.boss ?? '',
				room.my()?.gameRoster?.seats ? 'started' : '',
				...(battle()?.members ?? []),
				...tweaks,
			].join('|')
		},
		() => (room.caps.spads ? api.lavaRoom() : Promise.resolve(null)),
	)
	/** A row's LOS mark; `undefined` outside a lava room keeps the row as it was. */
	const lavaOf = (name: string) => {
		const here = lava()
		return here ? markOf(memberOf(here, name), here.checkedAt) : undefined
	}
	/** What the roster is ordered by: LOS in a lava room, which is balanced on it. */
	const strengthOf = (name: string) => {
		const here = lava()
		return here ? losStrength(memberOf(here, name)) : skillOf(name)
	}

	/** Who left the running game, where Settings draws them for this room. */
	const leavers = (b: BattleView) =>
		showsLeavers(b) ? (room.running()?.vacated ?? []) : []
	const occupants = createMemo((): Roster => {
		const b = battle()
		if (!b)
			return {
				teams: [],
				queue: [],
				spectators: [],
				pending: [],
				spectatorCount: 0,
				leavers: [],
			}
		return arrange(b, room.users(), room.me(), strengthOf, leavers(b))
	})

	/**
	 * What SPADS lets us ask of the room: a boss says, a player proposes, and a
	 * spectator is refused (`[start]` and `[rename]` in BAR's `commands.conf`
	 * and `BarManagerCmd.conf` both give a spectator no vote). Nothing where
	 * there is no host to ask.
	 */
	const standing = createMemo((): 'boss' | 'player' | null => {
		if (!room.caps.spads) return null
		const me = room.me()
		if (me === null) return null
		if (isBoss(room.my()?.boss, me)) return 'boss'
		const seated = room.users()[me]?.battleStatus?.player ?? false
		return seated ? 'player' : null
	})

	/**
	 * `3 / 8`: the seats a team has filled, over the size the room gives a
	 * team where it has given one. The size is the room's cap, not its roll
	 * call -- an event host sets it to 100 to mean "no limit".
	 */
	const seats = (team: Team): string => {
		const size = battle()?.layout?.teamSize
		// A lava room's rating columns are named where the size would stand.
		return size === undefined || lava()
			? String(filled(team))
			: `${filled(team)} / ${size}`
	}
	const seatsTitle = (team: Team): string | undefined => {
		const size = battle()?.layout?.teamSize
		return size === undefined
			? undefined
			: `${filled(team)} of ${size} seats taken`
	}

	// A room has a name because it is listed for other people to read. Where
	// it is not listed there is nobody to name it for, so the pen stays away
	// rather than offering to change a label only you will ever see. Not
	// drawing it beats a silent refusal.
	const canRename = () => standing() !== null

	/** How much readying up asks of us here; see `readiness`. */
	const tier = createMemo(() => readiness(room))

	/** The last room line before we asked the host to start; null when we have not. */
	const [startAsked, setStartAsked] = createSignal<number | null>(null)
	/**
	 * A start we said ourselves, drawn as pressed -- its label, striped -- until
	 * the game has a window, so the button does not change under the click.
	 */
	const [pressed, setPressed] = createSignal<{
		label: string
		at: number
	} | null>(null)
	const askToStart = (line: string, label: string | null) => {
		setStartAsked(lines().at(-1)?.seq ?? -1)
		if (label !== null) setPressed({ label, at: Date.now() })
		return send(line)
	}
	/**
	 * The host's last refusal of the start we asked for, and whether
	 * `!forceStart` gets past it. A game starting is the end of that start.
	 */
	const refusal = createMemo(() => {
		const after = startAsked()
		if (after === null) return null
		const founder = battle()?.founder
		const found = lines()
			.filter((line) => line.seq > after && line.from === founder)
			.map((line) => REFUSED.exec(line.text))
			.filter((match) => match !== null)
			.at(-1)
		return found ? { why: found[1], forceable: found[2] !== undefined } : null
	})
	const forceable = () => {
		const refused = refusal()
		return refused?.forceable ? refused.why : null
	}
	createEffect(() => {
		if (room.running() !== null) setStartAsked(null)
	})

	/**
	 * The start button, by standing. The boss says `!start`; a player calls
	 * the vote by name, as Chobby does (`Interface:StartBattle`), so the room
	 * reads what was asked rather than an auto-callvote's rewording of it.
	 *
	 * Anyone seated and not ready, the boss included, is asked to ready up
	 * first: SPADS refuses a start, and a start vote, while a player is not.
	 * `ready` marks the one action that works without the game here, since
	 * readying while downloading is allowed.
	 */
	const startAction = createMemo(() => {
		if (!room.caps.plays) return null
		const why = tier()
		if (why === 'asked' || why === 'waiting') {
			// The seat bar's Ready toggle, drawn again where the eye lands: the
			// same label, colour and wish. Once ready, this becomes the room's
			// step below.
			const wish = room.my()?.readyOnItsWay ?? null
			const on = wish ?? false
			return {
				verb: 'ready up' as Verb,
				label: 'Ready',
				title:
					wish !== null
						? 'On its way to the server'
						: why === 'waiting'
							? 'Everyone else is ready'
							: 'Not ready',
				run: () => say(room.io.setReady(!on)),
				toggle: true,
				on,
				pending: wish !== null,
				waiting: why === 'waiting' && !on,
				disabled: false,
			}
		}
		const refused = forceable()
		const start: Verb = refused === null ? 'start' : 'force start'
		const verb: Verb = standing() === 'player' ? 'vote' : start
		const off = { toggle: false, on: false, pending: false, waiting: false }
		const step = { verb, ...off }
		const forced = (label: string, line: string, run: () => Promise<void>) => ({
			label,
			title: `${refused}: ${line} starts it anyway`,
			run,
			disabled: false,
			...step,
		})
		switch (standing()) {
			case 'boss':
				if (refused !== null)
					return forced('Force start the game', '!forceStart', () =>
						askToStart('!forceStart', 'Force start the game'),
					)
				return {
					label: 'Start the game',
					title: '!start',
					run: () => askToStart('!start', 'Start the game'),
					disabled: false,
					...step,
				}
			case 'player':
				// A vote is the vote bar's to show; the button keeps its offer until
				// the host says something new about starting.
				if (refused !== null)
					return forced('Vote to force start', '!cv forceStart', () =>
						send('!cv forceStart'),
					)
				return {
					label: 'Vote to start',
					title: '!cv start',
					run: () => askToStart('!cv start', null),
					disabled: false,
					...step,
				}
			default:
				// Watching a served room: the room's step is there to read, but
				// not ours to take. SPADS refuses a spectator's start vote.
				if (!room.caps.spads) return null
				return {
					label: 'Vote to start',
					title: 'Take a seat first',
					run: () => Promise.resolve(),
					disabled: true,
					...step,
				}
		}
	})

	/** Every team drawn, which is where a dragged row may be dropped. */
	const allyTeams = () => occupants().teams.map((team) => team.allyTeam)

	/**
	 * What a row may do about where it sits, or nothing where it may do nothing.
	 *
	 * Handed to the row rather than worked out there: which teams exist is the
	 * room's question, and the answer is the same for the drag and for the menu.
	 */
	const movesFor = (target: Target, on: number | null): Moves | undefined => {
		if (!movable(room, target)) return undefined
		return {
			teams: allyTeams(),
			on,
			to: (ally: number) => say(moveTo(room, target, ally)),
		}
	}

	/** The bonus a row may be asked for, or nothing where SPADS would refuse. */
	const bonusFor = (target: Target, on: number | null): Bonus | undefined => {
		if (!bonusable(room, target)) return undefined
		return {
			set: (percent: number) => say(setBonus(room, target, percent, on ?? 0)),
			now: bonusOf(target),
		}
	}

	/** A seated person as a row names them: ourselves, or somebody by name. */
	const personTarget = (name: string): Target =>
		name === room.me() ? { kind: 'me' } : { kind: 'player', name }

	const aiTarget = (bot: BotView): Target => ({
		kind: 'bot',
		name: bot.name,
		mine: bot.owner === room.me(),
		team: bot.status.team,
		handicap: bot.status.handicap,
		colour: bot.teamColour,
	})

	/** One action, with its refusal said where it can be read. */
	const say = (work: Promise<void>) =>
		work.catch((error) => pushNotice('warning', describeError(error)))

	/** What a row is already given, whoever is on it. */
	const bonusOf = (target: Target): number => {
		if (target.kind === 'bot') return target.handicap
		const who = target.kind === 'me' ? room.me() : target.name
		return (who === null ? 0 : room.users()[who]?.battleStatus?.handicap) ?? 0
	}

	/**
	 * Everybody on a team we may act on, as the targets their own rows give.
	 *
	 * A row we could not act on alone is left out rather than refusing the
	 * batch: a team with one stranger standing in it is still a team whose AIs
	 * can be sent somewhere.
	 */
	const teamTargets = (
		team: Team,
		may: (room: RoomModel, target: Target) => boolean,
	): Target[] =>
		[
			...team.users.map((user) => personTarget(user.name)),
			...team.bots.map(aiTarget),
		].filter((target) => may(room, target))

	/**
	 * In turn, not at once: online every one of these is a line of chat, and
	 * the first refusal is the answer for all of them.
	 */
	const inTurn = async (
		targets: Target[],
		run: (target: Target) => Promise<void>,
	) => {
		for (const target of targets) await run(target)
	}

	/** The row menu's own moves, over everybody on the team in turn. */
	const teamMoves = (team: Team): Moves | undefined => {
		const targets = teamTargets(team, movable)
		if (targets.length === 0) return undefined
		return {
			teams: allyTeams(),
			on: team.allyTeam,
			to: (ally: number) =>
				say(inTurn(targets, (target) => moveTo(room, target, ally))),
		}
	}

	/**
	 * The row menu's bonus, over everybody on the team in turn. On the boss's
	 * word only: anyone else's ask is a vote, and SPADS holds one at a time, so
	 * a batch would stop at its first.
	 */
	const teamBonus = (team: Team): Bonus | undefined => {
		if (!bossing(room)) return undefined
		const targets = teamTargets(team, bonusable)
		if (targets.length === 0) return undefined
		const given = targets.map(bonusOf)
		return {
			set: (percent: number) =>
				say(
					inTurn(targets, (target) =>
						setBonus(room, target, percent, team.allyTeam),
					),
				),
			// What they all have, or nothing when they differ: there is no one
			// number to open the panel on.
			now: given.every((n) => n === given[0]) ? (given[0] ?? 0) : 0,
		}
	}

	/** Our own AIs on a team, cleared in one go. */
	const clearBots = (team: Team) => {
		const mine = team.bots.filter((bot) => bot.owner === room.me())
		if (mine.length === 0) return undefined
		return async () => {
			for (const bot of mine) await room.io.removeBot(bot.name)
		}
	}

	/** `2 players · 3 AIs`: the size of what the team menu would change. */
	const holds = (team: Team): string =>
		[
			team.users.length > 0 ? count(team.users.length, 'player') : null,
			team.bots.length > 0 ? count(team.bots.length, 'AI') : null,
		]
			.filter((part) => part !== null)
			.join(' · ')

	/**
	 * The team menu, from a press on the header. A press on the button in it
	 * is that button's, exactly as it is on a row.
	 */
	const teamMenu = (team: Team, event: MouseEvent) => {
		if ((event.target as Element | null)?.closest('button')) return
		const moves = teamMoves(team)
		const bonus = teamBonus(team)
		const removeBots = clearBots(team)
		const addAi = canAddAi() ? () => showAddAi(team.allyTeam) : undefined
		if (!moves && !bonus && !removeBots && !addAi) return
		showTeamMenu(team.allyTeam, holds(team), event, {
			moves,
			bonus,
			addAi,
			removeBots,
		})
	}

	/**
	 * Another of the same AI on the same team, bonus and own options included.
	 * `ADDBOT` carries neither, so each is a message of its own, by the road it
	 * always takes.
	 */
	async function clone(bot: BotView): Promise<void> {
		const b = battle()
		if (!b) return
		const name = unusedBotName(b, bot.ai)
		const team = freeTeam(b, room.users(), room.me())
		const ally = bot.status.allyTeam
		await room.io.addBot(name, bot.ai, team, ally, bot.teamColour)
		if (Object.keys(bot.options).length > 0)
			await room.io.tellBot(name, bot.options)
		if (bot.status.handicap > 0)
			await setBonus(
				room,
				{
					kind: 'bot',
					name,
					mine: true,
					team,
					handicap: 0,
					colour: bot.teamColour,
				},
				bot.status.handicap,
				ally,
			)
	}

	/** Whether this AI can be told its options. A game's own AIs have none. */
	const tellable = (bot: BotView): boolean => {
		if (room.caps.tellsBots === 'all') return true
		if (room.caps.tellsBots === 'none') return false
		return bot.owner === room.me() && !isGameMode(bot.ai)
	}

	/** A team's header offers a seat on it unless we already hold one there. */
	const canJoin = (allyTeam: number): boolean => {
		const me = room.me()
		const status = me === null ? undefined : room.users()[me]?.battleStatus
		return !(status?.player && status.allyTeam === allyTeam)
	}

	const seated = () => isSeated(room)
	const queued = () => {
		const me = room.me()
		return me !== null && (room.battle()?.queue ?? []).includes(me)
	}

	/** The queue's Join: in line for a seat, from watching. */
	const joinQueue = () =>
		room.caps.plays && !seated() && !queued()
			? {
					title: 'Wait in line for a seat',
					run: () => void say(room.io.sayBattle('$joinq')),
					seats: true,
				}
			: undefined
	/** The spectators' Join: out of the queue or the seat, as Watch does. */
	const joinSpectators = () => {
		if (queued())
			return {
				title: 'Leave the queue and keep spectating',
				run: () => void say(room.io.sayBattle('$leaveq')),
			}
		if (seated())
			return { title: 'Give the seat up', run: () => void say(standUp(room)) }
		return undefined
	}

	async function join(allyTeam: number) {
		try {
			await sitOn(room, allyTeam)
		} catch (error) {
			pushNotice(
				'warning',
				`join team ${allyTeam + 1}: ${describeError(error)}`,
			)
		}
	}

	// Whoever provided the room decides what a missing one means; the router
	// only lives here, so the going is done here.
	createEffect(() => {
		const away = room.exit()
		if (away !== null) navigate(away, { replace: true })
	})
	createEffect(() => {
		const roster = occupants()
		if (roster.teams.length > 0 && roster.pending.length === 0)
			joinMilestone('roster settled')
	})
	/** Whether the large map with the start-box editor is open over the room. */
	const [editing, setEditing] = createSignal(false)
	/** The AI whose own options are open over the room, if any. */
	const [botOptions, setBotOptions] = createSignal<string | null>(null)
	/** Which of the room's three choices is being made, if any. */
	const [picking, setPicking] = createSignal<'map' | 'game' | 'engine' | null>(
		null,
	)

	/**
	 * The roster's height, dragged by hand and remembered; `null` leaves it to
	 * its rows, up to the stylesheet's cap. Either way the chat keeps its
	 * floor: the stylesheet bounds the height by it, and the drag is bounded
	 * the same way.
	 */
	const [cap, setCap] = createSignal(readWidth(localStore(), CAP_KEY))
	let main: HTMLDivElement | undefined
	let rosters: HTMLDivElement | undefined
	let teamsRow: HTMLDivElement | undefined
	let chatPane: HTMLDivElement | undefined
	const capBounds = () =>
		splitBounds(
			main?.clientHeight ?? 0,
			chatPane ? parseFloat(getComputedStyle(chatPane).minHeight) || 0 : 0,
			ROSTER_MIN,
		)

	/**
	 * The room the teams' row has, as the ruler last read it, and the columns
	 * each team's rows flow into for it. The card of a team that left whole is
	 * one more team on that row.
	 */
	const [space, setSpace] = createSignal(UNMEASURED, {
		equals: (a, b) => a.across === b.across && a.deep === b.deep,
	})
	const columns = createMemo(() => {
		const { teams, leavers } = occupants()
		const gone = leavers.length > 0 ? [leavers.length] : []
		return teamColumns([...teams.map(teamRows), ...gone], space())
	})
	/** A card's columns for the stylesheet; nothing for the one it has anyway. */
	const flowed = (card: number) => {
		const count = columns()[card] ?? 1
		return count > 1 ? count : undefined
	}

	const [now, setNow] = createSignal(Date.now())
	const tick = setInterval(() => setNow(Date.now()), 1000)
	onCleanup(() => clearInterval(tick))

	/** Watching, or playing on somebody's ID once `!joinas` has put us there. */
	const joinWhat = () => {
		const names = room.running()?.playingWith ?? null
		if (names === null) return 'Spectate the game'
		if (names.length === 0) return 'Play the game'
		return `Play together with ${NAMES.format(names)}`
	}
	const joinLabel = () => {
		const started = room.started()
		// Only a start we know: a floor's `+` belongs to the battle list.
		if (!started?.exact) return joinWhat()
		return `${joinWhat()} [${stopwatch(started.since, now())}]`
	}

	const follow = followLog(lines)

	/** The AI a name points at, while it is still in the room. */
	const botOf = (name: string | null) =>
		name === null
			? undefined
			: room.battle()?.bots.find((bot) => bot.name === name)

	/**
	 * Whether this room's host takes another game: one that runs mods runs
	 * `!gameVersion` beside them, fetching from its server's rapid. Whether it
	 * applies it, votes on it or refuses it is the host's call.
	 */
	const switchesGame = () => room.caps.spads && hostsMods(room.my()?.scriptTags)

	/** Where players start, out of the room's script tags. */
	const startPos = () => Number(room.my()?.scriptTags['game/startpostype'] ?? 2)
	const welcome = () => room.my()?.welcome ?? []

	/**
	 * A version, as a thing to change where it is ours to change and as a plain
	 * statement of fact where it is not.
	 *
	 * A room that has not been told which it wants shows the invitation rather
	 * than nothing: an empty link is a click target with no width, which reads
	 * as dead text beside its label.
	 */
	const Choice = (props: {
		what: 'game' | 'engine'
		shown: string
		picks: boolean
	}) => (
		<Show when={props.picks} fallback={<b>{props.shown}</b>}>
			<b
				class='chat-link'
				title={`Play a different ${props.what}`}
				onClick={() => setPicking(props.what)}
			>
				{props.shown || 'choose one'}
			</b>
		</Show>
	)

	/**
	 * A newer version of the room's game than it is set to, where the room's
	 * game can be changed from here. A skirmish keeps the game it was last
	 * played with, and goes stale between games. A mods host follows BAR's
	 * newest by itself, but only once its room is empty.
	 */
	const [newerGame] = createResource(
		() =>
			room.caps.picksContent || switchesGame()
				? (battle()?.gameName ?? '')
				: '',
		(game) => (game === '' ? null : api.newerGame(game).catch(() => null)),
	)
	/** The same for the engine, which only a room of ours can change. */
	const [newerEngine] = createResource(
		() => (room.caps.picksContent ? (battle()?.engineVersion ?? '') : ''),
		(engine) =>
			engine === '' ? null : api.newerEngine(engine).catch(() => null),
	)
	/** Armed by a first click on an update that rehosts the lobby; see `upgradeGame`. */
	const [rehostArmed, setRehostArmed] = createSignal(false)

	/** BAR's map index, for the name its website lists the room's map under. */
	const [mapIndexFacts] = createResource(mapFacts)

	/** The game's modoptions, for the composer to finish; `Setup` reads its own. */
	const catalogue = createCatalogue(() => battle()?.gameName, room.content)
	const settingNames = createMemo(() => settingKeys(catalogue()?.options ?? []))
	const vocabulary = (): Vocabulary => ({
		names: battle()?.members ?? [],
		commands: room.caps.spads ? SPADS_COMMANDS : SKIRMISH_COMMANDS,
		settings: settingNames(),
		shortcut: room.caps.spads,
	})

	/**
	 * Takes it, and fetches it: the offer is to be playing on it. On a mods
	 * host it is the host's update, which rehosts the lobby and drops everyone
	 * in it, so the first click says so and the second asks.
	 */
	async function upgradeGame(version: string) {
		if (!room.caps.picksContent) {
			if (!rehostArmed()) {
				setRehostArmed(true)
				return
			}
			setRehostArmed(false)
			// The tag a mods host follows: BAR's newest test build, the line
			// `newer_game` reads.
			await send('!gameVersion byar:test')
			return
		}
		await picked((name) => room.io.sayBattle(`!game ${name}`), 'game', version)
		try {
			await room.io.downloadMissing()
		} catch (error) {
			// Already running, or nothing missing -- neither is news after a
			// version was picked by hand.
			console.debug('download after upgrade', error)
		}
	}

	/** Takes it; one not installed yet is fetched by the room's `GetEngine`. */
	const upgradeEngine = (version: string) =>
		picked((name) => room.io.sayBattle(`!engine ${name}`), 'engine', version)

	async function send(line: string) {
		try {
			await room.io.sayBattle(line.trim())
		} catch (error) {
			pushNotice('warning', describeError(error))
		}
	}

	/** A launch of ours on its way to the runtime; see `loading`. */
	const [asked, setAsked] = createSignal(false)

	async function launch() {
		setAsked(true)
		try {
			await room.io.launch()
		} catch (error) {
			if (!refusedBySandbox(error)) pushNotice('error', describeError(error))
		} finally {
			setAsked(false)
		}
	}

	/**
	 * From the click until the engine has a window. The column is locked for
	 * it: there is nothing to go back to yet, and a second click is an error.
	 */
	const loading = () => asked() || launching() || pressed() !== null

	/** Our engine plays a game; a replay leaves the room's game to start. */
	const playing = () => lobby.engine.state === 'running' && !lobby.engine.replay

	/**
	 * Escape goes back to the battle list, still in the room: the seat or the
	 * place in the queue is kept, and joining another room there leaves this
	 * one. Only from a room joined off the list; a room of one's own was never
	 * on it. Over a game Escape hands the game back instead (see `App`). A game
	 * running with the lobby not over it is the player keeping the two apart,
	 * so there the lobby goes on behaving as a lobby. A sheet open over the
	 * room keeps Escape, whether or not the sheet closes on it.
	 */
	const escape = (event: KeyboardEvent) => {
		if (!battle() || !room.caps.leave || over()) return
		if (!unclaimedEscape(event) || document.querySelector('.sheet')) return
		navigate('/battles')
	}
	window.addEventListener('keydown', escape)
	onCleanup(() => window.removeEventListener('keydown', escape))

	/**
	 * A pressed start ends when the host refuses it, when the game it made has
	 * a window, or when nothing has launched in the time a launch is given.
	 */
	createEffect(() => {
		const start = pressed()
		if (start === null) return
		const up = playing() && !launching()
		const late = !launching() && now() - start.at >= LAUNCH_WAIT_MS
		// A boss who watches starts it for the others; none of ours comes up.
		const held = generating() && room.running() !== null
		if (up || late || held || refusal() !== null) setPressed(null)
	})

	return (
		<Show when={battle()}>
			{(b) => (
				<section class='room'>
					<header
						class='room-card'
						classList={{ welcomed: welcome().length > 0 }}
					>
						<Minimap
							rects={b().startRects}
							mapName={b().mapName}
							teams={occupants().teams.length}
							onOpen={() => setEditing(true)}
						/>
						<Show when={editing()}>
							<MapEditor
								mapName={b().mapName}
								teams={Math.max(occupants().teams.length, 2)}
								onClose={() => setEditing(false)}
								onChangeMap={() => setPicking('map')}
							/>
						</Show>
						<Show when={botOf(botOptions())}>
							{(bot) => (
								<BotOptions bot={bot()} onClose={() => setBotOptions(null)} />
							)}
						</Show>
						<Show when={picking() === 'map'}>
							<MapPicker
								current={b().mapName}
								onPick={(name, installed) => {
									setPicking(null)
									// A map picked from the published list is a request for
									// it, the way joining a room is.
									void picked(room.io.setMap, 'map', name).then(() => {
										if (!installed && (settings()?.play.autoDownload ?? true))
											void room.io.downloadMissing().catch(() => {})
									})
								}}
								onClose={() => setPicking(null)}
							/>
						</Show>
						<Show when={picking() === 'game' || picking() === 'engine'}>
							<VersionPicker
								what={picking() === 'game' ? 'Game' : 'Engine'}
								current={
									picking() === 'game' ? b().gameName : b().engineVersion
								}
								load={() =>
									room.caps.picksContent
										? installed(picking() === 'game' ? 'Game' : 'Engine')
										: published(roomServer())
								}
								onDisk={room.caps.picksContent}
								empty={
									room.caps.picksContent
										? 'Nothing is installed. The room offers a download for what it needs.'
										: 'This server publishes no games of its own.'
								}
								onPick={(version) => {
									const what = picking()
									setPicking(null)
									if (what === null) return
									// `!gameVersion` alone goes back to the host's own game.
									const line = room.caps.picksContent
										? `!${what} ${version}`
										: `!gameVersion ${version}`.trim()
									void picked((said) => room.io.sayBattle(said), what, line)
								}}
								onClose={() => setPicking(null)}
							/>
						</Show>
						<div class='card-main'>
							<RoomTitle
								title={b().title}
								canRename={canRename()}
								onRename={(name) => void send(`!rename ${name}`)}
							/>
							<div class='card-meta'>
								<span>
									Map{' '}
									{/* The name opens the map list, in every room: where the
                      room is ours that sets the map, and where it is the
                      host's it asks for one with `!map`, which is how anyone
                      asks. The page Chobby opens for a map is still here,
                      behind the arrow, where it is a second thing to want
                      rather than the only one on offer. */}
									<Show
										when={unheard(room) === null}
										fallback={<b>{b().mapName}</b>}
									>
										<b
											class='chat-link'
											title={
												room.caps.runs
													? 'Play a different map'
													: 'Ask the host for a different map'
											}
											onClick={() => setPicking('map')}
										>
											{b().mapName || 'choose one'}
										</b>
									</Show>
									<Show
										when={
											b().mapName &&
											mapSiteName(b().mapName, mapIndexFacts() ?? {})
										}
									>
										{(name) => (
											<button
												class='card-act'
												title='Open this map on beyondallreason.info'
												aria-label={`Open ${name()} on beyondallreason.info`}
												onClick={() =>
													void api
														.openUrl(
															`https://www.beyondallreason.info/maps?mapname=${encodeURIComponent(name())}`,
														)
														.catch((error) =>
															pushNotice('warning', describeError(error)),
														)
												}
											>
												<Glyph id='act-external' />
											</button>
										)}
									</Show>
								</span>
								{/* Each also somewhere else to host. The server only once
                    there is more than one; the host as its cluster, since
                    the spectator list already names the bot itself. */}
								<Show when={severalServers() && roomServer()}>
									{(server) => <RoomServer server={server()} />}
								</Show>
								<Show when={room.caps.spads && roomServer()}>
									{(server) => (
										<RoomHost server={server()} founder={b().founder} />
									)}
								</Show>
								<span>
									Engine{' '}
									<Choice
										what='engine'
										shown={b().engineVersion}
										picks={room.caps.picksContent}
									/>
									{/* Asked over the network at each change of engine, and until
                      it answers the last answer is about the engine before. */}
									<Show when={!newerEngine.loading && newerEngine()}>
										{(version) => (
											<button
												class='card-act up'
												title={`Update to ${version()}`}
												aria-label={`Update the engine to ${version()}`}
												onClick={() => void upgradeEngine(version())}
											>
												<Glyph id='act-upgrade' />
											</button>
										)}
									</Show>
								</span>
								<span>
									Game{' '}
									<Choice
										what='game'
										shown={gameLabel(b().gameName)}
										picks={room.caps.picksContent || switchesGame()}
									/>
									<Show when={newerGame()}>
										{(version) => (
											<button
												class='card-act up'
												classList={{ armed: rehostArmed() }}
												title={
													room.caps.picksContent
														? `Update to ${version()}`
														: `Update to ${version()}. The host rehosts the lobby: everyone in it is dropped and has to rejoin.`
												}
												aria-label={`Update the game to ${version()}`}
												onClick={() => void upgradeGame(version())}
											>
												<Glyph id='act-upgrade' />
												<Show when={rehostArmed()}>Rehost the lobby?</Show>
											</button>
										)}
									</Show>
								</span>
								{/* A `[game]` key rather than a modoption, so it has no row in
                    the settings table and belongs here with the rest of what
                    the game is played on. */}
								<Show when={room.caps.runs}>
									<label class='card-choice'>
										Start
										<Select
											value={startPos()}
											onChange={(event) =>
												void room.io
													.setStartPos(Number(event.currentTarget.value))
													.catch((error) =>
														pushNotice('warning', describeError(error)),
													)
											}
										>
											<For each={START_POS}>
												{(kind) => (
													<option value={String(kind.id)}>{kind.label}</option>
												)}
											</For>
										</Select>
									</label>
								</Show>
							</div>
							<Chips battle={b()} />
						</div>
						<Show when={welcome().length > 0}>
							<Welcome lines={welcome()} />
						</Show>
						<div class='card-actions'>
							{/* While our own game runs, the useful button is not another
                  launch — it is the way back to the game the lobby is
                  sitting on top of. Until it has a window there is nothing
                  to go back to, and the column waits. */}
							<Switch>
								<Match when={loading()}>
									<button class='primary launching' disabled>
										{pressed()?.label ?? 'Loading the game'}
									</button>
								</Match>
								<Match when={playing()}>
									<button
										class='primary'
										title={
											over()
												? 'Or press Escape'
												: `Or press ${settings()?.overlay.hotkey ?? 'the overlay shortcut'}`
										}
										onClick={() => void api.overlayToggle()}
									>
										Back to game
									</button>
								</Match>
								<Match when={room.running() && room.caps.plays}>
									<EngineButton
										class='primary'
										verb={room.running()?.playingWith ? 'play' : 'spectate'}
										onClick={launch}
									>
										{joinLabel()}
									</EngineButton>
								</Match>
								{/* The game is on, and this machine has no engine allowed to
                    join it. Said rather than left as an empty corner. */}
								<Match when={room.running()}>
									<span class='muted'>Game in progress</span>
								</Match>
								{/* Somebody else starts this one, but we may ask. Greyed
                    while the game itself is not here to play: a start that
                    goes through leaves this machine watching a download. */}
								<Match when={startAction()}>
									{(action) => (
										<EngineButton
											verb={action().verb}
											starts={
												seated() &&
												(action().toggle
													? !action().on
													: missingParts(room).length === 0)
											}
											classList={{
												primary: !action().toggle,
												'posture-ready': action().toggle,
												asked: action().toggle && !action().on,
												on: action().on,
												pending: action().pending,
												waiting: action().waiting,
											}}
											aria-pressed={action().toggle ? action().on : undefined}
											disabled={
												action().disabled ||
												(!action().toggle && missingParts(room).length > 0)
											}
											title={action().title}
											onClick={action().run}
										>
											{action().label}
										</EngineButton>
									)}
								</Match>
								{/* Nobody else is going to start this one. */}
								<Match when={room.caps.startsGame}>
									<EngineButton
										class='primary'
										verb='start'
										starts={missingParts(room).length === 0}
										disabled={missingParts(room).length > 0}
										onClick={launch}
									>
										Start
									</EngineButton>
								</Match>
							</Switch>
							<Show when={room.caps.leave}>
								<button
									disabled={loading()}
									onClick={() => room.io.leaveBattle()}
								>
									Leave room
								</button>
							</Show>
							{/* Ending the game belongs beside leaving the room: one column
                  for every way out, rather than two corners of the window
                  offering much the same thing. */}
							<Show when={playing() && !launching()}>
								<GameActions />
							</Show>
						</div>
					</header>

					<PveScore />
					<LavaPanel lava={lava()} skillOf={skillOf} />
					{/* Votes and the host bar are SPADS: there is nothing behind them
              in a room that answers to nobody. */}
					<Show when={room.caps.spads}>
						<VoteBar teams={Math.max(occupants().teams.length, 2)} />
					</Show>
					<Show when={room.caps.spads}>
						<HostBar />
					</Show>
					<Seat />

					<div class='room-body'>
						<div
							class='room-main'
							ref={main}
							style={{
								'--rosters-cap': cap() === null ? undefined : `${cap()}px`,
							}}
						>
							<RosterRuler row={() => teamsRow} onChange={setSpace} />
							<div
								class='rosters'
								classList={{ 'lava-room': lava() !== null }}
								ref={rosters}
							>
								<div
									class='teams'
									ref={teamsRow}
									classList={{ dropping: dragging() }}
								>
									{/* By position, not by object: the memo builds new team
                      objects on every status line, and a `For` keyed on
                      them rebuilt every row each time. The users inside are
                      the store's own objects, so their rows do survive. */}
									<Index each={occupants().teams}>
										{(team, index) => (
											<section
												class='team'
												style={{ '--columns': flowed(index) }}
												data-ally={team().allyTeam}
											>
												<header
													class='team-head'
													onClick={(event) => teamMenu(team(), event)}
													onContextMenu={(event) => teamMenu(team(), event)}
												>
													<span class='name'>Team {team().allyTeam + 1}</span>
													<span class='count' title={seatsTitle(team())}>
														{seats(team())}
													</span>
													{/* A lava room names its rating columns here and gives
                              each one's mean. Elsewhere the sum, or nothing where
                              nobody is rated, which is every skirmish and any
                              room whose skills have not arrived yet: a sum of
                              zero is not a fact about the team. */}
													<Show
														when={lava()}
														fallback={
															<Show
																when={teamSkill(
																	team().users.map((u) => skillOf(u.name)),
																)}
															>
																{(sum) => (
																	<span class='os'>Σ {sum().toFixed(1)}</span>
																)}
															</Show>
														}
													>
														<RatingHead />
														<TeamMeans
															skills={team().users.map((u) => skillOf(u.name))}
															members={team().users.map((u) =>
																memberOf(lava(), u.name),
															)}
														/>
													</Show>
													<Show when={canJoin(team().allyTeam)}>
														<EngineButton
															class='team-join'
															verb='join'
															starts={!seated()}
															title={`Take a seat on team ${team().allyTeam + 1}`}
															onClick={() => join(team().allyTeam)}
														>
															Join
														</EngineButton>
													</Show>
												</header>
												<div class='rows'>
													<For each={team().users}>
														{(user) => (
															<PlayerRow
																user={user}
																skill={skillOf(user.name)}
																lava={lavaOf(user.name)}
																me={user.name === room.me()}
																friend={isFriend(user.name)}
																boss={isBoss(room.my()?.boss, user.name)}
																party={isPartied(user.name)}
																download={
																	user.name === room.me()
																		? lobby.download
																		: undefined
																}
																onToggleReady={
																	user.name === room.me() && tier() !== 'none'
																		? (mark) => {
																				const on =
																					room.my()?.readyOnItsWay ??
																					room.users()[user.name]?.battleStatus
																						?.ready ??
																					false
																				const flip = () =>
																					say(room.io.setReady(!on))
																				if (on) void flip()
																				else askFirst('ready up', mark, flip)
																			}
																		: undefined
																}
																moves={movesFor(
																	personTarget(user.name),
																	team().allyTeam,
																)}
																bonus={bonusFor(
																	personTarget(user.name),
																	team().allyTeam,
																)}
															/>
														)}
													</For>
													<For each={team().guessed}>
														{(user) => (
															<GuessedRow
																user={user}
																me={user.name === room.me()}
																friend={isFriend(user.name)}
															/>
														)}
													</For>
													<For each={team().ghosts}>
														{(name) => <GhostRow name={name} />}
													</For>
													<For each={team().bots}>
														{(bot) => (
															<BotRow
																bot={bot}
																onOptions={
																	tellable(bot)
																		? () => setBotOptions(bot.name)
																		: undefined
																}
																onRemove={
																	// The server takes REMOVEBOT from the owner,
																	// the host and moderators; a boss is none of
																	// those. Not drawing the action beats a
																	// silent refusal.
																	bot.owner === room.me()
																		? () =>
																				room.io
																					.removeBot(bot.name)
																					.catch((error) =>
																						pushNotice(
																							'warning',
																							describeError(error),
																						),
																					)
																		: undefined
																}
																onClone={
																	bot.owner === room.me()
																		? () =>
																				clone(bot).catch((error) =>
																					pushNotice(
																						'warning',
																						describeError(error),
																					),
																				)
																		: undefined
																}
																moves={movesFor(aiTarget(bot), team().allyTeam)}
																bonus={bonusFor(aiTarget(bot), team().allyTeam)}
															/>
														)}
													</For>
													<Index
														each={Array.from({ length: emptySeats(team()) })}
													>
														{() => <EmptySeat />}
													</Index>
												</div>
											</section>
										)}
									</Index>
									{/* A team that left the room whole: not the room's to
                      seat, move or drop on, so no count or data-ally. */}
									<Show when={occupants().leavers.length > 0}>
										<section
											class='team'
											style={{ '--columns': flowed(occupants().teams.length) }}
										>
											<header class='team-head'>
												<span class='name'>Left the game</span>
											</header>
											<div class='rows'>
												<For each={occupants().leavers}>
													{(name) => <GhostRow name={name} />}
												</For>
											</div>
										</section>
									</Show>
									{/* The watchers come last in the row, so players get
                      first claim on the visible area. `pending` is not
                      placed by the server yet: listed so the room has its
                      names at once, dimmed because most are about to take
                      a seat above. */}
									<WatcherStack
										spare={
											space().across -
											columns().reduce((sum, count) => sum + count, 0)
										}
										queue={occupants().queue}
										spectators={occupants().spectators}
										pending={occupants().pending}
										spectatorCount={occupants().spectatorCount}
										joinQueue={joinQueue()}
										joinSpectators={joinSpectators()}
										skillOf={skillOf}
										lavaOf={lavaOf}
										me={room.me()}
										isFriend={isFriend}
										isPartied={isPartied}
										boss={room.my()?.boss ?? null}
									/>
								</div>
							</div>

							{/* The line between the roster and the chat, dragged to give
                  either side more; a double click hands the height back to
                  the roster's rows. The chat keeps its floor whatever is
                  dragged or spread above it. */}
							<ResizeHandle
								axis='y'
								label='Resize the roster'
								onStart={() => rosters?.getBoundingClientRect().height ?? 0}
								onMove={(start, y0, y) =>
									setCap(dragHeight(start, y0, y, capBounds()))
								}
								onEnd={() => {
									const now = cap()
									if (now !== null) writeWidth(localStore(), CAP_KEY, now)
								}}
								onReset={() => {
									setCap(null)
									localStore()?.removeItem(CAP_KEY)
								}}
							/>

							<div class='room-chat' ref={chatPane}>
								<div class='chat-log' ref={follow}>
									<For each={entries()}>
										{(entry) =>
											isTable(entry) ? (
												<Line line={entry.line} rows={entry.rows} />
											) : (
												<Line line={entry} mine={entry.from === room.me()} />
											)
										}
									</For>
								</div>
								<Composer
									placeholder={
										room.caps.chat
											? 'Say something, or a !command'
											: 'A !command — !start, !bSet, !map'
									}
									vocabulary={vocabulary}
									starts={(line) => putsUsInGame(room, line)}
									onSend={(line) => void send(line)}
								/>
							</div>
						</div>

						<Setup />
					</div>
				</section>
			)}
		</Show>
	)
}

/**
 * Start boxes over the map, when we can find its picture, and over a plain
 * square when we cannot. `ADDSTARTRECT` is normalised to 0-200 on both axes,
 * so the boxes are right either way and the image is decoration on top.
 */
function Minimap(props: {
	rects: StartRectView[]
	mapName: string
	teams: number
	/** Opens the large map, where the boxes can be drawn. */
	onOpen: () => void
}) {
	const room = useRoom()
	/**
	 * The modoption boxes, which are a different system from `props.rects`.
	 *
	 * Asked for again whenever the team count changes — that is what selects an
	 * arrangement out of the map's set — or whenever the start-box modoptions
	 * themselves do, which is what a passed `!bSet` vote changes. Watching only
	 * the team count would leave the old boxes drawn over the new arrangement.
	 * `null` means the modoptions say nothing and the start rects are the whole
	 * story.
	 */
	const [boxes] = createResource(
		() =>
			[
				props.teams > 0 ? props.teams : 1,
				boxSignature(room.my()?.scriptTags),
			] as const,
		([teams]) => room.io.startBoxes(teams).catch(() => null),
	)

	return (
		<div
			class='minimap'
			role='button'
			tabIndex={0}
			title='Open the map and edit the start boxes'
			onClick={props.onOpen}
			onKeyDown={(event) => {
				if (event.key === 'Enter' || event.key === ' ') {
					event.preventDefault()
					props.onOpen()
				}
			}}
		>
			<MapPicture
				class='map-under'
				mapName={props.mapName}
				width={TILES.minimap.width}
				height={TILES.minimap.height}
			/>
			<svg viewBox='0 0 200 200' role='img'>
				<title>Start boxes</title>
				{/* The modoption arrangement, when one applies. Drawn under the
            protocol rects so that a room using both shows which is which. */}
				<For each={boxes()?.polys ?? []}>
					{(poly, index) => {
						const at = centre(poly)
						return (
							<g class='mm-box meta'>
								<path d={outline(poly)} />
								<text x={at.x} y={at.y + 6}>
									{index() + 1}
								</text>
							</g>
						)
					}}
				</For>
				{/* The protocol's own rects repeat the arrangement above wherever both
            are there, so they are drawn only where it is not -- a map whose
            metadata says nothing. */}
				<Show when={!boxes()}>
					<For each={props.rects}>
						{(rect) => (
							<g class='mm-box'>
								<rect
									x={rect.left}
									y={rect.top}
									width={rect.right - rect.left}
									height={rect.bottom - rect.top}
								/>
								<text
									x={(rect.left + rect.right) / 2}
									y={(rect.top + rect.bottom) / 2 + 6}
								>
									{rect.allyTeam + 1}
								</text>
							</g>
						)}
					</For>
				</Show>
			</svg>
		</div>
	)
}

/**
 * What the room needs and this machine lacks. Empty while the answer has not
 * arrived, which reads the same as having everything and is why the caller
 * that offers a download asks whether the content is known at all.
 */
function missingParts(room: RoomModel): readonly string[] {
	const content = room.content()
	if (!content) return []
	const parts = (['engine', 'game', 'map'] as const).filter(
		(part) => !content[part],
	)
	const modMissing = room.check().mutators.some((mod) => !mod.here)
	return modMissing ? [...parts, 'mods'] : parts
}

/** `1 player`, `2 players` — a count with its word, agreeing with it. */
function count(n: number, what: string): string {
	return `${n} ${what}${n === 1 ? '' : 's'}`
}

function Chips(props: { battle: BattleView }) {
	const room = useRoom()
	const parts = createMemo(() => missingParts(room))

	return (
		<div class='chips'>
			<Show when={room.running()}>
				<span class='chip running'>In game</span>
			</Show>
			{/* Nothing until the content has been looked at: an empty answer and a
          complete one are the same list, and only one of them is good news. */}
			<Show when={room.content()}>
				<Show
					when={parts().length > 0}
					fallback={
						<ContentChip
							engine={props.battle.engineVersion}
							game={props.battle.gameName}
							map={props.battle.mapName}
							check={room.check()}
						/>
					}
				>
					<Missing parts={parts()} engineVersion={props.battle.engineVersion} />
				</Show>
			</Show>
			<ModsChip mods={room.check().mutators} />
			<Show when={layoutLabel(props.battle)}>
				{(label) => <span class='chip info'>{label()}</span>}
			</Show>
			<Show when={props.battle.locked}>
				<span class='chip warn'>Locked</span>
			</Show>
			<Show when={props.battle.passworded}>
				<span class='chip warn'>Passworded</span>
			</Show>
			<span class='chip'>
				{count(props.battle.playerCount, 'player')} ·{' '}
				{count(spectators(props.battle, room.users()), 'spectator')}
			</span>
		</div>
	)
}

/**
 * What the room needs and this machine lacks, with the means to fetch it.
 *
 * The runtime starts this by itself on joining — a room whose map you do not
 * have is a room you cannot do anything in — so the button is for a retry
 * after a failure, and the stop is for when you would rather not.
 * pr-downloader ships inside an engine, so an engine we do not have is the one
 * thing it cannot fetch; that download is modlobby's own, offered here for the
 * room's version. Once it lands the runtime checks again and fetches the rest.
 */
function Missing(props: { parts: readonly string[]; engineVersion: string }) {
	const room = useRoom()
	const download = () => lobby.download
	const fetchable = () => !props.parts.includes('engine')
	const auto = () => settings()?.play.autoDownload ?? true
	/** Rust fetches nothing here before the player does something. */
	const held = () => room.content()?.held ?? false
	/** The engine's own card, below the pills, which names the engine itself. */
	const engineCard = () =>
		!fetchable() &&
		download().state !== 'running' &&
		download().state !== 'failed'
	const named = () =>
		engineCard() ? props.parts.filter((part) => part !== 'engine') : props.parts

	async function start() {
		try {
			await room.io.downloadMissing()
		} catch (error) {
			pushNotice('warning', describeError(error))
		}
	}

	return (
		<>
			<Show when={named().length > 0}>
				<span class='chip warn'>Missing {named().join(', ')}</span>
			</Show>
			{/* The fallback is the point: with auto-download on and the engine
          already here, none of the arms matched and the row offered nothing
          at all — a dead end one second after the engine landed. */}
			<Switch
				fallback={
					<button class='chip-choice' onClick={start}>
						Download
					</button>
				}
			>
				<Match when={download().state === 'running'}>
					{(() => {
						const running = () =>
							download() as Extract<DownloadStatus, { state: 'running' }>
						const percent = () =>
							Math.round((downloadFraction(running()) ?? 0) * 100)
						// The chip is the glass here; the arrow inside carries none.
						return (
							<>
								<span
									class='chip running sync-chip'
									title={running().what}
									style={{ '--fill': `${percent()}%` }}
								>
									<SyncIcon fraction={null} running label='Downloading' />
									{percent()}%
								</span>
								<button onClick={() => void api.stopDownload()}>Stop</button>
							</>
						)
					})()}
				</Match>
				<Match when={download().state === 'failed'}>
					<span class='chip warn'>Download failed</span>
					<button class='chip-choice' onClick={start}>
						Retry
					</button>
				</Match>
				<Match when={!fetchable()}>
					{/* A room that names no engine yet -- a first run -- asks for
              the newest there is, and is given its name once it lands. */}
					<GetEngine
						version={props.engineVersion}
						auto={auto() && !held()}
						onDone={() => {
							// Pressed for, so the rest follows as in any lobby.
							if (auto() && held())
								void room.io.downloadMissing().catch(() => {})
						}}
					/>
				</Match>
			</Switch>
		</>
	)
}

function Line(props: {
	line: ChatLine
	/** The rows of the host table this line opens. */
	rows?: string[]
	mine?: boolean
}) {
	return (
		<div
			class={`line ${props.line.kind}`}
			classList={{ named: props.line.mention }}
		>
			<span class='at'>{clock(props.line.at)}</span>
			<span
				class='from'
				onClick={(event) =>
					// A system line's "from" names the app or the server, not a person
					// there is anything to be done about.
					props.line.kind !== 'system' &&
					props.line.from &&
					showPlayerMenu(props.line.from, event)
				}
			>
				{props.line.from}
			</span>
			<ChatText line={props.line} rows={props.rows} mine={props.mine} />
		</div>
	)
}
