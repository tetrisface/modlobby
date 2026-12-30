//! The tab's data against a server of our own, from made-up seasons.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use wrapped::{Answer, Error, Season, Service};

/// Four players' seasons, as the page's own tests are handed them.
const SEASONS: &str = include_str!("../../../app/src/lib/wrapped/seasons.sample.json");
const FULL_SEASON: u32 = 4242;
const NO_WINS: u32 = 4243;
const ONE_BATTLE: u32 = 4244;
const UNBROKEN_RUN: u32 = 4245;
const ACCOUNTS: [u32; 4] = [FULL_SEASON, NO_WINS, ONE_BATTLE, UNBROKEN_RUN];
const TAG: &str = "\"v1\"";
const DAY: u64 = 24 * 60 * 60;

/// The file pve.bar would publish for [`SEASONS`].
static SAMPLE: LazyLock<String> = LazyLock::new(|| {
	let seasons: Vec<Season> = serde_json::from_str(SEASONS).unwrap();
	let played = seasons.iter().flat_map(|season| &season.maps);
	let maps: BTreeSet<&str> = played.map(|map| map.name.as_str()).collect();
	let map_at = |name: &str| maps.iter().position(|map| *map == name).unwrap();
	// By ID, which is not the order of any film.
	let picks = seasons.iter().flat_map(|season| &season.picks);
	let battles: BTreeMap<&str, _> = picks.map(|pick| (pick.game_id.as_str(), pick)).collect();
	let battle_at = |id: &str| battles.keys().position(|battle| *battle == id).unwrap();

	let header = json!({
		"format": 1,
		"year": seasons[0].year,
		"through": seasons[0].through,
		"maps": maps,
		"players": seasons.len(),
		"battles": battles.len(),
	});
	let players = ACCOUNTS.iter().zip(&seasons).map(|(account, season)| {
		let maps = season
			.maps
			.iter()
			.map(|map| (map_at(&map.name), map.battles));
		let picks = season.picks.iter().map(|pick| {
			told(json!({
				"battle": battle_at(&pick.game_id),
				"seat": pick.seat,
				"awards": pick.awards,
			}))
		});
		let fields = json!({
			"wins": season.wins,
			"months": season.months,
			"maps": maps.collect::<Vec<_>>(),
			"homeWins": season.home_wins,
			"modeWins": season.mode_wins,
			"mapWins": season.map_wins,
			"picks": picks.collect::<Vec<_>>(),
			"streak": season.streak,
			"setbacks": season.setbacks,
			"awards": season.awards,
		});
		line(json!(account), fields)
	});
	let battles = battles.iter().map(|(id, pick)| {
		let fields = json!({
			"won": pick.won,
			"map": map_at(&pick.map),
			"day": pick.day,
			"mode": pick.mode,
			"opponent": pick.opponent,
			"seconds": pick.seconds,
			"size": pick.size,
			"players": pick.players,
			"settings": pick.settings,
			"comparison": pick.comparison,
			"recording": pick.recording,
		});
		line(json!(id), fields)
	});
	let lines: String = players.chain(battles).collect();
	format!("{header}\n{lines}")
});

/// A player's or battle's line: the ID is its first field.
fn line(id: Value, fields: Value) -> String {
	let fields = told(fields).to_string();
	format!("{{\"id\":{id},{}\n", &fields[1..])
}

/// The file leaves out what there is nothing of.
fn told(mut fields: Value) -> Value {
	let all = fields.as_object_mut().unwrap();
	all.retain(|_, value| !value.is_null() && *value != json!([]));
	fields
}

fn at(seconds: u64) -> SystemTime {
	UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
}

fn gzip(text: &str) -> Vec<u8> {
	let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
	gzip.write_all(text.as_bytes()).unwrap();
	gzip.finish().unwrap()
}

fn published(text: &str) -> ResponseTemplate {
	ResponseTemplate::new(200)
		.insert_header("ETag", TAG)
		.set_body_bytes(gzip(text))
}

async fn server(answer: ResponseTemplate, requests: u64) -> MockServer {
	let server = MockServer::start().await;
	Mock::given(method("GET"))
		.and(path("/2026.jsonl.gz"))
		.respond_with(answer)
		.expect(requests)
		.mount(&server)
		.await;
	server
}

fn service(server: &MockServer, dir: &Path) -> Service {
	Service::new(
		content::http::client("test"),
		format!("{}/2026.jsonl.gz", server.uri()),
		dir.to_owned(),
	)
}

async fn ask(service: &Service, account: u32, now: u64) -> Result<Answer, Error> {
	service.season(account, at(now), |_| false, |_, _| {}).await
}

async fn season(text: &str, account: u32) -> Season {
	let server = server(published(text), 1).await;
	let dir = tempfile::tempdir().unwrap();
	match ask(&service(&server, dir.path()), account, 0).await {
		Ok(Answer::Season { season }) => *season,
		other => panic!("{other:?}"),
	}
}

#[tokio::test]
async fn opening_the_tab_twice_is_one_request() {
	let server = server(published(&SAMPLE), 1).await;
	let dir = tempfile::tempdir().unwrap();
	let open = service(&server, dir.path());

	let (first, second) = tokio::join!(ask(&open, FULL_SEASON, 0), ask(&open, FULL_SEASON, 0));
	assert_eq!(first.unwrap(), second.unwrap());

	// Nor does the next start of modlobby ask, the same day.
	let restarted = service(&server, dir.path());
	assert!(matches!(
		ask(&restarted, FULL_SEASON, DAY - 1).await,
		Ok(Answer::Season { .. })
	));
}

#[tokio::test]
async fn a_day_later_an_unchanged_file_is_not_sent_again() {
	let server = MockServer::start().await;
	Mock::given(method("GET"))
		.and(header("If-None-Match", TAG))
		.respond_with(ResponseTemplate::new(304))
		.with_priority(1)
		.expect(1)
		.mount(&server)
		.await;
	Mock::given(method("GET"))
		.respond_with(published(&SAMPLE))
		.expect(1)
		.mount(&server)
		.await;
	let dir = tempfile::tempdir().unwrap();
	let service = service(&server, dir.path());

	let first = ask(&service, FULL_SEASON, 0).await.unwrap();
	assert_eq!(ask(&service, FULL_SEASON, DAY).await.unwrap(), first);
	// The 304 counts as that day's question.
	assert_eq!(ask(&service, FULL_SEASON, DAY + 60).await.unwrap(), first);
}

#[tokio::test]
async fn a_film_with_footage_stays_with_its_battles_and_its_numbers_go_on() {
	// The next day's file has another win, other best battles, and more to say of
	// each.
	let lines: Vec<&str> = SAMPLE.splitn(3, '\n').collect();
	let mut player: Value = serde_json::from_str(lines[1]).unwrap();
	let id = player.as_object_mut().unwrap().remove("id").unwrap();
	player["wins"] = json!(49);
	player["picks"].as_array_mut().unwrap().remove(0);
	let rest = lines[2].replace(r#""settings":["#, r#""settings":["Scav Hell","#);
	let newer = format!("{}\n{}{rest}", lines[0], line(id, player));

	for (has_footage, maps) in [
		(
			true,
			vec!["Supreme Isthmus", "Proving Grounds", "All That Glitters"],
		),
		(false, vec!["Proving Grounds", "All That Glitters"]),
	] {
		let dir = tempfile::tempdir().unwrap();
		let today = server(published(&SAMPLE), 1).await;
		let Ok(Answer::Season { season }) = ask(&service(&today, dir.path()), FULL_SEASON, 0).await
		else {
			panic!("no season");
		};
		let filmed = season.picks[2].game_id.clone();
		let tomorrow = server(published(&newer), 1).await;
		let answer = service(&tomorrow, dir.path())
			.season(
				FULL_SEASON,
				at(DAY),
				|id| has_footage && id == filmed,
				|_, _| {},
			)
			.await;
		let Ok(Answer::Season { season }) = answer else {
			panic!("{answer:?}");
		};
		assert_eq!(season.wins, 49);
		let picked: Vec<_> = season.picks.iter().map(|pick| &*pick.map).collect();
		assert_eq!(picked, maps);
		let last_two = season.picks.iter().rev().take(2);
		let told: Vec<_> = last_two.map(|pick| &*pick.settings[0]).collect();
		assert_eq!(told, ["Scav Hell"; 2]);
	}
}

#[tokio::test]
async fn a_year_counted_to_its_end_is_never_asked_about_again() {
	let whole = SAMPLE.replacen(
		"\"through\":\"2026-12-27\"",
		"\"through\":\"2026-12-31\"",
		1,
	);
	let server = server(published(&whole), 1).await;
	let dir = tempfile::tempdir().unwrap();
	let service = service(&server, dir.path());

	let first = ask(&service, FULL_SEASON, 0).await.unwrap();
	assert_eq!(ask(&service, FULL_SEASON, 60 * DAY).await.unwrap(), first);
}

#[tokio::test]
async fn only_the_players_own_part_stays_on_disk() {
	let server = server(published(&SAMPLE), 1).await;
	let dir = tempfile::tempdir().unwrap();
	ask(&service(&server, dir.path()), FULL_SEASON, 0)
		.await
		.unwrap();

	let files: Vec<_> = std::fs::read_dir(dir.path())
		.unwrap()
		.map(|entry| entry.unwrap().path())
		.collect();
	assert_eq!(files, [dir.path().join("4242.json")]);
	let kept = std::fs::read_to_string(&files[0]).unwrap();
	assert!(kept.contains("Sample_Commander"));
	for other in ["Sample_Learner", "Sample_Newcomer", "Sample_Winner"] {
		assert!(!kept.contains(other), "{other}");
	}
}

#[tokio::test]
async fn a_maps_name_is_told_in_words() {
	let file = SAMPLE.replacen("Supreme Isthmus", "Supreme_Isthmus", 1);
	assert_eq!(
		season(&file, FULL_SEASON).await,
		season(&SAMPLE, FULL_SEASON).await
	);
}

#[tokio::test]
async fn a_full_season_is_read_whole() {
	let season = season(&SAMPLE, FULL_SEASON).await;

	assert_eq!((season.battles, season.wins), (84, 48));
	assert_eq!(season.maps.len(), 7);
	assert_eq!(season.maps[0].name, "Full Metal Plate");
	assert_eq!(season.maps[0].battles, 30);
	assert_eq!(season.streak.as_ref().unwrap().wins, 10);
	assert_eq!(season.setbacks[0].day, "2026-01-25");
	assert!(season.awards.as_ref().unwrap().complete);
	// In the film's order, which is not the file's.
	let maps: Vec<&str> = season.picks.iter().map(|pick| pick.map.as_str()).collect();
	assert_eq!(
		maps,
		["Supreme Isthmus", "Proving Grounds", "All That Glitters"]
	);
	let lead = &season.picks[0];
	assert_eq!(
		lead.players[lead.seat.unwrap() as usize],
		"Sample_Commander"
	);
	assert_eq!(lead.comparison.as_ref().unwrap().prior_players, Some(257));
	assert!(lead.recording.is_some());
	assert_eq!(season.picks[2].recording, None);
}

#[tokio::test]
async fn what_the_file_leaves_out_is_absent_and_not_zero() {
	let without_wins = season(&SAMPLE, NO_WINS).await;
	assert_eq!((without_wins.battles, without_wins.wins), (4, 0));
	assert_eq!(without_wins.streak, None);
	assert_eq!(without_wins.awards, None);
	assert_eq!(without_wins.picks.len(), 1);
	assert!(!without_wins.picks[0].won);
	assert_eq!(without_wins.picks[0].comparison, None);

	let single = season(&SAMPLE, ONE_BATTLE).await;
	assert_eq!((single.battles, single.picks[0].size), (1, 1));

	let unbroken = season(&SAMPLE, UNBROKEN_RUN).await;
	assert_eq!(unbroken.wins, unbroken.battles);
	assert_eq!(unbroken.setbacks, []);
}

#[tokio::test]
async fn the_page_is_tested_with_what_this_makes_of_the_sample() {
	let mut seasons = Vec::new();
	for account in ACCOUNTS {
		seasons.push(season(&SAMPLE, account).await);
	}
	assert_eq!(
		serde_json::to_value(&seasons).unwrap(),
		serde_json::from_str::<serde_json::Value>(SEASONS).unwrap(),
		"{}",
		serde_json::to_string(&seasons).unwrap()
	);
}

#[tokio::test]
async fn an_account_without_a_line_has_no_battles() {
	let server = server(published(&SAMPLE), 1).await;
	let dir = tempfile::tempdir().unwrap();
	// 424 begins 4242, which is another account.
	let answer = ask(&service(&server, dir.path()), 424, 0).await.unwrap();
	assert_eq!(
		answer,
		Answer::NoBattles {
			year: 2026,
			through: "2026-12-27".to_owned()
		}
	);
}

#[tokio::test]
async fn before_the_file_is_published_it_is_asked_for_once_a_day() {
	let dir = tempfile::tempdir().unwrap();
	let unpublished = server(ResponseTemplate::new(404), 1).await;
	for now in [0, DAY - 1] {
		// Each time a new start of modlobby.
		let service = service(&unpublished, dir.path());
		assert_eq!(
			ask(&service, FULL_SEASON, now).await.unwrap(),
			Answer::NotReady
		);
	}
	// A server that fails has not said that the year is still to come.
	let failing = server(ResponseTemplate::new(500), 1).await;
	assert!(
		ask(&service(&failing, dir.path()), FULL_SEASON, DAY)
			.await
			.is_err()
	);
	let published = server(published(&SAMPLE), 1).await;
	assert!(matches!(
		ask(&service(&published, dir.path()), FULL_SEASON, DAY).await,
		Ok(Answer::Season { .. })
	));
}

#[tokio::test]
async fn a_clock_that_was_ahead_does_not_hold_back_the_next_question() {
	let server = server(published(&SAMPLE), 2).await;
	let dir = tempfile::tempdir().unwrap();
	let service = service(&server, dir.path());
	for now in [300 * DAY, 0] {
		assert!(ask(&service, FULL_SEASON, now).await.is_ok());
	}
}

#[tokio::test]
async fn another_format_asks_for_an_update_whatever_else_it_holds() {
	let server = server(published("{\"format\":2,\"seasons\":{}}\n"), 1).await;
	let dir = tempfile::tempdir().unwrap();
	assert_eq!(
		ask(&service(&server, dir.path()), FULL_SEASON, 0)
			.await
			.unwrap(),
		Answer::NeedsUpdate
	);
}

#[tokio::test]
async fn a_damaged_file_is_refused_even_past_the_players_own_lines() {
	let mut cut = gzip(&SAMPLE);
	cut.truncate(cut.len() - 9);
	let mut flipped = gzip(&SAMPLE);
	let checksum = flipped.len() - 8;
	flipped[checksum] ^= 1;
	// One line more than there is: every battle would be taken for the next one.
	let players = SAMPLE.replacen("\"players\":4", "\"players\":5", 1);
	let battles = SAMPLE.replacen("\"battles\":8", "\"battles\":4000000000", 1);
	assert!(players != *SAMPLE && battles != *SAMPLE);
	for file in [
		cut,
		flipped,
		b"<html></html>".to_vec(),
		gzip(&players),
		gzip(&battles),
	] {
		let server = server(ResponseTemplate::new(200).set_body_bytes(file), 1).await;
		let dir = tempfile::tempdir().unwrap();
		let error = ask(&service(&server, dir.path()), FULL_SEASON, 0)
			.await
			.unwrap_err();
		assert!(matches!(error, Error::Damaged(_)), "{error}");
		assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
	}
}

#[tokio::test]
async fn a_failed_refresh_shows_the_kept_year_and_waits_a_day() {
	let dir = tempfile::tempdir().unwrap();
	let first = {
		let server = server(published(&SAMPLE), 1).await;
		ask(&service(&server, dir.path()), FULL_SEASON, 0)
			.await
			.unwrap()
	};
	let failing = server(ResponseTemplate::new(500), 1).await;
	let service = service(&failing, dir.path());
	for now in [DAY, DAY + 60] {
		assert_eq!(ask(&service, FULL_SEASON, now).await.unwrap(), first);
	}
}

#[tokio::test]
async fn a_failure_with_nothing_kept_is_an_error() {
	let server = server(ResponseTemplate::new(500), 1).await;
	let dir = tempfile::tempdir().unwrap();
	let error = ask(&service(&server, dir.path()), FULL_SEASON, 0)
		.await
		.unwrap_err();
	assert!(matches!(error, Error::Status(500)), "{error}");
}
