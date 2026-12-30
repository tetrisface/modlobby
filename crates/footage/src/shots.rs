//! Which moments of a battle are worth filming: the bursts of damage and
//! kills that fit in one view of the camera, a narrow escape, and how it ended.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Frames of the game in a second.
pub const FPS: i32 = 30;
/// A burst is counted over three seconds.
const BURST: i32 = 3 * FPS;
/// The frames of one shot.
pub const SHOT: i32 = 6 * FPS;
/// Half the side of the square a burst fits in, in elmos (the engine's unit).
const STRIDE: i32 = 320;
/// The game is not steady before this frame.
const FIRST: i32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum FootageMoment {
	/// The approach to the first fight, from afar.
	Wide,
	Damage,
	Kills,
	/// The player's commander nearly died, and lived.
	Close,
	/// Damage to a boss.
	Boss,
	BossDown,
	CommanderDown,
	/// The player's first hit.
	Opening,
}

/// Six seconds of the battle and what the camera looks at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Shot {
	pub start: i32,
	pub x: i32,
	pub z: i32,
	pub moment: FootageMoment,
	/// The place of the card it goes behind, from 1: each place has a camera
	/// move of its own. `None` for a shot that is a scene by itself.
	pub card: Option<u8>,
	/// How much was done at each frame that counts.
	pub hits: Vec<(i32, f64)>,
	/// Where it was done from.
	pub origin: Option<(i32, i32)>,
}

impl Shot {
	fn new(start: i32, (x, z): (i32, i32), moment: FootageMoment) -> Self {
		Self {
			start,
			x,
			z,
			moment,
			card: None,
			hits: Vec::new(),
			origin: None,
		}
	}

	/// What its stills are kept under: another camera move is another shot.
	pub fn key(&self) -> String {
		let card = self.card.map(|card| format!("-{card}")).unwrap_or_default();
		format!("{:?}-{}{card}", self.moment, self.start).to_lowercase()
	}
}

/// One hit by the player: `scan.lua`'s `impacts.txt`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Impact {
	frame: i32,
	x: i32,
	z: i32,
	damage: f64,
	kills: f64,
	from: Option<(i32, i32)>,
	boss: bool,
}

/// A boss or commander that died.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Death {
	frame: i32,
	/// The player's own finishing blow.
	mine: bool,
	/// Frames since the player last hit it, or below zero.
	age: i32,
	at: (i32, i32),
	from: Option<(i32, i32)>,
}

/// What a run through the battle without pictures found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scan {
	pub map: Option<(i32, i32)>,
	/// The player's income in metal, at whole seconds.
	pub metal: Vec<(i32, f64)>,
	impacts: Vec<Impact>,
	home: Option<(i32, i32)>,
	/// The last to die of each.
	boss: Option<Death>,
	commander: Option<Death>,
	boss_kills: u32,
	/// Escapes: the frame, where, and the share of health left.
	escapes: Vec<(i32, (i32, i32), f64)>,
	/// The frame the game was over at.
	end: i32,
}

/// Both, or neither where the game did not know: it writes -1.
fn known(x: i32, z: i32) -> Option<(i32, i32)> {
	(x >= 0 && z >= 0).then_some((x, z))
}

impl Scan {
	/// Reads the three files `scan.lua` writes. A line that is not one of
	/// theirs, or not from this battle's time, is passed over: the game's own
	/// scripts can write there too.
	pub fn read(impacts: &str, moments: &str, metal: &str, end: i32) -> Self {
		let mut scan = Self {
			end,
			impacts: impacts
				.lines()
				.filter_map(impact)
				.filter(|hit| (0..=end).contains(&hit.frame))
				.collect(),
			metal: metal
				.lines()
				.filter_map(|line| {
					let (frame, income) = line.split_once(' ')?;
					Some((frame.parse().ok()?, income.parse().ok()?))
				})
				.collect(),
			..Self::default()
		};
		for line in moments.lines() {
			scan.moment(line);
		}
		scan
	}

	fn moment(&mut self, line: &str) -> Option<()> {
		let (kind, rest) = line.split_once(' ')?;
		let numbers: Vec<f64> = rest
			.split(' ')
			.map(str::parse)
			.collect::<Result<_, _>>()
			.ok()?;
		let whole: Vec<i32> = numbers.iter().map(|number| *number as i32).collect();
		if kind != "map" && kind != "start" && !(0..=self.end).contains(whole.first()?) {
			return None;
		}
		match (kind, whole.as_slice()) {
			("map", [width, height]) => self.map = Some((*width, *height)),
			("start", [x, z]) => self.home = Some((*x, *z)),
			("close", [frame, x, z, _]) => self.escapes.push((*frame, (*x, *z), numbers[3])),
			("boss" | "commander", [frame, mine, age, x, z, from_x, from_z]) => {
				let death = Death {
					frame: *frame,
					mine: *mine == 1,
					age: *age,
					at: (*x, *z),
					from: known(*from_x, *from_z),
				};
				if kind == "boss" {
					self.boss_kills += u32::from(death.mine);
					self.boss = Some(death);
				} else {
					self.commander = Some(death);
				}
			}
			_ => {}
		}
		Some(())
	}

	/// A search that did not see the battle's end: what is counted to the end
	/// is not said, and neither is which death was the last.
	pub fn cut(mut self) -> Self {
		self.boss_kills = 0;
		self.boss = None;
		self.commander = None;
		self
	}

	/// Bosses the player finished.
	pub fn boss_kills(&self) -> u32 {
		self.boss_kills
	}

	/// The damage the player had done at each frame of a shot from `start`.
	pub fn damage_during(&self, start: i32) -> Vec<f64> {
		let mut done = vec![0.0; SHOT as usize];
		for hit in &self.impacts {
			if hit.frame < start + SHOT {
				done[(hit.frame - start).max(0) as usize] += hit.damage;
			}
		}
		let mut sum = 0.0;
		for frame in &mut done {
			sum += *frame;
			*frame = f64::round(sum);
		}
		done
	}

	/// The shots of the film's main battle, in the order they happen: the
	/// approach, the hardest hits, the most kills and the closest escape.
	pub fn highlights(&self) -> Vec<Shot> {
		let damage = self.strongest(FootageMoment::Damage, None);
		let kills = self.strongest(FootageMoment::Kills, damage.as_ref());
		let mut shots: Vec<Shot> = [damage, kills].into_iter().flatten().collect();
		shots.sort_by_key(|shot| shot.start);
		if let Some(first) = shots.first()
			&& first.start >= SHOT + FIRST
		{
			let approach = Shot::new(first.start - SHOT, (first.x, first.z), FootageMoment::Wide);
			shots.push(approach);
		}
		let escape = self
			.escapes
			.iter()
			.map(|(frame, at, health)| {
				let mut shot = Shot::new(frame - SHOT / 2, *at, FootageMoment::Close);
				shot.hits.push((*frame, *health));
				shot
			})
			.filter(|escape| {
				escape.start >= FIRST
					&& shots
						.iter()
						.all(|shot| (escape.start - shot.start).abs() >= SHOT)
			})
			.min_by(|a, b| a.hits[0].1.total_cmp(&b.hits[0].1));
		shots.extend(escape);
		shots.sort_by_key(|shot| shot.start);
		shots
	}

	/// What could go behind the battle's card, by [`Choices`]' order.
	pub fn choices(&self, highlights: &[Shot]) -> Choices {
		let damage = highlights
			.iter()
			.find(|shot| shot.moment == FootageMoment::Damage)
			.cloned()
			.or_else(|| self.strongest(FootageMoment::Damage, None));
		let opening = self
			.impacts
			.iter()
			.find(|hit| hit.damage > 0.0)
			.filter(|hit| damage.as_ref().is_some_and(|shot| hit.frame < shot.start))
			.and_then(|hit| {
				self.around(FootageMoment::Opening, hit.frame, (hit.x, hit.z), hit.from)
			});
		[
			self.finish(),
			self.strongest(FootageMoment::Boss, None),
			damage,
			self.strongest(FootageMoment::Kills, None),
			opening,
		]
		.map(|shot| {
			shot.map(|shot| Shot {
				origin: shot.origin.or(self.home),
				..shot
			})
		})
	}

	/// The death that ended it, if the player hit that boss or commander in
	/// its last minute.
	fn finish(&self) -> Option<Shot> {
		let (death, moment) = match (self.boss, self.commander) {
			(Some(boss), _) => (boss, FootageMoment::BossDown),
			(None, Some(commander)) => (commander, FootageMoment::CommanderDown),
			(None, None) => return None,
		};
		let took_part = death.mine || (0..=60 * FPS).contains(&death.age);
		took_part
			.then(|| self.around(moment, death.frame, death.at, death.from))
			.flatten()
	}

	/// A shot with `frame` in its middle, where the game leaves room for one.
	fn around(
		&self,
		moment: FootageMoment,
		frame: i32,
		at: (i32, i32),
		origin: Option<(i32, i32)>,
	) -> Option<Shot> {
		// A last death and the game's end may come in the same frame.
		let limit = self.end.max(frame + 1);
		let start = (frame - SHOT / 2).min(limit - SHOT).max(FIRST);
		let fits = start <= frame && frame <= self.end && start + SHOT <= limit;
		(fits && known(at.0, at.1).is_some()).then(|| Shot {
			origin,
			..Shot::new(start, at, moment)
		})
	}

	/// The three seconds in one place with the most of `what`, clear of
	/// `other`.
	fn strongest(&self, what: FootageMoment, other: Option<&Shot>) -> Option<Shot> {
		let hits: Vec<(&Impact, f64)> = self
			.impacts
			.iter()
			.filter(|hit| what != FootageMoment::Boss || hit.boss)
			.map(|hit| {
				let kills = what == FootageMoment::Kills;
				(hit, if kills { hit.kills } else { hit.damage })
			})
			.filter(|(_, weight)| *weight > 0.0)
			.collect();

		let mut windows: HashMap<(i32, i32), Window> = HashMap::new();
		let mut best: Option<(f64, i32, Vec<(i32, Cluster)>)> = None;
		for frame_hits in hits.chunk_by(|(a, _), (b, _)| a.frame == b.frame) {
			let frame = frame_hits[0].0.frame;
			for (cell, cluster) in clusters(frame_hits) {
				let window = windows.entry(cell).or_default();
				window.add(frame, cluster);
				if best
					.as_ref()
					.is_some_and(|(high, ..)| window.total <= *high)
				{
					continue;
				}
				let first = window.held[0].0;
				let start = ((first + frame - SHOT) / 2).min(self.end - SHOT).max(FIRST);
				let clear = other.is_none_or(|other| (start - other.start).abs() >= SHOT);
				let holds = start <= first && frame < start + SHOT && start + SHOT <= self.end;
				if clear && holds {
					best = Some((window.total, start, window.held.iter().copied().collect()));
				}
			}
		}

		let (total, start, held) = best?;
		let mean = |of: fn(&Cluster) -> f64, weight: f64| {
			(held.iter().map(|(_, cluster)| of(cluster)).sum::<f64>() / weight).round() as i32
		};
		let known = held.iter().map(|(_, cluster)| cluster.known).sum::<f64>();
		Some(Shot {
			hits: held.iter().map(|(frame, c)| (*frame, c.weight)).collect(),
			origin: (known > 0.0).then(|| (mean(|c| c.from_x, known), mean(|c| c.from_z, known))),
			..Shot::new(start, (mean(|c| c.x, total), mean(|c| c.z, total)), what)
		})
	}
}

fn impact(line: &str) -> Option<Impact> {
	let mut words = line.split(' ');
	let mut number = || {
		let number: f64 = words.next()?.parse().ok()?;
		number.is_finite().then_some(number)
	};
	let (frame, x, z) = (number()?, number()?, number()?);
	let (damage, kills) = (number()?, number()?);
	let from = number().zip(number());
	Some(Impact {
		frame: frame as i32,
		x: x as i32,
		z: z as i32,
		damage,
		kills,
		from: from.and_then(|(x, z)| known(x as i32, z as i32)),
		boss: words.next() == Some("boss"),
	})
}

/// Hits in one square at one frame, each place weighed by what it did.
#[derive(Debug, Clone, Copy, Default)]
struct Cluster {
	weight: f64,
	x: f64,
	z: f64,
	/// The weight of those whose firing place is known.
	known: f64,
	from_x: f64,
	from_z: f64,
}

/// One frame's hits by square. The squares overlap by half their side, so a
/// blast on the edge of one is whole in another.
fn clusters(hits: &[(&Impact, f64)]) -> Vec<((i32, i32), Cluster)> {
	let mut cells: Vec<((i32, i32), Cluster)> = Vec::new();
	let mut places: HashMap<(i32, i32), usize> = HashMap::new();
	for (hit, weight) in hits {
		let (column, row) = (hit.x.div_euclid(STRIDE), hit.z.div_euclid(STRIDE));
		for cell in [
			(column, row),
			(column, row - 1),
			(column - 1, row),
			(column - 1, row - 1),
		] {
			let place = *places.entry(cell).or_insert_with(|| {
				cells.push((cell, Cluster::default()));
				cells.len() - 1
			});
			let cluster = &mut cells[place].1;
			cluster.weight += weight;
			cluster.x += weight * f64::from(hit.x);
			cluster.z += weight * f64::from(hit.z);
			if let Some((x, z)) = hit.from {
				cluster.known += weight;
				cluster.from_x += weight * f64::from(x);
				cluster.from_z += weight * f64::from(z);
			}
		}
	}
	cells
}

/// A square's last three seconds.
#[derive(Default)]
struct Window {
	held: VecDeque<(i32, Cluster)>,
	total: f64,
}

impl Window {
	fn add(&mut self, frame: i32, cluster: Cluster) {
		while let Some((_, old)) = self.held.pop_front_if(|(held, _)| *held <= frame - BURST) {
			self.total -= old.weight;
		}
		self.total += cluster.weight;
		self.held.push_back((frame, cluster));
	}
}

/// What could go behind a battle's card, the rarest first: how it ended, a
/// burst on a boss, the hardest hits, the most kills, the first hit.
pub type Choices = [Option<Shot>; 5];

/// One shot for each battle, as different as they can be: a rare moment is
/// kept for the battle that has it, and the earlier battle goes first.
pub fn choose(battles: &[Choices]) -> Vec<Option<Shot>> {
	let mut ways: Vec<Vec<Option<usize>>> = vec![Vec::new()];
	for choices in battles {
		let kinds: Vec<Option<usize>> = (0..choices.len())
			.filter(|kind| choices[*kind].is_some())
			.map(Some)
			.collect();
		let kinds = if kinds.is_empty() { vec![None] } else { kinds };
		ways = ways
			.iter()
			.flat_map(|way| {
				kinds
					.iter()
					.map(move |kind| way.iter().copied().chain([*kind]).collect())
			})
			.collect();
	}
	let worth = |way: &Vec<Option<usize>>| {
		let shown: [bool; 5] = std::array::from_fn(|kind| way.contains(&Some(kind)));
		let earlier: Vec<_> = way.iter().map(|kind| std::cmp::Reverse(*kind)).collect();
		(shown, earlier)
	};
	let best = ways.into_iter().max_by_key(worth).unwrap_or_default();
	battles
		.iter()
		.zip(best)
		.zip(1..)
		.map(|((choices, kind), card)| {
			Some(Shot {
				card: Some(card),
				..choices[kind?].clone()?
			})
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;
	use FootageMoment::*;

	fn scan(impacts: &str, moments: &str, end: i32) -> Scan {
		Scan::read(impacts, moments, "", end)
	}

	/// The boss that died last before the cut may not be the battle's last.
	#[test]
	fn a_search_cut_short_knows_no_last_death() {
		let whole = scan(
			"1400 300 500 2500 1\n",
			"boss 1400 1 0 300 500 -1 -1\n",
			3500,
		);
		assert_eq!(
			whole.choices(&[])[0].as_ref().map(|shot| shot.moment),
			Some(BossDown)
		);
		assert_eq!(whole.cut().choices(&[])[0], None);
	}

	/// The findings pass through the game's own scripts.
	#[test]
	fn findings_no_battle_can_have_are_passed_over() {
		let odd = scan(
			"-2147483648 9 9 5 0\n2147483647 9 9 5 0\n500 9 9 inf 0\n500 9 9 NaN 0\n",
			"boss 2147483647 1 0 9 9 -1 -1\nclose -2147483648 9 9 0.01\n",
			5000,
		);
		assert_eq!(odd, scan("", "", 5000));
	}

	#[test]
	fn two_fights_share_neither_credit_nor_pictures() {
		let scan = scan(
			"200 639 120 400 0\n200 639 120 200 0\n201 641 120 600 1\n\
			 202 640 120 0 1\n203 641 120 0 1\n410 610 120 800 0\n\
			 410 3000 120 800 0\n600 610 120 0 1\n689 630 120 0 1\n",
			"",
			720,
		);
		let shots = scan.highlights();
		let [damage, kills] = shots.as_slice() else {
			panic!("{shots:?}");
		};
		assert_eq!((damage.start, damage.x, damage.z), (110, 640, 120));
		assert_eq!(damage.moment, Damage);
		assert_eq!(damage.hits, [(200, 600.0), (201, 600.0)]);
		assert_eq!((kills.start, kills.x, kills.z), (720 - SHOT, 620, 120));
		assert_eq!(kills.moment, Kills);
		assert_eq!(kills.hits, [(600, 1.0), (689, 1.0)]);
	}

	#[test]
	fn one_blast_is_one_shot_even_if_it_did_the_most_of_both() {
		let shots = scan("180 500 700 5000 0\n180 500 700 0 1\n", "", 400).highlights();
		assert_eq!(shots.len(), 1);
		assert_eq!(shots[0].moment, Damage);
	}

	#[test]
	fn a_battle_keeps_both_angles_on_a_fight_and_the_closest_escape_clear_of_it() {
		let scan = scan(
			"1400 300 500 2500 1\n",
			"map 8192 4096\nclose 1400 300 500 0.02\nclose 2200 600 200 0.09\n\
			 boss 1400 1 0 300 500 -1 -1\n",
			3500,
		);
		let mut shots = scan.highlights();
		let choices = scan.choices(&shots);
		shots.extend(choose(&[choices]).into_iter().flatten());
		shots.sort_by_key(|shot| shot.start);
		let angles: Vec<_> = shots.iter().map(|shot| (shot.moment, shot.card)).collect();
		assert_eq!(
			angles,
			[
				(Wide, None),
				(Damage, None),
				(BossDown, Some(1)),
				(Close, None)
			]
		);
		let keys: Vec<_> = shots.iter().map(Shot::key).collect();
		assert_eq!(
			keys,
			["wide-1130", "damage-1310", "bossdown-1310-1", "close-2110"]
		);
		assert_eq!(shots[3].x, 600);
		assert_eq!(scan.boss_kills(), 1);
		assert_eq!(scan.map, Some((8192, 4096)));
	}

	#[test]
	fn damage_so_far_holds_all_before_the_shot_and_none_after() {
		let scan = scan(
			"100 0 0 450 1\n200 3000 1000 800 0\n201 70 80 0 1\n379 0 0 10 0\n380 0 0 9999 1\n",
			"",
			9000,
		);
		let done = scan.damage_during(200);
		assert_eq!(done.len(), SHOT as usize);
		assert_eq!(done[..2], [1250.0, 1250.0]);
		assert_eq!(done[done.len() - 2..], [1250.0, 1260.0]);
	}

	#[test]
	fn a_burst_on_a_boss_looks_from_the_army_that_fired_it() {
		let nothing = scan("", "start 3000 1000\n", 20_000);
		assert_eq!(nothing.choices(&[]), [None, None, None, None, None]);
		let scan = scan(
			"25100 500 500 9000 0 300 500 unit\n32000 100 200 300 0 500 200 boss\n\
			 32030 100 200 100 0 900 200 boss\n32030 2300 600 200 0 2300 500 boss\n",
			"start 3000 1000\n",
			50_000,
		);
		let [_, boss, ..] = scan.choices(&[]);
		let boss = boss.unwrap();
		assert!(boss.start < 32_000 && 32_030 < boss.start + SHOT);
		assert_eq!((boss.x, boss.z, boss.origin), (100, 200, Some((600, 200))));
	}

	#[test]
	fn an_assist_in_the_last_minute_films_the_death_and_credits_no_kill() {
		let finish = |moments: &str| {
			let scan = scan("46100 900 800 3600 0 700 60 boss\n", moments, 48_000);
			assert_eq!(scan.boss_kills(), u32::from(moments.contains(" 1 0 ")));
			let [finish, ..] = scan.choices(&[]);
			finish
		};
		let shot = finish("boss 47900 0 1800 50 80 700 60\n").unwrap();
		assert!(shot.start <= 47_900 && 47_900 < shot.start + SHOT && shot.start + SHOT <= 48_000);
		assert_eq!((shot.x, shot.z, shot.origin), (50, 80, Some((700, 60))));
		assert_eq!(shot.moment, BossDown);
		// Hits on another boss, or longer ago, do not count.
		for age in [-1, 1801] {
			let moments =
				format!("boss 47900 1 0 900 800 700 60\nboss 47930 0 {age} 50 80 700 60\n");
			assert_eq!(finish(&moments), None);
		}
	}

	#[test]
	fn three_battles_show_three_moments_with_the_rare_ones_where_they_happened() {
		let boss = scan(
			"21000 900 800 5000 0 -1 -1 unit\n46000 200 300 3500 0 300 500 boss\n",
			"start 900 300\nboss 47900 0 100 50 80 700 60\n",
			48_000,
		);
		let army = "21000 900 800 5000 0 -1 -1 unit\n48000 90 60 0 1 800 70 commander\n";
		let commander = scan(
			army,
			"start 900 300\ncommander 48000 1 -1 90 60 800 70\n",
			48_000,
		);
		let neither = scan(army, "start 900 300\n", 48_000);
		let chosen = choose(&[boss, commander, neither].map(|scan| scan.choices(&[])));
		let chosen: Vec<Shot> = chosen.into_iter().flatten().collect();
		let moments: Vec<_> = chosen.iter().map(|shot| shot.moment).collect();
		assert_eq!(moments, [Boss, CommanderDown, Damage]);
		assert_eq!(chosen[1].start + SHOT - 1, 48_000);
		// With no firing place known, the player's start stands in for it.
		assert_eq!(chosen[2].origin, Some((900, 300)));
	}

	#[test]
	fn battles_alike_show_different_moments_and_one_without_any_shows_none() {
		let fight = scan(
			"17000 80 80 25 0\n21000 80 80 4000 0\n24000 700 300 0 1\n",
			"",
			25_000,
		);
		let some = fight.choices(&[]);
		let none = Choices::default();
		let chosen = choose(&[some.clone(), none, some.clone(), some]);
		let moments: Vec<_> = chosen
			.iter()
			.map(|shot| shot.as_ref().map(|shot| shot.moment))
			.collect();
		assert_eq!(moments, [Some(Damage), None, Some(Kills), Some(Opening)]);
	}
}
