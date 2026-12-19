import { createSignal } from 'solid-js'
import { createStore } from 'solid-js/store'
import type { ChatLine } from '../ipc/bindings/ChatLine'
import { api, describeError } from '../ipc/client'
import { type Translator, workerTranslator } from '../lib/translate/engine'
import { pushNotice } from './chat'
import { applySettings, settings } from './settings'

/** Where one line's translation is. */
export type Translated =
	| { phase: 'waiting' }
	| { phase: 'fetching'; got: number; total: number }
	| { phase: 'done'; text: string }
	| { phase: 'failed'; reason: string }

/** By {@link lineKey}, for the run: a line is translated once. */
const [translations, setTranslations] = createStore<Record<string, Translated>>(
	{},
)
export { translations }

export const lineKey = (line: ChatLine) => `${line.room}\u0000${line.seq}`

let translator: Translator = workerTranslator()
/** Hands the lines to another translator; for tests. */
export function setTranslator(next: Translator): void {
	translator = next
}

/**
 * Lines still to translate, the newest on top: what was just said, or just
 * clicked, goes first, and a backlog in a language set to always translate
 * fills in from the bottom of the log up.
 */
const stack: { key: string; from: string; text: string }[] = []
let running = false

export function translateLine(line: ChatLine, from: string): void {
	const key = lineKey(line)
	const now = translations[key]
	if (now && now.phase !== 'failed') return
	setTranslations(key, { phase: 'waiting' })
	stack.push({ key, from, text: line.text })
	void drain()
}

async function drain() {
	if (running) return
	running = true
	while (stack.length > 0) {
		const job = stack.pop()!
		try {
			let fetched = false
			await translator.prepare(job.from, (got, total) => {
				if (total === 0) return
				fetched = true
				setTranslations(job.key, { phase: 'fetching', got, total })
			})
			if (fetched) void loadLanguages()
			setTranslations(job.key, { phase: 'waiting' })
			const text = await translator.translate(job.from, job.text)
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
 * The languages there is a model for, with the bytes each would fetch: null
 * until asked once.
 */
const [languages, setLanguages] = createSignal<Record<string, number> | null>(
	null,
)
let asked = false

async function loadLanguages() {
	try {
		const list = await api.translationLanguages()
		setLanguages(Object.fromEntries(list.map((one) => [one.code, one.size])))
	} catch (error) {
		pushNotice('warning', `translation: ${describeError(error)}`)
	}
}

export function modelSizes(): Record<string, number> | null {
	if (!asked) {
		asked = true
		void loadLanguages()
	}
	return languages()
}

/** Whether lines in `code` arrive translated. */
export const alwaysTranslated = (code: string) =>
	settings()?.chat.alwaysTranslate.includes(code) ?? false
/** Whether lines in `code` offer nothing. */
export const neverOffered = (code: string) =>
	settings()?.chat.neverTranslate.includes(code) ?? false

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
