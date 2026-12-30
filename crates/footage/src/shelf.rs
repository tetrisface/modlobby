//! What is kept of one battle: what the search found, and the stills of its
//! shots.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;

use crate::shots::{SHOT, Scan, Shot};
use crate::studio::SIZE;

/// What `scan.lua` writes, each as `<team>-<name>.txt`.
const FOUND: [&str; 3] = ["impacts", "moments", "metal"];
/// The battle's units, as `scan.lua` writes them: a line each of number, name,
/// width and depth. A search without it is as good, but for their sizes.
const UNITS: &str = "units.txt";
/// The squares those are counted in, in elmos.
const SQUARE: u32 = 8;
/// The frame the search is good to: where the game was over, or with [`CUT`]
/// where the search stopped. Written last, so it stands for the rest.
const END: &str = "end.txt";
const CUT: &str = " cut";
/// That a search found the battle cannot be filmed: its length in frames, and
/// on the next line why.
const UNFIT: &str = "unfit.txt";
/// A still is about 0.8 MB at this quality, an eighth of its picture.
const QUALITY: u8 = 75;
/// The stills made at once.
const HANDS: usize = 3;

/// One battle's folder.
#[derive(Debug, Clone)]
pub struct Shelf {
	dir: PathBuf,
}

impl Shelf {
	pub fn new(dir: PathBuf) -> Self {
		Self { dir }
	}

	/// What the search found, if one was finished.
	pub fn scan(&self) -> Option<Scan> {
		let read = |name: &str| std::fs::read_to_string(self.dir.join(name)).ok();
		let [impacts, moments, metal] = FOUND.map(|name| read(&format!("{name}.txt")));
		let end = read(END)?;
		let whole = end.strip_suffix(CUT);
		let frame = whole.unwrap_or(&end).parse().ok()?;
		let scan = Scan::read(&impacts?, &moments?, &metal?, frame);
		Some(if whole.is_some() { scan.cut() } else { scan })
	}

	/// How wide and deep the battle's units were, in elmos, by their numbers,
	/// if a search has told.
	pub fn sizes(&self) -> Option<BTreeMap<u32, (u32, u32)>> {
		let text = std::fs::read_to_string(self.dir.join(UNITS)).ok()?;
		let size = |line: &str| {
			let words: Vec<&str> = line.split(' ').collect();
			let [id, _, wide, deep, ..] = words[..] else {
				return None;
			};
			let side = |words: &str| Some(u32::from(words.parse::<u16>().ok()?) * SQUARE);
			Some((id.parse().ok()?, (side(wide)?, side(deep)?)))
		};
		Some(text.lines().filter_map(size).collect())
	}

	/// Keeps what `team`'s search left in `from` up to the frame `end`: the
	/// battle's own, unless the search is not `whole`.
	pub fn keep_scan(&self, from: &Path, team: u32, end: i32, whole: bool) -> io::Result<()> {
		std::fs::create_dir_all(&self.dir)?;
		for name in FOUND {
			std::fs::copy(
				from.join(format!("{team}-{name}.txt")),
				self.dir.join(format!("{name}.txt")),
			)?;
		}
		let _ = std::fs::copy(from.join(format!("{team}-{UNITS}")), self.dir.join(UNITS));
		let cut = if whole { "" } else { CUT };
		std::fs::write(self.dir.join(END), format!("{end}{cut}"))
	}

	/// Why the battle of `frames` cannot be filmed, where a search found that
	/// out. A recording of another length is another one than it played.
	pub fn unfit(&self, frames: i32) -> Option<String> {
		let kept = std::fs::read_to_string(self.dir.join(UNFIT)).ok()?;
		let (length, why) = kept.split_once('\n')?;
		(length.parse() == Ok(frames)).then(|| why.to_owned())
	}

	/// Keeps `why` the battle of `frames` cannot be filmed.
	pub fn keep_unfit(&self, frames: i32, why: &str) -> io::Result<()> {
		std::fs::create_dir_all(&self.dir)?;
		std::fs::write(self.dir.join(UNFIT), format!("{frames}\n{why}"))
	}

	/// Where the still `number` of the shot `key` is.
	pub fn still(&self, key: &str, number: i32) -> PathBuf {
		self.dir.join(key).join(format!("{number:03}.jpg"))
	}

	/// Whether all of a shot is here.
	pub fn has(&self, shot: &Shot) -> bool {
		let key = shot.key();
		(0..SHOT).all(|number| self.still(&key, number).is_file())
	}

	/// Throws the stills of a shot away.
	pub fn drop_shot(&self, shot: &Shot) -> io::Result<()> {
		match std::fs::remove_dir_all(self.dir.join(shot.key())) {
			Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
			_ => Ok(()),
		}
	}

	/// Moves the pictures the engine has finished in `from` here, as stills of
	/// `shots`. A picture is eight times as large as its still, so a film never
	/// waits on the disk as a whole.
	pub fn take(&self, from: &Path, shots: &[Shot]) -> io::Result<()> {
		let mut pictures = Vec::new();
		for entry in std::fs::read_dir(from)? {
			let path = entry?.path();
			if let Some(still) = self.still_of(&path, shots)
				&& finished(&path)?
			{
				pictures.push((path, still));
			}
		}
		let next = std::sync::atomic::AtomicUsize::new(0);
		std::thread::scope(|scope| {
			let hands: Vec<_> = (0..HANDS)
				.map(|_| {
					scope.spawn(|| -> io::Result<()> {
						loop {
							let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
							let Some((picture, still)) = pictures.get(at) else {
								return Ok(());
							};
							develop(picture, still)?;
						}
					})
				})
				.collect();
			hands
				.into_iter()
				.try_for_each(|hand| hand.join().expect("a picture's thread"))
		})
	}

	/// The still a picture of the engine's becomes. `capture.lua` names it by
	/// its frame, with a `v` before that of a card's shot: only those may show
	/// the same frames as another.
	fn still_of(&self, picture: &Path, shots: &[Shot]) -> Option<PathBuf> {
		let name = picture.file_name()?.to_str()?.strip_suffix(".bmp")?;
		let (card, frame) = match name.strip_prefix('v') {
			Some(frame) => (true, frame),
			None => (false, name),
		};
		let frame: i32 = frame.parse().ok()?;
		let shot = shots.iter().find(|shot| {
			shot.card.is_some() == card && (shot.start..shot.start + SHOT).contains(&frame)
		})?;
		Some(self.still(&shot.key(), frame - shot.start))
	}
}

/// Whether a picture is as long as its own start says. The engine can stop
/// halfway through one.
fn finished(picture: &Path) -> io::Result<bool> {
	let mut file = File::open(picture)?;
	let mut start = [0; 6];
	if file.read_exact(&mut start).is_err() {
		return Ok(false);
	}
	let [b'B', b'M', length @ ..] = start else {
		return Ok(false);
	};
	Ok(file.metadata()?.len() == u64::from(u32::from_le_bytes(length)))
}

/// A picture as the engine saves one: of the film's size, unpacked, three
/// bytes a pixel with blue first, and the bottom row first.
fn unpacked(bytes: &[u8]) -> Option<image::RgbImage> {
	let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
	let (width, height) = SIZE;
	// One plane of 24 bits, and no packing.
	let ours =
		(number(18)?, number(22)?, number(26)?, number(30)?) == (width, height, 24 << 16 | 1, 0);
	// A row is filled up to whole fours.
	let (line, row) = (width as usize * 3, (width as usize * 3).next_multiple_of(4));
	let rows = bytes.get(number(10)? as usize..)?.chunks_exact(row);
	if !ours || rows.len() < height as usize {
		return None;
	}
	let mut image = image::RgbImage::new(width, height);
	for (to, from) in image.chunks_exact_mut(line).rev().zip(rows) {
		for (to, from) in to.chunks_exact_mut(3).zip(from.chunks_exact(3)) {
			to.copy_from_slice(&[from[2], from[1], from[0]]);
		}
	}
	Some(image)
}

/// Makes a still of a picture, a little brighter and bluer than the game, and
/// removes the picture.
fn develop(picture: &Path, still: &Path) -> io::Result<()> {
	// The game's own scripts can write there too.
	let mut image = unpacked(&std::fs::read(picture)?)
		.ok_or_else(|| io::Error::other("a picture is not one of the film's"))?;
	let graded: [[u8; 256]; 3] = [0.0, 5.0, 11.0]
		.map(|lift| std::array::from_fn(|x| ((x as f32 - 19.0) * 1.13 + lift).round() as u8));
	for pixel in image.pixels_mut() {
		for (value, graded) in pixel.0.iter_mut().zip(&graded) {
			*value = graded[usize::from(*value)];
		}
	}
	if let Some(dir) = still.parent() {
		std::fs::create_dir_all(dir)?;
	}
	// Under another name until it is whole: a still that is here is counted.
	let part = still.with_extension("part");
	let mut file = BufWriter::new(File::create(&part)?);
	image
		.write_with_encoder(JpegEncoder::new_with_quality(&mut file, QUALITY))
		.map_err(io::Error::other)?;
	// A full disk may show only now.
	file.flush()?;
	drop(file);
	std::fs::rename(&part, still)?;
	std::fs::remove_file(picture)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A picture as the engine would save it.
	fn packed(image: &image::RgbImage) -> Vec<u8> {
		let (width, height) = image.dimensions();
		let row = (width as usize * 3).next_multiple_of(4);
		let mut bytes = b"BM".to_vec();
		let numbers = [
			54 + row as u32 * height,
			0,
			54,
			40,
			width,
			height,
			24 << 16 | 1,
		];
		bytes.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
		bytes.resize(54, 0);
		for line in image.rows().rev() {
			let filled = bytes.len() + row;
			bytes.extend(line.flat_map(|pixel| [pixel[2], pixel[1], pixel[0]]));
			bytes.resize(filled, 0);
		}
		bytes
	}

	fn shot(moment: &str, start: i32, card: Option<u8>) -> Shot {
		let scan = Scan::read(&format!("{} 9 9 5 0\n", start + 90), "", "", 9000);
		let [_, _, damage, ..] = scan.choices(&[]);
		let shot = damage.unwrap();
		assert_eq!(
			(shot.key(), shot.start),
			(format!("{moment}-{start}"), start)
		);
		Shot { card, ..shot }
	}

	#[test]
	fn finished_pictures_become_stills_of_their_shots_and_half_a_picture_waits() {
		let dir = tempfile::tempdir().unwrap();
		let frames = dir.path().join("frames");
		std::fs::create_dir(&frames).unwrap();
		let shelf = Shelf::new(dir.path().join("battle"));
		let shots = [shot("damage", 300, None), shot("damage", 240, Some(2))];

		let (width, height) = SIZE;
		let mut picture = image::RgbImage::from_pixel(width, height, image::Rgb([19, 119, 250]));
		// The bottom left corner, which the engine saves first.
		for (x, y) in (0..16).flat_map(|x| (height - 16..height).map(move |y| (x, y))) {
			picture.put_pixel(x, y, image::Rgb([250, 250, 250]));
		}
		let whole = packed(&picture);
		// The last waits for the widget to know which of two is the picture.
		for name in ["000301", "v000301", "000700", "flood_000303"] {
			std::fs::write(frames.join(name).with_extension("bmp"), &whole).unwrap();
		}
		std::fs::write(frames.join("000302.bmp"), &whole[..whole.len() - 3]).unwrap();
		shelf.take(&frames, &shots).unwrap();

		let still = image::open(shelf.still("damage-300", 1))
			.unwrap()
			.into_rgb8();
		let [red, green, blue] = still.get_pixel(4, 4).0;
		assert!(
			red < 4 && green.abs_diff(118) < 4 && blue > 250,
			"{red} {green} {blue}"
		);
		assert!(
			still.get_pixel(4, height - 5).0[0] > 250,
			"the bottom is at the bottom"
		);
		assert!(shelf.still("damage-240-2", 61).is_file());
		let mut left: Vec<_> = std::fs::read_dir(&frames)
			.unwrap()
			.map(|entry| entry.unwrap().file_name().into_string().unwrap())
			.collect();
		left.sort();
		assert_eq!(left, ["000302.bmp", "000700.bmp", "flood_000303.bmp"]);
		assert!(
			!shelf.has(&shots[0]),
			"a shot counts when all of it is here"
		);
	}

	#[test]
	fn a_picture_of_another_size_than_the_films_is_refused() {
		let dir = tempfile::tempdir().unwrap();
		let shelf = Shelf::new(dir.path().join("battle"));
		std::fs::write(
			dir.path().join("000301.bmp"),
			packed(&image::RgbImage::new(8, 8)),
		)
		.unwrap();
		let shot = shot("damage", 300, None);
		assert!(shelf.take(dir.path(), std::slice::from_ref(&shot)).is_err());
		assert!(!shelf.still(&shot.key(), 1).exists());
	}

	#[test]
	fn a_search_is_kept_whole_or_not_at_all() {
		let dir = tempfile::tempdir().unwrap();
		let shelf = Shelf::new(dir.path().join("battle"));
		for (name, text) in [("impacts", "200 9 9 5 0\n"), ("metal", "30 2.5\n")] {
			std::fs::write(dir.path().join(format!("4-{name}.txt")), text).unwrap();
		}
		assert!(shelf.keep_scan(dir.path(), 4, 900, true).is_err());
		assert_eq!(shelf.scan(), None);
		std::fs::write(dir.path().join("4-moments.txt"), "map 8 9\n").unwrap();
		shelf.keep_scan(dir.path(), 4, 900, true).unwrap();
		assert_eq!(shelf.sizes(), None);
		assert_eq!(
			shelf.scan(),
			Some(Scan::read("200 9 9 5 0\n", "map 8 9\n", "30 2.5\n", 900))
		);
	}

	#[test]
	fn the_units_of_a_search_have_their_sizes_by_number() {
		let dir = tempfile::tempdir().unwrap();
		let shelf = Shelf::new(dir.path().join("battle"));
		for (name, text) in [
			("impacts", ""),
			("moments", ""),
			("metal", ""),
			("units", "2 fusion 12 10\n1 wind 6 6\n3 half\n"),
		] {
			std::fs::write(dir.path().join(format!("4-{name}.txt")), text).unwrap();
		}
		shelf.keep_scan(dir.path(), 4, 900, true).unwrap();
		let sizes = [(1, (48, 48)), (2, (96, 80))].into();
		assert_eq!(shelf.sizes(), Some(sizes));
	}

	#[test]
	fn a_search_cut_short_does_not_count_what_it_could_not_see_all_of() {
		let dir = tempfile::tempdir().unwrap();
		let shelf = Shelf::new(dir.path().join("battle"));
		for (name, text) in [
			("impacts", ""),
			("metal", ""),
			("moments", "boss 500 1 0 9 9 -1 -1\n"),
		] {
			std::fs::write(dir.path().join(format!("4-{name}.txt")), text).unwrap();
		}
		shelf.keep_scan(dir.path(), 4, 900, true).unwrap();
		assert_eq!(shelf.scan().unwrap().boss_kills(), 1);
		shelf.keep_scan(dir.path(), 4, 900, false).unwrap();
		assert_eq!(shelf.scan().unwrap().boss_kills(), 0);
	}
}
