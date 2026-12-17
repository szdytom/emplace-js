use crate::apply_arguments::{Request, to_length};
use crate::array;
use crate::buffer;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, object, symbol};

const CONSTRUCTOR: usize = 0;
const ARGUMENTS: usize = 1;
const SOURCE: usize = 2;
const INPUT: usize = 3;
const CURSOR: usize = 4;

const PHASE: usize = 0;
const MODE: usize = 1;
const MAPPING: usize = 2;
const LENGTH: usize = 8;
const POSITION: usize = 16;
const NUMBER: usize = 24;

const MAX_LENGTH: u64 = 9_007_199_254_740_991;

const VALIDATE: u8 = 0;
const GET_ITERATOR: u8 = 1;
const TO_OBJECT: u8 = 2;
const ITERABLE_START: u8 = 3;
const COLLECT: u8 = 4;
const GET_LENGTH: u8 = 5;
const CONVERT_LENGTH: u8 = 6;
const CONSTRUCT: u8 = 7;
const CHECK: u8 = 8;
const READ: u8 = 9;
const MAP: u8 = 10;
const CONVERT: u8 = 11;
const WRITE: u8 = 12;
const DONE: u8 = 13;
const INVALID: u8 = 14;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Collect(Id),
	Construct {
		function: Id,
		length: u64,
	},
	Map {
		function: Id,
		receiver: Id,
		value: Id,
		index: u64,
	},
	Done(Record),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	constructor: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::TypedArrayFrom);
	state.edges[CONSTRUCTOR] = constructor;
	state.edges[ARGUMENTS] = arguments;
	state.edges[SOURCE] = arguments;
	heap.allocate(state)
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

fn argument(heap: &Heap<'_>, head: Id, offset: usize) -> Option<Id> {
	let mut id = head;
	for _ in 0..offset {
		id = heap.get(id)?.edges[0];
	}
	heap.get(id).map(|_| id)
}

fn finish(state: &mut Record, target: Id) {
	*state = Record::new(Kind::TypedArrayFrom);
	state.data[PHASE] = DONE;
	state.edges[CONSTRUCTOR] = target;
}

fn advance(state: &mut Record) {
	let position = state.number(POSITION) + 1;
	let target = state.edges[CONSTRUCTOR];
	state.set_number(POSITION, position);
	if position == state.number(LENGTH) {
		finish(state, target);
	} else {
		state.data[PHASE] = READ;
	}
}

fn invalid(state: &mut Record) -> Step {
	state.data[PHASE] = INVALID;
	state.edges[INPUT] = Id::NONE;
	state.edges[CURSOR] = Id::NONE;
	Step::TypeError
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let outcome = match state.data[PHASE] {
		VALIDATE => {
			let constructor = state.edges[CONSTRUCTOR];
			let Some(function) = heap.get(constructor) else {
				return Ok(invalid(&mut state));
			};
			if !intrinsic::constructable(heap, function) {
				return Ok(invalid(&mut state));
			}
			if let Some(mapfn) = argument(heap, state.edges[ARGUMENTS], 1) {
				let value = heap.read(mapfn);
				if !undefined(value) {
					if !intrinsic::callable(value) {
						return Ok(invalid(&mut state));
					}
					state.data[MAPPING] = 1;
				}
			}
			if state.edges[SOURCE] == Id::NONE {
				return Ok(invalid(&mut state));
			}
			let source = heap.read(state.edges[SOURCE]);
			if object::is_nullish(source) {
				return Ok(invalid(&mut state));
			}
			state.data[PHASE] = GET_ITERATOR;
			Step::Pending
		}
		GET_ITERATOR => Step::Request(Request::Symbol {
			receiver: heap.read(state.edges[SOURCE]),
			index: symbol::ITERATOR,
		}),
		TO_OBJECT => {
			let source = heap.read(state.edges[SOURCE]);
			if crate::coercion::is_primitive(source) {
				let slots = object::wrapper_slots(heap, source);
				heap.require(1 + slots)?;
				let mut wrapped = object::wrap(heap, Some(source))?;
				wrapped.edges[0] = Id::NONE;
				intrinsic::detach_receiver(&mut wrapped);
				state.edges[SOURCE] = heap.allocate(wrapped)?;
			}
			state.data[PHASE] = GET_LENGTH;
			Step::Pending
		}
		ITERABLE_START => {
			let spread = array::start_spread_with_method(
				heap,
				state.edges[SOURCE],
				state.edges[INPUT],
			)?;
			state.edges[INPUT] = spread;
			state.data[PHASE] = COLLECT;
			Step::Pending
		}
		COLLECT => Step::Collect(state.edges[INPUT]),
		GET_LENGTH => {
			Step::Request(Request::Length(heap.read(state.edges[SOURCE])))
		}
		CONVERT_LENGTH => {
			Step::Request(Request::Number(heap.read(state.edges[INPUT])))
		}
		CONSTRUCT => {
			let constructor = state.edges[CONSTRUCTOR];
			let Some(function) = heap.get(constructor) else {
				return Ok(invalid(&mut state));
			};
			if !intrinsic::constructable(heap, function) {
				return Ok(invalid(&mut state));
			}
			Step::Construct {
				function: constructor,
				length: state.number(LENGTH),
			}
		}
		READ if state.data[MODE] != 0 => {
			let Some(item) = heap.get(state.edges[INPUT]) else {
				return Ok(invalid(&mut state));
			};
			let (next, _, mut value) = array::indexed_item(item);
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			state.edges[INPUT] = next;
			state.edges[CURSOR] = heap.allocate(value)?;
			state.data[PHASE] = if state.data[MAPPING] != 0 {
				MAP
			} else {
				CONVERT
			};
			Step::Pending
		}
		READ => Step::Request(Request::Element {
			receiver: heap.read(state.edges[SOURCE]),
			index: state.number(POSITION),
		}),
		MAP => {
			let Some(function) = argument(heap, state.edges[ARGUMENTS], 1)
			else {
				return Ok(invalid(&mut state));
			};
			let receiver = heap.get(function).map_or(Id::NONE, |f| f.edges[0]);
			Step::Map {
				function,
				receiver,
				value: state.edges[CURSOR],
				index: state.number(POSITION),
			}
		}
		CONVERT => {
			let value = heap.read(state.edges[CURSOR]);
			let target = heap.read(state.edges[CONSTRUCTOR]);
			Step::Request(if buffer::element_type(target).uses_bigint() {
				Request::BigInt(value)
			} else {
				Request::Number(value)
			})
		}
		WRITE => {
			let position = state.number(POSITION);
			let target = state.edges[CONSTRUCTOR];
			let cursor = state.edges[CURSOR];
			if cursor == Id::NONE {
				let mut key = Record::new(Kind::Operand);
				Value::Number(position as f64).encode(&mut key);
				let access = buffer::start_access(heap, target, key)?;
				let bits = state.number(NUMBER);
				if access == Id::NONE
					|| buffer::access_element(heap, access, Some(bits))?
						.is_some()
				{
					advance(&mut state);
				} else {
					state.edges[CURSOR] = access;
				}
			} else if buffer::access_element(
				heap,
				cursor,
				Some(state.number(NUMBER)),
			)?
			.is_some()
			{
				state.edges[CURSOR] = Id::NONE;
				advance(&mut state);
			}
			Step::Pending
		}
		DONE => Step::Done(buffer::operand(
			intrinsic::TYPED_ARRAY,
			state.edges[CONSTRUCTOR],
		)),
		INVALID => Step::TypeError,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(outcome)
}

pub(crate) fn constructed(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[PHASE] = CHECK;
	heap.write(id, state);
}

pub(crate) fn collected(heap: &mut Heap<'_>, id: Id, values: Id) {
	let mut state = heap.read(id);
	let values = heap.read(values);
	state.set_number(LENGTH, u64::from(values.word(0)));
	state.edges[INPUT] = array::first_item(values);
	state.data[MODE] = 1;
	state.data[PHASE] = CONSTRUCT;
	heap.write(id, state);
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	match state.data[PHASE] {
		GET_ITERATOR if object::is_nullish(value) => {
			state.edges[INPUT] = Id::NONE;
			state.data[MODE] = 0;
			state.data[PHASE] = TO_OBJECT;
		}
		GET_ITERATOR if intrinsic::callable(value) => {
			state.edges[INPUT] = slot;
			state.data[MODE] = 1;
			state.data[PHASE] = ITERABLE_START;
		}
		GET_ITERATOR => {
			state.data[PHASE] = INVALID;
		}
		GET_LENGTH => {
			state.edges[INPUT] = slot;
			state.data[PHASE] = CONVERT_LENGTH;
		}
		CONVERT_LENGTH => {
			state.set_number(
				LENGTH,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
			state.edges[INPUT] = Id::NONE;
			state.data[PHASE] = CONSTRUCT;
		}
		CHECK => {
			let length = state.number(LENGTH);
			if !crate::typed_array::in_bounds_receiver(heap, value)
				|| u64::from(buffer::element_count(
					heap,
					heap.read(value.edges[1]),
				)) < length
			{
				state.data[PHASE] = INVALID;
				state.edges[INPUT] = Id::NONE;
				state.edges[CURSOR] = Id::NONE;
			} else {
				let target = value.edges[1];
				if length == 0 {
					finish(&mut state, target);
				} else {
					state.edges[CONSTRUCTOR] = target;
					state.data[PHASE] = READ;
				}
			}
		}
		READ => {
			state.edges[CURSOR] = slot;
			state.data[PHASE] = if state.data[MAPPING] != 0 {
				MAP
			} else {
				CONVERT
			};
		}
		MAP => {
			state.edges[CURSOR] = slot;
			state.data[PHASE] = CONVERT;
		}
		CONVERT => {
			state.set_number(NUMBER, buffer::converted_bits(heap, value));
			state.edges[CURSOR] = Id::NONE;
			state.data[PHASE] = WRITE;
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let phase = state.data[PHASE];
	let mode = state.data[MODE];
	let mapping = state.data[MAPPING];
	let constructor = state.edges[CONSTRUCTOR];
	let arguments = state.edges[ARGUMENTS];
	let source = state.edges[SOURCE];
	let input = state.edges[INPUT];
	let cursor = state.edges[CURSOR];
	let length = state.number(LENGTH);
	let position = state.number(POSITION);
	if phase == DONE {
		return is(constructor, Kind::TypedArray)
			&& [arguments, source, input, cursor]
				.iter()
				.all(|&id| id == Id::NONE);
	}
	phase <= INVALID
		&& mode <= 1
		&& mapping <= 1
		&& length <= MAX_LENGTH
		&& position <= length
		&& match phase {
			VALIDATE => {
				optional(constructor, Kind::Operand)
					&& optional(arguments, Kind::Operand)
					&& source == arguments
					&& optional(source, Kind::Operand)
					&& input == Id::NONE
					&& cursor == Id::NONE
					&& position == 0
					&& length == 0
					&& mode == 0
			}
			GET_ITERATOR => {
				is(constructor, Kind::Operand)
					&& is(arguments, Kind::Operand)
					&& is(source, Kind::Operand)
					&& input == Id::NONE
					&& cursor == Id::NONE
					&& position == 0
					&& length == 0
					&& mode == 0
			}
			INVALID => {
				optional(constructor, Kind::Operand)
					&& optional(arguments, Kind::Operand)
					&& optional(source, Kind::Operand)
					&& input == Id::NONE
					&& cursor == Id::NONE
					&& position == 0
			}
			TO_OBJECT | GET_LENGTH => {
				is(constructor, Kind::Operand)
					&& is(arguments, Kind::Operand)
					&& is(source, Kind::Operand)
					&& input == Id::NONE
					&& cursor == Id::NONE
					&& position == 0
					&& length == 0
					&& mode == 0
			}
			CONVERT_LENGTH => {
				is(constructor, Kind::Operand)
					&& is(arguments, Kind::Operand)
					&& is(source, Kind::Operand)
					&& is(input, Kind::Operand)
					&& cursor == Id::NONE
					&& position == 0
					&& length == 0
					&& mode == 0
			}
			ITERABLE_START => {
				is(constructor, Kind::Operand)
					&& is(arguments, Kind::Operand)
					&& is(source, Kind::Operand)
					&& is(input, Kind::Operand)
					&& cursor == Id::NONE
					&& position == 0
					&& length == 0
					&& mode == 1
			}
			COLLECT => {
				is(constructor, Kind::Operand)
					&& is(arguments, Kind::Operand)
					&& is(source, Kind::Operand)
					&& is(input, Kind::ArraySpread)
					&& cursor == Id::NONE
					&& position == 0
					&& length == 0
					&& mode == 1
			}
			CONSTRUCT | CHECK => {
				is(constructor, Kind::Operand)
					&& is(arguments, Kind::Operand)
					&& is(source, Kind::Operand)
					&& if mode != 0 && length != 0 {
						is(input, Kind::ArrayItem)
					} else {
						input == Id::NONE
					}
					&& cursor == Id::NONE
					&& position == 0
			}
			READ => {
				is(constructor, Kind::TypedArray)
					&& is(arguments, Kind::Operand)
					&& is(source, Kind::Operand)
					&& cursor == Id::NONE
					&& length != 0
					&& position < length
					&& if mode == 0 {
						input == Id::NONE
					} else {
						is(input, Kind::ArrayItem)
					}
			}
			MAP | CONVERT => {
				is(constructor, Kind::TypedArray)
					&& is(arguments, Kind::Operand)
					&& is(source, Kind::Operand)
					&& is(cursor, Kind::Operand)
					&& length != 0
					&& position < length
					&& if mode == 0 {
						input == Id::NONE
					} else {
						optional(input, Kind::ArrayItem)
					}
			}
			WRITE => {
				is(constructor, Kind::TypedArray)
					&& is(arguments, Kind::Operand)
					&& is(source, Kind::Operand)
					&& optional(cursor, Kind::ByteAccess)
					&& length != 0
					&& position < length
					&& if mode == 0 {
						input == Id::NONE
					} else {
						optional(input, Kind::ArrayItem)
					}
			}
			_ => false,
		}
}
