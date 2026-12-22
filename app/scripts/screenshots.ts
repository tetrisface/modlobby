#!/usr/bin/env bun
/**
 * Pictures of the interface for the README, drawn from made-up people and
 * lobbies, so they can be taken anywhere without an account.
 *
 *   bun run screenshots [out-dir] [scene...]
 *
 * Builds the front end with `src/screenshots/stage.ts` running ahead of
 * `main.tsx` -- Tauri's IPC mocks answering every call from fixtures -- and
 * has a headless Chrome or Edge take one picture per scene. `CHROME` names
 * the browser where it is not in the usual place. The page's warnings are
 * printed: "no answer for x" is a command the fixtures do not know.
 *
 * The pictures are committed, so one browser on one system draws the same
 * bytes until the interface changes: the clock stands still and the version
 * is left out.
 */
import { mkdir, mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { type Plugin, build, preview } from 'vite'
import { SCENES } from '../src/screenshots/scenes'

const APP = resolve(import.meta.dir, '..')
const [, , out = join(APP, '../.github/screenshots'), ...only] = Bun.argv
const OUT = resolve(out)
const WANTED = SCENES.filter((name) => !only.length || only.includes(name))
const VIEWPORT = { width: 1440, height: 900, deviceScaleFactor: 1 }
const TIMEOUT_MS = 10_000
/** What the page's clock says, in UTC, for as long as it is open. */
const NOW = '2026-12-22T18:30:00Z'
/** Where BAR publishes its maps' pictures; `content::map_index` reads it too. */
const MAP_INDEX =
	'https://maps-metadata.beyondallreason.dev/latest/lobby_maps.validated.json'

const BROWSERS: Partial<Record<NodeJS.Platform, string>> = {
	win32: 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
	darwin: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
	linux: 'google-chrome',
}
const browser = process.env.CHROME ?? BROWSERS[process.platform]
if (!browser) throw new Error(`set CHROME: no default for ${process.platform}`)

/**
 * `stage.ts` ahead of the app's own entry, in this build alone. `pre`, so the
 * tag is in the page before Vite bundles the page's scripts.
 */
const stage: Plugin = {
	name: 'screenshot-stage',
	transformIndexHtml: {
		order: 'pre',
		handler: () => [
			{
				tag: 'script',
				attrs: { type: 'module', src: '/src/screenshots/stage.ts' },
				injectTo: 'head',
			},
		],
	},
}

/** Polls `check` until it answers something truthy, or gives up. */
async function until<T>(
	what: string,
	check: () => Promise<T | undefined | false>,
): Promise<T> {
	const deadline = Date.now() + TIMEOUT_MS
	while (Date.now() < deadline) {
		const value = await check()
		if (value) return value
		await Bun.sleep(100)
	}
	throw new Error(`gave up waiting for ${what}`)
}

type Params = Record<string, unknown>
type Message = {
	id?: number
	method?: string
	params?: Params
	result?: Params
	error?: { message: string }
}

/** A DevTools Protocol connection to one target. */
async function connect(url: string, hear: (message: Message) => void) {
	const socket = new WebSocket(url)
	const waiting = new Map<number, (reply: Message) => void>()
	socket.onmessage = (event) => {
		const message: Message = JSON.parse(String(event.data))
		if (message.id === undefined) hear(message)
		else waiting.get(message.id)?.(message)
	}
	await new Promise((open) => {
		socket.onopen = open
	})
	let sent = 0
	return async (method: string, params: Params = {}): Promise<Params> => {
		sent += 1
		const id = sent
		const reply = await new Promise<Message>((answer, reject) => {
			waiting.set(id, answer)
			setTimeout(reject, TIMEOUT_MS, new Error(`${method}: no reply`)).unref()
			socket.send(JSON.stringify({ id, method, params }))
		})
		if (reply.error) throw new Error(`${method}: ${reply.error.message}`)
		return reply.result ?? {}
	}
}

type MapEntry = { springName: string; images?: { preview?: string } }

/** Each map's picture by the name the game knows it by. */
async function mapPictures(): Promise<Map<string, string>> {
	const maps = (await (await fetch(MAP_INDEX)).json()) as MapEntry[]
	return new Map(
		maps.flatMap(({ springName, images }) =>
			images?.preview ? [[springName, images.preview]] : [],
		),
	)
}

await mkdir(OUT, { recursive: true })
const work = await mkdtemp(join(tmpdir(), 'modlobby-screenshots-'))
const dist = join(work, 'dist')
const profile = join(work, 'profile')
const pictures = await mapPictures()

await build({
	root: APP,
	logLevel: 'warn',
	plugins: [stage],
	build: { outDir: dist, emptyOutDir: true },
})
const server = await preview({
	root: APP,
	logLevel: 'warn',
	build: { outDir: dist },
	preview: { port: 1434 },
})

const started = Bun.spawn(
	[
		browser,
		'--headless=new',
		'--hide-scrollbars',
		'--no-first-run',
		// A throwaway profile has nothing to keep in the owner's keyring, and
		// asking a locked one stalls every page load.
		'--password-store=basic',
		'--use-mock-keychain',
		// The same text on every system: number fields in English, and letters
		// spaced as the font says rather than fitted to Linux's pixel grid.
		'--lang=en-GB',
		'--font-render-hinting=none',
		// The same bytes on every run: a graphics card rounds a pixel now one way
		// and now the other, and so does painting over what is already there.
		'--disable-gpu',
		'--disable-partial-raster',
		'--disable-checker-imaging',
		'--remote-debugging-port=0',
		`--user-data-dir=${profile}`,
		'about:blank',
	],
	{ stdout: 'ignore', stderr: 'ignore' },
)
const devtools = await until('the browser', async () => {
	const file = Bun.file(join(profile, 'DevToolsActivePort'))
	const port = (await file.exists()) && (await file.text()).split('\n')[0]
	return port && `http://127.0.0.1:${port}/json`
})
type Target = { type: string; webSocketDebuggerUrl: string }
const page = await until('a page', async () => {
	const targets = (await (await fetch(`${devtools}/list`)).json()) as Target[]
	return targets.find(({ type }) => type === 'page')
})

let scene = ''
/** Map pictures the page still waits for. */
let awaited = 0
/** Maps drawn without their picture. */
const missing: string[] = []
const send = await connect(page.webSocketDebuggerUrl, ({ method, params }) => {
	if (method === 'Fetch.requestPaused') void answerPicture(params ?? {})
	if (method !== 'Runtime.consoleAPICalled') return
	const { type, args } = params as {
		type: string
		args: { value?: unknown; description?: string }[]
	}
	if (type !== 'warning' && type !== 'error') return
	const words = args.map(({ value, description }) => value ?? description)
	console.warn(`${scene}: ${words.join(' ')}`)
})

/** Stands in for Rust's `thumb:` scheme: the map's picture as published. */
async function answerPicture(paused: Params): Promise<void> {
	awaited += 1
	const { requestId, request } = paused as {
		requestId: string
		request: { url: string }
	}
	const path = decodeURIComponent(new URL(request.url).pathname)
	const map = path.slice(path.lastIndexOf('/') + 1)
	const url = pictures.get(map)
	const found =
		url === undefined ? undefined : await fetch(url).catch(() => undefined)
	if (!found?.ok) missing.push(map)
	await send('Fetch.fulfillRequest', {
		requestId,
		responseCode: found?.status ?? 404,
		body: found?.ok
			? Buffer.from(await found.arrayBuffer()).toString('base64')
			: '',
	})
	awaited -= 1
}

/**
 * The scene once it has settled: two pictures in a row are the same, both
 * taken with every map picture in.
 */
async function picture(): Promise<string> {
	let last = ''
	return await until(`${scene} to settle`, async () => {
		const { data } = await send('Page.captureScreenshot', { format: 'png' })
		const settled = data === last
		last = awaited ? '' : String(data)
		return settled && last
	})
}

/**
 * Asks the browser to close before killing what was started, which on Windows
 * is only a launcher and gone by now.
 */
async function close(): Promise<void> {
	await Promise.race([send('Browser.close'), Bun.sleep(2_000)])
	started.kill()
	await server.close()
	// The browser lets go of its profile a moment after it closes.
	await until('the profile to be released', () =>
		rm(work, { recursive: true, force: true }).then(
			() => true,
			() => false,
		),
	)
}
process.once('SIGINT', async () => {
	await close()
	process.exit(130)
})

try {
	await send('Runtime.enable')
	await send('Fetch.enable', {
		patterns: [{ urlPattern: 'http://thumb.localhost/*' }],
	})
	await send('Emulation.setDeviceMetricsOverride', {
		...VIEWPORT,
		mobile: false,
	})
	// Linux takes the page's own locale from the environment, not `--lang`.
	await send('Emulation.setLocaleOverride', { locale: 'en-GB' })
	await send('Emulation.setTimezoneOverride', { timezoneId: 'UTC' })
	await send('Page.enable')
	await send('Page.addScriptToEvaluateOnNewDocument', {
		source: `Date = class extends Date {
			constructor(...given) { super(...(given.length ? given : [Date.now()])) }
			static now() { return ${Date.parse(NOW)} }
		}`,
	})
	for (scene of WANTED) {
		await send('Page.navigate', {
			url: `${server.resolvedUrls?.local[0]}?scene=${scene}`,
		})
		await until(`${scene} to be drawn`, async () => {
			const { result } = await send('Runtime.evaluate', {
				expression: 'window.__staged === true',
			})
			return (result as { value?: boolean }).value
		})
		const drawn = await picture()
		if (missing.length) throw new Error(`no picture of ${missing.join(', ')}`)
		const file = join(OUT, `${scene}.png`)
		await Bun.write(file, Buffer.from(drawn, 'base64'))
		console.log(`wrote ${file}`)
	}
} finally {
	await close()
}
