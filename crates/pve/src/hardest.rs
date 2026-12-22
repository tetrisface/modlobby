//! The hardest won games of a mode, and the games behind a player's own
//! record, each with the BAR replay to watch it in.
//!
//! The service lists a mode's hardest clears of the last 365 days and then one
//! list per calendar year (`rust-api/src/handlers/hardest_clears.rs`): it never
//! ranks one era against another, because the hardest lobbies of spring 2024
//! were won far more often than today's at the same challenge. A player's own
//! best clears ride on their record in [`crate::Challenges`].
//!
//! Since the service's round 2 (2026-12-06) each AI family has lists of its
//! own (BARb, SMRTBARb, ...) in `families`, the mode's own first; a family
//! with no win chance yet comes with how far it is from one instead. Every
//! clear carries its rating's confidence tier. `lists` stays the mode's own
//! AI's, for a service from before families.
//!
//! A replay id becomes a web address and a file name, so anything that is not
//! one is dropped on arrival, whoever sent it.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{AiType, Error, Patience, answer_of, patiently};

/// The service's list of a mode's hardest clears; the mode is a query.
pub const HARDEST_CLEARS_ENDPOINT: &str =
	"https://d29i3oohxql6zz.cloudfront.net/api/v1/hardest-clears";

/// How long a mode's lists are kept before asking again: they change once a
/// release, and the edge keeps its own copy for five minutes.
const KEEP: Duration = Duration::from_secs(10 * 60);

/// A game a player won, as a list shows it and finds its replay.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct BestClear {
	/// The BAR replay id: 32 lowercase hex digits.
	pub game_id: String,
	pub challenge: f64,
	/// UTC, `2026-08-24T03:17:52Z`.
	pub played_at: String,
	pub team_size: u32,
	pub map: Option<String>,
	/// `high`, `medium` or `low`: how much evidence the rating rests on.
	/// None from a service without tiers.
	pub confidence_level: Option<String>,
	/// The AI family the game was against, when it is not the mode's own.
	pub ai_family: Option<String>,
}

/// One of a mode's hardest clears, with the names of the people who won it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct ListedClear {
	pub rank: u32,
	pub game_id: String,
	pub challenge: f64,
	pub played_at: String,
	pub team_size: u32,
	pub map: Option<String>,
	/// `high`, `medium` or `low`; None from a service without tiers.
	pub confidence_level: Option<String>,
	pub winners: Vec<String>,
	/// What it was played with; None from a service from before setups.
	pub setup: Option<ClearSetup>,
}

/// What a listed game was played with, as the service read its replay.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct ClearSetup {
	/// The AIs on the enemy side.
	pub enemy_ai_count: Option<u16>,
	/// Barbarian's AI bonus as the service's model reads it; None in the
	/// other modes.
	pub ai_bonus_percent: Option<f32>,
	/// Whether any tweak slot was set.
	pub custom_tweaks: bool,
	/// Every lobby option of the mode that differs from today's default or
	/// from the one it was played under, by key.
	pub settings: Vec<SetupSetting>,
	/// Every tweak it ran, in the order BAR runs them; never their contents.
	/// Empty from a service from before them, even with `custom_tweaks`.
	pub tweaks: Vec<SetupTweak>,
}

/// One tweak a listed game ran.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct SetupTweak {
	/// `tweakdefs`, `tweakunits3`.
	pub slot: String,
	/// The leading comment Chobby names it by; None for a tweak without one.
	pub name: Option<String>,
	/// The length of its base64 as the replay stores it.
	pub bytes: u32,
}

/// One lobby option of a listed game. Each value is written as a lobby
/// writes it, a switch as `1` or `0`; None where the service has none.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct SetupSetting {
	/// BAR's key, `startenergy`.
	pub key: String,
	#[serde(deserialize_with = "lobby_text")]
	pub value: Option<String>,
	/// Today's default: what differs from it, a lobby must set to recreate
	/// the game.
	#[serde(deserialize_with = "lobby_text")]
	pub default_now: Option<String>,
	/// The default when it was played: a value equal to it, the players did
	/// not choose.
	#[serde(deserialize_with = "lobby_text")]
	pub default_then: Option<String>,
}

/// A JSON scalar as a lobby writes it. Anything else is no value.
///
/// The service keeps fractions as float32 and writes them out at float64
/// (`1.7999999523162842`), so a fraction is read back at float32, whose
/// shortest form is the lobby's own `1.8`.
fn lobby_text<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
	D: serde::Deserializer<'de>,
{
	Ok(match serde_json::Value::deserialize(deserializer)? {
		serde_json::Value::Bool(on) => Some(if on { "1" } else { "0" }.to_owned()),
		serde_json::Value::Number(number) if number.is_f64() => number
			.as_f64()
			.map(|fraction| (fraction as f32).to_string()),
		serde_json::Value::Number(number) => Some(number.to_string()),
		serde_json::Value::String(text) => Some(text),
		_ => None,
	})
}

/// `recent` (the last 365 days) or a calendar year such as `2025`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct ClearList {
	pub key: String,
	pub clears: Vec<ListedClear>,
}

/// How far an AI family is from a win chance of its own, as the service
/// counts it each release. Every number is about the AI, none about a player.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct FamilyProgress {
	pub family: String,
	/// `tracking` (not yet counted as its own AI: `games` of the `needed` to
	/// be), `collecting` (`games` of the `needed` before its win chance is
	/// tested), `not_passed` (tested this release and refused), `scored`.
	pub stage: String,
	/// `tab`, `others` or `none`: where the hardest clears show it.
	pub placement: String,
	/// Games over the last twelve months.
	pub recent_games: u32,
	pub games: Option<u32>,
	pub needed: Option<u32>,
	/// `YYYY-MM-DD`: when `needed` arrives at the recent pace; None when the
	/// family is fading.
	pub expected_day: Option<String>,
	/// `YYYY-MM-DD`: the newest day the counts cover.
	pub as_of: Option<String>,
}

/// One AI family's place in the hardest clears: its lists, and for any but
/// the mode's own, how far it is from a win chance.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct FamilyClears {
	pub family: String,
	/// `tab` (an opponent of its own) or `others` (under "Others").
	pub placement: String,
	pub progress: Option<FamilyProgress>,
	pub lists: Vec<ClearList>,
}

/// A mode's lists, `recent` first and then the newest year first. Empty from a
/// service that has none yet.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct HardestClears {
	pub mode: String,
	/// The mode's own AI's lists.
	pub lists: Vec<ClearList>,
	/// Every family with a place, the mode's own first; empty from a service
	/// from before families.
	pub families: Vec<FamilyClears>,
}

/// Whether `text` is a BAR replay id: exactly 32 lowercase hex digits.
pub fn is_replay_id(text: &str) -> bool {
	text.len() == 32
		&& text
			.bytes()
			.all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `text` is an AI family name as the service spells one. AI authors
/// pick them (`Devil(Bot)`, `[SMRT]Wave`), so any printable text up to 64
/// bytes is one; it is only ever shown as text and compared.
pub fn is_family_name(text: &str) -> bool {
	!text.trim().is_empty() && text.len() <= 64 && !text.chars().any(char::is_control)
}

/// The lists with every clear whose id is not a replay id left out, and every
/// family whose name is not a family name.
pub fn checked(mut clears: HardestClears) -> HardestClears {
	fn replays_only(lists: &mut [ClearList]) {
		for list in lists {
			list.clears.retain(|clear| is_replay_id(&clear.game_id));
		}
	}
	replays_only(&mut clears.lists);
	clears
		.families
		.retain(|family| is_family_name(&family.family));
	for family in &mut clears.families {
		replays_only(&mut family.lists);
	}
	clears
}

/// The service as a list reader sees it: one client, one endpoint, and each
/// mode's lists for [`KEEP`].
pub struct Hardest {
	client: reqwest::Client,
	endpoint: String,
	kept: Mutex<HashMap<AiType, (Instant, HardestClears)>>,
}

impl Hardest {
	pub fn new(client: reqwest::Client, endpoint: impl Into<String>) -> Self {
		Self {
			client,
			endpoint: endpoint.into(),
			kept: Mutex::new(HashMap::new()),
		}
	}

	/// The mode's lists, with [`Patience::DEFAULT`].
	pub async fn clears(&self, mode: AiType) -> Result<HardestClears, Error> {
		self.clears_with(mode, Patience::DEFAULT).await
	}

	/// The mode's lists, from memory while they are fresh, else trying as the
	/// patience allows.
	///
	/// The service answers one request at a time and turns the rest away with a
	/// 429, and the clears view asks for two modes at once, so being turned
	/// away is an ordinary answer here rather than a broken service.
	pub async fn clears_with(
		&self,
		mode: AiType,
		patience: Patience,
	) -> Result<HardestClears, Error> {
		if let Some((at, clears)) = self.kept.lock().expect("hardest kept").get(&mode)
			&& at.elapsed() < KEEP
		{
			return Ok(clears.clone());
		}
		let mut url =
			reqwest::Url::parse(&self.endpoint).map_err(|err| Error::Request(err.to_string()))?;
		url.query_pairs_mut().append_pair("mode", mode.as_str());
		let clears: HardestClears = patiently("hardest clears", patience, || {
			answer_of(self.client.get(url.clone()), patience.attempt)
		})
		.await?;
		let clears = checked(clears);
		self.kept
			.lock()
			.expect("hardest kept")
			.insert(mode, (Instant::now(), clears.clone()));
		Ok(clears)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use wiremock::matchers::{method, path, query_param};
	use wiremock::{Mock, MockServer, ResponseTemplate};

	const GAME: &str = "e0b78b6ae2f7c5e070e5fb79809e7971";

	fn answer() -> serde_json::Value {
		serde_json::json!({
			"mode": "Raptors",
			"lists": [
				{"key": "recent", "clears": [
					{"rank": 1, "game_id": GAME, "challenge": 33.13, "played_at": "2026-08-24T03:17:52Z",
					 "team_size": 1, "map": "Mithril Mountain", "winners": ["LucyGoesAir"]},
					{"rank": 2, "game_id": "../../evil", "challenge": 33.0, "played_at": "2026-08-24T03:17:52Z",
					 "team_size": 1, "winners": []}
				]},
				{"key": "2024", "clears": []}
			],
			"families": [
				{"family": "BARb", "placement": "tab", "lists": []},
				{"family": "Apex", "placement": "others",
				 "progress": {"family": "Apex", "stage": "collecting", "placement": "others", "recent_games": 767,
							  "games": 760, "needed": 1498, "expected_day": "2027-01-17", "as_of": "2026-12-05"},
				 "lists": [{"key": "recent", "clears": [
					{"rank": 1, "game_id": "../evil", "challenge": 30.0, "played_at": "2026-08-24T03:17:52Z",
					 "team_size": 1, "winners": []}]}]},
				{"family": "\u{1b}[31mred", "placement": "tab", "lists": []},
				{"family": "[SMRT]Wave", "placement": "others", "lists": []}
			],
			"something_new": true
		})
	}

	#[test]
	fn only_replay_ids_pass() {
		assert!(is_replay_id(GAME));
		for wrong in [
			"",
			"E0B78B6AE2F7C5E070E5FB79809E7971",
			"../e0b78b6ae2f7c5e070e5fb79809e79",
			"e0b78b6a",
		] {
			assert!(!is_replay_id(wrong), "{wrong}");
		}
	}

	#[tokio::test]
	async fn a_modes_lists_arrive_checked_and_are_kept() {
		let server = MockServer::start().await;
		Mock::given(method("GET"))
			.and(path("/api/v1/hardest-clears"))
			.and(query_param("mode", "Raptors"))
			.respond_with(ResponseTemplate::new(200).set_body_json(answer()))
			.expect(1)
			.mount(&server)
			.await;
		let hardest = Hardest::new(
			content::http::client("test"),
			format!("{}/api/v1/hardest-clears", server.uri()),
		);

		let clears = hardest.clears(AiType::Raptors).await.unwrap();
		assert_eq!(clears.mode, "Raptors");
		let keys: Vec<&str> = clears.lists.iter().map(|list| list.key.as_str()).collect();
		assert_eq!(keys, ["recent", "2024"]);
		let recent = &clears.lists[0].clears;
		assert_eq!(recent.len(), 1, "the clear without a replay id is dropped");
		assert_eq!(recent[0].game_id, GAME);
		assert_eq!(recent[0].map.as_deref(), Some("Mithril Mountain"));
		assert_eq!(recent[0].winners, ["LucyGoesAir"]);
		let families: Vec<&str> = clears.families.iter().map(|f| f.family.as_str()).collect();
		assert_eq!(
			families,
			["BARb", "Apex", "[SMRT]Wave"],
			"a family name that is not printable is dropped"
		);
		let apex = &clears.families[1];
		assert!(
			apex.lists[0].clears.is_empty(),
			"family lists are checked too"
		);
		let progress = apex.progress.as_ref().unwrap();
		assert_eq!((progress.games, progress.needed), (Some(760), Some(1498)));
		assert_eq!(progress.expected_day.as_deref(), Some("2027-01-17"));

		// Asked again at once: from memory, so the mock still saw one request.
		assert_eq!(hardest.clears(AiType::Raptors).await.unwrap(), clears);
	}

	#[test]
	fn a_listed_clears_setup_arrives_as_a_lobby_writes_it() {
		let clear: ListedClear = serde_json::from_value(serde_json::json!({
			"rank": 1, "game_id": GAME, "challenge": 32.8, "played_at": "2026-12-06T20:00:00Z",
			"team_size": 8, "winners": [],
			"setup": {"enemy_ai_count": 16, "ai_bonus_percent": 70.0, "custom_tweaks": true, "settings": [
				{"key": "startenergy", "value": 10000, "default_now": 1000, "default_then": 1000},
				{"key": "experimentallegionfaction", "value": false, "default_now": true, "default_then": false},
				{"key": "map_waterlevel", "value": -255.5, "default_now": 0, "default_then": null},
				{"key": "multiplier_shieldpower", "value": 1.7999999523162842, "default_now": 1, "default_then": 0.30000001192092896}
			]}
		}))
		.unwrap();

		let setup = clear.setup.unwrap();
		assert_eq!(
			(
				setup.enemy_ai_count,
				setup.ai_bonus_percent,
				setup.custom_tweaks
			),
			(Some(16), Some(70.0), true)
		);
		let texts: Vec<_> = setup
			.settings
			.iter()
			.map(|held| {
				(
					held.value.as_deref(),
					held.default_now.as_deref(),
					held.default_then.as_deref(),
				)
			})
			.collect();
		assert_eq!(
			texts,
			[
				(Some("10000"), Some("1000"), Some("1000")),
				// A switch as the room's own script tags hold one.
				(Some("0"), Some("1"), Some("0")),
				(Some("-255.5"), Some("0"), None),
				// The service keeps its numbers as float32; these are the
				// lobby's 1.8 and 0.3, and compare equal to them.
				(Some("1.8"), Some("1"), Some("0.3")),
			]
		);
	}

	#[test]
	fn a_listed_clears_tweaks_arrive_by_slot_name_and_size() {
		let setup: ClearSetup = serde_json::from_value(serde_json::json!({
			"custom_tweaks": true, "settings": [], "tweaks": [
				{"slot": "tweakunits3", "name": "Boss no repair/assist/ca", "bytes": 324},
				{"slot": "tweakdefs5", "name": null, "bytes": 15047}
			]
		}))
		.unwrap();
		assert_eq!(
			setup.tweaks,
			[
				SetupTweak {
					slot: "tweakunits3".into(),
					name: Some("Boss no repair/assist/ca".into()),
					bytes: 324,
				},
				SetupTweak {
					slot: "tweakdefs5".into(),
					name: None,
					bytes: 15047,
				},
			]
		);

		let older: ClearSetup =
			serde_json::from_value(serde_json::json!({"custom_tweaks": true, "settings": []}))
				.unwrap();
		assert!(
			older.tweaks.is_empty(),
			"a release from before tweaks were listed"
		);
	}

	/// Three attempts, without the wait between them.
	fn at_once() -> Patience {
		Patience {
			first_pause: Duration::ZERO,
			..Patience::DEFAULT
		}
	}

	#[tokio::test]
	async fn a_busy_service_is_asked_again() {
		let server = MockServer::start().await;
		// What a Lambda at its concurrency limit answers, once.
		Mock::given(method("GET"))
			.respond_with(ResponseTemplate::new(429).set_body_json(serde_json::json!({
				"Reason": "ReservedFunctionConcurrentInvocationLimitExceeded",
				"Type": "User",
				"message": "Rate Exceeded."
			})))
			.up_to_n_times(1)
			.expect(1)
			.mount(&server)
			.await;
		Mock::given(method("GET"))
			.respond_with(ResponseTemplate::new(200).set_body_json(answer()))
			.expect(1)
			.mount(&server)
			.await;
		let hardest = Hardest::new(content::http::client("test"), server.uri());

		let clears = hardest
			.clears_with(AiType::Raptors, at_once())
			.await
			.unwrap();
		assert_eq!(clears.lists[0].clears[0].game_id, GAME);
	}

	#[tokio::test]
	async fn a_service_that_stays_busy_is_given_up_on_and_nothing_is_kept() {
		let server = MockServer::start().await;
		Mock::given(method("GET"))
			.respond_with(ResponseTemplate::new(429))
			.expect(6)
			.mount(&server)
			.await;
		let hardest = Hardest::new(content::http::client("test"), server.uri());

		// Asked anew the second time, which is what "Try again" relies on.
		for _ in 0..2 {
			let error = hardest
				.clears_with(AiType::Raptors, at_once())
				.await
				.unwrap_err();
			assert!(matches!(error, Error::Throttled { .. }), "{error}");
		}
	}

	#[tokio::test]
	async fn a_service_without_the_list_is_an_error_not_an_empty_list() {
		let server = MockServer::start().await;
		Mock::given(method("GET"))
			.respond_with(ResponseTemplate::new(404))
			.expect(1)
			.mount(&server)
			.await;
		let hardest = Hardest::new(content::http::client("test"), server.uri());

		let error = hardest.clears(AiType::Barbarian).await.unwrap_err();
		assert!(matches!(error, Error::Status(404)), "{error}");
	}
}
