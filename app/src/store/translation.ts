import { createSignal } from 'solid-js'
import { createStore } from 'solid-js/store'
import type { ChatLine } from '../ipc/bindings/ChatLine'
import { api, describeError } from '../ipc/client'
import { split } from '../lib/emoji/emoji'
import { languageName } from '../lib/translate/detect'
import { type Translator, workerTranslator } from '../lib/translate/engine'
import { pushNotice } from './chat'
import { applySettings, settings } from './settings'

/** Where one line's translation is. */
export type Translated =
	| { phase: 'waiting' }
	| { phase: 'fetching'; got: number; total: number }
	| { phase: 'done'; text: string }
	| { phase: 'failed'; reason: string }

/**
 * Whether chat is translated at all: off, no line is even read for its
 * language.
 */
export const translating = () => settings()?.chat.translate ?? false

/** The language lines are translated into: the registry's code. */
export const target = () => settings()?.chat.translateInto ?? 'en'

/** By {@link lineKey}, for the run: a line is translated once into each target. */
const [translations, setTranslations] = createStore<Record<string, Translated>>(
	{},
)
export { translations }

/**
 * The `<player> ` a host puts ahead of the game chat it relays to the room
 * (SPADS's `cbAhPlayerChat`).
 */
const RELAYED = /^<([^<>\s]+)> /

/**
 * What a line says, without a relayed player's name: a name is not
 * translated, and it is on show beside the line already.
 */
export const spoken = (text: string) => text.replace(RELAYED, '')

/** Who said a line: the player a host relays game chat for, else its sender. */
const speaker = (line: ChatLine) => RELAYED.exec(line.text)?.[1] ?? line.from

/**
 * The language each speaker, and each room, was last plainly heard in, for
 * the run: what a line too short to tell alone is read against.
 */
const bySpeaker = new Map<string, string>()
const byRoom = new Map<string, string>()

export const usualFor = (line: ChatLine) =>
	bySpeaker.get(speaker(line)) ?? byRoom.get(line.room) ?? null

/** `line` plainly showed `code`. */
export function heard(line: ChatLine, code: string): void {
	bySpeaker.set(speaker(line), code)
	byRoom.set(line.room, code)
}

/** A line's translation into the target: into another, it is another key. */
export const lineKey = (line: ChatLine) =>
	`${line.room}\u0000${line.seq}\u0000${target()}`

let translator: Translator = workerTranslator()
/** Hands the lines to another translator; for tests. */
export function setTranslator(next: Translator): void {
	translator = next
}

/** One model's step. */
type Hop = { from: string; to: string }

type Job = { key: string; hops: Hop[]; total: number; text: string }

/**
 * Lines still to translate, the newest on top: what was just said, or just
 * clicked, goes first, and a backlog in a language set to always translate
 * fills in from the bottom of the log up.
 */
const stack: Job[] = []
let running = false

export function translateLine(line: ChatLine, from: string): void {
	const way = route(from)
	const key = lineKey(line)
	const now = translations[key]
	if (!way || (now && now.phase !== 'failed')) return
	setTranslations(key, { phase: 'waiting' })
	stack.push({ key, hops: way.hops, total: way.size, text: spoken(line.text) })
	void drain()
}

async function drain() {
	if (running) return
	running = true
	while (stack.length > 0) {
		const job = stack.pop()!
		try {
			await prepare(job)
			setTranslations(job.key, { phase: 'waiting' })
			let text = job.text
			for (const hop of job.hops) text = await translateWords(hop, text)
			setTranslations(job.key, { phase: 'done', text })
		} catch (error) {
			setTranslations(job.key, {
				phase: 'failed',
				reason: describeError(error),
			})
		}
	}
	running = false
}

/**
 * One hop of a line, around its shortcodes: the engine takes `:pensive:` for
 * a word, and answers `:pensiv:`.
 */
async function translateWords({ from, to }: Hop, line: string) {
	let translated = ''
	for (const { text, name } of split(line)) {
		if (name || !/\p{L}/u.test(text)) {
			translated += text
			continue
		}
		const words = text.trim()
		const into = await translator.translate(from, to, words)
		// A function, as `$&` in a replacement string would mean something.
		translated += text.replace(words, () => into)
	}
	return translated
}

/** Readies a job's models in turn, its line showing one download across them. */
async function prepare(job: Job) {
	let before = 0
	for (const hop of job.hops) {
		let fetched = 0
		await translator.prepare(hop.from, hop.to, (got, total) => {
			if (total === 0) return
			fetched = total
			setTranslations(job.key, {
				phase: 'fetching',
				got: before + got,
				total: Math.max(job.total, before + total),
			})
		})
		before += fetched
	}
	if (before > 0) void loadModels()
}

/**
 * The bytes the engine and each model would fetch, models by `from to`:
 * null until asked once.
 */
const [models, setModels] = createSignal<{
	engine: number
	pairs: Record<string, number>
} | null>(null)
let asked = false

async function loadModels() {
	try {
		const { engine, pairs } = await api.translationModels()
		const sizes = pairs.map((one) => [`${one.from} ${one.to}`, one.size])
		setModels({ engine, pairs: Object.fromEntries(sizes) })
	} catch (error) {
		pushNotice('warning', `translation: ${describeError(error)}`)
	}
}

function known() {
	if (!asked) {
		asked = true
		void loadModels()
	}
	return models()
}

/**
 * How a line in `from` reaches the target, and the bytes that still takes:
 * straight where Mozilla has a model for the pair, else through English, as
 * Firefox does. Undefined where there is no way, the target's own language
 * among them.
 */
export function route(from: string): { hops: Hop[]; size: number } | undefined {
	const all = known()
	const to = target()
	if (!all || from === to) return undefined
	const size = (hop: Hop) => all.pairs[`${hop.from} ${hop.to}`]
	const ways: Hop[][] = [
		[{ from, to }],
		[
			{ from, to: 'en' },
			{ from: 'en', to },
		],
	]
	const hops = ways.find((way) => way.every((hop) => size(hop) !== undefined))
	if (!hops) return undefined
	return {
		hops,
		size: hops.reduce((sum, hop) => sum + (size(hop) ?? 0), all.engine),
	}
}

/** The languages at one end of the models, by name. */
function languages(end: 0 | 1): string[] {
	const all = known()
	if (!all) return []
	const codes = new Set(
		Object.keys(all.pairs).map((pair) => pair.split(' ')[end]!),
	)
	return [...codes].sort((a, b) =>
		languageName(a).localeCompare(languageName(b)),
	)
}
/** The languages chat can be translated from, by name. */
export const sources = () => languages(0)
/** The languages chat can be translated into, by name. */
export const targets = () => languages(1)

/** Whether lines in `code` arrive translated. */
export const alwaysTranslated = (code: string) =>
	settings()?.chat.alwaysTranslate.includes(code) ?? false
/** Whether lines in `code` offer a translation: chosen, if any are, and not refused. */
export function offered(code: string): boolean {
	const chat = settings()?.chat
	if (!chat || chat.neverTranslate.includes(code)) return false
	return chat.translateFrom.length === 0 || chat.translateFrom.includes(code)
}

/** Lines in `code` arrive translated, or go back to offering. */
export function setAlwaysTranslate(code: string, on: boolean) {
	return writeLists(code, on ? 'always' : 'offer')
}

/** Lines in `code` offer nothing from now on, and stop arriving translated. */
export function setNeverTranslate(code: string) {
	return writeLists(code, 'never')
}

async function writeLists(code: string, to: 'always' | 'never' | 'offer') {
	const current = settings()
	if (!current) return
	const without = (list: string[]) => list.filter((one) => one !== code)
	const { alwaysTranslate, neverTranslate } = current.chat
	try {
		applySettings(
			await api.updateSettings({
				...current,
				chat: {
					...current.chat,
					alwaysTranslate:
						to === 'always'
							? [...without(alwaysTranslate), code]
							: without(alwaysTranslate),
					neverTranslate:
						to === 'never'
							? [...without(neverTranslate), code]
							: without(neverTranslate),
				},
			}),
		)
	} catch (error) {
		pushNotice('warning', `translation: ${describeError(error)}`)
	}
}
