/** The pictures the README shows, by file name; `stage.ts` draws each. */
export const SCENES = [
	'battles',
	'room',
	'setup',
	'mutators',
	'widgets',
] as const

export type Scene = (typeof SCENES)[number]
