#!/usr/bin/env bun
/**
 * Names the tools mise manages whose newest release is at least the minimum
 * age (days, the first argument) old, with how many days ago it was released.
 * `mise outdated` prints no dates, so a bump offered for the first time today
 * reads the same as one that has waited for weeks. A check that cannot run says
 * so in one line; it never stops the caller.
 */

const DAY_MS = 86_400_000
const MIN_AGE_DAYS = Number(process.argv[2] ?? 7)

type Outdated = Record<string, { name: string; current: string; latest: string; source: { path: string } }>
type Remote = { version: string; created_at?: string }[]

function mise(args: string[], env: Record<string, string> = {}): unknown {
  const run = Bun.spawnSync(['mise', ...args], { env: { ...process.env, ...env }, stderr: 'pipe' })
  if (!run.success) throw new Error(run.stderr.toString().trim() || `mise ${args[0]} failed`)
  return JSON.parse(run.stdout.toString())
}

// The version list is the one `mise outdated` just fetched, so this reads mise's cache.
function released(name: string, version: string, now: number): string {
  const remote = mise(['ls-remote', `${name}@${version}`, '--json']) as Remote
  const createdAt = Date.parse(remote.find((entry) => entry.version === version)?.created_at ?? '')
  if (Number.isNaN(createdAt)) return 'release date unknown'
  return `released ${Math.floor((now - createdAt) / DAY_MS)} days ago`
}

function report(): string {
  const outdated = mise(['outdated', '--bump', '--json'], { MISE_MINIMUM_RELEASE_AGE: `${MIN_AGE_DAYS}d` }) as Outdated
  const now = Date.now()
  const lines = Object.values(outdated).map((tool) => {
    const file = tool.source.path.split(/[\\/]/).at(-1)
    return `  ${tool.name} ${tool.current} -> ${tool.latest} (${file}): ${released(tool.name, tool.latest, now)}`
  })
  return lines.length > 0 ? `Tools behind their newest release:\n${lines.join('\n')}` : ''
}

try {
  const text = report()
  if (text) console.log(text)
} catch (error) {
  console.log(`Tool versions not checked: ${error instanceof Error ? error.message : String(error)}`)
}
