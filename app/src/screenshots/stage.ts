/**
 * The app as the README shows it: made-up people on the two built-in
 * servers, drawn by the real components with Tauri's own IPC mocks standing
 * in for Rust. Loaded ahead of `main.tsx` by `scripts/screenshots.ts` alone;
 * no shipped build contains it.
 */
import type { Channel } from '@tauri-apps/api/core'
import { mockConvertFileSrc, mockIPC, mockWindows } from '@tauri-apps/api/mocks'
import type { Settings } from '../ipc/bindings/Settings'
import type { UiMessage } from '../ipc/bindings/UiMessage'
import type { VersionView } from '../ipc/bindings/VersionView'
import { battleKey } from '../lib/battles'
import { ME, session } from './people'
import {
	BAR_ROOMS,
	COOP,
	COOP_TAGS,
	LISTED,
	MODDED,
	MODDED_TAGS,
	MODS_ROOMS,
	MUTATORS,
	OPTIONS,
	PREPARED,
	RAPTORS,
	SCORE,
	TWEAK,
	chat,
	listedScore,
	myBattle,
} from './rooms'
import { SCENES, type Scene } from './scenes'
import { STATUS, USAGE } from './widgets'

declare global {
	interface Window {
		/** Set once the scene is on screen, for the driver to wait for. */
		__staged?: boolean
	}
}

const BAR = 'server4.beyondallreason.info'
const MODS = 'server.pve.bar'

type Staging = {
	route: string
	/** The lobby we are in, by title. */
	lobby?: string
	/** What is clicked on the way, in turn, each once it is drawn. */
	clicks?: string[]
	/** What has to be drawn before the picture is taken. */
	shows: string
	/** The setup pane's width, where it is what the picture is about. */
	setup?: number
}

const STAGING: Record<Scene, Staging> = {
	battles: { route: '/battles', shows: '.battle-row' },
	room: { route: '/room', lobby: COOP, shows: '.setup-rows .opt' },
	setup: {
		route: '/room',
		lobby: COOP,
		setup: 800,
		clicks: ['.setup-tab.ours', '[data-key="tweakdefs"] .slot-open'],
		shows: '.tweak-inline .view-line:nth-child(9)',
	},
	mutators: {
		route: '/room',
		lobby: MODDED,
		setup: 700,
		shows: '.mod-row',
	},
	widgets: { route: '/widgets', shows: '.widget-row' },
}

const wanted = new URLSearchParams(location.search).get('scene')
const scene = SCENES.find((name) => name === wanted) ?? 'battles'
const staging = STAGING[scene]
location.hash = `#${staging.route}`
// What one scene remembers is not the next one's to find.
localStorage.clear()
if (staging.setup)
	localStorage.setItem('modlobby.setupWidth', String(staging.setup))

const version: VersionView = { version: '', commit: '', playsOnline: true }

const settings: Settings = {
	$schema: null,
	lan: { enabled: false },
	games: { overrides: [] },
	mods: { trusted: [], newPerCommit: false, sandboxBar: false, openGames: [] },
	servers: [
		{
			builtin: 'bar',
			host: BAR,
			name: 'BAR',
			ports: [8200],
			allowUnencrypted: true,
			website: null,
			rapid: null,
			maps: null,
			username: ME,
			channels: [],
			autoLogin: null,
		},
		{
			builtin: 'mods',
			host: MODS,
			name: 'modserver',
			ports: [8201],
			allowUnencrypted: false,
			website: `https://${MODS}`,
			rapid: null,
			maps: null,
			username: ME,
			channels: [],
			autoLogin: null,
		},
	],
	account: { rememberPassword: true, autoLogin: true },
	connection: { idleDisconnectMinutes: 60 },
	paths: { dataDir: null },
	play: {
		joinAs: 'remember',
		lastWasPlayer: true,
		lastSide: 0,
		autoLaunch: true,
		autoDownload: true,
		pveStats: true,
		showLeaversPve: true,
		showLeaversPvp: false,
	},
	notifications: {
		privateMessage: 'desktop',
		mention: 'desktop',
		ring: 'desktop',
		friendOnline: 'off',
		friendRequest: 'both',
		party: 'both',
		vote: 'lobby',
		gameStarting: 'desktop',
		gameEnded: 'desktop',
		doNotDisturb: false,
		widgetUpdates: true,
	},
	battleList: {
		showPassworded: true,
		showLocked: true,
		showRunning: true,
		showEmpty: false,
		friendsOnly: false,
		mode: 'all',
		sort: 'relevance',
		sortDescending: false,
	},
	chat: {
		filterHostChatter: true,
		maxLines: 3000,
		muted: [],
		translate: false,
		translateInto: 'en',
		translateFrom: [],
		alwaysTranslate: [],
		neverTranslate: [],
	},
	overlay: {
		enabled: true,
		hotkey: 'Alt+Shift+L',
		returnFocusToGame: true,
		inGameEscape: true,
		edgeLine: false,
		paddingX: 40,
		paddingY: 40,
	},
	tweaks: { styluaConfig: null, defaultSlot: 'tweakdefs1' },
	logging: { filter: 'info' },
	updates: { automatic: true, download: true },
	ui: { scale: {} },
}

const servers = [
	session(BAR, BAR_ROOMS, { mine: staging.lobby }),
	session(MODS, MODS_ROOMS, { skip: 70, mine: staging.lobby }),
]

const home = servers.find(({ battles }) =>
	battles.some(({ title }) => title === staging.lobby),
)
const lobby = home?.battles.find(({ title }) => title === staging.lobby)
const modded = staging.lobby === MODDED
if (home && lobby) {
	home.myBattle = myBattle(lobby.id, modded ? MODDED_TAGS : COOP_TAGS)
	if (!modded) lobby.bots = [RAPTORS]
}
/** Who is in our lobby, as they sit: us first, the host's bot last. */
const people = (home?.users ?? [])
	.filter(({ battleId }) => battleId === lobby?.id)
	.map(({ name }) => name)

/** Everything the runtime says at the start: the state, then the chat. */
const messages: UiMessage[] = [
	{
		type: 'snapshot',
		data: {
			servers,
			engine: { state: 'idle' },
			download: { state: 'idle' },
			paste: { state: 'idle' },
			skirmish: null,
			ways: {},
			content: lobby
				? { engine: true, game: true, map: true, held: false }
				: null,
			contentCheck: modded ? MUTATORS : { game: null, map: null, mutators: [] },
		},
	},
	{
		type: 'deltas',
		data: {
			server: home?.server ?? null,
			deltas: chat(staging.lobby ?? '', people).map((data) => ({
				type: 'chat',
				data,
			})),
		},
	},
]

const scores = Object.fromEntries(
	servers.flatMap(({ server, battles }) =>
		battles.flatMap(({ id, title }) => {
			const challenge = LISTED[title]
			return challenge === undefined
				? []
				: [[battleKey(server, id), listedScore(challenge)]]
		}),
	),
)

/**
 * What each command answers. One missing here answers `null` and is named on
 * the console, so a command the app grows is noticed.
 */
const ANSWERS: Record<string, unknown> = {
	activity: null,
	auto_login: { settings, failures: [] },
	engine_def_tags: { weapon: [] },
	game_ais: [],
	game_modoptions: {
		version: 'Beyond All Reason test-31134-8b3ae4c',
		installed: true,
		options: OPTIONS,
	},
	game_unit_names: [],
	get_settings: settings,
	is_fullscreen: false,
	lava_room: null,
	list_drafts: [],
	// The app's console on its way to Rust's log: it is on the console already.
	log_message: null,
	login_holds: {},
	map_index: { images: {}, names: {}, maps: {} },
	newer_engine: null,
	newer_game: null,
	news: null,
	overlay_active: false,
	pve_listed_scores: scores,
	pve_score: SCORE,
	remembered_battle: null,
	request_game_status: null,
	sandbox_unavailable: null,
	start_boxes: null,
	tweak_check: { problems: [], outline: [] },
	tweak_decode: TWEAK,
	tweak_prepare: PREPARED,
	warm_map_pictures: null,
	widget_installed: STATUS,
	widget_usage: USAGE,
}

window.__MODLOBBY_BOOT__ = {
	settings,
	recovered: null,
	keptUpdate: null,
	resumed: null,
	version,
}
mockWindows('main')
// `http://thumb.localhost/`, which the driver answers with the map pictures.
mockConvertFileSrc('windows')
mockIPC(
	(command, args) => {
		if (command === 'subscribe') {
			const { channel } = args as unknown as { channel: Channel<UiMessage> }
			for (const message of messages) channel.onmessage(message)
			return null
		}
		if (!(command in ANSWERS)) console.warn(`no answer for ${command}`)
		return ANSWERS[command] ?? null
	},
	{ shouldMockEvents: true },
)

const frame = () => new Promise((done) => requestAnimationFrame(done))

async function drawn(selector: string): Promise<HTMLElement> {
	for (;;) {
		const found = document.querySelector<HTMLElement>(selector)
		if (found) return found
		await frame()
	}
}

/** Walks to the scene, and says so once its fonts are in. */
async function stage(): Promise<void> {
	// Nothing is caught halfway through a fade, the editor's scrollbar included.
	const still = new CSSStyleSheet()
	still.replaceSync(`
		*, ::before, ::after { transition: none !important; animation: none !important }
		.monaco-editor .scrollbar { display: none !important }
	`)
	document.adoptedStyleSheets = [still]
	for (const selector of staging.clicks ?? []) (await drawn(selector)).click()
	await drawn(staging.shows)
	await document.fonts.ready
	window.__staged = true
}
void stage()
