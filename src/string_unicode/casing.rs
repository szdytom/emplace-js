use super::data;

fn contains(ranges: &[(u32, u32)], point: u32) -> bool {
	let index = ranges.partition_point(|&(_, last)| last < point);
	ranges.get(index).is_some_and(|&(first, _)| first <= point)
}

pub(super) fn is_cased(point: u32) -> bool {
	contains(data::CASED, point)
}

pub(super) fn is_case_ignorable(point: u32) -> bool {
	contains(data::CASE_IGNORABLE, point)
}

pub(super) fn mapping(point: u32, lower: bool) -> ([u32; 3], usize) {
	let (ranges, expansions) = if lower {
		(data::LOWER_RANGES, data::LOWER_EXPANSIONS)
	} else {
		(data::UPPER_RANGES, data::UPPER_EXPANSIONS)
	};
	let index = ranges.partition_point(|&(_, last, _, _)| last < point);
	if let Some(&(first, _, stride, delta)) = ranges.get(index)
		&& point >= first
		&& (point - first).is_multiple_of(stride)
	{
		return ([point.wrapping_add_signed(delta), 0, 0], 1);
	}
	if let Ok(index) = expansions.binary_search_by_key(&point, |&(key, _)| key)
	{
		let mapped = expansions[index].1;
		return (mapped, if mapped[2] == 0 { 2 } else { 3 });
	}
	([point, 0, 0], 1)
}
