/** A window's inside, in physical pixels. */
export type Size = { width: number; height: number }

/**
 * Calls `then` once the display shows the page laid out for a window of
 * `size`. Answers how to stop waiting for it.
 *
 * An animation frame runs before its picture is drawn: with a game keeping the
 * graphics card busy, the display goes on showing the one before for a quarter
 * of a second. Chromium reports when a new text first got there (Element
 * Timing). A webview that cannot is never waited for: only Windows veils the
 * window, and its webview is Chromium.
 */
export function onceOnDisplay(size: Size, then: () => void): () => void {
	if (!PerformanceObserver.supportedEntryTypes.includes('element')) {
		then()
		return () => {}
	}
	const mark = document.createElement('span')
	mark.className = 'display-mark'
	mark.textContent = '.'
	mark.setAttribute('aria-hidden', 'true')
	mark.setAttribute('elementtiming', 'display-mark')

	const seen = new PerformanceObserver(() => {
		stop()
		then()
	})
	const look = () => {
		if (fits(size)) document.body.append(mark)
	}
	const stop = () => {
		window.removeEventListener('resize', look)
		seen.disconnect()
		mark.remove()
	}
	seen.observe({ type: 'element' })
	window.addEventListener('resize', look)
	look()
	return stop
}

/** The window the page is laid out for now. */
export function pageSize(): Size {
	return {
		width: window.innerWidth * window.devicePixelRatio,
		height: window.innerHeight * window.devicePixelRatio,
	}
}

/** Whether the page is laid out for `size`, give or take a rounded pixel. */
function fits(size: Size): boolean {
	const page = pageSize()
	const near = (a: number, b: number) =>
		Math.abs(a - b) <= window.devicePixelRatio
	return near(page.width, size.width) && near(page.height, size.height)
}
