//! Coming back from an update's restart to where the player was.
//!
//! The install is run through [`Resume::across`], the one writer of the
//! record ([`settings::resume`]), so an ordinary quit leaves none. The start
//! after it takes the record as it opens. The page is handed the view it had
//! open along with itself (`Boot`), so no other is drawn first; the lobby is
//! rejoined here once the login lands ([`back`]), whatever page is up by then,
//! or once its host is heard again on the local network ([`guest_back`]).
//!
//! What keeps the player out ends in the app as any other start leaves it,
//! where the battle list offers a lobby that is still open, and in one notice
//! at most. The record is not taken at its word either: nothing is asked of
//! the server until it has shown the same lobby to the same account.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use lobby_runtime::Client;
use lobby_ui::{BattleView, ServerSnapshot, Snapshot};
use serde::Serialize;
use settings::ResumeMemory;
use settings::resume::{Generation, LanHost, Left, LeftLobby};
use tauri::{AppHandle, Manager, State};
use tokio::time::timeout;

use crate::state::App;

/// How long the login may take to land. Twenty seconds of the server's limit
/// and two tries of the runtime's own fit in it; somebody who logs in by hand
/// later than this is no longer coming back from a restart.
const LOGIN_WITHIN: Duration = Duration::from_secs(120);

/// How long the lobby's host may take to answer.
const JOIN_WITHIN: Duration = Duration::from_secs(20);

/// How long the install waits to hear where we are. The click is not held up
/// for a runtime that does not answer.
const ASK_WITHIN: Duration = Duration::from_secs(1);

/// What is resumed after an update's restart, and what the next one will be
/// told.
pub struct Resume {
	memory: ResumeMemory,
	/// Where the player was, when this start is such a restart's.
	left: Option<Left>,
	/// The view on screen; `None` until the page draws the app.
	view: Mutex<Option<String>>,
	/// The Wrapped generation that is under way or goes on by itself. The
	/// page says, once it has taken up the one this start was handed.
	generation: Mutex<Option<Generation>>,
	/// How the way back went, once it is over.
	went: tokio::sync::SetOnce<Option<String>>,
}

/// What the page opens on after an update's restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Resumed {
	/// The view by its address in the app. From a file: only an address the
	/// page knows is one to open.
	pub view: String,
	/// The lobby on its way back; `None` when there is none to wait for.
	pub lobby: Option<ResumedLobby>,
	pub generation: Option<Generation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResumedLobby {
	pub server: String,
	pub id: u32,
	pub title: String,
}

impl Resume {
	pub fn open(config_dir: &Path) -> Self {
		let memory = ResumeMemory::new(config_dir);
		let left = memory.take(SystemTime::now());
		let generation = left.as_ref().and_then(|left| left.generation.clone());
		Self {
			left,
			memory,
			generation: Mutex::new(generation),
			view: Mutex::default(),
			went: tokio::sync::SetOnce::new(),
		}
	}

	/// What the page opens on, when this start is an update's restart.
	pub fn resumed(&self) -> Option<Resumed> {
		let left = self.left.as_ref()?;
		let returns = |lobby: &&LeftLobby| !on_lan(lobby) || lan_host(left, lobby).is_some();
		let lobby = left.lobby.as_ref().filter(returns);
		Some(Resumed {
			view: left.view.clone(),
			lobby: lobby.map(|lobby| ResumedLobby {
				server: lobby.server.clone(),
				id: lobby.id,
				title: lobby.title.clone(),
			}),
			generation: left.generation.clone(),
		})
	}

	/// Runs `install`, which ends this process and starts the next, with the
	/// record there for that one. Back from it, there was no restart, and
	/// nothing is left to resume.
	pub async fn across<T>(&self, app: &App, install: impl FnOnce() -> T) -> T {
		if let Some(left) = self.leaving(app).await {
			self.memory.keep(&left);
		}
		let went = install();
		self.memory.forget();
		went
	}

	/// Where the player is now. Before the app is drawn that is where the
	/// restart before this one found them, no younger for it.
	async fn leaving(&self, app: &App) -> Option<Left> {
		let view = self.view.lock().expect("view").clone();
		let Some(view) = view else {
			return self.left.clone();
		};
		let lobby = timeout(ASK_WITHIN, lobby_now(app)).await.ok().flatten();
		// The list offers it where the way back ends, so it has to know it.
		if let Some(lobby) = lobby.as_ref().filter(|lobby| !on_lan(lobby)) {
			app.rejoin.remember(&lobby.server, lobby.id);
		}
		let mut left = Left::now(view, lobby, SystemTime::now());
		left.generation = self.generation.lock().expect("generation").clone();
		Some(left)
	}

	/// Takes the player back to the lobby they were in. What to tell them
	/// about it, if anything.
	async fn back(&self, app: &App) -> Option<String> {
		let left = self.left.as_ref()?;
		let lobby = left.lobby.as_ref()?;
		if on_lan(lobby) {
			return guest_back(app, left, lobby).await;
		}
		back(app, lobby, LOGIN_WITHIN).await
	}
}

fn on_lan(lobby: &LeftLobby) -> bool {
	lobby.server == lan::LAN_ID
}

/// The host to go back to on the local network, and how long it may take to
/// be heard: ours is gone with the restart, and one that was never heard could
/// be anybody at that address by now.
fn lan_host<'a>(left: &Left, lobby: &'a LeftLobby) -> Option<(&'a LanHost, Duration)> {
	let host = lobby.lan.as_ref().filter(|_| lobby.host != lobby.account)?;
	Some((host, left.left_on_lan(SystemTime::now())?))
}

async fn lobby_now(app: &App) -> Option<LeftLobby> {
	let mut lobby = lobby_in(&app.client.snapshot().await.ok()?)?;
	if on_lan(&lobby) {
		lobby.lan = crate::lan::host_joined(app).await;
	}
	Some(lobby)
}

/// The lobby we are in and what we are there, in the server's own words.
fn lobby_in(found: &Snapshot) -> Option<LeftLobby> {
	let (on, my) = found.room()?;
	let account = on.me.clone()?;
	let battle = on.battles.iter().find(|battle| battle.id == my.id)?;
	let me = on.users.iter().find(|user| user.name == account);
	let seat = me
		.and_then(|me| me.battle_status)
		.filter(|status| status.player)
		.map(|status| status.ally_team)
		.or_else(|| battle.queue.contains(&account).then_some(0));
	Some(LeftLobby {
		server: on.server.clone(),
		account,
		id: battle.id,
		host: battle.founder.clone(),
		title: battle.title.clone(),
		seat,
		game_running: on.game_running.is_some(),
		lan: None,
	})
}

/// Takes the player back to the lobby they were in. Begun once, by the start,
/// when the runtime has been told the settings: whether a lobby's files are
/// fetched is one of them.
pub async fn run(handle: &AppHandle) {
	let resume = handle.state::<Resume>();
	let went = resume.back(&handle.state::<App>()).await;
	let _ = resume.went.set(went);
}

/// Rejoins `lobby` once its server is logged in to. What kept us out, for a
/// notice; `None` when nothing did, and when nobody is waiting to hear it: no
/// login came, another account made it, or the player has gone elsewhere.
async fn back(app: &App, lobby: &LeftLobby, login_within: Duration) -> Option<String> {
	let landed = app.client.logged_in(lobby.server.clone());
	timeout(login_within, landed).await.ok()?.ok()?;
	rejoin(app, lobby).await
}

/// [`back`] to a lobby on the local network we were a guest in: once its host
/// is heard again, by the ordinary way in. Nothing says who is let in there
/// or what may run but what says it on any join; what is fetched waits for the
/// player ([`Client::by_app`]).
async fn guest_back(app: &App, left: &Left, lobby: &LeftLobby) -> Option<String> {
	let title = &lobby.title;
	let Some((host, within)) = lan_host(left, lobby) else {
		return Some(lan_notice(lobby));
	};
	let heard = timeout(within, crate::lan::hear_again(app, host, &lobby.host)).await;
	let found = app.client.snapshot().await.ok()?;
	if found.room().is_some() || app.lan.pointed_at().is_some() {
		return None;
	}
	if heard.is_err() {
		return Some(lan_notice(lobby));
	}
	let name = crate::lan::lan_name(app);
	if name != lobby.account {
		return None;
	}
	let notice = match timeout(JOIN_WITHIN, crate::lan::connect(app, host.addr, &name)).await {
		Ok(Ok(())) => rejoin(app, lobby).await,
		Ok(Err(err)) => Some(format!("Could not rejoin {title}: {}", err.message)),
		Err(_) => Some(format!("Could not rejoin {title}: no answer.")),
	};
	// Not in it, there is nothing to stay connected to that machine for.
	let found = app.client.snapshot().await.ok()?;
	if found.room().is_none_or(|(on, _)| on.server != lan::LAN_ID) {
		crate::lan::hang_up(app).await;
	}
	notice
}

/// Joins `lobby` on its server, which is logged in to; as [`back`] answers.
async fn rejoin(app: &App, lobby: &LeftLobby) -> Option<String> {
	let LeftLobby {
		server, id, title, ..
	} = lobby;
	let found = app.client.snapshot().await.ok()?;
	let on = found.servers.iter().find(|on| on.server == *server)?;
	if on.me.as_ref() != Some(&lobby.account) || found.room().is_some() {
		return None;
	}
	let battle = on.battles.iter().find(|battle| battle.id == *id);
	let Some(battle) = battle.filter(|battle| battle.founder == lobby.host) else {
		// The number may be another lobby's by now, which is not one to offer.
		if !on_lan(lobby) {
			app.rejoin.forget();
		}
		return Some(format!("{title} has closed."));
	};
	if battle.passworded {
		return Some(format!(
			"{title} has a password, which modlobby does not keep. Rejoin it from the battle list."
		));
	}
	// The host of a LAN lobby is known again by what anybody there can say,
	// and may send files: none before the player does something in the lobby.
	let client = if on_lan(lobby) {
		app.client.by_app()
	} else {
		app.client.clone()
	};
	let asked = client.join_battle(server.clone(), *id, None);
	match timeout(JOIN_WITHIN, asked).await {
		Ok(Ok(())) => sit(&client, lobby).await,
		Ok(Err(err)) => return Some(format!("Could not rejoin {title}: {err}")),
		Err(_) => return Some(format!("Could not rejoin {title}: no answer.")),
	}
	None
}

/// What is said of a LAN lobby there is no way back to: it lives in the app
/// that hosts it, and is found by listening for it.
fn lan_notice(lobby: &LeftLobby) -> String {
	let title = &lobby.title;
	if lobby.host == lobby.account {
		return format!("{title} was hosted here, and closed with the restart.");
	}
	format!("{title} is on the local network. Join it again from the battle list.")
}

/// Asks for a seat again where we had one or were in line for one, and for no
/// more: ready is the player's own to say. A lobby whose game began meanwhile
/// is watched, as by anybody who arrives late.
async fn sit(client: &Client, lobby: &LeftLobby) {
	let Some(ally_team) = lobby.seat else {
		return;
	};
	let Ok(found) = client.snapshot().await else {
		return;
	};
	let Some((on, _)) = found.room() else {
		return;
	};
	if on.game_running.is_some() && !lobby.game_running {
		return;
	}
	let battle = on.battles.iter().find(|battle| battle.id == lobby.id);
	let team = battle.map_or(0, |battle| free_team(on, battle));
	if let Err(err) = client.take_seat(team, ally_team, false).await {
		tracing::info!(%err, "the seat could not be asked for again");
	}
}

/// The lowest team number nobody in the lobby holds, as the page picks one.
fn free_team(on: &ServerSnapshot, battle: &BattleView) -> u8 {
	let people = on
		.users
		.iter()
		.filter(|user| battle.members.contains(&user.name))
		.filter_map(|user| user.battle_status)
		.filter(|status| status.player)
		.map(|status| status.team);
	let held: Vec<u8> = people
		.chain(battle.bots.iter().map(|bot| bot.status.team))
		.collect();
	(0..=u8::MAX)
		.find(|team| !held.contains(team))
		.unwrap_or_default()
}

/// The page says which view it is on, so an install finds it known: asked
/// then, a page busy with something else would hold up the click.
#[tauri::command]
pub fn note_view(resume: State<'_, Resume>, view: String) {
	*resume.view.lock().expect("view") = Some(view);
}

/// The page says which generation is under way or goes on by itself, if any.
#[tauri::command]
pub fn note_generation(resume: State<'_, Resume>, generation: Option<Generation>) {
	*resume.generation.lock().expect("generation") = generation;
}

/// What the page said last, for one that was loaded again since.
#[tauri::command]
pub fn noted_generation(resume: State<'_, Resume>) -> Option<Generation> {
	resume.generation.lock().expect("generation").clone()
}

/// How the way back to the lobby went, once it is over: what to tell the
/// player, if anything.
#[tauri::command]
pub async fn rejoined(resume: State<'_, Resume>) -> Result<Option<String>, ()> {
	Ok(resume.went.wait().await.clone())
}

#[cfg(test)]
mod tests {
	use lobby_ui::IntentView;
	use spring_protocol::{BattleStatus, MyBattleStatus, Sync};
	use tauri::async_runtime::block_on;

	use super::*;
	use crate::fake_lobby::{self, FakeLobby};

	const OPEN: &str = "ADDUSER me SE 1 lobby\nADDUSER Host DE 2 SPADS\n\
		BATTLEOPENED 5 0 0 Host 1.2.3.4 8452 16 0 0 h R\tv\tm\tGlitters\tg\n";
	const IN: &str = "JOINBATTLE 5 h\nJOINEDBATTLE 5 me\nREQUESTBATTLESTATUS\n";
	const IN_GAME: &str = "CLIENTSTATUS Host 65\n";

	/// The lobby [`OPEN`] shows, sat in on the second ally team.
	fn seated() -> LeftLobby {
		LeftLobby {
			server: fake_lobby::HOST.into(),
			account: "me".into(),
			id: 5,
			host: "Host".into(),
			title: "Glitters".into(),
			seat: Some(1),
			game_running: false,
			lan: None,
		}
	}

	async fn log_in(app: &App) {
		let me = "me".to_owned();
		crate::commands::log_in(app, fake_lobby::HOST, me, None, true, true)
			.await
			.map_err(|err| err.message)
			.unwrap();
	}

	/// How the way back went: what is said of it, the posture in the lobby it
	/// ended in, if in one, and what the server was asked.
	struct Went {
		notice: Option<String>,
		posture: Option<IntentView>,
		asked: Vec<String>,
	}

	impl Went {
		fn joins(&self) -> usize {
			let join = |line: &&String| line.starts_with("JOINBATTLE ");
			self.asked.iter().filter(join).count()
		}
	}

	/// The way back to `lobby` through a server that tells `flood` and
	/// answers a join with `join`, its login landing after it was begun.
	fn way_back(flood: &str, join: &str, lobby: &LeftLobby) -> Went {
		let dir = tempfile::tempdir().unwrap();
		let server = FakeLobby {
			flood: flood.into(),
			join: join.into(),
		};
		let (app, heard) = server.app(dir.path());
		block_on(async {
			let (notice, ()) = tokio::join!(back(&app, lobby, LOGIN_WITHIN), log_in(&app));
			let found = app.client.snapshot().await.unwrap();
			Went {
				notice,
				posture: found.room().map(|(_, my)| my.intent),
				asked: heard.lock().unwrap().clone(),
			}
		})
	}

	#[test]
	fn the_lobby_is_rejoined_as_the_login_lands_as_what_we_were_there() {
		let watching = LeftLobby {
			seat: None,
			..seated()
		};
		let mid_game = LeftLobby {
			game_running: true,
			..seated()
		};
		let started = format!("{OPEN}{IN_GAME}");
		for (lobby, flood, posture) in [
			(&seated(), OPEN, IntentView::Play),
			(&watching, OPEN, IntentView::Spectate),
			// The game that began without us is watched; the one we left is
			// where our seat for the next was.
			(&seated(), &started, IntentView::Spectate),
			(&mid_game, &started, IntentView::Play),
		] {
			let went = way_back(flood, IN, lobby);
			assert_eq!(went.notice, None, "{lobby:?}");
			assert_eq!(went.posture, Some(posture), "{lobby:?}");
		}
	}

	#[test]
	fn the_seat_asked_for_again_is_the_same_side_and_never_ready() {
		let dir = tempfile::tempdir().unwrap();
		let server = FakeLobby {
			flood: OPEN.into(),
			join: IN.into(),
		};
		let (app, heard) = server.app(dir.path());
		let sat = || {
			let heard = heard.lock().unwrap();
			let mut said = heard.iter().filter_map(|line| {
				let bits = line.strip_prefix("MYBATTLESTATUS ")?.split(' ').next()?;
				Some(BattleStatus::from_bits(bits.parse().ok()?))
			});
			said.find(|status| status.player)
		};
		let status = block_on(async {
			log_in(&app).await;
			assert_eq!(back(&app, &seated(), LOGIN_WITHIN).await, None);
			let content = app.client.snapshot().await.unwrap().content;
			assert!(!content.unwrap().held, "a server's lobby is as any other");
			timeout(Duration::from_secs(10), async {
				loop {
					if let Some(status) = sat() {
						return status;
					}
					tokio::time::sleep(Duration::from_millis(10)).await;
				}
			})
			.await
			.expect("a seat asked for")
		});
		assert_eq!((status.ally_team, status.ready), (1, false));
	}

	/// Each ends out of any lobby, with the one notice and nothing sent that
	/// could not have worked.
	#[test]
	fn what_keeps_us_out_is_said_once() {
		let lobby = seated();
		let elsewhere = OPEN.replace("Host", "Host2");
		let locked_up = OPEN.replace("16 0 0", "16 1 0");
		let refused = "JOINBATTLEFAILED Battle locked\n";
		for (flood, joins, notice) in [
			("", 0, "Glitters has closed."),
			(&*elsewhere, 0, "Glitters has closed."),
			(&*locked_up, 0, "Glitters has a password"),
			(OPEN, 1, "Could not rejoin Glitters: Battle locked"),
		] {
			let went = way_back(flood, refused, &lobby);
			let said = went.notice.as_deref().unwrap_or_default();
			assert!(said.starts_with(notice), "{notice}: {said}");
			assert_eq!(went.joins(), joins, "{notice}");
			assert_eq!(went.posture, None, "{notice}");
		}
	}

	/// The number the host's announcement carries.
	const HEARD_AS: u32 = 77;

	/// A LAN lobby of `founder`'s, on this machine's loopback alone.
	async fn hosted_by(founder: &str) -> lan::Host {
		hosted(founder, lan::Policy::Open).await
	}

	async fn hosted(founder: &str, policy: lan::Policy) -> lan::Host {
		let config = lan::Config {
			founder: founder.into(),
			title: "Glitters".into(),
			engine_version: "v".into(),
			game: "g".into(),
			map: "m".into(),
			max_players: 8,
			policy,
		};
		let nothing: lan::serve::MapFiles = std::sync::Arc::new(|_| None);
		lan::Host::start(config, LOCALHOST, 0, nothing)
			.await
			.unwrap()
	}

	const LOCALHOST: std::net::Ipv4Addr = std::net::Ipv4Addr::LOCALHOST;

	fn at(host: &lan::Host) -> std::net::SocketAddr {
		(LOCALHOST, host.port()).into()
	}

	/// The network with `host` announcing itself as `id`.
	async fn hears(app: &App, host: &lan::Host, id: u32) {
		let said = host.room().announce(id, host.port());
		app.lan.hears(vec![(said, LOCALHOST.into())]).await;
	}

	/// The app, with the local network on and nobody heard on it yet.
	fn on_the_lan(dir: &Path) -> App {
		let (app, _) = FakeLobby::default().app(dir);
		app.settings
			.update(|settings| settings.lan.enabled = true)
			.unwrap();
		block_on(app.lan.hears(Vec::new()));
		app
	}

	/// This start, `age` seconds after an update took us out of the lobby we
	/// were a guest of `ann`'s in, at `host`.
	fn guest(host: &lan::Host, age: u64) -> Resume {
		let lobby = LeftLobby {
			server: lan::LAN_ID.into(),
			host: "ann".into(),
			lan: Some(LanHost {
				id: HEARD_AS,
				addr: at(host),
			}),
			id: lan::BATTLE_ID,
			..seated()
		};
		resuming(lobby, age)
	}

	fn resuming(lobby: LeftLobby, age: u64) -> Resume {
		let dir = tempfile::tempdir().unwrap();
		let then = SystemTime::now() - Duration::from_secs(age);
		ResumeMemory::new(dir.path()).keep(&Left::now("/room".into(), Some(lobby), then));
		Resume::open(dir.path())
	}

	/// That we are out of it, and connected to nobody on the network.
	async fn left_alone(app: &App) -> bool {
		let found = app.client.snapshot().await.unwrap();
		let session = |on: &ServerSnapshot| on.server == lan::LAN_ID && on.phase.is_some();
		app.lan.pointed_at().is_none() && !found.servers.iter().any(session)
	}

	#[test]
	fn an_install_leaves_word_of_the_lan_host_we_are_a_guest_of() {
		let dir = tempfile::tempdir().unwrap();
		let app = on_the_lan(dir.path());
		block_on(async {
			let host = hosted_by("ann").await;
			hears(&app, &host, HEARD_AS).await;
			crate::lan::connect(&app, at(&host), "me")
				.await
				.map_err(|err| err.message)
				.unwrap();
			let lan = lan::LAN_ID.to_owned();
			let join = app.client.join_battle(lan, lan::BATTLE_ID, None);
			join.await.unwrap();

			let resume = Resume::open(dir.path());
			*resume.view.lock().unwrap() = Some("/room".into());
			let left = resume.across(&app, || Resume::open(dir.path()).left).await;
			let lobby = left.unwrap().lobby.unwrap();
			let addr = at(&host);
			assert_eq!(lobby.lan, Some(LanHost { id: HEARD_AS, addr }));
			assert_eq!(
				app.rejoin.remembered(),
				None,
				"the list offers no LAN lobby"
			);
		});
	}

	#[test]
	fn a_lan_guest_is_put_back_once_the_host_is_heard_again() {
		let dir = tempfile::tempdir().unwrap();
		let app = on_the_lan(dir.path());
		block_on(async {
			let host = hosted_by("ann").await;
			let resume = guest(&host, 5);
			assert!(resume.resumed().unwrap().lobby.is_some());
			let heard = async {
				tokio::time::sleep(Duration::from_millis(100)).await;
				assert!(left_alone(&app).await, "nobody is called on unheard");
				hears(&app, &host, HEARD_AS).await;
			};
			let (notice, ()) = tokio::join!(resume.back(&app), heard);

			assert_eq!(notice, None);
			let found = app.client.snapshot().await.unwrap();
			let (on, my) = found.room().expect("back in it");
			assert_eq!(on.server, lan::LAN_ID);
			assert_eq!(my.intent, IntentView::Play);
			assert!(
				found.content.unwrap().held,
				"its host sends no file unasked, the seat being the app's to ask"
			);
		});
	}

	#[test]
	fn a_minute_after_the_restart_a_lan_host_is_not_gone_back_to() {
		let dir = tempfile::tempdir().unwrap();
		let app = on_the_lan(dir.path());
		block_on(async {
			let host = hosted_by("ann").await;
			// Not heard in what is left of the minute.
			let late = before_long(guest(&host, 58).back(&app)).await;
			assert!(late.unwrap().contains("on the local network"));

			// Heard, and the minute over.
			hears(&app, &host, HEARD_AS).await;
			let over = guest(&host, 62);
			assert_eq!(over.resumed().unwrap().lobby, None);
			assert!(
				over.back(&app)
					.await
					.unwrap()
					.contains("on the local network")
			);
			assert!(left_alone(&app).await);
		});
	}

	async fn before_long<T>(back: impl Future<Output = T>) -> T {
		timeout(Duration::from_secs(20), back)
			.await
			.expect("the wait ends with the minute")
	}

	/// The same title is anybody's to use, and so is a number or a name heard
	/// on the network: only all of it, from the address we were at, is him.
	#[test]
	fn another_lan_host_with_the_same_lobby_title_is_not_joined() {
		let dir = tempfile::tempdir().unwrap();
		let app = on_the_lan(dir.path());
		block_on(async {
			let host = hosted_by("ann").await;
			let elsewhere = hosted_by("ann").await;
			let eve = hosted_by("eve").await;
			for (why, record, heard, id) in [
				("another opening", &host, &host, HEARD_AS + 1),
				("another address", &host, &elsewhere, HEARD_AS),
				("another player", &eve, &eve, HEARD_AS),
			] {
				hears(&app, heard, id).await;
				let back = guest(record, 58);
				let notice = before_long(back.back(&app)).await;
				assert!(notice.unwrap().contains("on the local network"), "{why}");
				assert!(left_alone(&app).await, "{why}");
			}
		});
	}

	#[test]
	fn a_lan_host_that_lets_us_in_no_more_is_hung_up_on() {
		let dir = tempfile::tempdir().unwrap();
		let app = on_the_lan(dir.path());
		block_on(async {
			let host = hosted("ann", lan::Policy::Password("new".into())).await;
			hears(&app, &host, HEARD_AS).await;
			let notice = guest(&host, 5).back(&app).await.unwrap();
			assert!(notice.contains("has a password"), "{notice}");
			assert!(left_alone(&app).await);
		});
	}

	#[test]
	fn a_lan_lobby_hosted_here_is_not_opened_again() {
		let dir = tempfile::tempdir().unwrap();
		let app = on_the_lan(dir.path());
		block_on(async {
			// Even with one like it at the same address.
			let host = hosted_by("me").await;
			hears(&app, &host, HEARD_AS).await;
			let ours = LeftLobby {
				host: "me".into(),
				..guest(&host, 5).left.unwrap().lobby.unwrap()
			};
			let resume = resuming(ours, 5);
			assert_eq!(resume.resumed().unwrap().lobby, None);
			let notice = resume.back(&app).await.unwrap();
			assert!(notice.contains("closed with the restart"), "{notice}");
			assert!(left_alone(&app).await);
		});
	}

	#[test]
	fn another_account_is_not_taken_anywhere() {
		let lobby = LeftLobby {
			account: "somebody".into(),
			..seated()
		};
		let went = way_back(OPEN, IN, &lobby);
		assert_eq!((went.notice.as_deref(), went.joins()), (None, 0));
	}

	#[test]
	fn a_player_who_went_elsewhere_meanwhile_stays_there() {
		let dir = tempfile::tempdir().unwrap();
		let server = FakeLobby {
			flood: OPEN.into(),
			join: IN.into(),
		};
		let (app, heard) = server.app(dir.path());
		let other = LeftLobby { id: 6, ..seated() };
		block_on(async {
			log_in(&app).await;
			let host = fake_lobby::HOST.to_owned();
			app.client.join_battle(host, 5, None).await.unwrap();
			assert_eq!(back(&app, &other, LOGIN_WITHIN).await, None);
		});
		let heard = heard.lock().unwrap();
		assert!(!heard.iter().any(|line| line.starts_with("JOINBATTLE 6")));
	}

	#[test]
	fn a_login_that_never_comes_is_given_up_on_quietly() {
		let dir = tempfile::tempdir().unwrap();
		let (app, heard) = FakeLobby::default().app(dir.path());
		let within = Duration::from_millis(50);
		assert_eq!(block_on(back(&app, &seated(), within)), None);
		assert!(heard.lock().unwrap().is_empty());
	}

	/// Whoever installs an update leaves the record for the start after it:
	/// the view, and the lobby with what the server says we are there.
	#[test]
	fn an_install_leaves_word_of_where_we_are_and_a_quit_does_not() {
		let on = MyBattleStatus::player(Sync::Synced, 3, 1).bits();
		for (told, seat) in [
			(String::new(), None),
			(format!("CLIENTBATTLESTATUS me {on} 0\n"), Some(1)),
			("s.battle.queue_status 5\tme\n".to_owned(), Some(0)),
		] {
			let dir = tempfile::tempdir().unwrap();
			let server = FakeLobby {
				flood: OPEN.into(),
				join: IN.replace("REQUEST", &format!("{told}REQUEST")),
			};
			let (app, _) = server.app(dir.path());
			let next = || Resume::open(dir.path()).left;
			let resume = Resume::open(dir.path());
			block_on(async {
				log_in(&app).await;
				let host = fake_lobby::HOST.to_owned();
				app.client.join_battle(host, 5, None).await.unwrap();
				while !settled(&app).await {
					tokio::time::sleep(Duration::from_millis(10)).await;
				}
			});
			*resume.view.lock().unwrap() = Some("/chat".into());
			assert_eq!(next(), None, "a quit is somebody leaving");

			let left = block_on(resume.across(&app, next)).expect("a record");
			assert_eq!(left.view, "/chat");
			assert_eq!(left.lobby, Some(LeftLobby { seat, ..seated() }));

			// An install that comes back restarted nothing.
			block_on(resume.across(&app, || ()));
			assert_eq!(next(), None);
		}
	}

	async fn settled(app: &App) -> bool {
		let found = app.client.snapshot().await.unwrap();
		found.room().is_some_and(|(_, my)| my.settled)
	}

	fn generation() -> Option<Generation> {
		Some(Generation {
			account: 7,
			battles: vec![],
		})
	}

	#[test]
	fn an_install_leaves_word_of_the_generation_there_is_by_then() {
		let dir = tempfile::tempdir().unwrap();
		let (app, _) = FakeLobby::default().app(dir.path());
		let next = || Resume::open(dir.path());
		let resume = next();
		*resume.view.lock().unwrap() = Some("/news".into());
		*resume.generation.lock().unwrap() = generation();

		let resumed = block_on(resume.across(&app, next));
		assert_eq!(resumed.resumed().unwrap().generation, generation());
		// The page has not come to it before the next restart does.
		*resumed.view.lock().unwrap() = Some("/news".into());
		let resumed = block_on(resumed.across(&app, next));
		assert_eq!(resumed.resumed().unwrap().generation, generation());
		// It has ended since.
		*resumed.view.lock().unwrap() = Some("/news".into());
		*resumed.generation.lock().unwrap() = None;
		let resumed = block_on(resumed.across(&app, next));
		assert_eq!(resumed.resumed().unwrap().generation, None);
	}

	/// A start may install a second update ahead of the app. The start after
	/// that one takes over what this one was handed, and its age.
	#[test]
	fn a_start_that_restarts_hands_on_what_it_was_handed() {
		let dir = tempfile::tempdir().unwrap();
		let (app, _) = FakeLobby::default().app(dir.path());
		let earlier = SystemTime::now() - Duration::from_secs(300);
		let mut left = Left::now("/room".into(), Some(seated()), earlier);
		left.generation = generation();
		ResumeMemory::new(dir.path()).keep(&left);

		let resume = Resume::open(dir.path());
		assert_eq!(resume.resumed().unwrap().view, "/room");
		let handed_on = block_on(resume.across(&app, || Resume::open(dir.path()).left));
		assert_eq!(handed_on, Some(left));
	}
}
