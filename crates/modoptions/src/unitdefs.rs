//! How large the units of one battle are, by the numbers the engine gave them.
//!
//! The engine numbers unit definitions by their names' order, from 1
//! (`CUnitDefHandler::Init`), so a number means something only beside every
//! other name. Which names a battle has is decided by the game's
//! `gamedata/unitdefs.lua` and `unitdefs_post.lua`, out of the files under
//! `units/` and the battle's options, and is worked out here the same way.
//!
//! A battle's own tweaks are Lua that may add units, and only the engine runs
//! that: nothing is said of such a battle.

use std::collections::BTreeMap;

use full_moon::ast::{
	Assignment, BinOp, Block, Expression, Field, FunctionArgs, Index, LastStmt, Prefix, Stmt,
	Suffix, TableConstructor, Var,
};
use full_moon::tokenizer::TokenReference;

use crate::{identifier, number, string, table};

/// A square of the build grid, in elmos (the engine's length unit).
const SQUARE: u32 = 16;

/// How wide and deep a unit is, in elmos, as it stands when it faces south.
pub type Size = (u32, u32);

/// The sizes of a battle's units by their numbers, as far as the game's files
/// say. `options` are the battle's, `ais` what its AIs are called, and `files`
/// reads those under `units/`, each with its text.
pub fn sizes(
	options: &BTreeMap<String, String>,
	ais: &[&str],
	files: impl FnOnce() -> Vec<(String, String)>,
) -> BTreeMap<u32, Size> {
	let is = |key: &str, off: &str| options.get(key).is_some_and(|value| value != off);
	let on = |key: &str| is(key, "0") && is(key, "");
	if options
		.keys()
		.any(|key| key.starts_with("tweak") && on(key))
	{
		return BTreeMap::new();
	}
	let plays = |name: &str| ais.iter().any(|ai| ai.contains(name));
	let ruins = options.get("ruins").is_some_and(|ruins| ruins == "enabled");
	let copied = ruins || is("zombies", "disabled") || on("forceallunits") || plays("Scavengers");
	let scavengers = copied || on("experimentalextraunits") || on("scavunitsforplayers");
	let legion = scavengers || on("experimentallegionfaction");
	let raptors = on("forceallunits") || plays("Raptors");

	let mut units = BTreeMap::new();
	for (path, lua) in files() {
		let path = path.to_lowercase();
		let left_out = |folder: &str, there: bool| !there && path.contains(folder);
		if !path.ends_with(".lua")
			|| left_out("legion", legion)
			|| left_out("scavengers", scavengers)
			|| left_out("raptors", raptors)
		{
			continue;
		}
		units.extend(units_of(&lua));
	}
	if copied {
		let copies: Vec<_> = units
			.iter()
			.filter(|(name, _)| {
				!["_scav", "critter", "raptor"]
					.iter()
					.any(|no| name.contains(no))
			})
			.map(|(name, size)| (format!("{name}_scav"), *size))
			.collect();
		units.extend(copies);
	}
	(1..)
		.zip(units.into_values())
		.filter_map(|(id, size)| Some((id, size?)))
		.collect()
}

/// The units a file returns, each with its size where that is written out.
///
/// Nearly all return one table. A dozen fill theirs first, name by name or in
/// a loop over numbers or a table of their own.
fn units_of(lua: &str) -> BTreeMap<String, Option<Size>> {
	let mut file = File::default();
	let Ok(ast) = full_moon::parse(lua) else {
		return file.units;
	};
	let Some(LastStmt::Return(returned)) = ast.nodes().last_stmt() else {
		return file.units;
	};
	match returned.returns().iter().next() {
		Some(Expression::TableConstructor(units)) => file.add_all(units),
		Some(Expression::Var(Var::Name(name))) => {
			file.returned = name.token().to_string();
			file.run(ast.nodes());
		}
		_ => {}
	}
	file.units
}

#[derive(Default)]
struct File<'a> {
	/// The variable the file returns.
	returned: String,
	tables: BTreeMap<String, &'a TableConstructor>,
	/// What the loops' variables are at the moment.
	loops: BTreeMap<String, String>,
	units: BTreeMap<String, Option<Size>>,
}

impl<'a> File<'a> {
	fn add_all(&mut self, units: &TableConstructor) {
		let named = units.fields().iter().filter_map(|field| {
			let (name, unit) = self.entry(field)?;
			Some((name, size_of(unit)))
		});
		let named: Vec<_> = named.collect();
		self.units.extend(named);
	}

	fn run(&mut self, block: &'a Block) {
		for stmt in block.stmts() {
			match stmt {
				Stmt::LocalAssignment(local) => {
					for (name, value) in local.names().iter().zip(local.expressions()) {
						let Some(value) = table(value) else { continue };
						let name = name.token().to_string();
						if name == self.returned {
							self.add_all(value);
						}
						self.tables.insert(name, value);
					}
				}
				Stmt::Assignment(assignment) => {
					if let Some((name, unit)) = self.assigned(assignment) {
						self.units.insert(name, size_of(unit));
					}
				}
				Stmt::NumericFor(each) => {
					let (from, to) = (number(each.start()), number(each.end()));
					let (Some(from), Some(to)) = (from, to) else {
						continue;
					};
					for at in from as i64..=to as i64 {
						self.turn(each.index_variable(), at.to_string(), each.block());
					}
				}
				Stmt::GenericFor(each) => {
					let (Some(name), Some(over)) = (
						each.names().iter().next(),
						each.expressions()
							.iter()
							.next()
							.and_then(|over| self.over(over)),
					) else {
						continue;
					};
					for key in over {
						self.turn(name, key, each.block());
					}
				}
				_ => {}
			}
		}
	}

	/// One turn of a loop.
	fn turn(&mut self, variable: &TokenReference, value: String, block: &'a Block) {
		self.loops.insert(variable.token().to_string(), value);
		self.run(block);
	}

	/// The keys of the table in `pairs(table)`.
	fn over(&self, call: &Expression) -> Option<Vec<String>> {
		let Expression::FunctionCall(call) = call else {
			return None;
		};
		let arguments = call.suffixes().find_map(|suffix| match suffix {
			Suffix::Call(full_moon::ast::Call::AnonymousCall(FunctionArgs::Parentheses {
				arguments,
				..
			})) => arguments.iter().next(),
			_ => None,
		})?;
		let Expression::Var(Var::Name(name)) = arguments else {
			return None;
		};
		let fields = self.tables.get(&name.token().to_string())?.fields();
		Some(
			fields
				.iter()
				.filter_map(|field| Some(self.entry(field)?.0))
				.collect(),
		)
	}

	/// The name and the value in `returned.name = value`, or with the name
	/// between brackets.
	fn assigned<'b>(&self, assignment: &'b Assignment) -> Option<(String, &'b Expression)> {
		let Some(Var::Expression(to)) = assignment.variables().iter().next() else {
			return None;
		};
		let Prefix::Name(of) = to.prefix() else {
			return None;
		};
		if of.token().to_string() != self.returned {
			return None;
		}
		let mut within = to.suffixes();
		let (Some(Suffix::Index(index)), None) = (within.next(), within.next()) else {
			return None;
		};
		let name = match index {
			Index::Dot { name, .. } => name.token().to_string(),
			Index::Brackets { expression, .. } => self.text(expression)?,
			_ => return None,
		};
		Some((name, assignment.expressions().iter().next()?))
	}

	fn entry<'b>(&self, field: &'b Field) -> Option<(String, &'b Expression)> {
		match field {
			Field::NameKey { key, value, .. } => {
				Some((identifier(key.token().token_type())?.to_owned(), value))
			}
			Field::ExpressionKey { key, value, .. } => Some((self.text(key)?, value)),
			_ => None,
		}
	}

	/// A text with the loops' variables filled in.
	fn text(&self, expression: &Expression) -> Option<String> {
		match expression {
			Expression::Var(Var::Name(name)) => self.loops.get(&name.token().to_string()).cloned(),
			Expression::BinaryOperator {
				lhs,
				binop: BinOp::TwoDots(_),
				rhs,
			} => Some(self.text(lhs)? + &self.text(rhs)?),
			_ => string(expression),
		}
	}
}

/// A unit's size, where its table is written out. One that gives none has the
/// engine's least, a square.
fn size_of(unit: &Expression) -> Option<Size> {
	let fields = table(unit)?.fields();
	let along = |axis: &str| {
		let given = fields.iter().find_map(|field| match field {
			Field::NameKey { key, value, .. } => {
				let key = identifier(key.token().token_type())?;
				key.eq_ignore_ascii_case(axis).then_some(value)
			}
			_ => None,
		});
		let squares = given.map_or(Some(1.0), number)?;
		Some((squares as u32).max(1) * SQUARE)
	};
	Some((along("footprintx")?, along("footprintz")?))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn game() -> Vec<(String, String)> {
		let unit = |name: &str, x: u32, z: u32| {
			format!(
				"return {{\n\t{name} = {{\n\t\tfeaturedefs = {{ dead = {{ footprintx = 9 }} }},\n\
				 \t\tfootprintx = {x},\n\t\tFootprintZ = {z},\n\t}},\n}}\n"
			)
		};
		let made = "local lvls = { [\"\"] = 1, big = 2 }\nlocal units = {}\n\
			for lvl, n in pairs(lvls) do\n\
				\tunits[\"mist\" .. lvl] = { footprintx = 3, footprintz = 2 }\n\
				\tunits[\"mist\" .. lvl].customparams = {}\nend\n\
			for i = 1, 2 do\n\tunits['box_t' .. i] = VFS.Include(\"box.lua\")\nend\n\
			-- A plain one\nunits.plain = {} -- by its name\nreturn units\n";
		[
			("units/ArmWind.lua", unit("wind", 3, 3)),
			("units/Legion/lab.lua", unit("alab", 7, 6)),
			("units/Scavengers/beacon.lua", unit("beacon_scav", 2, 2)),
			("units/other/Raptors/hive.lua", unit("raptor_hive", 4, 4)),
			("units/other/made.lua", made.to_owned()),
			("units/other/notes.txt", unit("a_note", 1, 1)),
		]
		.map(|(path, lua)| (path.to_owned(), lua))
		.to_vec()
	}

	/// The sizes in squares, for a battle with these options.
	fn squares(options: &[(&str, &str)], ais: &[&str]) -> Vec<(u32, u32, u32)> {
		let options = options
			.iter()
			.map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
			.collect();
		sizes(&options, ais, game)
			.into_iter()
			.map(|(id, (x, z))| (id, x / SQUARE, z / SQUARE))
			.collect()
	}

	/// The names in order: `box_t1`, `box_t2`, `mist`, `mistbig`, `plain`,
	/// `wind`. What a file includes from elsewhere counts, with no size.
	#[test]
	fn a_units_number_is_its_names_place_among_all_the_battle_has() {
		let plain = [(3, 3, 2), (4, 3, 2), (5, 1, 1), (6, 3, 3)];
		assert_eq!(squares(&[], &[]), plain);
		assert_eq!(
			squares(&[("ruins", "scav_only"), ("tweakdefs", "")], &["BARb"]),
			plain
		);
	}

	#[test]
	fn the_battles_options_and_opponents_bring_more_units() {
		let last = |options: &[(&str, &str)], ais: &[&str]| squares(options, ais).pop();
		let legion = squares(&[("experimentallegionfaction", "1")], &[]);
		assert_eq!((legion[0], legion.last()), ((1, 7, 6), Some(&(7, 3, 3))));
		// `raptor_hive` comes before `wind`.
		assert_eq!(last(&[], &["RaptorsAI"]), Some((7, 3, 3)));
		// Scavengers bring Legion, their own, and a copy of each that is not.
		let scavengers = squares(&[], &["ScavengersAI"]);
		assert_eq!(scavengers.last(), Some(&(15, 3, 3)));
		assert!(scavengers.contains(&(3, 2, 2)));
		assert_eq!(squares(&[("zombies", "normal")], &[]), scavengers);
		// Extra units come without the copies.
		assert_eq!(
			last(&[("experimentalextraunits", "1")], &[]),
			Some((8, 3, 3))
		);
	}

	#[test]
	fn a_battle_with_tweaks_of_its_own_says_nothing() {
		assert_eq!(squares(&[("tweakdefs3", "LS0gbW9yZSB1bml0cw")], &[]), []);
		assert_eq!(squares(&[("tweakunits", "e30")], &[]), []);
	}
}
