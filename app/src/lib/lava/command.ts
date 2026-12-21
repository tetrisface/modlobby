/**
 * The SPADS line that applies a lava split.
 *
 * `!fb (a,b,…)(c,d,…)` is SPADS's built-in alias for `!force *`: each bracket
 * is one team, numbered from 1, and the whole arrangement lands as one
 * command, which is what lavabalance's bot sends. A boss sends it; anyone
 * seated may put it to a vote with `!cv`, which BAR's SPADS config allows for
 * `force` while no game runs. SPADS refuses it while the room balances itself.
 *
 * A battle line is cut at 257 characters. Sixteen names fit in one unless
 * they average over fourteen characters; a split that does not fit is not
 * sent, rather than trickled out as a line per player past SPADS' flood limit.
 */

/** Teiserver's cut for a battle line (`saybattle_max_len`). */
export const BATTLE_LINE_LIMIT = 257

/**
 * Whether a name can sit in the command without changing what it says. Lobby
 * names never carry these, but the names come from the room, so that is
 * checked rather than trusted.
 */
export function commandSafe(name: string): boolean {
	return name.length > 0 && !/[\s(),+]/.test(name)
}

export type Line =
	| { kind: 'line'; line: string }
	| { kind: 'none'; reason: string }

/** The line for a split: `teams[0]` to ally team 0 (SPADS team 1), and so on. */
export function forceLine(teams: [string[], string[]], vote: boolean): Line {
	if (![...teams[0], ...teams[1]].every(commandSafe)) {
		return {
			kind: 'none',
			reason: 'A name here cannot be written into a SPADS command.',
		}
	}
	const line = `${vote ? '!cv fb' : '!fb'} (${teams[0].join(',')})(${teams[1].join(',')})`
	if (line.length > BATTLE_LINE_LIMIT) {
		return {
			kind: 'none',
			reason: 'These names are too long for one SPADS command.',
		}
	}
	return { kind: 'line', line }
}
