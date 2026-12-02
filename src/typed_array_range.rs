use crate::apply_arguments::Request;
use crate::buffer::{self, PAGE, PagePosition};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, coercion, intrinsic, object, symbol, typed_array,
};

const VIEW: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;
const FROM: usize = 3;
const TO: usize = 4;

const TRACK_LENGTH: usize = 1;
const SLICE: usize = 2;
const OVERLAP: usize = 3;
const LENGTH: usize = 4;
const START: usize = 8;
const COUNT: usize = 12;
const POSITION: usize = 16;
const FROM_SKIP: usize = 20;
const TO_SKIP: usize = 24;
const FROM_OFFSET: usize = 28;
const TO_OFFSET: usize = 29;

const START_INDEX: u8 = 0;
const END_INDEX: u8 = 1;
const CONSTRUCTOR: u8 = 2;
const SPECIES: u8 = 3;
const DEFAULT: u8 = 4;
const CONSTRUCT: u8 = 5;
const CHECK_COPY: u8 = 6;
const SEEK: u8 = 7;
const COPY: u8 = 8;
const DONE: u8 = 9;
const INVALID: u8 = 10;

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
	slice: bool,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::TypedArrayRange);
	state.edges[VIEW] = view;
	state.edges[ARGUMENTS] = arguments;
	state.data[SLICE] = u8::from(slice);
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
			if !intrinsic::constructable(heap, function) {
				return Ok(Step::TypeError);
			}
			let length = number(state.word(COUNT));
			let (arguments, count) = if state.data[SLICE] != 0 {
				([length; 3], 1)
			} else {
				let view = heap.read(view);
				let start = buffer::view_byte_offset(view)
					+ state.word(START) * buffer::element_type(view).bytes();
				(
					[
						buffer::operand(intrinsic::ARRAY_BUFFER, view.edges[0]),
						number(start),
						length,
					],
					if state.data[TRACK_LENGTH] != 0 { 2 } else { 3 },
				)
			};
			Step::Construct {
				function,
				arguments,
				count,
			}
		}
		CHECK_COPY => {
			if !prepare_copy(heap, &mut state) {
				return Ok(Step::TypeError);
			}
			heap.write(id, state);
			Step::Pending
		}
		SEEK => {
			seek(heap, &mut state);
			heap.write(id, state);
			Step::Pending
		}
		COPY => {
			copy(heap, &mut state);
			heap.write(id, state);
			Step::Pending
		}
		DONE => Step::Done(buffer::operand(intrinsic::TYPED_ARRAY, value)),
		INVALID => Step::TypeError,
		_ => unreachable!(),
	})
}

fn prepare_copy(heap: &Heap<'_>, state: &mut Record) -> bool {
	let source = heap.read(state.edges[VIEW]);
	if !buffer::view_in_bounds(heap, source) {
		return false;
	}
	let count = state.word(COUNT).min(
		buffer::element_count(heap, source).saturating_sub(state.word(START)),
	);
	let result = state.edges[VALUE];
	if count == 0 {
		finish(state, result);
		return true;
	}
	let target = heap.read(result);
	let source_element = buffer::element_type(source);
	let target_element = buffer::element_type(target);
	let from = buffer::view_byte_offset(source)
		+ state.word(START) * source_element.bytes();
	let to = buffer::view_byte_offset(target);
	state.edges[FROM] = heap.read(source.edges[0]).edges[0];
	state.edges[TO] = heap.read(target.edges[0]).edges[0];
	state.set_word(COUNT, count);
	state.set_word(FROM_SKIP, from / PAGE);
	state.set_word(TO_SKIP, to / PAGE);
	state.data[FROM_OFFSET] = (from % PAGE) as u8;
	state.data[TO_OFFSET] = (to % PAGE) as u8;
	state.data[OVERLAP] = u8::from(
		source.edges[0] == target.edges[0]
			&& source_element == target_element
			&& from < to
			&& to - from < count * source_element.bytes(),
	);
	state.data[0] = SEEK;
	true
}

fn seek(heap: &Heap<'_>, state: &mut Record) {
	for (edge, offset) in [(FROM, FROM_SKIP), (TO, TO_SKIP)] {
		let remaining = state.word(offset);
		if remaining != 0 {
			state.edges[edge] = heap.read(state.edges[edge]).edges[0];
			state.set_word(offset, remaining - 1);
			return;
		}
	}
	state.data[0] = COPY;
}

fn copy(heap: &mut Heap<'_>, state: &mut Record) {
	let mut from = PagePosition {
		page: state.edges[FROM],
		offset: state.data[FROM_OFFSET],
	};
	let mut to = PagePosition {
		page: state.edges[TO],
		offset: state.data[TO_OFFSET],
	};
	let source = buffer::element_type(heap.read(state.edges[VIEW]));
	let result = state.edges[VALUE];
	let target = buffer::element_type(heap.read(result));
	let position = state.word(POSITION);
	let count = state.word(COUNT);
	let batch = if state.data[OVERLAP] != 0 {
		1
	} else {
		count - position
	};
	let copied =
		buffer::copy_elements(heap, &mut from, &mut to, source, target, batch);
	let next = position + copied;
	if next == count {
		finish(state, result);
	} else {
		state.set_word(POSITION, next);
		state.edges[FROM] = from.page;
		state.edges[TO] = to.page;
		state.data[FROM_OFFSET] = from.offset;
		state.data[TO_OFFSET] = to.offset;
	}
}

fn finish(state: &mut Record, result: Id) {
	*state = Record::new(Kind::TypedArrayRange);
	state.edges[VALUE] = result;
	state.data[0] = DONE;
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
				state.data[TRACK_LENGTH] = u8::from(
					state.data[SLICE] == 0
						&& buffer::view_length_tracking(view),
				);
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
			let slice = state.data[SLICE] != 0;
			let result = value.edges[1];
			if !typed_array::in_bounds_receiver(heap, value)
				|| !typed_array::same_content_type(
					heap.read(state.edges[VIEW]),
					heap.read(result),
				)
				|| slice
					&& buffer::element_count(heap, heap.read(result))
						< state.word(COUNT)
			{
				state.edges[VALUE] = Id::NONE;
				state.data[0] = INVALID;
			} else if slice && state.word(COUNT) != 0 {
				state.edges[VALUE] = result;
				state.data[0] = CHECK_COPY;
			} else {
				finish(&mut state, result);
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
	let source = state.edges[VIEW];
	if phase == DONE {
		return is(value, Kind::TypedArray)
			&& [state.edges[VIEW], argument, state.edges[3], state.edges[4]]
				.into_iter()
				.all(|id| id == Id::NONE);
	}
	phase <= INVALID
		&& is(source, Kind::TypedArray)
		&& state.data[SLICE] <= 1
		&& state.data[OVERLAP] <= 1
		&& state.data[TRACK_LENGTH] <= 1
		&& (state.data[SLICE] == 0 || state.data[TRACK_LENGTH] == 0)
		&& state.word(START) <= state.word(LENGTH)
		&& state.word(COUNT) <= state.word(LENGTH) - state.word(START)
		&& if matches!(phase, SEEK | COPY) {
			state.data[SLICE] == 1
				&& state.word(POSITION) < state.word(COUNT)
				&& is(value, Kind::TypedArray)
				&& is(state.edges[FROM], Kind::Bytes)
				&& is(state.edges[TO], Kind::Bytes)
				&& buffer::valid_page_offset(
					heap.read(source),
					state.data[FROM_OFFSET],
				)
				&& buffer::valid_page_offset(
					heap.read(value),
					state.data[TO_OFFSET],
				)
				&& (phase == SEEK
					|| state.word(FROM_SKIP) == 0 && state.word(TO_SKIP) == 0)
				&& state.word(FROM_SKIP) < heap.end()
				&& state.word(TO_SKIP) < heap.end()
		} else {
			state.edges[FROM] == Id::NONE
				&& state.edges[TO] == Id::NONE
				&& state.word(POSITION) == 0
		}
		&& match phase {
			START_INDEX => argument == Id::NONE || is(argument, Kind::Operand),
			END_INDEX => is(argument, Kind::Operand),
			_ => argument == Id::NONE,
		}
		&& match phase {
			SPECIES | CONSTRUCT => is(value, Kind::Operand),
			CHECK_COPY | SEEK | COPY => {
				state.data[SLICE] == 1
					&& state.word(COUNT) != 0
					&& is(value, Kind::TypedArray)
			}
			_ => value == Id::NONE,
		}
}
