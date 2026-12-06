import { For, Show, createSignal, onMount } from 'solid-js'
import type { SetStoreFunction } from 'solid-js/store'
import { Select } from '../components/Select'
import { Row } from '../components/SettingRow'
import type { Settings } from '../ipc/bindings/Settings'
import type { Trusted } from '../ipc/bindings/Trusted'
import { loadSandboxReason, sandboxReason } from '../store/sandbox'

/** How an entry's reach reads: the commit it is for, or the branch it follows. */
export const reachWords = (entry: Trusted): string =>
	entry.commit ? entry.commit.slice(0, 7) : 'any commit on its default branch'

const REPO = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/

/**
 * Whose mods may run: the repositories allowed from the Mods tab's card or
 * here by hand, each sandboxed unless switched off, and whether trust is
 * given a commit at a time. Revoking one makes its lobbies ask again.
 */
export function ModsTrustRows(props: {
	draft: Settings
	setDraft: SetStoreFunction<Settings>
}) {
	const [repo, setRepo] = createSignal('')
	const valid = () => REPO.test(repo().trim())
	onMount(() => void loadSandboxReason())

	function add() {
		if (!valid()) return
		props.setDraft('mods', 'trusted', (all) => [
			...all,
			{
				repo: repo().trim(),
				commit: null,
				sandboxed: true,
				since: new Date().toISOString(),
			},
		])
		setRepo('')
	}

	return (
		<>
			<Show when={sandboxReason()}>
				{(reason) => (
					<Row>
						<p class='muted'>
							This machine has no sandbox ({reason()}): games other than BAR run
							with your own access.
						</p>
					</Row>
				)}
			</Show>
			<Show when={sandboxReason() === null}>
				<Row>
					<label class='row'>
						<input
							type='checkbox'
							checked={props.draft.mods.sandboxBar}
							onChange={(e) =>
								props.setDraft('mods', 'sandboxBar', e.currentTarget.checked)
							}
						/>
						Run BAR in the sandbox too
					</label>
					<p class='muted'>
						BAR keeps its settings, replays and widgets where they are. Paste
						into chat and BAR's restart after some options changes do not work
						inside.
					</p>
				</Row>
			</Show>
			<For each={props.draft.mods.openGames}>
				{(entry, index) => (
					<Row>
						<div class='open-game'>
							<span class='open-game-name'>{entry.label}</span>
							<span class='muted'>
								runs outside the sandbox, with the same access as modlobby
							</span>
							<button
								type='button'
								class='link'
								onClick={() =>
									props.setDraft('mods', 'openGames', (all) =>
										all.filter((_, at) => at !== index()),
									)
								}
							>
								Revoke
							</button>
						</div>
					</Row>
				)}
			</For>
			<Row>
				<label class='row'>
					<input
						type='checkbox'
						checked={props.draft.mods.perCommit}
						onChange={(e) =>
							props.setDraft('mods', 'perCommit', e.currentTarget.checked)
						}
					/>
					Trust per commit
				</label>
				<p class='muted'>
					A repository you allowed asks again at each new commit.
				</p>
			</Row>
			<For
				each={props.draft.mods.trusted}
				fallback={
					<Row>
						<p class='muted'>
							No repositories allowed yet. A lobby's mods ask in its Mods tab,
							and what you allow there is kept here.
						</p>
					</Row>
				}
			>
				{(entry, index) => (
					<Row>
						<div class='mod-trust'>
							<span class='mod-trust-repo'>{entry.repo}</span>
							<span class='muted'>{reachWords(entry)}</span>
							<label>
								Sandbox
								<Select
									value={entry.sandboxed ? 'on' : 'off'}
									onChange={(e) =>
										props.setDraft(
											'mods',
											'trusted',
											index(),
											'sandboxed',
											e.currentTarget.value === 'on',
										)
									}
								>
									<option value='on'>On</option>
									<option value='off'>Off — same access as modlobby</option>
								</Select>
							</label>
							<button
								type='button'
								class='link'
								onClick={() =>
									props.setDraft('mods', 'trusted', (all) =>
										all.filter((_, at) => at !== index()),
									)
								}
							>
								Revoke
							</button>
							<Show when={!entry.sandboxed}>
								<p class='mod-trust-warning'>
									Mod code from this repository runs outside the sandbox, with
									the same access as modlobby. Only for mods you have read.
								</p>
							</Show>
						</div>
					</Row>
				)}
			</For>
			<Row>
				<div class='mods-trust-add'>
					<input
						value={repo()}
						placeholder='owner/repo'
						aria-label='Allow a repository'
						onInput={(e) => setRepo(e.currentTarget.value)}
						onKeyDown={(e) => {
							if (e.key === 'Enter') add()
						}}
					/>
					<button type='button' disabled={!valid()} onClick={add}>
						Allow a repository
					</button>
				</div>
				<p class='muted'>
					Allowed by hand, sandboxed, at any commit on its default branch.
				</p>
			</Row>
		</>
	)
}
