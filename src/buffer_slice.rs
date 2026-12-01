use crate::apply_arguments::Request;
use crate::buffer::{self, PAGE};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, ARRAY_BUFFER};
use crate::{MemoryError, Value, coercion, object, symbol};

const SOURCE: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;
const FROM: usize = 3;
const TO: usize = 4;

const LENGTH: usize = 4;
const START: usize = 8;
const RESULT_LENGTH: usize = 12;
const REMAINING: usize = 16;
const SKIP_PAGES: usize = 20;
const FROM_OFFSET: usize = 24;
const TO_OFFSET: usize = 25;

const START_INDEX: u8 = 0;
const END_INDEX: u8 = 1;
const CONSTRUCTOR: u8 = 2;
const SPECIES: u8 = 3;
const CONSTRUCT: u8 = 4;
const ALLOCATE: u8 = 5;
const CHECK: u8 = 6;
const COPY: u8 = 7;
const DONE: u8 = 8;
const INVALID: u8 = 9;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Construct { function: Record, length: u32 },
	Done(Record),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	source: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::BufferSlice);
	state.edges[SOURCE] = source;
	state.edges[ARGUMENTS] = arguments;
	state.set_word(LENGTH, buffer::byte_length(heap.read(source)));
	heap.allocate(state)
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

fn bound(value: Record, length: u32) -> u32 {
	let number = Value::decode(&value).unwrap().numeric();
	let number = if number.is_nan() {
		0.0
	} else {
		libm::trunc(number)
	};
	let length = f64::from(length);
	let number = if number < 0.0 {
		length + number
	} else {
		number
	};
	number.clamp(0.0, length) as u32
}

fn finish_range(state: &mut Record, end: u32) {
	state.set_word(RESULT_LENGTH, end.saturating_sub(state.word(START)));
	state.edges[ARGUMENTS] = Id::NONE;
	state.data[0] = CONSTRUCTOR;
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, input: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(input);
	let rest = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(input, value);
	let length = state.word(LENGTH);
	match state.data[0] {
		START_INDEX => {
			state.set_word(START, bound(value, length));
			state.edges[ARGUMENTS] = heap
				.get(state.edges[ARGUMENTS])
				.map_or(Id::NONE, |argument| argument.edges[0]);
			if heap.get(state.edges[ARGUMENTS]).is_none_or(undefined) {
				finish_range(&mut state, length);
			} else {
				state.data[0] = END_INDEX;
			}
		}
		END_INDEX => finish_range(&mut state, bound(value, length)),
		CONSTRUCTOR if undefined(value) => state.data[0] = ALLOCATE,
		CONSTRUCTOR if coercion::is_primitive(value) => state.data[0] = INVALID,
		CONSTRUCTOR => {
			state.edges[VALUE] = input;
			state.data[0] = SPECIES;
		}
		SPECIES if object::is_nullish(value) => {
			state.edges[VALUE] = Id::NONE;
			state.data[0] = ALLOCATE;
		}
		SPECIES => {
			state.edges[VALUE] = input;
			state.data[0] = CONSTRUCT;
		}
		CONSTRUCT => {
			if value.data[0] == ARRAY_BUFFER {
				state.edges[VALUE] = value.edges[1];
				state.data[0] = CHECK;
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

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let source = state.edges[SOURCE];
	let result = state.edges[VALUE];
	let length = state.word(RESULT_LENGTH);
	let start = state.word(START);
	Ok(match state.data[0] {
		START_INDEX | END_INDEX => Step::Request(Request::Number(
			heap.get(state.edges[ARGUMENTS])
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		)),
		CONSTRUCTOR => Step::Request(Request::Named {
			receiver: buffer::operand(ARRAY_BUFFER, source),
			name: "constructor",
		}),
		SPECIES => Step::Request(Request::Symbol {
			receiver: heap.read(result),
			index: symbol::SPECIES,
		}),
		CONSTRUCT => {
			let function = heap.read(result);
			if intrinsic::constructable(heap, function) {
				Step::Construct { function, length }
			} else {
				Step::TypeError
			}
		}
		ALLOCATE => {
			let builder = state.edges[FROM];
			if builder == Id::NONE {
				state.edges[FROM] =
					buffer::start(heap, length, None, None, None)?;
				heap.write(id, state);
			} else if let Some(result) = buffer::step(heap, builder)? {
				state.edges[VALUE] = result.edges[1];
				state.edges[FROM] = Id::NONE;
				state.data[0] = CHECK;
				heap.write(id, state);
			}
			Step::Pending
		}
		CHECK => {
			let original = heap.read(source);
			let target = heap.read(result);
			if source == result
				|| buffer::detached(original)
				|| buffer::detached(target)
				|| buffer::byte_length(target) < length
			{
				return Ok(Step::TypeError);
			}
			let count =
				length.min(buffer::byte_length(original).saturating_sub(start));
			if count == 0 {
				return Ok(finish(heap, id, result));
			}
			state.edges[FROM] = original.edges[0];
			state.edges[TO] = target.edges[0];
			state.set_word(SKIP_PAGES, start / PAGE);
			state.data[FROM_OFFSET] = (start % PAGE) as u8;
			state.set_word(REMAINING, count);
			state.data[0] = COPY;
			heap.write(id, state);
			Step::Pending
		}
		COPY => copy(heap, id, state),
		DONE => Step::Done(buffer::operand(ARRAY_BUFFER, result)),
		INVALID => Step::TypeError,
		_ => unreachable!(),
	})
}

fn copy(heap: &mut Heap<'_>, id: Id, mut state: Record) -> Step {
	let from = heap.read(state.edges[FROM]);
	let skip = state.word(SKIP_PAGES);
	if skip != 0 {
		state.edges[FROM] = from.edges[0];
		state.set_word(SKIP_PAGES, skip - 1);
	} else {
		let to_id = state.edges[TO];
		let mut to = heap.read(to_id);
		let first = u32::from(state.data[FROM_OFFSET]);
		let second = u32::from(state.data[TO_OFFSET]);
		let remaining = state.word(REMAINING);
		let width = remaining.min(PAGE - first).min(PAGE - second);
		to.data[second as usize..(second + width) as usize].copy_from_slice(
			&from.data[first as usize..(first + width) as usize],
		);
		heap.write(to_id, to);
		if width == remaining {
			return finish(heap, id, state.edges[VALUE]);
		}
		state.set_word(REMAINING, remaining - width);
		for (edge, offset, end, next) in [
			(FROM, FROM_OFFSET, first + width, from.edges[0]),
			(TO, TO_OFFSET, second + width, to.edges[0]),
		] {
			if end == PAGE {
				state.edges[edge] = next;
			}
			state.data[offset] = (end % PAGE) as u8;
		}
	}
	heap.write(id, state);
	Step::Pending
}

fn finish(heap: &mut Heap<'_>, id: Id, result: Id) -> Step {
	let mut state = Record::new(Kind::BufferSlice);
	state.data[0] = DONE;
	state.edges[VALUE] = result;
	heap.write(id, state);
	Step::Done(buffer::operand(ARRAY_BUFFER, result))
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let phase = record.data[0];
	let result = record.edges[VALUE];
	let from = record.edges[FROM];
	let to = record.edges[TO];
	let argument = record.edges[ARGUMENTS];
	if phase == DONE {
		return is(result, Kind::ArrayBuffer)
			&& record.edges[SOURCE] == Id::NONE
			&& argument == Id::NONE
			&& from == Id::NONE
			&& to == Id::NONE;
	}
	is(record.edges[SOURCE], Kind::ArrayBuffer)
		&& record.word(START) <= record.word(LENGTH)
		&& record.word(RESULT_LENGTH)
			<= record.word(LENGTH) - record.word(START)
		&& match phase {
			START_INDEX => optional(argument, Kind::Operand),
			END_INDEX => is(argument, Kind::Operand),
			_ => argument == Id::NONE,
		}
		&& match phase {
			SPECIES | CONSTRUCT => is(result, Kind::Operand),
			CHECK | COPY => is(result, Kind::ArrayBuffer),
			_ => result == Id::NONE,
		}
		&& match phase {
			ALLOCATE => optional(from, Kind::BufferBuilder) && to == Id::NONE,
			COPY => {
				is(from, Kind::Bytes)
					&& is(to, Kind::Bytes)
					&& (1..=record.word(RESULT_LENGTH))
						.contains(&record.word(REMAINING))
					&& record.word(SKIP_PAGES) <= record.word(START) / PAGE
					&& u32::from(record.data[FROM_OFFSET]) < PAGE
					&& u32::from(record.data[TO_OFFSET]) < PAGE
			}
			0..=CHECK | INVALID => from == Id::NONE && to == Id::NONE,
			_ => false,
		}
}
