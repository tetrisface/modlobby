/**
 * A value as a string, with object keys in a fixed order: what two values are
 * compared by when only what they hold matters. Settings from Rust and a draft
 * cloned from them agree on key order, but a placeholder built here need not.
 */
export function fingerprint(value: unknown): string {
	return JSON.stringify(value, (_key, held: unknown) =>
		isFields(held)
			? Object.fromEntries(
					Object.entries(held).sort(([a], [b]) => a.localeCompare(b)),
				)
			: held,
	)
}

type Fields = { [key in string]: unknown }

function isFields(value: unknown): value is Fields {
	return value !== null && typeof value === 'object' && !Array.isArray(value)
}

/**
 * `mine` moved on top of `theirs`: what `mine` changed from `base` stays, and
 * everything else is `theirs`. Objects are merged field by field; a value or a
 * list is taken whole from whichever side changed it, `mine` where both did.
 */
export function rebase<T>(base: T, theirs: T, mine: T): T {
	if (!isFields(base) || !isFields(theirs) || !isFields(mine))
		return fingerprint(mine) === fingerprint(base) ? theirs : mine
	const keys = new Set([...Object.keys(theirs), ...Object.keys(mine)])
	const merged = [...keys]
		.map((key): [string, unknown] => [
			key,
			rebase(base[key], theirs[key], mine[key]),
		])
		.filter(([, value]) => value !== undefined)
	return Object.fromEntries(merged) as T
}
