//! What a film's battles give it: which shots, and those that are here.

use std::path::Path;

use serde::Serialize;
use ts_rs::TS;

use crate::shelf::Shelf;
use crate::shots::{Choices, FootageMoment, Scan, Shot, choose};

/// A shot whose stills can be asked for.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "FilmedShot.ts")]
pub struct FilmedShot {
	pub key: String,
	#[serde(flatten)]
	#[ts(flatten)]
	pub shot: Shot,
}

/// One battle's footage, and what was counted in it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Footage {
	/// What the stills are asked for by.
	pub battle: String,
	/// The map's width and height in elmos (the engine's unit).
	pub map: Option<(i32, i32)>,
	/// In the order they happened.
	pub shots: Vec<FilmedShot>,
	/// The player's income in metal at whole seconds: the frame, and how much.
	pub metal: Vec<(i32, f64)>,
	/// The damage the player had done at each frame of the approach.
	pub damage: Vec<f64>,
	pub boss_kills: u32,
}

/// How far the work on one battle is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct BattleStages {
	pub searched: bool,
	/// How many shots it gets, which is known when every battle is searched.
	pub planned: Option<usize>,
	/// How many of them are here.
	pub filmed: usize,
	/// Why it cannot be filmed, where its search found that out.
	#[serde(skip_serializing_if = "Option::is_none")]
	#[ts(optional)]
	pub unfit: Option<String>,
}

/// A film's footage: each battle's, or `None` for one without any shot.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Reel {
	pub battles: Vec<Option<Footage>>,
	pub stages: Vec<BattleStages>,
	/// Nothing is left to be filmed.
	pub whole: bool,
}

/// The shots of each of a film's battles. The first is the main one: it has
/// its highlights besides what goes behind its card, and only a battle that
/// was won has a card. `None` is a battle nothing is known of.
pub fn plan(battles: &[Option<(&Scan, bool)>]) -> Vec<Vec<Shot>> {
	plan_of(battles, |_, _| true)
}

/// The plan with only those shots of a battle, by its place, that `may` be in.
fn plan_of(
	battles: &[Option<(&Scan, bool)>],
	may: impl Fn(usize, &Shot) -> bool,
) -> Vec<Vec<Shot>> {
	let mut main = match battles.first() {
		Some(Some((scan, _))) => scan.highlights(),
		_ => Vec::new(),
	};
	let choices: Vec<Choices> = battles
		.iter()
		.enumerate()
		.map(|(at, battle)| {
			let choices = match battle {
				Some((scan, true)) => scan.choices(if at == 0 { &main } else { &[] }),
				_ => Choices::default(),
			};
			// `choose` gives a battle's shot the card of its place.
			let card = u8::try_from(at + 1).ok();
			choices.map(|shot| {
				shot.map(|shot| Shot { card, ..shot })
					.filter(|shot| may(at, shot))
			})
		})
		.collect();
	main.retain(|shot| may(0, shot));
	let mut shots = vec![main];
	shots.resize(battles.len().max(1), Vec::new());
	for (shots, card) in shots.iter_mut().zip(choose(&choices)) {
		shots.extend(card);
		shots.sort_by_key(|shot| shot.start);
	}
	shots
}

/// What is here of the battles kept in `home` under their names, each with
/// whether it was won and how long the recording that is here is, in frames.
/// What was filmed for an earlier plan is as good.
pub fn here(home: &Path, battles: &[(String, bool, Option<i32>)]) -> Reel {
	let shelves: Vec<Shelf> = battles
		.iter()
		.map(|(name, ..)| Shelf::new(home.join(name)))
		.collect();
	let scans: Vec<Option<Scan>> = shelves.iter().map(Shelf::scan).collect();
	let known: Vec<_> = scans
		.iter()
		.zip(battles)
		.map(|(scan, (_, won, _))| scan.as_ref().map(|scan| (scan, *won)))
		.collect();
	// A battle that cannot be filmed is searched, and gets no shot.
	let unfit: Vec<Option<String>> = (shelves.iter().zip(&scans).zip(battles))
		.map(|((shelf, scan), (.., frames))| match scan {
			Some(_) => None,
			None => shelf.unfit((*frames)?),
		})
		.collect();
	let searched = |at: usize| scans[at].is_some() || unfit[at].is_some();
	let has = |at: usize, shot: &Shot| shelves[at].has(shot);
	let planned = (0..scans.len()).all(searched).then(|| plan(&known));
	let filmed = plan_of(&known, has);
	let stages: Vec<BattleStages> = (0..scans.len())
		.map(|at| {
			let shots = planned.as_ref().unwrap_or(&filmed)[at].iter();
			BattleStages {
				searched: searched(at),
				planned: planned.as_ref().map(|_| shots.len()),
				filmed: shots.filter(|shot| has(at, shot)).count(),
				unfit: unfit[at].clone(),
			}
		})
		.collect();
	let whole = stages.iter().all(|at| at.planned == Some(at.filmed));
	let battles = filmed
		.into_iter()
		.zip(scans)
		.zip(battles)
		.map(|((shots, scan), (name, ..))| {
			let scan = scan?;
			let wide = shots
				.iter()
				.find(|shot| shot.moment == FootageMoment::Wide)
				.map(|shot| shot.start);
			(!shots.is_empty()).then(|| Footage {
				battle: name.clone(),
				map: scan.map,
				damage: wide.map_or_else(Vec::new, |start| scan.damage_during(start)),
				boss_kills: scan.boss_kills(),
				metal: scan.metal,
				shots: shots
					.into_iter()
					.map(|shot| FilmedShot {
						key: shot.key(),
						shot,
					})
					.collect(),
			})
		})
		.collect();
	Reel {
		battles,
		stages,
		whole,
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::shots::SHOT;

	#[test]
	fn a_film_has_what_was_filmed_whole_and_only_wins_have_cards() {
		let dir = tempfile::tempdir().unwrap();
		let fight = |frame: i32| format!("{frame} 500 700 5000 1\n");
		for (name, frame) in [("main", 1000), ("lost", 2000)] {
			std::fs::write(dir.path().join("1-impacts.txt"), fight(frame)).unwrap();
			std::fs::write(dir.path().join("1-moments.txt"), "map 8192 4096\n").unwrap();
			std::fs::write(dir.path().join("1-metal.txt"), "30 2.5\n").unwrap();
			Shelf::new(dir.path().join(name))
				.keep_scan(dir.path(), 1, 5000, true)
				.unwrap();
		}
		let battles = [("main", true), ("lost", false), ("gone", true)]
			.map(|(name, won)| (name.to_owned(), won, None));
		assert_eq!(here(dir.path(), &battles).battles, [None, None, None]);

		for (shot, stills) in [
			("wide-730", SHOT),
			("damage-910", SHOT),
			("damage-910-1", 9),
		] {
			filmed(&dir.path().join("main").join(shot), stills);
		}
		let [Some(main), None, None] = &here(dir.path(), &battles).battles[..] else {
			panic!("only the main battle was filmed");
		};
		let keys: Vec<_> = main.shots.iter().map(|shot| shot.key.as_str()).collect();
		assert_eq!(keys, ["wide-730", "damage-910"]);
		assert_eq!(main.map, Some((8192, 4096)));
		assert_eq!(main.damage.last(), Some(&0.0));
	}

	fn filmed(folder: &Path, stills: i32) {
		std::fs::create_dir_all(folder).unwrap();
		for number in 0..stills {
			std::fs::write(folder.join(format!("{number:03}.jpg")), "").unwrap();
		}
	}

	/// The second battle was filmed when nothing was known of the first, whose
	/// search then takes the shot the second had.
	#[test]
	fn what_was_filmed_stays_in_the_film_when_the_plan_changes() {
		let dir = tempfile::tempdir().unwrap();
		let search = |name: &str| {
			for (file, text) in [
				("impacts", "1000 500 700 5000 1\n"),
				("moments", ""),
				("metal", ""),
			] {
				std::fs::write(dir.path().join(format!("1-{file}.txt")), text).unwrap();
			}
			Shelf::new(dir.path().join(name))
				.keep_scan(dir.path(), 1, 5000, true)
				.unwrap();
		};
		let battles = ["first", "second"].map(|name| (name.to_owned(), true, None));
		search("second");
		filmed(&dir.path().join("second").join("damage-910-2"), SHOT);
		let before = here(dir.path(), &battles);
		assert!(before.battles[1].is_some() && !before.whole);
		let stage = |searched, planned, filmed| BattleStages {
			searched,
			planned,
			filmed,
			unfit: None,
		};
		assert_eq!(before.stages, [stage(false, None, 0), stage(true, None, 1)]);

		search("first");
		let after = here(dir.path(), &battles);
		assert_eq!(after.battles, before.battles);
		assert!(!after.whole, "the first is still to be filmed");
		let shots = after.stages[0].planned.unwrap();
		assert!(shots > 1);

		// A shot counts once all of it is here.
		filmed(&dir.path().join("first").join("wide-730"), SHOT);
		filmed(&dir.path().join("first").join("damage-910"), SHOT - 1);
		let on = here(dir.path(), &battles);
		assert_eq!(on.stages[0], stage(true, Some(shots), 1));
	}

	#[test]
	fn a_film_is_whole_when_nothing_is_left_to_be_filmed() {
		let dir = tempfile::tempdir().unwrap();
		for (name, text) in [("impacts", ""), ("moments", ""), ("metal", "")] {
			std::fs::write(dir.path().join(format!("1-{name}.txt")), text).unwrap();
		}
		let battles = [("quiet".to_owned(), true, None)];
		assert!(!here(dir.path(), &battles).whole);
		Shelf::new(dir.path().join("quiet"))
			.keep_scan(dir.path(), 1, 5000, true)
			.unwrap();
		assert_eq!(
			here(dir.path(), &battles),
			Reel {
				battles: vec![None],
				stages: vec![BattleStages {
					searched: true,
					planned: Some(0),
					filmed: 0,
					unfit: None,
				}],
				whole: true
			}
		);
	}

	#[test]
	fn a_battle_that_cannot_be_filmed_leaves_nothing_to_do_and_says_why() {
		let dir = tempfile::tempdir().unwrap();
		Shelf::new(dir.path().join("lost"))
			.keep_unfit(9000, "it went another way")
			.unwrap();
		let battles = |frames| [("lost".to_owned(), true, frames)];
		let reel = here(dir.path(), &battles(Some(9000)));
		assert!(reel.whole);
		assert_eq!(
			reel.stages,
			[BattleStages {
				searched: true,
				planned: Some(0),
				filmed: 0,
				unfit: Some("it went another way".to_owned()),
			}]
		);
		// Another recording under its name, or none, was not searched.
		for frames in [Some(9030), None] {
			let reel = here(dir.path(), &battles(frames));
			assert!(!reel.whole && !reel.stages[0].searched, "{frames:?}");
		}
	}
}
