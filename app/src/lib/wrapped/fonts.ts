/** The film's two fonts, Barlow under the SIL Open Font License (`assets/OFL.txt`). */
import display from './assets/BarlowCondensed-Black.woff2?url'
import text from './assets/Barlow-SemiBold.woff2?url'
import { DISPLAY_FONT, TEXT_FONT } from './paint'

/** Loads them into `into`: a page's `document.fonts`, or a worker's `fonts`. */
export async function loadFonts(into: FontFaceSet): Promise<void> {
	const faces = [
		new FontFace(TEXT_FONT, `url(${text})`),
		new FontFace(DISPLAY_FONT, `url(${display})`),
	]
	for (const face of await Promise.all(faces.map((face) => face.load())))
		into.add(face)
}

let page: Promise<void> | undefined

/** Loads them for the page, once. */
export const pageFonts = (): Promise<void> => {
	page ??= loadFonts(document.fonts)
	return page
}
