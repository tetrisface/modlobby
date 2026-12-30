import { createSignal } from 'solid-js'
import type { ServerEntry } from '../ipc/bindings/ServerEntry'
import type { Settings } from '../ipc/bindings/Settings'
import { api, describeError, errorCode } from '../ipc/client'
import { logsInAtStart, serverId } from '../lib/servers'
import { pushNotice } from './chat'
import { lobby } from './lobby'
import {
	allowUnencrypted,
	applySettings,
	serverLabel,
	settings,
} from './settings'

/**
 * BAR's server since 2026-10-17: it hangs up on `STLS` and listens on no TLS
 * port. Known, so the one setting that gets in is offered where the login
 * failed. For any other server a refused encryption could be somebody in
 * between, and the setting is left to Settings → Servers.
 */
export const BAR_UNENCRYPTED =
	'The BAR server no longer supports encrypted traffic.'

/** Whether `error` is BAR's own server refusing every encrypted way in. */
export function barRefusesEncryption(
	code: string | null,
	server: string,
): boolean {
	if (code !== 'noEncryption') return false
	const entry = settings()?.servers.find(
		(held) => serverId(held.host) === server,
	)
	return entry?.builtin === 'bar'
}

/**
 * Says in the corner that a login to `server` failed, as `doing` (a login, a
 * reconnect). BAR's refused encryption comes with the button that allows it
 * and tries again; a changed certificate with the one that accepts it.
 */
export function noticeLoginFailure(
	server: string,
	code: string | null,
	message: string,
	doing = 'could not log in to',
): void {
	if (code === 'certificateChanged') {
		pushNotice('warning', `${doing} ${serverLabel(server)}: ${message}`, null, {
			label: 'Accept new certificate',
			run: () => void acceptAndReconnect(server),
		})
		return
	}
	if (!barRefusesEncryption(code, server)) {
		pushNotice('warning', `${doing} ${serverLabel(server)}: ${message}`)
		return
	}
	pushNotice(
		'warning',
		`${BAR_UNENCRYPTED} Allowing it sends your login and chat readable across the network, as Chobby always has.`,
		null,
		{
			label: 'Allow unencrypted traffic',
			run: () => void allowAndReconnect(server),
		},
	)
}

/** Ticks the server's box in Settings → Servers, then logs in again with what is kept. */
async function allowAndReconnect(server: string): Promise<void> {
	try {
		await allowUnencrypted(server)
		await api.reconnect(server)
	} catch (error) {
		noticeLoginFailure(server, errorCode(error), describeError(error))
	}
}

/**
 * What Settings → Servers' "try every way again" does, then logs in again
 * with what is kept: the certificate shown next is the one trusted from then on.
 */
async function acceptAndReconnect(server: string): Promise<void> {
	try {
		await api.forgetWay(server)
		await api.reconnect(server)
	} catch (error) {
		noticeLoginFailure(server, errorCode(error), describeError(error))
	}
}

/**
 * When each held auto-login goes out, as a `Date.now()` moment, by server,
 * while it is held. Nothing is logged in yet to say so otherwise.
 */
const [holds, setHolds] = createSignal<Record<string, number>>({})

/** Whether the start's logins are still under way or to come. */
const [starting, setStarting] = createSignal(true)
export { starting }

/** The soonest held auto-login; the corner counts down to it. */
export function loginHold(): number | null {
	const moments = Object.values(holds())
	return moments.length === 0 ? null : Math.min(...moments)
}

/**
 * The start's logins, waited for.
 *
 * Rust begins them before there is a page, with the passwords the keyring
 * remembers, so the lobby is on its way while the window is still coming up.
 * What is left for the page is to say what went wrong with any of them, and
 * to count down to one that is being held back.
 *
 * Once per run, whoever asks and however often: a page reloaded after a
 * logout is told how the start went, and nobody is logged back in.
 */
export async function autoLogin(): Promise<void> {
	let held: Record<string, number> = {}
	try {
		held = await api.loginHolds()
		setHolds((all) => ({ ...all, ...held }))
		const went = await api.autoLogin()
		// A login writes the account back, and our own write raises no change
		// event: this is how the page learns of it.
		applySettings(went.settings)
		for (const { server, code, message } of went.failures)
			noticeLoginFailure(server, code, message)
	} catch (error) {
		pushNotice('warning', describeError(error))
	}
	setHolds((all) =>
		Object.fromEntries(
			Object.entries(all).filter(([server]) => !(server in held)),
		),
	)
	setStarting(false)
}

/**
 * The servers that log in without being asked: set to log in at startup,
 * with an account to do it as, and without a session yet.
 */
export function unattended(settings: Settings): ServerEntry[] {
	return settings.servers.filter(
		(entry) =>
			entry.username.trim() !== '' &&
			logsInAtStart(entry, settings.account) &&
			!lobby.servers[serverId(entry.host)]?.phase,
	)
}

/**
 * Logs in to every server that logs in without being asked, each with the
 * password the keyring remembers for it: what the battle list's Log in does,
 * and what Rust does by itself as the app opens. `false` at once when none
 * has a password to go in with, so a press can open the login page instead.
 */
export async function loginUnattended(settings: Settings): Promise<boolean> {
	const kept = await Promise.all(
		unattended(settings).map(async (entry) => {
			const stored = await api
				.hasPassword(serverId(entry.host), entry.username.trim())
				.catch(() => false)
			return stored ? entry : null
		}),
	)
	const going = kept.filter((entry) => entry !== null)
	if (going.length === 0) return false
	// Side by side: each waits out its own login limit, and one being slow
	// holds up none. The account's own answer goes back as it was, since a
	// login writes it: a server that logs in at startup on its own say turns
	// it on for no other.
	await Promise.all(
		going.map((entry) =>
			loginTo(
				serverId(entry.host),
				entry.username.trim(),
				true,
				settings.account.autoLogin,
			),
		),
	)
	return true
}

/**
 * Logs in to `server` as `username` with the password the keyring remembers,
 * waiting out the server's login limit first. What a startup auto-login is,
 * and what the login page does for its other servers beside the one typed
 * into. `remember` and `autoLogin` are written back as the account's
 * answers, so every login of one press should carry the same two.
 */
export async function loginTo(
	server: string,
	username: string,
	remember: boolean,
	autoLogin: boolean,
): Promise<void> {
	// teiserver refuses a login within twenty seconds of the account's last,
	// and Rust keeps that clock across restarts — so the start after an update
	// or a rebuild arrives here already throttled. Waiting it out beats being
	// refused: a refusal starts the twenty seconds again.
	const held = await api.loginWait(server).catch(() => 0)
	if (held > 0) {
		setHolds((all) => ({ ...all, [server]: Date.now() + (held + 1) * 1000 }))
		await pause((held + 1) * 1000)
		setHolds(({ [server]: _, ...rest }) => rest)
	}

	try {
		// No password given: Rust falls back to the one in the keyring.
		applySettings(await api.login(server, username, null, remember, autoLogin))
	} catch (error) {
		noticeLoginFailure(server, errorCode(error), describeError(error))
	}
}

function pause(ms: number): Promise<void> {
	return new Promise((wake) => setTimeout(wake, ms))
}
