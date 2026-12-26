//! lavabalance's ratings for the room we are in.
//!
//! The `lava` crate holds the mirrored document and says whether a room is a
//! lava room; this joins the two to the room as the server shows it.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use ::lava::{LavaRoom, LavaStart};
use lobby_ui::GameSeatView;
use tauri::State;

use crate::commands::Result;
use crate::state::App;

/// What the running game started on, held to its end: a rating moves while a
/// game runs, as the game before it is counted.
///
/// A game is told from the next by its seats, and let go of when a lava room
/// is asked about with no game in it.
#[derive(Default)]
pub struct Started(Mutex<Option<(Vec<GameSeatView>, LavaStart)>>);

impl Started {
	/// `rate` reads the seats' ratings as they are now: once a game, or until
	/// it has ones fresh enough to hold.
	fn of(
		&self,
		seats: Option<&[GameSeatView]>,
		rate: impl FnOnce(&[GameSeatView]) -> LavaRoom,
	) -> Option<LavaStart> {
		let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
		let kept = held.take().filter(|(of, _)| Some(of.as_slice()) == seats);
		*held = kept.or_else(|| {
			let seats = seats?;
			let LavaRoom {
				stale,
				model,
				members,
				..
			} = rate(seats);
			(!stale).then(|| (seats.to_vec(), LavaStart { model, members }))
		});
		held.as_ref().map(|(_, start)| start.clone())
	}
}

/// The online room's people as lavabalance rates them, or `None` when the
/// room is not a lava room, there is no room, or no ratings have been read.
///
/// Not gated on the pve.bar setting: like the widget usage document beside
/// it, this is one public document fetched as it is, with nothing about the
/// room or its people sent along.
#[tauri::command]
pub async fn lava_room(app: State<'_, App>) -> Result<Option<LavaRoom>> {
	let snapshot = app.client.snapshot().await?;
	let Some((session, my)) = snapshot.room() else {
		return Ok(None);
	};
	let ids: HashMap<&str, Option<u64>> = session
		.users
		.iter()
		.map(|user| (user.name.as_str(), user.user_id))
		.collect();
	let modoptions = my
		.script_tags
		.iter()
		.filter_map(|(key, value)| Some((key.strip_prefix("game/modoptions/")?, value.as_str())));
	let bot_bosses = my.boss.as_deref().is_some_and(|bosses| {
		::lava::bossed_by_bot(bosses, |name| ids.get(name).copied().flatten())
	});
	if !(bot_bosses || ::lava::is_lava(modoptions)) {
		return Ok(None);
	}
	let Some(battle) = session.battles.iter().find(|battle| battle.id == my.id) else {
		return Ok(None);
	};
	let Some(ratings) = app.lava.ratings().await else {
		return Ok(None);
	};
	let members = battle
		.members
		.iter()
		.map(|name| (name.as_str(), ids.get(name.as_str()).copied().flatten()));
	let now = SystemTime::now();
	let seats = my.game_roster.as_ref().and_then(|it| it.seats.as_deref());
	let started = app.lava_started.of(seats, |seats| {
		let accounts = seats.iter().map(|seat| (seat.name.as_str(), seat.user_id));
		ratings.room(accounts, now)
	});
	Ok(Some(LavaRoom {
		started,
		..ratings.room(members, now)
	}))
}

#[cfg(test)]
mod tests {
	use ::lava::{LavaMember, LavaStanding};

	use super::*;

	fn seat(name: &str, ally_team: u32) -> GameSeatView {
		GameSeatView {
			name: name.into(),
			ally_team,
			user_id: Some(1),
			skill: None,
		}
	}

	/// The mirror as last checked at `checked_at`, which tells one reading
	/// from another.
	fn rated(checked_at: &str, stale: bool) -> impl Fn(&[GameSeatView]) -> LavaRoom {
		let standing = match checked_at {
			"first" => LavaStanding::New,
			_ => LavaStanding::Private,
		};
		let checked_at = checked_at.to_owned();
		move |seats| LavaRoom {
			checked_at: checked_at.clone(),
			stale,
			model: None,
			members: seats
				.iter()
				.map(|seat| LavaMember {
					name: seat.name.clone(),
					standing,
					rating: None,
				})
				.collect(),
			started: None,
		}
	}

	fn standings(start: Option<LavaStart>) -> Option<Vec<LavaStanding>> {
		Some(
			start?
				.members
				.iter()
				.map(|member| member.standing)
				.collect(),
		)
	}

	#[test]
	fn a_game_keeps_the_ratings_it_was_first_read_with() {
		let started = Started::default();
		let game = [seat("alice", 0), seat("bob", 1)];
		let first = Some(vec![LavaStanding::New; 2]);
		assert_eq!(
			standings(started.of(Some(&game), rated("first", false))),
			first
		);
		assert_eq!(
			standings(started.of(Some(&game), rated("later", false))),
			first
		);

		// Another game's people, and the same people's next game.
		let later = Some(vec![LavaStanding::Private; 2]);
		let other = [seat("alice", 1), seat("bob", 0)];
		assert_eq!(
			standings(started.of(Some(&other), rated("later", false))),
			later
		);
		started.of(Some(&game), rated("first", false));
		assert_eq!(started.of(None, rated("later", false)), None);
		assert_eq!(
			standings(started.of(Some(&game), rated("later", false))),
			later
		);
	}

	#[test]
	fn a_game_is_not_held_to_ratings_hours_old() {
		let started = Started::default();
		let game = [seat("alice", 0)];
		assert_eq!(started.of(Some(&game), rated("first", true)), None);
		assert_eq!(
			standings(started.of(Some(&game), rated("later", false))),
			Some(vec![LavaStanding::Private])
		);
	}
}
