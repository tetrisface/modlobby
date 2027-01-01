import type { Channel } from '@tauri-apps/api/core'
import { invoke } from './invoke'
import type { Act } from './bindings/Act'
import type { AiChoice } from './bindings/AiChoice'
import type { Arrangement } from './bindings/Arrangement'
import type { AutoLogin } from './bindings/AutoLogin'
import type { BarConfig } from './bindings/BarConfig'
import type { BattleOn } from './bindings/BattleOn'
import type { ArrangementView } from './bindings/ArrangementView'
import type { BuildOrders } from './bindings/BuildOrders'
import type { Check } from './bindings/Check'
import type { CommitView } from './bindings/CommitView'
import type { Encoded } from './bindings/Encoded'
import type { DefTags } from './bindings/DefTags'
import type { DiffView } from './bindings/DiffView'
import type { Kind } from './bindings/Kind'
import type { MapIndex } from './bindings/MapIndex'
import type { TranslationPack } from './bindings/TranslationPack'
import type { TranslationModels } from './bindings/TranslationModels'
import type { TranslationProgress } from './bindings/TranslationProgress'
import type { NewsFeed } from './bindings/NewsFeed'
import type { Prepared } from './bindings/Prepared'
import type { RapidSummary } from './bindings/RapidSummary'
import type { Reel } from './bindings/Reel'
import type { Published } from './bindings/Published'
import type { ReplayView } from './bindings/ReplayView'
import type { SkirmishOptions } from './bindings/SkirmishOptions'
import type { BoxesView } from './bindings/BoxesView'
import type { Book } from './bindings/Book'
import type { GameOptions } from './bindings/GameOptions'
import type { Generation } from './bindings/Generation'
import type { ModOption } from './bindings/ModOption'
import type { ModSetView } from './bindings/ModSetView'
import type { FootageBattle } from './bindings/FootageBattle'
import type { FootageNeeds } from './bindings/FootageNeeds'
import type { FootageProgress } from './bindings/FootageProgress'
import type { FoldKinds } from './bindings/FoldKinds'
import type { HistoryView } from './bindings/HistoryView'
import type { HostChoice } from './bindings/HostChoice'
import type { Plan } from './bindings/Plan'
import type { PlayerFilesView } from './bindings/PlayerFilesView'
import type { HardestClears } from './bindings/HardestClears'
import type { ListedScore } from './bindings/ListedScore'
import type { LavaRoom } from './bindings/LavaRoom'
import type { Score } from './bindings/Score'
import type { Sections } from './bindings/Sections'
import type { Settings } from './bindings/Settings'
import type { Tile } from './bindings/Tile'
import type { TrustAsk } from './bindings/TrustAsk'
import type { Deleted } from './bindings/Deleted'
import type { Install } from './bindings/Install'
import type { InstalledWidget } from './bindings/InstalledWidget'
import type { Usage } from './bindings/Usage'
import type { WidgetStatus } from './bindings/WidgetStatus'
import type { Slot } from './bindings/Slot'
import type { TweakView } from './bindings/TweakView'
import type { UiMessage } from './bindings/UiMessage'
import type { UpdateProgress } from './bindings/UpdateProgress'
import type { ValuesView } from './bindings/ValuesView'
import type { VersionView } from './bindings/VersionView'
import type { WrappedAnswer } from './bindings/WrappedAnswer'
import type { WrappedFile } from './bindings/WrappedFile'
import type { WrappedProgress } from './bindings/WrappedProgress'

/** The shape every failed command rejects with (`ApiError` in commands.rs). */
export type ApiError = { code: string; message: string }

export type VoteChoice = 'y' | 'n' | 'b'

export const api = {
	subscribe: (channel: Channel<UiMessage>) =>
		invoke<void>('subscribe', { channel }),
	/**
	 * Logs in to `server` (its id), answering with the settings as the login
	 * left them — apply them, or the next save writes the old account back.
	 */
	login: (
		server: string,
		username: string,
		password: string | null,
		remember: boolean,
		autoLogin: boolean,
	) =>
		invoke<Settings>('login', {
			server,
			username,
			password,
			remember,
			autoLogin,
		}),
	/** Logs out of `server`, or of every server with none named. */
	logout: (server: string | null = null) => invoke<void>('logout', { server }),
	/** What the rapid master index at `url` lists; refused if it is not one. */
	checkRapid: (url: string) => invoke<RapidSummary>('check_rapid', { url }),
	/** What `server`'s own rapid publishes, newest first; empty without one. */
	rapidGames: (server: string) =>
		invoke<Published[]>('rapid_games', { server }),
	/** Resolves if `url` answers like a map search; refused with why if not. */
	checkMapSearch: (url: string) => invoke<void>('check_map_search', { url }),
	/**
	 * Forgets which way into `host` worked, and the certificate trusted there,
	 * so the next connect tries every way.
	 */
	forgetWay: (host: string) => invoke<void>('forget_way', { host }),
	/** Where BAR's lobby, games and maps are: what an empty address means. */
	barConfig: () => invoke<BarConfig>('bar_config'),
	/** Tries the last login again, under `server`'s login limit. */
	reconnect: (server: string) => invoke<void>('reconnect', { server }),
	/** Answers with the user agreement the server replies to the first login with. */
	register: (
		server: string,
		username: string,
		password: string,
		email: string,
	) => invoke<string[]>('register', { server, username, password, email }),
	/**
	 * Finishes that login; the account is what this machine remembers after,
	 * and the settings that say so come back.
	 */
	confirmAgreement: (
		server: string,
		username: string,
		password: string,
		code: string,
		remember: boolean,
		autoLogin: boolean,
	) =>
		invoke<Settings>('confirm_agreement', {
			server,
			username,
			password,
			code,
			remember,
			autoLogin,
		}),
	/** Why a username would be refused, without spending a round trip on it. */
	nameProblem: (username: string) =>
		invoke<string | null>('name_problem', { username }),
	loginWait: (server: string) => invoke<number>('login_wait', { server }),
	/**
	 * How the start's logins went, once they are over. Rust begins them before
	 * the page exists; this waits on them.
	 */
	autoLogin: () => invoke<AutoLogin>('auto_login'),
	/**
	 * When each of the start's logins that is being held back goes out, as
	 * `Date.now()` moments by server.
	 */
	loginHolds: () => invoke<Record<string, number>>('login_holds'),
	joinBattle: (server: string, id: number, password: string | null) =>
		invoke<void>('join_battle', { server, id, password }),
	leaveBattle: () => invoke<void>('leave_battle'),
	rememberedBattle: () => invoke<BattleOn | null>('remembered_battle'),
	forgetBattle: () => invoke<void>('forget_battle'),
	launch: () => invoke<void>('launch'),
	sayBattle: (text: string) => invoke<void>('say_battle', { text }),
	vote: (choice: VoteChoice) => invoke<void>('vote', { choice }),
	setOption: (key: string, value: string) =>
		invoke<void>('set_option', { key, value }),
	joinChannel: (server: string, room: string, key: string | null) =>
		invoke<void>('join_channel', { server, room, key }),
	leaveChannel: (server: string, room: string) =>
		invoke<void>('leave_channel', { server, room }),
	sayChannel: (server: string, room: string, text: string) =>
		invoke<void>('say_channel', { server, room, text }),
	sayPrivate: (server: string, user: string, text: string) =>
		invoke<void>('say_private', { server, user, text }),
	listChannels: (server: string) => invoke<void>('list_channels', { server }),
	downloadMissing: () => invoke<void>('download_missing'),
	/** Looks at what is installed again, for an engine that arrived by hand. */
	recheckContent: () => invoke<void>('recheck_content'),
	mapIndex: () => invoke<MapIndex>('map_index'),
	translationModels: () => invoke<TranslationModels>('translation_models'),
	/** Fetches a language pair's model when it is not here yet. */
	translationPack: (
		from: string,
		to: string,
		progress: Channel<TranslationProgress>,
	) => invoke<TranslationPack>('translation_pack', { from, to, progress }),
	translationFile: (id: string) =>
		invoke<ArrayBuffer>('translation_file', { id }),
	warmMapPictures: (maps: string[], tiles: Tile[], whole: Tile[]) =>
		invoke<void>('warm_map_pictures', { maps, tiles, whole }),

	// ---- Wrapped ----
	/** One account's PvE year. `progress` hears the download, if there is one. */
	wrappedSeason: (account: number, progress: Channel<WrappedProgress>) =>
		invoke<WrappedAnswer>('wrapped_season', { account, progress }),
	/** The footage there is of a film's battles, by their place. */
	wrappedFootage: (account: number, battles: FootageBattle[]) =>
		invoke<Reel>('wrapped_footage', { account, battles }),
	/** What filming them would download first. */
	wrappedFootageNeeds: (account: number, battles: FootageBattle[]) =>
		invoke<FootageNeeds>('wrapped_footage_needs', { account, battles }),
	/**
	 * How many of them would be searched side by side now. It answers after a
	 * second, in which it sees what the computer is busy with.
	 */
	wrappedEngines: (battles: number) =>
		invoke<number>('wrapped_engines', { battles }),
	/** How many bytes deleting the account's footage frees. */
	wrappedFootageSize: (account: number) =>
		invoke<number>('wrapped_footage_size', { account }),
	/** Deletes what was filmed and searched of all the account's battles. */
	wrappedFootageDelete: (account: number) =>
		invoke<void>('wrapped_footage_delete', { account }),
	/**
	 * Films them, and answers why for each that could not be. Of those being
	 * filmed already it tells how far they are, and answers when they are done.
	 */
	wrappedFilm: (
		account: number,
		battles: FootageBattle[],
		progress: Channel<FootageProgress>,
	) =>
		invoke<(string | null)[]>('wrapped_film', { account, battles, progress }),
	/** What is being filmed; `null` when nothing is. */
	wrappedFilming: () => invoke<Generation | null>('wrapped_filming'),
	wrappedFilmCancel: () => invoke<void>('wrapped_film_cancel'),
	/** A battle's build orders, from its recording: fetched once and kept. */
	wrappedBuildOrders: (
		account: number,
		gameId: string,
		recording: string | null,
	) =>
		invoke<BuildOrders>('wrapped_build_orders', {
			account,
			gameId,
			recording,
		}),
	wrappedSaveBegin: () => invoke<void>('wrapped_save_begin'),
	wrappedSaveWrite: (position: number, bytes: Uint8Array) =>
		invoke<void>('wrapped_save_write', bytes, {
			headers: { position: String(position) },
		}),
	/**
	 * Moves the file to Downloads and answers where it is. `battle` is in its
	 * name, where it is of one.
	 */
	wrappedSaveFinish: (player: string, kind: WrappedFile, battle?: string) =>
		invoke<string>('wrapped_save_finish', { player, kind, battle }),
	wrappedSaveCancel: () => invoke<void>('wrapped_save_cancel'),
	wrappedShowSaved: () => invoke<void>('wrapped_show_saved'),

	// ---- news ----
	/** The feed and how much of it is new, in one answer so the two agree. */
	news: () => invoke<NewsFeed>('news'),
	markNewsRead: () => invoke<void>('mark_news_read'),

	downloadEngine: (version: string) =>
		invoke<string>('download_engine', { version }),
	stopDownload: () => invoke<void>('stop_download'),
	cancelPaste: () => invoke<void>('cancel_paste'),
	appVersion: () => invoke<VersionView>('app_version'),
	checkUpdate: () => invoke<UpdateProgress>('check_update'),
	installUpdate: () => invoke<UpdateProgress>('install_update'),
	/** The version the start is installing ahead of the app; `null` when none. */
	keptUpdate: () => invoke<string | null>('kept_update'),
	/** What that install came to; answers only when it did not install. */
	resumeUpdate: () => invoke<UpdateProgress | null>('resume_update'),
	/** The view on screen, for an update's restart to come back to. */
	noteView: (view: string) => invoke<void>('note_view', { view }),
	/** The generation under way, or to go on by itself; `null` with neither. */
	noteGeneration: (generation: Generation | null) =>
		invoke<void>('note_generation', { generation }),
	/** What was noted last, by this page or its earlier self. */
	notedGeneration: () => invoke<Generation | null>('noted_generation'),
	/**
	 * Answers once the way back to the lobby an update's restart left is over,
	 * with what there is to say about it.
	 */
	rejoined: () => invoke<string | null>('rejoined'),
	/** Something went wrong this session: the next look for a fix comes sooner. */
	noteTrouble: () => invoke<void>('note_trouble'),
	ring: (user: string) => invoke<void>('ring', { user }),
	addBot: (
		name: string,
		ai: string,
		team: number,
		allyTeam: number,
		colour: number,
		options: Record<string, string> = {},
	) => invoke<void>('add_bot', { name, ai, team, allyTeam, colour, options }),
	/** Only for an AI we added. An empty value restores its default. */
	setBotOption: (name: string, key: string, value: string) =>
		invoke<void>('set_bot_option', { name, key, value }),
	/** Only for an AI we added: the server drops anyone else's, silently. */
	updateBot: (
		name: string,
		team: number,
		allyTeam: number,
		handicap: number,
		colour: number,
	) => invoke<void>('update_bot', { name, team, allyTeam, handicap, colour }),
	removeBot: (name: string) => invoke<void>('remove_bot', { name }),
	setAway: (away: boolean) => invoke<void>('set_away', { away }),
	activity: () => invoke<void>('activity'),
	overlayActive: () => invoke<boolean>('overlay_active'),
	overlayToggle: () => invoke<void>('overlay_toggle'),
	overlayPainted: () => invoke<void>('overlay_painted'),
	stopGame: () => invoke<boolean>('stop_game'),
	quitAll: () => invoke<void>('quit_all'),
	shutdown: () => invoke<void>('shutdown'),
	isFullscreen: () => invoke<boolean>('is_fullscreen'),
	toggleFullscreen: () => invoke<boolean>('toggle_fullscreen'),
	startBoxes: (teams: number) =>
		invoke<BoxesView | null>('start_boxes', { teams }),
	decodeBoxes: (raw: string, teams: number) =>
		invoke<[number, number][][] | null>('decode_boxes', { raw, teams }),
	currentArrangement: (teams: number) =>
		invoke<ArrangementView | null>('current_arrangement', { teams }),
	encodeBoxes: (arrangement: Arrangement) =>
		invoke<Encoded>('encode_boxes', { arrangement }),
	describeMapOption: (key: string, raw: string) =>
		invoke<string>('describe_map_option', { key, raw }),
	flashEngine: () => invoke<boolean>('flash_engine'),
	engineInFront: () => invoke<boolean>('engine_in_front'),
	/** Whether the running engine has opened a window yet. */
	engineHasWindow: () => invoke<boolean>('engine_has_window'),
	requestGameStatus: (server: string, founder: string) =>
		invoke<void>('request_game_status', { server, founder }),

	pveScore: () => invoke<Score | null>('pve_score'),
	/** lavabalance's ratings for the room we are in; `null` unless it is a lava room. */
	lavaRoom: () => invoke<LavaRoom | null>('lava_room'),
	/** A mode's hardest clears; `null` while PvE stats are switched off. */
	pveHardestClears: (mode: string) =>
		invoke<HardestClears | null>('pve_hardest_clears', { mode }),
	/** What each room in the battle list last scored, by battle list key. */
	pveListedScores: () =>
		invoke<Record<string, ListedScore>>('pve_listed_scores'),
	widgetUsage: () => invoke<Usage | null>('widget_usage'),
	/** When the held usage document was built; re-checked by Rust hourly. */
	widgetUsageGeneratedAt: () =>
		invoke<string | null>('widget_usage_generated_at'),
	/** What modlobby installed, and what BAR's own config says about it. */
	widgetInstalled: () => invoke<WidgetStatus>('widget_installed'),
	widgetInstall: (key: string, name: string, install: Install) =>
		invoke<InstalledWidget>('widget_install', { key, name, install }),
	widgetUpdate: (key: string, name: string, install: Install) =>
		invoke<InstalledWidget>('widget_update', { key, name, install }),
	widgetDisable: (name: string) => invoke<boolean>('widget_disable', { name }),
	widgetEnable: (name: string) => invoke<boolean>('widget_enable', { name }),
	/** Removes what modlobby installed and reports what it deliberately left. */
	widgetDelete: (key: string) => invoke<Deleted>('widget_delete', { key }),

	// ---- saved room setups ----
	gameModOptions: (game: string) =>
		invoke<GameOptions>('game_modoptions', { game }),
	gameAis: (game: string) => invoke<AiChoice[]>('game_ais', { game }),
	/**
	 * A newer version of this game than the room is set to, from BAR's rapid,
	 * or `null` when it is current. For the room nobody else keeps up to date.
	 */
	newerGame: (game: string) => invoke<string | null>('newer_game', { game }),
	/** The engine BAR plays on, or `null` when this one is no older. */
	newerEngine: (engine: string) =>
		invoke<string | null>('newer_engine', { engine }),
	/** What an engine AI declares it can be told; empty when it declares none. */
	aiOptions: (engine: string, ai: string) =>
		invoke<ModOption[]>('ai_options', { engine, ai }),
	listPresets: () => invoke<Book>('list_presets'),
	chobbyPresetsPath: () => invoke<string | null>('chobby_presets_path'),
	openPresetsFile: () => invoke<void>('open_presets_file'),
	savePreset: (name: string) => invoke<Book>('save_preset', { name }),
	presetFromReplay: (path: string, name: string) =>
		invoke<Book>('preset_from_replay', { path, name }),
	/** Somebody else's game, by its BAR replay id, put into the room on the server as a preset loads. */
	remoteReplayApply: (gameId: string, sections: Sections) =>
		invoke<Plan>('remote_replay_apply', { gameId, sections }),
	/** The same, into the room with no server behind it. */
	skirmishRemoteReplayApply: (gameId: string, sections: Sections) =>
		invoke<Plan>('skirmish_remote_replay_apply', { gameId, sections }),
	remoteReplayToPreset: (gameId: string, name: string) =>
		invoke<Book>('remote_replay_save_preset', { gameId, name }),
	deletePreset: (name: string) => invoke<Book>('delete_preset', { name }),
	renamePreset: (from: string, to: string) =>
		invoke<Book>('rename_preset', { from, to }),
	planPreset: (name: string, sections: Sections) =>
		invoke<Plan>('plan_preset', { name, sections }),
	applyPreset: (name: string, sections: Sections) =>
		invoke<Plan>('apply_preset', { name, sections }),
	importPresets: () =>
		invoke<{ book: Book; skipped: number }>('import_presets'),
	exportPresets: (names: string[]) =>
		invoke<number>('export_presets', { names }),

	// ---- the settings of games already played ----
	/** The history as last read, without looking at the replays. */
	gameHistory: () => invoke<HistoryView>('game_history'),
	/**
	 * Reads the replays new or changed since the last look, and answers with
	 * the history after; progress arrives on `game-history-scan`.
	 */
	gameHistoryScan: () => invoke<HistoryView>('game_history_scan'),
	/** One tweak's blob, by its id. */
	gameHistoryBlob: (id: string) => invoke<string>('game_history_blob', { id }),
	/** A room's modoptions held to the rule a game's are, to compare with one. */
	gameHistoryValues: (values: Record<string, string>) =>
		invoke<ValuesView>('game_history_values', { values }),
	/** Puts a setting into the room, leaving out `skip`; see `applyPreset`. */
	applyHistory: (key: string, sections: Sections, skip: string[]) =>
		invoke<Plan>('game_history_apply', { key, sections, skip }),
	historyToPreset: (key: string, name: string) =>
		invoke<Book>('game_history_save_preset', { key, name }),
	rememberPlayed: (played: boolean) =>
		invoke<Settings>('remember_played', { played }),
	rememberSide: (side: number) => invoke<Settings>('remember_side', { side }),
	rememberChannels: (server: string, channels: string[]) =>
		invoke<Settings>('remember_channels', { server, channels }),
	skirmishOptions: () => invoke<SkirmishOptions>('skirmish_options'),

	// ---- the room with no server behind it ----
	/** Opens it, on the newest of whatever this machine has unless told otherwise. */
	skirmishOpen: (
		game: string | null,
		map: string | null,
		engine: string | null,
	) => invoke<void>('skirmish_open', { game, map, engine }),
	skirmishClose: () => invoke<void>('skirmish_close'),
	/** One change to it. Every way it can change goes through here. */
	skirmishAct: (act: Act) => invoke<void>('skirmish_act', { act }),
	skirmishLaunch: () => invoke<void>('skirmish_launch'),
	skirmishDownloadMissing: () => invoke<void>('skirmish_download_missing'),
	skirmishStartBoxes: (teams: number) =>
		invoke<BoxesView | null>('skirmish_start_boxes', { teams }),
	skirmishCurrentArrangement: (teams: number) =>
		invoke<ArrangementView | null>('skirmish_current_arrangement', { teams }),
	skirmishPveScore: () => invoke<Score | null>('skirmish_pve_score'),
	skirmishSavePreset: (name: string) =>
		invoke<Book>('skirmish_save_preset', { name }),
	skirmishApplyPreset: (name: string, sections: Sections) =>
		invoke<Plan>('skirmish_apply_preset', { name, sections }),
	skirmishApplyHistory: (key: string, sections: Sections, skip: string[]) =>
		invoke<Plan>('skirmish_game_history_apply', { key, sections, skip }),
	skirmishTweakSend: (
		lua: string,
		slot: Slot,
		direct: boolean,
		minify: boolean,
	) => invoke<Prepared>('skirmish_tweak_send', { lua, slot, direct, minify }),
	skirmishTweakClear: (slot: Slot) =>
		invoke<void>('skirmish_tweak_clear', { slot }),
	listReplays: () => invoke<ReplayView[]>('list_replays'),
	playReplay: (path: string) => invoke<void>('play_replay', { path }),
	/** Somebody else's replay, by its BAR id: fetched from BAR's archive, then played. */
	playRemoteReplay: (gameId: string) =>
		invoke<void>('play_remote_replay', { gameId }),
	friendAction: (
		server: string,
		action: 'request' | 'accept' | 'decline' | 'remove' | 'ignore' | 'unignore',
		user: string,
	) => invoke<void>('friend_action', { server, action, user }),
	/**
	 * `target` is who, to invite or to take an invitation back from; the
	 * party's id, to accept or decline one; nothing, to leave.
	 */
	partyAction: (
		server: string,
		action: 'invite' | 'cancel' | 'accept' | 'decline' | 'leave',
		target: string,
	) => invoke<void>('party_action', { server, action, target }),
	getSettings: () => invoke<Settings>('get_settings'),
	settingsRecovered: () => invoke<string | null>('settings_recovered'),
	updateSettings: (settings: Settings) =>
		invoke<Settings>('update_settings', { settings }),
	hasPassword: (server: string, username: string) =>
		invoke<boolean>('has_password', { server, username }),
	keptUsernames: (server: string) =>
		invoke<string[]>('kept_usernames', { server }),
	clearPassword: (server: string, username: string) =>
		invoke<void>('clear_password', { server, username }),
	openSettingsFile: () => invoke<void>('open_settings_file'),
	openDataDir: () => invoke<void>('open_data_dir'),
	openMapsDir: () => invoke<void>('open_maps_dir'),
	openGamesDir: () => invoke<void>('open_games_dir'),
	openReplaysDir: () => invoke<void>('open_replays_dir'),
	runGameOutsideSandbox: (label: string) =>
		invoke<Settings>('run_game_outside_sandbox', { label }),
	openModSettingsDir: (id?: string) =>
		invoke<void>('open_mod_settings_dir', { id }),
	openWidgetsDir: (dir: string) => invoke<void>('open_widgets_dir', { dir }),
	playerFiles: () => invoke<PlayerFilesView>('player_files'),
	importPlayerFiles: (from: string) =>
		invoke<number>('import_player_files', { from }),
	openUrl: (url: string) => invoke<void>('open_url', { url }),
	/** The newest commit of a branch on GitHub; the default branch for `null`. */
	newestCommit: (repo: string, branch: string | null) =>
		invoke<CommitView>('newest_commit', { repo, branch }),
	/**
	 * Allows these repositories' mods, sandboxed or not; the settings as
	 * written.
	 */
	trustMods: (asks: TrustAsk[], sandboxed: boolean) =>
		invoke<Settings>('trust_mods', { asks, sandboxed }),
	/** Allows these mods, by their keys, in one lobby only. */
	allowModsOnce: (room: number, keys: string[], sandboxed: boolean) =>
		invoke<void>('allow_mods_once', { room, keys, sandboxed }),
	/** Why this machine cannot sandbox a modded game; null where it can. */
	sandboxUnavailable: () => invoke<string | null>('sandbox_unavailable'),
	/** Every set of mods a modded game left settings for, with what changed. */
	modSettings: () => invoke<ModSetView[]>('mod_settings'),
	/** Folds a set's changes of these kinds into your own settings; the sets after. */
	foldInModSettings: (id: string, kinds: FoldKinds) =>
		invoke<ModSetView[]>('fold_in_mod_settings', { id, kinds }),
	/** Puts a set's settings back to what its last launch was given; the sets after. */
	discardModSettings: (id: string) =>
		invoke<ModSetView[]>('discard_mod_settings', { id }),
	openLogDir: () => invoke<void>('open_log_dir'),

	/** With `ready`, a ready follows once the server has answered with the seat. */
	takeSeat: (team: number, allyTeam: number, ready = false) =>
		invoke<void>('take_seat', { team, allyTeam, ready }),
	releaseSeat: () => invoke<void>('release_seat'),
	/** While a game runs, the session makes it a ready for the next one. */
	setReady: (ready: boolean) => invoke<void>('set_ready', { ready }),
	setSide: (side: number) => invoke<void>('set_side', { side }),
	requestPrivateHost: (server: string) =>
		invoke<string>('request_private_host', { server }),
	/** Takes an empty autohost on `server`, in `cluster` where one is named. */
	hostPublic: (server: string, cluster?: string) =>
		invoke<number>('host_public', { server, cluster }),
	/** The clusters on `server` with a room free to take, nearest first. */
	hostChoices: (server: string) =>
		invoke<HostChoice[]>('host_choices', { server }),

	tweakDecode: (blob: string, kind: Kind) =>
		invoke<TweakView>('tweak_decode', { blob, kind }),
	tweakFormat: (lua: string, kind: Kind) =>
		invoke<string>('tweak_format', { lua, kind }),
	/** `minify`: send it minified rather than as written; see `tweaks::prepare`. */
	tweakPrepare: (lua: string, slot: Slot, direct: boolean, minify: boolean) =>
		invoke<Prepared>('tweak_prepare', { lua, slot, direct, minify }),
	tweakSend: (lua: string, slot: Slot, direct: boolean, minify: boolean) =>
		invoke<Prepared>('tweak_send', { lua, slot, direct, minify }),
	tweakClear: (slot: Slot) => invoke<void>('tweak_clear', { slot }),
	tweakDiff: (kind: Kind, current: string, proposed: string) =>
		invoke<DiffView>('tweak_diff', { kind, current, proposed }),
	tweakCheck: (lua: string, kind: Kind) =>
		invoke<Check>('tweak_check', { lua, kind }),
	tweakDiffText: (kind: Kind, left: string, right: string) =>
		invoke<DiffView>('tweak_diff_text', { kind, left, right }),
	gameUnitNames: (game: string) =>
		invoke<string[]>('game_unit_names', { game }),
	engineDefTags: (version: string) =>
		invoke<DefTags>('engine_def_tags', { version }),
	/** Draft files: `walls.lua`, `arena.json`; see `draftFile`. */
	listDrafts: () => invoke<string[]>('list_drafts'),
	readDraft: (file: string) => invoke<string>('read_draft', { file }),
	/** Overwrites the file only on `replace`; otherwise refuses. */
	saveDraft: (file: string, text: string, replace: boolean) =>
		invoke<void>('save_draft', { file, text, replace }),
	deleteDraft: (file: string) => invoke<void>('delete_draft', { file }),
}

/** The twenty slots, in the order the game applies them. */
export const SLOTS: { slot: Slot; key: string; kind: Kind }[] = [
	...Array.from({ length: 10 }, (_, index) => ({
		slot: { kind: 'defs', index } as Slot,
		key: index === 0 ? 'tweakdefs' : `tweakdefs${index}`,
		kind: 'defs' as Kind,
	})),
	...Array.from({ length: 10 }, (_, index) => ({
		slot: { kind: 'units', index } as Slot,
		key: index === 0 ? 'tweakunits' : `tweakunits${index}`,
		kind: 'units' as Kind,
	})),
]

export function describeError(error: unknown): string {
	if (typeof error === 'object' && error !== null && 'message' in error) {
		return String((error as ApiError).message)
	}
	return String(error)
}

/** The `code` a failed command rejected with; null when it was not one of ours. */
export function errorCode(error: unknown): string | null {
	if (typeof error === 'object' && error !== null && 'code' in error) {
		return String((error as ApiError).code)
	}
	return null
}
