import { vi } from 'vitest'

/** A canvas on which every emoji comes out in this one colour. */
export function fontDraws(red: number, green: number, blue: number) {
	vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
		fillText: () => {},
		getImageData: () => ({
			data: new Uint8ClampedArray([0, 0, 0, 0, red, green, blue, 255]),
		}),
	} as unknown as RenderingContext)
}
