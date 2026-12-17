use crate::apply_arguments::Request;
use crate::buffer;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic};

const CONSTRUCTOR: usize = 0;
const ARGUMENTS: usize = 1;
const TARGET: usize = 2;
const INPUT: usize = 3;
const CURSOR: usize = 4;

const PHASE: usize = 0;
const LENGTH: usize = 8;
const POSITION: usize = 16;
const NUMBER: usize = 24;

const COUNT: u8 = 0;
const CONSTRUCT: u8 = 1;
const CHECK: u8 = 2;
const ITEM: u8 = 3;
const WRITE: u8 = 4;
const DONE: u8 = 5;
const INVALID: u8 = 6;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Construct { function: Id, length: u64 },
	Done(Record),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	constructor: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::TypedArrayOf);
	state.edges[CONSTRUCTOR] = constructor;
	state.edges[ARGUMENTS] = arguments;
	state.edges[INPUT] = arguments;
	heap.allocate(state)
}

fn advance(state: &mut Record) {
	let position = state.number(POSITION) + 1;
	state.set_number(POSITION, position);
	state.data[PHASE] = if position == state.number(LENGTH) {
		DONE
	} else {
		ITEM
	};
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let outcome = match state.data[PHASE] {
		COUNT => {
			if let Some(argument) = heap.get(state.edges[INPUT]) {
				state.edges[INPUT] = argument.edges[0];
				state.set_number(LENGTH, state.number(LENGTH) + 1);
			} else {
				state.edges[INPUT] = state.edges[ARGUMENTS];
				state.data[PHASE] = CONSTRUCT;
			}
			Step::Pending
		}
		CONSTRUCT => {
			let constructor = state.edges[CONSTRUCTOR];
			let Some(function) = heap.get(constructor) else {
				return Ok(Step::TypeError);
			};
			if !intrinsic::constructable(heap, function) {
				return Ok(Step::TypeError);
			}
			Step::Construct {
				function: constructor,
				length: state.number(LENGTH),
			}
		}
		ITEM => {
			let Some(argument) = heap.get(state.edges[INPUT]) else {
				return Ok(Step::TypeError);
			};
			let view = heap.read(state.edges[TARGET]);
			Step::Request(if buffer::element_type(view).uses_bigint() {
				Request::BigInt(argument)
			} else {
				Request::Number(argument)
			})
		}
		WRITE => {
			let position = state.number(POSITION);
			let target = state.edges[TARGET];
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
			state.edges[TARGET],
		)),
		INVALID => Step::TypeError,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(outcome)
}

// Advance only after the call is installed, since allocation can trigger GC and retry.
pub(crate) fn constructed(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[PHASE] = CHECK;
	heap.write(id, state);
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	let rest = value.edges[0];
	match state.data[PHASE] {
		CHECK => {
			if !crate::typed_array::in_bounds_receiver(heap, value)
				|| u64::from(buffer::element_count(
					heap,
					heap.read(value.edges[1]),
				)) < state.number(LENGTH)
			{
				state.data[PHASE] = INVALID;
			} else {
				state.edges[TARGET] = value.edges[1];
				state.data[PHASE] = if state.number(LENGTH) == 0 {
					DONE
				} else {
					ITEM
				};
			}
		}
		ITEM => {
			let input = state.edges[INPUT];
			state.edges[INPUT] = heap
				.get(input)
				.map_or(Id::NONE, |argument| argument.edges[0]);
			state.set_number(NUMBER, buffer::converted_bits(heap, value));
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
	let constructor = state.edges[CONSTRUCTOR];
	let arguments = state.edges[ARGUMENTS];
	let target = state.edges[TARGET];
	let input = state.edges[INPUT];
	let cursor = state.edges[CURSOR];
	let length = state.number(LENGTH);
	let position = state.number(POSITION);
	phase <= INVALID
		&& length <= u64::from(u32::MAX)
		&& position <= length
		&& optional(constructor, Kind::Operand)
		&& optional(arguments, Kind::Operand)
		&& matches!(
			phase,
			COUNT | CONSTRUCT | CHECK | ITEM | WRITE | DONE | INVALID
		)
		&& match phase {
			COUNT => {
				optional(input, Kind::Operand)
					&& target == Id::NONE
					&& cursor == Id::NONE
					&& position == 0
			}
			CONSTRUCT | CHECK => {
				input == arguments
					&& target == Id::NONE
					&& cursor == Id::NONE
					&& position == 0
			}
			ITEM => {
				is(target, Kind::TypedArray)
					&& is(input, Kind::Operand)
					&& cursor == Id::NONE
					&& position < length
			}
			WRITE => {
				is(target, Kind::TypedArray)
					&& optional(input, Kind::Operand)
					&& optional(cursor, Kind::ByteAccess)
					&& position < length
			}
			DONE => {
				is(target, Kind::TypedArray)
					&& input == Id::NONE
					&& cursor == Id::NONE
					&& position == length
			}
			INVALID => {
				input == arguments
					&& target == Id::NONE
					&& cursor == Id::NONE
					&& position == 0
			}
			_ => false,
		}
}
