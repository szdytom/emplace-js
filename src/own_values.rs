use crate::evaluation::{PropertyPresence, has_property};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, array, intrinsic, namespace_keys, object, property_keys,
};

const OWNER: usize = 0;
const KEYS: usize = 1;
const OUTPUT: usize = 2;
const LOOKUP: usize = 3;
const ENTRIES: usize = 0;
const COLLECTED: usize = 1;

pub(crate) enum Step {
	Pending,
	Done(Record),
	ReadGetter { getter: Record, receiver: Record },
	Uninitialized,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut input: Record,
	entries: bool,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	input.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut input);
	let mut state = Record::new(Kind::OwnValues);
	state.data[ENTRIES] = u8::from(entries);
	state.edges[OWNER] = heap.allocate(input)?;
	state.edges[OUTPUT] = array::allocate(heap, 0)?;
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let input = heap.read(state.edges[OWNER]);
	let active = state.edges[KEYS];
	if state.data[COLLECTED] == 0 {
		if active == Id::NONE {
			state.edges[KEYS] = property_keys::start_any(
				heap,
				input,
				property_keys::Mode::Names,
			)?;
		} else {
			match property_keys::advance(heap, active)? {
				namespace_keys::Step::Pending => return Ok(Step::Pending),
				namespace_keys::Step::Uninitialized => {
					return Ok(Step::Uninitialized);
				}
				namespace_keys::Step::Done(result) => {
					state.edges[KEYS] =
						array::first_item(heap.read(result.edges[1]));
					state.data[COLLECTED] = 1;
				}
			}
		}
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	let Some(item) = heap.get(active) else {
		return Ok(Step::Done(
			object::from_id(heap, state.edges[OUTPUT]).unwrap(),
		));
	};
	let (next, _, key) = array::indexed_item(item);
	match has_property(heap, input, key, &mut state.edges[LOOKUP], true, true)?
	{
		PropertyPresence::Pending => {
			heap.write(id, state);
			return Ok(Step::Pending);
		}
		PropertyPresence::Uninitialized => return Ok(Step::Uninitialized),
		PropertyPresence::Present(value, flags)
			if flags & object::ENUMERABLE != 0 =>
		{
			let value = if value.kind == Kind::Property {
				let accessor = object::accessor(value).unwrap();
				if let Some(getter) =
					object::accessor_method(heap, accessor, false)
				{
					return Ok(Step::ReadGetter {
						getter,
						receiver: input,
					});
				}
				Record::new(Kind::Operand)
			} else {
				value
			};
			append(heap, state, key, value)?;
		}
		_ => {}
	}
	state.edges[KEYS] = next;
	state.edges[LOOKUP] = Id::NONE;
	heap.write(id, state);
	Ok(Step::Pending)
}

fn append(
	heap: &mut Heap<'_>,
	state: Record,
	key: Record,
	value: Record,
) -> Result<(), MemoryError> {
	let item = if state.data[ENTRIES] == 0 {
		value
	} else {
		heap.require(4)?;
		let pair = array::allocate(heap, 0)?;
		array::append(heap, pair, Some(key))?;
		array::append(heap, pair, Some(value))?;
		object::from_id(heap, pair).unwrap()
	};
	array::append(heap, state.edges[OUTPUT], Some(item))
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
) -> Result<bool, MemoryError> {
	let mut state = heap.read(id);
	let Some(item) = heap
		.get(state.edges[KEYS])
		.filter(|item| item.kind == Kind::ArrayItem)
	else {
		return Ok(false);
	};
	let (next, _, key) = array::indexed_item(item);
	append(heap, state, key, value)?;
	state.edges[KEYS] = next;
	state.edges[LOOKUP] = Id::NONE;
	heap.write(id, state);
	Ok(true)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let keys = state.edges[KEYS];
	let lookup = state.edges[LOOKUP];
	state.data[ENTRIES] <= 1
		&& is(state.edges[OWNER], Kind::Operand)
		&& is(state.edges[OUTPUT], Kind::Array)
		&& match state.data[COLLECTED] {
			0 => {
				lookup == Id::NONE
					&& (keys == Id::NONE
						|| is(keys, Kind::PropertyKeys)
						|| is(keys, Kind::NamespaceKeys))
			}
			1 => {
				keys == Id::NONE && lookup == Id::NONE
					|| heap.get(keys).is_some_and(|item| {
						item.kind == Kind::ArrayItem
							&& array::operand(item).data[0] == intrinsic::TEXT
					}) && (lookup == Id::NONE
						|| crate::evaluation::valid_property_cursor(
							heap, lookup,
						)
						|| is(lookup, Kind::TextAccess))
			}
			_ => false,
		}
}
