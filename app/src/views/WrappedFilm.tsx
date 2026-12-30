import { Show, createEffect, createSignal, onCleanup, onMount } from 'solid-js'
import { FullscreenGlyph } from '../components/WindowGlyphs'
import { type Film, type Video, filmVideo } from '../lib/wrapped/film'
import { pageFonts } from '../lib/wrapped/fonts'
import { RISE, musicFile } from '../lib/wrapped/music'
import { HEIGHT, WIDTH } from '../lib/wrapped/paint'
import { FPS, clock } from '../lib/wrapped/season'
import { stopwatch } from '../lib/wrapped/stopwatch'

/** Pictures of a battle fetched before they are shown: two thirds of a second. */
const STILLS_AHEAD = 20
/** How long the bar stays over a film that plays, once nothing asks for it. */
export const HIDE_MS = 1500
/**
 * A movement that asks for the bar goes this far from where it began, within
 * this time. A bump of the desk and a hand that is not quite still do not.
 */
export const REACH = { px: 50, ms: 400 }
/** The keys that act on the film where a control of its bar has the focus. */
const ACTING = [' ', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown']

export type Playback = {
	play: (seconds: number) => void
	pause: () => void
	/** Whether a press starts the film: its music is here, or will not come. */
	ready: () => boolean
	/**
	 * Has the film fill the screen, or lets go of it, and answers when that is
	 * done. Where full screen is refused or not there the film stays in its
	 * place, and nothing is said.
	 */
	fill: (on: boolean) => Promise<void>
}

/** Pauses the one that plays: there is one at a time. */
let pausePlaying = () => {}
export const pauseVideo = () => pausePlaying()

export function WrappedFilm(props: {
	film: Film
	label: string
	/** The film is at its end: said when it comes there, and again while it rests. */
	onEnd: () => void
	ref: (playback: Playback) => void
	/** A way past the film, for its bar: where the film can be left unseen. */
	onSkip?: () => void
}) {
	return (
		<Player
			{...props}
			video={filmVideo(props.film)}
			music={musicFile}
			start='Play film'
		/>
	)
}

/**
 * The film with its music, which is the clock the frames follow, or a silent
 * video. That follows a stopwatch, as does a film whose music cannot play.
 */
export function Player(props: {
	video: Video
	music?: () => Promise<Blob>
	label: string
	/** What starts it is called. */
	start: string
	/**
	 * Between plays it is a still picture under its button, and holds no other
	 * still: for one of several on a page.
	 */
	rests?: boolean
	onPlay?: () => void
	onEnd?: () => void
	ref?: (playback: Playback) => void
	onSkip?: () => void
}) {
	let screen!: HTMLDivElement
	let canvas!: HTMLCanvasElement
	let music!: HTMLAudioElement
	const [ready, setReady] = createSignal(false)
	/** The music's address, once it is here. */
	const [source, setSource] = createSignal<string>()
	const [frame, setFrame] = createSignal(props.video.poster)
	const [started, setStarted] = createSignal(false)
	const [playing, setPlaying] = createSignal(false)
	const [volume, setVolume] = createSignal(1)
	const [silent, setSilent] = createSignal(!props.music)
	const watch = stopwatch()
	const time = () => (silent() ? watch : music)
	/** Where the clock is at the video's beginning. */
	const zero = () => props.video.from ?? 0
	const elapsed = () => Math.max(0, time().currentTime - zero())
	const goTo = (seconds: number) => {
		time().currentTime = zero() + seconds
	}
	const [full, setFull] = createSignal(false)
	const [width, setWidth] = createSignal(WIDTH)
	const last = () => props.video.seconds * FPS - 1
	const ahead = () => (props.rests && !playing() ? 0 : STILLS_AHEAD)

	// Scaled down by the page, a small picture's letters break up: it is drawn
	// as small as it is seen.
	onMount(() => {
		if (!props.rests) return
		const seen = new ResizeObserver(() =>
			setWidth(Math.min(WIDTH, canvas.clientWidth * devicePixelRatio)),
		)
		seen.observe(canvas)
		onCleanup(() => seen.disconnect())
	})

	let live = true
	onMount(async () => {
		try {
			await pageFonts()
		} finally {
			// Without them the film has the system's letters.
			setReady(true)
		}
	})
	onMount(async () => {
		if (!props.music) return
		try {
			const file = await props.music()
			if (live) setSource(URL.createObjectURL(file))
		} catch {
			goSilent()
		}
	})
	onCleanup(() => {
		live = false
		const held = source()
		if (held) URL.revokeObjectURL(held)
	})
	createEffect(() => {
		const ctx = ready() && canvas.getContext('2d')
		if (!ctx) return
		const [video, n] = [props.video, Math.min(frame(), last())]
		ctx.setTransform(width() / WIDTH, 0, 0, width() / WIDTH, 0, 0)
		ctx.imageSmoothingQuality = 'high'
		const late = video.prepare(n, ahead())
		video.draw(ctx, n)
		if (!late) return
		let current = true
		onCleanup(() => {
			current = false
		})
		// One that cannot be had leaves the picture before it.
		void late.then(
			() => current && video.draw(ctx, n),
			() => {},
		)
	})

	/** Brings the picture to where the time is, and both to an end. */
	function follow() {
		const left = props.video.seconds - elapsed()
		const risen = zero() > 0 ? elapsed() / RISE : 1
		time().volume = volume() * Math.min(1, risen, Math.max(0, left))
		// A webview rounds the time it was given, at times to just before it.
		const now = Math.floor(elapsed() * FPS + 0.01)
		if (started()) setFrame(Math.min(last(), now))
		if (left > 0) return
		time().pause()
		if (props.rests) setStarted(false)
		props.onEnd?.()
	}
	let next = 0
	function tick() {
		cancelAnimationFrame(next)
		follow()
		setPlaying(!time().paused)
		if (playing()) next = requestAnimationFrame(tick)
	}
	const stop = () => time().pause()
	onCleanup(() => {
		cancelAnimationFrame(next)
		music.pause()
		if (pausePlaying === stop) pausePlaying = () => {}
	})

	async function play(seconds: number) {
		if (pausePlaying !== stop) pausePlaying()
		pausePlaying = stop
		props.onPlay?.()
		setStarted(true)
		goTo(seconds)
		follow()
		try {
			await time().play()
		} catch {
			// Paused again before it began. Music that cannot play has `onError`.
		}
		if (silent()) tick()
	}
	/** The film goes on from where the music failed. */
	function goSilent() {
		if (!live || silent()) return
		const { currentTime, paused } = music
		setSilent(true)
		watch.currentTime = currentTime
		if (!paused) void play(elapsed())
	}
	const toggle = () => {
		if (playing()) stop()
		else void play(frame() >= last() || !started() ? 0 : elapsed())
	}
	function seek(to: number) {
		setStarted(true)
		goTo(to / FPS)
		follow()
	}
	async function fill(on: boolean) {
		try {
			if (on) await screen.requestFullscreen()
			else if (document.fullscreenElement) await document.exitFullscreen()
		} catch {
			// Refused, or not there: the film plays where it is.
		}
	}
	/** The bar was asked for a moment ago: by a movement meant, a press or a key. */
	const [asked, setAsked] = createSignal(false)
	/** The pointer is over the bar. */
	const [over, setOver] = createSignal(false)
	/** A key brought the focus into the bar. */
	const [keyed, setKeyed] = createSignal(false)
	/** A press that began in the bar is still down: the slider is dragged. */
	const [held, setHeld] = createSignal(false)
	/** The bar is seen, always but while the film plays and nothing asks for it. */
	const shown = () => !playing() || asked() || over() || keyed() || held()

	let hiding: ReturnType<typeof setTimeout> | undefined
	function wake() {
		setAsked(true)
		clearTimeout(hiding)
		hiding = setTimeout(() => setAsked(false), HIDE_MS)
	}
	createEffect(() => {
		if (playing()) wake()
	})
	/** Where and when the movement that may be meant began. */
	let from = { x: 0, y: 0, at: Number.NEGATIVE_INFINITY }
	function moved({ clientX: x, clientY: y }: PointerEvent) {
		const at = performance.now()
		if (at - from.at > REACH.ms) from = { x, y, at }
		else if (Math.hypot(x - from.x, y - from.y) >= REACH.px) wake()
	}
	function release() {
		removeEventListener('pointerup', release)
		removeEventListener('pointercancel', release)
		setHeld(false)
		wake()
	}
	/** The press may end anywhere: over the picture, or outside the window. */
	function hold() {
		setHeld(true)
		addEventListener('pointerup', release)
		addEventListener('pointercancel', release)
	}
	onCleanup(() => {
		clearTimeout(hiding)
		removeEventListener('pointerup', release)
		removeEventListener('pointercancel', release)
	})

	const startable = () => source() !== undefined || silent()
	props.ref?.({
		play: (seconds) => {
			screen.scrollIntoView({ block: 'nearest' })
			void play(seconds)
		},
		pause: stop,
		ready: startable,
		fill,
	})

	return (
		<div
			class='wr-screen'
			classList={{
				'wr-idle': !shown(),
				'wr-resting': props.rests && !started(),
			}}
			ref={screen}
			on:fullscreenchange={() => setFull(document.fullscreenElement !== null)}
			onPointerMove={moved}
			onPointerDown={wake}
			onKeyDown={(event) => ACTING.includes(event.key) && wake()}
		>
			<canvas
				ref={canvas}
				width={width()}
				height={(width() * HEIGHT) / WIDTH}
				role='img'
				aria-label={props.label}
				onClick={toggle}
			/>
			<audio
				ref={music}
				src={source()}
				preload='auto'
				onPlay={tick}
				onPause={() => setPlaying(false)}
				// A window out of sight draws no frames, and the film still ends.
				onTimeUpdate={follow}
				onError={goSilent}
			/>
			<Show when={startable() && !started()}>
				<button
					type='button'
					class='wr-start'
					aria-label={props.start}
					onClick={() => void play(0)}
				>
					<svg aria-hidden='true' viewBox='0 0 64 64'>
						<circle
							cx='32'
							cy='32'
							r='31'
							fill='#060d15ba'
							stroke='currentColor'
						/>
						<path d='M25 19L46 32L25 45Z' fill='currentColor' />
					</svg>
				</button>
			</Show>
			<div
				class='wr-bar'
				onPointerEnter={() => setOver(true)}
				onPointerLeave={() => {
					setOver(false)
					wake()
				}}
				onPointerDown={hold}
				// A press focuses what it lands on too, and asks for no more than that.
				on:focusin={() => setKeyed(!held())}
				on:focusout={() => {
					setKeyed(false)
					wake()
				}}
			>
				<button
					type='button'
					aria-label={playing() ? 'Pause' : 'Play'}
					onClick={toggle}
				>
					<svg aria-hidden='true' viewBox='0 0 20 20'>
						<path
							d={playing() ? 'M5 3h4v14H5zM11 3h4v14h-4z' : 'M5 3L17 10L5 17Z'}
							fill='currentColor'
						/>
					</svg>
				</button>
				<input
					type='range'
					aria-label='Position'
					min={0}
					max={last()}
					value={started() ? frame() : 0}
					aria-valuetext={clock(frame() / FPS)}
					onInput={(e) => seek(e.currentTarget.valueAsNumber)}
				/>
				<span>
					{clock(started() ? frame() / FPS : 0)} / {clock(props.video.seconds)}
				</span>
				<Show when={props.onSkip}>
					<button
						type='button'
						class='wr-skip'
						aria-label='Skip to summary'
						title='Skip to summary'
						onClick={() => props.onSkip?.()}
					>
						<svg aria-hidden='true' viewBox='0 0 20 20'>
							<path
								d='M2 4L9 10L2 16ZM9 4L16 10L9 16ZM16.5 4H18V16H16.5Z'
								fill='currentColor'
							/>
						</svg>
						Skip
					</button>
				</Show>
				<Show when={!silent()}>
					<input
						type='range'
						class='wr-volume'
						aria-label='Volume'
						min={0}
						max={1}
						step={0.05}
						value={volume()}
						onInput={(e) => {
							setVolume(e.currentTarget.valueAsNumber)
							follow()
						}}
					/>
				</Show>
				<Show when={document.fullscreenEnabled}>
					<button
						type='button'
						aria-label={full() ? 'Leave full screen' : 'Full screen'}
						onClick={() => void fill(!full())}
					>
						<FullscreenGlyph full={full()} />
					</button>
				</Show>
			</div>
			<Show when={props.music && silent()}>
				<p role='status'>
					This device can't play the film's music. The{' '}
					{props.rests ? 'video' : 'film'} runs without sound.
				</p>
			</Show>
		</div>
	)
}
