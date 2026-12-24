/** The lobbies in the pictures, and what is going on in the two we sit in. */
import type { BotView } from '../ipc/bindings/BotView'
import type { ChatLine } from '../ipc/bindings/ChatLine'
import type { ContentCheckView } from '../ipc/bindings/ContentCheckView'
import type { ListedScore } from '../ipc/bindings/ListedScore'
import type { ModOption } from '../ipc/bindings/ModOption'
import type { MutatorView } from '../ipc/bindings/MutatorView'
import type { MyBattleView } from '../ipc/bindings/MyBattleView'
import type { Prepared } from '../ipc/bindings/Prepared'
import type { Score } from '../ipc/bindings/Score'
import type { TweakView } from '../ipc/bindings/TweakView'
import { ME, type Room } from './people'

/** The co-op lobby of the room and setup pictures. */
export const COOP = 'Raptors | hard | everyone welcome'
/** The modded lobby of the mutators picture. */
export const MODDED = 'Mod night | spheres and quiet commanders'

/** A page of lobbies, on maps BAR publishes a picture of. */
export const BAR_ROOMS: Room[] = [
	{
		title: '8v8 | all welcome',
		map: 'Supreme Isthmus v2.1',
		players: 16,
		spectators: 4,
		max: 16,
		is: 'running',
	},
	{
		title: COOP,
		map: 'Quicksilver Remake 1.24',
		players: 7,
		spectators: 2,
		max: 12,
	},
	{
		title: 'Team 6v6',
		map: 'All That Glitters v2.2.3',
		players: 9,
		spectators: 2,
		max: 12,
	},
	{
		title: 'Scavengers | epic',
		map: 'Throne_V8',
		players: 4,
		max: 8,
		is: 'running',
	},
	{
		title: '1v1 ranked',
		map: 'Tempest_V3',
		players: 2,
		spectators: 3,
		max: 2,
		is: 'running',
	},
	{
		title: 'FFA | new players welcome',
		map: 'Eye Of Horus 1.7.1',
		players: 5,
		max: 8,
	},
	{
		title: '3v3 | quick games',
		map: 'Red Comet Remake 1.8',
		players: 6,
		spectators: 1,
		max: 6,
		is: 'running',
	},
	{
		title: 'Practice with friends',
		map: 'Glacial Gap v1.1',
		players: 1,
		max: 4,
		is: 'passworded',
	},
	{
		title: 'Clan scrim',
		map: 'Red Rock Desert v2',
		players: 8,
		max: 8,
		is: 'locked',
	},
	{
		title: 'Legion only | 5v5',
		map: 'Pentos_V1',
		players: 7,
		spectators: 2,
		max: 10,
	},
	{
		title: 'Sea battle 4v4',
		map: 'Tundra Continents v2.3.1',
		players: 6,
		max: 8,
	},
	{
		title: 'Raptors | first time, go easy',
		map: 'Ravaged Remake v1.2',
		players: 3,
		max: 8,
	},
	{ title: '2v2 | rated', map: 'Avalanche 3.4', players: 3, max: 4 },
]

export const MODS_ROOMS: Room[] = [
	{
		title: MODDED,
		map: 'Comet Catcher Remake 1.8',
		players: 6,
		spectators: 1,
		max: 8,
		teams: 2,
	},
	{
		title: 'Scavengers with new bosses',
		map: 'Eight Horses 1.2',
		players: 3,
		max: 6,
	},
	{
		title: 'Low gravity 3v3',
		map: 'Hera Planum 0.9.2',
		players: 4,
		spectators: 1,
		max: 6,
	},
]

/** How hard each PvE lobby is, by title. */
export const LISTED: Record<string, number> = {
	[COOP]: 17.4,
	'Scavengers | epic': 24.1,
	'Scavengers with new bosses': 12.8,
	'Raptors | first time, go easy': 6.3,
}

export const listedScore = (challenge: number): ListedScore => ({
	challenge,
	fullChallenge: challenge - 2.6,
	players: null,
	sizes: {},
	scoredAt: new Date().toISOString(),
})

export const RAPTORS: BotView = {
	name: 'Raptors',
	owner: ME,
	status: {
		ready: true,
		team: 12,
		allyTeam: 1,
		player: true,
		handicap: 0,
		sync: 'bot',
		side: 0,
	},
	teamColour: 0x4b73f2,
	ai: 'RaptorsAI',
	options: {},
}

const tags = (values: Record<string, string>) =>
	Object.fromEntries(
		Object.entries(values).map(([key, value]) => [
			`game/modoptions/${key}`,
			value,
		]),
	)

export const myBattle = (
	id: number,
	scriptTags: MyBattleView['scriptTags'],
): MyBattleView => ({
	boss: ME,
	autoBalance: 'off',
	preset: 'coop',
	id,
	gameHash: '',
	scriptTags,
	vote: null,
	history: [],
	intent: 'ready',
	readyOnItsWay: null,
	seatOnItsWay: null,
	heldUntilMs: null,
	settled: true,
	gameRoster: null,
	welcome: [],
})

export const COOP_TAGS = tags({
	raptor_difficulty: 'hard',
	raptor_queen_count: '3',
	raptor_queentimemult: '1.3',
	raptor_firstwavesboost: '2',
	startmetal: '2500',
	startenergy: '2500',
	multiplier_buildpower: '1.5',
	experimentallegionfaction: '1',
	tweakdefs: 'LS0gSGFyZGllciBjb21tYW5kZXJz',
})

/** The Lua in the co-op lobby's tweak slot. */
const LUA = `-- Hardier commanders
-- More health and a longer reach, so a lone commander can hold a gate.
for name, def in pairs(UnitDefs) do
	if def.customparams and def.customparams.iscommander then
		def.health = math.floor(def.health * 1.5)
		def.sightdistance = def.sightdistance + 150

		for _, weapon in pairs(def.weapondefs or {}) do
			weapon.range = math.floor((weapon.range or 0) * 1.2)
		end
	end
end
`

export const TWEAK: TweakView = {
	text: LUA,
	formatted: LUA,
	name: 'Hardier commanders',
	summary: `${LUA.length}:5d1c`,
	diagnostics: [],
}

/** What sending it would take of the room's one command. */
export const PREPARED: Prepared = {
	minified: LUA,
	blob: '',
	command: '',
	gauge: {
		raw: LUA.length,
		minified: 312,
		blob: 416,
		command: 437,
		cap: 16385,
		fits: true,
	},
}

const section = (key: string, name: string, weight: number): ModOption => ({
	key,
	name,
	type: 'section',
	weight,
})
const number = (
	section: string,
	key: string,
	name: string,
	def: number,
	desc: string,
): ModOption => ({ key, name, desc, section, def, type: 'number' })
const toggle = (
	section: string,
	key: string,
	name: string,
	desc: string,
): ModOption => ({ key, name, desc, section, def: false, type: 'bool' })

/**
 * A stand-in for BAR's modoption table, whose own words are BAR's under GPL
 * v2 and in no build of ours: the keys are the game's, the words invented.
 */
export const OPTIONS: ModOption[] = [
	section('options_main', 'Main', 100),
	toggle(
		'options_main',
		'experimentallegionfaction',
		'Legion faction',
		'Adds a third faction to pick from.',
	),
	number(
		'options_main',
		'maxunits',
		'Units per player',
		2000,
		'The most units one player may own.',
	),
	section('raptor_defense_options', 'Raptors', 90),
	{
		key: 'raptor_difficulty',
		name: 'Difficulty',
		desc: 'How strong the waves are, and how fast they grow.',
		type: 'list',
		section: 'raptor_defense_options',
		def: 'normal',
		items: [
			{ key: 'easy', name: 'Easy' },
			{ key: 'normal', name: 'Normal' },
			{ key: 'hard', name: 'Hard' },
			{ key: 'epic', name: 'Epic' },
		],
	},
	number(
		'raptor_defense_options',
		'raptor_queen_count',
		'Queens',
		1,
		'How many queens arrive at the end.',
	),
	number(
		'raptor_defense_options',
		'raptor_queentimemult',
		'Queen arrival time',
		1,
		'Above 1, the queens take longer to come.',
	),
	number(
		'raptor_defense_options',
		'raptor_firstwavesboost',
		'First waves',
		1,
		'How much larger the opening waves are.',
	),
	toggle(
		'raptor_defense_options',
		'raptor_endless',
		'Endless',
		'The waves go on after the queens fall.',
	),
	section('options_cheats', 'Cheats', -10),
	number(
		'options_cheats',
		'startmetal',
		'Starting metal',
		1000,
		'What each player starts with.',
	),
	number(
		'options_cheats',
		'startenergy',
		'Starting energy',
		1000,
		'What each player starts with.',
	),
	number(
		'options_cheats',
		'multiplier_buildpower',
		'Build power',
		1,
		'How fast builders build.',
	),
]

export const SCORE: Score = {
	challenge: 17.4,
	full: null,
	sizes: [],
	seated: 7,
	handicap: 0,
	percentile: 71,
	winChance: 0.46,
	evidenceGames: 4200,
	confidence: { level: 'high', plusMinusPoints: 1.8, reasons: [] },
	bestEffort: false,
	tweaksPending: false,
	dataUntil: null,
	dataSince: null,
	aiType: 'Raptors',
	aiFamily: 'RaptorsAI',
	histogram: [],
	totalGames: 0,
	matched: {
		status: 'exact',
		method: '',
		similarity: null,
		differenceCount: 0,
		hiddenDifferences: 0,
		diffs: [],
	},
	degradation: null,
	completeness: null,
	players: [],
	unresolvedPlayers: [],
	setup: null,
	settingHash: null,
	contractHash: null,
}

/** What is said in our lobby, each line by where its speaker sits; 0 is us. */
const SAID: Record<string, [speaker: number, text: string][]> = {
	[COOP]: [
		[1, 'three queens this time?'],
		[0, 'yes, and a bit more starting metal to make up for it'],
		[2, 'I can take the north ridge'],
		[3, 'going air, need someone on anti-air early'],
		[4, 'on it'],
		[5, 'first time on hard, any tips?'],
		[2, 'walls and light turrets first, save the big guns for later'],
		[0, 'the commander tweak helps too, you can hold a gate alone for a while'],
	],
	[MODDED]: [
		[2, 'what do the spheres do?'],
		[0, 'they roll in from the edges and flatten whatever is in the way'],
		[4, 'friend or foe?'],
		[0, 'yes'],
		[1, 'adding low gravity after this one'],
	],
}

/** The talk in `title` among `people`, half a minute between lines. */
export const chat = (title: string, people: string[]): ChatLine[] =>
	(SAID[title] ?? []).map(([speaker, text], at, all) => ({
		seq: at + 1,
		room: '#battle',
		from: people[speaker] ?? ME,
		text,
		kind: 'chat',
		mention: false,
		at: Math.floor(Date.now() / 1000) - (all.length - at) * 30,
	}))

const daysAgo = (days: number) =>
	new Date(Date.now() - days * 24 * 60 * 60 * 1000).toISOString()

const mutator = (
	source: string,
	title: string,
	description: string,
	commit: string,
	days: number,
): MutatorView => {
	const pin = `github:${source}@${commit.repeat(5)}`
	return {
		name: title,
		title,
		description,
		here: true,
		check: { verdict: 'same', hash: 1 },
		source: pin,
		date: daysAgo(days),
		key: pin,
		standing: { kind: 'trusted', sandboxed: true },
		leftOut: [],
	}
}

export const MUTATORS: ContentCheckView = {
	game: { verdict: 'same', hash: 1 },
	map: { verdict: 'same', hash: 1 },
	mutators: [
		mutator(
			'tetrisface/sphere-spawner',
			'Sphere Spawner',
			'Glowing spheres that roll in from the edges of the map.',
			'9108a17c',
			3,
		),
		mutator(
			'kestrel-mods/long-nights',
			'Long Nights',
			'Darkness falls every ten minutes, and radar starts to matter.',
			'4be07d25',
			11,
		),
		mutator(
			'kestrel-mods/quiet-commanders',
			'Quiet Commanders',
			'Commanders that leave no trace on radar.',
			'c2f9513e',
			26,
		),
	],
}

const OFFERS: [name: string, source: string, days: number][] = [
	['Sphere Spawner', 'tetrisface/sphere-spawner', 3],
	['Long Nights', 'kestrel-mods/long-nights', 11],
	['Quiet Commanders', 'kestrel-mods/quiet-commanders', 26],
	['Low Gravity', 'kestrel-mods/low-gravity', 40],
	['Tiny Titans', 'kestrel-mods/tiny-titans', 58],
]

export const MODDED_TAGS: MyBattleView['scriptTags'] = {
	'game/mutatorhost': '1',
	...Object.fromEntries(
		OFFERS.flatMap(([name, source, days], at) => [
			[`game/mutatoroffer${at}`, name],
			[`game/mutatoroffer${at}source`, `github:${source}@${'0'.repeat(40)}`],
			[`game/mutatoroffer${at}date`, daysAgo(days)],
		]),
	),
}
