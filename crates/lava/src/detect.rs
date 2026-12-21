//! Whether a room is a lava room. Either of two signs makes it one; nothing
//! keys on the room's title.
//!
//! The LAVA tweak pack, by lavabalance's own rule (`src/lavaos/lava.ts`,
//! `isLavaGame`), so these rooms count here exactly when their games would
//! count there: decode every tweak slot, and require one of the lava pack's
//! core signatures and at least two signatures in all. Single files such as
//! OneBigNuke circulate in other rooms, so one hit is not enough.
//!
//! lavabalance's bot among the bosses, whatever the tweaks: the lobby's
//! classic setup drops the pack and keeps the bot.

/// The lava pack's own files: one of these must be present.
const CORE: [&str; 3] = ["lavapack", "lava qol", "lava sky ops"];

/// Files the pack ships that also turn up elsewhere.
const EXTRA: [&str; 5] = [
	"onebignuke",
	"riot titan",
	"roomba",
	"tacmissilenerf",
	"legendary converter",
];

/// Whether these modoptions, keyed as the room's script tags name them after
/// `game/modoptions/`, are the LAVA lobby's.
pub fn is_lava<'a>(modoptions: impl IntoIterator<Item = (&'a str, &'a str)>) -> bool {
	let text = modoptions
		.into_iter()
		.filter(|(key, value)| is_tweak_slot(key) && !value.is_empty() && *value != "0")
		.map(|(_, value)| lenient_base64(value).to_lowercase())
		.collect::<Vec<_>>()
		.join("\n");
	let core = CORE.iter().filter(|sig| text.contains(*sig)).count();
	let extra = EXTRA.iter().filter(|sig| text.contains(*sig)).count();
	core >= 1 && core + extra >= 2
}

/// lavabalance's bot account.
pub const BOT_NAME: &str = "lavabalance";

/// The same account by id, which a rename leaves as it is.
pub const BOT_ID: u64 = 617_742;

/// Whether lavabalance's bot is among these bosses, as SPADS lists them: names
/// joined with commas. `id_of` gives a name's account id where it is known.
pub fn bossed_by_bot(bosses: &str, id_of: impl Fn(&str) -> Option<u64>) -> bool {
	bosses
		.split(',')
		.map(str::trim)
		.any(|boss| boss == BOT_NAME || id_of(boss) == Some(BOT_ID))
}

/// `tweakdefs`, `tweakunits`, and their numbered slots.
fn is_tweak_slot(key: &str) -> bool {
	["tweakdefs", "tweakunits"].iter().any(|kind| {
		key.strip_prefix(kind)
			.is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
	})
}

/// Base64 in either alphabet, padding or none, whatever else is mixed in.
///
/// Only the files' header lines matter here, and those are ASCII, so this
/// keeps going where a strict decoder would stop: rooms carry blobs with
/// padding in the wrong place, and lavabalance's decoder is lenient for the
/// same reason.
fn lenient_base64(blob: &str) -> String {
	let mut out = Vec::with_capacity(blob.len() * 3 / 4);
	let mut buffer = 0u32;
	let mut bits = 0;
	for byte in blob.bytes() {
		let value = match byte {
			b'A'..=b'Z' => byte - b'A',
			b'a'..=b'z' => byte - b'a' + 26,
			b'0'..=b'9' => byte - b'0' + 52,
			b'+' | b'-' => 62,
			b'/' | b'_' => 63,
			_ => continue,
		};
		buffer = (buffer << 6) | u32::from(value);
		bits += 6;
		if bits >= 8 {
			bits -= 8;
			out.push((buffer >> bits) as u8);
			buffer &= (1 << bits) - 1;
		}
	}
	String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Base64url without padding, as rooms carry tweaks.
	fn blob(text: &str) -> String {
		const ALPHABET: &[u8; 64] =
			b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
		let mut out = String::new();
		for chunk in text.as_bytes().chunks(3) {
			let n = chunk
				.iter()
				.enumerate()
				.fold(0u32, |n, (i, byte)| n | u32::from(*byte) << (16 - 8 * i));
			for i in 0..=chunk.len() {
				out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
			}
		}
		out
	}

	#[test]
	fn the_encoder_here_round_trips() {
		for text in [
			"",
			"a",
			"ab",
			"abc",
			"-- LavaPack (Djarshi) v5.5\nlocal x = 1",
		] {
			assert_eq!(lenient_base64(&blob(text)), text);
		}
	}

	#[test]
	fn the_lava_pack_is_lava() {
		let pack = blob("-- LavaPack (Djarshi) v5.5\n");
		let qol = blob("--Lava QoL Patch 1.6 (Zop)\n");
		assert!(is_lava([
			("tweakdefs", pack.as_str()),
			("tweakdefs1", qol.as_str())
		]));
	}

	#[test]
	fn a_core_file_with_an_extra_one_is_lava() {
		let pack = blob("-- LavaPack v5\n");
		let nuke = blob("-- OneBigNuke 1.7\n");
		assert!(is_lava([
			("tweakdefs3", pack.as_str()),
			("tweakunits", nuke.as_str())
		]));
	}

	#[test]
	fn one_shared_file_is_not_lava() {
		let nuke = blob("-- OneBigNuke 1.7\n");
		let titan = blob("--Riot Titan (Zop)\n");
		assert!(!is_lava([
			("tweakdefs", nuke.as_str()),
			("tweakdefs1", titan.as_str())
		]));
		let pack = blob("-- LavaPack v5\n");
		assert!(!is_lava([("tweakdefs", pack.as_str())]));
	}

	#[test]
	fn only_tweak_slots_are_read() {
		let pack = blob("-- LavaPack v5\n-- OneBigNuke\n");
		assert!(!is_lava([("mapmetadata_startpos", pack.as_str())]));
		assert!(!is_lava([("tweakdefsx", pack.as_str())]));
		assert!(is_lava([("tweakdefs12", pack.as_str())]));
	}

	#[test]
	fn cleared_slots_and_standard_padding_are_fine() {
		let pack = format!("{}==", blob("-- LavaPack v5\n-- Roomba\n"));
		assert!(is_lava([("tweakdefs", "0"), ("tweakdefs1", pack.as_str())]));
	}

	#[test]
	fn the_bot_is_found_among_several_bosses_by_name_or_by_id() {
		let unknown = |_: &str| None;
		assert!(bossed_by_bot("lavabalance,Lucifer_", unknown));
		assert!(bossed_by_bot("Lucifer_, lavabalance", unknown));
		// Renamed: the id still says who it is.
		assert!(bossed_by_bot("Lucifer_,magma", |name| {
			(name == "magma").then_some(BOT_ID)
		}));
		assert!(!bossed_by_bot("Lucifer_,GODOFWAR09", |_| Some(1)));
		assert!(!bossed_by_bot("lavabalance2", unknown));
		assert!(!bossed_by_bot("", unknown));
	}
}
