//! What an engine AI can be told, read out of its `AIOptions.lua`: the same
//! table as [`crate::parse`] reads, with BARb's difficulties filled in.

use crate::{Error, Item, ModOption};

/// BARb's difficulties by key and name, in the words and the order of BAR's
/// own lobby (`aiCustomData.lua`). They are the game's folders under
/// `luarules/configs/BARb/stable/`, which say neither, and the engine's file
/// leaves them out.
const BARB_PROFILES: [(&str, &str); 4] = [
	("hard_aggressive", "Hard | Aggressive"),
	("hard", "Hard | Balanced"),
	("medium", "Medium | Lazy"),
	("easy", "Easy | Slow"),
];

/// The options `ai` declares in `lua`. A difficulty the file lists itself is
/// kept as the file has it.
pub fn parse(ai: &str, lua: &str) -> Result<Vec<ModOption>, Error> {
	let mut options = crate::parse(lua)?;
	if ai == "BARb"
		&& let Some(profile) = options.iter_mut().find(|option| option.key == "profile")
	{
		let missing: Vec<Item> = BARB_PROFILES
			.into_iter()
			.filter(|(key, _)| profile.items.iter().all(|item| item.key != *key))
			.map(|(key, name)| Item {
				key: key.to_owned(),
				name: name.to_owned(),
				desc: String::new(),
				lock: Vec::new(),
				unlock: Vec::new(),
			})
			.collect();
		profile.items.splice(0..0, missing);
	}
	Ok(options)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// An `AIOptions.lua` whose difficulties are `items`.
	fn file(items: &str) -> String {
		format!(
			"local options = {{
				{{ key = 'cheating', type = 'bool', def = false }},
				{{ key = 'profile', type = 'list', def = 'hard', items = {{ {items} }} }},
			}}
			return options"
		)
	}

	fn profiles(ai: &str, items: &str) -> Vec<(String, String)> {
		let options = parse(ai, &file(items)).unwrap();
		let profile = options.into_iter().find(|option| option.key == "profile");
		profile
			.unwrap()
			.items
			.into_iter()
			.map(|item| (item.key, item.name))
			.collect()
	}

	const DEV: &str = "{ key = 'dev', name = 'Testing AI' },";

	#[test]
	fn barb_offers_what_bars_own_lobby_does() {
		let offered = profiles("BARb", DEV);
		let keys: Vec<&str> = offered.iter().map(|(key, _)| key.as_str()).collect();
		assert_eq!(keys, ["hard_aggressive", "hard", "medium", "easy", "dev"]);
	}

	#[test]
	fn a_difficulty_the_file_lists_is_offered_once_as_the_file_names_it() {
		let listed = "{ key = 'hard', name = 'Harder' }, { key = 'easy', name = 'Easier' },";
		let offered = profiles("BARb", listed);
		let named = |key: &str| {
			let names = offered.iter().filter(|(held, _)| held == key);
			names.map(|(_, name)| name.as_str()).collect::<Vec<_>>()
		};
		assert_eq!(named("hard"), ["Harder"]);
		assert_eq!(named("easy"), ["Easier"]);
		assert_eq!(named("medium"), ["Medium | Lazy"]);
	}

	/// CircuitAI calls its own list `profile` too, and plays none of BARb's.
	#[test]
	fn another_ai_keeps_its_own_list() {
		let listed = "{ key = 'default', name = 'Default' },";
		assert_eq!(
			profiles("CircuitAI", listed),
			[("default".to_owned(), "Default".to_owned())]
		);
	}
}
