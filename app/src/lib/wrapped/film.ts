/** The film, one frame at a time. */
import type { BuildOrders } from '../../ipc/bindings/BuildOrders'
import type { FilmedShot } from '../../ipc/bindings/FilmedShot'
import type { Footage } from '../../ipc/bindings/Footage'
import type { FootageMoment } from '../../ipc/bindings/FootageMoment'
import type { WrappedSeason } from '../../ipc/bindings/WrappedSeason'
import {
	type Ctx,
	DARK,
	HEIGHT,
	WIDTH,
	clamp,
	cover,
	dusk,
	ease,
	fade,
	glow,
	landscape,
	lintels,
	sparks,
	surface,
	vignette,
	wipe,
} from './paint'
import { Relief, countUntil } from './relief'
import {
	CARD_SECONDS,
	FEATURE_AT,
	FPS,
	VICTORIES_AT,
	VICTORY_SECONDS,
	filmSeconds,
} from './season'
import { SHOT_SECONDS, Stills } from './stills'
import * as card from './titles'

/** What the battles give the film, each list by the season's picks. */
export type Material = {
	orders: readonly (BuildOrders | null)[]
	footage: readonly (Footage | null)[]
	/** The address the stills of the footage are under. */
	stills: string
}

export const NOTHING: Material = { orders: [], footage: [], stills: '' }

/** What a film is made of. Everything drawn follows from this and the frame. */
export type Film = {
	season: WrappedSeason
	player: string
	seconds: number
	/** Each pick's build orders, where its recording gave any. */
	reliefs: (Relief | null)[]
	/** The featured battle's own scenes, where it was filmed. */
	feature: Feature | null
	/** Whether the board comes down to the first fight. */
	lands: boolean
	/** What is seen behind each victory's card. */
	cards: (Cut | null)[]
	bosses: number
	stills: Stills
	field: OffscreenCanvas
	corners: OffscreenCanvas
	/** Where a picture is put together before it is drawn. */
	scratch: ReturnType<typeof surface>
}

/** What is played and saved, one frame at a time. */
export type Video = {
	seconds: number
	/** The frame shown before it is started. */
	poster: number
	/**
	 * Has the stills of frame `n` and the `ahead` after it fetched. Answers when
	 * frame `n` can be drawn, or null when it can be now.
	 */
	prepare: (n: number, ahead: number) => Promise<void> | null
	draw: (ctx: Ctx, n: number) => void
	/** Where in its music it begins, in seconds, if not with it. */
	from?: number
}

/** The film as the page plays it. */
export const filmVideo = (film: Film): Video => ({
	seconds: film.seconds,
	poster: 54,
	prepare: (n, ahead) => prepare(film, n, ahead),
	draw: (ctx, n) => draw(ctx, n, film),
})

/** A shot, and the battle it is of. */
export type Cut = { battle: string; shot: FilmedShot }

type Feature = {
	footage: Footage
	wide?: Cut
	close?: Cut
	/** The most damage and the most kills, as they happened. */
	action: Cut[]
}

function featureOf(footage: Footage | null | undefined): Feature | null {
	if (!footage) return null
	const { battle } = footage
	const scenes = footage.shots
		.filter((shot) => shot.card === null)
		.map((shot) => ({ battle, shot }))
	const of = (moment: FootageMoment) =>
		scenes.find(({ shot }) => shot.moment === moment)
	return {
		footage,
		wide: of('wide'),
		close: of('close'),
		action: scenes.filter(({ shot }) =>
			['damage', 'kills'].includes(shot.moment),
		),
	}
}

/** With fewer blocks than this in sight the board looks empty. */
const SPARSE = 12

/** Whether some of the base is in sight from the first fight. */
function landsOf(relief: Relief | null, feature: Feature | null): boolean {
	const { wide, footage } = feature ?? {}
	if (!relief || !wide || !footage?.map) return false
	const landing = { shot: wide.shot, map: footage.map, through: 0 }
	return relief.inSight(wide.shot.start, landing) >= SPARSE
}

function cardOf(footage: Footage | null | undefined): Cut | null {
	const shot = footage?.shots.find((shot) => shot.card !== null)
	return footage && shot ? { battle: footage.battle, shot } : null
}

export function makeFilm(
	season: WrappedSeason,
	player: string,
	{ orders, footage, stills }: Material = NOTHING,
): Film {
	const [field, corners] = [surface(WIDTH, HEIGHT), surface(WIDTH, HEIGHT)]
	landscape(field.ctx)
	vignette(corners.ctx)
	const reliefs = season.picks.map((_, i) => Relief.of(orders[i]))
	const feature = featureOf(footage[0])
	return {
		season,
		player,
		seconds: filmSeconds(season),
		reliefs,
		feature,
		lands: landsOf(reliefs[0] ?? null, feature),
		cards: season.picks.map((_, i) => cardOf(footage[i])),
		bosses: footage[0]?.bossKills ?? 0,
		stills: new Stills(stills),
		field: field.canvas,
		corners: corners.canvas,
		scratch: surface(WIDTH, HEIGHT),
	}
}

export const frames = (film: Film): number => film.seconds * FPS

/** The featured battle's result comes up. */
const RESULT_AT = 48

/**
 * Draws frame `n`. It reads no clock: a frame looks the same whenever it is
 * drawn, once its still is here (see `prepare`).
 */
export function draw(ctx: Ctx, n: number, film: Film) {
	const t = n / FPS
	const ending = film.seconds - CARD_SECONDS
	ctx.drawImage(film.field, 0, 0)
	sparks(ctx, Math.min(t, ending))
	scene(ctx, n, film)
	ctx.drawImage(film.corners, 0, 0)
	const lit = brightness(t)
	if (lit < 1) cover(ctx, fade(DARK, 255 * (1 - lit)))
	// Without a win the card comes up where the first would have been.
	for (const beat of new Set([5, 30, 36, RESULT_AT, VICTORIES_AT, ending]))
		if (beat <= t && t < beat + 0.3) {
			const light = 212 * (1 - ease((t - beat) / 0.3))
			glow(ctx, 890, 550, 3400, 2100, '#ffdea1', light)
		}
	for (const cut of cuts(ending))
		if (Math.abs(t - cut) < 0.31) wipe(ctx, t - cut)
	ctx.fillStyle = DARK
	ctx.fillRect(0, 0, WIDTH, 53)
	ctx.fillRect(0, HEIGHT - 53, WIDTH, 53)
	if (t >= ending && (film.feature || film.cards.some(Boolean)))
		card.credit(ctx)
}

/** Dark at the start and around the featured battle's first two cuts. */
function brightness(t: number): number {
	if (t < 0.7) return t / 0.7
	if (t > 17.4 && t < 18.35) return Math.min(1, Math.abs(18 - t) / 0.55)
	if (t > 23.45 && t < 24.4) return Math.min(1, Math.abs(24 - t) / 0.5)
	return 1
}

function cuts(ending: number): number[] {
	const between = [9, 13.5]
	for (
		let at = VICTORIES_AT + VICTORY_SECONDS;
		at < ending;
		at += VICTORY_SECONDS
	)
		between.push(at)
	return between
}

/** A shot's last still. */
const LAST = SHOT_SECONDS * FPS - 1
/**
 * When the board begins to dissolve into the battle, on the third accent note
 * of the melody there, and how long it takes.
 */
const DISSOLVE_AT = 28
const DISSOLVE_SECONDS = 3
/**
 * The beat on which the battle is live: the count under the picture is its
 * own from here, and without a board it is first seen here.
 */
export const LIVE_AT = 30
/** The two bursts, six seconds each. */
export const ACTION_AT = 36
const ACTION_SECONDS = 6

/**
 * How far the approach shot is at frame `n`, in stills. Its six seconds fill
 * the time up to the first burst, which keeps its place in the music: so a
 * shot that comes up early through the board runs slower than it was filmed.
 */
function approached(film: Film, n: number): number {
	const from = film.reliefs[0] ? DISSOLVE_AT : LIVE_AT
	return ((n - from * FPS) * (LAST + 1)) / ((ACTION_AT - from) * FPS)
}

/**
 * How much of the battle is seen, `p` of the way through the dissolve. Two
 * busy pictures in equal parts are mud: the battle comes slowly at first and
 * the board goes quickly at the end, so they are that for a shorter time.
 */
const mixed = (p: number) => clamp(p, 0, 1) ** 1.5

type Cue = Cut & { still: number }

/** The still that scene `n` is drawn over or with, where it has one. */
function cue(film: Film, n: number): Cue | null {
	const t = n / FPS
	const { feature, cards } = film
	const at = (cut: Cut | null | undefined, still: number): Cue | null =>
		cut ? { ...cut, still: clamp(still, 0, LAST) } : null
	if (t < 5) return at(feature?.close, n)
	if (t < ACTION_AT) {
		const still = Math.floor(approached(film, n))
		return still < 0 ? null : at(feature?.wide, still)
	}
	if (t < RESULT_AT) {
		const slot = Math.floor((t - ACTION_AT) / ACTION_SECONDS)
		const since = t - ACTION_AT - slot * ACTION_SECONDS
		return at(feature?.action[slot], Math.round(since * FPS))
	}
	if (t < VICTORIES_AT) return at(feature?.action.at(-1), LAST)
	if (t >= film.seconds - CARD_SECONDS) return null
	const index = Math.floor((t - VICTORIES_AT) / VICTORY_SECONDS)
	const card = cards[index]
	if (card)
		return at(card, played(card.shot, (t - VICTORIES_AT) % VICTORY_SECONDS))
	return index === 0 && !film.reliefs[0]
		? at(feature?.action.at(-1), LAST)
		: null
}

/** How far a shot behind a card is, `t` seconds in. */
function played({ moment, start, hits }: FilmedShot, t: number): number {
	if (moment === 'boss') {
		// At half speed, up to the last hit and not past it.
		const last = hits.at(-1)![0] - start + 1
		const first = Math.max(0, last - (VICTORY_SECONDS * FPS) / 2)
		return first + Math.floor(Math.round(t * FPS) / 2)
	}
	// It rests on its end: longer on the death of the last boss.
	const rest = moment === 'bossDown' || moment === 'commanderDown' ? 0.9 : 0.35
	return Math.round(LAST * Math.min(1, t / (VICTORY_SECONDS - rest)))
}

/** What the still of a shot is asked for by. */
export const nameOf = ({ battle, shot, still }: Cue) =>
	`${battle}/${shot.key}/${still}`

/**
 * Has the stills of frame `n` and the `ahead` after it fetched. Answers when
 * frame `n` can be drawn, or null when it can be now.
 */
export function prepare(
	film: Film,
	n: number,
	ahead: number,
): Promise<void> | null {
	const wanted = new Set<string>()
	for (let next = n; next <= n + ahead; next++) {
		const seen = cue(film, next)
		if (seen) wanted.add(nameOf(seen))
	}
	film.stills.want(wanted)
	const now = cue(film, n)
	return now && film.stills.ready(nameOf(now))
}

/** Draws the still of frame `n` over everything. Whether there was one. */
function still(ctx: Ctx, film: Film, n: number): boolean {
	const now = cue(film, n)
	const picture = now && film.stills.show(nameOf(now))
	if (picture) ctx.drawImage(picture, 0, 0, WIDTH, HEIGHT)
	return picture !== null
}

/** The field, with the last sight of the battle showing through where it is. */
function afterglow(ctx: Ctx, film: Film, n: number) {
	ctx.drawImage(film.field, 0, 0)
	const { canvas, ctx: small } = film.scratch
	// Made small and large again, it is out of focus.
	const [width, height] = [WIDTH / 6, HEIGHT / 6]
	small.save()
	small.scale(1 / 6, 1 / 6)
	const seen = still(small, film, n)
	small.restore()
	if (!seen) return
	ctx.globalAlpha = 0.33
	ctx.drawImage(canvas, 0, 0, width, height, 0, 0, WIDTH, HEIGHT)
	ctx.globalAlpha = 1
}

function scene(ctx: Ctx, n: number, film: Film) {
	const t = n / FPS
	const { season, player, seconds, reliefs } = film
	const feature = season.picks[0]!
	const relief = reliefs[0]
	if (t < 5) {
		if (!still(ctx, film, n) && relief) {
			const frame = Math.round(relief.last * (0.52 + t * 0.035))
			relief.draw(ctx, frame, 0.36 + t * 0.084)
		}
		return card.opening(ctx, feature, t, film.feature?.close?.shot.hits[0]?.[1])
	}
	if (t < 9) return card.title(ctx, season.year, player, t - 5)
	if (t < 13.5) return card.timeline(ctx, season, t - 9)
	if (t < 18) return card.homeTurf(ctx, season, t - 13.5)
	if (t < FEATURE_AT)
		return season.streak && season.setbacks.length === 0
			? card.streak(ctx, season.year, season.streak, t - 18)
			: card.setbacks(ctx, season, t - 18)
	const action = film.feature?.action ?? []
	if (t < ACTION_AT || (t < RESULT_AT && action.length === 0))
		return approach(ctx, film, n)
	if (t < RESULT_AT) {
		const slot = Math.floor((t - ACTION_AT) / ACTION_SECONDS)
		const cut = action[slot]
		if (!cut) return card.record(ctx, season, t - FEATURE_AT)
		still(ctx, film, n)
		card.mark(ctx, season.year)
		const since = t - ACTION_AT - slot * ACTION_SECONDS
		return card.counter(ctx, cut.shot, Math.round(since * FPS))
	}
	if (t < VICTORIES_AT) {
		afterglow(ctx, film, n)
		return card.result(ctx, season.year, feature, t - RESULT_AT)
	}
	if (t < seconds - CARD_SECONDS) return win(ctx, film, n)
	card.card(ctx, season, player, t - seconds + CARD_SECONDS, film.bosses)
}

/**
 * The featured battle: its build orders from the start to the first fight, and
 * from there the battle itself. The board dissolves into it and is not cut
 * away: it is that battle's own orders, seen from that battle's camera, and
 * the one is seen to become the other. The board is with the camera when the
 * battle begins to come up, and the two have that one camera for as long as
 * both are seen. A board that would be empty there stays over the base, and
 * turns until it is gone. Without footage the orders go on to the end.
 */
function approach(ctx: Ctx, film: Film, n: number) {
	const t = n / FPS
	const relief = film.reliefs[0]
	const { wide, footage } = film.feature ?? {}
	const far = approached(film, n)
	const index = Math.floor(far)
	/** The battle's footage, from its first still on. */
	const live = wide && footage && far >= 0 ? footage : null
	if (!relief && !live) return card.record(ctx, film.season, t - FEATURE_AT)
	/** How much of the battle is seen. Without a board it is there at once. */
	const seen = live
		? relief
			? mixed((t - DISSOLVE_AT) / DISSOLVE_SECONDS)
			: 1
		: 0
	const length = wide ? DISSOLVE_AT - FEATURE_AT : 23
	const u = Math.min(1, (t - FEATURE_AT) / length)
	const frame = wide
		? Math.round(wide.shot.start * u) + Math.max(0, index)
		: Math.round(relief!.last * u)
	if (relief && seen < 1) {
		const map = footage?.map
		if (film.lands && wide && map)
			relief.draw(ctx, frame, u, { shot: wide.shot, map, through: far / LAST })
		else {
			const until = length + (wide ? DISSOLVE_SECONDS : 0)
			relief.draw(ctx, frame, Math.min(1, (t - FEATURE_AT) / until))
		}
	}
	if (live) {
		ctx.globalAlpha = seen
		still(ctx, film, n)
		ctx.globalAlpha = 1
	}
	card.mark(ctx, film.season.year)
	if (live && t >= LIVE_AT)
		card.readout(ctx, 'DAMAGE SO FAR', live.damage[index] ?? 0, frame)
	else if (relief) {
		glow(ctx, 1720, 133, 750, 450, DARK, 216)
		relief.legend(ctx)
		const given = countUntil(relief.personal, frame)
		card.readout(ctx, 'YOUR BUILD ORDERS', given, frame)
	}
	if (footage && wide && t > 25) card.income(ctx, footage.metal, frame)
}

function win(ctx: Ctx, film: Film, n: number) {
	const since = n / FPS - VICTORIES_AT
	const index = Math.floor(since / VICTORY_SECONDS)
	const t = since % VICTORY_SECONDS
	const relief = film.reliefs[index]
	const shot = film.cards[index]?.shot
	if (shot) {
		still(ctx, film, n)
		lintels(ctx)
		const seconds = Math.floor((shot.start + played(shot, t)) / FPS)
		return card.victory(ctx, film.season, index, t, { shot, seconds })
	}
	if (relief) {
		// The last third of the battle.
		const u = t / VICTORY_SECONDS
		relief.draw(ctx, Math.round(relief.last * (0.68 + 0.32 * u)), u)
		ctx.globalAlpha = 0.16
		ctx.drawImage(film.field, 0, 0)
		ctx.globalAlpha = 1
		dusk(ctx)
		glow(ctx, 390, 300, 2450, 1170, DARK, 209)
	} else if (index === 0) afterglow(ctx, film, n)
	card.victory(ctx, film.season, index, t)
}
