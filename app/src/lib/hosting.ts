/**
 * The cluster an autohost belongs to: `Host[EU6]` for `Host[EU6][012]`. Any
 * other host is a cluster of one, under its own name. The twin of
 * `hosting::cluster_of` in lobby-core.
 */
export function clusterOf(founder: string): string {
	return /^(Host\[[A-Za-z]+\d+\])\[\d+\]$/.exec(founder)?.[1] ?? founder
}

/** A cluster as the pickers name it: `EU6` for `Host[EU6]`. */
export function clusterLabel(cluster: string): string {
	return /^Host\[([A-Za-z]+\d+)\]$/.exec(cluster)?.[1] ?? cluster
}

/** A round trip as the pickers write it: `24 ms`, or `–` before any answer. */
export function pingLabel(rttMs: number | null): string {
	return rttMs === null ? '–' : `${rttMs} ms`
}
