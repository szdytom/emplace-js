mod data {
	include!("unicode_strings_data.rs");
}

pub(super) const ROOT: u16 = data::ROOT;
pub(super) const MAX_WIDTH: u32 = data::MAX_WIDTH;

pub(super) fn property(name: &str) -> Option<u8> {
	data::PROPERTIES
		.binary_search_by_key(&name, |&(name, _)| name)
		.ok()
		.map(|index| index as u8 + 1)
}

pub(super) fn width(id: u8) -> Option<u32> {
	data::PROPERTIES
		.get(usize::from(id.checked_sub(1)?))
		.map(|&(_, width)| u32::from(width))
}

pub(super) fn valid_node(node: u32) -> bool {
	(node as usize) < data::NODES.len()
}

pub(super) fn advance(node: u16, point: u32) -> Option<u16> {
	let (start, length, _) = data::NODES[usize::from(node)];
	let start = usize::from(start);
	let edges = &data::EDGES[start..start + usize::from(length)];
	let position =
		edges.binary_search_by_key(&point, |edge| edge >> 11).ok()?;
	Some((edges[position] & 0x7ff) as u16)
}

pub(super) fn contains(node: u16, property: u8) -> bool {
	data::NODES[usize::from(node)].2 & (1 << (property - 1)) != 0
}
