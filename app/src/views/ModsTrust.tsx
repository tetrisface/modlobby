import { For, Index, Show, createMemo, createSignal, onMount } from 'solid-js'
import type { SetStoreFunction } from 'solid-js/store'
import { Segmented } from '../components/Segmented'
import { Row } from '../components/SettingRow'
import type { Settings } from '../ipc/bindings/Settings'
import type { Trusted } from '../ipc/bindings/Trusted'
import { loadSandboxReason, sandboxReason } from '../store/sandbox'

const REPO = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/

const COMMITS = [
	{
		value: 'any',
		label: 'Any commit',
		title: 'Every commit runs once the repository is allowed',
	},
	{
		value: 'per',
		label: 'Per commit',
		title: "Each new commit asks in a lobby's Mods tab",
	},
] as const
type Commits = (typeof COMMITS)[number]['value']

const SANDBOX = [
	{
		value: 'in',
		label: 'Sandboxed',
		title: "Its games run inside modlobby's sandbox",
	},
	{
		value: 'out',
		label: 'Unprotected',
		title: 'Its games run with the same access as modlobby',
	},
] as const
type Sandbox = (typeof SANDBOX)[number]['value']

/** GitHub reads names without case; so does the list. */
const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

const short = (commit: string) => commit.slice(0, 7)

/** What a repository allowed whole trusts, and the commit it was allowed at. */
const wholeWords = (entry: Trusted | undefined) =>
	`${entry?.allowedAt ? `Allowed at ${short(entry.allowedAt)}.` : 'Allowed by hand.'} Anyone who can push to it changes what runs.`

const perCommitWords = (commits: number) =>
	commits > 0
		? "Each new commit asks in a lobby's Mods tab."
		: "No commit allowed yet: a lobby's Mods tab asks at each new one."

/**
 * One repository as the table shows it, by places in the trust list: its
 * own entry, where it has one, and the commits allowed one at a time.
 */
type Repository = { repo: string; whole?: number; commits: number[] }

/** The list by repository, in the order each first appears. */
function byRepository(trusted: readonly Trusted[]): Repository[] {
	const found: Repository[] = []
	trusted.forEach((entry, at) => {
		let repository = found.find((held) => same(held.repo, entry.repo))
		if (!repository) {
			repository = { repo: entry.repo, commits: [] }
			found.push(repository)
		}
		if (entry.commit) repository.commits.push(at)
		else repository.whole ??= at
	})
	return found
}

/**
 * `trusted` with `repo` asked about a commit at a time, or allowed whole.
 * Turned per commit, the commit it was allowed at stays allowed: it ran
 * already, and only the commits to come ask.
 */
function choosePerCommit(
	trusted: readonly Trusted[],
	repo: string,
	perCommit: boolean,
	now: string,
): Trusted[] {
	const at = trusted.findIndex(
		(entry) => !entry.commit && same(entry.repo, repo),
	)
	if (at < 0) {
		const whole = { repo, commit: null, perCommit, sandboxed: true, since: now }
		return [...trusted, whole]
	}
	const whole = trusted[at]!
	const changed = trusted.map((entry, index) =>
		index === at ? { ...entry, perCommit } : entry,
	)
	const kept = whole.allowedAt
	const listed = (commit: string) =>
		trusted.some(
			(entry) =>
				same(entry.repo, repo) && entry.commit && same(entry.commit, commit),
		)
	if (!perCommit || !kept || listed(kept)) return changed
	return [
		...changed,
		{
			repo: whole.repo,
			commit: kept,
			perCommit: false,
			sandboxed: whole.sandboxed,
			since: whole.since,
		},
	]
}

/**
 * Whose mods may run, as a table: the default for repositories still to be
 * allowed, then each repository allowed from a lobby's Mods tab or here,
 * with its choice of commits and its sandbox, then a row to allow one by
 * hand. Revoking one makes its lobbies ask again.
 */
export function ModsTrustRows(props: {
	draft: Settings
	setDraft: SetStoreFunction<Settings>
}) {
	onMount(() => void loadSandboxReason())
	const repositories = createMemo(() => byRepository(props.draft.mods.trusted))
	const change = (to: (all: readonly Trusted[]) => Trusted[]) =>
		props.setDraft('mods', 'trusted', (all) => to(all))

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
			<div class='mod-trust-table'>
				<Row class='mod-trust'>
					<div class='mod-trust-line'>
						<span class='mod-trust-name'>New repositories start at</span>
						<div class='mod-trust-commits'>
							<Segmented
								label='New repositories start at'
								value={props.draft.mods.newPerCommit ? 'per' : 'any'}
								options={COMMITS}
								onChange={(value) =>
									props.setDraft('mods', 'newPerCommit', value === 'per')
								}
							/>
						</div>
					</div>
					<p class='muted'>
						Repositories already listed keep their own choice.
					</p>
				</Row>
				<Index
					each={repositories()}
					fallback={
						<Row class='mod-trust'>
							<p class='muted'>
								No repositories allowed yet. A lobby's Mods tab asks for its
								mods, and what you allow there is kept here.
							</p>
						</Row>
					}
				>
					{(repository) => (
						<RepositoryRow
							repository={repository()}
							trusted={props.draft.mods.trusted}
							setDraft={props.setDraft}
							change={change}
						/>
					)}
				</Index>
				<AddRow
					trusted={props.draft.mods.trusted}
					newPerCommit={props.draft.mods.newPerCommit}
					add={(entry) => change((all) => [...all, entry])}
				/>
			</div>
		</>
	)
}

/**
 * A repository: its choice of commits, its sandbox while it is allowed
 * whole, and a line for each commit allowed one at a time.
 */
function RepositoryRow(props: {
	repository: Repository
	trusted: readonly Trusted[]
	setDraft: SetStoreFunction<Settings>
	change: (to: (all: readonly Trusted[]) => Trusted[]) => void
}) {
	const repo = () => props.repository.repo
	const whole = () => {
		const at = props.repository.whole
		return at === undefined ? undefined : props.trusted[at]
	}
	const perCommit = () => whole()?.perCommit ?? true
	return (
		<Row class='mod-trust'>
			<div class='mod-trust-line'>
				<span class='mod-trust-name mod-trust-repo'>{repo()}</span>
				<div class='mod-trust-commits'>
					<Segmented
						label={`Commits of ${repo()}`}
						value={perCommit() ? 'per' : 'any'}
						options={COMMITS}
						onChange={(value) =>
							props.change((all) =>
								choosePerCommit(
									all,
									repo(),
									value === 'per',
									new Date().toISOString(),
								),
							)
						}
					/>
				</div>
				{/* Allowed whole: the repository has an entry of its own. */}
				<Show when={!perCommit()}>
					<div class='mod-trust-sandbox'>
						<Segmented
							label={`Sandbox of ${repo()}`}
							value={whole()?.sandboxed ? 'in' : 'out'}
							options={SANDBOX}
							onChange={(value) =>
								props.setDraft(
									'mods',
									'trusted',
									props.repository.whole!,
									'sandboxed',
									value === 'in',
								)
							}
						/>
					</div>
				</Show>
				<button
					type='button'
					class='link mod-trust-action'
					onClick={() =>
						props.change((all) =>
							all.filter((entry) => !same(entry.repo, repo())),
						)
					}
				>
					Revoke
				</button>
			</div>
			<p class='muted'>
				{perCommit()
					? perCommitWords(props.repository.commits.length)
					: wholeWords(whole())}
			</p>
			<Show when={!perCommit() && whole()?.sandboxed === false}>
				<p class='mod-trust-warning'>
					Every new commit runs outside the sandbox, with the same access as
					modlobby, read or not.
				</p>
			</Show>
			<Index each={props.repository.commits}>
				{(at) => {
					const entry = () => props.trusted[at()]!
					return (
						<>
							<div class='mod-trust-line mod-trust-commit'>
								<span class='mod-trust-name'>
									<span class='mod-trust-hash'>
										{short(entry().commit ?? '')}
									</span>{' '}
									<span class='muted'>
										allowed {entry().since.slice(0, 10)}
									</span>
								</span>
								<div class='mod-trust-sandbox'>
									<Segmented
										label={`Sandbox of ${repo()} at ${short(entry().commit ?? '')}`}
										value={entry().sandboxed ? 'in' : 'out'}
										options={SANDBOX}
										onChange={(value) =>
											props.setDraft(
												'mods',
												'trusted',
												at(),
												'sandboxed',
												value === 'in',
											)
										}
									/>
								</div>
								<button
									type='button'
									class='link mod-trust-action'
									onClick={() =>
										props.change((all) =>
											all.filter((_, index) => index !== at()),
										)
									}
								>
									Revoke
								</button>
							</div>
							<Show when={!entry().sandboxed}>
								<p class='mod-trust-warning'>
									This commit runs outside the sandbox, with the same access as
									modlobby. Only for mods you have read.
								</p>
							</Show>
						</>
					)
				}}
			</Index>
		</Row>
	)
}

/**
 * The table's last row: a repository typed by hand, with the choices its
 * row will have, preset from the default, and what it will say once
 * allowed. Allow stays greyed, saying why, until the name is one to allow.
 */
function AddRow(props: {
	trusted: readonly Trusted[]
	newPerCommit: boolean
	add: (entry: Trusted) => void
}) {
	const [repo, setRepo] = createSignal('')
	/** The row's own choice; until there is one, the default's. */
	const [commits, setCommits] = createSignal<Commits>()
	const [sandbox, setSandbox] = createSignal<Sandbox>('in')
	const chosen = () => commits() ?? (props.newPerCommit ? 'per' : 'any')
	const name = () => repo().trim()
	const refusal = () => {
		if (!REPO.test(name())) return 'Type it as GitHub names it: owner/repo'
		if (props.trusted.some((entry) => same(entry.repo, name())))
			return `${name()} is listed already`
		return undefined
	}

	function add() {
		if (refusal()) return
		const perCommit = chosen() === 'per'
		props.add({
			repo: name(),
			commit: null,
			perCommit,
			sandboxed: perCommit || sandbox() === 'in',
			since: new Date().toISOString(),
		})
		setRepo('')
		setCommits(undefined)
		setSandbox('in')
	}

	return (
		<Row class='mod-trust mods-trust-add'>
			<div class='mod-trust-line'>
				<input
					class='mod-trust-name'
					value={repo()}
					placeholder='owner/repo'
					aria-label='Allow a repository'
					onInput={(e) => setRepo(e.currentTarget.value)}
					onKeyDown={(e) => {
						if (e.key === 'Enter') add()
					}}
				/>
				<div class='mod-trust-commits'>
					<Segmented
						label='Commits of the repository to allow'
						value={chosen()}
						options={COMMITS}
						onChange={setCommits}
					/>
				</div>
				<Show when={chosen() === 'any'}>
					<div class='mod-trust-sandbox'>
						<Segmented
							label='Sandbox of the repository to allow'
							value={sandbox()}
							options={SANDBOX}
							onChange={setSandbox}
						/>
					</div>
				</Show>
				<button
					type='button'
					class='mod-trust-action'
					disabled={refusal() !== undefined}
					title={refusal()}
					onClick={add}
				>
					Allow
				</button>
			</div>
			<p class='muted'>
				{chosen() === 'per' ? perCommitWords(0) : wholeWords(undefined)}
			</p>
			<Show when={chosen() === 'any' && sandbox() === 'out'}>
				<p class='mod-trust-warning'>
					Every new commit runs outside the sandbox, with the same access as
					modlobby, read or not.
				</p>
			</Show>
		</Row>
	)
}
