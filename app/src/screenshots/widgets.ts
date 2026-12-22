/** A widgets page of invented widgets, so nobody's work is misquoted. */
import type { Install } from '../ipc/bindings/Install'
import type { Usage } from '../ipc/bindings/Usage'
import type { WidgetStatus } from '../ipc/bindings/WidgetStatus'
import type { WidgetUsage } from '../ipc/bindings/WidgetUsage'
import type { WindowStats } from '../ipc/bindings/WindowStats'

const WIDGETS: [name: string, author: string, about: string][] = [
	[
		'Build Queue Timers',
		'Bramblewick',
		'Shows how long each factory still has to go.',
	],
	[
		'Metal Spot Finder',
		'Halcyon',
		'Marks the free metal spots nearest your builders.',
	],
	[
		'Wave Forecast',
		'Orrery',
		'What the next raptor wave brings, and from where.',
	],
	['Commander Name Tags', 'Vexa', 'Names above commanders, sized by distance.'],
	[
		'Idle Builder Alert',
		'Fenwick',
		'A soft chime when a builder runs out of orders.',
	],
	[
		'Smart Area Reclaim',
		'Tamsin',
		'Reclaims by value first inside the dragged area.',
	],
	[
		'Range Rings Plus',
		'Cinderjack',
		'Weapon ranges for everything selected at once.',
	],
	[
		'Team Economy Bars',
		'Saltmarsh',
		'Your allies’ metal and energy at a glance.',
	],
	['Quiet Mode', 'Lumen', 'Hides chat and map marks while you fight.'],
	[
		'Formation Preview',
		'Okapi',
		'Draws where each unit will stand before you click.',
	],
	[
		'Wind Speed Graph',
		'Starling',
		'The last two minutes of wind in the corner.',
	],
	[
		'Ghost Buildings',
		'Quillon',
		'Remembers enemy buildings after you lose sight.',
	],
]

const daysAgo = (days: number) =>
	`${new Date(Date.now() - days * 24 * 60 * 60 * 1000).toISOString().slice(0, 19)}Z`

function stats(at: number): WindowStats {
	const players = Math.round(5200 / (at + 1.6))
	const active = 0.93 - (at % 5) * 0.06
	const still = active - 0.05 - (at % 4) * 0.04
	return {
		rank: at + 1,
		players,
		players_active: Math.round(players * active),
		players_still_using: Math.round(players * still),
		retention: active,
		still_using: still,
		withheld: false,
		sightings: players * 14,
		replays: players * 11,
		days_covered: 30,
		coverage: 1,
	}
}

function widget(
	[name, author, description]: (typeof WIDGETS)[number],
	at: number,
): WidgetUsage {
	const file = `gui_${name.toLowerCase().replaceAll(' ', '_')}.lua`
	const page = `https://github.com/example/${file.slice(4, -4)}`
	const install: Install = {
		kind: 'github',
		url: `${page}/${file}`,
		archive: false,
		page,
		license: 'GNU GPL, v2 or later',
		permissive: true,
		reason: '',
		files: [
			{
				path: file,
				content_hash: `hash-${at}`,
				url: `${page}/${file}`,
				install_path: file,
			},
		],
		links: [],
	}
	return {
		key: `name:${at}`,
		resolved: true,
		id: file,
		name,
		author,
		description,
		windows: { all: { '30d': stats(at) } },
		install,
		image: '',
		images: [],
		first_published: daysAgo(400 - at * 23),
		last_updated: daysAgo(4 + at * 9),
		main: '',
		forks: [],
	}
}

export const USAGE: Usage = {
	document_version: 4,
	generated_at: new Date().toISOString(),
	policy_version: '',
	audiences: ['all'],
	windows: ['30d'],
	widgets: WIDGETS.map(widget),
}

/** The ones already installed: the first, the third and the fifth. */
const INSTALLED = [0, 2, 4]

export const STATUS: WidgetStatus = {
	installed: INSTALLED.map((at) => {
		const { key, name, id } = USAGE.widgets[at] as WidgetUsage
		return {
			key,
			name,
			files: [id],
			hashes: [`hash-${at}`],
			source: '',
			installed_at: 0n,
			settings_before: [],
		}
	}),
	configured: INSTALLED.map((at) => ({
		name: WIDGETS[at]?.[0] ?? '',
		order: 1n,
		has_settings: false,
	})),
	locked: false,
	writeDir: '',
	local: [],
	dirs: [],
}
