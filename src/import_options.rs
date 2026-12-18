use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, coercion, intrinsic, module, own_values, text,
};
use core::cmp::Ordering;

const REQUEST: usize = 0;
const CURSOR: usize = 1;
const PREVIOUS: usize = 2;
const COMPARE: usize = 3;

const WITH: u8 = 0;
const COLLECT: u8 = 1;
const VALIDATE: u8 = 2;
const READY: u8 = 3;
const INVALID: u8 = 4;

pub(crate) enum Step {
	Pending,
	OwnValue { cursor: Id, step: own_values::Step },
	Ready(Id),
	Invalid,
	Uninitialized,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	specifier: Record,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::ImportOptions);
	state.edges[REQUEST] = text::primitive_text(heap, specifier)?.unwrap();
	heap.allocate(state)
}

pub(crate) fn is_undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

pub(crate) fn receive_with(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
) -> Result<(), MemoryError> {
	let mut state = heap.read(id);
	state.data[0] = if is_undefined(value) {
		READY
	} else if coercion::is_primitive(value) {
		INVALID
	} else {
		state.edges[CURSOR] =
			own_values::start(heap, value, own_values::Mode::Entries)?;
		COLLECT
	};
	heap.write(id, state);
	Ok(())
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let request = state.edges[REQUEST];
	let cursor = state.edges[CURSOR];
	match state.data[0] {
		COLLECT => match own_values::step(heap, cursor)? {
			own_values::Step::Pending => return Ok(Step::Pending),
			own_values::Step::Uninitialized => return Ok(Step::Uninitialized),
			step @ (own_values::Step::ReadGetter { .. }
			| own_values::Step::ProxyKeys { .. }
			| own_values::Step::ProxyDescriptor { .. }
			| own_values::Step::ProxyGet { .. }) => {
				return Ok(Step::OwnValue { cursor, step });
			}
			own_values::Step::Done(entries) => {
				state.edges[REQUEST] =
					module::prepare_attributes(heap, request)?;
				state.edges[CURSOR] =
					array::first_item(heap.read(entries.edges[1]));
				state.data[0] = VALIDATE;
			}
		},
		VALIDATE if cursor == Id::NONE => return Ok(Step::Ready(request)),
		VALIDATE => {
			let (next, key, value) = entry(heap, heap.read(cursor)).unwrap();
			if value.data[0] != intrinsic::TEXT {
				return Ok(Step::Invalid);
			}
			if insert(heap, &mut state, key.edges[1], value.edges[1])? {
				state.edges[CURSOR] = next;
			}
		}
		READY => return Ok(Step::Ready(request)),
		INVALID => return Ok(Step::Invalid),
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

fn insert(
	heap: &mut Heap<'_>,
	state: &mut Record,
	key: Id,
	value: Id,
) -> Result<bool, MemoryError> {
	let list = state.edges[REQUEST];
	let previous = state.edges[PREVIOUS];
	let next = heap.get(previous).map_or_else(
		|| heap.read(list).edges[module::FIRST_ATTRIBUTE],
		|attribute| attribute.edges[module::NEXT_ATTRIBUTE],
	);
	if next != Id::NONE {
		let compare = state.edges[COMPARE];
		if compare == Id::NONE {
			let right = heap.read(next).edges[module::ATTRIBUTE_KEY];
			// Text encodes individual UTF-16 code units in byte order.
			state.edges[COMPARE] =
				text::compare_start(heap, heap.read(key), heap.read(right))?;
			return Ok(false);
		}
		let Some(order) = text::compare_step(heap, compare) else {
			return Ok(false);
		};
		if order != Ordering::Less {
			state.edges[PREVIOUS] = next;
			state.edges[COMPARE] = Id::NONE;
			return Ok(false);
		}
	}
	let mut attribute = Record::new(Kind::ImportAttribute);
	attribute.edges[module::ATTRIBUTE_KEY] = key;
	attribute.edges[module::ATTRIBUTE_VALUE] = value;
	let attribute = heap.allocate(attribute)?;
	module::insert_attribute_after(heap, list, previous, attribute);
	state.edges[PREVIOUS] = Id::NONE;
	state.edges[COMPARE] = Id::NONE;
	Ok(true)
}

fn entry(heap: &Heap<'_>, item: Record) -> Option<(Id, Record, Record)> {
	if item.kind != Kind::ArrayItem {
		return None;
	}
	let (next, _, pair) = array::indexed_item(item);
	let pair = heap
		.get(pair.edges[1])
		.filter(|pair| pair.kind == Kind::Array)?;
	let first = heap
		.get(array::first_item(pair))
		.filter(|item| item.kind == Kind::ArrayItem)?;
	let (second, 0, key) = array::indexed_item(first) else {
		return None;
	};
	let second = heap
		.get(second)
		.filter(|item| item.kind == Kind::ArrayItem)?;
	let (Id::NONE, 1, value) = array::indexed_item(second) else {
		return None;
	};
	(key.data[0] == intrinsic::TEXT).then_some((next, key, value))
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let mut cursor = state.edges[CURSOR];
	let request = state.edges[REQUEST];
	let previous = state.edges[PREVIOUS];
	let compare = state.edges[COMPARE];
	if state.data[0] != VALIDATE || cursor == Id::NONE {
		if previous != Id::NONE || compare != Id::NONE {
			return false;
		}
	} else if previous != Id::NONE && !is(previous, Kind::ImportAttribute)
		|| compare != Id::NONE && !is(compare, Kind::TextCompare)
	{
		return false;
	}
	match state.data[0] {
		WITH | READY | INVALID => is(request, Kind::Text) && cursor == Id::NONE,
		COLLECT => is(request, Kind::Text) && is(cursor, Kind::OwnValues),
		VALIDATE if is(request, Kind::ImportAttributes) => {
			for _ in 0..heap.end() {
				if cursor == Id::NONE {
					return true;
				}
				let Some((next, _, _)) =
					heap.get(cursor).and_then(|item| entry(heap, item))
				else {
					return false;
				};
				cursor = next;
			}
			false
		}
		_ => false,
	}
}
