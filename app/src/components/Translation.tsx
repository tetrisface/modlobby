import {
	Match,
	Show,
	Switch,
	createEffect,
	createResource,
	createSignal,
	untrack,
} from 'solid-js'
import type { ChatLine } from '../ipc/bindings/ChatLine'
import {
	detectLanguage,
	languageName,
	loadDetector,
} from '../lib/translate/detect'
import {
	type Translated,
	alwaysTranslated,
	heard,
	lineKey,
	offered,
	route,
	setAlwaysTranslate,
	setNeverTranslate,
	spoken,
	target,
	translateLine,
	translating,
	translations,
	usualFor,
} from '../store/translation'
import { dismiss } from './dismiss'
import { Emojis } from './Emojis'

/** What people say; the server's, the host's and our own words are English. */
const SAID = new Set(['chat', 'private', 'emote'])

const megabytes = (bytes: number) => (bytes / 1e6).toFixed(0)

/**
 * The right-hand side of a line in another language: "Translate?", then the
 * translation in its place, and the language's tag, whose menu sets the
 * language to always translate or never to offer.
 */
export function Translation(props: { line: ChatLine; mine?: boolean }) {
	const [detected] = createResource(
		() =>
			translating() && SAID.has(props.line.kind) && !props.mine
				? spoken(props.line.text)
				: undefined,
		async (text) => {
			const detector = await loadDetector()
			// Read once the detector is here, by when the lines above are heard.
			const found = detectLanguage(text, detector, usualFor(props.line))
			if (found?.sure) heard(props.line, found.code)
			return found?.code ?? null
		},
	)
	/**
	 * The language to offer: one with a way into the target, which the
	 * target's own has not, and that the settings let through.
	 */
	const language = () => {
		// Read first: a line detected before translating was turned off
		// keeps its answer.
		if (!translating()) return null
		const code = detected()
		if (!code || !route(code) || !offered(code)) return null
		return code
	}
	const state = () => translations[lineKey(props.line)]
	/** The line's state when it is in `phase`, typed as that phase. */
	const phase = <P extends Translated['phase']>(wanted: P) => {
		const now = state()
		return now?.phase === wanted
			? (now as Extract<Translated, { phase: P }>)
			: undefined
	}

	// Untracked: a translation that failed waits for a click. Tracked, its
	// failure would start it again at once, and again, for as long as the
	// network is down.
	createEffect(() => {
		const code = language()
		if (code && alwaysTranslated(code))
			untrack(() => translateLine(props.line, code))
	})

	return (
		<Show when={language()}>
			{(code) => {
				const name = () => languageName(code())
				const size = () => route(code())?.size ?? 0
				const pair = () =>
					`${name()} into ${languageName(target())}${
						(route(code())?.hops.length ?? 1) > 1 ? ', through English' : ''
					}`
				const translate = () => translateLine(props.line, code())
				return (
					<span
						class='translation'
						classList={{ done: state()?.phase === 'done' }}
					>
						<Switch
							fallback={
								<button
									type='button'
									class='link'
									title={
										size() > 0
											? `${pair()}: downloads ${megabytes(size())} MB once`
											: pair()
									}
									onClick={translate}
								>
									Translate?
								</button>
							}
						>
							<Match when={phase('waiting')}>
								<span class='muted'>Translating…</span>
							</Match>
							<Match when={phase('fetching')}>
								{(now) => (
									<span class='muted'>
										Downloading {name()} {megabytes(now().got)} of{' '}
										{megabytes(now().total)} MB
									</span>
								)}
							</Match>
							<Match when={phase('done')}>
								{(now) => (
									<span class='translated'>
										<Emojis text={now().text} />
									</span>
								)}
							</Match>
							<Match when={phase('failed')}>
								{(now) => (
									<button
										type='button'
										class='link'
										title={now().reason}
										onClick={translate}
									>
										Not translated. Again?
									</button>
								)}
							</Match>
						</Switch>
						<button
							type='button'
							class='translation-tag'
							title={`${name()}: always translate, or never offer`}
							onClick={(event) => showTranslationMenu(code(), event)}
						>
							{name()} ▾
						</button>
					</span>
				)
			}}
		</Show>
	)
}

const [openFor, setOpenFor] = createSignal<{
	code: string
	right: number
	top: number
} | null>(null)

/**
 * Opens a language's menu under the tag, its right edge on the pointer: the
 * tag sits at the log's right edge, and a menu hung from its left would run
 * out of the window.
 */
function showTranslationMenu(code: string, event: MouseEvent) {
	event.preventDefault()
	event.stopPropagation()
	setOpenFor({
		code,
		right: window.innerWidth - event.clientX,
		top: event.clientY,
	})
}

/**
 * The one language menu, mounted once beside the player menu: a menu inside
 * the log would be clipped by it.
 */
export function TranslationMenu() {
	let root: HTMLDivElement | undefined
	const close = () => setOpenFor(null)
	// Only while open, or a closed menu would claim every Escape.
	createEffect(() => {
		if (openFor()) dismiss(() => root, close)
	})

	return (
		<Show when={openFor()}>
			{(at) => {
				const name = () => languageName(at().code)
				const always = () => alwaysTranslated(at().code)
				return (
					<div
						class='player-menu'
						role='menu'
						ref={(el) => {
							root = el
							// Above the pointer when below it would leave the window;
							// measured before the first paint, so it never jumps.
							const top = at().top
							requestAnimationFrame(() => {
								const box = el.getBoundingClientRect()
								if (box.bottom > window.innerHeight)
									el.style.top = `${top - box.height}px`
							})
						}}
						style={{ right: `${at().right}px`, top: `${at().top}px` }}
					>
						<div class='player-menu-name'>{name()}</div>
						<button
							type='button'
							role='menuitemcheckbox'
							aria-checked={always()}
							onClick={() => {
								const [code, on] = [at().code, !always()]
								close()
								void setAlwaysTranslate(code, on)
							}}
						>
							{always() ? '✓ ' : ''}Always translate {name()}
						</button>
						<button
							type='button'
							role='menuitem'
							onClick={() => {
								const code = at().code
								close()
								void setNeverTranslate(code)
							}}
						>
							Never offer {name()}
						</button>
					</div>
				)
			}}
		</Show>
	)
}
