import { For, Show, createEffect, createSignal } from 'solid-js'
import { Portal } from 'solid-js/web'
import type { ClearSetup } from '../ipc/bindings/ClearSetup'
import type { ModOption } from '../ipc/bindings/ModOption'
import { setupLines, setupSummary, tweakLines } from '../lib/hardest'

/** Its distance from the pointer and from the window's edges. */
const GAP = 16

/**
 * What a listed clear was played with, beside the pointer on its row: the
 * opponent, then every setting off a default, those a load sets first, then
 * every tweak in the same columns: its slot, its name and size, the slot's
 * default. A tweak's contents are never listed.
 *
 * Drawn over the page, as the load menu is, so the list's scroll does not
 * cut it off; on whichever side of the pointer it fits, as the battle list's
 * room card is.
 */
export function ClearSetupCard(props: {
	setup: ClearSetup
	catalogue: readonly ModOption[]
	/** The service's name for the opponent: Raptors, Scavengers or Barbarian. */
	mode: string
	/** The row's top. */
	top: number
	/** The pointer's x. */
	x: number
}) {
	const lines = () => setupLines(props.setup, props.catalogue)
	const tweaks = () => tweakLines(props.setup, props.catalogue)
	// Measured once drawn: it is as wide as its longest line and as tall as
	// its lines.
	let card: HTMLElement | undefined
	const [size, setSize] = createSignal({ width: 0, height: 0 })
	createEffect(() => {
		lines()
		setSize({
			width: card?.offsetWidth ?? 0,
			height: card?.offsetHeight ?? 0,
		})
	})
	const left = () => {
		const right = props.x + GAP
		const width = size().width
		if (right + width <= window.innerWidth - GAP) return right
		return Math.max(GAP, props.x - GAP - width)
	}
	const top = () =>
		Math.max(GAP, Math.min(props.top, window.innerHeight - GAP - size().height))

	return (
		<Portal>
			<aside
				ref={card}
				class='occupants clear-setup'
				style={{ top: `${top()}px`, left: `${left()}px` }}
			>
				<Show when={setupSummary(props.setup, props.mode)}>
					{(summary) => <div class='occupants-head'>{summary()}</div>}
				</Show>
				<Show when={lines().length === 0}>
					<div class='muted'>
						{props.setup.customTweaks && props.setup.tweaks.length === 0
							? 'Every other setting at BAR’s default'
							: 'Every setting at BAR’s default'}
					</div>
				</Show>
				{/* One grid, so the tweaks' columns line up with the settings'. */}
				<Show when={lines().length > 0 || tweaks().length > 0}>
					<div class='clear-setup-lines'>
						<Show when={lines().length > 0}>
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
						</Show>
						<Show when={tweaks().length > 0}>
							<div class='occupants-head clear-setup-tweak'>
								<span>Tweaks</span>
								<span />
								<span>Default</span>
							</div>
							<For each={tweaks()}>
								{(tweak) => (
									<div class='clear-setup-tweak'>
										<span>{tweak.name}</span>
										<span>
											<span classList={{ muted: tweak.tweak === null }}>
												{tweak.tweak ?? 'unnamed'}
											</span>{' '}
											<span class='muted'>{tweak.size}</span>
										</span>
										<span class='muted'>{tweak.note}</span>
									</div>
								)}
							</For>
						</Show>
					</div>
				</Show>
			</aside>
		</Portal>
	)
}
