import { For, Match, Show, Switch } from 'solid-js'
import type { BattleStatusView } from '../ipc/bindings/BattleStatusView'
import type { DownloadStatus } from '../ipc/bindings/DownloadStatus'
import type { UserStatusView } from '../ipc/bindings/UserStatusView'
import { downloadFraction } from '../lib/download'

/**
 * One chevron per rank 1-4; the stack grows upward. `bases` are the arm-end y
 * of each chevron, `rise` how far the apex sits above them, `width` the
 * stroke of the silver outline.
 */
const CHEVRONS = [
	{ bases: [13], rise: 3.4, width: 1.9 },
	{ bases: [15, 10.6], rise: 3.4, width: 1.9 },
	{ bases: [16.4, 12.4, 8.4], rise: 3.2, width: 1.8 },
	{ bases: [17.4, 13.9, 10.4, 6.9], rise: 2.9, width: 1.6 },
]

/**
 * The thickness of a gilt chevron: the four-stack's pitch less a 0.9 hairline,
 * so the bands stay countable at 18px.
 */
const BAND = 2.6

const fixed = (n: number) => n.toFixed(2)

const outline = (bases: number[], rise: number) =>
	bases.map((base) => `M5 ${base} l5 -${rise} l5 ${rise}`).join(' ')

/**
 * Each band is the outline's centre line thickened to `band`, closed. Its arms
 * run on by `reach` so the flat ends cover where the outline's round caps sit:
 * gilt is never narrower than the silver it replaces.
 */
const solid = (bases: number[], rise: number, band: number, reach: number) => {
	// The arms keep their slope, so they drop this much over `reach`.
	const drop = (reach * rise) / 5
	const left = fixed(5 - reach)
	const right = fixed(15 + reach)
	return bases
		.map((base) => {
			const top = base - band / 2 + drop
			const bottom = top + band
			const apex = base - rise - band / 2
			return (
				`M${left} ${fixed(top)} L10 ${fixed(apex)} L${right} ${fixed(top)} ` +
				`V${fixed(bottom)} L10 ${fixed(apex + band)} L${left} ${fixed(bottom)} Z`
			)
		})
		.join(' ')
}

/** Top-right corner, clear of the lowest chevron. */
const SHIELD =
	'M15.4 2.6 L18.8 3.9 V6.6 C18.8 9.1 17.3 10.8 15.4 11.6 C13.5 10.8 12 9.1 12 6.6 V3.9 Z'

/**
 * Chobby's battle-room icon vocabulary, redrawn as vector.
 *
 * The column order and every rule below are `api_user_handler.lua`'s — status,
 * country, rank, skill, faction, name — because that grammar is what players
 * already read without looking. Only the artwork is ours.
 *
 * Mounted once near the root; every icon is a `<use>` of this sprite, except
 * the sync arrow, whose flow and fill are state and so is drawn inline
 * (`SyncIcon`).
 */
export function IconSprite() {
	return (
		<svg class='sprite' aria-hidden='true'>
			<defs>
				{/* Status. The ladder is `getUserStatusImage`'s own comment. */}
				<symbol id='st-swords' viewBox='0 0 20 20'>
					<path
						d='M4.2 16.2 L13.6 5.4 M15.8 16.2 L6.4 5.4'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linecap='round'
					/>
					<path
						d='M12.2 3.6 h3.6 v3.4 M7.8 3.6 h-3.6 v3.4'
						fill='none'
						stroke='currentColor'
						stroke-width='1.5'
						stroke-linejoin='round'
					/>
				</symbol>
				<symbol id='st-unready' viewBox='0 0 20 20'>
					<path
						d='M5.4 5.4 l9.2 9.2 M14.6 5.4 l-9.2 9.2'
						stroke='currentColor'
						stroke-width='2.1'
						stroke-linecap='round'
					/>
				</symbol>
				<symbol id='st-ready' viewBox='0 0 20 20'>
					<path
						d='M4.4 10.4 l3.9 3.9 l7.3 -8.2'
						fill='none'
						stroke='currentColor'
						stroke-width='2.2'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>

				{/* Rank. Ranks 1-4 count outlined silver chevrons. Ranks 5-8 keep the
            four-stack and gild it from the bottom, one solid gold chevron per
            rank, so rank 5 reads as a step past rank 4 rather than as a gold
            rank 1. Chobby uses gold for all eight. A `use` carries one colour,
            so both are named here rather than in CSS. */}
				<For each={[1, 2, 3, 4, 5, 6, 7, 8]}>
					{(level) => {
						const gilt = Math.max(0, level - 4)
						const { bases, rise, width } = CHEVRONS[Math.min(level, 4) - 1]!
						return (
							<symbol id={`chev${level}`} viewBox='0 0 20 20'>
								<Show when={gilt < bases.length}>
									<path
										d={outline(bases.slice(gilt), rise)}
										fill='none'
										stroke='var(--silver)'
										stroke-width={width}
										stroke-linecap='round'
										stroke-linejoin='round'
									/>
								</Show>
								<Show when={gilt > 0}>
									<path
										d={solid(bases.slice(0, gilt), rise, BAND, width / 2)}
										fill='var(--gold)'
									/>
								</Show>
							</symbol>
						)
					}}
				</For>
				{/* Moderator: Chobby's shield in the corner. The mask cuts a margin out
            of the chevrons behind, so the shield reads as its own mark. */}
				<symbol id='rank-shield' viewBox='0 0 20 20'>
					<path d={SHIELD} fill='currentColor' />
				</symbol>
				<mask
					id='rank-shield-cut'
					maskUnits='userSpaceOnUse'
					x='0'
					y='0'
					width='20'
					height='20'
				>
					<rect width='20' height='20' fill='white' />
					<path
						d={SHIELD}
						fill='black'
						stroke='black'
						stroke-width='2.6'
						stroke-linejoin='round'
					/>
				</mask>
				<symbol id='rank-bot' viewBox='0 0 20 20'>
					<rect
						x='4.5'
						y='7'
						width='11'
						height='8.5'
						rx='2'
						fill='none'
						stroke='currentColor'
						stroke-width='1.5'
					/>
					<path
						d='M10 7 V4'
						stroke='currentColor'
						stroke-width='1.5'
						stroke-linecap='round'
					/>
					<circle cx='10' cy='3.2' r='1.1' fill='currentColor' />
					<circle cx='7.7' cy='11' r='1' fill='currentColor' />
					<circle cx='12.3' cy='11' r='1' fill='currentColor' />
				</symbol>

				{/* Marks after the name, Chobby's slot for them: boss and away. Flat
            strokes like everything else here, not Chobby's shaded bitmaps. */}
				<symbol id='mark-boss' viewBox='0 0 20 20'>
					<path
						d='M3.6 15.2 L2.8 6.4 L7 9.8 L10 4.4 L13 9.8 L17.2 6.4 L16.4 15.2 Z'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linejoin='round'
					/>
				</symbol>
				<symbol id='mark-away' viewBox='0 0 20 20'>
					<path
						d='M9.6 4.6 h6.6 l-6.6 7.2 h6.6 M3.4 11.6 h4.4 l-4.4 4.6 h4.4'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>

				{/* How hard a PvE room is, before its challenge figure in the battle
            list: a dial with its needle past the middle. */}
				<symbol id='stat-gauge' viewBox='0 0 20 20'>
					<path
						d='M3.4 14.6 A6.8 6.8 0 0 1 16.6 14.6 M10 14.6 L13.4 9.2'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linecap='round'
					/>
				</symbol>
				{/* lavabalance's LOS, over its column in a lava room's cards: a
            volcano. What tells it from a mountain: flanks that curve in, a
            dip for the crater, and lava down the side, one stream to the foot
            and a shorter one beside it.
            Solid shapes, since outlines and sparks blur at the size of a
            figure. The lava is magma: yellow at the crater, cooling to red
            with distance from it. Its colours are the picture's own, apart
            from the figure's beside it. */}
				<radialGradient
					id='stat-volcano-magma'
					gradientUnits='userSpaceOnUse'
					cx='10'
					cy='6.6'
					r='10'
				>
					<stop offset='0' stop-color='#ffd257' />
					<stop offset='0.45' stop-color='#ff8f3a' />
					<stop offset='1' stop-color='#ee4b2b' />
				</radialGradient>
				<symbol id='stat-volcano' viewBox='0 0 20 20'>
					<path
						d='M0.8 17.8 Q5.65 15.05 7.35 6 Q10 7.6 12.65 6 Q14.35 15.05 19.2 17.8 Z'
						fill='var(--faint)'
					/>
					<path
						d='M7.35 6 Q10 7.6 12.65 6 L13.23 8.6 L12.55 9.1 L13.75 13.2 L12.85 13.5 L11.5 9.3 L10.6 9.4 L10.5 16.3 L9.5 16.3 L9 9.5 L7.8 11.1 L6.77 8.6 Z'
						fill='url(#stat-volcano-magma)'
					/>
				</symbol>

				{/* Faction. The one coloured mark on a row, because `side` is chosen
            and known — unlike the colour the engine assigns at game start. */}
				<symbol id='side-armada' viewBox='0 0 20 20'>
					<path
						d='M10 2.6 L17.6 17.2 H2.4 Z'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linejoin='round'
					/>
					<path d='M10 8.4 L13.4 14.6 H6.6 Z' fill='currentColor' />
				</symbol>
				<symbol id='side-cortex' viewBox='0 0 20 20'>
					<path
						d='M10 2.4 L17 6.3 V13.7 L10 17.6 L3 13.7 V6.3 Z'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linejoin='round'
					/>
					<circle cx='10' cy='10' r='2.7' fill='currentColor' />
				</symbol>
				<symbol id='side-legion' viewBox='0 0 20 20'>
					<path
						d='M10 2.6 L17.4 10 L10 17.4 L2.6 10 Z'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linejoin='round'
					/>
					<path d='M10 6.6 L13.4 10 L10 13.4 L6.6 10 Z' fill='currentColor' />
				</symbol>
				{/* Actions on a tweak slot or a preset row: copy, edit, delete. */}
				<symbol id='act-copy' viewBox='0 0 20 20'>
					<rect
						x='7'
						y='7'
						width='9.5'
						height='9.5'
						rx='1.5'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
					/>
					<path
						d='M13 6.2 V5 a1.5 1.5 0 0 0 -1.5 -1.5 H5 A1.5 1.5 0 0 0 3.5 5 v6.5 A1.5 1.5 0 0 0 5 13 h1.2'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linecap='round'
					/>
				</symbol>
				{/* A gear, on every corner notice: the way to the settings that
            decide which of them appear and where. */}
				<symbol id='act-gear' viewBox='0 0 20 20'>
					{/* Six teeth: eight close up at the 13px it is drawn. */}
					<path
						d='M8.25 4.26 L8.44 1.95 L11.56 1.95 L11.75 4.26 A6 6 0 0 1 14.09 5.61 L16.19 4.62 L17.75 7.33 L15.85 8.65 A6 6 0 0 1 15.85 11.35 L17.75 12.67 L16.19 15.38 L14.09 14.39 A6 6 0 0 1 11.75 15.74 L11.56 18.05 L8.44 18.05 L8.25 15.74 A6 6 0 0 1 5.91 14.39 L3.81 15.38 L2.25 12.67 L4.15 11.35 A6 6 0 0 1 4.15 8.65 L2.25 7.33 L3.81 4.62 L5.91 5.61 A6 6 0 0 1 8.25 4.26 Z'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linejoin='round'
					/>
					<circle
						cx='10'
						cy='10'
						r='2.5'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
					/>
				</symbol>
				<symbol id='act-pen' viewBox='0 0 20 20'>
					<path
						d='M4 16 l0.9 -3.6 L13.4 3.9 a1.6 1.6 0 0 1 2.3 0 l0.4 0.4 a1.6 1.6 0 0 1 0 2.3 L7.6 15.1 Z'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linejoin='round'
					/>
					<path
						d='M11.8 5.5 l2.7 2.7'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linecap='round'
					/>
				</symbol>
				<symbol id='act-trash' viewBox='0 0 20 20'>
					<path
						d='M4 6 h12 M8 6 V4.2 h4 V6 M5.5 6 l0.8 10 h7.4 l0.8 -10 M8.4 9 v4.6 M11.6 9 v4.6'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				{/* Scales: weigh the others against this one. */}
				<symbol id='act-compare' viewBox='0 0 20 20'>
					<path
						d='M10 3.5 V16 M7 16 h6 M4.5 6 h11 M4.5 6 L2.3 11 M4.5 6 L6.7 11 M2.3 11 Q4.5 13.6 6.7 11 M15.5 6 L13.3 11 M15.5 6 L17.7 11 M13.3 11 Q15.5 13.6 17.7 11'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				{/* Two arrows chasing each other round a circle: try the connection again. */}
				{/* Back to how it was: the battle list's sort. */}
				<symbol id='act-undo' viewBox='0 0 20 20'>
					<path
						d='M4.55 4.5 v3.82 h3.82 M5.56 14.03 A5.8 5.8 0 1 0 4.55 8.32'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				<symbol id='act-reconnect' viewBox='0 0 20 20'>
					<path
						d='M17 4.9 v3.8 h-3.8 M3 15.1 v-3.8 h3.8 M4.6 8.1 a5.7 5.7 0 0 1 9.45 -2.14 L17 8.7 M3 11.3 l2.95 2.77 A5.7 5.7 0 0 0 15.4 11.9'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				{/* The nav's fold: where the pages went that the row had no room for. */}
				<symbol id='act-menu' viewBox='0 0 20 20'>
					<path
						d='M3.5 5.5 h13 M3.5 10 h13 M3.5 14.5 h13'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linecap='round'
					/>
				</symbol>
				{/* A box with an arrow leaving it: opens outside the app, in the
            system browser, which is not where the reader is now. */}
				<symbol id='act-external' viewBox='0 0 20 20'>
					<path
						d='M9 4.5 H5.5 A1.5 1.5 0 0 0 4 6 v8.5 A1.5 1.5 0 0 0 5.5 16 H14 a1.5 1.5 0 0 0 1.5 -1.5 V11'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
					<path
						d='M12 3.8 h4.2 v4.2 M16 4 l-6.5 6.5'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				{/* An arrow up in a box: there is a newer version of this than what
            the room is set to, and this moves it up to it. */}
				<symbol id='act-upgrade' viewBox='0 0 20 20'>
					<rect
						x='3'
						y='3'
						width='14'
						height='14'
						rx='2.5'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
					/>
					<path
						d='M10 13.8 V6.6 M7 9.6 L10 6.4 L13 9.6'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				{/* An arrow down to a line: saves what it is on as a file. */}
				<symbol id='act-download' viewBox='0 0 20 20'>
					<path
						d='M10 3.5 V12.5 M6 8.8 L10 12.8 L14 8.8 M4 16.5 H16'
						fill='none'
						stroke='currentColor'
						stroke-width='1.8'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				{/* A chevron that turns: the row it sits on opens to its versions. */}
				<symbol id='act-expand' viewBox='0 0 20 20'>
					<path
						d='M7.5 5 L12.5 10 L7.5 15'
						fill='none'
						stroke='currentColor'
						stroke-width='1.8'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				{/* An eye, open: shows what is typed in a password field. */}
				<symbol id='act-eye' viewBox='0 0 20 20'>
					<path
						d='M2 10 Q10 2.5 18 10 Q10 17.5 2 10 Z'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linejoin='round'
					/>
					<circle cx='10' cy='10' r='2.4' fill='currentColor' />
				</symbol>
				{/* The same eye struck through: hides it again. */}
				<symbol id='act-eye-off' viewBox='0 0 20 20'>
					<path
						d='M2 10 Q10 2.5 18 10 Q10 17.5 2 10 Z'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linejoin='round'
					/>
					<circle cx='10' cy='10' r='2.4' fill='currentColor' />
					<path
						d='M3.5 3.5 L16.5 16.5'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linecap='round'
					/>
				</symbol>
				{/* A bell struck through: this room stays out of the unread count. */}
				<symbol id='act-mute' viewBox='0 0 20 20'>
					<path
						d='M10 3.5 a4.3 4.3 0 0 0 -4.3 4.3 v3.6 L4.2 13.8 h11.6 l-1.5 -2.4 V7.8 A4.3 4.3 0 0 0 10 3.5 Z M8.4 16 a1.7 1.7 0 0 0 3.2 0 M3.5 3.5 L16.5 16.5'
						fill='none'
						stroke='currentColor'
						stroke-width='1.6'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				{/* A speech bubble, solid so that it holds at a digit's size. */}
				<symbol id='act-chat' viewBox='0 0 20 20'>
					<path
						d='M5 3 H15 A3 3 0 0 1 18 6 V11 A3 3 0 0 1 15 14 H10 L5.5 17.8 V14 H5 A3 3 0 0 1 2 11 V6 A3 3 0 0 1 5 3 Z'
						fill='currentColor'
					/>
				</symbol>
				{/* A ballot, ticked: the lobby is holding a vote. */}
				<symbol id='act-vote' viewBox='0 0 20 20'>
					<path
						d='M3 3 H17 V17 H3 Z M6.5 10 L9 12.8 L13.5 7'
						fill='none'
						stroke='currentColor'
						stroke-width='2.2'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
				</symbol>
				{/* A lens: the box it sits in searches. */}
				<symbol id='act-search' viewBox='0 0 20 20'>
					<path
						d='M12.4 12.4 L17 17'
						stroke='currentColor'
						stroke-width='1.8'
						stroke-linecap='round'
					/>
					<circle
						cx='8.4'
						cy='8.4'
						r='5.2'
						fill='none'
						stroke='currentColor'
						stroke-width='1.8'
					/>
				</symbol>
				{/* Six dots: what they sit on can be dragged along its row. */}
				<symbol id='act-grip' viewBox='0 0 20 20'>
					<path
						d='M7 4.5 h0 M13 4.5 h0 M7 10 h0 M13 10 h0 M7 15.5 h0 M13 15.5 h0'
						stroke='currentColor'
						stroke-width='2.6'
						stroke-linecap='round'
					/>
				</symbol>
				{/* Two heads: the rooms a friend is in, and the party we are in. */}
				<symbol id='mark-friends' viewBox='0 0 20 20'>
					<path
						d='M1.8 17 c0 -3.2 2.3 -5.2 5.3 -5.2 s5.3 2 5.3 5.2 M14.8 12.2 c2.2 0 3.6 1.7 3.6 4.2'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linecap='round'
					/>
					<circle
						cx='7.1'
						cy='6.2'
						r='2.9'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
					/>
					<circle
						cx='14.7'
						cy='7.3'
						r='2.2'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
					/>
				</symbol>
				{/* A question block: a rounded square with a question mark in it.
				    Drawn a touch smaller than the other marks, and the mark a touch
				    smaller than its box, so it reads as light as they do. */}
				<symbol id='side-random' viewBox='0 0 20 20'>
					<rect
						x='2.97'
						y='2.97'
						width='14.06'
						height='14.06'
						rx='1.9'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
					/>
					<path
						d='M7.95 8.35 A2.05 2.05 0 1 1 10 10.4 V11.69'
						fill='none'
						stroke='currentColor'
						stroke-width='1.7'
						stroke-linecap='round'
						stroke-linejoin='round'
					/>
					<circle cx='10' cy='14.08' r='0.86' fill='currentColor' />
				</symbol>
			</defs>
		</svg>
	)
}

/** A symbol inside a control that already says what it does; no title of its own. */
export function Glyph(props: { id: string }) {
	return (
		<svg class='icon act' aria-hidden='true'>
			<use href={`#${props.id}`} />
		</svg>
	)
}

/** The dial before a listed room's challenge; the cell's tooltip says the rest. */
export function Gauge() {
	return (
		<svg class='icon gauge' aria-hidden='true'>
			<use href='#stat-gauge' />
		</svg>
	)
}

/** Over a card's LOS column, which says the rest in its tooltip. */
export function Volcano() {
	return (
		<svg class='icon volcano' aria-hidden='true'>
			<use href='#stat-volcano' />
		</svg>
	)
}

function Icon(props: { id: string; class: string; label: string }) {
	return (
		<svg class={`icon ${props.class}`} role='img'>
			<title>{props.label}</title>
			<use href={`#${props.id}`} />
		</svg>
	)
}

/**
 * The download arrow: a shaft whose dashes run downward (CSS), over a glass
 * that fills from the bottom as far as `fraction` says. Same artwork the
 * sprite's status icons use, drawn inline because a `<use>` instance cannot
 * be reached by document selectors, and the fill is per-instance state.
 *
 * `running` colours it as work in progress; `fraction` null draws no glass,
 * for an arrow whose progress is not ours to know.
 */
export function SyncIcon(props: {
	fraction: number | null
	running: boolean
	label: string
}) {
	const height = () => 20 * (props.fraction ?? 0)
	return (
		<svg
			class='icon status sync'
			classList={{ running: props.running }}
			viewBox='0 0 20 20'
			role='img'
		>
			<title>{props.label}</title>
			<Show when={props.fraction !== null}>
				<rect
					class='glass'
					x='0'
					y={20 - height()}
					width='20'
					height={height()}
					rx='2'
				/>
			</Show>
			<g
				fill='none'
				stroke='currentColor'
				stroke-width='1.8'
				stroke-linecap='round'
				stroke-linejoin='round'
			>
				<path class='shaft' d='M10 3.4 V11.6' />
				<path d='M6.3 8.4 L10 12.1 L13.7 8.4' />
				<path d='M4.4 15.4 h11.2' />
			</g>
		</svg>
	)
}

/**
 * Players only — Chobby hides it outright for spectators, and so do we.
 * In game beats unsynced beats not-ready, in that order.
 *
 * `download` is our own pr-downloader run, passed for our row alone: it is
 * what lets the arrow fill and say a percentage. Other players' arrows only
 * say that they are unsynced, which is all the protocol tells us.
 */
export function StatusIcon(props: {
	status: UserStatusView
	battle: BattleStatusView
	download?: DownloadStatus
	/**
	 * Our own row: the ready marks say what a press does, and the row's
	 * gesture does it. Not a button, because a press that moves is a drag.
	 */
	pressable?: boolean
}) {
	const fraction = () =>
		props.download ? downloadFraction(props.download) : null

	const syncLabel = () => {
		const at = fraction()
		return at === null
			? 'Downloading content'
			: `Downloading ${Math.round(at * 100)}%`
	}

	return (
		<Switch>
			<Match when={props.status.inGame}>
				<Icon id='st-swords' class='status ingame' label='In game' />
			</Match>
			<Match when={props.battle.sync === 'unsynced'}>
				<SyncIcon
					fraction={fraction()}
					running={props.download?.state === 'running'}
					label={syncLabel()}
				/>
			</Match>
			<Match when={props.battle.ready}>
				<StatusMark
					id='st-ready'
					class='status ready'
					label='Ready'
					press={props.pressable ? 'press to unready' : undefined}
				/>
			</Match>
			<Match when={true}>
				<StatusMark
					id='st-unready'
					class='status unready'
					label='Not ready'
					press={props.pressable ? 'press to ready up' : undefined}
				/>
			</Match>
		</Switch>
	)
}

/** A status mark; with `press`, one a press on the row acts on, and says so. */
function StatusMark(props: {
	id: string
	class: string
	label: string
	press?: string
}) {
	return (
		<Show
			when={props.press}
			fallback={<Icon id={props.id} class={props.class} label={props.label} />}
		>
			{(press) => (
				<span class='status-act'>
					<Icon
						id={props.id}
						class={props.class}
						label={`${props.label} · ${press()}`}
					/>
				</span>
			)}
		</Show>
	)
}

/**
 * What Chobby stacks after the name (`GetUserStatusImages`): the room's boss
 * and anyone marked away. Both may show at once; neither is a column. Ours
 * comes after them: whoever is in our party.
 */
export function Marks(props: {
	status: UserStatusView
	boss: boolean
	party?: boolean
}) {
	return (
		<span class='marks'>
			<Show when={props.boss}>
				<Icon id='mark-boss' class='mark boss' label='Boss' />
			</Show>
			<Show when={props.status.away}>
				<Icon id='mark-away' class='mark away' label='Away' />
			</Show>
			<Show when={props.party}>
				<Icon id='mark-friends' class='mark party' label='In your party' />
			</Show>
		</span>
	)
}

/** `rank` is client-status bits 2-4 (0-7); Chobby numbers the same thing 1-8. */
export function RankIcon(props: { status: UserStatusView }) {
	const label = () =>
		`Rank ${props.status.rank + 1}${props.status.moderator ? ' · moderator' : ''}`

	return (
		<Show
			when={!props.status.bot}
			fallback={<Icon id='rank-bot' class='rank bot' label='Autohost' />}
		>
			<Chevrons
				rank={props.status.rank}
				moderator={props.status.moderator}
				label={label()}
			/>
		</Show>
	)
}

/** The chevrons for a 0-7 rank, for when there is no one user behind it. */
export function Chevrons(props: {
	rank: number
	moderator?: boolean
	label: string
}) {
	return (
		<svg class='icon rank' viewBox='0 0 20 20' role='img'>
			<title>{props.label}</title>
			<use
				href={`#chev${props.rank + 1}`}
				mask={props.moderator ? 'url(#rank-shield-cut)' : undefined}
			/>
			<Show when={props.moderator}>
				<use href='#rank-shield' class='shield' />
			</Show>
		</svg>
	)
}

const SIDES = [
	{ id: 'side-armada', class: 'armada', label: 'Armada' },
	{ id: 'side-cortex', class: 'cortex', label: 'Cortex' },
	{ id: 'side-random', class: 'random', label: 'Random faction' },
	{ id: 'side-legion', class: 'legion', label: 'Legion' },
]

/** Battle-status bits 24-27. Hidden for spectators, as in Chobby. */
export function SideIcon(props: { side: number }) {
	const side = () => SIDES[props.side]

	return (
		<Show when={side()}>
			{(s) => (
				<Icon id={s().id} class={`side ${s().class}`} label={s().label} />
			)}
		</Show>
	)
}

/**
 * The same mark beside text that already names the faction -- an option in
 * the picker -- so it carries no title of its own: a legacy select shows an
 * option's whole text, and a hidden title would read as a second name.
 */
export function SideGlyph(props: { side: number }) {
	const side = () => SIDES[props.side]

	return (
		<Show when={side()}>
			{(s) => (
				<svg class={`icon side ${s().class}`} aria-hidden='true'>
					<use href={`#${s().id}`} />
				</svg>
			)}
		</Show>
	)
}

const COUNTRIES = new Intl.DisplayNames(['en'], { type: 'region' })

/**
 * `ADDUSER`'s country field. Drawn from `flag-icons`, never emoji: Windows
 * ships no regional-indicator glyphs, so a flag emoji renders as two boxed
 * letters on the platform this app targets. teiserver sends `??` when unset.
 */
export function Flag(props: { country: string }) {
	const code = () => props.country.trim().toLowerCase()
	const known = () => /^[a-z]{2}$/.test(code())

	return (
		<Show
			when={known()}
			fallback={<span class='flag unknown' title='Country unknown' />}
		>
			<span
				class={`flag fi fi-${code()}`}
				title={COUNTRIES.of(code().toUpperCase())}
				role='img'
			/>
		</Show>
	)
}
