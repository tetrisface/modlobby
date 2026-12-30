/**
 * Milestones of one room join, to read beside the runtime's `join:` lines.
 *
 * A join is a handshake through the server and the host bot, then a burst
 * of room state, then a render; which of the three is slow can only be told
 * from a live join, so each step logs its time since the click.
 */

let askedAt: number | null = null
const logged = new Set<string>()

/** The moment the room was asked for. */
export function markJoinAsked(): void {
	askedAt = performance.now()
	logged.clear()
}

/** Logs `label` once per join, with the time since asking. */
export function joinMilestone(label: string): void {
	if (askedAt === null || logged.has(label)) return
	logged.add(label)
	console.info(
		`join: ${label} at ${Math.round(performance.now() - askedAt)} ms`,
	)
}

/**
 * The room whose seat was settled on arrival, by its place (see
 * `RoomModel.place`). Held here rather than in the seat bar, which is drawn
 * afresh on every return from the battle list and after a reconnect, while
 * the room and what was decided in it stay.
 */
const arrivals = new Map<string, number>()

/**
 * The room an update's restart took us out of, which Rust rejoins asking for
 * what we were in it (`store/resume`): the seat we take on arrival by the
 * settings is not for that arrival.
 */
let rusts: { server: string; id: number } | null = null

export function leaveArrivalToRust(room: typeof rusts): void {
	rusts = room
}

/** Claims the arrival in room `id` at `place`: true once, until we leave it. */
export function claimArrival(place: string, id: number): boolean {
	if (arrivals.get(place) === id) return false
	arrivals.set(place, id)
	if (rusts?.server !== place || rusts.id !== id) return true
	rusts = null
	return false
}

/** We left the room at `place`, so coming back is arriving again. */
export function leftRoom(place: string): void {
	arrivals.delete(place)
}
