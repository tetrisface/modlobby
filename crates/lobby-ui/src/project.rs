//! Turns one reduced server event (plus the effects it produced) into deltas.
//! Derived from the event and the state *after* reduction, so the core keeps
//! no dirty tracking. Nothing but phase changes is emitted before the lobby is
//! ready: the runtime sends a [`Snapshot`](crate::Snapshot) then.

use lobby_core::{Effect, LobbyState};
use spring_protocol::ServerEvent;

use crate::mention;
use crate::model::{
	AlertKind, BATTLE_ROOM, BotView, ChannelSummaryView, ChannelView, ChatKind, ChatLine, Delta,
	FriendsView, GameRunningView, LayoutView, MyBattleView, NoticeLevel, OptionChangeView, Phase,
	SERVER_ROOM, StartRectView, UserView, VoteView, private_room,
};

#[derive(Debug, Default)]
pub struct Projector {
	seq: u64,
	/// Whether a vote was already open, so only its opening raises an alert.
	vote_open: bool,
}

impl Projector {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn project(
		&mut self,
		event: &ServerEvent,
		effects: &[Effect],
		state: &LobbyState,
	) -> Vec<Delta> {
		let mut out = Vec::new();
		self.project_event(event, state, &mut out);
		self.project_effects(effects, state, &mut out);
		out
	}

	pub fn project_effects(
		&mut self,
		effects: &[Effect],
		state: &LobbyState,
		out: &mut Vec<Delta>,
	) {
		for effect in effects {
			self.project_effect(effect, state, out);
		}
	}

	fn project_event(&mut self, event: &ServerEvent, state: &LobbyState, out: &mut Vec<Delta>) {
		use ServerEvent as E;
		match event {
			E::Welcome { .. } => out.push(Delta::Phase(Some(Phase::AwaitingLogin))),
			E::Accepted { .. } => out.push(Delta::Phase(Some(Phase::Loading))),
			_ => {}
		}
		if state.phase != Some(lobby_core::Phase::Ready) {
			return;
		}
		match event {
			E::AddUser { name, .. } => {
				if let Some(user) = state.users.get(name) {
					let battle_id = state.user_battle.get(name).copied();
					out.push(Delta::UserAdded(UserView::new(user, battle_id)));
				}
				// Only after the lobby is ready, which is why this is safe:
				// logging in brings seventeen hundred of these at once, and
				// nothing is projected until that flood is over.
				if state.friends.contains(name) {
					out.push(Delta::Alert {
						kind: AlertKind::FriendOnline,
						text: format!("{name} is online"),
					});
				}
			}
			E::RemoveUser { name } => out.push(Delta::UserRemoved { name: name.clone() }),
			E::ClientStatus { name, status } => out.push(Delta::UserStatus {
				name: name.clone(),
				status: (*status).into(),
			}),
			E::BattleOpened(opened) => {
				if let Some(battle) = state.battles.get(&opened.id) {
					out.push(Delta::BattleOpened(battle.into()));
				}
			}
			E::BattleClosed { id } => out.push(Delta::BattleClosed { id: *id }),
			E::UpdateBattleInfo {
				id,
				spectator_count,
				locked,
				map_hash,
				map_name,
			} => out.push(Delta::BattleInfo {
				id: *id,
				spectator_count: *spectator_count,
				locked: *locked,
				map_hash: map_hash.clone(),
				map_name: map_name.clone(),
			}),
			E::BattleTitle { id, title } => out.push(Delta::BattleTitle {
				id: *id,
				title: title.clone(),
			}),
			E::BattleTeams { layouts } => {
				out.extend(layouts.iter().map(|(id, l)| Delta::BattleLayout {
					id: *id,
					layout: LayoutView {
						teams: l.teams,
						team_size: l.team_size,
					},
				}))
			}
			E::BattleQueue { id, names } => out.push(Delta::BattleQueue {
				id: *id,
				names: names.clone(),
			}),
			E::JoinedBattle { id, name, .. } => out.push(Delta::Member {
				id: *id,
				name: name.clone(),
				joined: true,
			}),
			E::LeftBattle { id, name } => out.push(Delta::Member {
				id: *id,
				name: name.clone(),
				joined: false,
			}),
			E::ClientBattleStatus {
				name,
				status,
				team_colour,
			} => out.push(Delta::MemberStatus {
				name: name.clone(),
				status: (*status).into(),
				team_colour: *team_colour,
			}),
			E::AddBot { id, name, .. } | E::UpdateBot { id, name, .. } => {
				out.push(bot_delta(state, *id, name))
			}
			E::RemoveBot { id, name } => out.push(Delta::Bot {
				id: *id,
				name: name.clone(),
				bot: None,
			}),
			E::AddStartRect {
				ally_team,
				left,
				top,
				right,
				bottom,
			} => out.push(Delta::StartRect {
				ally_team: *ally_team,
				rect: Some(StartRectView {
					ally_team: *ally_team,
					left: *left,
					top: *top,
					right: *right,
					bottom: *bottom,
				}),
			}),
			E::RemoveStartRect { ally_team } => out.push(Delta::StartRect {
				ally_team: *ally_team,
				rect: None,
			}),
			E::SetScriptTags { tags } => out.push(Delta::ScriptTags {
				set: tags.clone(),
				removed: Vec::new(),
			}),
			E::RemoveScriptTags { keys } => out.push(Delta::ScriptTags {
				set: Vec::new(),
				removed: keys.clone(),
			}),
			_ => {}
		}
	}

	fn project_effect(&mut self, effect: &Effect, state: &LobbyState, out: &mut Vec<Delta>) {
		match effect {
            Effect::Joined { id } => {
                // Leaving forgets what only a member is told, its AIs among
                // them, and tells the view nothing. Said before the view looks
                // at the room: it would take the last visit's AIs for these,
                // and ask about a room that has none here yet. Likewise the
                // seats, or the room opens on the last room's.
                if let Some(battle) = state.battles.get(id) {
                    out.push(Delta::BattleOpened(battle.into()));
                }
                out.push(Delta::StatusesForgotten);
                out.push(Delta::MyBattle(
                    state.my_battle.as_ref().map(MyBattleView::from),
                ));
                // A room's game is its host's to announce, right after this if
                // it is under way. Switching rooms leaves the old one without
                // projecting it, and its game would stay on screen here.
                out.push(Delta::GameRunning(None));
            }
            Effect::LeftBattle { .. } => {
                out.push(Delta::MyBattle(None));
                out.push(Delta::GameRunning(None));
            }
            Effect::GameStopped => out.push(Delta::GameRunning(None)),
            Effect::GameInProgress { id, elapsed_secs } => out.push(Delta::GameStartedAgo {
                id: *id,
                seconds: *elapsed_secs,
            }),
            Effect::GameRunning {
                id,
                ip,
                port,
                just_started,
                ..
            } => {
                out.push(Delta::GameRunning(Some(GameRunningView {
                    id: *id,
                    ip: ip.clone(),
                    port: *port,
                    added: *just_started,
                    playing_with: None,
                    vacated: vec![],
                })))
            }
            Effect::BattleChat {
                from,
                text,
                announcement,
            } => {
                let kind = match () {
                    () if lobby_core::spads::is_machine(text) => ChatKind::Machine,
                    () if *announcement && lobby_core::spads::is_greeting(text) => {
                        ChatKind::Machine
                    }
                    () if *announcement => ChatKind::Announcement,
                    () => ChatKind::Chat,
                };
                let line = self.line(state, BATTLE_ROOM, from, text, kind);
                alert_if_named(&line, out);
                out.push(Delta::Chat(line));
            }
            Effect::PrivateChat { with, from, text } => {
                let machine = lobby_core::spads::is_machine(text);
                // Our own message echoed back is not something to be told
                // about, and neither is a host answering a question we asked
                // it: the reply to `!#JSONRPC status game` is a wall of JSON,
                // and alerting on it puts that wall on screen.
                if !machine && Some(from) != state.me.as_ref() {
                    out.push(Delta::Alert {
                        kind: AlertKind::PrivateMessage,
                        text: format!("{from}: {text}"),
                    });
                }
                let kind = if machine {
                    ChatKind::Machine
                } else {
                    ChatKind::Private
                };
                out.push(Delta::Chat(self.line(
                    state,
                    &private_room(with),
                    from,
                    text,
                    kind,
                )));
            }
            Effect::WelcomeLine { from, text } => out.push(Delta::Chat(self.line(
                state,
                &private_room(from),
                from,
                text,
                ChatKind::Motd,
            ))),
            Effect::ChannelChat {
                room,
                from,
                text,
                emote,
            } => {
                let kind = if *emote {
                    ChatKind::Emote
                } else {
                    ChatKind::Chat
                };
                let line = self.line(state, room, from, text, kind);
                alert_if_named(&line, out);
                out.push(Delta::Chat(line));
            }
            Effect::ChannelJoined { room } | Effect::ChannelChanged { room } => {
                out.push(channel_delta(state, room));
            }
            Effect::ChannelLeft { room } => out.push(Delta::Channel {
                name: room.clone(),
                channel: None,
            }),
            Effect::ChannelJoinFailed { room, reason } => out.push(notice(
                NoticeLevel::Warning,
                format!("cannot join {room}: {reason}"),
            )),
            Effect::FriendsChanged => out.push(Delta::Friends(FriendsView::from(state))),
            Effect::PartyChanged => {
                out.extend(state.parties.as_ref().map(|parties| Delta::Parties(parties.into())));
            }
            // The server's own words. A warning: the refusal is its call.
            Effect::PartyRefused { reason } => out.push(notice(
                NoticeLevel::Warning,
                format!("party: {}", if reason.is_empty() { "refused" } else { reason }),
            )),
            Effect::BotChanged { id, name } => out.push(bot_delta(state, *id, name)),
            Effect::BossChanged | Effect::RoomChanged => {
                out.push(Delta::MyBattle(
                    state.my_battle.as_ref().map(MyBattleView::from),
                ));
            }
            Effect::ServerSaid { text } => out.push(Delta::Chat(self.line(
                state,
                SERVER_ROOM,
                "server",
                text,
                ChatKind::System,
            ))),
            Effect::Motd { text } => out.push(Delta::Chat(self.line(
                state,
                SERVER_ROOM,
                "server",
                text,
                ChatKind::Motd,
            ))),
            Effect::Rung { by } => out.push(Delta::Alert {
                kind: AlertKind::Ring,
                text: format!("{by} is asking for you"),
            }),
            Effect::ChannelsListed => out.push(Delta::Directory(
                state
                    .directory
                    .iter()
                    .map(|entry| ChannelSummaryView {
                        name: entry.name.clone(),
                        members: entry.members,
                    })
                    .collect(),
            )),
            Effect::VoteChanged => {
                let vote = state.my_battle.as_ref().and_then(|my| my.vote.as_ref());
                // Only a vote opening is worth interrupting for; its tally
                // changing every few seconds is not.
                if let Some(vote) = vote
                    && !self.vote_open
                {
                    out.push(Delta::Alert {
                        kind: AlertKind::Vote,
                        text: format!("a vote opened: {}", vote.command),
                    });
                }
                self.vote_open = vote.is_some();
                out.push(Delta::Vote(vote.map(VoteView::from)));
            }
            Effect::ModOptionsChanged { keys } => {
                let Some(my) = state.my_battle.as_ref() else {
                    return;
                };
                for key in keys {
                    let change = my
                        .history
                        .iter()
                        .rev()
                        .find(|change| &change.key == key)
                        .map(OptionChangeView::from);
                    out.push(Delta::ModOption {
                        key: key.clone(),
                        value: my.modoption(key).to_owned(),
                        change,
                    });
                }
            }
            // The runtime acts on these; the notices are the runtime's own.
            Effect::PrivateHostOffered { .. }
            | Effect::PrivateHostReady { .. }
            | Effect::Hosting { .. }
            // The runtime holds the running game this belongs to.
            | Effect::PlayingWith { .. }
            | Effect::Vacated { .. }
            // The runtime reports the paste as it goes; nothing to say here.
            | Effect::PasteQueued { .. } => {}
            Effect::Notice(text) => out.push(notice(NoticeLevel::Info, text.clone())),
            Effect::JoinFailed { reason } => out.push(notice(
                NoticeLevel::Warning,
                format!("join failed: {reason}"),
            )),
            // Warnings, all of these: `Error` is kept for the app's own
            // failing, and makes the next look for a fix come sooner. The
            // account, the server and the network are not ours to fix.
            Effect::LoginDenied { reason } => out.push(notice(
                NoticeLevel::Warning,
                format!("login denied: {reason}"),
            )),
            Effect::AgreementRequired { .. } => out.push(notice(
                NoticeLevel::Warning,
                "the account must accept the user agreement first".into(),
            )),
            // Registration is reported to whoever asked for it, through the
            // command's own reply; a notice as well would say it twice.
            Effect::Registered | Effect::RegistrationDenied { .. } => {}
            Effect::Redirect { host, port } => out.push(notice(
                NoticeLevel::Warning,
                format!(
                    "server redirects to {host}:{}",
                    port.map_or("?".into(), |p| p.to_string())
                ),
            )),
            Effect::Disconnected { reason, .. } => out.push(notice(
                NoticeLevel::Warning,
                format!("disconnected: {reason}"),
            )),
            Effect::Send(_) | Effect::LoggedIn { .. } | Effect::Ready => {}
        }
	}

	/// A line this machine wrote rather than heard: what a skirmish room's
	/// console answered, and what changing one of its settings did.
	///
	/// It shares the sequence the heard lines use, so a log with both in it is
	/// in the order things happened.
	pub fn said(&mut self, room: &str, from: &str, text: &str) -> ChatLine {
		self.seq += 1;
		ChatLine {
			seq: self.seq,
			room: room.to_owned(),
			from: from.to_owned(),
			text: text.to_owned(),
			kind: ChatKind::System,
			mention: false,
			at: std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map(|since| since.as_secs())
				.unwrap_or_default(),
		}
	}

	fn line(
		&mut self,
		state: &LobbyState,
		room: &str,
		from: &str,
		text: &str,
		kind: ChatKind,
	) -> ChatLine {
		self.seq += 1;
		// Our own words are not somebody calling us, and a private message is
		// already addressed to us by being one. Nor is a machine line, which
		// can carry your name without addressing you — SPADS lists the room's
		// bosses inside its `BattleStateChanged` JSON — nor the host reporting
		// something we did ("Battle setting changed by <us>"), which names us
		// as the actor, not the audience. A line the host relays from the game
		// is its player's, so ours typed in-game are ours too.
		let (speaker, said) = lobby_core::spads::relayed(text).unwrap_or((from, text));
		let talking_to_us = Some(speaker) != state.me.as_deref()
			&& !matches!(kind, ChatKind::Private | ChatKind::Machine)
			&& state.me.as_deref().is_some_and(|me| {
				mention::mentions(said, me)
					&& !(matches!(kind, ChatKind::Announcement)
						&& lobby_core::spads::acted_by(text, me))
			});
		ChatLine {
			seq: self.seq,
			room: room.to_owned(),
			from: from.to_owned(),
			text: text.to_owned(),
			kind,
			mention: talking_to_us,
			at: std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map(|since| since.as_secs())
				.unwrap_or_default(),
		}
	}
}

/// Raises an alert for a line that named us.
///
/// A private message already alerts on its own; this is for the channel and
/// battle-room lines, where a name goes past in traffic nobody reads in full.
fn alert_if_named(line: &ChatLine, out: &mut Vec<Delta>) {
	if line.mention {
		out.push(Delta::Alert {
			kind: AlertKind::Mention,
			text: format!("{}: {}", line.from, line.text),
		});
	}
}

/// An AI as it now stands, or its removal if the room no longer has it.
fn bot_delta(state: &LobbyState, id: u32, name: &str) -> Delta {
	Delta::Bot {
		id,
		name: name.to_owned(),
		bot: state
			.battles
			.get(&id)
			.and_then(|battle| battle.bots.get(name))
			.map(BotView::from),
	}
}

/// A channel as it now stands, or its removal if we are no longer in it.
fn channel_delta(state: &LobbyState, room: &str) -> Delta {
	Delta::Channel {
		name: room.to_owned(),
		channel: state.channels.get(room).map(|channel| ChannelView {
			name: channel.name.clone(),
			members: channel.members.iter().cloned().collect(),
			topic_author: channel.topic_author.clone(),
		}),
	}
}

fn notice(level: NoticeLevel, text: String) -> Delta {
	Delta::Notice { level, text }
}

#[cfg(test)]
mod tests {
	use lobby_core::Session;
	use spring_protocol::{LoginRequest, RawMessage};

	use super::*;
	use crate::model::{PartiesView, PartyView, UiMessage};

	fn session() -> Session {
		Session::new(
			LoginRequest::new("me", "pw", "test", "h h"),
			vec![],
			"MH".into(),
		)
	}

	/// Reduces `line` and projects it, like the runtime does.
	fn step(s: &mut Session, p: &mut Projector, line: &str) -> Vec<Delta> {
		let event: ServerEvent = RawMessage::parse(line).into();
		let effects = s.handle(event.clone());
		p.project(&event, &effects, &s.state)
	}

	/// Logged in and past the flood, which is when anything is projected.
	fn live() -> (Session, Projector) {
		let mut s = session();
		let mut p = Projector::new();
		for line in ["TASSERVER 0.38 * 8201 0", "ACCEPTED me", "LOGININFOEND"] {
			step(&mut s, &mut p, line);
		}
		(s, p)
	}

	/// [`live`], on teiserver: the one server with parties.
	fn live_on_teiserver() -> (Session, Projector) {
		let mut s = session();
		let mut p = Projector::new();
		let greeting = format!(
			"TASSERVER {} * 8201 0",
			spring_protocol::login::TEISERVER_VERSION
		);
		for line in [greeting.as_str(), "ACCEPTED me", "LOGININFOEND"] {
			step(&mut s, &mut p, line);
		}
		(s, p)
	}

	#[test]
	fn an_invitation_is_shown_once_it_names_who_asked() {
		let (mut s, mut p) = live_on_teiserver();
		// The invitation names nobody but us; who asked is on the next line
		// (`spring_party_in.ex`, `handle_event(:party_invite)`).
		assert_eq!(
			step(&mut s, &mut p, "s.party.invited_to_party 01JG3ZK8Q0 me"),
			vec![Delta::Parties(PartiesView::default())]
		);
		assert_eq!(
			step(&mut s, &mut p, "s.party.joined_party 01JG3ZK8Q0 alice"),
			vec![Delta::Parties(PartiesView {
				mine: None,
				invites: vec![PartyView {
					id: "01JG3ZK8Q0".into(),
					members: vec!["alice".into()],
					invited: vec!["me".into()],
				}],
			})]
		);
		// Accepted: the same party is ours, and no longer an invitation.
		let deltas = step(&mut s, &mut p, "s.party.joined_party 01JG3ZK8Q0 me");
		let [Delta::Parties(parties)] = &deltas[..] else {
			panic!("expected the parties, got {deltas:?}")
		};
		assert!(parties.invites.is_empty());
		assert_eq!(
			parties.mine.as_ref().map(|mine| mine.members.clone()),
			Some(vec!["alice".to_owned(), "me".to_owned()])
		);
	}

	#[test]
	fn only_a_server_with_parties_shows_any() {
		use crate::model::ServerSnapshot;
		let (plain, _) = live();
		assert_eq!(
			ServerSnapshot::from_state("a", &plain.state, None).parties,
			None
		);
		let (teiserver, _) = live_on_teiserver();
		assert_eq!(
			ServerSnapshot::from_state("b", &teiserver.state, None).parties,
			Some(PartiesView::default())
		);
	}

	#[test]
	fn a_snapshot_says_whether_our_room_tells_its_ais() {
		let (mut s, mut p) = live();
		for line in [
			"ADDUSER host EU 1 SPADS",
			"BATTLEOPENED 5 0 0 host 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg",
			"JOINBATTLE 5 hash",
		] {
			step(&mut s, &mut p, line);
		}
		let mut hosted_by = |status: &str| {
			step(&mut s, &mut p, status);
			crate::ServerSnapshot::from_state("a", &s.state, None).tells_ais
		};
		assert!(hosted_by("CLIENTSTATUS host 64"), "an autohost");
		assert!(!hosted_by("CLIENTSTATUS host 0"), "a person");
	}

	#[test]
	fn a_refused_party_action_is_a_warning_not_our_fault() {
		let (mut s, mut p) = live_on_teiserver();
		assert_eq!(
			step(
				&mut s,
				&mut p,
				"NO cmd=c.party.invite_to_party\tmsg=user not connected"
			),
			vec![Delta::Notice {
				level: NoticeLevel::Warning,
				text: "party: user not connected".into()
			}]
		);
	}

	#[test]
	fn a_hosts_json_answer_is_not_something_to_alert_about() {
		let (mut s, mut p) = live();
		// The reply to `!#JSONRPC status game`, which is what asking a host how
		// long its game has been running gets back: a wall of JSON carrying
		// every client in the room. Alerting on it puts that wall on screen.
		// A long one comes in pieces (`spads.pl:3462`), each as unreadable.
		for answer in [
			r#"SAIDPRIVATE Host[EU2][007] !#JSONRPC {"result":{"game":{"clients":[{"Name":"someone"}]}},"id":1}"#,
			r#"SAIDPRIVATE Host[EU2][007] !#JSONRPC(1/2) {"result":{"game":{"clients":[{"Name":"someone"},"#,
		] {
			let deltas = step(&mut s, &mut p, answer);
			assert!(
				!deltas
					.iter()
					.any(|delta| matches!(delta, Delta::Alert { .. })),
				"{deltas:?}"
			);
			let [Delta::Chat(line)] = &deltas[..] else {
				panic!("expected one chat line, got {deltas:?}")
			};
			assert_eq!(line.kind, ChatKind::Machine, "and it is filterable");
		}
	}

	#[test]
	fn our_mutator_handshake_echoed_back_is_filterable() {
		let (mut s, mut p) = live();
		// The runtime says it to a mutator host; nobody typed it, but the
		// server echoes our own private messages back like any other.
		let echo = format!("SAYPRIVATE host {}", lobby_core::MUTATORS_SUPPORTED);
		let deltas = step(&mut s, &mut p, &echo);
		let [Delta::Chat(line)] = &deltas[..] else {
			panic!("expected one chat line, got {deltas:?}")
		};
		assert_eq!(line.kind, ChatKind::Machine);
	}

	#[test]
	fn an_actual_private_message_still_alerts() {
		let (mut s, mut p) = live();
		let deltas = step(&mut s, &mut p, "SAIDPRIVATE friend are you playing?");
		assert!(deltas.iter().any(|delta| matches!(
			delta,
			Delta::Alert {
				kind: AlertKind::PrivateMessage,
				..
			}
		)));
	}

	#[test]
	fn the_hosts_greeting_is_chatter_and_names_nobody() {
		let (mut s, mut p) = live();
		let deltas = step(
			&mut s,
			&mut p,
			"SAIDBATTLEEX host * Hi me! Current battle type is coop.",
		);
		let [Delta::Chat(line)] = &deltas[..] else {
			panic!("expected one chat line, got {deltas:?}")
		};
		assert_eq!(
			line.kind,
			ChatKind::Machine,
			"filtered with the bot chatter"
		);
		assert!(!line.mention, "a greeting is not somebody calling us");
	}

	#[test]
	fn a_rooms_welcome_is_kept_in_the_conversation_and_raises_nothing() {
		let (mut s, mut p) = live();
		for line in [
			"ADDUSER Coordinator ?? 0 Teiserver",
			"CLIENTSTATUS Coordinator 96",
			"ADDUSER host EU 0 SPADS",
			"BATTLEOPENED 3 0 0 host 1.2.3.4 8452 16 0 0 -1 R\tv\tm\tt\tg",
			"JOINBATTLE 3 hash",
		] {
			step(&mut s, &mut p, line);
		}
		let hashes = "#".repeat(40);
		let deltas: Vec<Delta> = [
			format!("SAIDPRIVATE Coordinator {hashes}"),
			"SAIDPRIVATE Coordinator Links are on the About page.".into(),
			format!("SAIDPRIVATE Coordinator {hashes}"),
		]
		.iter()
		.flat_map(|line| step(&mut s, &mut p, line))
		.collect();

		assert!(
			!deltas
				.iter()
				.any(|delta| matches!(delta, Delta::Alert { .. })),
			"{deltas:?}"
		);
		let lines: Vec<&ChatLine> = deltas
			.iter()
			.filter_map(|delta| match delta {
				Delta::Chat(line) => Some(line),
				_ => None,
			})
			.collect();
		assert_eq!(lines.len(), 3, "every line stays in the history");
		assert!(
			lines
				.iter()
				.all(|line| line.kind == ChatKind::Motd && line.room == private_room("Coordinator"))
		);
		let Some(Delta::MyBattle(Some(my))) = deltas.last() else {
			panic!("the room is told last, got {deltas:?}")
		};
		assert_eq!(my.welcome, ["Links are on the About page."]);
	}

	#[test]
	fn the_host_reporting_your_own_change_is_not_a_mention() {
		let (mut s, mut p) = live();
		let deltas = step(
			&mut s,
			&mut p,
			"SAIDBATTLEEX host * Battle setting changed by me (startmetal=1000)",
		);
		let [Delta::Chat(line)] = &deltas[..] else {
			panic!("expected one chat line, got {deltas:?}")
		};
		assert_eq!(line.kind, ChatKind::Announcement);
		assert!(!line.mention, "our own doing, reported back");
		// Being addressed by the host still is one, alert and all.
		let deltas = step(
			&mut s,
			&mut p,
			"SAIDBATTLEEX host * me, you must specify a user",
		);
		assert!(deltas.iter().any(|delta| matches!(
			delta,
			Delta::Alert {
				kind: AlertKind::Mention,
				..
			}
		)));
		assert!(
			deltas
				.iter()
				.any(|delta| matches!(delta, Delta::Chat(line) if line.mention))
		);
	}

	#[test]
	fn your_in_game_chat_relayed_by_the_host_is_not_a_mention() {
		let (mut s, mut p) = live();
		let deltas = step(&mut s, &mut p, "SAIDBATTLE host <me> keep the map lines");
		let [Delta::Chat(line)] = &deltas[..] else {
			panic!("expected one chat line, got {deltas:?}")
		};
		assert!(!line.mention, "our own words, relayed");
		// Somebody else naming us in-game still is one.
		let deltas = step(&mut s, &mut p, "SAIDBATTLE host <other> me, help");
		assert!(
			deltas
				.iter()
				.any(|delta| matches!(delta, Delta::Chat(line) if line.mention))
		);
	}

	#[test]
	fn a_machine_line_naming_you_is_not_a_mention() {
		let (mut s, mut p) = live();
		// SPADS lists the room's bosses inside its own JSON, so a machine line
		// carries your name without addressing you.
		let deltas = step(
			&mut s,
			&mut p,
			r#"SAIDBATTLEEX host * BarManager|{"BattleStateChanged": {"boss": "me,someone"}}"#,
		);
		assert!(
			!deltas
				.iter()
				.any(|delta| matches!(delta, Delta::Alert { .. })),
			"{deltas:?}"
		);
		for delta in &deltas {
			if let Delta::Chat(line) = delta {
				assert!(!line.mention, "a boss list is not somebody calling you");
			}
		}
	}

	#[test]
	fn silent_during_the_flood_then_live() {
		let mut s = session();
		let mut p = Projector::new();
		assert_eq!(
			step(&mut s, &mut p, "TASSERVER 0.38 * 8201 0"),
			[Delta::Phase(Some(Phase::AwaitingLogin))]
		);
		assert_eq!(
			step(&mut s, &mut p, "ACCEPTED me"),
			[Delta::Phase(Some(Phase::Loading))]
		);
		assert!(step(&mut s, &mut p, "ADDUSER alice SE 1 LuaLobby Chobby").is_empty());
		assert!(
			step(
				&mut s,
				&mut p,
				"BATTLEOPENED 5 0 0 host 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg"
			)
			.is_empty()
		);
		assert!(step(&mut s, &mut p, "LOGININFOEND").is_empty());

		let [Delta::UserAdded(user)] = &step(&mut s, &mut p, "ADDUSER bob DE 2 x")[..] else {
			panic!("expected UserAdded")
		};
		assert_eq!(user.name, "bob");
		assert_eq!(
			step(&mut s, &mut p, "JOINEDBATTLE 5 bob"),
			[Delta::Member {
				id: 5,
				name: "bob".into(),
				joined: true
			}]
		);
		let deltas = step(&mut s, &mut p, "SAIDBATTLEEX host * hi");
		assert!(matches!(
			&deltas[..],
			[Delta::Chat(ChatLine {
				seq: 1,
				kind: ChatKind::Announcement,
				..
			})]
		));
	}

	#[test]
	fn a_new_room_does_not_inherit_the_old_rooms_game() {
		let (mut s, mut p) = live();
		for line in [
			"ADDUSER ahost EU 1 SPADS",
			"ADDUSER bhost EU 2 SPADS",
			"BATTLEOPENED 5 0 0 ahost 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg",
			"BATTLEOPENED 6 0 0 bhost 1.2.3.4 8453 16 0 0 h R\tv\tm\tt\tg",
			"CLIENTSTATUS ahost 1",
		] {
			step(&mut s, &mut p, line);
		}
		// The room's game as the view last heard it; outer None is not told.
		let running = |deltas: Vec<Delta>| {
			deltas.into_iter().rev().find_map(|delta| match delta {
				Delta::GameRunning(game) => Some(game.map(|game| game.id)),
				_ => None,
			})
		};
		assert_eq!(
			running(step(&mut s, &mut p, "JOINBATTLE 5 hash")),
			Some(Some(5))
		);
		// The runtime applies a switch's leave without projecting it, so the
		// new room's arrival is the only word the view gets.
		s.join_battle(6, None, "pw".into());
		assert_eq!(
			running(step(&mut s, &mut p, "JOINBATTLE 6 hash")),
			Some(None)
		);
	}

	#[test]
	fn a_room_entered_again_holds_only_what_it_has_said_since() {
		let (mut s, mut p) = live();
		for line in [
			"ADDUSER ahost EU 1 SPADS",
			"BATTLEOPENED 5 0 0 ahost 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg",
			"JOINBATTLE 5 hash",
			"ADDBOT 5 RaptorsAI ahost 1088 16777215 RaptorsDefense",
		] {
			step(&mut s, &mut p, line);
		}
		// Leaving forgets what only a member is told and tells the view nothing,
		// so the view still holds the bot when the room is entered again.
		s.leave_battle();
		s.join_battle(5, None, "pw".into());
		let deltas = step(&mut s, &mut p, "JOINBATTLE 5 hash");

		let held = deltas.iter().position(
			|delta| matches!(delta, Delta::BattleOpened(battle) if battle.id == 5 && battle.bots.is_empty()),
		);
		let entered = deltas
			.iter()
			.position(|delta| matches!(delta, Delta::MyBattle(Some(_))));
		assert!(held.is_some(), "the view is told what the room holds");
		assert!(held < entered, "before anything looks at it");
		let forgotten = deltas
			.iter()
			.position(|delta| matches!(delta, Delta::StatusesForgotten));
		assert!(forgotten.is_some(), "the view is told the seats are gone");
		assert!(forgotten < entered, "before anything looks at them");
	}

	#[test]
	fn the_view_hears_who_a_game_started_with_for_as_long_as_it_runs() {
		let (mut s, mut p) = live();
		for line in [
			"ADDUSER ahost EU 1 SPADS",
			"BATTLEOPENED 5 0 0 ahost 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg",
			"JOINBATTLE 5 hash",
			"ADDBOT 5 RaptorsAI ahost 1088 16777215 RaptorsDefense",
			"REQUESTBATTLESTATUS",
		] {
			step(&mut s, &mut p, line);
		}
		let roster_ais = |deltas: Vec<Delta>| {
			deltas.into_iter().rev().find_map(|delta| match delta {
				Delta::MyBattle(Some(my)) => Some(my.game_roster.map(|roster| {
					roster
						.bots
						.into_iter()
						.map(|bot| bot.ai)
						.collect::<Vec<_>>()
				})),
				_ => None,
			})
		};
		assert_eq!(
			roster_ais(step(&mut s, &mut p, "CLIENTSTATUS ahost 1")),
			Some(Some(vec!["RaptorsDefense".to_string()]))
		);
		assert_eq!(
			roster_ais(step(&mut s, &mut p, "CLIENTSTATUS ahost 0")),
			Some(None)
		);
	}

	#[test]
	fn the_view_hears_when_a_rooms_replay_is_over() {
		let (mut s, mut p) = live();
		for line in [
			"ADDUSER ahost EU 1 SPADS",
			"BATTLEOPENED 5 0 0 ahost 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg",
		] {
			step(&mut s, &mut p, line);
		}
		let settled = |deltas: Vec<Delta>| {
			deltas.into_iter().rev().find_map(|delta| match delta {
				Delta::MyBattle(Some(my)) => Some(my.settled),
				_ => None,
			})
		};
		assert_eq!(
			settled(step(&mut s, &mut p, "JOINBATTLE 5 hash")),
			Some(false)
		);
		assert_eq!(
			settled(step(&mut s, &mut p, "REQUESTBATTLESTATUS")),
			Some(true)
		);
	}

	#[test]
	fn json_shape_is_tag_and_data() {
		let value = serde_json::to_value(UiMessage::Deltas {
			server: Some("server4".into()),
			deltas: vec![Delta::UserStatus {
				name: "bob".into(),
				status: spring_protocol::UserStatus::from_bits(1).into(),
			}],
		})
		.unwrap();
		assert_eq!(value["type"], "deltas");
		assert_eq!(value["data"]["server"], "server4");
		let delta = &value["data"]["deltas"][0];
		assert_eq!(delta["type"], "userStatus");
		assert_eq!(delta["data"]["status"]["inGame"], true);
	}
}
