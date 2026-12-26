import {
	createEffect,
	createResource,
	on,
	type Accessor,
	type Resource,
} from 'solid-js'
import type { ContentView } from '../ipc/bindings/ContentView'
import type { GameOptions } from '../ipc/bindings/GameOptions'
import { api } from '../ipc/client'

const UNREAD: GameOptions = { version: null, installed: true, options: [] }

/**
 * The option table of a room's game, read out of the games installed on this
 * machine rather than shipped with the app — see `lib/setup`. Another version
 * stands in while the room's own is missing, so it is read again once a
 * download brings that one.
 */
export function createCatalogue(
	game: Accessor<string | undefined>,
	content: Accessor<ContentView | null>,
): Resource<GameOptions> {
	const [catalogue, { refetch }] = createResource(
		() => game() || undefined,
		(name) => api.gameModOptions(name).catch(() => UNREAD),
	)
	createEffect(
		on(
			() => content()?.game,
			(here, had) => {
				if (here && had === false) void refetch()
			},
		),
	)
	return catalogue
}

/** A game's version, as its name ends in it: `test-32368-452d1d6`. */
const versionOf = (game: string) => /\S*\d\S*$/.exec(game)?.[0] ?? game

/** Whose options `table` holds, when they are not those of `game` itself. */
export function sourceNote(game: string, table: GameOptions): string | null {
	if (table.version === game) return null
	const wanted = versionOf(game)
	if (table.version === null)
		return table.installed
			? `The options of ${wanted} could not be read: settings by key only`
			: `${wanted} is not installed: settings by key only`
	const used = versionOf(table.version)
	return table.installed
		? `Options of ${used}: those of ${wanted} could not be read`
		: `Options of ${used} until ${wanted} is installed`
}
