import { createMemo, createRoot, createSignal } from 'solid-js'
import { api } from '../ipc/client'
import { sticky } from '../lib/sticky'
import type { Fork } from '../ipc/bindings/Fork'
import type { Install } from '../ipc/bindings/Install'
import type { InstalledWidget } from '../ipc/bindings/InstalledWidget'
import type { InstallLink } from '../ipc/bindings/InstallLink'
import type { LocalWidget } from '../ipc/bindings/LocalWidget'
import type { Usage } from '../ipc/bindings/Usage'
import type { WidgetState } from '../ipc/bindings/WidgetState'
import type { WidgetStatus } from '../ipc/bindings/WidgetStatus'
import type { WidgetUsage } from '../ipc/bindings/WidgetUsage'
import type { WindowStats } from '../ipc/bindings/WindowStats'

/**
 * What BAR players actually run, from pve.bar's weekly projection.
 *
 * Fetched once per run and held: the document is rebuilt weekly, so refetching
 * on every visit would spend a request to learn the same thing.
 *
 * `null` means it could not be read. Usage decorates a widget list rather than
 * carrying it, so the page renders without the numbers rather than refusing to
 * render — the same reasoning the Rust side uses in returning an option.
 */
const [usage, setUsage] = createSignal<Usage | null>(null)
const [loaded, setLoaded] = createSignal(false)

/**
 * What modlobby has installed, and what BAR's own config says.
 *
 * Refetched after every action rather than patched in place: the config is a
 * file the game also writes, so what this thinks it did and what is on disk can
 * disagree. Asking is cheap and always right.
 */
const [status, setStatus] = createSignal<WidgetStatus | null>(null)

export { usage, loaded, status }

/**
 * The status lists as maps, built once per refresh rather than scanned once
 * per question: a sort by status asks about every widget several times over.
 */
const lookup = createRoot(() =>
	createMemo(() => {
		const held = status()
		if (!held) return null
		const local = new Map<string, LocalWidget[]>()
		for (const file of held.local)
			local.set(file.name, [...(local.get(file.name) ?? []), file])
		return {
			installed: new Map(
				held.installed.map((entry) => [entry.key, entry] as const),
			),
			configured: new Map(
				held.configured.map((state) => [state.name, state] as const),
			),
			local,
		}
	}),
)

/**
 * Install records filed under a key the document no longer has, by the
 * version they belong to.
 *
 * Usage keys changed shape once: a widget installed from a document with one
 * row per name was filed under that row (`widget:gui_buildwatch`), and the
 * same file is now one publisher's version
 * (`github:Arginou57/BAR-widgets:BuildWatch`). Matched by the repository and
 * file its download named -- never by its bytes, which stop matching exactly
 * when an update exists. Rust files it under the new key on its next update.
 */
const adopted = createRoot(() =>
	createMemo(() => {
		const found = new Map<string, InstalledWidget>()
		const held = lookup()
		const document = usage()
		if (!held || !document) return found
		const forks = document.widgets.flatMap((widget) =>
			forksOf(widget).filter((fork) => fork.kind === 'lineage'),
		)
		const keys = new Set(forks.map((fork) => fork.key))
		for (const entry of held.installed.values()) {
			if (keys.has(entry.key)) continue
			const match = forks.find(
				(fork) =>
					!held.installed.has(fork.key) &&
					!found.has(fork.key) &&
					sameFile(entry, fork),
			)
			if (match) found.set(match.key, entry)
		}
		return found
	}),
)

/** One request, however many callers arrive together. */
let pending: Promise<Usage | null> | null = null

export async function loadWidgetUsage(): Promise<void> {
	if (loaded()) return
	try {
		pending ??= api.widgetUsage()
		const document = await pending
		setUsage(document)
		if (document) {
			setLoaded(true)
			return
		}
		// A document is latched; a failure is not. Rust holds its own failure for
		// as long as the service asked to be left alone, so opening the page again
		// costs a call into Rust and no request at all — and once the service is
		// back, the numbers turn up without the app being restarted.
		pending = null
	} catch {
		// Rust could not be reached at all; the next caller asks again.
		pending = null
	}
}

/** What is installed right now. Cheap, and the only honest source. */
export async function refreshInstalled(): Promise<void> {
	try {
		setStatus(await api.widgetInstalled())
	} catch {
		setStatus(null)
	}
}

/**
 * Enough to count the tab's updates, asked for once from the shell.
 *
 * The ledger is read first because it is local and cheap; the usage document
 * is a download, and nobody who has installed nothing needs it before they
 * open the page. A lobby left open past the weekly rebuild hears of it from
 * `watchWidgetUpdates`.
 */
export async function loadWidgetUpdates(): Promise<void> {
	await refreshInstalled()
	if ((status()?.installed.length ?? 0) === 0) return
	await loadWidgetUsage()
}

/** How often an open lobby asks whether the usage document moved on. */
export const RECHECK_EVERY_MS = 60 * 60 * 1000

/**
 * Asks whether the weekly rebuild has happened, for a lobby left open across it.
 *
 * Rust re-checks its copy once it is an hour old, through its disk cache and a
 * conditional request the server nearly always answers `304`, so this costs a
 * few bytes across the bridge. The document itself is fetched only when its
 * build time moved, and replaces the held one only then: a new object would
 * redraw an open page under its reader for nothing.
 *
 * Nobody with nothing installed has an update to be told about, so they are
 * not asked for anything.
 */
export async function recheckWidgetUsage(): Promise<void> {
	if ((status()?.installed.length ?? 0) === 0) return
	try {
		const built = await api.widgetUsageGeneratedAt()
		if (!built || built === usage()?.generated_at) return
		const document = await api.widgetUsage()
		if (!document) return
		pending = Promise.resolve(document)
		setUsage(document)
		setLoaded(true)
	} catch {
		// Rust could not be reached; the next hour asks again.
	}
}

/** Starts the hourly re-check, and hands back what stops it. */
export function watchWidgetUpdates(every = RECHECK_EVERY_MS): () => void {
	const timer = setInterval(() => void recheckWidgetUsage(), every)
	return () => clearInterval(timer)
}

/**
 * An update the player could take: an installed version whose published files
 * are no longer the ones on disk, and which can be downloaded.
 *
 * `id` names the version and the files it would install, so a newer update to
 * the same version counts again, while the one already seen does not.
 */
export interface AvailableUpdate {
	key: string
	name: string
	id: string
}

/**
 * Every update there is, across the whole document.
 *
 * Never applied on its own. An update is code the player runs inside BAR, and
 * the publisher of a version can change what it does between two Sundays, so
 * the player is told and decides; nothing downloads behind their back.
 */
export const availableUpdates = createRoot(() =>
	createMemo<AvailableUpdate[]>(() => {
		const document = usage()
		const held = lookup()
		if (!document || !held || held.installed.size === 0) return []
		const found: AvailableUpdate[] = []
		for (const widget of document.widgets) {
			for (const fork of forksOf(widget)) {
				if (fork.kind !== 'lineage' || !updatable(fork)) continue
				found.push({
					key: fork.key,
					name: widget.name,
					id: `${fork.key}@${fork.install.files.map((file) => file.content_hash).join(',')}`,
				})
			}
		}
		return found
	}),
)

/** Whether this version is installed, out of date, and downloadable. */
function updatable(fork: Fork): boolean {
	return (
		installedEntry(fork.key) !== null &&
		fork.install.url !== '' &&
		isOutdated(fork)
	)
}

/** Whether any version of this widget installed here has an update. */
export function hasUpdate(widget: WidgetUsage): boolean {
	return forksOf(widget).some(
		(fork) => fork.kind === 'lineage' && updatable(fork),
	)
}

/**
 * The updates the player has already been shown, kept between launches.
 *
 * In local storage like the page's other remembered state: losing it costs
 * one badge, never an update.
 */
const [seenUpdates, setSeenUpdates] = createRoot(() =>
	sticky<string[]>('widgets.updatesSeen', []),
)

/** How many updates turned up since the Widgets page last showed them. */
export function unseenUpdates(): number {
	const seen = new Set(seenUpdates())
	return availableUpdates().filter((update) => !seen.has(update.id)).length
}

/**
 * Remembers the updates the page is showing, which is what clears the count.
 *
 * Only once both the document and the ledger are here: marking before they
 * arrive would mark nothing, and forget what had been seen. The marks are the
 * current updates alone, so they stay as small as the list of updates.
 */
export function markUpdatesSeen(): void {
	if (!usage() || !status()) return
	const ids = availableUpdates().map((update) => update.id)
	const held = seenUpdates()
	if (ids.length === held.length && ids.every((id, at) => id === held[at]))
		return
	setSeenUpdates(ids)
}

/**
 * Who a download comes from, in words: the repository, the gist, the hub, or
 * a Discord post we host. The commit or revision is left out, since every
 * update of a repository changes it and none of them changes who publishes.
 */
export function sourceOf(url: string): string {
	let parsed: URL
	try {
		parsed = new URL(url)
	} catch {
		return url
	}
	const parts = parsed.pathname.split('/').filter(Boolean)
	if (parsed.hostname === 'raw.githubusercontent.com' && parts.length >= 2)
		return `github.com/${parts[0]}/${parts[1]}`.toLowerCase()
	// `/raw/<id>/…` as the pipeline writes it, `/<owner>/<id>/raw/…` as GitHub
	// does: the id is second either way.
	if (parsed.hostname === 'gist.githubusercontent.com' && parts[1])
		return `gist ${parts[1]}`
	if (parts[0] === 'distributions') return 'the BAR Widget Hub'
	if (parts[0] === 'widget_lua') return 'a Discord post (hosted by pve.bar)'
	return parsed.hostname
}

/**
 * When an update would come from somewhere else than the install did: the
 * two sources, so the player can be asked before anything is downloaded.
 *
 * A version is one publisher, so this is rare -- a Discord poster's own
 * repository taking over from their post -- and it is exactly the case worth
 * a second look.
 */
export function sourceChange(fork: Fork): { from: string; to: string } | null {
	const entry = installedEntry(fork.key)
	if (!entry || !fork.install.url) return null
	const from = sourceOf(entry.source)
	const to = sourceOf(fork.install.url)
	return from === to ? null : { from, to }
}

/**
 * The windows the pipeline publishes, narrowest first.
 *
 * Mirrors `WINDOWS` in the `widgets` crate. Declared rather than derived from
 * the document's key order, so the fallback below picks the widest window on
 * purpose instead of by whatever order a map happened to serialise in.
 */
export const WINDOW_ORDER = ['7d', '30d', '90d', '365d', 'all'] as const

export const DEFAULT_WINDOW = '30d'

/**
 * Player-versus-what, mirroring the battles list's own filter.
 *
 * `all` is always published and always complete. The split can be absent while
 * the pipeline is still re-reading history under new decoding rules — it
 * withholds a half-answered split rather than publishing one whose coverage
 * figure would be wrong.
 */
export const AUDIENCE_ORDER = ['all', 'pve', 'pvp'] as const
export type Audience = (typeof AUDIENCE_ORDER)[number]

export const DEFAULT_AUDIENCE: Audience = 'all'

/** The windows the document actually carries. */
export function windows(): string[] {
	return usage()?.windows ?? []
}

/** The audiences the document actually carries. */
export function audiences(): string[] {
	return usage()?.audiences ?? [DEFAULT_AUDIENCE]
}

/**
 * Widgets ranked for one audience and window, most used first.
 *
 * Both floors apply inside each window. A widget too few people run there is
 * absent, not zero. Between the listing and publishing floors it is present
 * with its numbers `withheld`, ranked after every counted widget -- by name, so
 * the order says nothing about how many. The same holds across the audience
 * split, which is why it cannot be derived here from a combined total.
 */
export function ranked(audience: string, window: string): WidgetUsage[] {
	const document = usage()
	if (!document) return []
	const withRank = document.widgets.flatMap((widget) => {
		const stats = statsFor(widget, audience, window)
		return stats ? [{ widget, rank: stats.rank }] : []
	})
	return withRank.sort((a, b) => a.rank - b.rank).map((entry) => entry.widget)
}

/**
 * A widget's or a fork's numbers in exactly this audience and window.
 *
 * No fallback to a wider window or the combined audience: absent here means
 * too few here, and another slice's numbers would answer a question nobody
 * asked -- an expanded row would show a version's year beside its name's week.
 * The page already falls back when the document lacks a whole window or the
 * audience split.
 */
export function statsFor(
	counted: Pick<WidgetUsage, 'windows'>,
	audience: string,
	window: string,
): WindowStats | undefined {
	return counted.windows[audience]?.[window]
}

/**
 * Whether a window holds enough of its days to be presented as that window.
 *
 * The pipeline backfills history a slice at a time, so a year window can
 * legitimately hold a fortnight. Saying so beats implying a year of evidence.
 */
export function isRepresentative(stats: WindowStats): boolean {
	return stats.coverage >= 0.5
}

/** Players who reported a widget but never had it enabled. */
export function disabledOnly(stats: WindowStats): number {
	return Math.max(0, stats.players - stats.players_active)
}

/**
 * How keeping a widget is counted.
 *
 * `still`: the player's latest replay in the window had it enabled — switching
 * it off for one game and back on still counts, switching it off for good does
 * not. `once`: enabled in any replay. "Still using" is the default because it
 * is the one that notices a widget people tried and dropped.
 */
export type UsingMode = 'still' | 'once'

export const DEFAULT_USING_MODE: UsingMode = 'still'

/** What the column is called in each mode. */
export const USING_LABEL: Record<UsingMode, string> = {
	still: 'Still using',
	once: 'Used once',
}

/** Players counted as using it, in the chosen mode. */
export function usingCount(stats: WindowStats, mode: UsingMode): number {
	return mode === 'still' ? stats.players_still_using : stats.players_active
}

/** The share of players counted as using it, in the chosen mode. */
export function usingShare(stats: WindowStats, mode: UsingMode): number {
	return mode === 'still' ? stats.still_using : stats.retention
}

/** Players not counted as using it: the "Off" column, in the chosen mode. */
export function notUsing(stats: WindowStats, mode: UsingMode): number {
	return Math.max(0, stats.players - usingCount(stats, mode))
}

/**
 * Free-text search over what a reader would recognise a widget by.
 *
 * Name, author and description — not the key or the hash, which are ours
 * rather than theirs. Matching is on every word given, in any order and any
 * field, so "ping errrr" finds Errrrrrr's Ping Wheel. A fork's author counts
 * too, so searching for a forker finds the row their version sits under.
 */
export function matches(widget: WidgetUsage, query: string): boolean {
	const terms = query.toLowerCase().split(/\s+/).filter(Boolean)
	if (terms.length === 0) return true
	const forkAuthors = forksOf(widget)
		.map((fork) => fork.author)
		.join(' ')
	const haystack =
		`${widget.name} ${widget.author} ${widget.description} ${forkAuthors}`.toLowerCase()
	return terms.every((term) => haystack.includes(term))
}

/**
 * Every version under a widget name, main first.
 *
 * A document from before forks existed has none listed; the row itself then
 * stands in as its only, main, version, so everything below works on either.
 */
export function forksOf(widget: WidgetUsage): [Fork, ...Fork[]] {
	const [first, ...rest] = widget.forks
	if (first) return [first, ...rest]
	return [
		{
			key: widget.main || widget.key,
			kind: 'lineage',
			main: true,
			id: widget.id,
			author: widget.author,
			description: widget.description,
			install: widget.install,
			image: widget.image,
			images: widget.images,
			first_published: widget.first_published,
			last_updated: widget.last_updated,
			windows: widget.windows,
		},
	]
}

/**
 * The versions a row opens to in this audience and window.
 *
 * "Other versions" has no source, picture or author, only its numbers; where
 * those are withheld or absent it would be a line of dashes, so it is left
 * out. A publisher's version is listed either way, since its source is public.
 */
export function listedForks(
	widget: WidgetUsage,
	audience: string,
	window: string,
): Fork[] {
	return forksOf(widget).filter((fork) => {
		if (fork.kind !== 'other') return true
		const stats = statsFor(fork, audience, window)
		return stats !== undefined && !stats.withheld
	})
}

/**
 * Every picture of a row or a fork, best first. A document from before
 * galleries has only `image`, which is then the one picture.
 */
export function picturesOf(
	entry: Pick<WidgetUsage, 'image' | 'images'>,
): readonly string[] {
	if (entry.images?.length) return entry.images
	return entry.image ? [entry.image] : []
}

/** The version the row speaks for. */
export function mainFork(widget: WidgetUsage): Fork {
	const forks = forksOf(widget)
	return forks.find((fork) => fork.main) ?? forks[0]
}

/** Whether the row says where its widget lives, rather than "no known source". */
export function hasSource(widget: WidgetUsage): boolean {
	return mainFork(widget).install.kind !== 'none'
}

/**
 * The version published before every other one, by the dates its sources give.
 *
 * A date, not a claim of authorship: which version copied which is not
 * something dates prove, and the most used version is often not the first.
 * Null with fewer than two dated versions, or a tie.
 */
export function firstPublished(widget: WidgetUsage): string | null {
	const dated = forksOf(widget)
		.filter((fork) => fork.kind === 'lineage')
		.map((fork) => ({ key: fork.key, at: Date.parse(fork.first_published) }))
		.filter((fork) => !Number.isNaN(fork.at))
		.sort((a, b) => a.at - b.at)
	const [first, second] = dated
	if (!first || !second || first.at === second.at) return null
	return first.key
}

/** What can be done about one widget: to the name, or to one version of it. */
export type Action = 'install' | 'update' | 'disable' | 'enable' | 'delete'

/** Modlobby's record of installing a version, by its lineage key. */
export function installedEntry(key: string): InstalledWidget | null {
	return lookup()?.installed.get(key) ?? adopted().get(key) ?? null
}

/**
 * The repository (or gist, or hub entry) and file a download names, without
 * the revision: every update moves the commit, none moves the file. `null`
 * for a copy pve.bar hosts, which is addressed by its bytes alone.
 */
export function fileOf(url: string): string | null {
	let parsed: URL
	try {
		parsed = new URL(url)
	} catch {
		return null
	}
	const parts = parsed.pathname.split('/').filter(Boolean)
	if (parsed.hostname === 'raw.githubusercontent.com' && parts.length >= 4)
		return (
			`github.com/${parts[0]}/${parts[1]}`.toLowerCase() +
			`/${parts.slice(3).join('/')}`
		)
	if (parsed.hostname === 'gist.githubusercontent.com') {
		// `/raw/<id>/<rev>/<file>` as the pipeline writes it, `/<owner>/<id>/raw/<rev>/<file>` as GitHub does.
		const file = parts[parts.length - 1]
		if (parts[1] && file) return `gist ${parts[1]}/${file}`
	}
	if (parts[0] === 'distributions' && parts[1]) return `hub ${parts[1]}`
	return null
}

/** Whether an install record is this version's file, at whatever revision. */
function sameFile(entry: InstalledWidget, fork: Fork): boolean {
	const installed = fileOf(entry.source)
	if (installed !== null) return installed === fileOf(fork.install.url)
	const hashes = new Set(entry.hashes)
	return fork.install.files.some((file) => hashes.has(file.content_hash))
}

/** What BAR's config says about a widget name, whoever installed it. */
export function configuredState(widget: WidgetUsage): WidgetState | null {
	return lookup()?.configured.get(widget.name) ?? null
}

/**
 * Whether BAR will load this widget.
 *
 * `order = 0` is how BAR records a widget the player switched off. The value
 * arrives as a bigint because it is an i64 on the Rust side, so it is compared
 * against `0n` rather than `0`.
 */
export function isEnabled(state: WidgetState): boolean {
	return state.order !== 0n
}

/**
 * Whether the published files differ from what was installed.
 *
 * Compared by content hash rather than by a version string: a widget posted to
 * Discord has no version, and the ones that do have a version routinely forget
 * to bump it.
 */
export function isOutdated(fork: Fork): boolean {
	const entry = installedEntry(fork.key)
	if (!entry) return false
	const published = fork.install.files.map((file) => file.content_hash)
	if (published.length === 0) return false
	return (
		published.length !== entry.hashes.length ||
		published.some((hash, at) => hash !== entry.hashes[at])
	)
}

/**
 * What can be done to one version: install it, update it, remove it.
 *
 * Per version, because each is one publisher's files. Delete is offered only
 * for what modlobby installed: removing files it does not own is not its
 * business.
 */
export function forkActions(fork: Fork): Action[] {
	const entry = installedEntry(fork.key)
	const actions: Action[] = []
	if (!entry && fork.install.url) actions.push('install')
	if (entry && isOutdated(fork)) actions.push('update')
	if (entry) actions.push('delete')
	return actions
}

/**
 * Switching the widget on or off: once per name, never per version.
 *
 * BAR's config has one entry per `GetInfo().name`, so every file with that
 * name shares one switch. Offering it on each version would be several
 * buttons for one switch — which is exactly the confusion two "Disable"
 * buttons on "Dont Stand in Fire" caused.
 */
export function familyToggle(widget: WidgetUsage): Action | null {
	const configured = configuredState(widget)
	if (configured && isEnabled(configured)) return 'disable'
	// A widget BAR has never loaded has no config entry and starts switched off,
	// so something just installed has to be offered Enable without one.
	if (configured || isInstalled(widget)) return 'enable'
	return null
}

/**
 * The actions on a collapsed row: its main version's, and the name's switch.
 *
 * In reading order: get it, update it, switch it, remove it.
 */
export function actionsFor(widget: WidgetUsage): Action[] {
	const version = forkActions(mainFork(widget))
	const toggle = familyToggle(widget)
	const order: Action[] = ['install', 'update', 'disable', 'enable', 'delete']
	const all = toggle ? [...version, toggle] : version
	return order.filter((action) => all.includes(action))
}

/** Hosts another page of a widget may point at; anything else is not shown. */
const LINK_HOSTS = new Set(['github.com', 'discord.com'])

/**
 * A version's other pages, beside its source link: its author's Discord
 * thread, a repository linked from its thread, a hub widget's repository.
 *
 * Only https links to GitHub and Discord, and never the source page again:
 * these are opened in the player's browser, and some come from text the
 * pipeline did not write (a hub manifest, a post).
 */
export function otherLinks(install: Install): InstallLink[] {
	const seen = new Set([install.page])
	return (install.links ?? []).filter((link) => {
		let parsed: URL
		try {
			parsed = new URL(link.url)
		} catch {
			return false
		}
		const fine =
			parsed.protocol === 'https:' &&
			LINK_HOSTS.has(parsed.hostname) &&
			parsed.pathname.replace(/\//g, '') !== '' &&
			!seen.has(link.url)
		if (fine) seen.add(link.url)
		return fine
	})
}

/** Why a version cannot be downloaded, when it cannot. */
export function unavailableBecause(install: Install): string | null {
	if (install.url && install.files.length > 0) return null
	if (install.reason) return install.reason
	return install.kind === 'none' ? 'no known source' : 'no download available'
}

/**
 * A widget file on disk that answers to this row's name.
 *
 * BAR's config knows widgets by name alone, so a player's homebrewed "Dont
 * Stand in Fire" and the published one are the same entry to it. The files are
 * not: each is hashed the way the game hashes it, so a file either *is* one of
 * the published versions — and then says which — or is the player's own.
 */
export interface LocalMatch {
	file: LocalWidget
	/** The version this file is byte for byte, or null for the player's own. */
	fork: Fork | null
}

/** Every file on disk declaring this widget's name, matched ones first. */
export function localFor(widget: WidgetUsage): LocalMatch[] {
	const forks = forksOf(widget)
	return (lookup()?.local.get(widget.name) ?? [])
		.map((file) => ({
			file,
			fork:
				forks.find((fork) =>
					fork.install.files.some(
						(published) =>
							published.content_hash === file.hash ||
							published.content_hash === file.hash_text,
					),
				) ?? null,
		}))
		.sort((a, b) => Number(b.fork !== null) - Number(a.fork !== null))
}

/** Files on disk that are this version, byte for byte. */
export function localForFork(widget: WidgetUsage, fork: Fork): LocalWidget[] {
	return localFor(widget)
		.filter((match) => match.fork?.key === fork.key)
		.map((match) => match.file)
}

/**
 * Files on disk under this name that match no published version.
 *
 * A private homebrew, an edited copy, or a version nobody publishes: each is
 * shown as its own "Your version" line under the row, since that is where a
 * player looks for what they have.
 */
export function yourVersions(widget: WidgetUsage): LocalWidget[] {
	return localFor(widget)
		.filter((match) => match.fork === null)
		.map((match) => match.file)
}

/**
 * Whether any version of this widget is on this machine, by file or by
 * modlobby's own record.
 *
 * Not by BAR's config: it keeps entries for widgets long since deleted, so a
 * name there says the game once saw it, not that it is here now.
 */
export function isInstalled(widget: WidgetUsage): boolean {
	return (
		forksOf(widget).some((fork) => installedEntry(fork.key) !== null) ||
		localFor(widget).length > 0
	)
}

/** Whose data directory this is, in words a player recognises. */
export function ownerOf(dir: string, writable: boolean): string {
	if (writable) return 'modlobby'
	// ponytail: path heuristic -- bar-lobby keeps its content in `assets`, so a
	// custom BAR_ASSETS_PATH reads as Chobby's. Have Rust tag each dir if that
	// ever misleads.
	return /[\\/]assets[\\/]?$/.test(dir) ? 'bar-lobby' : 'Chobby'
}

/** Where a file sits, in words a player recognises. */
export function locationOf(file: LocalWidget): string {
	return `${ownerOf(file.dir, file.writable)}'s folder`
}

/** What a header sorts by. */
export type SortKey =
	| 'rank'
	| 'name'
	| 'players'
	| 'using'
	| 'off'
	| 'replays'
	| 'sightings'
	| 'updated'
	| 'published'
	| 'window'
	| 'source'
	| 'status'

/** Which way a header starts when first clicked: most first for numbers, A to Z for text. */
export const SORT_STARTS_DESCENDING: Record<SortKey, boolean> = {
	rank: false,
	name: false,
	players: true,
	using: true,
	off: true,
	replays: true,
	sightings: true,
	updated: true,
	published: true,
	window: true,
	source: false,
	status: true,
}

/**
 * Where a widget stands on this machine, as a number to sort by.
 *
 * Installed and on, then installed and off, then installable, then the rest --
 * the order a player managing their widgets reads down.
 */
function standing(widget: WidgetUsage): number {
	const configured = configuredState(widget)
	if (isInstalled(widget)) {
		return configured && !isEnabled(configured) ? 2 : 3
	}
	return mainFork(widget).install.url ? 1 : 0
}

/** A published date as a number to sort by; unknown sorts below every date. */
function moment(iso: string): number {
	const at = Date.parse(iso)
	return Number.isNaN(at) ? -1 : at
}

/**
 * Widgets in the order a header asks for, counted the way the page counts.
 *
 * Ties fall back to rank, so a column of equal values still reads as the
 * popularity list it came from rather than in document order.
 */
export function sortWidgets(
	widgets: WidgetUsage[],
	key: SortKey,
	descending: boolean,
	audience: string,
	window: string,
	mode: UsingMode = DEFAULT_USING_MODE,
): WidgetUsage[] {
	const stats = (widget: WidgetUsage) => statsFor(widget, audience, window)
	const value = (widget: WidgetUsage): number | string => {
		const found = stats(widget)
		switch (key) {
			case 'rank':
				return found?.rank ?? Number.MAX_SAFE_INTEGER
			case 'name':
				return widget.name.toLowerCase()
			case 'players':
				return found?.players ?? -1
			case 'using':
				return found ? usingShare(found, mode) : -1
			case 'off':
				return found ? notUsing(found, mode) : -1
			case 'replays':
				return found?.replays ?? -1
			case 'sightings':
				return found?.sightings ?? -1
			case 'updated':
				return moment(widget.last_updated)
			case 'published':
				return moment(widget.first_published)
			case 'window':
				return found?.coverage ?? -1
			case 'source':
				return mainFork(widget).install.kind
			case 'status':
				return standing(widget)
		}
	}
	// Each key once per widget rather than once per comparison: the status
	// key alone is three lookups.
	const keyed = widgets.map((widget) => ({
		widget,
		value: value(widget),
		rank: stats(widget)?.rank ?? Number.MAX_SAFE_INTEGER,
	}))
	keyed.sort((a, b) => {
		const order =
			typeof a.value === 'string' && typeof b.value === 'string'
				? a.value.localeCompare(b.value)
				: (a.value as number) - (b.value as number)
		if (order !== 0) return descending ? -order : order
		return a.rank - b.rank
	})
	return keyed.map((entry) => entry.widget)
}
