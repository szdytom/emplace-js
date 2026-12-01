use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, array, intrinsic, iterator_protocol, object};

use super::{Flavor, Method, Search};

const ITERATOR: usize = 0;
const CALLBACK: usize = 1;
const GROUPS: usize = 2;
const ELEMENT: usize = 3;
const CURSOR: usize = 4;
const PHASE: usize = 0;
const OBJECT_KEYS: usize = 1;
const INDEX: usize = 8;

const READ: u8 = 0;
const CALL: u8 = 1;
const ADD: u8 = 2;
const PROPERTIES: u8 = 3;

pub(crate) enum Step {
	Read(Id),
	Callback {
		iterator: Id,
		callback: Id,
		element: Id,
		index: u64,
	},
	IndexLimit(Id),
	Pending,
	Done(Record),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	input: Id,
	callback: Id,
	object_keys: bool,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::GroupBy);
	state.data[OBJECT_KEYS] = u8::from(object_keys);
	let groups =
		super::create(heap, Flavor::Map, object_keys.then_some(Id::NONE), 3)?;
	state.edges[GROUPS] = super::slot(heap, groups)?;
	state.edges[ITERATOR] = iterator_protocol::start(heap, input)?;
	state.edges[CALLBACK] = callback;
	heap.allocate(state)
}

pub(crate) fn property_keys(heap: &Heap<'_>, id: Id) -> bool {
	heap.read(id).data[OBJECT_KEYS] != 0
}

pub(crate) fn yielded(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.edges[ELEMENT] =
		iterator_protocol::take_element(heap, state.edges[ITERATOR], false);
	state.data[PHASE] = CALL;
	heap.write(id, state);
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	key: Id,
) -> Result<Id, MemoryError> {
	let mut state = heap.read(id);
	let groups = state.edges[GROUPS];
	let backing = super::backing(heap, heap.read(groups), Flavor::Map).unwrap();
	state.edges[CURSOR] =
		super::start(heap, Method::MapGet, groups, backing, key)?;
	let mut value = heap.read(key);
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(key, value);
	state.data[PHASE] = ADD;
	heap.write(id, state);
	Ok(state.edges[ITERATOR])
}

fn add_group(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
) -> Result<Step, MemoryError> {
	let cursor = state.edges[CURSOR];
	let mut search = heap.read(cursor);
	let key = heap.read(search.edges[super::ARGUMENTS]);
	let element = heap.read(state.edges[ELEMENT]);
	match super::search(heap, &mut search, key)? {
		Search::Pending => {
			heap.write(cursor, search);
			return Ok(Step::Pending);
		}
		Search::Found(entry) => {
			let group = heap.read(entry.edges[super::VALUE]);
			array::append(heap, group.edges[1], Some(element))?;
		}
		Search::Missing => {
			heap.require(5)?;
			let group = array::allocate(heap, 0)?;
			array::append(heap, group, Some(element))?;
			super::append(
				heap,
				search.edges[super::COLLECTION],
				key,
				object::from_id(heap, group),
			)?;
		}
	}
	state.edges[CURSOR] = Id::NONE;
	state.edges[ELEMENT] = Id::NONE;
	state.data[PHASE] = READ;
	state.set_number(INDEX, state.number(INDEX) + 1);
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn exhausted(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let groups = heap.read(state.edges[GROUPS]);
	if state.data[OBJECT_KEYS] == 0 {
		return Ok(Step::Done(groups));
	}
	let backing = super::backing(heap, groups, Flavor::Map).unwrap();
	state.edges[CALLBACK] = object::with_prototype(heap, Id::NONE)?;
	state.edges[ITERATOR] = Id::NONE;
	state.edges[CURSOR] = heap.read(backing).edges[super::HEAD];
	state.data[PHASE] = PROPERTIES;
	heap.write(id, state);
	Ok(Step::Pending)
}

fn write_property(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
) -> Result<Step, MemoryError> {
	let target = state.edges[CALLBACK];
	let Some(entry) = heap.get(state.edges[CURSOR]) else {
		return Ok(Step::Done(object::ordinary(target)));
	};
	let key = heap.read(entry.edges[super::KEY]);
	let key = object::PropertyKey::from_operand(heap, key).unwrap();
	let value = heap.read(entry.edges[super::VALUE]);
	object::set_data_property(
		heap,
		target,
		Id::NONE,
		key,
		value,
		object::DATA_ATTRIBUTES,
	)?;
	state.edges[CURSOR] = entry.edges[super::NEXT];
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let state = heap.read(id);
	let iterator = state.edges[ITERATOR];
	let index = state.number(INDEX);
	match state.data[PHASE] {
		READ if index == (1 << 53) - 1 => Ok(Step::IndexLimit(iterator)),
		READ => Ok(Step::Read(iterator)),
		CALL => Ok(Step::Callback {
			iterator,
			callback: state.edges[CALLBACK],
			element: state.edges[ELEMENT],
			index,
		}),
		ADD => add_group(heap, id, state),
		PROPERTIES => write_property(heap, id, state),
		_ => unreachable!(),
	}
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let groups = state.edges[GROUPS];
	let phase = state.data[PHASE];
	let cursor = state.edges[CURSOR];
	let property_keys = state.data[OBJECT_KEYS] != 0;
	let Some(backing) = heap
		.get(groups)
		.filter(|groups| groups.kind == Kind::Operand)
		.and_then(|groups| super::backing(heap, groups, Flavor::Map))
	else {
		return false;
	};
	let entry_cursor = match phase {
		PROPERTIES => cursor,
		ADD => {
			let Some(search) = heap.get(cursor).filter(|search| {
				search.kind == Kind::CollectionOperation
					&& search.data[0] == Method::MapGet as u8
					&& search.edges[super::RECEIVER] == groups
					&& valid_key(
						heap,
						search.edges[super::ARGUMENTS],
						property_keys,
					)
			}) else {
				return false;
			};
			search.edges[super::CANDIDATE]
		}
		_ => Id::NONE,
	};
	state.data[OBJECT_KEYS] <= 1
		&& state.number(INDEX) < 1 << 53
		&& valid_groups(heap, backing, entry_cursor, property_keys)
		&& if phase == PROPERTIES {
			property_keys
				&& state.edges[ITERATOR] == Id::NONE
				&& state.edges[ELEMENT] == Id::NONE
				&& is(state.edges[CALLBACK], Kind::Object)
		} else {
			is(state.edges[ITERATOR], Kind::IteratorProtocol)
				&& heap.get(state.edges[CALLBACK]).is_some_and(|callback| {
					callback.kind == Kind::Operand
						&& intrinsic::callable(callback)
				})
				&& match phase {
					READ => {
						state.edges[ELEMENT] == Id::NONE && cursor == Id::NONE
					}
					CALL => {
						is(state.edges[ELEMENT], Kind::Operand)
							&& cursor == Id::NONE
					}
					ADD => is(state.edges[ELEMENT], Kind::Operand),
					_ => false,
				}
		}
}

fn valid_key(heap: &Heap<'_>, id: Id, property_keys: bool) -> bool {
	heap.get(id).is_some_and(|key| {
		key.kind == Kind::Operand
			&& (!property_keys
				|| matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL))
	})
}

fn valid_groups(
	heap: &Heap<'_>,
	backing: Id,
	cursor: Id,
	property_keys: bool,
) -> bool {
	let map = heap.read(backing);
	let count = map.word(super::SIZE);
	let mut next = map.edges[super::HEAD];
	let mut cursor_found = cursor == Id::NONE;
	if count > heap.end() {
		return false;
	}
	for _ in 0..count {
		let Some(entry) = heap
			.get(next)
			.filter(|entry| entry.kind == Kind::CollectionEntry)
		else {
			return false;
		};
		if !heap.get(entry.edges[super::VALUE]).is_some_and(|value| {
			value.kind == Kind::Operand
				&& value.data[0] == intrinsic::ARRAY
				&& heap
					.get(value.edges[1])
					.is_some_and(|array| array.kind == Kind::Array)
		}) || !valid_key(heap, entry.edges[super::KEY], property_keys)
		{
			return false;
		}
		cursor_found |= cursor == next;
		next = entry.edges[super::NEXT];
	}
	cursor_found && next == Id::NONE
}
