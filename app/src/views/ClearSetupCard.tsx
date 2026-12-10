import { For, Show, createEffect, createSignal } from 'solid-js'
import { Portal } from 'solid-js/web'
import type { ClearSetup } from '../ipc/bindings/ClearSetup'
import type { ModOption } from '../ipc/bindings/ModOption'
import { setupLines, setupSummary } from '../lib/hardest'

/** The card's width in pixels, as `.clear-setup` sets it. */
const WIDTH = 384
/** Its distance from the pointer and from the window's edges. */
const GAP = 16

/**
 * What a listed clear was played with, beside the pointer on its row: the
 * opponent, then every setting off a default, those a load sets first, then
 * every tweak by its name and size. A tweak's contents are never listed.
 *
 * Drawn over the page, as the load menu is, so the list's scroll does not
 * cut it off; on whichever side of the pointer it fits, as the battle list's
 * room card is.
 */
export function ClearSetupCard(props: {
	setup: ClearSetup
	catalogue: readonly ModOption[]
	/** The row's top. */
	top: number
	/** The pointer's x. */
	x: number
}) {
	const lines = () => setupLines(props.setup, props.catalogue)
	// Measured once drawn: a long value wraps, so its lines are not one height.
	let card: HTMLElement | undefined
	const [height, setHeight] = createSignal(0)
	createEffect(() => {
		lines()
		setHeight(card?.offsetHeight ?? 0)
	})
	const left = () => {
		const right = props.x + GAP
		if (right + WIDTH <= window.innerWidth - GAP) return right
		return Math.max(GAP, props.x - GAP - WIDTH)
	}
	const top = () =>
		Math.max(GAP, Math.min(props.top, window.innerHeight - GAP - height()))

	return (
		<Portal>
			<aside
				ref={card}
				class='occupants clear-setup'
				style={{ top: `${top()}px`, left: `${left()}px` }}
			>
				<Show when={setupSummary(props.setup)}>
					{(summary) => <div class='occupants-head'>{summary()}</div>}
				</Show>
				<Show
					when={lines().length > 0}
					fallback={
						<div class='muted'>
							{props.setup.customTweaks && props.setup.tweaks.length === 0
								? 'Every other setting at BAR’s default'
								: 'Every setting at BAR’s default'}
						</div>
					}
				>
					<div class='clear-setup-lines'>
						<div class='occupants-head'>
							<span />
							<span />
							<span>Default</span>
						</div>
						<For each={lines()}>
							{(line) => (
								<div classList={{ muted: !line.set }}>
									<span>{line.name}</span>
									<span>{line.value}</span>
									<span class='muted'>{line.note}</span>
								</div>
							)}
						</For>
					</div>
				</Show>
				<Show when={props.setup.tweaks.length > 0}>
					<div class='occupants-head'>Tweaks</div>
					<div class='clear-setup-lines'>
						<For each={props.setup.tweaks}>
							{(tweak) => (
								<div>
									<span classList={{ muted: tweak.name === null }}>
										{tweak.name ?? 'unnamed'}
									</span>
									<span>{(tweak.bytes / 1024).toFixed(1)} KB</span>
									<span class='muted'>{tweak.slot}</span>
								</div>
							)}
						</For>
					</div>
				</Show>
			</aside>
		</Portal>
	)
}
