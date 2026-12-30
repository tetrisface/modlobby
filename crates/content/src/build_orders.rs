//! The build orders in a replay: where a player and their team told units to
//! build, and when.
//!
//! After the start script a replay is the packets the engine sent, each behind
//! eight bytes: when it was sent, and its size. The ones read here are the
//! frame counters and the orders, a player's own and those their widgets gave
//! for them (`rts/Net/Protocol/BaseNetProtocol.cpp`). An order is not a
//! finished building: it may have been cancelled, or never reached.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufReader, Read};
use std::path::Path;

use recoil::script_read::{self, Script};
use serde::Serialize;
use ts_rs::TS;

use crate::demo::{self, STREAM_SIZE_AT};

/// `NETMSG_KEYFRAME`: carries the frame it is.
const KEYFRAME: u8 = 1;
/// `NETMSG_NEWFRAME`: the next frame.
const NEWFRAME: u8 = 2;
/// `NETMSG_COMMAND`: an order to the units a player has selected.
const COMMAND: u8 = 11;
/// `NETMSG_AICOMMAND`: an order to one unit, from Lua or an AI.
const AI_COMMAND: u8 = 14;
/// `NETMSG_AICOMMANDS`: orders to a list of units, from Lua.
const AI_COMMANDS: u8 = 15;
/// `MAX_AIS`: Lua's in the place of an AI's number. An AI's orders are sent by
/// the player who runs it, and are not theirs.
const NO_AI: u8 = 255;

/// The most recorded packets read: far past the longest game.
const MOST: u32 = 512 << 20;
/// The engine's packet sizes fit sixteen bits.
const LARGEST_PACKET: u32 = 65_535;
/// No map is this wide, in elmos (the engine's length unit).
const WIDEST_MAP: f32 = 65_536.0;
/// A square of the build grid, in elmos.
const SQUARE: u32 = 16;
/// A unit wider than this, in elmos, is none of the game's.
const WIDEST_UNIT: u32 = 1024;

/// One order: its frame, where on the map (x, z), whether the player gave it
/// rather than a teammate, what to build by the number that unit had in the
/// battle, and how many quarter turns it is turned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct BuildOrder(pub u32, pub u32, pub u32, pub bool, pub u32, pub u8);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct BuildOrders {
	/// The player's team colour in the game, as red, green and blue.
	pub colour: Option<[u8; 3]>,
	/// In the order they were given.
	pub orders: Vec<BuildOrder>,
	/// How wide and deep what was ordered is before it is turned, in elmos, by
	/// its number. The recording does not say: what is not here is not known.
	pub sizes: BTreeMap<u32, (u32, u32)>,
}

impl BuildOrders {
	/// Takes in the sizes of what was ordered.
	pub fn size(&mut self, mut sizes: BTreeMap<u32, (u32, u32)>) {
		let ordered: BTreeSet<u32> = self.orders.iter().map(|order| order.4).collect();
		let real = |side| (SQUARE..=WIDEST_UNIT).contains(&side);
		sizes.retain(|unit, &mut (wide, deep)| ordered.contains(unit) && real(wide) && real(deep));
		self.sizes = sizes;
	}

	/// Whether every order is where the engine puts a building of its size: on
	/// the middle of a square when it is an odd number of them wide, and on the
	/// line between two otherwise. By sizes that belong to other numbers about
	/// half the orders would not be, or be for something past the last of them.
	pub fn fit(&self, sizes: &BTreeMap<u32, (u32, u32)>) -> bool {
		let last = sizes.keys().last().copied().unwrap_or(0);
		let on_grid = |at: u32, wide: u32| at % SQUARE == (wide / 2) % SQUARE;
		self.orders
			.iter()
			.all(|&BuildOrder(_, x, z, _, unit, turns)| {
				let on_grid = sizes.get(&unit).is_none_or(|&(wide, deep)| {
					let (wide, deep) = if turns % 2 == 0 {
						(wide, deep)
					} else {
						(deep, wide)
					};
					on_grid(x, wide) && on_grid(z, deep)
				});
				on_grid && unit <= last
			})
	}
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("{0}")]
	Demo(#[from] demo::Error),
	/// They did not play, or shared their team with somebody.
	#[error("the replay has no team of this player's own")]
	NoTeam,
	#[error("the replay's packets cannot be read")]
	Packets,
}

impl From<std::io::Error> for Error {
	fn from(error: std::io::Error) -> Self {
		Error::Demo(error.into())
	}
}

/// The build orders of `account`'s team in the replay at `path`.
pub fn read(path: &Path, account: u32) -> Result<BuildOrders, Error> {
	from_reader(BufReader::new(demo::open(path)?), account)
}

fn from_reader(mut reader: impl Read, account: u32) -> Result<BuildOrders, Error> {
	let opening = demo::opening(&mut reader)?;
	let script = script_read::parse(&demo::script_from_bytes(&opening)?);
	let side = Side::of(&script, account).ok_or(Error::NoTeam)?;

	let mut left = u32_at(&opening, STREAM_SIZE_AT).ok_or(Error::Packets)?;
	if left == 0 || left > MOST {
		return Err(Error::Packets);
	}
	let mut orders = Vec::new();
	let mut given = Given::default();
	let mut frame = 0_u32;
	let mut packet = Vec::new();
	while left > 0 {
		let mut head = [0_u8; 8];
		reader.read_exact(&mut head)?;
		let size = u32_at(&head, 4).unwrap_or(0);
		left = left.checked_sub(8).ok_or(Error::Packets)?;
		if size == 0 || size > left.min(LARGEST_PACKET) {
			return Err(Error::Packets);
		}
		left -= size;
		packet.resize(size as usize, 0);
		reader.read_exact(&mut packet)?;
		match packet[0] {
			KEYFRAME if size == 5 => frame = u32_at(&packet, 1).unwrap_or(frame),
			NEWFRAME => frame = frame.wrapping_add(1),
			kind @ (COMMAND | AI_COMMAND | AI_COMMANDS) => {
				let Some((player, commands)) = commands(&packet) else {
					continue;
				};
				let ordered = commands
					.into_iter()
					.filter_map(|command| side.order(player, command, frame));
				orders.extend(ordered.filter(|order| given.counts(player, order, kind != COMMAND)));
			}
			_ => {}
		}
	}
	Ok(BuildOrders {
		colour: side.colour,
		orders,
		sizes: BTreeMap::new(),
	})
}

/// Whose orders count: the player, and everyone on their side.
struct Side {
	player: u8,
	team: BTreeSet<u8>,
	colour: Option<[u8; 3]>,
}

impl Side {
	fn of(script: &Script, account: u32) -> Option<Self> {
		let playing = || {
			script
				.players
				.iter()
				.filter(|(_, player)| !player.spectator)
				.filter_map(|(number, player)| Some((*number, player.account_id, player.team?)))
		};
		let ally_of = |team: u32| script.teams.get(&team)?.ally_team;

		let mut own = playing().filter(|(_, id, _)| *id == Some(account));
		let (number, _, team) = own.next()?;
		// Two people on one team: whose orders these are cannot be told.
		if own.next().is_some() || playing().filter(|(_, _, held)| *held == team).count() != 1 {
			return None;
		}
		let ally = ally_of(team)?;
		Some(Self {
			player: u8::try_from(number).ok()?,
			team: playing()
				.filter(|(_, _, team)| ally_of(*team) == Some(ally))
				.filter_map(|(number, _, _)| u8::try_from(number).ok())
				.collect(),
			colour: script.teams.get(&team)?.colour.map(|colour| {
				let [red, green, blue, _] = colour.to_le_bytes();
				[red, green, blue]
			}),
		})
	}

	/// The order in a command, when it is one of this side's to build at a
	/// place on the map. Its id is the unit's, negated, and its parameters are
	/// x, height, z and the quarter turns, which may be left out.
	fn order(&self, player: u8, (id, parameters): Command, frame: u32) -> Option<BuildOrder> {
		if id >= 0 || !self.team.contains(&player) {
			return None;
		}
		let given = |parameter: usize| u32_at(parameters, 4 * parameter).map(f32::from_bits);
		let place = |parameter: usize| {
			given(parameter)
				.filter(|value| (0.0..=WIDEST_MAP).contains(value))
				.map(|value| value.round() as u32)
		};
		Some(BuildOrder(
			frame,
			place(0)?,
			place(2)?,
			player == self.player,
			id.unsigned_abs(),
			given(3).map_or(0, |turns| turns as u8 % 4),
		))
	}
}

/// What each player has ordered where so far, and whether only a widget of
/// theirs did.
///
/// A widget tells one builder after another the same, and tells them again as
/// its queue moves on: that is one order. So is one that the player gives by
/// hand as well.
#[derive(Default)]
struct Given(HashMap<(u8, u32, u32, u32, u8), bool>);

impl Given {
	/// Whether this order is one more.
	fn counts(&mut self, player: u8, order: &BuildOrder, by_widget: bool) -> bool {
		let &BuildOrder(_, x, z, _, unit, turns) = order;
		let what = (player, x, z, unit, turns);
		if !by_widget {
			return self.0.insert(what, false) != Some(true);
		}
		let new = !self.0.contains_key(&what);
		if new {
			self.0.insert(what, true);
		}
		new
	}
}

/// A command's id, and its parameters: an `f32` each.
type Command<'a> = (i32, &'a [u8]);

/// Who gave the commands in a packet, and those, if it holds what it says and
/// no more.
///
/// Packet: id, size `u16`, player `u8`, then for `AI_COMMAND` the AI, its team
/// and the unit `i16`, and the command: id `i32`, timeout `i32`, options `u8`,
/// parameter count `u32` and the parameters.
fn commands(packet: &[u8]) -> Option<(u8, Vec<Command<'_>>)> {
	let mut rest = packet;
	let [kind] = take(&mut rest)?;
	let size = u16::from_le_bytes(take(&mut rest)?);
	let [player] = take(&mut rest)?;
	let commands = if kind == AI_COMMANDS {
		listed(&mut rest)?
	} else {
		if kind == AI_COMMAND {
			let [NO_AI, _, _, _] = take(&mut rest)? else {
				return None;
			};
		}
		let id = i32::from_le_bytes(take(&mut rest)?);
		take::<5>(&mut rest)?;
		let count = u32::from_le_bytes(take(&mut rest)?);
		vec![(id, parameters(&mut rest, count as usize)?)]
	};
	(rest.is_empty() && usize::from(size) == packet.len()).then_some((player, commands))
}

/// The commands of an `AI_COMMANDS` packet, after its player: the AI, whether
/// each unit has a command of its own, then the id, options and parameter count
/// all commands share, the units, and the commands. A 0, 255 or 65,535 there
/// says that each command has its own.
fn listed<'a>(rest: &mut &'a [u8]) -> Option<Vec<Command<'a>>> {
	let [NO_AI, pairwise] = take(rest)? else {
		return None;
	};
	let id = i32::from_le_bytes(take(rest)?);
	let [options] = take(rest)?;
	let count = u16::from_le_bytes(take(rest)?);
	let units = usize::from(u16::from_le_bytes(take(rest)?));
	split(rest, 2 * units)?;
	let mut commands = Vec::new();
	for _ in 0..u16::from_le_bytes(take(rest)?) {
		let id = match id {
			0 => i32::from_le_bytes(take(rest)?),
			shared => shared,
		};
		if options == u8::MAX {
			take::<1>(rest)?;
		}
		let count = match count {
			u16::MAX => u16::from_le_bytes(take(rest)?),
			shared => shared,
		};
		commands.push((id, parameters(rest, usize::from(count))?));
	}
	if pairwise != 0 {
		// The engine gives nobody those that are left over.
		commands.truncate(units);
	}
	Some(commands)
}

fn parameters<'a>(rest: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
	split(rest, count.checked_mul(4)?)
}

fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
	split(rest, N)?.try_into().ok()
}

fn split<'a>(rest: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
	let (taken, left) = rest.split_at_checked(length)?;
	*rest = left;
	Some(taken)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
	let four = bytes.get(at..at + 4)?;
	Some(u32::from_le_bytes(four.try_into().ok()?))
}

#[cfg(test)]
mod tests {
	use super::*;

	const ME: u32 = 4242;
	const SCRIPT: &str = "[GAME]\n{\n\
		[PLAYER0]\n{\nname=Me;\naccountid=4242;\nspectator=0;\nteam=0;\n}\n\
		[PLAYER1]\n{\nname=Ally;\naccountid=9001;\nspectator=0;\nteam=1;\n}\n\
		[PLAYER2]\n{\nname=Watcher;\naccountid=9002;\nspectator=1;\nteam=0;\n}\n\
		[PLAYER3]\n{\nname=Foe;\naccountid=9003;\nspectator=0;\nteam=2;\n}\n\
		[TEAM0]\n{\nallyteam=0;\nrgbcolor=1 0.5 0;\n}\n\
		[TEAM1]\n{\nallyteam=0;\n}\n\
		[TEAM2]\n{\nallyteam=1;\n}\n}\n";

	fn packet(body: &[u8]) -> Vec<u8> {
		let mut packet = 0.0_f32.to_le_bytes().to_vec();
		packet.extend((body.len() as u32).to_le_bytes());
		packet.extend(body);
		packet
	}

	fn keyframe(frame: u32) -> Vec<u8> {
		packet(&[&[KEYFRAME][..], &frame.to_le_bytes()].concat())
	}

	/// A packet of this kind that says how long it is.
	fn sized(kind: u8, player: u8, rest: &[&[u8]]) -> Vec<u8> {
		let rest = rest.concat();
		let size = (4 + rest.len()) as u16;
		packet(&[&[kind][..], &size.to_le_bytes(), &[player], &rest].concat())
	}

	fn floats(values: &[f32]) -> Vec<u8> {
		values
			.iter()
			.flat_map(|value| value.to_le_bytes())
			.collect()
	}

	fn command_after(kind: u8, player: u8, before: &[u8], id: i32, given: &[f32]) -> Vec<u8> {
		let count = (given.len() as u32).to_le_bytes();
		let rest = [before, &id.to_le_bytes(), &[0; 5], &count, &floats(given)];
		sized(kind, player, &rest)
	}

	fn command(player: u8, id: i32, parameters: &[f32]) -> Vec<u8> {
		command_after(COMMAND, player, &[], id, parameters)
	}

	/// What a widget of theirs tells one unit, or an AI they run.
	fn told(player: u8, ai: u8, id: i32, parameters: &[f32]) -> Vec<u8> {
		command_after(AI_COMMAND, player, &[ai, ai, 9, 0], id, parameters)
	}

	/// What a widget tells `units` units, with what the commands share.
	fn told_all(
		player: u8,
		pairwise: u8,
		shared: [&[u8]; 3],
		units: u16,
		given: &[Vec<u8>],
	) -> Vec<u8> {
		let (count, listed) = ((given.len() as u16).to_le_bytes(), given.concat());
		let [id, options, parameters] = shared;
		let ids = vec![9; 2 * usize::from(units)];
		let units = units.to_le_bytes();
		let ours = [NO_AI, pairwise];
		let rest = [
			&ours, id, options, parameters, &units, &ids, &count, &listed,
		];
		sized(AI_COMMANDS, player, &rest)
	}

	/// A replay of `script` with these packets, saying it holds `claimed`
	/// bytes of them.
	fn replay_claiming(script: &str, packets: &[Vec<u8>], claimed: usize) -> Vec<u8> {
		let mut bytes = vec![0_u8; 352];
		bytes[..15].copy_from_slice(b"spring demofile");
		bytes[16..20].copy_from_slice(&5_i32.to_le_bytes());
		bytes[20..24].copy_from_slice(&352_i32.to_le_bytes());
		bytes[304..308].copy_from_slice(&(script.len() as i32).to_le_bytes());
		bytes[308..312].copy_from_slice(&(claimed as u32).to_le_bytes());
		bytes.extend(script.as_bytes());
		bytes.extend(packets.concat());
		bytes
	}

	fn replay(script: &str, packets: &[Vec<u8>]) -> Vec<u8> {
		replay_claiming(script, packets, packets.concat().len())
	}

	#[test]
	fn a_sides_build_orders_carry_their_frame_and_place() {
		let bytes = replay(
			SCRIPT,
			&[
				keyframe(60),
				packet(&[NEWFRAME]),
				command(0, -7, &[1000.4, 90.0, 2000.0, 1.0]),
				command(1, -9, &[1500.0, 90.0, 2500.0]),
				// Not to build, not our side's, and not at a place on the map.
				command(0, 10, &[1.0, 2.0, 3.0]),
				command(3, -7, &[1.0, 2.0, 3.0]),
				command(2, -7, &[1.0, 2.0, 3.0]),
				command(0, -7, &[]),
				command(0, -7, &[f32::NAN, 0.0, 5.0]),
				command(0, -7, &[-1.0, 0.0, 5.0]),
			],
		);

		let read = from_reader(bytes.as_slice(), ME).unwrap();

		assert_eq!(read.colour, Some([255, 128, 0]));
		assert_eq!(
			read.orders,
			[
				BuildOrder(61, 1000, 2000, true, 7, 1),
				BuildOrder(61, 1500, 2500, false, 9, 0),
			]
		);
	}

	#[test]
	fn sizes_that_belong_to_other_numbers_do_not_fit_the_orders() {
		let mut read = BuildOrders {
			colour: None,
			// Three squares by four, as it is and turned, and one of two by two.
			orders: vec![
				BuildOrder(1, 1000, 2000, true, 7, 0),
				BuildOrder(2, 1008, 2008, true, 7, 3),
				BuildOrder(3, 1600, 1600, true, 8, 0),
			],
			sizes: BTreeMap::new(),
		};
		let sizes = |first: u32| (first..).zip([(48, 64), (32, 32), (48, 48)]).collect();
		assert!(read.fit(&sizes(7)));
		assert!(!read.fit(&sizes(6)) && !read.fit(&sizes(8)));
		assert!(
			!read.fit(&[(2, (48, 48))].into()),
			"7 and 8 are past the last"
		);

		read.size(sizes(7));
		assert_eq!(read.sizes, [(7, (48, 64)), (8, (32, 32))].into());
	}

	/// The commands share all but their places, or nothing at all.
	#[test]
	fn what_a_widget_orders_counts_for_its_player() {
		let shared: [&[u8]; 3] = [&(-7_i32).to_le_bytes(), &[0], &4_u16.to_le_bytes()];
		let each: [&[u8]; 3] = [&[0; 4], &[255], &u16::MAX.to_le_bytes()];
		let own = |id: i32, given: &[f32]| {
			let count = (given.len() as u16).to_le_bytes();
			[&id.to_le_bytes()[..], &[32], &count, &floats(given)].concat()
		};
		let bytes = replay(
			SCRIPT,
			&[
				keyframe(5),
				told(0, NO_AI, -7, &[16.0, 0.0, 32.0, 2.0]),
				told_all(
					1,
					0,
					shared,
					2,
					&[
						floats(&[48.0, 0.0, 32.0, 1.0]),
						floats(&[80.0, 0.0, 32.0, 0.0]),
					],
				),
				told_all(
					0,
					1,
					each,
					2,
					&[
						own(10, &[]),
						own(-9, &[112.0, 0.0, 32.0]),
						// Of the two units neither is left for it.
						own(-9, &[144.0, 0.0, 32.0]),
					],
				),
				// An AI that this player runs, and a foe's widget.
				told(0, 3, -7, &[176.0, 0.0, 32.0]),
				told(3, NO_AI, -7, &[208.0, 0.0, 32.0]),
			],
		);
		assert_eq!(
			from_reader(bytes.as_slice(), ME).unwrap().orders,
			[
				BuildOrder(5, 16, 32, true, 7, 2),
				BuildOrder(5, 48, 32, false, 7, 1),
				BuildOrder(5, 80, 32, false, 7, 0),
				BuildOrder(5, 112, 32, true, 9, 0),
			]
		);
	}

	#[test]
	fn an_order_counts_once_however_often_a_widget_repeats_it() {
		let at = [16.0, 0.0, 32.0, 0.0];
		let turned = [16.0, 0.0, 32.0, 1.0];
		let bytes = replay(
			SCRIPT,
			&[
				keyframe(1),
				// To two builders, to the first again later, and by hand too.
				told(0, NO_AI, -7, &at),
				told(0, NO_AI, -7, &at),
				keyframe(2),
				told(0, NO_AI, -7, &at),
				command(0, -7, &at),
				// Given by hand first, and then passed on.
				keyframe(3),
				command(1, -7, &at),
				told(1, NO_AI, -7, &at),
				// By hand again is one more, and so is another building there.
				keyframe(4),
				command(0, -7, &at),
				told(0, NO_AI, -7, &turned),
			],
		);
		let frames: Vec<(u32, bool)> = from_reader(bytes.as_slice(), ME)
			.unwrap()
			.orders
			.iter()
			.map(|order| (order.0, order.3))
			.collect();
		assert_eq!(frames, [(1, true), (3, false), (4, true), (4, true)]);
	}

	#[test]
	fn a_command_packet_that_does_not_hold_what_it_says_has_no_orders() {
		let whole = told(0, NO_AI, -7, &[16.0, 0.0, 32.0, 0.0]);
		let list = told_all(
			0,
			0,
			[&(-7_i32).to_le_bytes(), &[0], &4_u16.to_le_bytes()],
			1,
			&[floats(&[48.0, 0.0, 32.0, 1.0])],
		);
		// Its size says what is there: only what it holds is wrong.
		let saying = |body: &[u8]| {
			let size = (body.len() as u16).to_le_bytes();
			[&body[..1], &size, &body[3..]].concat()
		};
		for made in [whole, list] {
			let body = &made[8..];
			assert_eq!(commands(body).unwrap().1.len(), 1);
			for cut in 3..body.len() {
				assert_eq!(commands(&saying(&body[..cut])), None, "cut at {cut}");
			}
			let longer = [body, &[0]].concat();
			assert_eq!(commands(&saying(&longer)), None);
			assert_eq!(commands(&longer), None, "another size than it says");
		}
	}

	#[test]
	fn a_player_who_shared_a_team_or_only_watched_has_no_orders_to_show() {
		let shared = SCRIPT.replace("spectator=1", "spectator=0");
		for (script, account) in [(shared.as_str(), ME), (SCRIPT, 9002), (SCRIPT, 1)] {
			let bytes = replay(script, &[keyframe(1)]);
			assert!(matches!(
				from_reader(bytes.as_slice(), account),
				Err(Error::NoTeam)
			));
		}
	}

	#[test]
	fn packets_that_do_not_fit_what_the_header_says_are_refused() {
		let mut lying = keyframe(1);
		lying[4..8].copy_from_slice(&60_000_u32.to_le_bytes());
		let empty = packet(&[]);
		for bytes in [
			replay(SCRIPT, &[lying]),
			replay(SCRIPT, &[empty]),
			replay_claiming(SCRIPT, &[keyframe(1)], 0),
			replay_claiming(SCRIPT, &[keyframe(1)], 5),
			replay_claiming(SCRIPT, &[keyframe(1)], 1 << 30),
		] {
			assert!(matches!(
				from_reader(bytes.as_slice(), ME),
				Err(Error::Packets)
			));
		}
		// Cut off: fewer bytes than claimed.
		let cut = replay_claiming(SCRIPT, &[keyframe(1)], 200);
		assert!(matches!(
			from_reader(cut.as_slice(), ME),
			Err(Error::Demo(_))
		));
	}
}
