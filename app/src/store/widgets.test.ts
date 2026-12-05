import { invoke } from '@tauri-apps/api/core'
import { beforeEach, describe, expect, test, vi } from 'vitest'
import type { WidgetUsage } from '../ipc/bindings/WidgetUsage'
import type { WindowStats } from '../ipc/bindings/WindowStats'
import type { Install } from '../ipc/bindings/Install'
import type { Usage } from '../ipc/bindings/Usage'
import {
	AUDIENCE_ORDER,
	DEFAULT_AUDIENCE,
	WINDOW_ORDER,
	disabledOnly,
	isRepresentative,
	matches,
	ownerOf,
	statsFor,
	unavailableBecause,
} from './widgets'

vi.mock('@tauri-apps/api/core', async () => ({ invoke: vi.fn() }))

const asked = vi.mocked(invoke)

function stats(over: Partial<WindowStats> = {}): WindowStats {
	return {
		rank: 1,
		players: 100,
		players_active: 80,
		players_still_using: 70,
		retention: 0.8,
		still_using: 0.7,
		withheld: false,
		sightings: 300,
		replays: 200,
		days_covered: 30,
		coverage: 1,
		...over,
	}
}

/** Windows under the combined audience, which is what most tests mean. */
function widget(
	windows: Record<string, WindowStats>,
	over: Partial<WidgetUsage> = {},
): WidgetUsage {
	return {
		key: 'widget:gui_ping_wheel',
		resolved: true,
		id: 'gui_ping_wheel',
		name: 'Ping Wheel',
		author: 'Errrrrrr',
		description: '',
		windows: { all: windows },
		install: withheld(),
		image: '',
		images: [],
		first_published: '',
		last_updated: '',
		main: '',
		forks: [],
		...over,
	}
}

function withheld(): Install {
	return {
		kind: 'none',
		url: '',
		archive: false,
		page: '',
		license: '',
		permissive: false,
		reason: 'no known source',
		files: [],
		links: [],
	}
}

function downloadable(): Install {
	return {
		kind: 'github',
		url: 'https://raw.githubusercontent.com/o/r/c6fd104/gui.lua',
		archive: false,
		page: 'https://github.com/o/r',
		license: 'MIT',
		permissive: true,
		reason: '',
		files: [
			{
				path: 'gui.lua',
				content_hash: 'aGFzaA==',
				url: 'https://raw.githubusercontent.com/o/r/c6fd104/gui.lua',
				install_path: 'gui.lua',
			},
		],
		links: [],
	}
}

describe('widget usage store', () => {
	test('the wanted window is used when present', () => {
		const found = statsFor(
			widget({ '30d': stats({ players: 42 }) }),
			'all',
			'30d',
		)
		expect(found?.players).toBe(42)
	})

	test('a window below the floor has no numbers, not a wider one', () => {
		// The k-anonymity floor applies inside each window, so a widget can be
		// absent from the week and present in the year. The week's row says
		// "fewer than five"; the year's numbers would answer another question.
		expect(
			statsFor(widget({ all: stats({ players: 9 }) }), 'all', '7d'),
		).toBeUndefined()
	})

	test('a widget with no windows at all has nothing to show', () => {
		expect(statsFor(widget({}), 'all', '30d')).toBeUndefined()
	})

	test('a partly harvested window is not presented as representative', () => {
		expect(isRepresentative(stats({ coverage: 0.04 }))).toBe(false)
		expect(isRepresentative(stats({ coverage: 1 }))).toBe(true)
	})

	test('install-and-keep is separable from install-and-forget', () => {
		expect(disabledOnly(stats({ players: 100, players_active: 80 }))).toBe(20)
		expect(disabledOnly(stats({ players: 5, players_active: 9 }))).toBe(0)
	})

	test('the window order matches what the pipeline publishes', () => {
		expect([...WINDOW_ORDER]).toEqual(['7d', '30d', '90d', '365d', 'all'])
	})

	test('the audience order matches the battles filter', () => {
		expect([...AUDIENCE_ORDER]).toEqual(['all', 'pve', 'pvp'])
		expect(DEFAULT_AUDIENCE).toBe('all')
	})

	test('an audience below the floor has no numbers, not the combined ones', () => {
		// A document without the split is handled by the page, which then shows
		// the combined view; a widget missing from PvE in one that has it is
		// below the floor there.
		expect(
			statsFor(widget({ '30d': stats({ players: 7 }) }), 'pve', '30d'),
		).toBeUndefined()
	})

	test('search matches any field and any order of words', () => {
		const found = widget({ all: stats() })
		expect(matches(found, 'ping errrr')).toBe(true)
		expect(matches(found, 'errrrrrr wheel')).toBe(true)
		expect(matches(found, '')).toBe(true)
		expect(matches(found, 'raptor')).toBe(false)
	})

	test('search does not match on keys the reader never sees', () => {
		// `widget:gui_ping_wheel` is ours, not theirs.
		expect(matches(widget({ all: stats() }), 'gui_ping_wheel')).toBe(false)
	})

	test('a widget with no download always says why', () => {
		expect(unavailableBecause(withheld())).toBe('no known source')
		expect(
			unavailableBecause({
				...withheld(),
				kind: 'github',
				reason: 'licence does not grant redistribution',
			}),
		).toBe('licence does not grant redistribution')
	})

	test('a widget with a download has nothing to explain', () => {
		expect(unavailableBecause(downloadable())).toBeNull()
	})
})

function published(over: Partial<Usage> = {}): Usage {
	return {
		document_version: 4,
		generated_at: '2026-09-16T04:00:00+00:00',
		policy_version: 'pve_widget_harvest_v2_prefix_262144_audience',
		audiences: ['all'],
		windows: ['30d'],
		widgets: [widget({ '30d': stats() })],
		...over,
	}
}

/**
 * The store holds the document in module state, so each test imports its own
 * copy rather than inheriting the last one's.
 */
async function fresh() {
	vi.resetModules()
	return await import('./widgets')
}

describe('asking for the document', () => {
	beforeEach(() => {
		asked.mockReset()
	})

	test('one request, however many callers arrive together', async () => {
		asked.mockResolvedValue(published())
		const store = await fresh()

		await Promise.all([store.loadWidgetUsage(), store.loadWidgetUsage()])
		await store.loadWidgetUsage()

		expect(asked.mock.calls.length).toBe(1)
		expect(store.usage()?.widgets.length).toBe(1)
	})

	test('a failure is not kept, so opening the page again tries again', async () => {
		// Rust holds its own failure for as long as the service asked to be left
		// alone, so asking again costs a call into Rust and no request at all --
		// and the numbers turn up without the app being restarted.
		asked.mockResolvedValueOnce(null)
		const store = await fresh()

		await store.loadWidgetUsage()
		expect(store.usage()).toBeNull()
		expect(store.loaded()).toBe(false)

		asked.mockResolvedValueOnce(published())
		await store.loadWidgetUsage()

		expect(store.usage()?.widgets.length).toBe(1)
		expect(store.loaded()).toBe(true)
	})

	test('a document that did arrive is not asked for twice', async () => {
		asked.mockResolvedValue(published())
		const store = await fresh()

		await store.loadWidgetUsage()
		await store.loadWidgetUsage()

		expect(asked.mock.calls.length).toBe(1)
	})
})

describe('forks and counting', () => {
	test('a document without forks treats the row as its only version', async () => {
		const { forksOf, mainFork } = await import('./widgets')
		const row = widget({ all: stats() }, { main: '', key: 'name:abc' })
		const forks = forksOf(row)
		expect(forks).toHaveLength(1)
		expect(mainFork(row).key).toBe('name:abc')
		expect(mainFork(row).main).toBe(true)
	})

	test('still using and used once count differently, and off follows', async () => {
		const { usingCount, usingShare, notUsing } = await import('./widgets')
		const seen = stats({
			players: 100,
			players_active: 80,
			players_still_using: 60,
			retention: 0.8,
			still_using: 0.6,
		})
		expect([
			usingCount(seen, 'still'),
			usingShare(seen, 'still'),
			notUsing(seen, 'still'),
		]).toEqual([60, 0.6, 40])
		expect([
			usingCount(seen, 'once'),
			usingShare(seen, 'once'),
			notUsing(seen, 'once'),
		]).toEqual([80, 0.8, 20])
	})

	test('a fork author is searchable, so a forker finds the row their version sits under', async () => {
		const row = widget(
			{ all: stats() },
			{
				forks: [
					{
						key: 'discord:.mlov:Dont Stand in Fire',
						kind: 'lineage',
						main: false,
						id: '',
						author: '.mlov',
						description: '',
						install: withheld(),
						image: '',
						images: [],
						first_published: '',
						last_updated: '',
						windows: {},
					},
				],
			},
		)
		expect(matches(row, 'mlov')).toBe(true)
	})
})

describe('whose folder', () => {
	test('the writable one is always modlobby', () => {
		expect(ownerOf('C:/Somewhere/BeyondAllReason/assets', true)).toBe(
			'modlobby',
		)
	})

	test('an install keeping its content in assets is bar-lobby', () => {
		expect(
			ownerOf(
				'C:\\Users\\a\\AppData\\Local\\Programs\\BeyondAllReason\\assets',
				false,
			),
		).toBe('bar-lobby')
		expect(ownerOf('/home/a/.local/share/BeyondAllReason/assets/', false)).toBe(
			'bar-lobby',
		)
	})

	test('any other install is Chobby', () => {
		expect(
			ownerOf(
				'C:\\Users\\a\\AppData\\Local\\Programs\\Beyond-All-Reason\\data',
				false,
			),
		).toBe('Chobby')
		expect(
			ownerOf(
				'/Users/a/Library/Application Support/Beyond-All-Reason-mac',
				false,
			),
		).toBe('Chobby')
	})
})

describe('sorting by status', () => {
	beforeEach(() => {
		asked.mockReset()
	})

	test('installed and on, then off, then installable, then the rest', async () => {
		// One of each way a widget can be here: "On" by a file on disk that no
		// ledger entry claims, "Off" by modlobby's ledger with BAR's config
		// switching it off.
		asked.mockResolvedValue({
			installed: [
				{
					key: 'widget:off',
					name: 'Off',
					files: ['off.lua'],
					hashes: ['aGFzaA=='],
					source: 'https://example.test/off.lua',
					installed_at: 0n,
					settings_before: [],
				},
			],
			configured: [{ name: 'Off', order: 0n, has_settings: false }],
			locked: false,
			writeDir: 'C:/modlobby',
			local: [
				{
					name: 'On',
					file: 'on.lua',
					dir: 'C:/modlobby',
					writable: true,
					hash: 'x',
					hash_text: 'x',
				},
			],
			dirs: ['C:/modlobby'],
		})
		const store = await fresh()
		await store.refreshInstalled()

		const named = (key: string, name: string, install = withheld()) =>
			widget({}, { key: `widget:${key}`, name, install })
		const rows = [
			named('rest', 'Rest'),
			named('get', 'Installable', downloadable()),
			named('off', 'Off'),
			named('on', 'On'),
		]

		const sorted = store.sortWidgets(rows, 'status', true, 'all', '30d')
		expect(sorted.map((row) => row.name)).toEqual([
			'On',
			'Off',
			'Installable',
			'Rest',
		])
	})
})

describe('the update count', () => {
	/** Enough of `Storage` for marks that are only read and written. */
	function memoryStore(): Storage {
		const held = new Map<string, string>()
		return {
			getItem: (key: string) => held.get(key) ?? null,
			setItem: (key: string, value: string) => void held.set(key, value),
			removeItem: (key: string) => void held.delete(key),
			clear: () => held.clear(),
			key: (at: number) => [...held.keys()][at] ?? null,
			get length() {
				return held.size
			},
		} as Storage
	}

	const installed = (
		hashes: string[],
		source = 'https://raw.githubusercontent.com/o/r/0ld/gui.lua',
	) => ({
		installed: [
			{
				key: 'widget:gui_ping_wheel',
				name: 'Ping Wheel',
				files: ['gui.lua'],
				hashes,
				source,
				installed_at: 0n,
				settings_before: [],
			},
		],
		configured: [],
		locked: false,
		writeDir: 'C:/modlobby',
		local: [],
		dirs: [],
	})

	function serving(document: Usage, status: ReturnType<typeof installed>) {
		const calls: string[] = []
		asked.mockImplementation(async (command: string) => {
			calls.push(command)
			if (command === 'widget_usage') return document
			if (command === 'widget_installed') return status
			throw new Error(`unexpected ${command}`)
		})
		return calls
	}

	const withFiles = (hash: string) => {
		const install = downloadable()
		install.files = install.files.map((file) => ({
			...file,
			content_hash: hash,
		}))
		return published({ widgets: [widget({ '30d': stats() }, { install })] })
	}

	beforeEach(() => {
		asked.mockReset()
		Object.defineProperty(window, 'localStorage', {
			value: memoryStore(),
			configurable: true,
		})
	})

	test('counts an installed version whose files moved on, until the page shows it', async () => {
		serving(withFiles('bmV3'), installed(['b2xk']))
		const store = await fresh()
		await store.loadWidgetUpdates()

		expect(store.availableUpdates().map((update) => update.key)).toEqual([
			'widget:gui_ping_wheel',
		])
		expect(store.unseenUpdates()).toBe(1)
		store.markUpdatesSeen()
		expect(store.unseenUpdates()).toBe(0)
	})

	test('stays seen across launches, and a newer update counts again', async () => {
		serving(withFiles('bmV3'), installed(['b2xk']))
		let store = await fresh()
		await store.loadWidgetUpdates()
		store.markUpdatesSeen()

		store = await fresh()
		await store.loadWidgetUpdates()
		expect(store.unseenUpdates()).toBe(0)

		serving(withFiles('bmV3ZXI='), installed(['b2xk']))
		store = await fresh()
		await store.loadWidgetUpdates()
		expect(store.unseenUpdates()).toBe(1)
	})

	test('nothing installed means no download at launch and nothing to count', async () => {
		const calls = serving(withFiles('bmV3'), {
			...installed([]),
			installed: [],
		})
		const store = await fresh()
		await store.loadWidgetUpdates()

		expect(calls).toEqual(['widget_installed'])
		expect(store.unseenUpdates()).toBe(0)
	})

	test('the files already on disk are not an update', async () => {
		serving(withFiles('aGFzaA=='), installed(['aGFzaA==']))
		const store = await fresh()
		await store.loadWidgetUpdates()
		expect(store.unseenUpdates()).toBe(0)
	})

	test('marking before anything arrived forgets nothing', async () => {
		serving(withFiles('bmV3'), installed(['b2xk']))
		const store = await fresh()
		store.markUpdatesSeen()
		await store.loadWidgetUpdates()
		expect(store.unseenUpdates()).toBe(1)
	})

	/** Serves one document at launch and another once the rebuild happened. */
	function rebuilding(
		before: Usage,
		after: Usage,
		status: ReturnType<typeof installed>,
	) {
		let current = before
		const calls: string[] = []
		asked.mockImplementation(async (command: string) => {
			calls.push(command)
			if (command === 'widget_usage') return current
			if (command === 'widget_usage_generated_at') return current.generated_at
			if (command === 'widget_installed') return status
			throw new Error(`unexpected ${command}`)
		})
		return { calls, rebuild: () => (current = after) }
	}

	test('the hourly re-check moves only a few bytes until the weekly rebuild', async () => {
		const before = withFiles('aGFzaA==')
		const after = {
			...withFiles('bmV3'),
			generated_at: '2026-12-06T04:00:00+00:00',
		}
		const { calls, rebuild } = rebuilding(
			before,
			after,
			installed(['aGFzaA==']),
		)
		const store = await fresh()
		await store.loadWidgetUpdates()
		const held = store.usage()
		expect(store.unseenUpdates()).toBe(0)

		calls.length = 0
		await store.recheckWidgetUsage()
		expect(calls).toEqual(['widget_usage_generated_at'])
		expect(store.usage()).toBe(held)

		rebuild()
		await store.recheckWidgetUsage()
		expect(calls).toEqual([
			'widget_usage_generated_at',
			'widget_usage_generated_at',
			'widget_usage',
		])
		expect(store.unseenUpdates()).toBe(1)
	})

	test('nothing installed means the re-check asks for nothing', async () => {
		const { calls } = rebuilding(withFiles('bmV3'), withFiles('bmV3'), {
			...installed([]),
			installed: [],
		})
		const store = await fresh()
		await store.loadWidgetUpdates()
		calls.length = 0
		await store.recheckWidgetUsage()
		expect(calls).toEqual([])
	})

	test('the re-check runs every hour until stopped', async () => {
		vi.useFakeTimers()
		try {
			const { calls } = rebuilding(
				withFiles('bmV3'),
				withFiles('bmV3'),
				installed(['b2xk']),
			)
			const store = await fresh()
			await store.loadWidgetUpdates()
			calls.length = 0
			const stop = store.watchWidgetUpdates()
			await vi.advanceTimersByTimeAsync(store.RECHECK_EVERY_MS - 1)
			expect(calls).toEqual([])
			await vi.advanceTimersByTimeAsync(1)
			expect(calls).toEqual(['widget_usage_generated_at'])
			stop()
			await vi.advanceTimersByTimeAsync(store.RECHECK_EVERY_MS * 3)
			expect(calls).toEqual(['widget_usage_generated_at'])
		} finally {
			vi.useRealTimers()
		}
	})

	test('a source is named by who publishes, not by revision', async () => {
		const store = await fresh()
		expect(
			store.sourceOf('https://raw.githubusercontent.com/O/R/c6fd104/a/b.lua'),
		).toBe('github.com/o/r')
		expect(
			store.sourceOf('https://gist.githubusercontent.com/raw/abc123/f00/x.lua'),
		).toBe('gist abc123')
		expect(
			store.sourceOf(
				'https://gist.githubusercontent.com/someone/abc123/raw/f00/x.lua',
			),
		).toBe('gist abc123')
		expect(
			store.sourceOf(
				'https://widget-hub.beyondallreason.dev/distributions/gui_x.zip',
			),
		).toBe('the BAR Widget Hub')
		expect(store.sourceOf('https://cdn.pve.bar/widget_lua/00ff.lua')).toBe(
			'a Discord post (hosted by pve.bar)',
		)
	})

	test('a new commit of the same repository is not a change of source', async () => {
		serving(withFiles('bmV3'), installed(['b2xk']))
		const store = await fresh()
		await store.loadWidgetUpdates()
		const fork = store.forksOf(store.usage()!.widgets[0]!)[0]
		expect(store.sourceChange(fork)).toBeNull()

		serving(
			withFiles('bmV3'),
			installed(['b2xk'], 'https://raw.githubusercontent.com/x/y/0ld/gui.lua'),
		)
		const other = await fresh()
		await other.loadWidgetUpdates()
		expect(
			other.sourceChange(other.forksOf(other.usage()!.widgets[0]!)[0]),
		).toEqual({
			from: 'github.com/x/y',
			to: 'github.com/o/r',
		})
	})
})

describe('install records under an older key', () => {
	const RECORDED =
		'https://raw.githubusercontent.com/Arginou57/BAR-widgets/38208d3/gui_buildwatch.lua'

	function document(url: string, hash: string): Usage {
		const install = downloadable()
		install.url = url
		install.files = install.files.map((file) => ({
			...file,
			url,
			content_hash: hash,
		}))
		return published({
			widgets: [
				widget(
					{ '30d': stats() },
					{
						key: 'name:e3f074ecc6cd808b',
						name: 'BuildWatch',
						main: 'github:Arginou57/BAR-widgets:BuildWatch',
						install,
						forks: [
							{
								key: 'github:Arginou57/BAR-widgets:BuildWatch',
								kind: 'lineage',
								main: true,
								id: 'gui_buildwatch',
								author: '',
								description: '',
								install,
								image: '',
								images: [],
								first_published: '',
								last_updated: '',
								windows: { all: { '30d': stats() } },
							},
						],
					},
				),
			],
		})
	}

	function serving(usage: Usage, source = RECORDED) {
		asked.mockImplementation(async (command: string) => {
			if (command === 'widget_usage') return usage
			if (command === 'widget_installed')
				return {
					installed: [
						{
							key: 'widget:gui_buildwatch',
							name: 'BuildWatch',
							files: ['LuaUI/Widgets/gui_buildwatch.lua'],
							hashes: ['b2xk'],
							source,
							installed_at: 0n,
							settings_before: [],
						},
					],
					configured: [],
					locked: false,
					writeDir: 'C:/modlobby',
					local: [],
					dirs: [],
				}
			throw new Error(`unexpected ${command}`)
		})
	}

	beforeEach(() => {
		asked.mockReset()
	})

	test('is found by the repository file it was downloaded from, and its update counts', async () => {
		serving(
			document(
				'https://raw.githubusercontent.com/Arginou57/BAR-widgets/9a9a9a9/gui_buildwatch.lua',
				'bmV3',
			),
		)
		const store = await fresh()
		await store.loadWidgetUpdates()
		expect(
			store.installedEntry('github:Arginou57/BAR-widgets:BuildWatch')?.key,
		).toBe('widget:gui_buildwatch')
		expect(store.availableUpdates().map((update) => update.key)).toEqual([
			'github:Arginou57/BAR-widgets:BuildWatch',
		])
	})

	test('another file of the same name is not it', async () => {
		serving(
			document(
				'https://raw.githubusercontent.com/someone/else/9a9a9a9/gui_buildwatch.lua',
				'bmV3',
			),
		)
		const store = await fresh()
		await store.loadWidgetUpdates()
		expect(
			store.installedEntry('github:Arginou57/BAR-widgets:BuildWatch'),
		).toBeNull()
	})

	test('a copy pve.bar hosts is matched by its bytes', async () => {
		serving(
			document('https://cdn.example/widget_lua/00ff.lua', 'b2xk'),
			'https://cdn.example/widget_lua/00ff.lua',
		)
		const store = await fresh()
		await store.loadWidgetUpdates()
		expect(
			store.installedEntry('github:Arginou57/BAR-widgets:BuildWatch')?.key,
		).toBe('widget:gui_buildwatch')
	})

	test('a download is named by repository and file, never by revision', async () => {
		const store = await fresh()
		expect(
			store.fileOf('https://raw.githubusercontent.com/O/R/c6fd104/a/b.lua'),
		).toBe('github.com/o/r/a/b.lua')
		expect(
			store.fileOf('https://gist.githubusercontent.com/raw/abc/f00/x.lua'),
		).toBe('gist abc/x.lua')
		expect(
			store.fileOf('https://gist.githubusercontent.com/me/abc/raw/f00/x.lua'),
		).toBe('gist abc/x.lua')
		expect(
			store.fileOf(
				'https://widget-hub.beyondallreason.dev/distributions/gui_x.zip',
			),
		).toBe('hub gui_x.zip')
		expect(store.fileOf('https://cdn.example/widget_lua/00ff.lua')).toBeNull()
	})
})

describe('other pages of a version', () => {
	test('only https links to GitHub and Discord, never the source page again', async () => {
		const store = await fresh()
		const install = {
			...downloadable(),
			page: 'https://github.com/o/r',
			links: [
				{ kind: 'discord', url: 'https://discord.com/channels/1/2/3' },
				{ kind: 'github', url: 'https://github.com/o/r' },
				{ kind: 'github', url: 'http://github.com/o/other' },
				{ kind: 'github', url: 'javascript:alert(1)' },
				{ kind: 'github', url: 'https://github.com.evil.example/o/r' },
				{ kind: 'github', url: 'https://github.com/' },
				{ kind: 'discord', url: 'https://discord.com/channels/1/2/3' },
			],
		}
		expect(store.otherLinks(install).map((link) => link.url)).toEqual([
			'https://discord.com/channels/1/2/3',
		])
	})

	test('a document from before the field has none', async () => {
		const store = await fresh()
		const { links: _, ...older } = downloadable()
		expect(store.otherLinks(older as ReturnType<typeof downloadable>)).toEqual(
			[],
		)
	})
})
