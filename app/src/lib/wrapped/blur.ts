/** Three passes of these box widths come to a Gaussian of about 5 pixels. */
const BOXES = [9, 11, 11]

/** `plane`, in rows of `width`, blurred. Past its edges it counts as dark. */
export function blur(
	plane: Float32Array,
	width: number,
	height: number,
): Float32Array {
	return BOXES.reduce(
		(from, box) => pass(pass(from, width, height, box), height, width, box),
		plane,
	)
}

/** Blurs each row by `box` and turns rows into columns, ready for the other way. */
function pass(
	from: Float32Array,
	width: number,
	height: number,
	box: number,
): Float32Array {
	const turned = new Float32Array(from.length)
	const reach = (box - 1) / 2
	for (let row = 0; row < height; row++) {
		const start = row * width
		let sum = 0
		for (let x = -reach; x < width; x++) {
			if (x + reach < width) sum += from[start + x + reach]!
			if (x < 0) continue
			turned[x * height + row] = sum / box
			if (x >= reach) sum -= from[start + x - reach]!
		}
	}
	return turned
}
