/** A battle by itself: what a card on the page plays and saves. */
import type { FilmedShot } from '../../ipc/bindings/FilmedShot'
import type { Footage } from '../../ipc/bindings/Footage'
import type { WrappedSeason } from '../../ipc/bindings/WrappedSeason'
import {
	ACTION_AT,
	type Cut,
	type Film,
	LIVE_AT,
	type Video,
	nameOf,
} from './film'
import { type Ctx, HEIGHT, WIDTH, edges } from './paint'
import { FPS, victories } from './season'
import { SHOT_SECONDS, Stills } from './stills'
import {
	battleTitles,
	counter,
	credit,
	heading,
	income,
	readout,
	settings,
} from './titles'

export type Clip = {
	season: WrappedSeason
	/** The victory's place among them. */
	index: number
	/** Its shots, one after the other. */
	cuts: readonly Cut[]
	/** What was counted in it. With that the film's counts go over it, and else its titles. */
	counted?: Footage
	/** Where in the film's music it begins, in seconds. Else it is silent. */
	from?: number
	/** The address the stills are under. */
	stills: string
}

/** A clip of the same shots is the same clip. */
export const clipId = ({ cuts }: Clip) =>
	cuts.map(({ battle, shot }) => `${battle}/${shot.key}`).join()

/**
 * The featured battle as the film has it, with the music it has there. The
 * approach alone is none: the fight it leads to is not filmed.
 */
export function battleClip(
	{ season, feature }: Film,
	stills: string,
): Clip | null {
	if (!feature?.action.length) return null
	const { wide, action, footage } = feature
	return {
		season,
		index: 0,
		cuts: wide ? [wide, ...action] : action,
		counted: footage,
		from: wide ? LIVE_AT : ACTION_AT,
		stills,
	}
}

const SHOT = SHOT_SECONDS * FPS
/** Just before what a shot is of, in its middle, which often burns it out. */
const POSTER = 78
/** Where the titles under the battle go. */
const FOOT = 1020
/** The edges of the film's counts. */
const COUNTS = { left: 125, right: 1790 }

/** `clip` at the speed it was filmed, under what the film writes over it. */
export function clipVideo({
	season,
	index,
	cuts,
	counted,
	from,
	stills,
}: Clip): Video {
	const held = new Stills(stills)
	const frames = cuts.length * SHOT
	const at = (n: number) => ({
		...cuts[Math.floor(n / SHOT)]!,
		still: n % SHOT,
	})
	return {
		seconds: cuts.length * SHOT_SECONDS,
		poster: POSTER,
		from,
		prepare(n, ahead) {
			const wanted = new Set<string>()
			for (let next = n; next <= n + ahead && next < frames; next++)
				wanted.add(nameOf(at(next)))
			held.want(wanted)
			return held.ready(nameOf(at(n)))
		},
		draw(ctx, n) {
			const now = at(n)
			const picture = held.show(nameOf(now))
			if (!picture) return
			ctx.drawImage(picture, 0, 0, WIDTH, HEIGHT)
			edges(ctx)
			const { shot, still } = now
			if (counted) {
				const pick = victories(season)[index]!
				const caption = 'BEST MOMENTS'
				heading(ctx, season.year, pick, n / FPS, { caption, ...COUNTS })
				counts(ctx, counted, shot, still)
				settings(ctx, pick, COUNTS.left, FOOT)
			} else {
				const seconds = Math.floor((shot.start + still) / FPS)
				battleTitles(ctx, season, index, n / FPS, { shot, seconds }, FOOT)
			}
			credit(ctx, FOOT + 38)
		},
	}
}

/** The film's counts, `still` frames into `shot`. */
function counts(ctx: Ctx, footage: Footage, shot: FilmedShot, still: number) {
	if (shot.moment !== 'wide') return counter(ctx, shot, still)
	const frame = shot.start + still
	readout(ctx, 'DAMAGE SO FAR', footage.damage[still] ?? 0, frame)
	income(ctx, footage.metal, frame)
}
