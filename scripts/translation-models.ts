#!/usr/bin/env bun
/**
 * Writes `crates/content/src/translation/models.json`: the Bergamot engine and
 * the newest desktop model of every language pair Mozilla translates, into
 * English and out of it, pinned by SHA-256. The app downloads only what this
 * file names and checks every byte against it, so a model changes with a
 * release of ours, never under one.
 *
 * Read from Firefox's model registry (Remote Settings), which is where
 * Firefox gets the same files. Run it from anywhere:
 * `bun scripts/translation-models.ts`.
 */
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'

const REGISTRY =
	'https://firefox.settings.services.mozilla.com/v1/buckets/main/collections'
/** A model Firefox ships on a desktop: one for every OS, or one kept off Android. */
const DESKTOP = new Set(['', "env.appinfo.OS != 'Android'"])

type Record = {
	name: string
	version: string
	fileType?: string
	sourceLanguage?: string
	targetLanguage?: string
	filter_expression: string
	decompressedHash: string
	decompressedSize: number
	attachment: { location: string; size: number; hash: string }
}

const records = async (collection: string): Promise<Record[]> => {
	const response = await fetch(`${REGISTRY}/${collection}/records`)
	if (!response.ok) throw new Error(`${collection}: ${response.status}`)
	return ((await response.json()) as { data: Record[] }).data
}

/** Major.minor as numbers, so "3.10" sorts after "3.9"; a beta sorts last. */
const rank = (version: string) =>
	version.split('.').map((part) => (/^\d+$/.test(part) ? Number(part) : -1))
const newer = (a: string, b: string) => {
	const [x, y] = [rank(a), rank(b)]
	for (let i = 0; i < Math.max(x.length, y.length); i++)
		if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0)
	return false
}

const file = (record: Record) => ({
	name: record.name,
	path: record.attachment.location,
	size: record.attachment.size,
	sha256: record.attachment.hash,
	bytes: record.decompressedSize,
	unpackedSha256: record.decompressedHash,
})

const wasm = (await records('translations-wasm-v2')).filter(
	(record) => record.name === 'bergamot-translator',
)
const engine = wasm.reduce((a, b) => (newer(b.version, a.version) ? b : a))

/** By the language translated from, then into. */
const byPair = new Map<string, Map<string, Record[]>>()
for (const record of await records('translations-models-v2')) {
	if (!DESKTOP.has(record.filter_expression)) continue
	const [from, to] = [record.sourceLanguage!, record.targetLanguage!]
	const into = byPair.get(from) ?? new Map<string, Record[]>()
	byPair.set(from, into)
	const held = into.get(to)
	if (!held || newer(record.version, held[0]!.version)) into.set(to, [record])
	else if (held[0]!.version === record.version) held.push(record)
}

const sorted = <T>(map: Map<string, T>) =>
	[...map].sort(([a], [b]) => a.localeCompare(b))
const models = Object.fromEntries(
	sorted(byPair).map(([from, into]) => [
		from,
		Object.fromEntries(
			sorted(into).map(([to, files]) => [
				to,
				Object.fromEntries(
					files
						.sort((a, b) => a.fileType!.localeCompare(b.fileType!))
						.map((record) => [record.fileType, file(record)]),
				),
			]),
		),
	]),
)

const out = join(
	import.meta.dir,
	'../crates/content/src/translation/models.json',
)
writeFileSync(
	out,
	`${JSON.stringify({ engine: { version: engine.version, ...file(engine) }, models }, null, '\t')}\n`,
)
const pairs = [...byPair.values()].reduce((sum, into) => sum + into.size, 0)
console.log(`${pairs} language pairs, engine ${engine.version}`)
