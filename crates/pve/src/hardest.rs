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

use crate::{AiType, Error};

/// The service's list of a mode's hardest clears; the mode is a query.
pub const HARDEST_CLEARS_ENDPOINT: &str =
	"https://d29i3oohxql6zz.cloudfront.net/api/v1/hardest-clears";

/// How long a mode's lists are kept before asking again: they change once a
/// release, and the edge keeps its own copy for five minutes.
const KEEP: Duration = Duration::from_secs(10 * 60);

/// Long enough for a Lambda waking up; the list is not worth waiting longer.
const PATIENCE: Duration = Duration::from_secs(40);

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

	/// The mode's lists, from memory while they are fresh.
	pub async fn clears(&self, mode: AiType) -> Result<HardestClears, Error> {
		if let Some((at, clears)) = self.kept.lock().expect("hardest kept").get(&mode)
			&& at.elapsed() < KEEP
		{
			return Ok(clears.clone());
		}
		let mut url =
			reqwest::Url::parse(&self.endpoint).map_err(|err| Error::Request(err.to_string()))?;
		url.query_pairs_mut().append_pair("mode", mode.as_str());
		let response = self
			.client
			.get(url)
			.timeout(PATIENCE)
			.send()
			.await
			.map_err(|err| {
				if err.is_timeout() {
					Error::Timeout(PATIENCE)
				} else {
					Error::Request(err.to_string())
				}
			})?;
		let status = response.status();
		if !status.is_success() {
			return Err(Error::Status(status.as_u16()));
		}
		let clears = checked(
			response
				.json::<HardestClears>()
				.await
				.map_err(|err| Error::Answer(err.to_string()))?,
		);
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

	#[tokio::test]
	async fn a_service_without_the_list_is_an_error_not_an_empty_list() {
		let server = MockServer::start().await;
		Mock::given(method("GET"))
			.respond_with(ResponseTemplate::new(404))
			.mount(&server)
			.await;
		let hardest = Hardest::new(content::http::client("test"), server.uri());

		let error = hardest.clears(AiType::Barbarian).await.unwrap_err();
		assert!(matches!(error, Error::Status(404)), "{error}");
	}
}
