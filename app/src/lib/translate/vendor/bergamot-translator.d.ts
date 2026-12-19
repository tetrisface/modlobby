/**
 * The part of Bergamot's generated glue the worker uses.
 *
 * `bergamot-translator.js` is Firefox's copy, changed in two lines marked
 * `modlobby` so a module worker can import it: toolkit/components/
 * translations/bergamot-translator/ at mozilla-firefox/firefox
 * 48d55cf7ec80093903e2ef7f58b61a84a22ef716, MPL-2.0.
 * It pairs with the engine `crates/content/src/translation/models.json` pins;
 * a new engine needs the glue from the same Firefox.
 */

/** Freed by hand: the engine's objects live in its own memory. */
type Owned = { delete(): void }

export type AlignedMemory = Owned & { getByteArrayView(): Uint8Array }
export type TranslationModel = Owned
export type Strings = Owned & { push_back(text: string): void }
export type ResponseOptions = Owned & {
	push_back(options: {
		qualityScores: boolean
		alignment: boolean
		html: boolean
	}): void
}
export type Responses = Owned & {
	get(index: number): { getTranslatedText(): string }
}

export type Bergamot = {
	AlignedMemory: new (size: number, alignment: number) => AlignedMemory
	AlignedMemoryList: new () => { push_back(memory: AlignedMemory): void }
	TranslationModel: new (
		from: string,
		to: string,
		config: string,
		model: AlignedMemory,
		lex: AlignedMemory | null,
		vocabs: { push_back(memory: AlignedMemory): void },
		quality: null,
	) => TranslationModel
	BlockingService: new (options: { cacheSize: number }) => {
		translate(
			model: TranslationModel,
			texts: Strings,
			options: ResponseOptions,
		): Responses
	}
	VectorString: new () => Strings
	VectorResponseOptions: new () => ResponseOptions
}

export function loadBergamot(module: {
	INITIAL_MEMORY: number
	wasmBinary: ArrayBuffer
	print(text: string): void
	printErr(text: string): void
	onAbort(): void
	onRuntimeInitialized(): void
}): Bergamot
