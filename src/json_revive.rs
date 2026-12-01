use crate::apply_arguments::Request;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, coercion, intrinsic, linking, object,
	property_keys, text,
};

const CALLBACK: usize = 0;
const FRAME: usize = 1;
const RESULT: usize = 2;
const PARENT: usize = 0;
const HOLDER: usize = 1;
const KEY: usize = 2;
const VALUE: usize = 3;
const CURSOR: usize = 4;
const INDEX: usize = 4;
const LENGTH: usize = 8;

const READ: u8 = 0;
const INSPECT: u8 = 1;
const ENUMERATE: u8 = 2;
const ARRAY: u8 = 3;
const OBJECT: u8 = 4;
const CALL: u8 = 5;
const APPLY: u8 = 6;

pub(crate) enum Step {
	Pending,
	Read(Request),
	Call {
		callback: Record,
		holder: Record,
		key: Record,
		value: Record,
	},
	Apply {
		holder: Record,
		key: Record,
		replacement: Record,
	},
	Done(Record),
}

fn push(
	heap: &mut Heap<'_>,
	parent: Id,
	holder: Id,
	key: Id,
) -> Result<Id, MemoryError> {
	let mut frame = Record::new(Kind::JsonReviveFrame);
	frame.edges[PARENT] = parent;
	frame.edges[HOLDER] = holder;
	frame.edges[KEY] = key;
	heap.allocate(frame)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	value: Record,
	callback: Id,
) -> Result<Id, MemoryError> {
	heap.require(7)?;
	let holder = object::wrap(heap, None)?;
	let key = text::ascii(heap, "")?;
	let name = linking::Name::from_text(heap, text::operand(key)).unwrap();
	object::set_property(heap, holder.edges[1], Id::NONE, name, value)?;
	let holder = heap.allocate(holder)?;
	let mut state = Record::new(Kind::JsonRevive);
	state.edges[CALLBACK] = callback;
	state.edges[FRAME] = push(heap, Id::NONE, holder, key)?;
	heap.allocate(state)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Id) -> Id {
	let mut state = heap.read(id);
	let frame = state.edges[FRAME];
	let mut entry = heap.read(frame);
	let mut operand = heap.read(value);
	let rest = operand.edges[0];
	match entry.data[0] {
		READ | CALL => {
			operand.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut operand);
			heap.write(value, operand);
			entry.edges[VALUE] = value;
			entry.data[0] = if entry.data[0] == READ {
				INSPECT
			} else {
				APPLY
			};
			heap.write(frame, entry);
		}
		APPLY => {
			state.edges[FRAME] = entry.edges[PARENT];
			heap.write(id, state);
		}
		_ => unreachable!(),
	}
	rest
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let current = state.edges[FRAME];
	let mut entry = heap.read(current);
	match entry.data[0] {
		READ => {
			return Ok(Step::Read(Request::Key {
				receiver: heap.read(entry.edges[HOLDER]),
				key: text::operand(entry.edges[KEY]),
			}));
		}
		INSPECT => {
			let value = heap.read(entry.edges[VALUE]);
			if value.data[0] == intrinsic::ARRAY {
				entry.set_word(LENGTH, array::length(heap, value.edges[1]));
				entry.data[0] = ARRAY;
			} else if coercion::is_primitive(value) {
				entry.data[0] = CALL;
			} else {
				entry.edges[CURSOR] = property_keys::start(
					heap,
					value,
					property_keys::Mode::Enumerable,
				)?;
				entry.data[0] = ENUMERATE;
			}
		}
		ENUMERATE => {
			let Some(keys) = property_keys::step(heap, entry.edges[CURSOR])?
			else {
				return Ok(Step::Pending);
			};
			entry.edges[CURSOR] = array::first_item(heap.read(keys.edges[1]));
			entry.data[0] = OBJECT;
		}
		ARRAY => {
			let index = entry.word(INDEX);
			if index == entry.word(LENGTH) {
				entry.data[0] = CALL;
			} else {
				heap.require(3)?;
				let mut key = Record::new(Kind::Operand);
				Value::Number(f64::from(index)).encode(&mut key);
				let key = text::primitive_text(heap, key)?.unwrap();
				state.edges[FRAME] =
					push(heap, current, entry.edges[VALUE], key)?;
				entry.set_word(INDEX, index + 1);
			}
		}
		OBJECT => {
			if let Some(item) = heap.get(entry.edges[CURSOR]) {
				let (next, _, key) = array::indexed_item(item);
				state.edges[FRAME] =
					push(heap, current, entry.edges[VALUE], key.edges[1])?;
				entry.edges[CURSOR] = next;
			} else {
				entry.data[0] = CALL;
			}
		}
		CALL => {
			return Ok(Step::Call {
				callback: heap.read(state.edges[CALLBACK]),
				holder: heap.read(entry.edges[HOLDER]),
				key: text::operand(entry.edges[KEY]),
				value: heap.read(entry.edges[VALUE]),
			});
		}
		APPLY => {
			let replacement = heap.read(entry.edges[VALUE]);
			if entry.edges[PARENT] == Id::NONE {
				return Ok(Step::Done(replacement));
			}
			return Ok(Step::Apply {
				holder: heap.read(entry.edges[HOLDER]),
				key: text::operand(entry.edges[KEY]),
				replacement,
			});
		}
		_ => unreachable!(),
	}
	heap.write(current, entry);
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	if record.kind == Kind::JsonRevive {
		return heap.get(record.edges[CALLBACK]).is_some_and(|entry| {
			entry.kind == Kind::Operand && intrinsic::callable(entry)
		}) && is(record.edges[FRAME], Kind::JsonReviveFrame)
			&& record.edges[RESULT..].iter().all(|&id| id == Id::NONE);
	}
	let cursor = record.edges[CURSOR];
	optional(record.edges[PARENT], Kind::JsonReviveFrame)
		&& is(record.edges[HOLDER], Kind::Operand)
		&& is(record.edges[KEY], Kind::Text)
		&& if record.data[0] == READ {
			record.edges[VALUE] == Id::NONE
		} else {
			is(record.edges[VALUE], Kind::Operand)
		}
		&& match record.data[0] {
			ENUMERATE => is(cursor, Kind::PropertyKeys),
			OBJECT => optional(cursor, Kind::ArrayItem),
			ARRAY => {
				cursor == Id::NONE && record.word(INDEX) <= record.word(LENGTH)
			}
			READ | INSPECT | CALL | APPLY => cursor == Id::NONE,
			_ => false,
		}
}
