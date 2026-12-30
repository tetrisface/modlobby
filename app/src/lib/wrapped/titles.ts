/** The film's cards. `t` is always the seconds since the card came up. */
import type { FilmedShot } from '../../ipc/bindings/FilmedShot'
import type { Footage } from '../../ipc/bindings/Footage'
import type { WrappedPick } from '../../ipc/bindings/WrappedPick'
import type { WrappedPlayedMap } from '../../ipc/bindings/WrappedPlayedMap'
import type { WrappedSeason } from '../../ipc/bindings/WrappedSeason'
import type { WrappedStreak } from '../../ipc/bindings/WrappedStreak'
import {
	type Ctx,
	DARK,
	GOLD,
	ICE,
	PAPER,
	RED,
	WIDTH,
	clamp,
	disc,
	ease,
	glow,
	label,
	line,
	medal,
	polygon,
	rule,
} from './paint'
import {
	FPS,
	MONTHS,
	clock,
	count,
	dayLabel,
	plural,
	victories,
} from './season'

/** The frames a burst is counted over. */
const BURST = 3 * FPS

const minutes = (seconds: number) => Math.floor(seconds / 60)

export function masthead(
	ctx: Ctx,
	year: number,
	caption: string,
	{ left, right, y } = { left: 134, right: 1800, y: 122 },
) {
	source(ctx, year, left, y)
	label(ctx, right, y, caption, 23, {
		color: ICE,
		align: 'right',
		space: 4,
		width: 900,
	})
}

const source = (ctx: Ctx, year: number, x: number, y: number) =>
	label(ctx, x, y, `pve.bar Wrapped   /   ${year}`, 26, { space: 4 })

/** Where the film is from, over a battle: where the masthead has it. */
export function mark(ctx: Ctx, year: number) {
	glow(ctx, 350, 118, 1500, 360, DARK, 240)
	source(ctx, year, 134, 122)
}

/** Whose game is seen in the footage: small, at the very foot of the picture. */
export function credit(ctx: Ctx, y = 1054) {
	const text = 'Game footage: Beyond All Reason and its artists'
	label(ctx, WIDTH / 2, y, text, 22, {
		color: ICE,
		align: 'center',
		space: 1,
	})
}

/** `health` is what the player's commander had left, where that is seen. */
export function opening(
	ctx: Ctx,
	feature: WrappedPick,
	t: number,
	health?: number,
) {
	glow(ctx, 300, 900, 2200, 1100, DARK, 241)
	if (health !== undefined && t >= 3) {
		const left = `${Math.max(1, Math.round(100 * health))}% HP`
		label(ctx, 120, 745, left, 180, { color: GOLD })
		label(ctx, 130, 896, 'YOUR COMMANDER SURVIVED', 33, { space: 5 })
		return
	}
	rule(ctx, 134, 672, 200 * ease(t))
	label(ctx, 135, 754, feature.opponent.toUpperCase(), 33, {
		color: GOLD,
		space: 6,
	})
	label(ctx, 125, 878, feature.map.toUpperCase(), 139, {
		width: 1540,
		reveal: ease(t * 0.8),
	})
}

export function title(ctx: Ctx, year: number, player: string, t: number) {
	const u = ease(t * 2.7)
	glow(ctx, 960, 511, 1820, 840, '#ec9026', 94 - 64 * u)
	label(ctx, 960, 331, `pve.bar  ${year}`, 52, {
		color: GOLD,
		align: 'center',
		space: 12,
	})
	label(ctx, 960, 545, 'WRAPPED', 394, {
		align: 'center',
		scale: 1.28 - 0.28 * u,
		width: 1840,
	})
	const w = 720 * u
	if (w > 10) {
		rule(ctx, 960 - w, 740, 2 * w)
		glow(ctx, 960 + w, 740, 540, 70, GOLD, 180)
	}
	label(ctx, 960, 828, player, 51, {
		align: 'center',
		space: 7,
		reveal: ease((t - 0.35) * 1.6),
	})
}

const wonBattles = (n: number) => plural(n, 'VICTORY', 'VICTORIES')

export function timeline(ctx: Ctx, season: WrappedSeason, t: number) {
	masthead(ctx, season.year, 'THE CAMPAIGN')
	const { months, maps, wins } = season
	const peak = Math.max(...months)
	const u = ease(t * 0.7)
	label(ctx, 126, 358, Math.round(u * wins), 276, { color: GOLD })
	label(ctx, 136, 531, wonBattles(wins), 118)
	const played = `${maps.length} ${plural(maps.length, 'MAP', 'MAPS')}`
	label(ctx, 138, 658, played, 30, { color: ICE, space: 4 })
	months.forEach((battles, i) => {
		const x = 803 + i * 84
		const height = ((358 * battles) / peak) * ease((t - i * 0.13) * 1.2)
		const color = battles === peak ? GOLD : '#779caa'
		if (height > 1) {
			ctx.fillStyle = color
			ctx.fillRect(x, 721 - height, 49, height + 1)
			ctx.fillStyle = PAPER
			ctx.fillRect(x, 720 - height, 49, 5)
		}
		label(ctx, x + 24, 768, MONTHS[i]!, 20, {
			color,
			align: 'center',
			space: 2,
		})
	})
	rule(ctx, 796, 727, 1008)
	const busiest = `${MONTHS[months.indexOf(peak)]}   /   MOST ACTIVE MONTH`
	label(ctx, 803, 252, busiest, 36, {
		color: GOLD,
		space: 5,
		reveal: ease(t - 1.6),
	})
	label(ctx, 138, 935, `THROUGH  ${season.through}`, 23, {
		color: ICE,
		space: 5,
	})
}

export function homeTurf(ctx: Ctx, season: WrappedSeason, t: number) {
	masthead(ctx, season.year, 'TYPICAL YOU')
	label(ctx, 128, 312, 'YOUR HOME TURF', 33, { color: GOLD, space: 8 })
	label(ctx, 119, 490, season.maps[0]!.name.toUpperCase(), 234, {
		width: 1590,
		reveal: ease(t * 1.9),
	})
	rule(ctx, 129, 631, 170)
	const wins = season.homeWins
	label(ctx, 129, 746, `${wins} ${wonBattles(wins)} HERE`, 103)
	label(ctx, 132, 890, 'YOUR MOST PLAYED MAP', 29, {
		color: ICE,
		space: 4,
		reveal: ease(t - 1),
	})
}

export function streak(
	ctx: Ctx,
	year: number,
	{ wins, first, last }: WrappedStreak,
	t: number,
) {
	masthead(ctx, year, 'PERSONAL BEST')
	const caption = wins > 1 ? 'LONGEST WIN STREAK' : 'BREAKTHROUGH'
	label(ctx, 126, 262, caption, 36, { color: GOLD, space: 7 })
	label(ctx, 118, 486, wins > 1 ? `${wins} IN A ROW` : 'FIRST VICTORY', 204, {
		width: 1610,
	})
	const step = 1630 / wins
	const edge = Math.min(18, step * 0.28)
	for (let i = 0; i < wins; i++) {
		const x = 134 + i * step
		polygon(ctx, i / wins < ease(t / 2.1) ? GOLD : '#384b55', [
			[x + 18, 661],
			[x + 18 + step - edge, 661],
			[x + step - edge, 741],
			[x, 741],
		])
	}
	const span = first === last ? [first] : [first, last]
	label(ctx, 134, 851, span.map(dayLabel).join('    /    '), 31, {
		color: ICE,
		space: 4,
	})
}

/** The defeats before the featured battle, or without any, the battle itself. */
export function setbacks(ctx: Ctx, season: WrappedSeason, t: number) {
	const feature = season.picks[0]!
	masthead(ctx, season.year, feature.opponent.toUpperCase())
	label(ctx, 130, 263, feature.map.toUpperCase(), 45, {
		color: ICE,
		space: 7,
		width: 1540,
	})
	const losses = season.setbacks.map((loss, i) => ({ ...loss, no: i + 1 }))
	if (losses.length === 0) {
		label(ctx, 126, 487, 'THE MISSION', 216)
		const team = `${feature.size} ${plural(feature.size, 'COMMANDER', 'COMMANDERS')}`
		label(
			ctx,
			136,
			720,
			`${team}    /    ${minutes(feature.seconds)} MINUTES`,
			48,
			{ color: GOLD, space: 6 },
		)
		return
	}
	const shown = losses.length > 3 ? [losses[0]!, ...losses.slice(-2)] : losses
	const interval = 6 / shown.length
	const slot = Math.min(shown.length - 1, Math.floor(t / interval))
	const { no, seconds } = shown[slot]!
	const beat = t - slot * interval
	label(ctx, 120, 474, `${no} ${plural(no, 'DEFEAT', 'DEFEATS')}.`, 232, {
		space: 1,
		scale: 1 + 0.14 * (1 - ease(beat * 2)),
		width: 1200,
	})
	label(ctx, 1770, 436, clock(seconds), 147, { color: RED, align: 'right' })
	label(ctx, 1768, 547, 'BATTLE TIME', 28, {
		color: ICE,
		align: 'right',
		space: 6,
	})
	line(ctx, '#65392e', 2, [
		[135, 760],
		[1780, 760],
	])
	line(ctx, RED, 3, [
		[135, 760],
		[135 + (1645 * t) / 6, 760],
	])
	shown.forEach((loss, i) => {
		const at = i * interval
		if (t < at) return
		const k = ease(t - at)
		const x = 145 + (i * 1645) / shown.length
		glow(ctx, x, 760, 750, 450, RED, 125 - 87 * k)
		polygon(ctx, RED, [
			[x - 12, 760],
			[x, 748],
			[x + 12, 760],
			[x, 772],
		])
		label(ctx, x, 675, dayLabel(loss.day), 81, {
			color: RED,
			scale: 0.88 + 0.12 * k,
		})
		const attempt = `ATTEMPT  ${String(loss.no).padStart(2, '0')}`
		label(ctx, x, 825, attempt, 24, { color: ICE, space: 4 })
	})
}

/** A number that belongs to the replay's `frame` on screen. */
export function readout(
	ctx: Ctx,
	caption: string,
	value: number,
	frame: number,
) {
	glow(ctx, 225, 825, 1860, 1000, DARK, 255)
	glow(ctx, 240, 805, 1380, 720, DARK, 236)
	label(ctx, 136, 664, caption, 30, { color: GOLD, space: 5 })
	label(ctx, 128, 792, count(value), 218, { width: 680 })
	label(ctx, 136, 934, `${clock(frame / FPS)}   /   REPLAY TIME`, 25, {
		space: 4,
	})
}

/** The player's income in `metal` up to `frame`, where that second is known. */
export function income(ctx: Ctx, metal: Footage['metal'], frame: number) {
	const second = Math.floor(frame / FPS) * FPS
	const known = metal.filter(([at]) => at <= second)
	if (known.at(-1)?.[0] !== second) return
	const samples = known.map(([, income]) => income)
	const now = samples.at(-1)!
	glow(ctx, 1650, 859, 1280, 840, DARK, 250)
	glow(ctx, 1640, 852, 820, 560, DARK, 215)
	label(ctx, 1790, 740, 'METAL  /  SEC', 26, {
		color: ICE,
		align: 'right',
		space: 5,
	})
	const reading = now.toLocaleString('en-US', {
		minimumFractionDigits: 1,
		maximumFractionDigits: 1,
	})
	label(ctx, 1790, 831, reading, 142, { align: 'right', width: 480 })
	if (samples.length < 2) return
	const peak = samples.reduce((a, b) => Math.max(a, b), 1)
	const at = (value: number, i: number) =>
		[
			1420 + (i * 356) / (samples.length - 1),
			961 - (56 * value) / peak,
		] as const
	line(ctx, '#73ddd1', 4, samples.map(at))
	disc(ctx, PAPER, ...at(now, samples.length - 1), 6)
}

/** Damage or kills counting up over a shot's three seconds that count. */
export function counter(ctx: Ctx, shot: FilmedShot, frame: number) {
	const from = Math.max(0, shot.hits.at(-1)![0] - shot.start + 1 - BURST)
	if (frame < from) return
	const kills = shot.moment === 'kills'
	const progress = Math.min(1, (frame - from + 1) / BURST)
	const u = ease((frame - from + 1) / 9)
	const x = 118 - 60 * (1 - u)
	const done = shot.hits
		.filter(([at]) => at <= shot.start + frame)
		.reduce((sum, [, value]) => sum + value, 0)
	glow(ctx, x + 140, 830, 1550, 850, '#02080e', 246)
	glow(ctx, x + 182, 804, 1080, 655, '#02080e', 222)
	const caption = kills ? 'UNITS DESTROYED' : 'DAMAGE DEALT'
	label(ctx, x + 7, 638, caption, 32, { color: GOLD, space: 5 })
	label(ctx, x, 775, count(Math.round(done)), kills ? 260 : 222, {
		scale: 1 + 0.1 * (1 - u),
		width: 650,
	})
	for (let i = 0; i < 30; i++) {
		const lit = i < Math.round(30 * progress)
		rule(ctx, x + 10 + 15 * i, 903, 11, lit ? GOLD : '#526069')
	}
	label(ctx, x + 8, 950, 'IN THREE SECONDS', 22, { space: 4 })
	if (progress === 1) {
		const light = 135 * (1 - ease((frame - from - BURST) / 18))
		glow(ctx, x + 200, 900, 860, 85, GOLD, light)
	}
}

/** The season's totals, for a battle there is nothing else to show of. */
export function record(ctx: Ctx, season: WrappedSeason, t: number) {
	masthead(ctx, season.year, 'SEASON RECORD')
	const [value, caption] =
		t < 18
			? [
					season.modeWins,
					`${season.picks[0]!.mode.toUpperCase()} ${wonBattles(season.modeWins)}`,
				]
			: [season.mapWins, `${wonBattles(season.mapWins)} ON THIS MAP`]
	label(ctx, 960, 469, value, 414, {
		color: GOLD,
		align: 'center',
		scale: 0.95 + 0.05 * ease(t % 6),
	})
	label(ctx, 960, 761, caption, 88, { align: 'center', space: 6 })
}

export function result(
	ctx: Ctx,
	year: number,
	feature: WrappedPick,
	t: number,
) {
	masthead(ctx, year, dayLabel(feature.day))
	const light = feature.won ? GOLD : RED
	glow(ctx, 960, 555, 2080, 960, light, 56 - 35 * ease(t / 4))
	label(ctx, 960, 280, feature.opponent.toUpperCase(), 44, {
		color: GOLD,
		align: 'center',
		space: 10,
	})
	label(ctx, 960, 496, feature.won ? 'VICTORY' : 'LAST STAND', 340, {
		align: 'center',
		scale: 1 + 0.21 * (1 - ease(t * 2.5)),
	})
	const w = 610 * ease(t - 0.25)
	if (w > 0) {
		rule(ctx, 960 - w, 652, 2 * w)
		const spark = 160 * (1 - ease((t - 1) / 2))
		glow(ctx, 960 + w, 652, 490, 60, GOLD, spark)
	}
	label(ctx, 960, 751, feature.map.toUpperCase(), 60, {
		align: 'center',
		space: 8,
		reveal: ease(t - 0.4),
	})
	const team = `${teamOf(feature).toUpperCase()}    /    ${minutes(feature.seconds)} MINUTES`
	label(ctx, 960, 854, team, 26, {
		color: ICE,
		align: 'center',
		space: 4,
		reveal: ease(t - 1.2),
	})
}

/**
 * What a victory's card says over its battle, without how hard it was and the
 * awards: `foot` is where the settings and the moment go.
 */
export function battleTitles(
	ctx: Ctx,
	season: WrappedSeason,
	index: number,
	t: number,
	live: Live,
	foot: number,
) {
	const pick = victories(season)[index]!
	const time = `${clock(live.seconds)} OF ${clock(pick.seconds)}`
	const caption = numbered(season, index)
	heading(ctx, season.year, pick, t, { caption, time, left: 94, right: 1836 })
	label(ctx, 1826, foot, momentOf(live.shot), 28.8, {
		color: GOLD,
		align: 'right',
		space: 3,
		width: 590,
	})
	settings(ctx, pick, 94, foot)
}

/** Where a clip is from and which battle it is, at the top of it. */
export function heading(
	ctx: Ctx,
	year: number,
	pick: WrappedPick,
	t: number,
	{
		caption,
		time = `${minutes(pick.seconds)} MIN`,
		left,
		right,
	}: { caption: string; time?: string; left: number; right: number },
) {
	masthead(ctx, year, caption, { left, right, y: 85 })
	const map = pick.map.toUpperCase()
	label(ctx, left - 15, 167, map, 86, { width: 1010, reveal: ease(t * 2.4) })
	const side = { align: 'right', width: 615 } as const
	label(ctx, right, 145, met(pick), 29, { ...side, color: GOLD, space: 4 })
	const team = `${teamOf(pick).toUpperCase()}   /   ${time}`
	label(ctx, right, 192, team, 25, { ...side, space: 3 })
}

/** What made the battle harder, at the foot of it. */
export function settings(ctx: Ctx, pick: WrappedPick, x: number, y: number) {
	label(ctx, x, y, settingsOf(pick), 30.6, { space: 3, width: 1010 })
}

/** Which of the victories it is. */
const numbered = (season: WrappedSeason, index: number) =>
	`VICTORY   ${index + 1} / ${victories(season).length}`

const met = (pick: WrappedPick) =>
	`${dayLabel(pick.day)}    /    ${pick.opponent.toUpperCase()}`

const settingsOf = (pick: WrappedPick) =>
	pick.settings.join('     /     ').toUpperCase()

export function victory(
	ctx: Ctx,
	season: WrappedSeason,
	index: number,
	t: number,
	live?: Live,
) {
	const pick = victories(season)[index]!
	const rows = live ? OVER_BATTLE : ALONE
	ctx.save()
	if (live) {
		battleTitles(ctx, season, index, t, live, 642)
		// The rows are nine tenths of the size, and nearer the picture's edges.
		ctx.translate(94, 980)
		ctx.scale(0.9, 0.9)
		ctx.translate(-134, -rows.foot)
	} else {
		masthead(ctx, season.year, numbered(season, index))
		const map = pick.map.toUpperCase()
		label(ctx, 132, 211, met(pick), 31, { color: GOLD, space: 6 })
		label(ctx, 120, 313, map, 145, { width: 1580, reveal: ease(t * 2.4) })
		const team = `${teamOf(pick).toUpperCase()}    /    ${minutes(pick.seconds)} MIN`
		label(ctx, 1790, 211, team, 25, { align: 'right', space: 3 })
		label(ctx, 134, 432, settingsOf(pick), 34, { space: 3 })
	}
	rule(ctx, 131, rows.rule, (rows.right - 132) * ease(t * 2))
	difficulty(ctx, pick, t, rows)
	line(ctx, '#52727d', 2, [
		[rows.split, rows.top - 8],
		[rows.split, rows.bottom + 15],
	])
	history(ctx, pick, t, rows)
	line(ctx, '#48606c', 2, [
		[130, rows.foot - 60],
		[rows.right, rows.foot - 60],
	])
	honours(ctx, pick, t, rows)
	ctx.restore()
}

/** The battle behind a victory's card: what is seen of it, and when. */
export type Live = { shot: FilmedShot; seconds: number }

/** Where a victory's rows are, and how large its number is. */
type Rows = {
	rule: number
	top: number
	middle: number
	bottom: number
	foot: number
	number: number
	/** Where line `i` of the `lines` on the right goes. */
	lineAt: (i: number, lines: number) => number
	/** Between the two columns. */
	split: number
	right: number
}
const ALONE: Rows = {
	rule: 493,
	top: 556,
	middle: 670,
	bottom: 795,
	foot: 928,
	number: 211,
	lineAt: (i) => 645 + 75 * i,
	split: 917,
	right: 1790,
}
/**
 * Lower, so the battle shows between them and the map's name. `victory` draws
 * them smaller, so they go on past 1920.
 */
const OVER_BATTLE: Rows = {
	rule: 636,
	top: 685,
	middle: 773,
	bottom: 866,
	foot: 962,
	number: 160,
	// Centred on the number, with a little more room under the headline.
	lineAt: (i, lines) =>
		773 + 60 * (i - (lines - 1) / 2) - (i === 0 && lines > 1 ? 7 : 0),
	split: 1050,
	right: 2058,
}

/** What a shot behind a card shows. */
function momentOf({ moment, hits }: FilmedShot): string {
	if (moment === 'bossDown') return 'FINAL BOSS DOWN'
	if (moment === 'commanderDown') return 'LAST COMMANDER DOWN'
	if (moment === 'opening') return 'OPENING FIRE'
	const amount = Math.round(hits.reduce((sum, [, value]) => sum + value, 0))
	const what =
		moment === 'kills'
			? plural(amount, 'KILL', 'KILLS')
			: moment === 'boss'
				? 'BOSS DAMAGE'
				: 'DAMAGE'
	return `${count(amount)} ${what}   /   ${BURST / FPS} S`
}

const teamOf = ({ size }: WrappedPick) =>
	size === 1 ? 'Solo' : `${size} on your team`

/** How hard the win was next to others, or how long it took. */
function difficulty(ctx: Ctx, pick: WrappedPick, t: number, rows: Rows) {
	const { top, middle, bottom, number } = rows
	const { comparison } = pick
	if (!comparison) {
		label(ctx, 134, top, 'BATTLE TIME', 27, { color: ICE, space: 5 })
		label(ctx, 122, middle, clock(pick.seconds), number, {
			color: GOLD,
			width: 700,
		})
		label(ctx, 134, bottom, 'MINUTES   /   SECONDS', 25, { space: 4 })
		return
	}
	label(ctx, 134, top, 'HARDER THAN', 27, { color: ICE, space: 5 })
	const percent = comparison.percent.toFixed(1).replace(/\.0$/, '')
	label(ctx, 122, middle, `${percent}%`, number, {
		color: GOLD,
		scale: 1 + 0.1 * (1 - ease(t * 1.8)),
		width: 700,
	})
	const peers = `OF ${count(comparison.peers)} ${pick.mode.toUpperCase()} WINS`
	label(ctx, 134, bottom, peers, 25, { space: 2, width: 736 })
}

/** Who had failed at it before, or who was there. */
function history(ctx: Ctx, pick: WrappedPick, t: number, rows: Rows) {
	const players = pick.comparison?.priorPlayers
	const defeats = pick.comparison?.priorDefeats
	const x = rows.split + 66
	const lines: string[] = []
	if (defeats)
		lines.push(
			`${count(defeats)} earlier ${plural(defeats, 'defeat', 'defeats')} here for other ${pick.size === 1 ? 'players' : 'teams'}`,
		)
	if (players)
		lines.push(
			`${count(players)} other ${plural(players, 'player', 'players')} had lost here`,
			'without a win before yours.',
		)
	if (lines.length === 0) {
		lines.push(teamOf(pick), `${minutes(pick.seconds)} minutes in battle.`)
		label(ctx, x, rows.top, 'YOUR VICTORY', 24, { color: ICE, space: 3 })
	}
	lines.forEach((text, i) => {
		const first = i === 0
		label(
			ctx,
			x,
			rows.lineAt(i, lines.length),
			first ? text.toUpperCase() : text,
			first ? 72 : 47,
			{ width: rows.right - x, reveal: ease((t - 0.3 - 0.16 * i) * 1.7) },
		)
	})
}

function honours(ctx: Ctx, pick: WrappedPick, t: number, rows: Rows) {
	const { foot, right } = rows
	const own = [...(pick.size === 1 ? ['Solo victory'] : []), ...pick.awards]
	const team = `Team victory   /   ${pick.size} players   /   ${minutes(pick.seconds)} minutes`
	const awards = own.length > 0 ? own : [team]
	const step = Math.floor((right - 120) / awards.length)
	awards.forEach((award, i) => {
		const u = ease((t - 1 - i * 0.19) * 1.6)
		if (u === 0) return
		const x = 153 + i * step
		medal(ctx, x, foot)
		label(ctx, x + 43, foot, award.toUpperCase(), 26, {
			color: GOLD,
			space: 2,
			width: step - 105,
			reveal: u,
		})
	})
}

type Bar = { x: number; y: number; width: number; height: number }

/** How often a map was played next to the favourite, which is the first. */
function mapBar(
	ctx: Ctx,
	{ x, y, width, height }: Bar,
	share: number,
	first: boolean,
	progress: number,
) {
	line(ctx, '#304957', 2, [
		[x, y],
		[x + width, y],
	])
	if (progress <= 0) return
	const length = Math.max(3, width * share) * progress
	ctx.fillStyle = first ? GOLD : '#74afbe'
	ctx.fillRect(x, y - height / 2, length, height)
	line(ctx, PAPER, 2, [
		[x + length, y - height / 2],
		[x + length, y + height / 2],
	])
}

/** Every map, read down each column. */
function mapChart(
	ctx: Ctx,
	maps: WrappedPlayedMap[],
	t: number,
	top: number,
	columns: number,
	left: number,
) {
	const rows = Math.ceil(maps.length / columns)
	const step = Math.min(68, (988 - top) / rows)
	const stride = (1792 - left + 38) / columns
	const width = stride - 38
	const names = Math.min(386, width * 0.62)
	const height = clamp(step * 0.27, 3, 14)
	maps.forEach((map, i) => {
		const x = left + Math.floor(i / rows) * stride
		const y = top + ((i % rows) + 0.5) * step
		label(ctx, x, y, map.name, Math.min(30, Math.round(step * 0.8)), {
			color: i === 0 ? GOLD : PAPER,
			width: names - 12,
		})
		mapBar(
			ctx,
			{ x: x + names, y, width: width - names, height },
			map.battles / maps[0]!.battles,
			i === 0,
			ease(t * 1.6 - (i / maps.length) * 0.7),
		)
	})
}

/**
 * The card the film ends on, and the picture that is saved. `bosses` were
 * finished by the player in the featured battle.
 */
export function card(
	ctx: Ctx,
	season: WrappedSeason,
	player: string,
	t: number,
	bosses: number,
) {
	const { maps, year, awards } = season
	const kills = `${bosses} BOSS ${plural(bosses, 'KILL', 'KILLS')} IN THE FEATURED REPLAY`
	const favourite = maps[0]!.name.toUpperCase()
	const dense = maps.length > 40
	masthead(ctx, year, `THROUGH   ${season.through}`)
	label(ctx, 118, dense ? 222 : 258, player, dense ? 114 : 164, { width: 1190 })
	label(ctx, 1798, dense ? 226 : 262, year, dense ? 118 : 168, {
		color: GOLD,
		align: 'right',
	})
	rule(ctx, 130, dense ? 297 : 372, 1660)

	const stats: [number, string][] = [[season.wins, wonBattles(season.wins)]]
	if (awards)
		stats.push([awards.count, awards.complete ? 'AWARDS' : 'VERIFIED AWARDS'])
	if (season.streak) stats.push([season.streak.wins, 'BEST WIN STREAK'])
	stats.push([maps.length, plural(maps.length, 'MAP', 'MAPS')])
	stats.forEach(([n, caption], i) => {
		const x = 130 + Math.floor((i * 1680) / stats.length)
		label(ctx, x, dense ? 376 : 483, count(n), dense ? 104 : 138, {
			width: 360,
		})
		label(ctx, x + 6, dense ? 456 : 591, caption, 26, {
			color: GOLD,
			space: 4,
			width: 378,
		})
	})
	const under = dense ? 498 : 655
	line(ctx, '#556572', 2, [
		[130, under],
		[1790, under],
	])
	if (bosses > 0 && maps.length <= 2)
		label(ctx, 1790, 715, kills, 23, { color: GOLD, align: 'right', space: 3 })

	const caption = (x: number, y: number, text: string, size = 24) =>
		label(ctx, x, y, text, size, { color: ICE, space: 4 })
	if (maps.length === 1) {
		caption(134, 715, 'ONE MAP ALL YEAR')
		label(ctx, 130, 835, favourite, 134, { width: 1640 })
		const bar = { x: 134, y: 946, width: 1656, height: 14 }
		mapBar(ctx, bar, 1, true, ease(t * 1.6))
		return
	}
	if (maps.length === 2) {
		caption(134, 715, 'MAPS BY FREQUENCY')
		maps.forEach((map, i) => {
			const y = 808 + i * 120
			label(ctx, 130, y, map.name.toUpperCase(), 83, { width: 690 })
			mapBar(
				ctx,
				{ x: 898, y, width: 892, height: 24 },
				map.battles / maps[0]!.battles,
				i === 0,
				ease(t * 1.6 - i * 0.35),
			)
		})
		return
	}
	if (maps.length > 16) {
		const columns = dense
			? Math.ceil(Math.sqrt(maps.length / 3.5))
			: Math.ceil(maps.length / 10)
		caption(134, under + 40, 'MAPS BY FREQUENCY')
		const lead = bosses > 0 ? kills : `MOST PLAYED   /   ${favourite}`
		label(ctx, 1790, under + 40, lead, 23, {
			color: GOLD,
			align: 'right',
			space: 3,
			width: 1100,
		})
		mapChart(ctx, maps, t, under + 70, columns, 134)
		return
	}
	caption(134, 715, 'MOST PLAYED')
	label(ctx, 130, 790, favourite, 81, { width: 695 })
	if (bosses > 0)
		label(ctx, 134, 934, kills, 23, { color: GOLD, space: 2, width: 690 })
	else {
		caption(134, 886, 'RUNNER-UP', 23)
		label(ctx, 134, 946, maps[1]!.name.toUpperCase(), 39, { width: 695 })
	}
	caption(898, 715, 'MAPS BY FREQUENCY')
	mapChart(ctx, maps, t, 743, Math.ceil(maps.length / 8), 898)
}
