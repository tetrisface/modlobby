//! Which autohost to take when someone wants a room of their own.
//!
//! Chobby has the user pick a region by hand, then draws a cluster inside it
//! weighted by the room each has left and a priority BAR keeps for it
//! (`battle_list_window.lua`, `OpenHostWindow`). Here distance stands in for
//! the region: the clusters measured near enough are drawn from with Chobby's
//! weights. Nothing here does I/O: the latencies come in measured, the load
//! from the room list, and a `roll` stands in for randomness.

use std::collections::{BTreeMap, HashMap};
use std::net::Ipv4Addr;
use std::time::Duration;

/// Latencies within this much of the best are treated as the same. Below it
/// the difference is not something a lockstep game shows, and ranking by it
/// would pile everyone onto one machine for nothing.
pub const NEAR: Duration = Duration::from_millis(30);

/// How far past the best a cluster may measure and still count as near:
/// [`NEAR`], or a quarter of the best once that is more. Far from every
/// cluster, as many players are, another few tens of milliseconds are a
/// small share of the delay already there.
fn reach(best: Duration) -> Duration {
	best + NEAR.max(best / 4)
}

/// BAR's clusters as Chobby knows them: how many rooms each can run, and a
/// priority below 1 for the machines BAR steers players away from (EU3 also
/// serves files, US4 sees CPU steal, EU5's provider). Copied from Chobby's
/// `battle_list_window.lua` (`OpenHostWindow`), which BAR keeps by hand;
/// copy it again when theirs changes.
const CLUSTERS: &[(&str, f64, f64)] = &[
	("Host[AU1]", 150.0, 1.0),
	("Host[AU2]", 40.0, 1.0),
	("Host[EU1]", 150.0, 1.0),
	("Host[EU2]", 120.0, 1.0),
	("Host[EU3]", 25.0, 0.5),
	("Host[EU4]", 150.0, 1.0),
	("Host[EU5]", 150.0, 0.1),
	("Host[EU6]", 120.0, 1.0),
	("Host[EU7]", 250.0, 1.0),
	("Host[EU8]", 150.0, 1.0),
	("Host[US1]", 120.0, 1.0),
	("Host[US2]", 50.0, 1.0),
	("Host[US3]", 80.0, 1.0),
	("Host[US4]", 150.0, 0.3),
	("Host[US5]", 150.0, 1.0),
	("Host[EA1]", 120.0, 1.0),
];

/// Chobby's guess for a cluster missing from its table, and so for any other
/// host: room for 80, and no preference either way.
const UNLISTED: (f64, f64) = (80.0, 1.0);

/// How strongly to favour `cluster` while it runs `rooms` rooms, as Chobby
/// weighs it: its size, times the square of the share it has left, times
/// BAR's priority for it. A big cluster draws more, any cluster draws less
/// as it fills, and a full one draws nothing.
pub fn weight(cluster: &str, rooms: u32) -> f64 {
	let (limit, priority) = CLUSTERS
		.iter()
		.find(|(name, ..)| *name == cluster)
		.map_or(UNLISTED, |&(_, limit, priority)| (limit, priority));
	let left = (limit - f64::from(rooms)).max(0.0);
	left * left / limit * priority
}

/// Round-trip times by host address, as far as they were measured.
pub type Rtts = HashMap<Ipv4Addr, Duration>;

/// An autohost room nobody is in, as a candidate for taking over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpareRoom {
	pub id: u32,
	pub founder: String,
	/// The manager that runs it: `Host[EU6]` for `Host[EU6][012]`; a bot
	/// hosting on its own is a cluster of one, under its own name.
	pub cluster: String,
	/// The machine the game would run on; `None` when the server sent
	/// something that is not an address.
	pub ip: Option<Ipv4Addr>,
}

/// `Host[EU6]` is a cluster manager; `Host[EU6][012]` is one of its rooms.
/// Chobby's `^Host%[%a+%d+%]$` (`battle_list_window.lua:1434`).
pub fn is_manager(name: &str) -> bool {
	manager_body(name).is_some_and(|body| body.is_empty())
}

/// The manager a room's host belongs to: `Host[EU6][012]` gives `Host[EU6]`.
/// A manager itself, or any other name, gives `None`.
pub fn cluster_of(founder: &str) -> Option<&str> {
	let rest = manager_body(founder)?;
	let instance = rest.strip_prefix('[')?.strip_suffix(']')?;
	if instance.is_empty() || !instance.chars().all(|c| c.is_ascii_digit()) {
		return None;
	}
	Some(&founder[..founder.len() - rest.len()])
}

/// What follows a well-formed `Host[<letters><digits>]` prefix, if there is one.
fn manager_body(name: &str) -> Option<&str> {
	let rest = name.strip_prefix("Host[")?;
	let close = rest.find(']')?;
	let (tag, rest) = rest.split_at(close);
	let letters = tag.chars().take_while(char::is_ascii_alphabetic).count();
	let digits = tag.len() - letters;
	if letters == 0 || digits == 0 || !tag[letters..].chars().all(|c| c.is_ascii_digit()) {
		return None;
	}
	Some(&rest[1..])
}

/// The ones worth considering: measured within [`reach`] of the best. With no
/// measurements at all every one is, since there is nothing to tell them apart.
/// Order is kept, so a caller's own ordering survives.
pub fn near<T>(items: Vec<(T, Option<Duration>)>) -> Vec<T> {
	let Some(best) = items.iter().filter_map(|(_, rtt)| *rtt).min() else {
		return items.into_iter().map(|(item, _)| item).collect();
	};
	items
		.into_iter()
		.filter(|(_, rtt)| rtt.is_some_and(|rtt| rtt <= reach(best)))
		.map(|(item, _)| item)
		.collect()
}

/// The room to take, or `None` when there is nothing to take.
///
/// A cluster near enough is drawn by its [`weight`], `load` telling how many
/// rooms it runs; `roll`, a number in `0.0..1.0`, makes the draw and picks
/// the room inside the cluster, so two clients pressing at once do not both
/// walk into the same one.
pub fn pick(
	spares: &[SpareRoom],
	rtts: &Rtts,
	load: impl Fn(&str) -> u32,
	roll: f64,
) -> Option<u32> {
	let mut clusters: BTreeMap<&str, Vec<&SpareRoom>> = BTreeMap::new();
	for room in spares {
		clusters.entry(&room.cluster).or_default().push(room);
	}
	let measured: Vec<((&str, Vec<&SpareRoom>), Option<Duration>)> = clusters
		.into_iter()
		.map(|(cluster, rooms)| {
			let rtt = rooms
				.iter()
				.filter_map(|room| room.ip.and_then(|ip| rtts.get(&ip)))
				.min()
				.copied();
			((cluster, rooms), rtt)
		})
		.collect();
	let candidates = near(measured);
	let weights: Vec<f64> = candidates
		.iter()
		.map(|(cluster, _)| weight(cluster, load(cluster)))
		.collect();
	// One roll serves twice: its coarse part chooses the cluster, the
	// remainder the room, which is as good as two draws for this purpose.
	let (cluster, rest) = draw_weighted(roll, &weights)?;
	let rooms = &candidates[cluster].1;
	let (room, _) = draw(rest, rooms.len());
	Some(rooms[room].id)
}

/// Every cluster with a spare room, with its nearest measured machine: the
/// places someone could choose to host. Nearest first, then by name; a
/// cluster nobody measured goes last.
pub fn choices(spares: &[SpareRoom], rtts: &Rtts) -> Vec<(String, Option<Duration>)> {
	let mut clusters: BTreeMap<&str, Option<Duration>> = BTreeMap::new();
	for room in spares {
		let rtt = room.ip.and_then(|ip| rtts.get(&ip)).copied();
		let best = clusters.entry(&room.cluster).or_default();
		*best = match (*best, rtt) {
			(Some(a), Some(b)) => Some(a.min(b)),
			(a, b) => a.or(b),
		};
	}
	let mut listed: Vec<(String, Option<Duration>)> = clusters
		.into_iter()
		.map(|(cluster, rtt)| (cluster.to_owned(), rtt))
		.collect();
	listed.sort_by_key(|(_, rtt)| (rtt.is_none(), *rtt));
	listed
}

/// An index under `n` from a roll, and what is left of the roll.
fn draw(roll: f64, n: usize) -> (usize, f64) {
	let scaled = roll.clamp(0.0, 1.0) * n as f64;
	let index = (scaled as usize).min(n.saturating_sub(1));
	(index, scaled.fract())
}

/// An index into `weights` drawn in proportion to them, and what is left of
/// the roll; evenly when none weighs anything, `None` when there are none.
pub fn draw_weighted(roll: f64, weights: &[f64]) -> Option<(usize, f64)> {
	if weights.is_empty() {
		return None;
	}
	let total: f64 = weights.iter().sum();
	if total <= 0.0 {
		return Some(draw(roll, weights.len()));
	}
	let mut left = roll.clamp(0.0, 1.0) * total;
	for (index, &weight) in weights.iter().enumerate() {
		if left < weight {
			return Some((index, left / weight));
		}
		left -= weight;
	}
	// A roll of 1.0, or rounding, runs past the end: the last with a weight.
	let last = weights.iter().rposition(|&weight| weight > 0.0)?;
	Some((last, 1.0))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn room(id: u32, cluster: &str, ip: &str) -> SpareRoom {
		SpareRoom {
			id,
			founder: format!("{cluster}[{id:03}]"),
			cluster: cluster.into(),
			ip: ip.parse().ok(),
		}
	}

	fn ms(n: u64) -> Duration {
		Duration::from_millis(n)
	}

	#[test]
	fn hosts_are_told_from_the_managers_that_run_them() {
		assert!(is_manager("Host[EU1]"));
		assert!(!is_manager("Host[EU1][003]"));
		assert!(!is_manager("Host[EU]"));
		assert!(!is_manager("[teh]host"));

		assert_eq!(cluster_of("Host[EU1][003]"), Some("Host[EU1]"));
		assert_eq!(cluster_of("Host[US12][3]"), Some("Host[US12]"));
		assert_eq!(cluster_of("Host[EU1]"), None);
		assert_eq!(cluster_of("Host[EU1][abc]"), None);
		assert_eq!(cluster_of("Host[EU1][003]x"), None);
		assert_eq!(cluster_of("alice"), None);
	}

	#[test]
	fn near_keeps_what_is_within_reach_of_the_best() {
		let items = vec![
			("far", Some(ms(120))),
			("best", Some(ms(20))),
			("close", Some(ms(45))),
			("edge", Some(ms(50))),
			("unknown", None),
		];
		assert_eq!(near(items), ["best", "close", "edge"]);
	}

	#[test]
	fn far_from_every_cluster_near_reaches_further() {
		let items = vec![
			("best", Some(ms(200))),
			("quarter", Some(ms(250))),
			("past", Some(ms(251))),
		];
		assert_eq!(near(items), ["best", "quarter"]);
	}

	#[test]
	fn with_nothing_measured_everything_is_near() {
		assert_eq!(near(vec![("a", None), ("b", None)]), ["a", "b"]);
	}

	#[test]
	fn a_cluster_weighs_its_size_its_fill_and_bars_priority() {
		// Same size, but BAR steers players away from EU5.
		assert!(weight("Host[EU5]", 0) < weight("Host[EU4]", 0) / 5.0);
		// Bigger draws more, until it fills.
		assert!(weight("Host[EU7]", 0) > weight("Host[EU6]", 0));
		assert!(weight("Host[EU7]", 200) < weight("Host[EU6]", 0));
		// Full is nothing, and past full too: Chobby's own sum turns positive
		// again there.
		assert_eq!(weight("Host[EU7]", 250), 0.0);
		assert_eq!(weight("Host[EU7]", 300), 0.0);
		assert_eq!(weight("ModsHost1", 0), 80.0);
	}

	#[test]
	fn near_clusters_are_drawn_by_their_weight() {
		let spares = [
			room(1, "Host[EU3]", "10.0.0.1"),
			room(2, "Host[EU7]", "10.0.0.2"),
			room(3, "Host[US1]", "10.0.0.3"),
		];
		let rtts: Rtts = [
			("10.0.0.1".parse().unwrap(), ms(20)),
			("10.0.0.2".parse().unwrap(), ms(25)),
			("10.0.0.3".parse().unwrap(), ms(140)),
		]
		.into();
		let load = |cluster: &str| if cluster == "Host[EU3]" { 4 } else { 25 };
		let picked: Vec<u32> = (0..100)
			.map(|i| pick(&spares, &rtts, load, f64::from(i) / 100.0).unwrap())
			.collect();
		let times = |id| picked.iter().filter(|&&got| got == id).count();
		// EU3 is small and half-wanted, EU7 big and mostly empty; US1 is far.
		assert!((1..10).contains(&times(1)), "EU3 drawn {} times", times(1));
		assert_eq!(times(3), 0);
	}

	#[test]
	fn the_roll_spreads_the_choice() {
		let spares = [
			room(1, "Host[EU1]", "10.0.0.1"),
			room(2, "Host[EU1]", "10.0.0.1"),
			room(3, "Host[EU2]", "10.0.0.2"),
			room(4, "Host[EU2]", "10.0.0.2"),
		];
		let rtts = Rtts::new();
		let picked: std::collections::BTreeSet<u32> = (0..20)
			.map(|i| pick(&spares, &rtts, |_| 0, f64::from(i) / 20.0).unwrap())
			.collect();
		assert_eq!(picked.into_iter().collect::<Vec<_>>(), [1, 2, 3, 4]);
	}

	#[test]
	fn a_cluster_nobody_could_reach_comes_after_ones_that_answered() {
		let spares = [
			room(1, "Host[EU1]", "10.0.0.1"),
			room(2, "Host[EU1]", "10.0.0.1"),
			room(3, "Host[EU2]", "10.0.0.2"),
		];
		let rtts: Rtts = [("10.0.0.2".parse().unwrap(), ms(30))].into();
		assert_eq!(pick(&spares, &rtts, |_| 0, 0.5), Some(3));
	}

	#[test]
	fn choices_are_each_cluster_once_nearest_first_unmeasured_last() {
		let spares = [
			room(1, "Host[US1]", "10.0.0.3"),
			room(2, "Host[AU1]", "10.0.0.4"),
			room(3, "Host[EU2]", "10.0.0.2"),
			room(4, "Host[EU2]", "10.0.0.2"),
			room(5, "Host[EU1]", "10.0.0.1"),
		];
		let rtts: Rtts = [
			("10.0.0.1".parse().unwrap(), ms(35)),
			("10.0.0.2".parse().unwrap(), ms(20)),
			("10.0.0.3".parse().unwrap(), ms(140)),
		]
		.into();
		assert_eq!(
			choices(&spares, &rtts),
			[
				("Host[EU2]".to_owned(), Some(ms(20))),
				("Host[EU1]".to_owned(), Some(ms(35))),
				("Host[US1]".to_owned(), Some(ms(140))),
				("Host[AU1]".to_owned(), None),
			]
		);
	}

	#[test]
	fn nothing_to_take_is_none() {
		assert_eq!(pick(&[], &Rtts::new(), |_| 0, 0.5), None);
	}
}
