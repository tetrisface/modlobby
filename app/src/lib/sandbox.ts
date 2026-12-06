import { api, describeError } from '../ipc/client'
import { pushNotice } from '../store/chat'
import { applySettings } from '../store/settings'

/**
 * Runs a game other than BAR outside the sandbox from now on, and holds
 * what the backend wrote: the settings page's next save starts from it.
 */
export async function runOutside(label: string) {
	try {
		applySettings(await api.runGameOutsideSandbox(label))
	} catch (error) {
		pushNotice('warning', describeError(error))
	}
}

/**
 * The sandbox refused a game other than BAR: said once, with the way on,
 * running that game outside the sandbox from now on (Settings › Mods lists
 * it, with Revoke). The player presses Play again after.
 */
export function offerRunOutside(label: string, text: string) {
	pushNotice('error', text, null, {
		label: `Run ${label} outside the sandbox`,
		run: () => void runOutside(label),
	})
}

/** A launch error the runtime has already told the view about, with its offer. */
export const refusedBySandbox = (error: unknown) =>
	(error as { code?: string } | null)?.code === 'sandboxRefused'
