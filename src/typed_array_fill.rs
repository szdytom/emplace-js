use crate::apply_arguments::Request;
use crate::buffer::{self, PAGE, PagePosition};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, intrinsic};

const VIEW: usize = 0;
const ARGUMENTS: usize = 1;
const CURSOR: usize = 2;

const PAGE_OFFSET: usize = 1;
const LENGTH: usize = 4;
const START: usize = 8;
const END: usize = 12;
const NUMBER: usize = 16;
const REMAINING: usize = 24;
const SKIP: usize = 28;

const VALUE: u8 = 0;
const START_INDEX: u8 = 1;
const END_INDEX: u8 = 2;
const CHECK: u8 = 3;
const SEEK: u8 = 4;
const FILL: u8 = 5;
const DONE: u8 = 6;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Done(Record),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	view: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::TypedArrayFill);
	state.edges[VIEW] = view;
	state.edges[ARGUMENTS] = arguments;
	state.set_word(LENGTH, buffer::element_count(heap, heap.read(view)));
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Step {
	let mut state = heap.read(id);
	let view = state.edges[VIEW];
	let outcome = match state.data[0] {
		VALUE | START_INDEX | END_INDEX => {
			let value = heap
				.get(state.edges[ARGUMENTS])
				.unwrap_or_else(|| Record::new(Kind::Operand));
			Step::Request(
				if state.data[0] == VALUE
					&& buffer::element_type(heap.read(view)).uses_bigint()
				{
					Request::BigInt(value)
				} else {
					Request::Number(value)
				},
			)
		}
		CHECK => {
			let record = heap.read(view);
			if !buffer::view_in_bounds(heap, record) {
				return Step::TypeError;
			}
			let length = buffer::element_count(heap, record);
			let start = state.word(START);
			let end = state.word(END).min(length);
			if start >= end {
				complete(&mut state);
			} else {
				let width = buffer::element_type(record).bytes();
				let position = buffer::view_byte_offset(record) + start * width;
				state.edges[CURSOR] = heap.read(record.edges[0]).edges[0];
				state.data[PAGE_OFFSET] = (position % PAGE) as u8;
				state.set_word(SKIP, position / PAGE);
				state.set_word(REMAINING, end - start);
				state.data[0] = SEEK;
			}
			Step::Pending
		}
		SEEK => {
			let skip = state.word(SKIP);
			if skip == 0 {
				state.data[0] = FILL;
			} else {
				state.edges[CURSOR] = heap.read(state.edges[CURSOR]).edges[0];
				state.set_word(SKIP, skip - 1);
			}
			Step::Pending
		}
		FILL => {
			let element = buffer::element_type(heap.read(view));
			let mut position = PagePosition {
				page: state.edges[CURSOR],
				offset: state.data[PAGE_OFFSET],
			};
			let number = state.number(NUMBER);
			let remaining = state.word(REMAINING);
			let count = buffer::fill_page(
				heap,
				&mut position,
				element,
				number,
				remaining,
			);
			if count == remaining {
				complete(&mut state);
			} else {
				state.edges[CURSOR] = position.page;
				state.data[PAGE_OFFSET] = position.offset;
				state.set_word(REMAINING, remaining - count);
			}
			Step::Pending
		}
		DONE => Step::Done(buffer::operand(intrinsic::TYPED_ARRAY, view)),
		_ => unreachable!(),
	};
	heap.write(id, state);
	outcome
}

fn complete(state: &mut Record) {
	let view = state.edges[VIEW];
	*state = Record::new(Kind::TypedArrayFill);
	state.edges[VIEW] = view;
	state.data[0] = DONE;
}

fn finish_range(state: &mut Record, end: u32) {
	state.edges[ARGUMENTS] = Id::NONE;
	state.set_word(END, end);
	state.data[0] = CHECK;
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	let number = Value::decode(&value).unwrap().numeric();
	let length = state.word(LENGTH);
	let argument = heap.get(state.edges[ARGUMENTS]);
	state.edges[ARGUMENTS] =
		argument.map_or(Id::NONE, |argument| argument.edges[0]);
	match state.data[0] {
		VALUE => {
			state.set_number(NUMBER, buffer::converted_bits(heap, value));
			state.data[0] = START_INDEX;
		}
		START_INDEX => {
			state.set_word(START, coercion::relative_index(number, length));
			if heap.get(state.edges[ARGUMENTS]).is_none_or(|end| {
				end.data[0] == intrinsic::PRIMITIVE
					&& Value::decode(&end) == Some(Value::Undefined)
			}) {
				finish_range(&mut state, length);
			} else {
				state.data[0] = END_INDEX;
			}
		}
		END_INDEX => {
			finish_range(&mut state, coercion::relative_index(number, length))
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	value.edges[0]
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let view = state.edges[VIEW];
	let argument = state.edges[ARGUMENTS];
	let cursor = state.edges[CURSOR];
	let phase = state.data[0];
	let length = state.word(LENGTH);
	let start = state.word(START);
	let end = state.word(END);
	let remaining = state.word(REMAINING);
	phase <= DONE
		&& is(view, Kind::TypedArray)
		&& state.edges[3..].iter().all(|&edge| edge == Id::NONE)
		&& start <= length
		&& end <= length
		&& (argument == Id::NONE
			|| phase <= END_INDEX && is(argument, Kind::Operand))
		&& (phase != END_INDEX || is(argument, Kind::Operand))
		&& if matches!(phase, SEEK | FILL) {
			is(cursor, Kind::Bytes)
				&& buffer::valid_page_offset(
					heap.read(view),
					state.data[PAGE_OFFSET],
				)
				&& (1..=end.saturating_sub(start)).contains(&remaining)
				&& (phase == SEEK || state.word(SKIP) == 0)
				&& state.word(SKIP) < heap.end()
		} else {
			cursor == Id::NONE && remaining == 0
		}
}
