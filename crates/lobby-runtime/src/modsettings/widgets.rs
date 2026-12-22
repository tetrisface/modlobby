//! What of a widget handler's config crosses between the player's own games
//! and a set of mods' games: which widgets are on, and each widget's
//! settings when they are nothing but numbers, switches and single words --
//! the shape of a layout or an option, never of a conversation or a list of
//! names -- and never the settings of a widget known to keep what it saw.
//!
//! The same rule reads both ways: into the sandbox before a launch, where it
//! keeps the player's own words from mod code, and out of it in a fold-in,
//! where it keeps a mod's words out of the player's files.

use std::collections::HashMap;

use super::lua::{self, Key, Lua, field, fields_of, key_text, set_field, table_of};

/// Widgets whose data is what they saw and heard: chat lines and input
/// history, the players of the last game, who is ignored, teammates' stats.
pub const KEPT_BACK: &[&str] = &["Chat", "Playernames API", "Ignore List API", "TeamStats"];

/// The longest a single word may be. BAR's unit names run past thirty.
pub const MOST_WORD: usize = 64;

/// The longest a list is written out in full on a line of the changes.
const MOST_LISTED: usize = 60;

/// One setting a game set to something its launch did not: where it is in
/// the widget's data, and what it is now. A list is one setting, whole.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
	pub widget: String,
	pub path: Vec<Key>,
	pub was: Option<Lua>,
	pub now: Lua,
}

/// `config` with `allowUserWidgets` and `order` as they are and, of `data`,
/// each widget's table that [`carries`]; nothing else of it. Fields keep
/// their order.
pub fn carried(config: &Lua) -> Lua {
	let Lua::Table(fields) = config else {
		return Lua::Table(Vec::new());
	};
	let kept = fields
		.iter()
		.filter_map(|(key, value)| match key_text(key).as_str() {
			"allowUserWidgets" | "order" => Some((key.clone(), value.clone())),
			"data" => Some((key.clone(), carried_data(value))),
			_ => None,
		})
		.collect();
	Lua::Table(kept)
}

/// Of `data`, each widget's table that [`carries`].
fn carried_data(data: &Lua) -> Lua {
	let Lua::Table(widgets) = data else {
		return Lua::Table(Vec::new());
	};
	Lua::Table(
		widgets
			.iter()
			.filter(|(key, value)| carries(&key_text(key), value))
			.cloned()
			.collect(),
	)
}

/// Whether `widget`'s settings cross: the widget is none of [`KEPT_BACK`],
/// and every key and value in `data` is a number, a boolean or a word.
pub fn carries(widget: &str, data: &Lua) -> bool {
	!KEPT_BACK.contains(&widget) && matches!(data, Lua::Table(_)) && plain(data)
}

/// Whether `value` is a number, a boolean or a word, or a table of those
/// under number and word keys.
fn plain(value: &Lua) -> bool {
	match value {
		Lua::Bool(_) | Lua::Number(_) => true,
		Lua::Str(text) => is_word(text),
		Lua::Table(fields) => fields.iter().all(|(key, value)| {
			let key_plain = match key {
				Key::Number(_) => true,
				Key::Name(text) | Key::Str(text) => is_word(text),
			};
			key_plain && plain(value)
		}),
	}
}

/// A string a setting may be: up to [`MOST_WORD`] ASCII letters, digits,
/// `_`, `.` and `-`, or nothing at all. No space, so never a sentence; none
/// of `|`, `;`, `/` or brackets, so never a packed list, a path or a name
/// with a clan tag.
pub fn is_word(text: &str) -> bool {
	text.len() <= MOST_WORD
		&& text
			.bytes()
			.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

/// The settings `now`'s data sets to something `was`'s did not, by widget
/// and place, over the widgets whose data `now` [`carries`]; a setting gone
/// from `now` is no change.
pub fn changed(was: &Lua, now: &Lua) -> Vec<Setting> {
	let before = fields_of(was, "data");
	let mut out = Vec::new();
	for (key, data) in fields_of(now, "data") {
		let widget = key_text(&key);
		if !carries(&widget, &data) {
			continue;
		}
		walk(
			&widget,
			&mut Vec::new(),
			field(&before, &widget),
			&data,
			&mut out,
		);
	}
	out
}

/// Every scalar and every list under `now` that `was` does not hold the same
/// at the same place, as a setting at `path`.
fn walk(widget: &str, path: &mut Vec<Key>, was: Option<&Lua>, now: &Lua, out: &mut Vec<Setting>) {
	let Lua::Table(fields) = now else {
		if was != Some(now) {
			out.push(Setting {
				widget: widget.to_owned(),
				path: path.clone(),
				was: was.cloned(),
				now: now.clone(),
			});
		}
		return;
	};
	if entries(now).is_some() {
		if was.map(canon) != Some(canon(now)) {
			out.push(Setting {
				widget: widget.to_owned(),
				path: path.clone(),
				was: was.cloned(),
				now: now.clone(),
			});
		}
		return;
	}
	for (key, value) in fields {
		let held = match was {
			Some(Lua::Table(theirs)) => field(theirs, &key_text(key)),
			_ => None,
		};
		path.push(key.clone());
		walk(widget, path, held, value, out);
		path.pop();
	}
}

/// The entries of `value` in their order when it is a list: a table numbered
/// from 1 with none missing, and not an empty one, which could be either.
fn entries(value: &Lua) -> Option<Vec<&Lua>> {
	let Lua::Table(fields) = value else {
		return None;
	};
	let mut numbered = fields
		.iter()
		.map(|(key, value)| match key {
			Key::Number(at) => Some((*at, value)),
			_ => None,
		})
		.collect::<Option<Vec<_>>>()?;
	numbered.sort_by(|(a, _), (b, _)| a.total_cmp(b));
	let whole = (1..=numbered.len()).map(|at| at as f64);
	(!numbered.is_empty() && numbered.iter().map(|(at, _)| *at).eq(whole))
		.then(|| numbered.into_iter().map(|(_, value)| value).collect())
}

/// Whether the order of a list's `entries` means nothing: they are tables.
/// Widgets collect those with `pairs`, which hands them over in no order --
/// Auto Group's hundreds of units come out shuffled after every game --
/// while a list of plain values is a colour, a place or a row of keys.
fn unordered(entries: &[&Lua]) -> bool {
	entries.iter().all(|entry| matches!(entry, Lua::Table(_)))
}

/// `value` as text that two values share when they say the same: fields in
/// any order, and so the entries of an [`unordered`] list.
fn canon(value: &Lua) -> String {
	let Lua::Table(fields) = value else {
		return lua::text(value);
	};
	let mut parts: Vec<String> = match entries(value).filter(|held| unordered(held)) {
		Some(entries) => entries.into_iter().map(canon).collect(),
		None => fields
			.iter()
			.map(|(key, value)| {
				let key = lua::text(&Lua::Str(key_text(key)));
				format!("{key}={}", canon(value))
			})
			.collect(),
	};
	parts.sort();
	format!("{{{}}}", parts.join(","))
}

/// The entries of `these` that `those` does not hold, each as many times as
/// it occurs.
fn less<'a>(these: &[&'a Lua], those: &[&Lua]) -> Vec<&'a Lua> {
	let mut held: HashMap<String, usize> = HashMap::new();
	for entry in those {
		*held.entry(canon(entry)).or_default() += 1;
	}
	these
		.iter()
		.filter(|entry| match held.get_mut(&canon(entry)) {
			Some(count) if *count > 0 => {
				*count -= 1;
				false
			}
			_ => true,
		})
		.copied()
		.collect()
}

/// What `setting` was and is, as a line of the changes says it: a plain value
/// or a short list in full, a longer list by its length and by how much of it
/// differs.
pub fn words(setting: &Setting) -> (Option<String>, String) {
	let was = setting.was.as_ref();
	let mut now = brief(&setting.now);
	if let (Some(held), Some(listed)) = (was.and_then(entries), entries(&setting.now))
		&& in_full(&listed).is_none()
	{
		let added = less(&listed, &held).len();
		let removed = less(&held, &listed).len();
		let changed = added.min(removed);
		let parts = [
			(changed, "changed"),
			(added - changed, "added"),
			(removed - changed, "removed"),
		];
		let mut said: Vec<String> = parts
			.iter()
			.filter(|(count, _)| *count > 0)
			.map(|(count, what)| format!("{count} {what}"))
			.collect();
		if said.is_empty() {
			said.push("in another order".into());
		}
		now = format!("{now}, {}", said.join(", "));
	}
	(was.map(brief), now)
}

fn brief(value: &Lua) -> String {
	match (value, entries(value)) {
		(_, Some(entries)) => in_full(&entries).unwrap_or_else(|| match entries.len() {
			1 => "1 entry".into(),
			count => format!("{count} entries"),
		}),
		(Lua::Table(_), None) => "a table".into(),
		_ => lua::text(value),
	}
}

/// A list of plain values on one line, when it is short enough for one.
fn in_full(entries: &[&Lua]) -> Option<String> {
	if entries.iter().any(|entry| matches!(entry, Lua::Table(_))) {
		return None;
	}
	let texts: Vec<String> = entries.iter().map(|entry| lua::text(entry)).collect();
	Some(format!("{{ {} }}", texts.join(", "))).filter(|text| text.len() <= MOST_LISTED)
}

/// `own` with each of `settings` at its place in `data`, tables made on the
/// way, and the rest as it was.
pub fn with_settings(own: Lua, settings: &[Setting]) -> Lua {
	let mut fields = match own {
		Lua::Table(fields) => fields,
		_ => Vec::new(),
	};
	let mut data = table_of(&fields, "data");
	for setting in settings {
		let mut path = vec![Key::Name(setting.widget.clone())];
		path.extend(setting.path.iter().cloned());
		put(&mut data, &path, setting);
	}
	set_field(&mut fields, "data", Lua::Table(data));
	Lua::Table(fields)
}

/// Folds `setting` in at `path` among `fields`, tables made on the way, each
/// key kept as it is: a number stays one, never the text of one.
fn put(fields: &mut Vec<(Key, Lua)>, path: &[Key], setting: &Setting) {
	let [key, rest @ ..] = path else {
		return;
	};
	let name = key_text(key);
	let held = if rest.is_empty() {
		folded(field(fields, &name), setting)
	} else {
		let mut inner = table_of(fields, &name);
		put(&mut inner, rest, setting);
		Lua::Table(inner)
	};
	match fields.iter_mut().find(|(there, _)| key_text(there) == name) {
		Some((_, slot)) => *slot = held,
		None => fields.push((key.clone(), held)),
	}
}

/// What `own`, the player's value where `setting` is, becomes: what the game
/// left. An [`unordered`] list the player has changed since the game began
/// keeps those changes: it loses the entries the game took out and gains the
/// ones it put in.
fn folded(own: Option<&Lua>, setting: &Setting) -> Lua {
	let now = &setting.now;
	let (Some(own), Some(left)) = (own.and_then(entries), entries(now)) else {
		return now.clone();
	};
	let given = setting.was.as_ref().and_then(entries).unwrap_or_default();
	let theirs_moved = !less(&own, &given).is_empty() || own.len() != given.len();
	if !unordered(&own) || !unordered(&left) || !theirs_moved {
		return now.clone();
	}
	let mut kept = less(&own, &less(&given, &left));
	let added = less(&less(&left, &given), &kept);
	kept.extend(added);
	Lua::Table(
		kept.into_iter()
			.enumerate()
			.map(|(at, entry)| (Key::Number((at + 1) as f64), entry.clone()))
			.collect(),
	)
}

/// `path` as text: its keys joined by `.`.
pub fn path_text(path: &[Key]) -> String {
	path.iter().map(key_text).collect::<Vec<_>>().join(".")
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::modsettings::lua::read;

	fn table(text: &str) -> Lua {
		read(&format!("return {text}")).unwrap()
	}

	#[test]
	fn a_word_is_short_and_plain() {
		assert!(is_word("raptor_allterrain_swarmer_emp_t2_v1"));
		assert!(is_word(""));
		assert!(is_word("ff0000"));
		assert!(is_word(&"x".repeat(MOST_WORD)));
		assert!(!is_word(&"x".repeat(MOST_WORD + 1)));
		assert!(!is_word("late game lag"));
		assert!(!is_word("187128|tetrisface;224860|someone"));
		assert!(!is_word("[BFB]Someone"));
		assert!(!is_word("music/original/loading/track.ogg"));
		assert!(!is_word("fW8ElZ0eTmsQG/AdQlSRLw=="));
		assert!(!is_word("ünïcode"));
	}

	#[test]
	fn a_widgets_settings_carry_when_they_are_numbers_switches_and_words() {
		assert!(carries("Top Bar", &table("{ autoHideButtons = true }")));
		assert!(carries(
			"Auto Group",
			&table("{ [1] = { \"raptor_allterrain_swarmer_emp_t2_v1\", 3 }, scale = -1.5 }")
		));
		assert!(carries("Scavenger Info", &table("{ numGames = 982 }")));
		assert!(carries("Empty", &table("{}")));
		assert!(
			!carries(
				"Widget Selector",
				&table("{ pickedSet = \"late game lag\", a = true }")
			),
			"one sentence drops the widget's settings whole"
		);
		assert!(
			!carries("Notes", &table("{ [\"hello everyone\"] = true }")),
			"a key is a string too"
		);
		assert!(!carries(
			"Deep",
			&table("{ a = { b = { c = \"187128|tetrisface\" } } }")
		));
		assert!(
			!carries("Scalar", &Lua::Number(1.0)),
			"settings are a table"
		);
	}

	#[test]
	fn the_widgets_that_keep_what_they_saw_never_carry() {
		for widget in KEPT_BACK {
			assert!(!carries(widget, &table("{ size = 1 }")), "{widget}");
		}
		assert!(
			carries("Chat Colours", &table("{ size = 1 }")),
			"by name, whole"
		);
	}

	#[test]
	fn carried_keeps_the_selection_and_the_plain_settings() {
		let config = table(
			"{\n\tallowUserWidgets = true,\n\tdata = {\n\t\tChat = {\n\t\t\tsize = 1,\n\t\t\tinputHistory = { \"hello everyone\" },\n\t\t},\n\t\t[\"Commander Name Tags\"] = {\n\t\t\tnameScaling = true,\n\t\t},\n\t\t[\"Widget Selector\"] = {\n\t\t\tpickedSet = \"late game lag\",\n\t\t},\n\t},\n\torder = {\n\t\tChat = 7,\n\t\t[\"API LOS Combiner GL4\"] = 0,\n\t},\n\treplaced = {\n\t\tChat = \"Chat 2\",\n\t},\n}",
		);
		let kept = carried(&config);
		let Lua::Table(fields) = &kept else {
			panic!("{kept:?}");
		};
		let names: Vec<String> = fields.iter().map(|(key, _)| key_text(key)).collect();
		assert_eq!(names, ["allowUserWidgets", "data", "order"]);
		assert_eq!(field(fields, "allowUserWidgets"), Some(&Lua::Bool(true)));
		let data = match field(fields, "data") {
			Some(Lua::Table(data)) => data,
			other => panic!("{other:?}"),
		};
		let widgets: Vec<String> = data.iter().map(|(key, _)| key_text(key)).collect();
		assert_eq!(widgets, ["Commander Name Tags"]);
		assert_eq!(
			field(fields, "order"),
			Some(&table(
				"{\n\tChat = 7,\n\t[\"API LOS Combiner GL4\"] = 0,\n}"
			))
		);
	}

	#[test]
	fn carried_of_a_config_without_data_is_just_its_selection() {
		let kept = carried(&table("{ order = { Chat = 1 } }"));
		assert_eq!(kept, table("{ order = { Chat = 1 } }"));
		assert_eq!(carried(&Lua::Number(1.0)), Lua::Table(Vec::new()));
	}

	#[test]
	fn changed_settings_are_the_scalars_now_sets_that_was_did_not() {
		let was = table(
			"{ data = { [\"Top Bar\"] = { scale = 1, a = { b = 1 } }, Chat = { size = 1 }, Gone = { x = 1 } } }",
		);
		let now = table(
			"{ data = { [\"Top Bar\"] = { scale = 2, a = { b = 1, c = \"x\" }, list = { 5 } }, Chat = { size = 2 }, New = { on = true }, Named = { who = \"[BFB]Someone\", n = 1 } } }",
		);
		let setting = |widget: &str, path: &[Key], was: Option<Lua>, now: Lua| Setting {
			widget: widget.into(),
			path: path.to_vec(),
			was,
			now,
		};
		let name = |text: &str| Key::Name(text.into());
		assert_eq!(
			changed(&was, &now),
			[
				setting(
					"Top Bar",
					&[name("scale")],
					Some(Lua::Number(1.0)),
					Lua::Number(2.0)
				),
				setting(
					"Top Bar",
					&[name("a"), name("c")],
					None,
					Lua::Str("x".into())
				),
				setting("Top Bar", &[name("list")], None, table("{ 5 }")),
				setting("New", &[name("on")], None, Lua::Bool(true)),
			],
			"Chat is kept back, Named holds a name, Gone is no change, a.b is the same, a list is one"
		);
		assert!(changed(&now, &now).is_empty());
		assert!(changed(&Lua::Table(Vec::new()), &Lua::Table(Vec::new())).is_empty());
	}

	#[test]
	fn with_settings_puts_each_at_its_place_and_leaves_the_rest() {
		let own =
			table("{ data = { [\"Top Bar\"] = { scale = 1, other = 3 } }, order = { Chat = 1 } }");
		let name = |text: &str| Key::Name(text.into());
		let settings = [
			Setting {
				widget: "Top Bar".into(),
				path: vec![name("scale")],
				was: Some(Lua::Number(1.0)),
				now: Lua::Number(2.0),
			},
			Setting {
				widget: "Top Bar".into(),
				path: vec![name("a"), name("c")],
				was: None,
				now: Lua::Str("x".into()),
			},
			Setting {
				widget: "New".into(),
				path: vec![name("on")],
				was: None,
				now: Lua::Bool(true),
			},
		];
		assert_eq!(
			with_settings(own, &settings),
			table(
				"{ data = { [\"Top Bar\"] = { scale = 2, other = 3, a = { c = \"x\" } }, New = { on = true } }, order = { Chat = 1 } }"
			)
		);
		assert_eq!(
			with_settings(Lua::Table(Vec::new()), &settings[2..]),
			table("{ data = { New = { on = true } } }"),
			"a config with no data yet gets one"
		);
	}

	/// Auto Group keeps a unit and its group an entry, and saves them in
	/// whatever order Lua hands them over.
	fn groups(units: &[(&str, u32)]) -> Lua {
		let entries: String = units
			.iter()
			.map(|(unit, group)| format!("{{ \"{unit}\", {group} }}, "))
			.collect();
		table(&format!(
			"{{ data = {{ [\"Auto Group\"] = {{ presets = {{ [0] = {{}}, [1] = {{ {entries} }} }} }} }} }}"
		))
	}

	#[test]
	fn a_list_of_tables_in_another_order_is_no_change() {
		let was = groups(&[("armcom", 1), ("armkam", 2), ("corcom", 3)]);
		assert_eq!(
			changed(
				&was,
				&groups(&[("corcom", 3), ("armcom", 1), ("armkam", 2)])
			),
			[]
		);
		let one = changed(
			&was,
			&groups(&[("corcom", 3), ("armcom", 1), ("armkam", 5)]),
		);
		assert_eq!(one.len(), 1, "one list, whatever differs in it: {one:?}");
		assert_eq!(path_text(&one[0].path), "presets.1");
		assert_eq!(
			words(&one[0]),
			(Some("3 entries".into()), "3 entries, 1 changed".into())
		);
		let keyed = |text: &str| table(&format!("{{ data = {{ W = {{ at = {{ {text} }} }} }} }}"));
		assert_eq!(
			changed(
				&keyed("{ x = 1, z = 2 }, { x = 3, z = 4 }"),
				&keyed("{ z = 4, x = 3 }, { z = 2, x = 1 }")
			),
			[],
			"nor do an entry's own fields have an order"
		);
	}

	#[test]
	fn a_list_of_plain_values_keeps_its_order() {
		let tint = |text: &str| table(&format!("{{ data = {{ W = {{ tint = {text} }} }} }}"));
		let moved = changed(&tint("{ 1, 0, 0.5 }"), &tint("{ 0, 1, 0.5 }"));
		assert_eq!(moved.len(), 1, "red is not green: {moved:?}");
		assert_eq!(
			words(&moved[0]),
			(Some("{ 1, 0, 0.5 }".into()), "{ 0, 1, 0.5 }".into())
		);
	}

	/// The player's list is in an order of its own by the time it is folded
	/// into, and may hold what they changed since: neither may be lost.
	#[test]
	fn a_changed_list_folds_in_by_entry_and_never_by_place() {
		let was = groups(&[("armcom", 1), ("armkam", 2), ("corcom", 3)]);
		let now = groups(&[("corcom", 3), ("armkam", 5), ("armcom", 1)]);
		let settings = changed(&was, &now);
		let list = |config: Lua| {
			let presets = fields_of(
				&Lua::Table(table_of(&fields_of(&config, "data"), "Auto Group")),
				"presets",
			);
			field(&presets, "1").map(canon)
		};
		let same_as = |units: &[(&str, u32)]| list(groups(units));
		assert_eq!(
			list(with_settings(
				groups(&[("armkam", 2), ("corcom", 3), ("armcom", 1)]),
				&settings
			)),
			same_as(&[("armcom", 1), ("armkam", 5), ("corcom", 3)]),
			"the same list in another order takes the one change"
		);
		assert_eq!(
			list(with_settings(
				groups(&[("armkam", 2), ("legcom", 4), ("corcom", 9), ("armcom", 1)]),
				&settings
			)),
			same_as(&[("armcom", 1), ("armkam", 5), ("corcom", 9), ("legcom", 4)]),
			"what the player changed since stays"
		);
	}

	#[test]
	fn a_path_reads_as_its_keys_joined() {
		assert_eq!(
			path_text(&[
				Key::Name("a".into()),
				Key::Number(1.0),
				Key::Str("b c".into())
			]),
			"a.1.b c"
		);
	}
}
