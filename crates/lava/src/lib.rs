//! lavabalance's lava ratings, for the people in a room.
//!
//! lavabalance (<https://lavabalance.fogofwar.dev>, MIT) rates players of the
//! Supreme LAVA lobby with "LOS", OpenSkill over lava games only, and its bot
//! balances that lobby. Its public API cannot look up a whole room at once, so
//! pve.bar mirrors its ratings into one document (`python/features/lavabalance`
//! in pve-stats) and this crate reads that. Nothing here computes a rating; the
//! app's copy of lavabalance's balancer turns these into a split.
//!
//! **What a player is, to a room.** Rated: mu, sigma and how many rated lava
//! games stand behind them. New: never in a rated lava game, which the
//! balancer prices as a debutant. Private: rated, but hidden on lavabalance, so
//! nothing is shown for them and a room with one is not balanced -- guessing
//! their rating gives splits far from even.
//!
//! **Kept on disk, asked again every couple of minutes.** The mirror moves at
//! most every ten minutes and CloudFront holds the document a minute, so the
//! question is nearly always a bodiless `304`. A failure keeps the last copy;
//! its age says how far to trust it ([`STALE_AFTER`]).
//!
//! **Refused rather than misread.** A document of another shape or another
//! contract (`los-4`: the handicap and win chance the app's balancer assumes)
//! is treated as no document at all.
//!
//! **A better balance than LOS alone, where the mirror publishes one.** The
//! document may carry a model ([`LavaModel`]) and how much each player played
//! in the past week. The app then evens those out too. Without them, or with a
//! model of a form it does not know, it balances exactly as lavabalance does,
//! so the mirror can withdraw a model that stops predicting results.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub mod detect;

pub use detect::{bossed_by_bot, is_lava};

/// Where pve.bar publishes the mirror.
pub const ENDPOINT: &str = "https://d29i3oohxql6zz.cloudfront.net/lavabalance/ratings.json";

/// The document shape this reads.
pub const DOCUMENT_VERSION: u32 = 1;

/// The formulas the app's copy of lavabalance's balancer implements. The
/// mirror stops publishing when lavabalance's served numbers stop matching
/// them; a document naming another contract is not read.
pub const CONTRACT: &str = "los-4";

/// The function the app's balancer applies a model's weights in.
pub const MODEL_FORM: &str = "lava-logit-1";

/// How long a copy in memory is used before the server is asked again.
pub const FRESH_FOR: Duration = Duration::from_secs(2 * 60);

/// How old the mirror's last check may be before its ratings are shown as old
/// and not balanced with. It checks every ten minutes and rewrites the
/// document at least hourly, so three hours is a mirror that has stopped.
pub const STALE_AFTER: Duration = Duration::from_secs(3 * 60 * 60);

/// How long to leave the server alone after a failed request.
pub const RETRY_AFTER: Duration = Duration::from_secs(60);

/// Ten thousand players are about 240 KB; this leaves room to grow and stops
/// a misrouted answer from being read unbounded.
pub const BODY_LIMIT: usize = 8 * 1024 * 1024;

/// Under the config directory's `cache/`.
pub const CACHE_FILE: &str = "lavabalance-ratings.json.gz";

/// One player's standing on lavabalance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LavaRating {
	pub mu: f64,
	pub sigma: f64,
	/// Rated lava games behind this mu and sigma; the new-player handicap
	/// shrinks with it.
	pub games: u32,
	/// Of those, the ones in the 7 days before the mirror's last check. 0 where
	/// the mirror does not say, and then the room has no `model` either.
	pub recent: u32,
}

/// What else tells who wins a lava game, as weights in log-odds. Fitted on
/// lavabalance's own 8v8 games (pve-stats), never here.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LavaModel {
	/// Per mu, for each of a side's three best.
	pub w_top: f64,
	/// Per mu, for everybody else.
	pub w_rest: f64,
	/// Per ln(1 + rated lava games in the past 7 days).
	pub k_act: f64,
	/// Per point of the OpenSkill the room shows.
	pub k_os: f64,
	/// The OpenSkill counted for somebody the room shows none for.
	pub os_unknown: f64,
}

impl LavaModel {
	/// The published model, or `None` for a form this app does not apply or
	/// weights no fit would give.
	fn read(published: serde_json::Value) -> Option<Self> {
		if published.get("form")?.as_str()? != MODEL_FORM {
			return None;
		}
		let model: Self = serde_json::from_value(published).ok()?;
		let weights = [model.w_top, model.w_rest, model.k_act, model.k_os];
		(weights.iter().all(|weight| (0.0..=1.0).contains(weight))
			&& (0.0..=60.0).contains(&model.os_unknown))
		.then_some(model)
	}
}

/// What the room knows about one person in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum LavaStanding {
	Rated,
	/// Never in a rated lava game.
	New,
	/// Rated, but hidden on lavabalance: nothing is shown, nothing is balanced.
	Private,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LavaMember {
	pub name: String,
	pub standing: LavaStanding,
	/// Present when `standing` is `rated`.
	pub rating: Option<LavaRating>,
}

/// A lava room's people, as lavabalance rates them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LavaRoom {
	/// When the mirror last found lavabalance consistent with these ratings,
	/// RFC 3339.
	pub checked_at: String,
	/// Past [`STALE_AFTER`]: shown as old, not balanced with.
	pub stale: bool,
	/// What to balance with beyond LOS, where the mirror publishes it.
	pub model: Option<LavaModel>,
	/// Everyone in the room the server gave an account id for.
	pub members: Vec<LavaMember>,
	/// The running game's own ratings; `null` with no game, or where who
	/// started it is not known.
	pub started: Option<LavaStart>,
}

/// What the running game was rated by at its start, for whoever started it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LavaStart {
	pub model: Option<LavaModel>,
	/// Everyone it started with whose account is known.
	pub members: Vec<LavaMember>,
}

/// The published document, as sent.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
	version: u32,
	contract: String,
	checked_at: String,
	ids: Vec<u64>,
	mu: Vec<f64>,
	sigma: Vec<f64>,
	games: Vec<u32>,
	private: Vec<u64>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	games7d: Option<Vec<u32>>,
	/// Kept as sent: a form this app does not know has a shape of its own.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	model: Option<serde_json::Value>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("lava ratings request failed: {0}")]
	Transport(#[from] reqwest::Error),
	#[error("lava ratings returned HTTP {0}")]
	Status(u16),
	#[error("lava ratings document is {0} bytes, over the limit")]
	TooLarge(usize),
	#[error("lava ratings document could not be read: {0}")]
	Malformed(String),
}

/// Every rated player, and who is private.
#[derive(Debug, Clone, PartialEq)]
pub struct Ratings {
	checked_at: String,
	checked_secs: u64,
	rated: HashMap<u64, LavaRating>,
	private: HashSet<u64>,
	model: Option<LavaModel>,
}

impl Ratings {
	fn from_document(document: Document) -> Result<Self, Error> {
		let bad = |why: &str| Err(Error::Malformed(why.to_owned()));
		if document.version != DOCUMENT_VERSION {
			return bad("another document version");
		}
		if document.contract != CONTRACT {
			return bad("another contract");
		}
		let count = document.ids.len();
		if document.mu.len() != count
			|| document.sigma.len() != count
			|| document.games.len() != count
			|| document
				.games7d
				.as_ref()
				.is_some_and(|recent| recent.len() != count)
		{
			return bad("columns of different lengths");
		}
		let Some(checked_secs) = rfc3339_seconds(&document.checked_at) else {
			return bad("checkedAt is not a time");
		};
		let mut rated = HashMap::with_capacity(count);
		for (index, id) in document.ids.iter().enumerate() {
			let rating = LavaRating {
				mu: document.mu[index],
				sigma: document.sigma[index],
				games: document.games[index],
				recent: document.games7d.as_ref().map_or(0, |recent| recent[index]),
			};
			let sane = rating.mu.is_finite()
				&& (-200.0..=300.0).contains(&rating.mu)
				&& rating.sigma.is_finite()
				&& (0.0..=9.0).contains(&rating.sigma)
				&& rating.games >= 1;
			if !sane || rated.insert(*id, rating).is_some() {
				return bad("a rating out of range, or listed twice");
			}
		}
		let private: HashSet<u64> = document.private.iter().copied().collect();
		if private.iter().any(|id| rated.contains_key(id)) {
			return bad("a player both rated and private");
		}
		// The weights count recent games, so without the column they say nothing.
		let model = document
			.games7d
			.and(document.model)
			.and_then(LavaModel::read);
		Ok(Self {
			checked_at: document.checked_at,
			checked_secs,
			rated,
			private,
			model,
		})
	}

	/// The people of a room, in the order given. Anyone without an account
	/// id -- a LAN player, an AI -- is left out: lavabalance knows accounts.
	pub fn room<'a>(
		&self,
		members: impl IntoIterator<Item = (&'a str, Option<u64>)>,
		now: SystemTime,
	) -> LavaRoom {
		let members = members
			.into_iter()
			.filter_map(|(name, id)| {
				let id = id?;
				let (standing, rating) = match self.rated.get(&id) {
					Some(rating) => (LavaStanding::Rated, Some(*rating)),
					None if self.private.contains(&id) => (LavaStanding::Private, None),
					None => (LavaStanding::New, None),
				};
				Some(LavaMember {
					name: name.to_owned(),
					standing,
					rating,
				})
			})
			.collect();
		LavaRoom {
			checked_at: self.checked_at.clone(),
			stale: seconds(now).saturating_sub(self.checked_secs) > STALE_AFTER.as_secs(),
			model: self.model,
			members,
			started: None,
		}
	}

	pub fn len(&self) -> usize {
		self.rated.len()
	}

	pub fn is_empty(&self) -> bool {
		self.rated.is_empty()
	}
}

/// What the cache file holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cached {
	etag: Option<String>,
	document: Document,
}

#[derive(Default)]
struct Held {
	ratings: Option<(Arc<Ratings>, Instant)>,
	etag: Option<String>,
	failed_at: Option<Instant>,
	/// Whether the disk copy has been looked at this run.
	read_disk: bool,
}

/// The mirror, asked at most every [`FRESH_FOR`] and remembered on disk.
///
/// The HTTP client is handed in, as for `pve` and `widgets`: modlobby has one
/// client for everything it asks, so every request carries the same name and
/// shares one connection pool.
pub struct Service {
	client: reqwest::Client,
	endpoint: String,
	cache: PathBuf,
	held: tokio::sync::Mutex<Held>,
}

impl Service {
	pub fn new(client: reqwest::Client, endpoint: impl Into<String>, cache_dir: &Path) -> Self {
		Self {
			client,
			endpoint: endpoint.into(),
			cache: cache_dir.join(CACHE_FILE),
			held: tokio::sync::Mutex::new(Held::default()),
		}
	}

	/// The ratings, or `None` when there have never been readable ones.
	///
	/// Callers arriving together share one request: the lock is held across
	/// it, which costs nothing here, since nobody wants a stale answer sooner.
	pub async fn ratings(&self) -> Option<Arc<Ratings>> {
		let mut held = self.held.lock().await;
		if !held.read_disk {
			held.read_disk = true;
			if let Some(cached) = read(&self.cache) {
				match Ratings::from_document(cached.document) {
					Ok(ratings) => {
						// Old enough to ask about at once; the tag makes that cheap.
						let asked = Instant::now()
							.checked_sub(FRESH_FOR)
							.unwrap_or_else(Instant::now);
						held.ratings = Some((Arc::new(ratings), asked));
						held.etag = cached.etag;
					}
					Err(error) => tracing::warn!(%error, "lava ratings: cached copy not used"),
				}
			}
		}
		if let Some((ratings, at)) = &held.ratings
			&& at.elapsed() < FRESH_FOR
		{
			return Some(ratings.clone());
		}
		if let Some(failed_at) = held.failed_at
			&& failed_at.elapsed() < RETRY_AFTER
		{
			return held.ratings.as_ref().map(|(ratings, _)| ratings.clone());
		}
		match fetch(&self.client, &self.endpoint, held.etag.as_deref()).await {
			Ok(Fetched::Unchanged) => {
				held.failed_at = None;
				if let Some((_, at)) = held.ratings.as_mut() {
					*at = Instant::now();
				}
			}
			Ok(Fetched::New { etag, document }) => {
				match Ratings::from_document(Document::clone(&document)) {
					Ok(ratings) => {
						write(
							&self.cache,
							&Cached {
								etag: etag.clone(),
								document: *document,
							},
						);
						held.ratings = Some((Arc::new(ratings), Instant::now()));
						held.etag = etag;
						held.failed_at = None;
					}
					Err(error) => {
						tracing::warn!(%error, "lava ratings: document refused");
						held.failed_at = Some(Instant::now());
					}
				}
			}
			Err(error) => {
				tracing::debug!(%error, stale = held.ratings.is_some(), "lava ratings: not refreshed");
				held.failed_at = Some(Instant::now());
			}
		}
		held.ratings.as_ref().map(|(ratings, _)| ratings.clone())
	}
}

enum Fetched {
	Unchanged,
	New {
		etag: Option<String>,
		document: Box<Document>,
	},
}

async fn fetch(client: &reqwest::Client, url: &str, etag: Option<&str>) -> Result<Fetched, Error> {
	let mut request = client.get(url).timeout(Duration::from_secs(20));
	if let Some(etag) = etag {
		request = request.header(reqwest::header::IF_NONE_MATCH, etag);
	}
	let response = request.send().await?;
	let status = response.status();
	if status == reqwest::StatusCode::NOT_MODIFIED && etag.is_some() {
		return Ok(Fetched::Unchanged);
	}
	if !status.is_success() {
		return Err(Error::Status(status.as_u16()));
	}
	let etag = response
		.headers()
		.get(reqwest::header::ETAG)
		.and_then(|value| value.to_str().ok())
		.map(str::to_owned);
	let body = response.bytes().await?;
	if body.len() > BODY_LIMIT {
		return Err(Error::TooLarge(body.len()));
	}
	let document =
		serde_json::from_slice(&body).map_err(|error| Error::Malformed(error.to_string()))?;
	Ok(Fetched::New { etag, document })
}

/// The cached copy, or `None` when there is no readable one.
fn read(path: &Path) -> Option<Cached> {
	let compressed = std::fs::read(path).ok()?;
	let mut json = String::new();
	flate2::read::GzDecoder::new(compressed.as_slice())
		.read_to_string(&mut json)
		.ok()?;
	serde_json::from_str(&json).ok()
}

/// Temp file and rename, so a crash never leaves half a document behind.
fn write(path: &Path, cached: &Cached) {
	let written = (|| {
		if let Some(parent) = path.parent() {
			std::fs::create_dir_all(parent)?;
		}
		let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
		encoder.write_all(&serde_json::to_vec(cached)?)?;
		let tmp = path.with_extension("gz.tmp");
		std::fs::write(&tmp, encoder.finish()?)?;
		std::fs::rename(&tmp, path)
	})();
	if let Err(error) = written {
		tracing::warn!(%error, path = %path.display(), "lava ratings cache not written");
	}
}

fn seconds(time: SystemTime) -> u64 {
	time.duration_since(UNIX_EPOCH)
		.map(|since| since.as_secs())
		.unwrap_or(0)
}

/// Seconds since the epoch of an RFC 3339 UTC time (`2026-12-20T21:00:00Z`,
/// fractions allowed), which is the only form the mirror writes.
fn rfc3339_seconds(text: &str) -> Option<u64> {
	let text = text.strip_suffix('Z')?;
	let (date, time) = text.split_once('T')?;
	let mut date = date.splitn(3, '-').map(str::parse::<i64>);
	let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
	let time = time.split('.').next()?;
	let mut time = time.splitn(3, ':').map(str::parse::<i64>);
	let (hour, minute, second) = (time.next()?.ok()?, time.next()?.ok()?, time.next()?.ok()?);
	if !(1..=12).contains(&month)
		|| !(1..=31).contains(&day)
		|| hour > 23
		|| minute > 59
		|| second > 60
	{
		return None;
	}
	// Days from the civil date (Howard Hinnant's algorithm).
	let year = if month <= 2 { year - 1 } else { year };
	let era = year.div_euclid(400);
	let year_of_era = year - era * 400;
	let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
	let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
	let days = era * 146_097 + day_of_era - 719_468;
	u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

#[cfg(test)]
mod tests {
	use super::*;
	use wiremock::matchers::{header, method, path};
	use wiremock::{Mock, MockServer, ResponseTemplate};

	fn client() -> reqwest::Client {
		content::http::client("test")
	}

	fn document(checked_at: &str) -> serde_json::Value {
		serde_json::json!({
			"version": DOCUMENT_VERSION,
			"contract": CONTRACT,
			"checkedAt": checked_at,
			"newestGame": "2026-12-20T19:13:29.000Z",
			"ids": [10, 20],
			"mu": [31.5, 18.25],
			"sigma": [4.1, 7.9],
			"games": [300, 4],
			"private": [30],
		})
	}

	fn ratings(value: serde_json::Value) -> Result<Ratings, Error> {
		Ratings::from_document(serde_json::from_value(value).unwrap())
	}

	fn at(text: &str) -> SystemTime {
		UNIX_EPOCH + Duration::from_secs(rfc3339_seconds(text).unwrap())
	}

	#[test]
	fn times_read_as_the_mirror_writes_them() {
		assert_eq!(rfc3339_seconds("1970-01-01T00:00:00Z"), Some(0));
		assert_eq!(rfc3339_seconds("2026-12-20T21:00:00Z"), Some(1_797_800_400));
		assert_eq!(
			rfc3339_seconds("2024-02-29T12:30:15.500Z"),
			Some(1_709_209_815)
		);
		assert_eq!(rfc3339_seconds("2026-12-20T21:00:00+01:00"), None);
		assert_eq!(rfc3339_seconds("yesterday"), None);
	}

	#[test]
	fn a_room_reads_rated_new_and_private_and_leaves_out_who_has_no_account() {
		let ratings = ratings(document("2026-12-20T21:00:00Z")).unwrap();
		let room = ratings.room(
			[
				("Rook", Some(10)),
				("Newt", Some(99)),
				("Shade", Some(30)),
				("LanGuest", None),
			],
			at("2026-12-20T21:30:00Z"),
		);
		assert!(!room.stale);
		let standings: Vec<_> = room
			.members
			.iter()
			.map(|m| (m.name.as_str(), m.standing))
			.collect();
		assert_eq!(
			standings,
			[
				("Rook", LavaStanding::Rated),
				("Newt", LavaStanding::New),
				("Shade", LavaStanding::Private)
			]
		);
		assert_eq!(
			room.members[0].rating,
			Some(LavaRating {
				mu: 31.5,
				sigma: 4.1,
				games: 300,
				recent: 0,
			})
		);
		assert_eq!(room.members[2].rating, None);
	}

	#[test]
	fn an_old_check_is_stale() {
		let ratings = ratings(document("2026-12-20T21:00:00Z")).unwrap();
		assert!(ratings.room([], at("2026-12-21T00:00:01Z")).stale);
		assert!(!ratings.room([], at("2026-12-20T23:59:59Z")).stale);
	}

	#[test]
	fn a_document_it_was_not_written_for_is_refused() {
		let mut other = document("2026-12-20T21:00:00Z");
		other["contract"] = "los-5".into();
		assert!(ratings(other).is_err());
		let mut ragged = document("2026-12-20T21:00:00Z");
		ragged["mu"] = serde_json::json!([31.5]);
		assert!(ratings(ragged).is_err());
		let mut both = document("2026-12-20T21:00:00Z");
		both["private"] = serde_json::json!([10]);
		assert!(ratings(both).is_err());
		let mut wild = document("2026-12-20T21:00:00Z");
		wild["sigma"] = serde_json::json!([4.1, 50.0]);
		assert!(ratings(wild).is_err());
	}

	/// The document with what the balancer model needs beside the ratings.
	fn modelled() -> serde_json::Value {
		let mut document = document("2026-12-20T21:00:00Z");
		document["games7d"] = serde_json::json!([21, 0]);
		document["model"] = serde_json::json!({
			"form": "lava-logit-1",
			"wTop": 0.041, "wRest": 0.023, "kAct": 0.1, "kOs": 0.0125, "osUnknown": 18.3,
		});
		document
	}

	fn room_of(value: serde_json::Value) -> LavaRoom {
		ratings(value)
			.unwrap()
			.room([("Rook", Some(10))], at("2026-12-20T21:30:00Z"))
	}

	#[test]
	fn a_room_carries_the_model_and_how_much_its_people_played_lately() {
		let room = room_of(modelled());
		assert_eq!(room.members[0].rating.unwrap().recent, 21);
		assert_eq!(
			room.model,
			Some(LavaModel {
				w_top: 0.041,
				w_rest: 0.023,
				k_act: 0.1,
				k_os: 0.0125,
				os_unknown: 18.3,
			})
		);
	}

	#[test]
	fn ratings_still_read_where_the_model_cannot_be_used() {
		let mut unknown_form = modelled();
		unknown_form["model"] = serde_json::json!({ "form": "lava-logit-2", "matrix": [[1]] });
		let mut wild = modelled();
		wild["model"]["wTop"] = 40.into();
		let mut incomplete = modelled();
		incomplete["model"].as_object_mut().unwrap().remove("kOs");
		let mut no_activity = modelled();
		no_activity.as_object_mut().unwrap().remove("games7d");
		for document in [
			document("2026-12-20T21:00:00Z"),
			unknown_form,
			wild,
			incomplete,
			no_activity,
		] {
			let room = room_of(document);
			assert_eq!(room.model, None);
			assert_eq!(room.members[0].rating.unwrap().mu, 31.5);
		}
	}

	#[test]
	fn an_activity_column_that_does_not_line_up_is_refused() {
		let mut ragged = modelled();
		ragged["games7d"] = serde_json::json!([21]);
		assert!(ratings(ragged).is_err());
	}

	#[test]
	fn the_model_survives_the_disk_copy() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join(CACHE_FILE);
		let cached = Cached {
			etag: None,
			document: serde_json::from_value(modelled()).unwrap(),
		};
		write(&path, &cached);
		let ratings = Ratings::from_document(read(&path).unwrap().document).unwrap();
		let room = ratings.room([("Rook", Some(10))], at("2026-12-20T21:30:00Z"));
		assert!(room.model.is_some());
		assert_eq!(room.members[0].rating.unwrap().recent, 21);
	}

	#[tokio::test]
	async fn fetched_once_then_answered_from_memory_then_asked_with_the_tag() {
		let server = MockServer::start().await;
		Mock::given(method("GET"))
			.and(path("/lavabalance/ratings.json"))
			.respond_with(
				ResponseTemplate::new(200)
					.insert_header("etag", "\"v1\"")
					.set_body_json(document("2026-12-20T21:00:00Z")),
			)
			.expect(1)
			.mount(&server)
			.await;
		let dir = tempfile::tempdir().unwrap();
		let url = format!("{}/lavabalance/ratings.json", server.uri());
		let service = Service::new(client(), &url, dir.path());
		assert_eq!(service.ratings().await.unwrap().len(), 2);
		assert_eq!(service.ratings().await.unwrap().len(), 2);
		server.verify().await;

		// A new run starts from the disk copy and confirms it with its tag.
		server.reset().await;
		Mock::given(method("GET"))
			.and(header("if-none-match", "\"v1\""))
			.respond_with(ResponseTemplate::new(304))
			.expect(1)
			.mount(&server)
			.await;
		let again = Service::new(client(), &url, dir.path());
		assert_eq!(again.ratings().await.unwrap().len(), 2);
		server.verify().await;
	}

	#[tokio::test]
	async fn a_failure_keeps_the_copy_held_and_waits_before_asking_again() {
		let server = MockServer::start().await;
		Mock::given(method("GET"))
			.respond_with(ResponseTemplate::new(503))
			.expect(1)
			.mount(&server)
			.await;
		let dir = tempfile::tempdir().unwrap();
		let service = Service::new(client(), server.uri(), dir.path());
		assert!(service.ratings().await.is_none());
		assert!(service.ratings().await.is_none());
		server.verify().await;
	}

	#[tokio::test]
	async fn a_refused_document_is_not_cached() {
		let server = MockServer::start().await;
		let mut other = document("2026-12-20T21:00:00Z");
		other["version"] = 2.into();
		Mock::given(method("GET"))
			.respond_with(ResponseTemplate::new(200).set_body_json(other))
			.mount(&server)
			.await;
		let dir = tempfile::tempdir().unwrap();
		let service = Service::new(client(), server.uri(), dir.path());
		assert!(service.ratings().await.is_none());
		assert!(!dir.path().join(CACHE_FILE).exists());
	}
}
