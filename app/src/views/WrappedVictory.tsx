import {
	type JSX,
	Match,
	Show,
	Switch,
	createEffect,
	createMemo,
	createSignal,
} from 'solid-js'
import { dismiss } from '../components/dismiss'
import { Glyph } from '../components/icons'
import { api, describeError } from '../ipc/client'
import { type Clip, clipId, clipVideo } from '../lib/wrapped/clip'
import type { Quality, Ways } from '../lib/wrapped/encoding'
import { musicFile } from '../lib/wrapped/music'
import { type ClipOrder, saveClip } from '../lib/wrapped/save'
import { pushNotice } from '../store/chat'
import {
	type Saving,
	cancelSave,
	save,
	saving,
	savingOf,
} from '../store/wrapped'
import { Player } from './WrappedFilm'

/**
 * One of the victories: what it was, which shows its details, under what the
 * film shows of it, where there is that.
 */
export function Victory(props: {
	clip: Clip | null
	player: string
	/** Names its video and its file. */
	battle: string
	ways: Ways | null
	chosen: boolean
	choose: () => void
	children: JSX.Element
}) {
	// A film made anew has the same shot, and what plays goes on.
	const clip = createMemo(() => props.clip, null, {
		equals: (a, b) => (a && clipId(a)) === (b && clipId(b)),
	})

	return (
		<div class='wr-victory'>
			<Show when={clip()} keyed>
				{(clip) => {
					const video = clipVideo(clip)
					return (
						<Player
							rests
							video={video}
							music={clip.from === undefined ? undefined : musicFile}
							label={props.battle}
							start={`Play video, ${props.battle}`}
							onPlay={() => props.choose()}
						/>
					)
				}}
			</Show>
			<button
				type='button'
				class='wr-choice'
				aria-pressed={props.chosen}
				onClick={() => props.choose()}
			>
				{props.children}
			</button>
			<Show when={clip()} keyed>
				{(clip) => (
					<Show when={props.ways}>
						{(ways) => (
							<Download
								clip={clip}
								player={props.player}
								battle={props.battle}
								ways={ways()}
							/>
						)}
					</Show>
				)}
			</Show>
		</div>
	)
}

/** An arrow whose menu saves the clip, and beside it how that goes. */
function Download(props: Omit<ClipOrder, 'way'> & { ways: Ways }) {
	const [open, setOpen] = createSignal(false)
	let root!: HTMLDivElement
	let arrow!: HTMLButtonElement
	/** Keys that were in the menu go on from its arrow. */
	function close() {
		if (root.contains(document.activeElement)) arrow.focus()
		setOpen(false)
	}
	createEffect(() => {
		if (open()) dismiss(() => root, close)
	})
	const id = clipId(props.clip)
	const busy = () => saving().phase === 'busy'

	function press(quality: Quality) {
		close()
		const { clip, player, ways } = props
		const name =
			quality === 'high' ? props.battle : `${props.battle} ${quality}`
		const order = { clip, player, battle: name, way: ways[quality] }
		void save(id, (progress, signal) => saveClip(order, progress, signal))
	}

	return (
		<div class='wr-download' ref={root}>
			<small role='status'>
				<SaveStatus of={id} />
				<Show when={savingOf(id).phase === 'busy'}>
					{' '}
					<button type='button' class='wr-link' onClick={cancelSave}>
						Cancel
					</button>
				</Show>
			</small>
			<button
				ref={arrow}
				type='button'
				aria-label={`Download video, ${props.battle}`}
				title={busy() ? 'A file is being saved' : 'Download video'}
				aria-haspopup='menu'
				aria-expanded={open()}
				disabled={busy()}
				onClick={() => setOpen(!open())}
			>
				<Glyph id='act-download' />
			</button>
			<Show when={open()}>
				<div class='popover wr-menu' role='menu'>
					<button type='button' role='menuitem' onClick={() => press('max')}>
						Download Max
					</button>
					<button type='button' role='menuitem' onClick={() => press('high')}>
						Download High Quality
					</button>
					<button
						type='button'
						role='menuitem'
						onClick={() => press('compressed')}
					>
						Download Compressed
					</button>
				</div>
			</Show>
		</div>
	)
}

async function showSaved() {
	try {
		await api.wrappedShowSaved()
	} catch (error) {
		pushNotice('warning', describeError(error))
	}
}

/** How the saving of the film or of a battle's clip goes, or went. */
export function SaveStatus(props: { of: string; children?: JSX.Element }) {
	const held = <P extends Saving['phase']>(phase: P) => {
		const now = savingOf(props.of)
		return now.phase === phase ? (now as Extract<Saving, { phase: P }>) : null
	}

	return (
		<Switch fallback={props.children}>
			<Match when={held('busy')}>
				{(now) => (
					<>
						Saving…
						<Show when={now().share !== null}>
							{' '}
							{Math.floor(now().share! * 100)}%
						</Show>
					</>
				)}
			</Match>
			<Match when={held('saved')}>
				{(now) => (
					<>
						<span title={now().path}>Saved.</span>{' '}
						<button
							type='button'
							class='wr-link'
							onClick={() => void showSaved()}
						>
							Show in folder
						</button>
					</>
				)}
			</Match>
			<Match when={held('failed')}>
				{(now) => <span title={now().reason}>Not saved: {now().reason}</span>}
			</Match>
		</Switch>
	)
}
