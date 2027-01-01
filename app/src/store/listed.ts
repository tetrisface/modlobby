import { createSignal } from 'solid-js'
import type { ListedScore } from '../ipc/bindings/ListedScore'
import type { Score } from '../ipc/bindings/Score'
import { api } from '../ipc/client'
import { battleKey } from '../lib/battles'
import { lobby } from './lobby'
import { settings } from './settings'

/**
 * What each room in the battle list last scored, by battle list key.
 *
 * Read off the pve.bar live games list, which holds whatever someone in a
 * room last asked the service about; see `lib/listed` for what that means
 * for how fresh a number is. A store, like `store/running`, so a remounted
 * list shows its numbers at once instead of a blank column for a poll.
 */
const [listed, setListed] = createSignal<Record<string, ListedScore>>({})

export { listed }

/** What the service told this lobby about a room it was in. */
export type Answer = {
	server: string
	id: number
	/** With the map, what tells this room from another under a reused id. */
	founder: string
	/** The map it was scored on. */
	map: string
	score: Score
	/** The room's setup as it was asked about, in `PveScore`'s words. */
	setup: string | undefined
	/** Who was in the room then: whose records the score carries. */
	present: string[]
	/** When it was answered, as an ISO timestamp. */
	at: string
}

/**
 * The last answer for each room, by battle list key. The room shows it again
 * on a rejoin, and the battle list until the service lists a newer one, whose
 * own list is up to a minute behind.
 */
const answers = new Map<string, Answer>()

/** Keeps a room's answer, and lists it at once. */
export function remember(answer: Answer): void {
	answers.set(battleKey(answer.server, answer.id), answer)
	setListed(withOurs(listed()))
}

/** The last answer for a room, while it is still on the map it was for. */
export function remembered(server: string, id: number): Answer | undefined {
	const answer = answers.get(battleKey(server, id))
	const battle = lobby.servers[server]?.battles[id]
	return answer?.founder === battle?.founder && answer?.map === battle?.mapName
		? answer
		: undefined
}

/** An answer the way the service lists one; `null` for one that placed nothing. */
function asListed({ score, at }: Answer): ListedScore | null {
	if (score.challenge === null) return null
	return {
		challenge: score.challenge,
		fullChallenge: score.full?.challenge ?? null,
		players: score.seated,
		sizes: Object.fromEntries(
			score.sizes.map((size) => [size.players, size.challenge]),
		),
		scoredAt: at,
	}
}

/** The service's list, with our own answer wherever it is the newer word. */
function withOurs(
	list: Record<string, ListedScore>,
): Record<string, ListedScore> {
	const merged = { ...list }
	for (const [key, { server, id }] of answers) {
		const answer = remembered(server, id)
		const ours = answer && asListed(answer)
		if (!ours) continue
		const theirs = list[key]
		if (!theirs || Date.parse(theirs.scoredAt) <= Date.parse(ours.scoredAt))
			merged[key] = ours
	}
	return merged
}

/**
 * How often the list is asked while something shows it. A room's score
 * moves only when someone in it changes the setup, and the service's edge
 * holds the list for seconds anyway: a minute is plenty, and cheap.
 */
export const POLL_EVERY = 60_000

let listeners = 0
let timer: ReturnType<typeof setInterval> | undefined
let asking = false

/**
 * The panel's own switch. On until the settings have arrived, as there;
 * Rust checks it again before anything leaves.
 */
function enabled(): boolean {
	return settings()?.play.pveStats ?? true
}

async function poll() {
	// Read here rather than at `watchListedScores`, so flipping the setting
	// takes effect on the next poll without reopening the page.
	if (!enabled()) {
		answers.clear()
		setListed({})
		return
	}
	// Nobody is looking at a hidden window; coming back asks at once.
	if (document.visibilityState === 'hidden' || asking) return
	asking = true
	try {
		setListed(withOurs(await api.pveListedScores()))
	} catch {
		// The numbers already shown stay: older is better than none, and
		// the tooltip says how old.
	} finally {
		asking = false
	}
}

function onVisibility() {
	if (document.visibilityState === 'visible') void poll()
}

/**
 * Starts asking what rooms scored, for as long as the returned function has
 * not been called: what a page that shows them does on mount.
 */
export function watchListedScores(): () => void {
	listeners += 1
	if (listeners === 1) {
		void poll()
		timer = setInterval(() => void poll(), POLL_EVERY)
		document.addEventListener('visibilitychange', onVisibility)
	}
	return () => {
		listeners -= 1
		if (listeners > 0) return
		clearInterval(timer)
		document.removeEventListener('visibilitychange', onVisibility)
	}
}
