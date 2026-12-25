import type { MutatorView } from '../ipc/bindings/MutatorView'
import type { StandingView } from '../ipc/bindings/StandingView'
import { type Offer, sameMutator, sourceWords } from './mutators'
import { move } from './reorder'

/**
 * A mod in a list of what a room should load -- the room's own list, or one
 * sent and not yet loaded: how the host is asked for it, and what to show.
 *
 * The host takes the whole list in one command (`!mutator set a, b, c`).
 */
export type Pick = {
	/**
	 * What `!mutator set` names it by: a name the host offers, or a GitHub
	 * repository -- `owner/repo` for the newest commit of the branch it
	 * follows, `owner/repo@<branch or commit>` for a particular one.
	 */
	ref: string
	/** What a person reads: the archive's own name once built, else the repository's. */
	label: string
	/** `owner/repo`, for one from GitHub. */
	repo: string | null
	/** `github:owner/repo@<commit>` for one the room has pinned. */
	source: string | null
	date: string | null
	/**
	 * When it is moved to the newest commit: that commit's date, as
	 * GitHub gave it when asked.
	 */
	newest?: string | null
	/** What it says it does, once a copy is here to read. */
	description?: string | null
	/** What the runtime remembers it by, for one loaded by the room. */
	key?: string
	/** Where it stands with you, for one loaded by the room. */
	standing?: StandingView
	/** The programs and archives its build left out, for one loaded by the room. */
	leftOut?: readonly string[]
}

/**
 * What a loaded mod's row says under its name about the files its build left
 * out, with all of them in its tooltip; nothing for one that left none.
 */
export function leftOutNote(pick: Pick): { text: string; tip: string } | null {
	const files = pick.leftOut ?? []
	if (files.length === 0) return null
	const named =
		files.length <= 3
			? files.join(', ')
			: `${files.slice(0, 2).join(', ')} and ${files.length - 2} more`
	return {
		text: `left out ${named}`,
		tip: [
			'Programs and archives, whatever their names say: the game never loads them, so modlobby leaves them out',
			...files,
		].join('\n'),
	}
}

/**
 * What a loaded mod's row says under its name about where it stands: why it
 * asks, or that it runs outside the sandbox; nothing for one that simply
 * runs.
 */
export function standingNote(pick: Pick): string | null {
	const standing = pick.standing
	if (!standing) return null
	if (standing.kind === 'asks') return standing.text
	if (standing.kind === 'trusted' && !standing.sandboxed)
		return 'runs outside the sandbox, with the same access as modlobby'
	return null
}

/** What a room loads at most; the host refuses more (`MAX_MUTATORS`). */
export const MOST = 10

/** How many sets are kept, newest first. */
const KEPT = 12

const REPO = '[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+'
const REF = '[A-Za-z0-9_./-]+'
const REPO_REF = new RegExp(`^(${REPO})(?:@(${REF}))?$`)
const GITHUB_URL = new RegExp(
	`^(?:https?://)?(?:www\\.)?github\\.com/([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+?)(?:\\.git)?(?:/tree/(${REF})|/commit/([0-9a-f]{7,40}))?/*$`,
)
/** A commit as people write one: git's short form and up, as GitHub resolves it. */
const COMMIT = /^[0-9a-f]{7,40}$/

/**
 * `owner/repo` and the branch, tag or commit asked for, out of what somebody
 * pasted: a page on GitHub -- the repository's, `/tree/<branch or commit>`
 * or `/commit/<commit>` -- or `owner/repo[@ref]` as the host takes it.
 */
export function parseGithub(
	text: string,
): { repo: string; ref: string | null } | null {
	const found = GITHUB_URL.exec(text.trim()) ?? REPO_REF.exec(text.trim())
	const [, repo, ...refs] = found ?? []
	const ref = refs.find(Boolean)
	if (!repo || ref?.includes('..')) return null
	return { repo, ref: ref ?? null }
}

/** `owner/repo@<commit>` out of `github:owner/repo@<commit>`. */
function pinRef(source: string | null): string | null {
	return source?.startsWith('github:') ? source.slice('github:'.length) : null
}

function repoOfSource(source: string | null): string | null {
	return pinRef(source)?.split('@')[0] ?? null
}

const key = (name: string) => name.split(/\s+/).join(' ').toLowerCase()

/** The room's loaded mods as picks, each by the name its host knows it by. */
export function picksOf(
	loaded: readonly MutatorView[],
	offered: readonly Offer[],
): Pick[] {
	return loaded.map((mutator) => ({
		ref:
			offered.find((offer) => sameMutator(mutator, offer))?.name ??
			pinRef(mutator.source) ??
			mutator.name,
		label: mutator.title,
		repo: repoOfSource(mutator.source),
		source: mutator.source,
		date: mutator.date,
		description: mutator.description,
		key: mutator.key,
		standing: mutator.standing,
		leftOut: mutator.leftOut,
	}))
}

/** Whether a pick is this offer: by repository for one from GitHub, else by name. */
function isOffer(pick: Pick, offer: Offer): boolean {
	const repo = repoOfSource(offer.source)
	return repo ? pick.repo === repo : key(pick.ref) === key(offer.name)
}

/** The offer, if any, that a pick or a repository stands for. */
export function offerOf(
	picks: readonly Pick[],
	offer: Offer,
): Pick | undefined {
	return picks.find((pick) => isOffer(pick, offer))
}

/**
 * The list with what somebody typed or pasted at the end: a name the host
 * offers, else a GitHub repository. Or why it will not go in.
 */
export function addPick(
	picks: readonly Pick[],
	text: string,
	offered: readonly Offer[],
): { picks: Pick[] } | { problem: string } {
	const offer = offered.find((entry) => key(entry.name) === key(text))
	const github = offer ? null : parseGithub(text)
	if (!offer && !github)
		return {
			problem:
				'Not a GitHub repository (owner/repo or a link to it), nor a mod used recently on this host',
		}
	const pick: Pick = offer
		? {
				ref: offer.name,
				label: offer.name,
				repo: repoOfSource(offer.source),
				source: offer.source,
				date: offer.date,
			}
		: {
				ref: github!.ref ? `${github!.repo}@${github!.ref}` : github!.repo,
				label: github!.repo.split('/')[1] ?? github!.repo,
				repo: github!.repo,
				source: null,
				date: null,
			}
	const twice = picks.find(
		(held) =>
			key(held.ref) === key(pick.ref) || (pick.repo && held.repo === pick.repo),
	)
	if (twice) return { problem: `${twice.label} is already in the list` }
	if (picks.length >= MOST)
		return { problem: `A lobby loads at most ${MOST} mods` }
	return { picks: [...picks, pick] }
}

export function removePick(picks: readonly Pick[], index: number): Pick[] {
	return picks.filter((_, at) => at !== index)
}

export function movePick(
	picks: readonly Pick[],
	from: number,
	to: number,
): Pick[] {
	return move(picks, from, to)
}

/**
 * The same mod at the newest commit of the branch it follows, which the host
 * resolves when the list goes. Only one from GitHub can move.
 */
export function updatePick(pick: Pick): Pick {
	return pick.repo ? { ...pick, ref: pick.repo } : pick
}

/** The commit a pick is pinned to, or `null`. */
export function commitOf(pick: Pick): string | null {
	return pinRef(pick.source)?.split('@')[1] ?? null
}

/**
 * A pick once GitHub has said what the newest commit of its repository is:
 * moved there when that is another commit than the one it stands at -- the
 * room's, or its own pin for one the room has not loaded -- else as it is,
 * since an update that changes nothing is not worth a vote; and whether it
 * was already there.
 */
export function updatedTo(
	pick: Pick,
	newest: { sha: string; date: string | null },
	room: readonly Pick[],
): { pick: Pick; already: boolean } {
	if (!pick.repo) return { pick, already: false }
	const held = room.find((entry) => entry.repo === pick.repo) ?? pick
	if (commitOf(held) === newest.sha) return { pick: held, already: true }
	return { pick: { ...updatePick(pick), newest: newest.date }, already: false }
}

/**
 * A pick with its source replaced by what somebody typed: another branch or
 * commit of the same repository keeps what the room knows of it, another
 * repository is another mod. `null` for text that names no repository.
 */
export function editPick(pick: Pick, text: string): Pick | null {
	const github = parseGithub(text)
	if (!github) return null
	const same = github.repo === pick.repo
	return {
		ref: github.ref ? `${github.repo}@${github.ref}` : github.repo,
		label: same ? pick.label : (github.repo.split('/')[1] ?? github.repo),
		repo: github.repo,
		source: same ? pick.source : null,
		date: same ? pick.date : null,
		description: same ? pick.description : null,
		key: same ? pick.key : undefined,
		standing: same ? pick.standing : undefined,
		leftOut: same ? pick.leftOut : undefined,
	}
}

/**
 * A link out to GitHub: what it reads as, where it goes, its tooltip, and
 * the date of the commit it leads to where that is known.
 */
export type SourceLink = {
	text: string
	url: string
	tip: string
	date?: string | null
}

const GITHUB = 'https://github.com'

/**
 * Where a GitHub pick stands and where it is being moved, as links: the
 * repository; the commit the room loads -- the files a vote is about -- as
 * its short hash; and, while it is being moved, the commits it goes to.
 */
export function sourceLinks(
	pick: Pick,
): { at: SourceLink; pin: SourceLink | null; to: SourceLink | null } | null {
	const repo = pick.repo
	if (!repo) return null
	const at: SourceLink = { text: repo, url: `${GITHUB}/${repo}`, tip: repo }
	const commit = commitOf(pick)
	const pin: SourceLink | null = commit
		? {
				text: commit.slice(0, 7),
				url: `${GITHUB}/${repo}/tree/${commit}`,
				tip: `${sourceWords(pick.source!)}: the files the lobby loads\ncommit ${commit}`,
			}
		: null
	const asked = parseGithub(pick.ref)
	if (pick.ref === pinRef(pick.source) || !asked) return { at, pin, to: null }
	const to: SourceLink =
		asked.ref === null
			? {
					text: 'newest',
					url: `${GITHUB}/${repo}/commits`,
					tip: 'The newest commit of the branch it follows, taken when the host loads it',
					date: pick.newest ?? null,
				}
			: COMMIT.test(asked.ref)
				? {
						text: 'another commit',
						url: `${GITHUB}/${repo}/tree/${asked.ref}`,
						tip: `commit ${asked.ref}`,
					}
				: {
						text: `newest of ${asked.ref}`,
						url: `${GITHUB}/${repo}/commits/${asked.ref}`,
						tip: `The newest commit of ${asked.ref}, taken when the host loads it`,
					}
	return { at, pin, to }
}

/** How a pick sent to the host differs from the room: not at all, new, or moved to another commit. */
export type Change = 'same' | 'added' | 'moving'

export function changeOf(pick: Pick, room: readonly Pick[]): Change {
	if (room.some((held) => key(held.ref) === key(pick.ref))) return 'same'
	if (pick.repo && room.some((held) => held.repo === pick.repo)) return 'moving'
	return 'added'
}

/** Whether two lists ask the host for the same thing. */
export function sameList(a: readonly Pick[], b: readonly Pick[]): boolean {
	return a.length === b.length && a.every((pick, at) => pick.ref === b[at]?.ref)
}

/** The one command that makes the room load exactly this list. */
export function command(picks: readonly Pick[]): string {
	if (picks.length === 0) return '!mutator clear'
	return `!mutator set ${picks.map((pick) => pick.ref).join(', ')}`
}

/** A combination of mods a game was played with, and when it last was. */
export type ModSet = { at: string; mods: Pick[] }

/** Which mod a pick is, whatever commit: its repository, or its name. */
const identity = (mod: Pick) => mod.repo ?? mod.ref.toLowerCase()

/**
 * Which combination a set is: its mods in load order, since a later mod
 * overrides an earlier one and another order is another game. Another
 * commit of the same mods is the same combination, moved on.
 */
const combination = (mods: readonly Pick[]) => mods.map(identity).join('\n')

/** Whether no mod is in the list twice, as a room's list is between two changes. */
const distinct = (mods: readonly Pick[]) =>
	new Set(mods.map(identity)).size === mods.length

/**
 * The sets with the one a game has just started with at the front, each mod
 * pinned to the commit it was played at, so the set means the same later.
 * The same combination played before moves up, at the commits played now.
 * Only a whole list whose every mod is here counts.
 */
export function remember(
	sets: readonly ModSet[],
	loaded: readonly MutatorView[],
	at: string,
): ModSet[] {
	if (loaded.length === 0 || loaded.some((mutator) => !mutator.here))
		return [...sets]
	const mods = loaded.map((mutator) => ({
		ref: pinRef(mutator.source) ?? mutator.name,
		label: mutator.title,
		repo: repoOfSource(mutator.source),
		source: mutator.source,
		date: mutator.date,
	}))
	if (!distinct(mods)) return [...sets]
	return [
		{ at, mods },
		...sets.filter((set) => combination(set.mods) !== combination(mods)),
	].slice(0, KEPT)
}

/**
 * A remembered set as a draft for this room: whatever the room already has,
 * or its host offers, under the name the host knows it by.
 */
export function adopt(
	mods: readonly Pick[],
	room: readonly Pick[],
	offered: readonly Offer[],
): Pick[] {
	return mods.map((mod) => {
		const held = room.find((pick) => pick.source && pick.source === mod.source)
		if (held) return held
		const offer = offered.find(
			(entry) => entry.source && entry.source === mod.source,
		)
		return offer ? { ...mod, ref: offer.name } : mod
	})
}

/** The sets kept in the browser's storage, or none when there are none to trust. */
export function readSets(storage: Storage | null): ModSet[] {
	try {
		const parsed: unknown = JSON.parse(storage?.getItem(SETS_KEY) ?? '[]')
		if (!Array.isArray(parsed)) return []
		return tidy(parsed.filter(isSet))
	} catch {
		return []
	}
}

export function writeSets(storage: Storage | null, sets: readonly ModSet[]) {
	try {
		storage?.setItem(SETS_KEY, JSON.stringify(sets))
	} catch {
		// Storage that is full or off loses the history, nothing more.
	}
}

export const SETS_KEY = 'modlobby.modSets'

/**
 * Stored sets as [`remember`] would have kept them: once per combination,
 * the newest, and none that is a list caught between two changes or saved
 * before its mods were here -- named after their repository, not
 * themselves.
 */
function tidy(sets: readonly ModSet[]): ModSet[] {
	const kept: ModSet[] = []
	for (const set of sets) {
		const whole =
			distinct(set.mods) &&
			set.mods.every((mod) => mod.label !== (mod.repo ?? null))
		const seen = kept.some(
			(held) => combination(held.mods) === combination(set.mods),
		)
		if (whole && !seen) kept.push(set)
	}
	return kept
}

function isSet(value: unknown): value is ModSet {
	if (typeof value !== 'object' || value === null) return false
	const { at, mods } = value as { at?: unknown; mods?: unknown }
	return (
		typeof at === 'string' &&
		Array.isArray(mods) &&
		mods.length > 0 &&
		mods.every(
			(mod: unknown) =>
				typeof mod === 'object' &&
				mod !== null &&
				typeof (mod as Pick).ref === 'string' &&
				typeof (mod as Pick).label === 'string',
		)
	)
}
