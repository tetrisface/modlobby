import { For, Show, createResource, createSignal } from 'solid-js'
import { createStore } from 'solid-js/store'
import { openExternal } from '../components/Linkify'
import { Glyph } from '../components/icons'
import { Row } from '../components/SettingRow'
import type { FoldKinds } from '../ipc/bindings/FoldKinds'
import type { KeyChange } from '../ipc/bindings/KeyChange'
import type { ModSetView } from '../ipc/bindings/ModSetView'
import type { TextChange } from '../ipc/bindings/TextChange'
import { api, describeError } from '../ipc/client'
import { age } from '../lib/age'
import { runOutside } from '../lib/sandbox'
import { pushNotice } from '../store/chat'

/**
 * What modded games left changed of your settings, kept per set of mods
 * and shown against what each game was given: engine keys, widgets turned
 * on or off, widget settings, keybinds, hotkeys and blueprints. Each set
 * folds what you pick into your own settings, or is put back to what its
 * last launch had. Nothing a mod wrote crosses as bytes: every file goes
 * through modlobby's own readers and writers; a text-valued engine key --
 * a path, an address -- is shown but never folded, and a widget setting
 * that is text -- chat history, players' names -- is neither.
 *
 * A set is one line, its changes counted, until it is opened.
 */
export function ModdedGamesRows() {
	const [sets, { mutate }] = createResource(async () => {
		try {
			return await api.modSettings()
		} catch (error) {
			pushNotice('warning', describeError(error))
			return []
		}
	})
	/** The sets opened, by id: a fold-in hands back new sets, and those stay open. */
	const [opened, setOpened] = createSignal<ReadonlySet<string>>(new Set())
	function toggle(id: string, open: boolean) {
		const next = new Set(opened())
		if (open) next.add(id)
		else next.delete(id)
		setOpened(next)
	}
	return (
		<Show when={!sets.loading}>
			<Row>
				<button
					type='button'
					title="The folder modlobby keeps each set's settings in"
					onClick={() => void openFolder()}
				>
					Open folder
				</button>
				<Show when={(sets() ?? []).length > 0}>
					<p class='muted'>
						What each game changed of your settings. It stays with that game or
						its mods until you fold it into your own.
					</p>
				</Show>
			</Row>
			<For
				each={sets() ?? []}
				fallback={
					<Row>
						<p class='muted'>
							No game in the sandbox has left settings behind yet. Settings
							changed inside another game or a modded game are kept with it and
							listed here.
						</p>
					</Row>
				}
			>
				{(set) => (
					<ModSet
						set={set}
						open={opened().has(set.id)}
						onToggle={(open) => toggle(set.id, open)}
						onChanged={mutate}
					/>
				)}
			</For>
		</Show>
	)
}

/** The settings folder, or one set's in it, for editing the files by hand. */
async function openFolder(id?: string) {
	try {
		await api.openModSettingsDir(id)
	} catch (error) {
		pushNotice('warning', describeError(error))
	}
}

/** Which kinds a set has changes of: the ones worth a checkbox. */
function changed(set: ModSetView): FoldKinds {
	return {
		engine: set.engine.length > 0,
		widgets: set.widgets.length > 0,
		settings: set.settings.length > 0,
		keybinds: set.keybinds !== null,
		hotkeys: set.hotkeys !== null,
		blueprints: set.blueprints !== null,
	}
}

const KINDS: readonly [keyof FoldKinds, string][] = [
	['engine', 'Engine settings'],
	['widgets', 'Widgets on or off'],
	['settings', 'Widget settings'],
	['keybinds', 'Keybinds'],
	['hotkeys', 'Hotkeys'],
	['blueprints', 'Blueprints'],
]

/** How many of each kind changed, for the one line a closed set is. */
function counted(set: ModSetView): string {
	const some = (count: number, one: string) =>
		count > 0 ? [`${count} ${one}${count === 1 ? '' : 's'}`] : []
	const parts = [
		...some(set.engine.length, 'engine setting'),
		...some(set.widgets.length, 'widget'),
		...some(set.settings.length + set.settingsMore, 'widget setting'),
		...(set.keybinds ? ['keybinds'] : []),
		...(set.hotkeys ? ['hotkeys'] : []),
		...(set.blueprints ? ['blueprints'] : []),
	]
	return parts.length > 0 ? parts.join(', ') : 'nothing changed'
}

/** A repository, or a mod loaded by name alone, as text. */
const nameOf = (repo: string) => repo.replace(/^name:/, '')

/** One set of mods: its changes since the last fold-in, and the two ways out. */
function ModSet(props: {
	set: ModSetView
	open: boolean
	onToggle: (open: boolean) => void
	onChanged: (sets: ModSetView[]) => void
}) {
	const has = () => changed(props.set)
	const anything = () => Object.values(has()).some(Boolean)
	const [wanted, setWanted] = createStore<FoldKinds>(changed(props.set))
	const [busy, setBusy] = createSignal(false)
	const asked = (): FoldKinds => ({
		engine: wanted.engine && has().engine,
		widgets: wanted.widgets && has().widgets,
		settings: wanted.settings && has().settings,
		keybinds: wanted.keybinds && has().keybinds,
		hotkeys: wanted.hotkeys && has().hotkeys,
		blueprints: wanted.blueprints && has().blueprints,
	})

	async function run(ask: () => Promise<ModSetView[]>) {
		setBusy(true)
		try {
			props.onChanged(await ask())
		} catch (error) {
			pushNotice('warning', describeError(error))
		} finally {
			setBusy(false)
		}
	}

	return (
		<Row class='mod-set-row'>
			<details
				class='mod-set'
				open={props.open}
				onToggle={(event) => props.onToggle(event.currentTarget.open)}
			>
				<summary>
					<Glyph id='act-expand' />
					<span class='mod-set-name'>
						<Show when={props.set.game}>
							{(game) => <span class='mod-set-game'>{game()}</span>}
						</Show>
						<For each={props.set.repos}>
							{(repo) => <span class='mod-set-repo'>{nameOf(repo)}</span>}
						</For>
					</span>
					<span class='mod-set-count muted'>{counted(props.set)}</span>
					<span class='mod-set-age muted'>{age(props.set.at)}</span>
				</summary>
				<div class='mod-set-head'>
					<For
						each={props.set.repos.filter((repo) => !repo.startsWith('name:'))}
					>
						{(repo) => <Repo repo={repo} />}
					</For>
					<Show when={props.set.order.length > 1}>
						<span class='muted'>loaded as {props.set.order.join(', ')}</span>
					</Show>
					<button
						type='button'
						title='after/ is what the next game of this set starts from; before/ is what its first game was given. A file modlobby cannot read is left out, never run.'
						onClick={() => void openFolder(props.set.id)}
					>
						Open folder
					</button>
					<Show when={props.set.game}>
						{(game) => (
							<button
								type='button'
								title='From its next game on, with the same access as modlobby: for a game the sandbox refuses or breaks. Settings › Mods lists it, with Revoke.'
								onClick={() => void runOutside(game())}
							>
								Run outside the sandbox
							</button>
						)}
					</Show>
				</div>
				<Show
					when={anything()}
					fallback={<p class='muted'>Nothing changed in the last game.</p>}
				>
					<ul class='mod-set-changes'>
						<Show when={has().engine}>
							<li>
								Engine
								<ul>
									<For each={props.set.engine}>
										{(change) => <Change change={change} />}
									</For>
								</ul>
							</li>
						</Show>
						<Show when={has().widgets}>
							<li>
								Widgets
								<ul>
									<For each={props.set.widgets}>
										{(widget) => (
											<li>
												{widget.widget}: {widget.on ? 'off → on' : 'on → off'}
											</li>
										)}
									</For>
								</ul>
							</li>
						</Show>
						<Show when={has().settings}>
							<li>
								Widget settings
								<ul>
									<For each={props.set.settings}>
										{(setting) => (
											<li>
												{setting.widget} · {setting.key}:{' '}
												{setting.before ?? '—'} → {setting.after}
											</li>
										)}
									</For>
									<Show when={props.set.settingsMore > 0}>
										<li class='muted'>and {props.set.settingsMore} more</li>
									</Show>
								</ul>
							</li>
						</Show>
						<Lines label='Keybinds' change={props.set.keybinds} />
						<Lines label='Hotkeys' change={props.set.hotkeys} />
						<Lines label='Blueprints' change={props.set.blueprints} />
					</ul>
					<Show when={has().widgets || has().settings}>
						<p class='muted'>
							Chat history, players' names and any widget setting that is text
							stay with this set of mods.
						</p>
					</Show>
					<div class='mod-set-fold'>
						<For each={KINDS.filter(([kind]) => has()[kind])}>
							{([kind, label]) => (
								<label class='row'>
									<input
										type='checkbox'
										checked={wanted[kind]}
										onChange={(e) => setWanted(kind, e.currentTarget.checked)}
									/>
									{label}
								</label>
							)}
						</For>
						<button
							type='button'
							class='primary'
							disabled={busy() || !Object.values(asked()).some(Boolean)}
							title='Write the chosen kinds into your own settings'
							onClick={() =>
								void run(() => api.foldInModSettings(props.set.id, asked()))
							}
						>
							Fold in
						</button>
						<button
							type='button'
							disabled={busy()}
							title="Forget what this set's games changed; its next game starts from your own settings"
							onClick={() =>
								void run(() => api.discardModSettings(props.set.id))
							}
						>
							Discard
						</button>
					</div>
				</Show>
			</details>
		</Row>
	)
}

/**
 * A file's lines the games added and removed, as they would land in yours:
 * a binding is an action at a key press, so each is shown before it folds.
 */
function Lines(props: { label: string; change: TextChange | null }) {
	return (
		<Show when={props.change}>
			{(change) => (
				<li>
					{props.label}
					<ul>
						<For each={change().added}>{(line) => <li>+ {line}</li>}</For>
						<For each={change().removed}>{(line) => <li>− {line}</li>}</For>
						<Show when={change().more > 0}>
							<li class='muted'>and {change().more} more</li>
						</Show>
					</ul>
				</li>
			)}
		</Show>
	)
}

/** The way to a repository on GitHub. */
function Repo(props: { repo: string }) {
	return (
		<button
			type='button'
			class='mod-link'
			title={`${props.repo} on GitHub`}
			onClick={() => void openExternal(`https://github.com/${props.repo}`)}
		>
			{props.repo.split('/')[1] ?? props.repo}
			<Glyph id='act-external' />
		</button>
	)
}

/**
 * One key's change. A text value is shown and never folded: it could be
 * a path or an address, so it is yours to set by hand if you want it.
 */
function Change(props: { change: KeyChange }) {
	return (
		<li
			class={props.change.plain ? undefined : 'by-hand'}
			title={
				props.change.plain
					? undefined
					: 'A text value could be a path or an address: not folded in'
			}
		>
			{props.change.key}: {props.change.before ?? '—'} → {props.change.after}
			<Show when={!props.change.plain}>
				<span class='muted'> set by hand</span>
			</Show>
		</li>
	)
}
