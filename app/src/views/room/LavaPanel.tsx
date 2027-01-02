import { createMemo, createSignal, For, type JSX, Show } from 'solid-js'
import type { GameSeatView } from '../../ipc/bindings/GameSeatView'
import type { LavaMember } from '../../ipc/bindings/LavaMember'
import type { LavaRoom } from '../../ipc/bindings/LavaRoom'
import { describeError } from '../../ipc/client'
import { forceLine } from '../../lib/lava/command'
import { losText, teamLos } from '../../lib/lava/display'
import { memberOf } from '../../lib/lava/room'
import {
	lavaSplit,
	type Odds,
	type Seated,
	startedOdds,
} from '../../lib/lava/split'
import { isBoss } from '../../lib/roster'
import { meanSkill, parseSkill, type Skill } from '../../lib/skill'
import { pushNotice } from '../../store/chat'
import type { RoomModel } from './model'
import { useRoom } from './model'
import { balancing, bossing, unheard } from './move'

/** lavabalance's bot account: where it bosses a room, the room is its to balance. */
export const LAVABALANCE_BOT = 'lavabalance'

/** What the panel's button would do, or why there is none. */
export type LavaAction =
	| { kind: 'send'; label: string; lines: string[] }
	| { kind: 'none'; reason: string }

/**
 * What a press would send in this room. Nothing is sent from here: the
 * decision alone, so every row of the table in the plan is a test.
 */
export function lavaAction(
	room: Pick<RoomModel, 'caps' | 'my' | 'me' | 'running' | 'battle'>,
	split: ReturnType<typeof lavaSplit>,
): LavaAction {
	if (room.running() !== null) {
		return { kind: 'none', reason: 'A game is running.' }
	}
	if (
		room.battle()?.members.includes(LAVABALANCE_BOT) &&
		isBoss(room.my()?.boss, LAVABALANCE_BOT)
	) {
		return {
			kind: 'none',
			reason: 'lavabalance’s own bot balances this room: ask it with .balance.',
		}
	}
	if (split.kind === 'blocked') return { kind: 'none', reason: split.reason }
	if (split.moved.length === 0) {
		return {
			kind: 'none',
			reason: 'The teams are already even by LOS, or as even as they can be.',
		}
	}
	const quiet = unheard(room as RoomModel)
	if (quiet !== null) return { kind: 'none', reason: quiet }
	const boss = bossing(room as RoomModel)
	const selfBalancing = balancing(room as RoomModel)
	if (!boss && selfBalancing) {
		return {
			kind: 'none',
			reason: 'The room balances itself, and only a boss can turn that off.',
		}
	}
	const line = forceLine(split.teams, !boss)
	if (line.kind === 'none') return line
	if (!boss) return { kind: 'send', label: 'Call a vote', lines: [line.line] }
	if (selfBalancing) {
		return {
			kind: 'send',
			label: 'Turn off autobalance and apply',
			lines: ['!set autoBalance off', line.line],
		}
	}
	return { kind: 'send', label: 'Apply', lines: [line.line] }
}

/** A team's mean ratings, at the end of its header in its columns' order. */
export function TeamMeans(props: {
	skills: Array<Skill | null>
	members: Array<LavaMember | undefined>
}): JSX.Element {
	const skill = () => meanSkill(props.skills)?.toFixed(1)
	const los = () => teamLos(props.members)?.toFixed(1)
	return (
		<Show when={skill() ?? los()}>
			<span class='os'>
				avg
				<Show when={skill()}>
					<span class='mean' title='Mean OpenSkill of everybody rated'>
						{skill()}
					</span>
				</Show>
				<Show when={los()}>
					<span
						class='mean los'
						title='Mean lava skill (LOS) from lavabalance, newcomers counted as it counts them'
					>
						{los()}
					</span>
				</Show>
			</span>
		</Show>
	)
}

type SkillOf = (name: string) => Skill | null

/** OpenSkill as BAR states it. A figure guessed from rank is not one. */
function statedOs(skill: Skill | null): number | null {
	return skill?.origin === 'plugin' || skill?.origin === 'exact'
		? skill.value
		: null
}

const percent = (chance: number) => `${(chance * 100).toFixed(1)}%`

/** `92.4% → 50.0%`, or the split's chance alone where nothing is compared. */
const oddsText = ({ split, now }: Odds) =>
	now === null ? percent(split) : `${percent(now)} → ${percent(split)}`

/** A chance by each way of counting, with how it counts under the pointer. */
function Chances(props: { los: Odds; model: Odds | null }): JSX.Element {
	return (
		<>
			<span title='By lava skill (LOS) alone, as lavabalance counts it'>
				LOS {oddsText(props.los)}
			</span>
			<Show when={props.model}>
				{(model) => (
					<>
						{' · '}
						<span title='By lava skill (LOS), the three best of each side, lava games in the past 7 days and OpenSkill (OS). On trial: its best split is its own, but the teams shown are by LOS.'>
							LOS+OS {oddsText(model())}
						</span>
					</>
				)}
			</Show>
		</>
	)
}

/**
 * Copies the selected names as one line, where a browser puts each on its own,
 * and without their `(31)`. No name has a parenthesis in it.
 */
function copyNames(event: ClipboardEvent) {
	const selected = window.getSelection()?.toString() ?? ''
	const names = selected.replace(/(\s|\(\S*)+/g, ' ').trim()
	if (!names) return
	event.clipboardData?.setData('text/plain', names)
	event.preventDefault()
}

/** Who is seated, on the ally team the room shows them on. */
function seatedIn(room: RoomModel, skillOf: SkillOf): Seated[] {
	const users = room.users()
	return (room.battle()?.members ?? []).flatMap((name) => {
		const status = users[name]?.battleStatus
		return status?.player
			? [{ name, allyTeam: status.allyTeam, os: statedOs(skillOf(name)) }]
			: []
	})
}

/** Who the running game started with, on the ally team they started on. */
const starters = (seats: GameSeatView[]): Seated[] =>
	seats.map(({ name, allyTeam, skill }) => ({
		name,
		allyTeam,
		os: skill === null ? undefined : statedOs(parseSkill(skill, undefined)),
	}))

/**
 * A lava room's strip: where the ratings come from, how even the running game
 * started, and the most even split for the people seated, ready to apply where
 * the room lets us.
 */
export function LavaPanel(props: {
	lava: LavaRoom | null
	skillOf: SkillOf
}): JSX.Element {
	const room = useRoom()
	const [open, setOpen] = createSignal(false)
	const [sending, setSending] = createSignal(false)
	const split = createMemo(() =>
		props.lava ? lavaSplit(props.lava, seatedIn(room, props.skillOf)) : null,
	)
	const action = createMemo(() => {
		const s = split()
		return s ? lavaAction(room, s) : null
	})
	const started = createMemo(() => {
		const start = props.lava?.started
		const seats = room.my()?.gameRoster?.seats
		return start && seats ? startedOdds(start, starters(seats)) : null
	})
	const startedLine = () => (
		<Show when={started()}>
			{(odds) => (
				<div class='lava-odds'>
					{'This game, as started → best split: Team 1 wins '}
					<Chances los={odds().los} model={odds().model} />
				</div>
			)}
		</Show>
	)
	/** Whether the teams as seated can be counted, to set the split against. */
	const compared = () => {
		const s = split()
		return s?.kind === 'split' && s.los.now !== null
	}
	/**
	 * Each way of counting is given its own best split; the teams above are the
	 * one by LOS. While a game runs, the figures are the next game's.
	 */
	const splitLabel = () => {
		if (room.running() !== null)
			return compared()
				? 'Next game, current teams → best split: Team 1 wins '
				: 'Next game, with the best split: Team 1 wins '
		return compared()
			? 'Team 1 wins, current teams → best split: '
			: 'Team 1 wins with the best split: '
	}
	const asOf = () => {
		const at = new Date(props.lava?.checkedAt ?? '')
		return Number.isNaN(at.getTime())
			? ''
			: at.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
	}

	async function send(lines: string[]) {
		setSending(true)
		try {
			for (const line of lines) await room.io.sayBattle(line)
			setOpen(false)
		} catch (error) {
			pushNotice('warning', `Balance: ${describeError(error)}`)
		} finally {
			setSending(false)
		}
	}

	const name = (who: string) => {
		const text = losText(memberOf(props.lava, who))
		return text ? `${who} ${text}` : who
	}

	return (
		<Show when={props.lava}>
			{(lava) => (
				<section class='lava-panel' classList={{ stale: lava().stale }}>
					<div class='lava-strip'>
						<span class='filter-label'>Lava</span>
						<span
							class='muted'
							title='LOS: lavabalance’s lava-only skill rating'
						>
							ratings from lavabalance{asOf() ? `, as of ${asOf()}` : ''}
							{lava().stale ? ' (old)' : ''}
						</span>
						<button
							type='button'
							class='lava-open'
							aria-expanded={open()}
							onClick={() => setOpen(!open())}
						>
							{open() ? 'Hide split' : 'Balance…'}
						</button>
					</div>
					<Show when={open()}>
						<div class='lava-split'>
							<Show
								when={(() => {
									const s = split()
									return s?.kind === 'split' ? s : null
								})()}
								fallback={
									<>
										{startedLine()}
										<span class='muted'>
											{(() => {
												const s = split()
												return s?.kind === 'blocked' ? s.reason : ''
											})()}
										</span>
									</>
								}
							>
								{(s) => (
									<>
										<div class='lava-teams' onCopy={copyNames}>
											<For each={s().teams}>
												{(team, index) => (
													<div class='lava-team'>
														<span class='lava-team-name'>
															Team {index() + 1}
														</span>
														<For each={team}>
															{(who) => (
																<span
																	class='lava-who'
																	classList={{ moved: s().moved.includes(who) }}
																>
																	{name(who)}
																</span>
															)}
														</For>
													</div>
												)}
											</For>
										</div>
										{startedLine()}
										<div class='lava-odds'>
											{splitLabel()}
											<Chances los={s().los} model={s().model} />
											{' · '}
											{s().moved.length} change side
										</div>
									</>
								)}
							</Show>
							<Show when={action()}>
								{(a) => {
									const now = a()
									return now.kind === 'send' ? (
										<button
											type='button'
											class='lava-apply'
											disabled={sending()}
											title={now.lines.join('\n')}
											onClick={() => void send(now.lines)}
										>
											{now.label}
										</button>
									) : (
										<Show when={split()?.kind === 'split'}>
											<span class='muted'>{now.reason}</span>
										</Show>
									)
								}}
							</Show>
						</div>
					</Show>
				</section>
			)}
		</Show>
	)
}
