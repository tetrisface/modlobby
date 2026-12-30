import { Show } from 'solid-js'
import type { WatchStep } from '../lib/watch'
import { EngineButton } from './EngineButton'
import { SyncIcon } from './icons'

/**
 * Watch, which on its way is its own progress bar: the same box, filling
 * left to right, so the row holds still as it turns into one.
 */
export function WatchButton(props: {
	step: WatchStep | null
	disabled: boolean
	onClick: () => void
}) {
	const fill = () => `${Math.round((props.step?.fraction ?? 0) * 100)}%`
	return (
		<EngineButton
			class='watch-button'
			verb='watch'
			starts={props.step === null}
			classList={{ watching: props.step !== null }}
			disabled={props.disabled}
			title={props.step?.title}
			style={{ '--fill': fill() }}
			onClick={() => props.onClick()}
		>
			<Show when={props.step} fallback='Watch'>
				{(step) => (
					<>
						<SyncIcon fraction={null} running label={step().title} />
						<span class='watch-step'>{step().label}</span>
					</>
				)}
			</Show>
		</EngineButton>
	)
}
