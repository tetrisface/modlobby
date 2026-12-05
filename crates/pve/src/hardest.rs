//! The hardest won games of a mode, and the games behind a player's own
//! record, each with the BAR replay to watch it in.
//!
//! The service lists a mode's hardest clears of the last 365 days and then one
//! list per calendar year (`rust-api/src/handlers/hardest_clears.rs`): it never
//! ranks one era against another, because the hardest lobbies of spring 2024
//! were won far more often than today's at the same challenge. A player's own
//! best clears ride on their record in [`crate::Challenges`].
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
	pub lists: Vec<ClearList>,
}

/// Whether `text` is a BAR replay id: exactly 32 lowercase hex digits.
pub fn is_replay_id(text: &str) -> bool {
	text.len() == 32
		&& text
			.bytes()
			.all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The lists with every clear whose id is not a replay id left out.
pub fn checked(mut clears: HardestClears) -> HardestClears {
	for list in &mut clears.lists {
		list.clears.retain(|clear| is_replay_id(&clear.game_id));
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
