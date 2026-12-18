use crate::heap::{Heap, Id, Kind, Record};
use crate::string_normalize::{self, Form};
use crate::{MemoryError, Value, intrinsic, text};

const INPUT: usize = 0;
const SECOND: usize = 1;
const LEFT_STATE: usize = 2;
const RIGHT_STATE: usize = 3;

const PHASE: usize = 0;
const LEFT_OFFSET: usize = 1;
const RIGHT_OFFSET: usize = 2;
const LEFT_REMAINING: usize = 8;
const RIGHT_REMAINING: usize = 12;

const RECEIVER: u8 = 0;
const CONVERT_THAT: u8 = 1;
const START_LEFT: u8 = 2;
const STEP_LEFT: u8 = 3;
const START_RIGHT: u8 = 4;
const STEP_RIGHT: u8 = 5;
const COMPARE: u8 = 6;

pub(crate) enum Step {
	Convert(Record),
	Pending,
	Done(Record),
}

fn number(value: f64) -> Record {
	let mut result = Record::new(Kind::Operand);
	Value::Number(value).encode(&mut result);
	result
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::StringCompare);
	state.edges[INPUT] = receiver;
	state.edges[SECOND] = arguments;
	state.data[PHASE] = RECEIVER;
	let value = heap.read(receiver);
	if value.data[0] == intrinsic::TEXT {
		state.edges[INPUT] = value.edges[1];
		state.data[PHASE] = CONVERT_THAT;
	}
	heap.allocate(state)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, string: Id) {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		RECEIVER => {
			state.edges[INPUT] = string;
			state.data[PHASE] = CONVERT_THAT;
		}
		CONVERT_THAT => {
			state.edges[SECOND] = string;
			state.data[PHASE] = START_LEFT;
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		RECEIVER => Ok(Step::Convert(heap.read(state.edges[INPUT]))),
		CONVERT_THAT => {
			let argument = state.edges[SECOND];
			if argument == Id::NONE {
				let undefined = text::ascii(heap, "undefined")?;
				state.edges[SECOND] = undefined;
				state.data[PHASE] = START_LEFT;
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			let value = heap.read(argument);
			if value.data[0] == intrinsic::TEXT {
				state.edges[SECOND] = value.edges[1];
				state.data[PHASE] = START_LEFT;
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			let mut converted = value;
			converted.edges[0] = Id::NONE;
			Ok(Step::Convert(converted))
		}
		START_LEFT => {
			let left = string_normalize::start_text(
				heap,
				state.edges[INPUT],
				Form::Nfd,
			)?;
			state.edges[LEFT_STATE] = left;
			state.data[PHASE] = STEP_LEFT;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		STEP_LEFT => {
			let inner = state.edges[LEFT_STATE];
			match string_normalize::step(heap, inner)? {
				string_normalize::Step::Pending => Ok(Step::Pending),
				string_normalize::Step::Done(value) => {
					state.edges[INPUT] = value.edges[1];
					state.edges[LEFT_STATE] = Id::NONE;
					state.data[PHASE] = START_RIGHT;
					heap.write(id, state);
					Ok(Step::Pending)
				}
				string_normalize::Step::Convert(_)
				| string_normalize::Step::Range => unreachable!(),
			}
		}
		START_RIGHT => {
			let right = string_normalize::start_text(
				heap,
				state.edges[SECOND],
				Form::Nfd,
			)?;
			state.edges[RIGHT_STATE] = right;
			state.data[PHASE] = STEP_RIGHT;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		STEP_RIGHT => {
			let inner = state.edges[RIGHT_STATE];
			match string_normalize::step(heap, inner)? {
				string_normalize::Step::Pending => Ok(Step::Pending),
				string_normalize::Step::Done(value) => {
					let left = heap.read(state.edges[INPUT]);
					let right = heap.read(value.edges[1]);
					state.edges[SECOND] = value.edges[1];
					state.edges[LEFT_STATE] = left.edges[0];
					state.edges[RIGHT_STATE] = right.edges[0];
					state.set_word(LEFT_REMAINING, left.word(0));
					state.set_word(RIGHT_REMAINING, right.word(0));
					state.data[LEFT_OFFSET] = 0;
					state.data[RIGHT_OFFSET] = 0;
					state.data[PHASE] = COMPARE;
					heap.write(id, state);
					Ok(Step::Pending)
				}
				string_normalize::Step::Convert(_)
				| string_normalize::Step::Range => unreachable!(),
			}
		}
		COMPARE => {
			let left_remaining = state.word(LEFT_REMAINING);
			let right_remaining = state.word(RIGHT_REMAINING);
			if left_remaining == 0 || right_remaining == 0 {
				let result = if left_remaining == 0 && right_remaining == 0 {
					0.0
				} else if left_remaining == 0 {
					-1.0
				} else {
					1.0
				};
				return Ok(Step::Done(number(result)));
			}
			let (left_point, left_next, left_offset) = text::read_point(
				heap,
				state.edges[LEFT_STATE],
				state.data[LEFT_OFFSET],
			);
			let (right_point, right_next, right_offset) = text::read_point(
				heap,
				state.edges[RIGHT_STATE],
				state.data[RIGHT_OFFSET],
			);
			let left_used = if left_point > 0xffff { 2 } else { 1 };
			let right_used = if right_point > 0xffff { 2 } else { 1 };
			state.edges[LEFT_STATE] = left_next;
			state.edges[RIGHT_STATE] = right_next;
			state.data[LEFT_OFFSET] = left_offset;
			state.data[RIGHT_OFFSET] = right_offset;
			state.set_word(LEFT_REMAINING, left_remaining - left_used);
			state.set_word(RIGHT_REMAINING, right_remaining - right_used);
			let result = if left_point < right_point {
				Some(-1.0)
			} else if left_point > right_point {
				Some(1.0)
			} else {
				None
			};
			if let Some(result) = result {
				return Ok(Step::Done(number(result)));
			}
			heap.write(id, state);
			Ok(Step::Pending)
		}
		_ => unreachable!(),
	}
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let phase = state.data[PHASE];
	match phase {
		RECEIVER => {
			is(state.edges[INPUT], Kind::Operand)
				&& optional(state.edges[SECOND], Kind::Operand)
		}
		CONVERT_THAT => {
			is(state.edges[INPUT], Kind::Text)
				&& optional(state.edges[SECOND], Kind::Operand)
		}
		START_LEFT => {
			is(state.edges[INPUT], Kind::Text)
				&& is(state.edges[SECOND], Kind::Text)
		}
		STEP_LEFT => {
			is(state.edges[INPUT], Kind::Text)
				&& is(state.edges[SECOND], Kind::Text)
				&& is(state.edges[LEFT_STATE], Kind::StringNormalize)
		}
		START_RIGHT => {
			is(state.edges[INPUT], Kind::Text)
				&& is(state.edges[SECOND], Kind::Text)
		}
		STEP_RIGHT => {
			is(state.edges[INPUT], Kind::Text)
				&& is(state.edges[SECOND], Kind::Text)
				&& is(state.edges[RIGHT_STATE], Kind::StringNormalize)
		}
		COMPARE => {
			crate::syntax::valid_cursor(
				heap,
				state.edges[LEFT_STATE],
				state.data[LEFT_OFFSET],
			) && crate::syntax::valid_cursor(
				heap,
				state.edges[RIGHT_STATE],
				state.data[RIGHT_OFFSET],
			)
		}
		_ => false,
	}
}
