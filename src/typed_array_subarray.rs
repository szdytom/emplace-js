use crate::apply_arguments::Request;
use crate::buffer;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, coercion, intrinsic, object, symbol, typed_array,
};

const VIEW: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;

const TRACK_LENGTH: usize = 1;
const LENGTH: usize = 4;
const START: usize = 8;
const COUNT: usize = 12;

const START_INDEX: u8 = 0;
const END_INDEX: u8 = 1;
const CONSTRUCTOR: u8 = 2;
const SPECIES: u8 = 3;
const DEFAULT: u8 = 4;
const CONSTRUCT: u8 = 5;
const DONE: u8 = 6;
const INVALID: u8 = 7;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Construct {
		function: Record,
		arguments: [Record; 3],
		count: usize,
	},
	Done(Record),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	view: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::TypedArraySubarray);
	state.edges[VIEW] = view;
	state.edges[ARGUMENTS] = arguments;
	state.set_word(LENGTH, buffer::element_count(heap, heap.read(view)));
	heap.allocate(state)
}

fn number(value: u32) -> Record {
	let mut operand = Record::new(Kind::Operand);
	Value::Number(f64::from(value)).encode(&mut operand);
	operand
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let view = state.edges[VIEW];
	let value = state.edges[VALUE];
	Ok(match state.data[0] {
		START_INDEX | END_INDEX => Step::Request(Request::Number(
			heap.get(state.edges[ARGUMENTS])
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		)),
		CONSTRUCTOR => Step::Request(Request::Named {
			receiver: buffer::operand(intrinsic::TYPED_ARRAY, view),
			name: "constructor",
		}),
		SPECIES => Step::Request(Request::Symbol {
			receiver: heap.read(value),
			index: symbol::SPECIES,
		}),
		DEFAULT => {
			let element = buffer::element_type(heap.read(view));
			let constructor = typed_array::constructor(heap, Some(element))?;
			state.edges[VALUE] =
				heap.allocate(object::from_id(heap, constructor).unwrap())?;
			state.data[0] = CONSTRUCT;
			heap.write(id, state);
			Step::Pending
		}
		CONSTRUCT => {
			let function = heap.read(value);
			let view = heap.read(view);
			if !intrinsic::constructable(heap, function) {
				return Ok(Step::TypeError);
			}
			let start = buffer::view_byte_offset(view)
				+ state.word(START) * buffer::element_type(view).bytes();
			Step::Construct {
				function,
				arguments: [
					buffer::operand(intrinsic::ARRAY_BUFFER, view.edges[0]),
					number(start),
					number(state.word(COUNT)),
				],
				count: if state.data[TRACK_LENGTH] != 0 { 2 } else { 3 },
			}
		}
		DONE => Step::Done(buffer::operand(intrinsic::TYPED_ARRAY, value)),
		INVALID => Step::TypeError,
		_ => unreachable!(),
	})
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

fn finish_range(state: &mut Record, end: u32) {
	state.set_word(COUNT, end.saturating_sub(state.word(START)));
	state.edges[ARGUMENTS] = Id::NONE;
	state.data[0] = CONSTRUCTOR;
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	let length = state.word(LENGTH);
	match state.data[0] {
		START_INDEX => {
			let number = Value::decode(&value).unwrap().numeric();
			state.set_word(START, coercion::relative_index(number, length));
			let end = heap
				.get(state.edges[ARGUMENTS])
				.map_or(Id::NONE, |argument| argument.edges[0]);
			if heap.get(end).is_none_or(undefined) {
				let view = heap.read(state.edges[VIEW]);
				state.data[TRACK_LENGTH] =
					u8::from(buffer::view_length_tracking(view));
				finish_range(&mut state, length);
			} else {
				state.edges[ARGUMENTS] = end;
				state.data[0] = END_INDEX;
			}
		}
		END_INDEX => {
			let number = Value::decode(&value).unwrap().numeric();
			finish_range(&mut state, coercion::relative_index(number, length));
		}
		CONSTRUCTOR if undefined(value) => state.data[0] = DEFAULT,
		CONSTRUCTOR if coercion::is_primitive(value) => state.data[0] = INVALID,
		CONSTRUCTOR => {
			state.edges[VALUE] = slot;
			state.data[0] = SPECIES;
		}
		SPECIES if object::is_nullish(value) => {
			state.edges[VALUE] = Id::NONE;
			state.data[0] = DEFAULT;
		}
		SPECIES => {
			state.edges[VALUE] = slot;
			state.data[0] = CONSTRUCT;
		}
		CONSTRUCT => {
			if typed_array::in_bounds_receiver(heap, value) {
				state = Record::new(Kind::TypedArraySubarray);
				state.edges[VALUE] = value.edges[1];
				state.data[0] = DONE;
			} else {
				state.edges[VALUE] = Id::NONE;
				state.data[0] = INVALID;
			}
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let phase = state.data[0];
	let argument = state.edges[ARGUMENTS];
	let value = state.edges[VALUE];
	if phase == DONE {
		return is(value, Kind::TypedArray)
			&& [state.edges[VIEW], argument, state.edges[3], state.edges[4]]
				.into_iter()
				.all(|id| id == Id::NONE);
	}
	phase <= INVALID
		&& is(state.edges[VIEW], Kind::TypedArray)
		&& state.edges[3..].iter().all(|&id| id == Id::NONE)
		&& state.data[TRACK_LENGTH] <= 1
		&& state.word(START) <= state.word(LENGTH)
		&& state.word(COUNT) <= state.word(LENGTH) - state.word(START)
		&& match phase {
			START_INDEX => argument == Id::NONE || is(argument, Kind::Operand),
			END_INDEX => is(argument, Kind::Operand),
			_ => argument == Id::NONE,
		}
		&& if matches!(phase, SPECIES | CONSTRUCT) {
			is(value, Kind::Operand)
		} else {
			value == Id::NONE
		}
}
