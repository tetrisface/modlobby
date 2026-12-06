import { Show, createEffect, createSignal, onCleanup } from 'solid-js'
import { Portal } from 'solid-js/web'
import { Thinking } from '../components/Thinking'
import { dismiss } from '../components/dismiss'

/** Where a played game can be loaded. */
export type LoadTarget = 'lobby' | 'skirmish' | 'preset'

/**
 * Load, and the places a game can be loaded into, asked the way Host battle
 * asks where to host.
 *
 * The menu is drawn over the page at the button rather than inside the list,
 * so no row near the bottom cuts it off or makes the list scroll; it opens
 * upward when there is no room below. A scroll moves the button away from it,
 * so a scroll closes it, as a press outside it or Escape does.
 */
export function LoadClear(props: {
	/** A load of this game is under way. */
	loading: boolean
	/** Another one is: one at a time. */
	disabled: boolean
	/** Why the BAR lobby cannot take it, or `null` when it can. */
	noLobby: string | null
	onLoad: (target: LoadTarget) => void
}) {
	const [at, setAt] = createSignal<DOMRect | null>(null)
	const close = () => setAt(null)
	let menu: HTMLDivElement | undefined

	createEffect(() => {
		if (at() === null) return
		dismiss(() => menu, close)
		document.addEventListener('scroll', close, true)
		window.addEventListener('resize', close)
		onCleanup(() => {
			document.removeEventListener('scroll', close, true)
			window.removeEventListener('resize', close)
		})
	})

	const place = (rect: DOMRect) => {
		const below = rect.bottom < window.innerHeight * 0.6
		return {
			right: `${window.innerWidth - rect.right}px`,
			top: below ? `${rect.bottom + 4}px` : 'auto',
			bottom: below ? 'auto' : `${window.innerHeight - rect.top + 4}px`,
		}
	}

	const choose = (target: LoadTarget) => {
		close()
		props.onLoad(target)
	}

	return (
		<>
			<button
				type='button'
				class='load-button'
				classList={{ on: at() !== null }}
				aria-expanded={at() !== null}
				aria-busy={props.loading}
				disabled={props.disabled || props.loading}
				title='Load this game’s settings into a lobby, or keep them as a preset'
				// Its own press is not a press outside the menu: it toggles.
				on:pointerdown={(event) => event.stopPropagation()}
				onClick={(event) =>
					setAt(at() ? null : event.currentTarget.getBoundingClientRect())
				}
			>
				<Show when={props.loading} fallback='Load'>
					<Thinking title='loading the game' />
				</Show>
			</button>
			<Show when={at()}>
				{(rect) => (
					<Portal>
						<div
							ref={menu}
							class='popover host-menu load-menu'
							style={place(rect())}
							// The panel under it closes on a press outside its card.
							onMouseDown={(event) => event.stopPropagation()}
						>
							<button
								type='button'
								disabled={props.noLobby !== null}
								title={
									props.noLobby ??
									'Its settings, as loading a preset sends them'
								}
								onClick={() => choose('lobby')}
							>
								to BAR lobby
							</button>
							<button
								type='button'
								title='Into the skirmish, opened if it is not'
								onClick={() => choose('skirmish')}
							>
								to skirmish lobby
							</button>
							<button
								type='button'
								title='Kept under a name, with the other presets'
								onClick={() => choose('preset')}
							>
								to preset
							</button>
						</div>
					</Portal>
				)}
			</Show>
		</>
	)
}
