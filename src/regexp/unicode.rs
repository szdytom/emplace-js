#[path = "unicode_data.rs"]
mod data;

use super::{IGNORE_CASE, UNICODE_SETS};
use data::{
	BINARY_ALIASES, CATEGORY_ALIASES, FOLD_GROUPS, FOLD_LOOKUP, FOLD_MEMBERS,
	PROPERTIES, RANGES, SCRIPT_ALIASES,
};

pub(super) fn property(name: &str) -> Option<u32> {
	fn lookup(aliases: &[(&str, u16)], name: &str) -> Option<u32> {
		let index =
			aliases.binary_search_by_key(&name, |entry| entry.0).ok()?;
		Some(u32::from(aliases[index].1))
	}

	match name.split_once('=') {
		None => lookup(CATEGORY_ALIASES, name)
			.or_else(|| lookup(BINARY_ALIASES, name)),
		Some(("General_Category" | "gc", value)) => {
			lookup(CATEGORY_ALIASES, value)
		}
		Some((
			key @ ("Script" | "sc" | "Script_Extensions" | "scx"),
			value,
		)) => {
			let index = SCRIPT_ALIASES
				.binary_search_by_key(&value, |entry| entry.0)
				.ok()?;
			let (_, script, extensions) = SCRIPT_ALIASES[index];
			Some(u32::from(if matches!(key, "Script" | "sc") {
				script
			} else {
				extensions
			}))
		}
		_ => None,
	}
}

pub(super) fn valid_property(id: u32) -> bool {
	id < PROPERTIES.len() as u32
}

fn contains(id: u32, point: u32) -> bool {
	let (start, end) = PROPERTIES[id as usize];
	let ranges = &RANGES[usize::from(start)..usize::from(end)];
	let after = ranges.partition_point(|&(first, _)| first <= point);
	after != 0 && point <= ranges[after - 1].1
}

fn case_group(point: u32) -> &'static [u32] {
	let Ok(index) = FOLD_LOOKUP.binary_search_by_key(&point, |entry| entry.0)
	else {
		return &[];
	};
	let (start, end) = FOLD_GROUPS[usize::from(FOLD_LOOKUP[index].1)];
	&FOLD_MEMBERS[usize::from(start)..usize::from(end)]
}

pub(super) fn simple_fold(point: u32) -> u32 {
	case_group(point).first().copied().unwrap_or(point)
}

pub(super) fn in_case_group(
	point: u32,
	mut matches: impl FnMut(u32) -> bool,
) -> bool {
	let group = case_group(point);
	if group.is_empty() {
		matches(point)
	} else {
		group.iter().copied().any(matches)
	}
}

pub(super) fn matches(id: u32, point: u32, flags: u8, negated: bool) -> bool {
	if flags & IGNORE_CASE == 0 {
		return contains(id, point) != negated;
	}
	if flags & UNICODE_SETS == 0 {
		// In Unicode mode, case equivalence is applied to the complemented set.
		in_case_group(point, |member| contains(id, member) != negated)
	} else {
		in_case_group(point, |member| contains(id, member)) != negated
	}
}
