//! Somebody else's rapid server, read before anything is fetched from it.
//!
//! A rapid server is two kinds of gzipped text: a master index naming its
//! repos (`name,url,,`), and in each repo a `versions.gz` naming what it
//! publishes (`tag,md5,depends,name`). BAR has one; a server of mods has its
//! own, which usually lists BAR's repos beside its own so that a mod's BAR
//! dependency resolves. Nothing here is particular to any one server: the
//! format is the protocol, and reading it is how a server we have no source
//! for is understood.
//!
//! # What is checked, and why before
//!
//! Every server's games land in one data directory. That is what lets a mod
//! reuse the BAR files already on disk, and it is safe for files — a package
//! is named by its hash, so two can never overwrite each other — but not for
//! *names*: the engine finds a game by the name inside it. A rapid server
//! that published its own "Beyond All Reason test-31251" would put a second
//! game by that name on disk, and which one then runs on BAR's own server is
//! anybody's guess. So before a game is fetched from a rapid server that is
//! not BAR's, everything that server publishes itself is compared with what
//! BAR publishes, and a BAR name under a different hash refuses the server.
//!
//! # Who fetches
//!
//! Its games are fetched here ([`Vetter::fetch`]), from the same reading of
//! its indexes that was checked, never by pr-downloader: that downloads the
//! indexes again for itself, which a server could answer otherwise, and makes
//! paths of what they say as it is written. Only BAR's own rapid is left to
//! pr-downloader.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use flate2::read::GzDecoder;

/// The most one index may be on the wire, and unpacked. BAR's largest is
/// 0.6 MB packed and a few MB unpacked; past this it is not an index.
const MOST_PACKED: usize = 32 << 20;
const MOST_UNPACKED: u64 = 256 << 20;

/// A repo a master index lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
	pub name: String,
	pub url: String,
}

/// A version a repo publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
	/// What fetches it: `repo:git:<commit>`, or a tag that moves such as
	/// `repo:test`.
	pub tag: String,
	pub md5: String,
	pub name: String,
	/// What it is loaded on top of, by name or `rapid://` tag.
	pub depends: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("{url}: {reason}")]
	Fetch { url: String, reason: String },
	#[error("{0} is not a rapid index")]
	NotAnIndex(String),
	/// Plain `http` would let anyone between here and there put their own
	/// game code in the answer.
	#[error("{0} is not served over https")]
	Insecure(String),
	#[error(
		"this server's rapid publishes {0} under BAR's name with other contents; nothing is fetched from it"
	)]
	Shadows(String),
	/// A repo's address and a package's md5 become paths on disk, and a
	/// `..` or a `\\host\share` there is somewhere else.
	#[error("{0} names a place for a file that is not one rapid uses; nothing is fetched from it")]
	Unsafe(String),
	#[error("{0}")]
	Io(String),
}

/// What a master index turned out to list, for whoever typed its address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RapidSummary {
	/// Repos the server hosts itself.
	pub own: u32,
	/// Repos of BAR's it lists beside them.
	pub bars: u32,
}

/// A game a server's own rapid publishes, and the tag that fetches it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Published {
	pub tag: String,
	pub name: String,
}

/// What a room could switch to among `published`, newest first: each name
/// once, by its `git:` tag where it has one, since that tag never moves. A
/// name published under more than one hash is left out, because which of
/// them a player fetches and which the host loads would be a guess. A lobby
/// menu is left out too: no room can play one.
pub fn switchable(published: &[(Repo, Vec<Version>)]) -> Vec<Published> {
	// ponytail: a menu is known here only by its repo's name; its modtype is
	// inside the archive. Read that if a menu ever goes by another name.
	let versions: Vec<&Version> = published
		.iter()
		.filter(|(repo, _)| !repo.name.ends_with("chobby"))
		.flat_map(|(_, all)| all)
		.collect();
	let mut names: Vec<String> = versions
		.iter()
		.filter(|version| {
			versions
				.iter()
				.all(|other| other.name != version.name || other.md5 == version.md5)
		})
		.map(|version| version.name.clone())
		.collect();
	names.sort();
	names.dedup();
	crate::newest_first(&mut names);
	names
		.into_iter()
		.filter_map(|name| {
			let tagged = versions.iter().filter(|version| version.name == name);
			let pinned = tagged.clone().find(|version| version.tag.contains(":git:"));
			let tag = pinned.or(tagged.clone().next())?.tag.clone();
			Some(Published { tag, name })
		})
		.collect()
}

/// `name,url,,` a line; a line with fewer fields is not one of these.
pub fn parse_repos(unpacked: &str) -> Option<Vec<Repo>> {
	let repos: Option<Vec<Repo>> = unpacked
		.lines()
		.filter(|line| !line.trim().is_empty())
		.map(|line| {
			let mut fields = line.split(',');
			let (name, url) = (fields.next()?.trim(), fields.next()?.trim());
			(!name.is_empty() && url.contains("://")).then(|| Repo {
				name: name.to_owned(),
				url: url.trim_end_matches('/').to_owned(),
			})
		})
		.collect();
	repos.filter(|repos| !repos.is_empty())
}

/// `tag,md5,depends,name` a line. A line that is not one is skipped rather
/// than refused: pr-downloader reads the same file and is the judge of it.
pub fn parse_versions(unpacked: &str) -> Vec<Version> {
	unpacked
		.lines()
		.filter_map(|line| {
			let mut fields = line.splitn(4, ',');
			let (tag, md5, depends, name) = (
				fields.next()?,
				fields.next()?,
				fields.next()?,
				fields.next()?,
			);
			Some(Version {
				tag: tag.trim().to_owned(),
				md5: md5.trim().to_owned(),
				name: name.trim().to_owned(),
				depends: depends
					.split('|')
					.map(str::trim)
					.filter(|depend| !depend.is_empty())
					.map(str::to_owned)
					.collect(),
			})
		})
		.filter(|version| !version.name.is_empty())
		.collect()
}

/// Whether every line of a `versions.gz` names its package by an md5, which
/// the package is kept under (`packages/<md5>.sdp`).
fn hashed(unpacked: &str) -> bool {
	unpacked
		.lines()
		.filter(|line| !line.trim().is_empty())
		.all(|line| line.split(',').nth(1).is_some_and(crate::is_md5))
}

/// Whether a repo's address climbs nowhere: its index is kept under a path
/// made of it.
fn stays_put(url: &str) -> bool {
	!url.split(['/', '\\']).any(|segment| segment == "..")
}

/// BAR's names and the hashes it publishes each under.
type Names = HashMap<String, Vec<String>>;

/// One of a server's own repos, as read: its index, and what that publishes.
struct Theirs {
	repo: Repo,
	index: String,
	versions: Vec<Version>,
}

/// The versions `wants` name in `theirs`, with what those depend on, each
/// package once; and the names none of their repos publish, `rapid://` taken
/// off, as pr-downloader takes a tag.
///
/// A name matches a version's tag or its name, as pr-downloader matches them.
fn plan<'a>(
	theirs: &'a [Theirs],
	wants: &[String],
) -> (Vec<(&'a Theirs, &'a Version)>, Vec<String>) {
	let mut found: Vec<(&Theirs, &Version)> = Vec::new();
	let mut left: Vec<String> = Vec::new();
	let mut pending: Vec<String> = wants.iter().rev().cloned().collect();
	while let Some(want) = pending.pop() {
		let want = want.strip_prefix("rapid://").unwrap_or(&want).to_owned();
		let hit = theirs.iter().find_map(|one| {
			one.versions
				.iter()
				.find(|version| version.tag == want || version.name == want)
				.map(|version| (one, version))
		});
		match hit {
			Some((_, version)) if found.iter().any(|(_, held)| held.md5 == version.md5) => {}
			Some((one, version)) => {
				pending.extend(version.depends.iter().rev().cloned());
				found.push((one, version));
			}
			None if !left.contains(&want) => left.push(want),
			None => {}
		}
	}
	(found, left)
}

/// What fetches each name `versions` publishes: its `git:` tag where it has
/// one, since that never moves, else whichever tag it goes by.
fn tags_of(versions: &[Version]) -> recoil::Tags {
	let mut tags = recoil::Tags::new();
	for version in versions {
		let tag = tags
			.entry(version.name.clone())
			.or_insert_with(|| version.tag.clone());
		if version.tag.contains(":git:") {
			*tag = version.tag.clone();
		}
	}
	tags
}

/// The first of `theirs` that carries one of BAR's names with contents BAR
/// never published under it -- other than a copy already looked at, which
/// the runtime never fetches from anyone but BAR ([`recoil::STALE_COPIES`]).
pub fn shadowed<'a>(bars: &Names, theirs: &'a [Version]) -> Option<&'a str> {
	theirs
		.iter()
		.filter(|version| {
			!recoil::STALE_COPIES.contains(&(version.name.as_str(), version.md5.as_str()))
		})
		.find(|version| {
			bars.get(&version.name)
				.is_some_and(|published| !published.contains(&version.md5))
		})
		.map(|version| version.name.as_str())
}

/// Reads rapid servers. Holds BAR's names once read, since they are the
/// large part and the same for every server checked against them.
pub struct Vetter {
	client: reqwest::Client,
	/// BAR's master index: whose names are protected, and whose repos are
	/// taken as read when another server lists them.
	bars_master: String,
	/// Whether everything must be https. Always, outside a test: the fake
	/// servers tests run against speak plain http.
	https_only: bool,
	bars: Mutex<Option<(Vec<Repo>, std::sync::Arc<Names>)>>,
}

impl Vetter {
	/// `bars_master` is BAR's master index, as its launcher config names it.
	pub fn new(client: reqwest::Client, bars_master: impl Into<String>) -> Self {
		Self {
			client,
			bars_master: bars_master.into(),
			https_only: true,
			bars: Mutex::new(None),
		}
	}

	/// Against a stand-in for BAR's master index, on a test's plain-http server.
	#[cfg(test)]
	fn against(client: reqwest::Client, bars_master: &str) -> Self {
		Self {
			https_only: false,
			..Self::new(client, bars_master)
		}
	}

	fn insecure(&self, url: &str) -> bool {
		self.https_only && !url.starts_with("https://")
	}

	/// Whether games may be fetched through `master`, and by what tag each
	/// game it publishes goes. BAR's own needs no looking at; anyone else's
	/// is read, and refused if it is not a rapid index over https, publishes
	/// one of BAR's names as its own, or names a file by a path.
	pub async fn vet(&self, master: &str) -> Result<recoil::Tags, Error> {
		let mut tags = recoil::Tags::new();
		if master == self.bars_master {
			return Ok(tags);
		}
		for one in self.theirs(master).await? {
			tags.extend(tags_of(&one.versions));
		}
		Ok(tags)
	}

	/// Fetches `wants` -- names or tags, `rapid://` or not -- from `master`'s
	/// own repos into `write`, with what they depend on, from the one reading
	/// of their indexes that [`Self::vet`] would judge: no later answer of
	/// theirs is acted on, and nothing they wrote reaches pr-downloader. Each
	/// index a package came from is kept under `rapid/`, so its tags resolve.
	///
	/// What their repos do not publish comes back by name, for BAR's rapid: a
	/// mod's BAR dependency, which their master lists from BAR's own repos.
	pub async fn fetch(
		&self,
		master: &str,
		wants: &[String],
		write: &Path,
		mut report: impl FnMut(u64, u64) + Send,
	) -> Result<Vec<String>, Error> {
		let theirs = self.theirs(master).await?;
		let (packages, left) = plan(&theirs, wants);
		for (one, version) in &packages {
			crate::rapid_fetch::package(
				&self.client,
				&one.repo.url,
				&version.md5,
				write,
				&mut report,
			)
			.await?;
		}
		for one in theirs
			.iter()
			.filter(|one| packages.iter().any(|(from, _)| from.repo == one.repo))
		{
			crate::rapid_fetch::keep_index(write, &one.repo.url, &one.index)?;
		}
		Ok(left)
	}

	/// `master`'s own repos as read once, refused as [`Self::vet`] says.
	/// Theirs first: an address refused outright costs BAR's servers nothing.
	async fn theirs(&self, master: &str) -> Result<Vec<Theirs>, Error> {
		let listed = self.repos(master).await?;
		if let Some(away) = listed.iter().find(|repo| !stays_put(&repo.url)) {
			return Err(Error::Unsafe(away.url.clone()));
		}
		let (bars_repos, bars_names) = self.bars().await?;
		let mut theirs = Vec::new();
		for repo in self.own_repos(listed, &bars_repos)? {
			let url = format!("{}/versions.gz", repo.url);
			let index = self.unpacked(&url).await?;
			if !hashed(&index) {
				return Err(Error::Unsafe(url));
			}
			let versions = parse_versions(&index);
			if let Some(name) = shadowed(&bars_names, &versions) {
				return Err(Error::Shadows(name.to_owned()));
			}
			theirs.push(Theirs {
				repo,
				index,
				versions,
			});
		}
		Ok(theirs)
	}

	/// Everything `master`'s own repos publish, repo by repo: what a server
	/// of mods has to offer, read the way any rapid client would.
	pub async fn published(&self, master: &str) -> Result<Vec<(Repo, Vec<Version>)>, Error> {
		let listed = self.repos(master).await?;
		let (bars_repos, _) = self.bars().await?;
		let mut published = Vec::new();
		for repo in self.own_repos(listed, &bars_repos)? {
			let url = format!("{}/versions.gz", repo.url);
			let versions = parse_versions(&self.unpacked(&url).await?);
			published.push((repo, versions));
		}
		Ok(published)
	}

	/// Every game name BAR's rapid publishes, newest nowhere in particular:
	/// the caller orders them. What a room with no host to keep it current
	/// checks itself against.
	pub async fn bar_names(&self) -> Result<Vec<String>, Error> {
		Ok(self.bars().await?.1.keys().cloned().collect())
	}

	/// Whether BAR's rapid publishes `name` as the package `md5`: the one
	/// test of "this is BAR" a room, a skirmish or a replay is held to.
	pub async fn is_bars(&self, name: &str, md5: &str) -> Result<bool, Error> {
		let (_, names) = self.bars().await?;
		Ok(names
			.get(name)
			.is_some_and(|published| published.iter().any(|held| held == md5)))
	}

	/// The host BAR's master index is served from, under which pr-downloader
	/// keeps BAR's own indexes on disk.
	pub fn bars_host(&self) -> Option<String> {
		reqwest::Url::parse(&self.bars_master)
			.ok()?
			.host_str()
			.map(str::to_owned)
	}

	/// What `master` lists, for the person setting a server up.
	pub async fn summary(&self, master: &str) -> Result<RapidSummary, Error> {
		let listed = self.repos(master).await?;
		let (bars_repos, _) = self.bars().await?;
		let bars = listed
			.iter()
			.filter(|repo| bars_repos.iter().any(|bar| bar.url == repo.url))
			.count();
		Ok(RapidSummary {
			own: (listed.len() - bars) as u32,
			bars: bars as u32,
		})
	}

	/// Those of `listed` that are not BAR's own, each over https.
	fn own_repos(&self, listed: Vec<Repo>, bars: &[Repo]) -> Result<Vec<Repo>, Error> {
		let own: Vec<Repo> = listed
			.into_iter()
			.filter(|repo| !bars.iter().any(|bar| bar.url == repo.url))
			.collect();
		match own.iter().find(|repo| self.insecure(&repo.url)) {
			Some(plain) => Err(Error::Insecure(plain.url.clone())),
			None => Ok(own),
		}
	}

	async fn repos(&self, master: &str) -> Result<Vec<Repo>, Error> {
		if self.insecure(master) {
			return Err(Error::Insecure(master.to_owned()));
		}
		parse_repos(&self.unpacked(master).await?).ok_or_else(|| Error::NotAnIndex(master.into()))
	}

	/// BAR's repos and every name in them, read once a run.
	///
	/// ponytail: held for the life of the process, so a BAR version published
	/// after the first check is not protected until the next start; re-read
	/// on an age if a rapid server is ever caught racing BAR's releases.
	async fn bars(&self) -> Result<(Vec<Repo>, std::sync::Arc<Names>), Error> {
		if let Some(held) = self.bars.lock().expect("bar's names").clone() {
			return Ok(held);
		}
		let repos = self.repos(&self.bars_master).await?;
		let mut names = Names::new();
		for repo in &repos {
			let url = format!("{}/versions.gz", repo.url);
			for version in parse_versions(&self.unpacked(&url).await?) {
				names.entry(version.name).or_default().push(version.md5);
			}
		}
		let held = (repos, std::sync::Arc::new(names));
		*self.bars.lock().expect("bar's names") = Some(held.clone());
		Ok(held)
	}

	/// One gzipped index as text, bounded both packed and unpacked.
	async fn unpacked(&self, url: &str) -> Result<String, Error> {
		let fetch = |reason: String| Error::Fetch {
			url: url.to_owned(),
			reason,
		};
		let mut response = self
			.client
			.get(url)
			.send()
			.await
			.and_then(reqwest::Response::error_for_status)
			.map_err(|err| fetch(err.to_string()))?;
		let mut packed = Vec::new();
		while let Some(chunk) = response
			.chunk()
			.await
			.map_err(|err| fetch(err.to_string()))?
		{
			packed.extend_from_slice(&chunk);
			if packed.len() > MOST_PACKED {
				return Err(fetch("too large to be an index".into()));
			}
		}
		let mut text = String::new();
		GzDecoder::new(packed.as_slice())
			.take(MOST_UNPACKED)
			.read_to_string(&mut text)
			.map_err(|_| Error::NotAnIndex(url.to_owned()))?;
		Ok(text)
	}
}

#[cfg(test)]
mod tests {
	use std::io::Write;

	use wiremock::matchers::{method, path};
	use wiremock::{Mock, MockServer, ResponseTemplate};

	use super::*;

	fn gz(text: &str) -> Vec<u8> {
		let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
		packer.write_all(text.as_bytes()).unwrap();
		packer.finish().unwrap()
	}

	#[test]
	fn a_master_index_is_names_and_addresses() {
		let repos = parse_repos(
            "randomguy-hosting,https://rapid.example/randomguy-hosting,,\nbyar,https://repos-cdn.beyondallreason.dev/byar/,,\n",
        )
        .unwrap();
		assert_eq!(repos[0].name, "randomguy-hosting");
		assert_eq!(repos[1].url, "https://repos-cdn.beyondallreason.dev/byar");
		assert_eq!(parse_repos("<html>not found</html>"), None);
		assert_eq!(parse_repos(""), None);
	}

	#[test]
	fn a_version_is_a_name_and_the_hash_it_is_published_under() {
		let versions = parse_versions(
			"mod:test,392134f8,Beyond All Reason test-31251-0ceadc7,RandomGuy Hosting v1\nbroken line\nmod:x,aa,,\n",
		);
		assert_eq!(
			versions,
			[Version {
				tag: "mod:test".into(),
				md5: "392134f8".into(),
				name: "RandomGuy Hosting v1".into(),
				depends: vec!["Beyond All Reason test-31251-0ceadc7".into()],
			}]
		);
	}

	#[test]
	fn a_room_is_offered_each_name_once_by_its_pinned_tag_newest_first() {
		let repo = Repo {
			name: "hosting".into(),
			url: "https://rapid.example/hosting".into(),
		};
		let versions = parse_versions(concat!(
			"hosting:git:aaa,11,rapid://byar:test,Hosting test-9-aaa\n",
			"hosting:git:bbb,22,rapid://byar:test,Hosting test-10-bbb\n",
			"hosting:test,22,rapid://byar:test,Hosting test-10-bbb\n",
			"hosting:git:ccc,33,,Hosting v1\n",
			"hosting:git:ddd,44,,Hosting v1\n",
			"hosting:stable,55,,Hosting stable\n",
		));
		let menu = Repo {
			name: "modded-chobby".into(),
			url: "https://rapid.example/modded-chobby".into(),
		};
		let menus =
			parse_versions("modded-chobby:git:eee,66,rapid://byar-chobby:test,Chobby test-4-eee\n");
		let offered = switchable(&[(repo, versions), (menu, menus)]);
		let pairs: Vec<(&str, &str)> = offered
			.iter()
			.map(|game| (game.tag.as_str(), game.name.as_str()))
			.collect();
		assert_eq!(
			pairs,
			[
				("hosting:git:bbb", "Hosting test-10-bbb"),
				("hosting:git:aaa", "Hosting test-9-aaa"),
				("hosting:stable", "Hosting stable"),
			],
			"v1 is two different games under one name"
		);
	}

	#[test]
	fn bars_name_under_another_hash_is_a_shadow_and_under_its_own_is_not() {
		let bars = Names::from([(
			"Beyond All Reason test-1".to_owned(),
			vec!["aaaa".to_owned()],
		)]);
		let version = |name: &str, md5: &str| Version {
			tag: String::new(),
			name: name.into(),
			md5: md5.into(),
			depends: Vec::new(),
		};
		assert_eq!(
			shadowed(&bars, &[version("Somebody's Mod v1", "bbbb")]),
			None
		);
		assert_eq!(
			shadowed(&bars, &[version("Beyond All Reason test-1", "aaaa")]),
			None,
			"a mirror of what BAR published is BAR's game"
		);
		assert_eq!(
			shadowed(&bars, &[version("Beyond All Reason test-1", "bbbb")]),
			Some("Beyond All Reason test-1")
		);
	}

	/// BAR's rapid and somebody else's on one fake host, and a vetter that
	/// takes that host's plain http.
	async fn served(theirs: &str) -> (MockServer, Vetter) {
		let server = MockServer::start().await;
		let at = server.uri();
		let files = [
			("/bar/repos.gz", format!("byar,{at}/bar/byar,,\n")),
			(
				"/bar/byar/versions.gz",
				"byar:test,aaaa,,Beyond All Reason test-1\n".into(),
			),
			(
				"/theirs/repos.gz",
				format!("mods,{at}/theirs/mods,,\nbyar,{at}/bar/byar,,\n"),
			),
			("/theirs/mods/versions.gz", theirs.to_owned()),
		];
		for (at, text) in files {
			Mock::given(method("GET"))
				.and(path(at))
				.respond_with(ResponseTemplate::new(200).set_body_bytes(gz(&text)))
				.mount(&server)
				.await;
		}
		let vetter = Vetter::against(crate::http::client("test"), &format!("{at}/bar/repos.gz"));
		(server, vetter)
	}

	#[tokio::test]
	async fn is_bars_holds_a_game_to_the_package_bar_published() {
		let (_server, vetter) = served("").await;
		assert!(
			vetter
				.is_bars("Beyond All Reason test-1", "aaaa")
				.await
				.unwrap()
		);
		assert!(
			!vetter
				.is_bars("Beyond All Reason test-1", "bbbb")
				.await
				.unwrap()
		);
		assert!(!vetter.is_bars("Somebody's Mod v1", "aaaa").await.unwrap());
	}

	#[test]
	fn bars_host_is_the_host_of_bars_master() {
		let vetter = Vetter::new(crate::http::client("test"), recoil::RAPID_REPO_MASTER);
		assert_eq!(
			vetter.bars_host().as_deref(),
			Some("repos-cdn.beyondallreason.dev")
		);
	}

	#[tokio::test]
	async fn plain_http_is_refused_before_anything_is_asked() {
		let (server, _) =
			served("mods:test,bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb,,Somebody's Mod v1\n").await;
		let vetter = Vetter::new(crate::http::client("test"), recoil::RAPID_REPO_MASTER);
		let refused = vetter
			.vet(&format!("{}/theirs/repos.gz", server.uri()))
			.await;
		assert!(matches!(refused, Err(Error::Insecure(_))), "{refused:?}");
		assert!(server.received_requests().await.unwrap().is_empty());
	}

	#[tokio::test]
	async fn a_server_of_its_own_mods_beside_bars_games_passes() {
		let (server, vetter) = served(
			"mods:test,bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb,Beyond All Reason test-1,Somebody's Mod v1\n",
		)
		.await;
		let master = format!("{}/theirs/repos.gz", server.uri());
		let tags = vetter.vet(&master).await.unwrap();
		assert_eq!(tags["Somebody's Mod v1"], "mods:test");
		assert_eq!(
			vetter.summary(&master).await.unwrap(),
			RapidSummary { own: 1, bars: 1 }
		);

		// BAR's names are read once, however many servers are checked.
		vetter.vet(&master).await.unwrap();
		let asked = server.received_requests().await.unwrap();
		let bars_index = asked
			.iter()
			.filter(|request| request.url.path() == "/bar/byar/versions.gz")
			.count();
		assert_eq!(bars_index, 1);
	}

	#[test]
	fn a_name_goes_by_its_git_tag_where_it_has_one() {
		let versions = parse_versions(concat!(
			"mcl:test,b30b,,MechCommander: Legacy test-3916-d2ca10c\n",
			"mcl:git:d2ca10c88c3c,b30b,,MechCommander: Legacy test-3916-d2ca10c\n",
			"mcl:stable,c4a3,,MechCommander: Legacy v1\n",
		));
		let tags = tags_of(&versions);
		assert_eq!(
			tags["MechCommander: Legacy test-3916-d2ca10c"],
			"mcl:git:d2ca10c88c3c"
		);
		assert_eq!(tags["MechCommander: Legacy v1"], "mcl:stable");
	}

	#[test]
	fn a_stale_copy_already_looked_at_is_not_held_against_its_server() {
		let (name, md5) = recoil::STALE_COPIES[0];
		let bars: Names = [(
			name.to_owned(),
			vec!["f7abf7328ee9025a7ba3e63d6f0f3b4e".to_owned()],
		)]
		.into();
		let stale = Version {
			tag: String::new(),
			md5: md5.to_owned(),
			name: name.to_owned(),
			depends: Vec::new(),
		};
		assert_eq!(shadowed(&bars, std::slice::from_ref(&stale)), None);
		let other = Version {
			md5: "0000".into(),
			..stale
		};
		assert_eq!(shadowed(&bars, &[other]), Some(name));
	}

	#[tokio::test]
	async fn a_server_publishing_bars_name_as_its_own_is_refused() {
		let (server, vetter) =
			served("mods:test,bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb,,Beyond All Reason test-1\n").await;
		let refused = vetter
			.vet(&format!("{}/theirs/repos.gz", server.uri()))
			.await;
		assert!(
			matches!(&refused, Err(Error::Shadows(name)) if name == "Beyond All Reason test-1"),
			"{refused:?}"
		);
	}

	/// A package's `.sdp`: per file its name, the md5 of its contents, a crc
	/// nobody reads here, and its size.
	fn sdp(files: &[(&str, &[u8])]) -> Vec<u8> {
		use md5::Digest as _;
		let mut records = Vec::new();
		for (name, contents) in files {
			records.push(name.len() as u8);
			records.extend_from_slice(name.as_bytes());
			records.extend_from_slice(&md5::Md5::digest(contents));
			records.extend_from_slice(&[0; 4]);
			records.extend_from_slice(&(contents.len() as u32).to_be_bytes());
		}
		let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
		packer.write_all(&records).unwrap();
		packer.finish().unwrap()
	}

	/// Their mod, on top of BAR's game: the mod's files from their pool, and
	/// BAR's game handed back for BAR's rapid, since only BAR's repo has it.
	#[tokio::test]
	async fn their_game_is_fetched_from_their_vetted_index_and_bars_is_left_to_bars() {
		use md5::Digest as _;
		let package = "cccccccccccccccccccccccccccccccc";
		let (server, vetter) = served(&format!(
			"mods:test,{package},Beyond All Reason test-1,Somebody's Mod v1\n"
		))
		.await;
		let modinfo: &[u8] = b"return { name = 'Somebody''s Mod' }";
		let script: &[u8] = b"-- gadget";
		let mount = |at: String, body: Vec<u8>| {
			Mock::given(method("GET"))
				.and(path(at))
				.respond_with(ResponseTemplate::new(200).set_body_bytes(body))
		};
		mount(
			format!("/theirs/mods/packages/{package}.sdp"),
			// The same contents twice is one pool file.
			sdp(&[
				("modinfo.lua", modinfo),
				("copy.lua", modinfo),
				("x.lua", script),
			]),
		)
		.mount(&server)
		.await;
		let mut pooled = Vec::new();
		for contents in [modinfo, script] {
			let md5 = crate::fetch::hex(&md5::Md5::digest(contents));
			mount(
				format!("/theirs/mods/pool/{}/{}.gz", &md5[..2], &md5[2..]),
				gz(std::str::from_utf8(contents).unwrap()),
			)
			.expect(1)
			.mount(&server)
			.await;
			pooled.push(md5);
		}
		let write = tempfile::tempdir().unwrap();
		let master = format!("{}/theirs/repos.gz", server.uri());

		let left = vetter
			.fetch(
				&master,
				&["Somebody's Mod v1".into()],
				write.path(),
				|_, _| {},
			)
			.await
			.unwrap();
		assert_eq!(left, ["Beyond All Reason test-1"]);
		for md5 in &pooled {
			assert!(crate::archive::pooled(write.path(), md5).is_file(), "{md5}");
		}
		let packages = write.path().join("packages");
		assert!(packages.join(format!("{package}.sdp")).is_file());
		// The index the package was vetted on, which names it.
		let repo = format!("{}/theirs/mods", server.uri());
		let index = crate::rapid_fetch::index_dir(write.path(), &repo).unwrap();
		let mut kept = String::new();
		GzDecoder::new(std::fs::File::open(index.join("versions.gz")).unwrap())
			.read_to_string(&mut kept)
			.unwrap();
		assert!(kept.contains(package));
	}

	/// A pool file that is not what its package says is not kept, and
	/// neither is the package: the engine never finds one with a hole in it.
	#[tokio::test]
	async fn a_pool_file_that_is_not_its_md5_fails_the_package() {
		let package = "dddddddddddddddddddddddddddddddd";
		let (server, vetter) = served(&format!("mods:test,{package},,Somebody's Mod v1\n")).await;
		Mock::given(method("GET"))
			.and(path(format!("/theirs/mods/packages/{package}.sdp")))
			.respond_with(
				ResponseTemplate::new(200).set_body_bytes(sdp(&[("modinfo.lua", b"real")])),
			)
			.mount(&server)
			.await;
		Mock::given(method("GET"))
			.respond_with(ResponseTemplate::new(200).set_body_bytes(gz("something else")))
			.mount(&server)
			.await;
		let write = tempfile::tempdir().unwrap();
		let fetched = vetter
			.fetch(
				&format!("{}/theirs/repos.gz", server.uri()),
				&["Somebody's Mod v1".into()],
				write.path(),
				|_, _| {},
			)
			.await;
		assert!(matches!(fetched, Err(Error::Fetch { .. })), "{fetched:?}");
		assert!(
			!write
				.path()
				.join("packages")
				.join(format!("{package}.sdp"))
				.exists()
		);
		assert!(!write.path().join("pool").exists());
	}

	/// An md5 and a repo's address become paths on disk: a path in either is
	/// refused before anything is fetched.
	#[tokio::test]
	async fn a_server_naming_files_by_paths_is_refused() {
		let (server, vetter) = served(r"mods:test,\\evil.example\share\x,,Somebody's Mod v1").await;
		let master = format!("{}/theirs/repos.gz", server.uri());
		let refused = vetter.vet(&master).await;
		assert!(matches!(refused, Err(Error::Unsafe(_))), "{refused:?}");

		Mock::given(method("GET"))
			.and(path("/climbing/repos.gz"))
			.respond_with(ResponseTemplate::new(200).set_body_bytes(gz(&format!(
				"mods,{}/theirs/../../../../Startup,,\n",
				server.uri()
			))))
			.mount(&server)
			.await;
		let refused = vetter
			.vet(&format!("{}/climbing/repos.gz", server.uri()))
			.await;
		assert!(matches!(refused, Err(Error::Unsafe(_))), "{refused:?}");
	}

	#[tokio::test]
	async fn an_address_that_is_not_a_rapid_index_says_so() {
		let (server, vetter) = served("").await;
		Mock::given(method("GET"))
			.and(path("/page"))
			.respond_with(ResponseTemplate::new(200).set_body_string("<html>hello</html>"))
			.mount(&server)
			.await;
		let page = vetter.vet(&format!("{}/page", server.uri())).await;
		assert!(matches!(page, Err(Error::NotAnIndex(_))), "{page:?}");
		let missing = vetter
			.vet(&format!("{}/nothing/repos.gz", server.uri()))
			.await;
		assert!(matches!(missing, Err(Error::Fetch { .. })), "{missing:?}");
	}

	#[tokio::test]
	async fn bars_own_master_needs_no_looking_at() {
		let (server, vetter) = served("").await;
		vetter
			.vet(&format!("{}/bar/repos.gz", server.uri()))
			.await
			.unwrap();
		assert!(server.received_requests().await.unwrap().is_empty());
	}
}
