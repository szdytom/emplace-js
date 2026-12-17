use crate::apply_arguments::{Request, to_length};
use crate::array_output::MAX_LENGTH;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, intrinsic, object};

const RECEIVER: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;
const CURSOR: usize = 3;

const PHASE: usize = 0;
const LENGTH: usize = 8;
const COUNT: usize = 16;

const COUNT_ARGUMENTS: u8 = 0;
const GET_LENGTH: u8 = 1;
const CONVERT_LENGTH: u8 = 2;
const SET_ELEMENT: u8 = 3;
const SET_LENGTH: u8 = 4;
const DONE: u8 = 5;
const INVALID: u8 = 6;

pub(crate) enum Step {
	Pending,
	Request(Request),
	TypeError,
	Done(Record),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut receiver: Record,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let slots = object::wrapper_slots(heap, receiver);
	heap.require(3 + slots)?;
	if slots != 0 {
		receiver = object::wrap(heap, Some(receiver))?;
	}
	receiver.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut receiver);
	let mut state = Record::new(Kind::ArrayPush);
	state.edges[RECEIVER] = heap.allocate(receiver)?;
	state.edges[ARGUMENTS] = arguments;
	state.edges[CURSOR] = arguments;
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Step {
	let state = heap.read(id);
	let receiver = heap.read(state.edges[RECEIVER]);
	match state.data[PHASE] {
		COUNT_ARGUMENTS => {
			let mut state = state;
			let cursor = state.edges[CURSOR];
			if cursor == Id::NONE {
				state.data[PHASE] = GET_LENGTH;
				heap.write(id, state);
				return Step::Pending;
			}
			let next = heap
				.get(cursor)
				.map_or(Id::NONE, |argument| argument.edges[0]);
			state.set_number(COUNT, state.number(COUNT) + 1);
			state.edges[CURSOR] = next;
			if next == Id::NONE {
				state.data[PHASE] = GET_LENGTH;
			}
			heap.write(id, state);
			Step::Pending
		}
		GET_LENGTH => Step::Request(Request::Length(receiver)),
		CONVERT_LENGTH => {
			Step::Request(Request::Number(heap.read(state.edges[VALUE])))
		}
		SET_ELEMENT => {
			let cursor = state.edges[ARGUMENTS];
			if cursor == Id::NONE {
				let mut state = state;
				state.data[PHASE] = SET_LENGTH;
				heap.write(id, state);
				return Step::Pending;
			}
			Step::Request(Request::SetElement {
				receiver,
				index: state.number(LENGTH),
				value: heap
					.get(cursor)
					.unwrap_or_else(|| Record::new(Kind::Operand)),
			})
		}
		SET_LENGTH => Step::Request(Request::SetLength {
			receiver,
			length: state.number(LENGTH),
		}),
		DONE => {
			let mut value = Record::new(Kind::Operand);
			Value::Number(state.number(LENGTH) as f64).encode(&mut value);
			Step::Done(value)
		}
		INVALID => Step::TypeError,
		_ => unreachable!(),
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	let phase = state.data[PHASE];
	state.data[PHASE] = match phase {
		GET_LENGTH => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			state.edges[VALUE] = slot;
			CONVERT_LENGTH
		}
		CONVERT_LENGTH => {
			let length = to_length(Value::decode(&value).unwrap().numeric());
			let count = state.number(COUNT);
			state.edges[VALUE] = Id::NONE;
			state.set_number(LENGTH, length);
			if length.saturating_add(count) > MAX_LENGTH {
				INVALID
			} else if state.edges[ARGUMENTS] == Id::NONE {
				SET_LENGTH
			} else {
				SET_ELEMENT
			}
		}
		SET_ELEMENT => {
			let cursor = state.edges[ARGUMENTS];
			let next = heap
				.get(cursor)
				.map_or(Id::NONE, |argument| argument.edges[0]);
			state.edges[ARGUMENTS] = next;
			state.set_number(LENGTH, state.number(LENGTH) + 1);
			if next == Id::NONE {
				SET_LENGTH
			} else {
				SET_ELEMENT
			}
		}
		SET_LENGTH => DONE,
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id| id == Id::NONE || is(id, Kind::Operand);
	let phase = state.data[PHASE];
	let length = state.number(LENGTH);
	let count = state.number(COUNT);
	phase <= INVALID
		&& heap.get(state.edges[RECEIVER]).is_some_and(|receiver| {
			receiver.kind == Kind::Operand && !coercion::is_primitive(receiver)
		})
		&& optional(state.edges[ARGUMENTS])
		&& optional(state.edges[VALUE])
		&& optional(state.edges[CURSOR])
		&& state.edges[4] == Id::NONE
		&& length <= MAX_LENGTH
		&& count <= u64::from(heap.end())
		&& match phase {
			COUNT_ARGUMENTS => state.edges[VALUE] == Id::NONE && length == 0,
			GET_LENGTH => {
				state.edges[VALUE] == Id::NONE
					&& state.edges[CURSOR] == Id::NONE
					&& length == 0
			}
			CONVERT_LENGTH => {
				is(state.edges[VALUE], Kind::Operand)
					&& state.edges[CURSOR] == Id::NONE
					&& length == 0
			}
			SET_ELEMENT => {
				state.edges[VALUE] == Id::NONE
					&& state.edges[CURSOR] == Id::NONE
			}
			SET_LENGTH => {
				state.edges[ARGUMENTS] == Id::NONE
					&& state.edges[VALUE] == Id::NONE
					&& state.edges[CURSOR] == Id::NONE
			}
			DONE => {
				state.edges[ARGUMENTS] == Id::NONE
					&& state.edges[VALUE] == Id::NONE
					&& state.edges[CURSOR] == Id::NONE
			}
			INVALID => {
				state.edges[VALUE] == Id::NONE
					&& state.edges[CURSOR] == Id::NONE
			}
			_ => false,
		}
}
