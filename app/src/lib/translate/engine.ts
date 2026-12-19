import { Channel } from '@tauri-apps/api/core'
import type { TranslationProgress } from '../../ipc/bindings/TranslationProgress'
import { api } from '../../ipc/client'
import type { Reply, Request } from './worker'

/** What chat lines are translated with: the worker below, or a test's own. */
export type Translator = {
	/**
	 * Readies `from` into `to`, fetching it first when it is not here yet;
	 * `progress` hears the bytes still to fetch.
	 */
	prepare(
		from: string,
		to: string,
		progress: (got: number, total: number) => void,
	): Promise<void>
	translate(from: string, to: string, text: string): Promise<string>
}

/**
 * How long the engine stays up after its last line. It holds about 450 MB
 * while up, and a conversation's pauses are shorter than this.
 */
const IDLE_MS = 5 * 60_000

type Ask = Request extends infer R
	? R extends unknown
		? Omit<R, 'id'>
		: never
	: never

/**
 * The engine in a worker, started at the first line and ended when nobody
 * has asked for {@link IDLE_MS}. Asked one request at a time.
 */
export function workerTranslator(): Translator {
	let worker: Worker | undefined
	let loaded = new Set<string>()
	let idle: ReturnType<typeof setTimeout> | undefined
	let next = 0
	const pending = new Map<
		number,
		{ resolve: (text: string) => void; reject: (error: Error) => void }
	>()

	function stop() {
		worker?.terminate()
		worker = undefined
		loaded = new Set()
		for (const waiting of pending.values())
			waiting.reject(new Error('the translation engine stopped'))
		pending.clear()
	}

	function answer(reply: Reply) {
		const waiting = pending.get(reply.id)
		pending.delete(reply.id)
		if ('error' in reply) waiting?.reject(new Error(reply.error))
		else waiting?.resolve(reply.text)
		if (pending.size === 0) idle = setTimeout(stop, IDLE_MS)
	}

	function ask(request: Ask, transfer: Transferable[] = []): Promise<string> {
		clearTimeout(idle)
		worker ??= spawn()
		const id = next++
		const answered = new Promise<string>((resolve, reject) =>
			pending.set(id, { resolve, reject }),
		)
		worker.postMessage({ ...request, id }, transfer)
		return answered
	}

	function spawn(): Worker {
		const started = new Worker(new URL('./worker.ts', import.meta.url), {
			type: 'module',
		})
		started.onmessage = (event: MessageEvent<Reply>) => answer(event.data)
		started.onerror = stop
		return started
	}

	return {
		async prepare(from, to, progress) {
			const pair = `${from} ${to}`
			if (loaded.has(pair)) return
			const channel = new Channel<TranslationProgress>()
			channel.onmessage = ({ got, total }) => progress(got, total)
			const pack = await api.translationPack(from, to, channel)
			const engine = worker ? null : await api.translationFile(pack.engine)
			const files: Record<string, { name: string; bytes: ArrayBuffer }> = {}
			for (const [kind, file] of Object.entries(pack.files))
				files[kind] = {
					name: file.name,
					bytes: await api.translationFile(file.id),
				}
			const transfer = [
				...(engine ? [engine] : []),
				...Object.values(files).map((file) => file.bytes),
			]
			await ask({ kind: 'load', from, to, engine, files }, transfer)
			loaded.add(pair)
		},
		translate: (from, to, text) => ask({ kind: 'translate', from, to, text }),
	}
}
