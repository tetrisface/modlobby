//! A map search: the springfiles `find` API, which answers a map's name with
//! where its file is, and the map fetched from that answer.
//!
//! Asked here rather than by pr-downloader, which takes an answer's word for
//! what each entry is and where it goes: it downloads every entry whatever it
//! calls itself, and unpacks one calling itself an engine by the paths inside
//! it, `..` and all. Here only the map asked for is taken, as one archive
//! into `maps/`.
//!
//! [`check`] is whether an address looks like a search at all. The API has no
//! "are you one" call, so the only thing to ask is for a map that cannot
//! exist. A search answers that with a 404 or an empty list; a web page, a
//! mistyped host or a server that is down answers otherwise. That is all it
//! can show — any address that 404s passes — which is enough to catch what
//! people actually get wrong when typing one in.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::sources::{self, Asset};

#[derive(Debug, thiserror::Error)]
pub enum Error {
	/// The search answered, and has no such map: a 404, or a list without it.
	#[error("{search} does not have {map}")]
	NotFound { search: String, map: String },
	#[error("{0}")]
	Failed(String),
}

/// The file `listed` names as the map called exactly `name`: one archive
/// under a plain file name, from its first https mirror, with the size and
/// MD5 the answer gave. Every other entry is passed over, whatever it calls
/// itself.
fn pick(listed: Vec<serde_json::Value>, name: &str) -> Option<Asset> {
	#[derive(Deserialize)]
	struct Listed {
		springname: String,
		category: String,
		filename: String,
		#[serde(default)]
		size: u64,
		#[serde(default)]
		md5: Option<String>,
		mirrors: Vec<String>,
	}
	listed
		.into_iter()
		.filter_map(|one| serde_json::from_value::<Listed>(one).ok())
		.filter(|file| file.category == "map" && file.springname == name)
		.filter(|file| sources::plain_archive(&file.filename))
		.find_map(|file| {
			let url = file
				.mirrors
				.into_iter()
				.find(|mirror| mirror.starts_with("https://"))?;
			let digest = file
				.md5
				.filter(|md5| crate::is_md5(md5))
				.map(|md5| format!("md5:{}", md5.to_ascii_lowercase()));
			Some(Asset {
				name: file.filename,
				url,
				size: file.size,
				digest,
			})
		})
}

/// The map `name`, asked of the search at `search` and installed into `maps`.
pub async fn fetch(
	http: &reqwest::Client,
	search: &str,
	name: &str,
	maps: &Path,
	report: impl FnMut(u64, u64),
) -> Result<PathBuf, Error> {
	let failed = |reason: String| Error::Failed(format!("{search}: {reason}"));
	let not_found = || Error::NotFound {
		search: search.to_owned(),
		map: name.to_owned(),
	};
	let url = reqwest::Url::parse_with_params(search, [("category", "map"), ("springname", name)])
		.map_err(|err| failed(err.to_string()))?;
	let response = http
		.get(url)
		.send()
		.await
		.map_err(|err| failed(err.to_string()))?;
	if response.status() == reqwest::StatusCode::NOT_FOUND {
		return Err(not_found());
	}
	let body = async { response.error_for_status()?.text().await }
		.await
		.map_err(|err| failed(err.to_string()))?;
	let listed = serde_json::from_str(&body)
		.map_err(|_| failed("the answer is not a map search's list".into()))?;
	let asset = pick(listed, name).ok_or_else(not_found)?;
	sources::install(http, &asset, maps, report)
		.await
		.map_err(|err| failed(err.to_string()))
}

/// A name no server has a map under.
const NO_SUCH_MAP: &str = "modlobby-address-check-no-such-map";

/// `Ok` when `url` answers like a map search; the reason, for a person, when not.
pub async fn check(client: &reqwest::Client, url: &str) -> Result<(), String> {
	if !url.starts_with("https://") {
		return Err(format!("{url} is not served over https"));
	}
	judge(client, url).await
}

/// The asking itself, apart from the https rule so a test's plain-http
/// server can be put to it.
async fn judge(client: &reqwest::Client, url: &str) -> Result<(), String> {
	// The name needs no escaping, which is why it is what it is.
	let asked = format!("{url}?category=map&springname={NO_SUCH_MAP}");
	let response = client
		.get(&asked)
		.send()
		.await
		.map_err(|err| format!("{url} cannot be reached: {err}"))?;
	let status = response.status();
	if status == reqwest::StatusCode::NOT_FOUND {
		return Ok(());
	}
	if !status.is_success() {
		return Err(format!(
			"{url} answers {status}, which a map search does not"
		));
	}
	// Found nothing, said as a list of nothing.
	let body = response.text().await.unwrap_or_default();
	match serde_json::from_str::<Vec<serde_json::Value>>(&body) {
		Ok(_) => Ok(()),
		Err(_) => Err(format!("{url} answers with a page, not a map search")),
	}
}

#[cfg(test)]
mod tests {
	use wiremock::matchers::{method, path, query_param};
	use wiremock::{Mock, MockServer, ResponseTemplate};

	use super::*;

	async fn answers(template: ResponseTemplate) -> Result<(), String> {
		let server = MockServer::start().await;
		Mock::given(method("GET"))
			.and(path("/find"))
			.and(query_param("category", "map"))
			.respond_with(template)
			.mount(&server)
			.await;
		judge(
			&crate::http::client("test"),
			&format!("{}/find", server.uri()),
		)
		.await
	}

	#[tokio::test]
	async fn plain_http_is_refused_unasked() {
		let refused = check(&crate::http::client("test"), "http://maps.example/find").await;
		assert!(refused.unwrap_err().contains("https"));
	}

	#[tokio::test]
	async fn not_found_and_an_empty_list_are_a_search_and_a_page_is_not() {
		assert_eq!(answers(ResponseTemplate::new(404)).await, Ok(()));
		assert_eq!(
			answers(ResponseTemplate::new(200).set_body_string("[]")).await,
			Ok(())
		);
		assert!(
			answers(ResponseTemplate::new(200).set_body_string("<html>"))
				.await
				.is_err()
		);
		assert!(answers(ResponseTemplate::new(500)).await.is_err());
	}

	/// An answer names more than the map, or names it with a path: only the
	/// map itself, as one plain archive over https, is taken.
	#[test]
	fn only_the_map_asked_for_is_taken_from_an_answer() {
		let entry = |category: &str, springname: &str, filename: &str, mirror: &str| {
			serde_json::json!({
				"category": category,
				"springname": springname,
				"filename": filename,
				"md5": "EF4DFBD52EEC00D1E3CAC411175A11E7",
				"size": 34_023_778,
				"mirrors": [mirror],
			})
		};
		let https = "https://files.example/comet.sd7";
		let name = "Comet Catcher Redux v3.1";
		let picked = pick(
			vec![
				// What pr-downloader would have unpacked by its paths.
				entry("engine_windows64", name, "engine.7z", https),
				entry("map", "Some Other Map", "other.sd7", https),
				entry("map", name, r"..\..\Startup\comet.sd7", https),
				entry("map", name, "comet.sd7", "http://files.example/comet.sd7"),
				entry("map", name, "comet.sd7", https),
			],
			name,
		)
		.expect("the one entry that is the map");
		assert_eq!(picked.name, "comet.sd7");
		assert_eq!(picked.url, https);
		assert_eq!(picked.md5(), Some("ef4dfbd52eec00d1e3cac411175a11e7"));

		assert!(
			pick(
				vec![entry("engine_windows64", name, "engine.7z", https)],
				name
			)
			.is_none()
		);
	}

	#[tokio::test]
	async fn a_404_or_a_list_without_the_map_is_not_found_and_a_page_is_a_failure() {
		let fetched = |template: ResponseTemplate| async move {
			let server = MockServer::start().await;
			Mock::given(method("GET"))
				.and(path("/find"))
				.and(query_param("springname", "Nowhere v1"))
				.respond_with(template)
				.mount(&server)
				.await;
			let maps = tempfile::tempdir().unwrap();
			fetch(
				&crate::http::client("test"),
				&format!("{}/find", server.uri()),
				"Nowhere v1",
				maps.path(),
				|_, _| {},
			)
			.await
		};
		let missed = |result: Result<PathBuf, Error>| matches!(result, Err(Error::NotFound { .. }));
		assert!(missed(fetched(ResponseTemplate::new(404)).await));
		assert!(missed(
			fetched(ResponseTemplate::new(200).set_body_string("[]")).await
		));
		let page = fetched(ResponseTemplate::new(200).set_body_string("<html>")).await;
		assert!(matches!(page, Err(Error::Failed(_))));
	}
}
