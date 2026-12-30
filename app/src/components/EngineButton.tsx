import {
	type JSX,
	Show,
	createEffect,
	createMemo,
	createSignal,
	splitProps,
} from 'solid-js'
import { describeError } from '../ipc/client'
import { pushNotice } from '../store/chat'
import { filming, goesOn, pauseGeneration, pausedFor } from '../store/wrapped'
import { PressAsk } from './PressAsk'

/**
 * The Wrapped generation takes the engine for an hour or more, and what it is
 * at starts again after a game. So while it goes on, whatever would bring the
 * engine up is asked about first: nobody is left to wonder why their film is
 * never finished.
 */
export const generating = () => filming().phase === 'busy'

/** What a press does, as its own button says it, and as the question does. */
const DOING = {
	'force start': 'Force starting',
	host: 'Hosting',
	join: 'Joining',
	play: 'Playing',
	'ready up': 'Getting ready',
	send: 'Sending this',
	spectate: 'Spectating the game',
	start: 'Starting',
	update: 'Updating',
	vote: 'Voting to start',
	'vote yes': 'Voting yes',
	watch: 'Watching a replay',
}
export type Verb = keyof typeof DOING

type Press = { verb: Verb; at: Element; run: () => unknown }
const [asked, setAsked] = createSignal<Press | null>(null)

/** An update's restart also comes between a paused one and its going on. */
const asks = (verb: Verb) =>
	generating() || (verb === 'update' && goesOn() !== null)

/**
 * Runs what a press on `at` does. While battles are filmed it is asked about
 * there first, and runs once the generation was paused for it.
 */
export function askFirst(verb: Verb, at: Element, run: () => unknown): unknown {
	if (!asks(verb)) return run()
	setAsked({ verb, at, run })
}

/** The question `askFirst` puts. Gone with the filming it is about. */
export function GenerationAsk() {
	createEffect(() => {
		const press = asked()
		if (press && !asks(press.verb)) setAsked(null)
	})
	return (
		<Show when={asked()} keyed>
			{(press) => <Question {...press} />}
		</Show>
	)
}

function Question({ verb, at, run }: Press) {
	const [what, yes] = generating()
		? [
				`${DOING[verb]} pauses the Wrapped generation.`,
				`Pause generation and ${verb}`,
			]
		: [
				'Updating restarts modlobby. The Wrapped generation goes on by itself after that.',
				'Update',
			]
	let withdrawn = false
	const close = () => {
		withdrawn = true
		setAsked(null)
	}
	async function act() {
		await pauseGeneration()
		try {
			await pausedFor(() => !withdrawn && run())
		} catch (error) {
			pushNotice('warning', describeError(error))
		}
	}
	return <PressAsk at={at} what={what} yes={yes} act={act} close={close} />
}

/**
 * A button that starts the engine, seats us in a game that will, hosts a
 * lobby for one, or restarts the app: `askFirst` hears of its press. `starts`
 * says when it does, for one that sometimes does something else.
 */
export function EngineButton(
	props: Omit<JSX.ButtonHTMLAttributes<HTMLButtonElement>, 'onClick'> & {
		verb: Verb
		starts?: boolean
		onClick: () => unknown
	},
) {
	const [own, button] = splitProps(props, ['verb', 'starts', 'onClick'])
	// A conditional prop makes a memo wherever it is read, and a press has no
	// owner to dispose one.
	const starts = createMemo(() => own.starts ?? true)
	return (
		<button
			{...button}
			onClick={(event) => {
				if (starts()) askFirst(own.verb, event.currentTarget, own.onClick)
				else own.onClick()
			}}
		/>
	)
}
