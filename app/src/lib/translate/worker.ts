/**
 * Runs Mozilla's Bergamot engine, the one Firefox translates pages with, off
 * the page's thread. One request at a time: `engine.ts` sends the next only
 * once this one has answered.
 *
 * Outside Firefox the engine multiplies through its own WebAssembly fallback
 * rather than Firefox's built-in one. Measured 2026-12-19 on zh-Hans→en: 10
 * to 30 ms a chat line once warm, half a second for the first, and about
 * 450 MB of engine memory while a model is loaded -- which is why
 * `engine.ts` ends this worker when nobody has asked for a while.
 */
import {
	type Bergamot,
	type TranslationModel,
	loadBergamot,
} from './vendor/bergamot-translator.js'

export type Request =
	| {
			id: number
			kind: 'load'
			from: string
			to: string
			/** The engine itself, sent with the first load only. */
			engine: ArrayBuffer | null
			files: Record<string, { name: string; bytes: ArrayBuffer }>
	  }
	| { id: number; kind: 'translate'; from: string; to: string; text: string }

export type Reply = { id: number; text: string } | { id: number; error: string }

/** What each file has to be aligned to in the engine's memory, as Firefox does. */
const ALIGNMENT: Record<string, number> = {
	model: 256,
	lex: 64,
	vocab: 64,
	srcvocab: 64,
	trgvocab: 64,
}

let engine: Bergamot | undefined
let service: InstanceType<Bergamot['BlockingService']> | undefined
/** By {@link pair}. */
const models = new Map<string, TranslationModel>()
const pair = (request: { from: string; to: string }) =>
	`${request.from} ${request.to}`

self.onmessage = async (event: MessageEvent<Request>) => {
	const request = event.data
	try {
		const text =
			request.kind === 'load' ? await load(request) : translate(request)
		self.postMessage({ id: request.id, text } satisfies Reply)
	} catch (error) {
		// The engine throws plain numbers, not errors.
		const reason = error instanceof Error ? error.message : String(error)
		self.postMessage({ id: request.id, error: reason } satisfies Reply)
	}
}

async function load(
	request: Extract<Request, { kind: 'load' }>,
): Promise<string> {
	if (!engine) {
		if (!request.engine) throw new Error('the engine was not sent')
		engine = await start(request.engine)
		service = new engine.BlockingService({ cacheSize: 0 })
	}
	if (models.has(pair(request))) return ''
	models.set(pair(request), model(engine, request))
	return ''
}

function start(wasm: ArrayBuffer): Promise<Bergamot> {
	return new Promise((resolve, reject) => {
		const module = loadBergamot({
			// Firefox's start: smaller than any model, grown as one loads.
			INITIAL_MEMORY: 41_943_040,
			wasmBinary: wasm,
			print: () => {},
			printErr: (text) => console.warn('bergamot:', text),
			onAbort: () => reject(new Error('the translation engine stopped')),
			// `module` is assigned only once loadBergamot returns.
			onRuntimeInitialized: () => queueMicrotask(() => resolve(module)),
		})
	})
}

function model(
	engine: Bergamot,
	{ from, to, files }: Extract<Request, { kind: 'load' }>,
): TranslationModel {
	const memory = (kind: string) => {
		const file = files[kind]
		if (!file) return null
		const aligned = new engine.AlignedMemory(
			file.bytes.byteLength,
			ALIGNMENT[kind] ?? 64,
		)
		aligned.getByteArrayView().set(new Uint8Array(file.bytes))
		return aligned
	}
	const vocabs = new engine.AlignedMemoryList()
	for (const kind of ['vocab', 'srcvocab', 'trgvocab']) {
		const vocab = memory(kind)
		if (vocab) vocabs.push_back(vocab)
	}
	const weights = memory('model')
	if (!weights) throw new Error(`no model for ${from} into ${to}`)
	return new engine.TranslationModel(
		from,
		to,
		config(files.model!.name),
		weights,
		memory('lex'),
		vocabs,
		null,
	)
}

/** Marian's options, as Firefox sets them; it wants this exact layout. */
function config(modelName: string): string {
	const options = {
		'beam-size': '1',
		normalize: '1.0',
		'word-penalty': '0',
		'max-length-break': '128',
		'mini-batch-words': '1024',
		workspace: '128',
		'max-length-factor': '2.0',
		'skip-cost': 'true',
		'cpu-threads': '0',
		quiet: 'true',
		'quiet-translation': 'true',
		// How the weights are packed, which the file's name says.
		'gemm-precision': modelName.endsWith('intgemm8.bin')
			? 'int8shiftAll'
			: 'int8shiftAlphaAll',
		alignment: 'soft',
	}
	const indent = '            '
	const lines = Object.entries(options).map(
		([key, value]) => `${indent}${key}: ${value}\n`,
	)
	return `\n${lines.join('')}${indent}`
}

function translate(request: Extract<Request, { kind: 'translate' }>): string {
	const model = models.get(pair(request))
	if (!engine || !service || !model)
		throw new Error(`${request.from} into ${request.to} is not loaded`)
	const texts = new engine.VectorString()
	const options = new engine.VectorResponseOptions()
	try {
		texts.push_back(request.text)
		options.push_back({ qualityScores: false, alignment: false, html: false })
		const responses = service.translate(model, texts, options)
		try {
			return responses.get(0).getTranslatedText()
		} finally {
			responses.delete()
		}
	} finally {
		texts.delete()
		options.delete()
	}
}
