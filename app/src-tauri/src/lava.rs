//! lavabalance's ratings for the room we are in.
//!
//! The `lava` crate holds the mirrored document and says whether a room is a
//! lava room; this joins the two to the room as the server shows it.

use std::collections::HashMap;
use std::time::SystemTime;

use tauri::State;

use crate::commands::Result;
use crate::state::App;

/// The online room's people as lavabalance rates them, or `None` when the
/// room is not a lava room, there is no room, or no ratings have been read.
///
/// Not gated on the pve.bar setting: like the widget usage document beside
/// it, this is one public document fetched as it is, with nothing about the
/// room or its people sent along.
#[tauri::command]
pub async fn lava_room(app: State<'_, App>) -> Result<Option<::lava::LavaRoom>> {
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
	Ok(Some(ratings.room(members, SystemTime::now())))
}
