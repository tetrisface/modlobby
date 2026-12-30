/** A whole build at its fastest, so one that is here at once is still seen. */
export const BUILD_MS: number
/**
 * Draws the commanders at rest and not yet built. The answer sets them dancing,
 * or stops them, and says how much of them is built, from 0 to 1.
 */
export function orbit(
	canvas: HTMLCanvasElement,
): (dance: boolean, built: number) => void
