use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, array, intrinsic, object, text};

const OWNER: usize = 0;
const RESULT: usize = 1;
const CURSOR: usize = 2;
const LOWEST: usize = 3;
const BUILDER: usize = 4;
const INDEX: usize = 4;
const STRING_LENGTH: usize = 8;

const ARRAY_INDICES: u8 = 0;
const STRING_INDICES: u8 = 1;
const OBJECT_INDICES: u8 = 2;
const OTHER_KEYS: u8 = 3;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	input: Record,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::PropertyKeys);
	state.edges[RESULT] = array::allocate(heap, 0)?;
	state.edges[OWNER] = object::operand_id(input).unwrap_or(Id::NONE);
	let primitive = object::boxed_value(heap, input).unwrap_or(input);
	if input.data[0] == intrinsic::ARRAY {
		state.data[0] = ARRAY_INDICES;
		state.edges[CURSOR] = array::first_item(heap.read(input.edges[1]));
	} else if primitive.data[0] == intrinsic::TEXT {
		state.data[0] = STRING_INDICES;
		state.set_word(STRING_LENGTH, heap.read(primitive.edges[1]).word(0));
	} else {
		state.data[0] = OBJECT_INDICES;
		state.edges[CURSOR] = first_property(heap, state);
	}
	heap.allocate(state)
}

fn first_property(heap: &Heap<'_>, state: Record) -> Id {
	heap.get(state.edges[OWNER])
		.map_or(Id::NONE, object::first_property)
}

fn append_index(
	heap: &mut Heap<'_>,
	result: Id,
	index: u32,
) -> Result<(), MemoryError> {
	heap.require(3)?;
	let mut key = Record::new(Kind::Operand);
	Value::Number(f64::from(index)).encode(&mut key);
	let key = text::primitive_text(heap, key)?.unwrap();
	array::append(heap, result, Some(text::operand(key)))
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut state = heap.read(id);
	let result = state.edges[RESULT];
	let current = state.edges[CURSOR];
	match state.data[0] {
		ARRAY_INDICES => {
			if let Some(item) = heap.get(current) {
				let (next, index, _) = array::indexed_item(item);
				append_index(heap, result, index)?;
				state.edges[CURSOR] = next;
			} else {
				state.data[0] = OTHER_KEYS;
				state.edges[CURSOR] = first_property(heap, state);
			}
		}
		STRING_INDICES => {
			let index = state.word(INDEX);
			if index < state.word(STRING_LENGTH) {
				append_index(heap, result, index)?;
				state.set_word(INDEX, index + 1);
			} else {
				state.data[0] = OBJECT_INDICES;
				state.edges[CURSOR] = first_property(heap, state);
			}
		}
		OBJECT_INDICES => {
			if let Some(property) = heap.get(current) {
				let index = object::property_index(property);
				let lowest = heap
					.get(state.edges[LOWEST])
					.map_or(u32::MAX, object::property_index);
				if object::enumerable(property)
					&& state.word(INDEX) <= index
					&& index < lowest
				{
					state.edges[LOWEST] = current;
				}
				state.edges[CURSOR] = object::next_property(property);
			} else if let Some(lowest) = heap.get(state.edges[LOWEST]) {
				let index = object::property_index(lowest);
				append_index(heap, result, index)?;
				state.edges[LOWEST] = Id::NONE;
				state.edges[CURSOR] = first_property(heap, state);
				state.set_word(INDEX, index + 1);
			} else {
				state.data[0] = OTHER_KEYS;
				state.edges[CURSOR] = first_property(heap, state);
			}
		}
		OTHER_KEYS => {
			let Some(property) = heap.get(current) else {
				return Ok(Some(object::from_id(heap, result).unwrap()));
			};
			let builder = state.edges[BUILDER];
			if !object::enumerable(property)
				|| object::property_index(property) != u32::MAX
			{
				state.edges[CURSOR] = object::next_property(property);
			} else if builder == Id::NONE {
				state.edges[BUILDER] =
					text::copy_name(heap, object::property_name(property))?;
			} else if let text::Build::Done(key) = text::step(heap, builder)? {
				array::append(heap, result, Some(text::operand(key)))?;
				state.edges[BUILDER] = Id::NONE;
				state.edges[CURSOR] = object::next_property(property);
			}
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(None)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	is(state.edges[RESULT], Kind::Array)
		&& (state.edges[OWNER] == Id::NONE
			|| object::from_id(heap, state.edges[OWNER]).is_some())
		&& match state.data[0] {
			ARRAY_INDICES => {
				is(state.edges[OWNER], Kind::Array)
					&& optional(state.edges[CURSOR], Kind::ArrayItem)
			}
			STRING_INDICES => {
				state.edges[CURSOR] == Id::NONE
					&& state.word(INDEX) <= state.word(STRING_LENGTH)
			}
			OBJECT_INDICES | OTHER_KEYS => {
				optional(state.edges[CURSOR], Kind::Property)
			}
			_ => false,
		}
		&& (state.edges[LOWEST] == Id::NONE
			|| state.data[0] == OBJECT_INDICES
				&& is(state.edges[LOWEST], Kind::Property)
				&& object::property_index(heap.read(state.edges[LOWEST]))
					!= u32::MAX)
		&& (state.edges[BUILDER] == Id::NONE
			|| state.data[0] == OTHER_KEYS
				&& is(state.edges[CURSOR], Kind::Property)
				&& is(state.edges[BUILDER], Kind::TextBuilder))
}
