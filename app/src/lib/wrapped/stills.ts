/** The film's stills of battles, fetched ahead of when they are drawn. */

/** How long each shot of a battle is. */
export const SHOT_SECONDS = 6

type Shown = { shot: string; picture: ImageBitmap }

/** `<battle>/<shot>/<number>` without its number. */
const shotOf = (still: string) => still.slice(0, still.lastIndexOf('/'))

export class Stills {
	readonly #base: string
	readonly #held = new Map<string, ImageBitmap>()
	readonly #coming = new Map<string, Promise<void>>()
	#wanted: ReadonlySet<string> = new Set()
	/** The last one drawn. It stays while the next one of its shot is late. */
	#shown: Shown | null = null

	/** `base` is the address the stills are under. */
	constructor(base: string) {
		this.#base = base
	}

	/** Fetches what is not here of `wanted`, and lets go of everything else. */
	want(wanted: ReadonlySet<string>) {
		this.#wanted = wanted
		for (const [still, picture] of this.#held)
			if (!wanted.has(still)) {
				this.#held.delete(still)
				if (picture !== this.#shown?.picture) picture.close()
			}
		for (const still of wanted)
			if (!this.#held.has(still) && !this.#coming.has(still)) {
				const coming = this.#fetch(still)
				// Whoever needs it now hears of a failure from `ready`.
				coming.catch(() => {})
				this.#coming.set(still, coming)
			}
	}

	/** Until `still` is here, or null when it is. */
	ready(still: string): Promise<void> | null {
		return this.#held.has(still) ? null : (this.#coming.get(still) ?? null)
	}

	/** The picture of `still`, or the one before it where that is late. */
	show(still: string): ImageBitmap | null {
		const shot = shotOf(still)
		const picture = this.#held.get(still)
		if (!picture) return this.#shown?.shot === shot ? this.#shown.picture : null
		const before = this.#shown?.picture
		this.#shown = { shot, picture }
		if (before && ![...this.#held.values()].includes(before)) before.close()
		return picture
	}

	async #fetch(still: string) {
		try {
			const answer = await fetch(this.#base + still)
			if (!answer.ok) throw new Error('A picture of the battle is missing.')
			const picture = await createImageBitmap(await answer.blob())
			if (this.#wanted.has(still)) this.#held.set(still, picture)
			else picture.close()
		} finally {
			this.#coming.delete(still)
		}
	}
}
