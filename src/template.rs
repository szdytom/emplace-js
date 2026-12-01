use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, array, object, text};

const HEAD: usize = 0;
const TAIL: usize = 1;
const COOKED: usize = 2;
const RAW: usize = 3;
const CURSOR: usize = 4;
const READY: usize = 0;

const FRAGMENT_NEXT: usize = 0;
const FRAGMENT_COOKED: usize = 1;
const FRAGMENT_RAW: usize = 2;

pub(crate) fn append_fragment(
	heap: &mut Heap<'_>,
	site: Id,
	cooked: Id,
	raw: Id,
) -> Result<(), MemoryError> {
	let mut fragment = Record::new(Kind::TemplateFragment);
	fragment.edges[FRAGMENT_COOKED] = cooked;
	fragment.edges[FRAGMENT_RAW] = raw;
	let fragment = heap.allocate(fragment)?;
	let mut state = heap.read(site);
	let tail = state.edges[TAIL];
	if let Some(mut previous) = heap.get(tail) {
		previous.edges[FRAGMENT_NEXT] = fragment;
		heap.write(tail, previous);
	} else {
		state.edges[HEAD] = fragment;
	}
	state.edges[TAIL] = fragment;
	heap.write(site, state);
	Ok(())
}

pub(crate) fn object(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut site = heap.read(id);
	if site.data[READY] != 0 {
		return Ok(object::from_id(heap, site.edges[COOKED]));
	}
	if site.edges[COOKED] == Id::NONE {
		heap.require(2)?;
		site.edges[COOKED] = array::allocate(heap, 0)?;
		site.edges[RAW] = array::allocate(heap, 0)?;
		site.edges[CURSOR] = site.edges[HEAD];
	} else if let Some(fragment) = heap.get(site.edges[CURSOR]) {
		heap.require(2)?;
		let cooked = fragment.edges[FRAGMENT_COOKED];
		let cooked = if cooked == Id::NONE {
			Record::new(Kind::Operand)
		} else {
			text::operand(cooked)
		};
		for (id, value) in [
			(site.edges[COOKED], cooked),
			(site.edges[RAW], text::operand(fragment.edges[FRAGMENT_RAW])),
		] {
			array::append(heap, id, Some(value))?;
			let item = array::last_item(heap.read(id));
			object::set_attributes(heap, item, object::ENUMERABLE);
		}
		site.edges[CURSOR] = fragment.edges[FRAGMENT_NEXT];
	} else {
		heap.require(2)?;
		let cooked = site.edges[COOKED];
		let raw = site.edges[RAW];
		object::add_intrinsic_property(
			heap,
			cooked,
			"raw",
			object::from_id(heap, raw).unwrap(),
			0,
		)?;
		for array in [raw, cooked] {
			array::make_length_readonly(heap, array);
			object::prevent_extensions(heap, array);
		}
		site.data[READY] = 1;
		site.edges = [Id::NONE, Id::NONE, cooked, Id::NONE, Id::NONE];
	}
	heap.write(id, site);
	Ok(None)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	if record.kind == Kind::TemplateFragment {
		return optional(record.edges[FRAGMENT_NEXT], Kind::TemplateFragment)
			&& optional(record.edges[FRAGMENT_COOKED], Kind::Text)
			&& is(record.edges[FRAGMENT_RAW], Kind::Text)
			&& record.edges[3..].iter().all(|&edge| edge == Id::NONE);
	}
	let cooked = record.edges[COOKED];
	let raw = record.edges[RAW];
	match record.data[READY] {
		0 => {
			optional(record.edges[HEAD], Kind::TemplateFragment)
				&& optional(record.edges[TAIL], Kind::TemplateFragment)
				&& (record.edges[HEAD] == Id::NONE)
					== (record.edges[TAIL] == Id::NONE)
				&& optional(record.edges[CURSOR], Kind::TemplateFragment)
				&& if cooked == Id::NONE {
					raw == Id::NONE && record.edges[CURSOR] == Id::NONE
				} else {
					is(cooked, Kind::Array)
						&& is(raw, Kind::Array)
						&& record.edges[HEAD] != Id::NONE
				}
		}
		1 => {
			is(cooked, Kind::Array)
				&& [HEAD, TAIL, RAW, CURSOR]
					.into_iter()
					.all(|edge| record.edges[edge] == Id::NONE)
		}
		_ => false,
	}
}
