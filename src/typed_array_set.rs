use crate::apply_arguments::{Request, to_length};
use crate::buffer::{self, Element, PAGE, PagePosition};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, object, typed_array_input};

const TARGET: usize = 0;
const SOURCE: usize = 1;
const STAGE: usize = 2;
const FROM: usize = 3;
const TO: usize = 4;

const FROM_OFFSET: usize = 1;
const TO_OFFSET: usize = 2;
const SOURCE_ELEMENT: usize = 3;
const TARGET_ELEMENT: usize = 4;
const OFFSET: usize = 8;
const FROM_SKIP: usize = 8;
const TO_SKIP: usize = 12;
const TARGET_LENGTH: usize = 16;
const COUNT: usize = 20;
const POSITION: usize = 24;

const CONVERT_OFFSET: u8 = 0;
const CHECK_TARGET: u8 = 1;
const CLONE: u8 = 2;
const SEEK: u8 = 3;
const COPY: u8 = 4;
const GET_LENGTH: u8 = 5;
const CONVERT_LENGTH: u8 = 6;
const ELEMENT: u8 = 7;
const WRITE: u8 = 8;
const DONE: u8 = 9;
const TYPE_ERROR: u8 = 10;
const RANGE_ERROR: u8 = 11;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Done,
	TypeError,
	RangeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	source: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::TypedArraySet);
	state.edges[TARGET] = target;
	state.edges[SOURCE] = source;
	heap.allocate(state)
}

fn finish(state: &mut Record) {
	*state = Record::new(Kind::TypedArraySet);
	state.data[0] = DONE;
}

fn check_range(state: &mut Record, length: u64) -> bool {
	let available = u64::from(state.word(TARGET_LENGTH));
	let offset = state.number(OFFSET);
	if offset > available || length > available - offset {
		state.data[0] = RANGE_ERROR;
		false
	} else {
		state.set_word(COUNT, length as u32);
		true
	}
}

fn check_target(
	heap: &mut Heap<'_>,
	state: &mut Record,
	mut source: Record,
) -> Result<(), MemoryError> {
	let target = heap.read(state.edges[TARGET]);
	if !buffer::view_in_bounds(heap, target) {
		state.data[0] = TYPE_ERROR;
		return Ok(());
	}
	state.set_word(TARGET_LENGTH, buffer::element_count(heap, target));
	if source.data[0] == intrinsic::TYPED_ARRAY {
		let source = heap.read(source.edges[1]);
		if !buffer::view_in_bounds(heap, source) {
			state.data[0] = TYPE_ERROR;
		} else if check_range(
			state,
			u64::from(buffer::element_count(heap, source)),
		) {
			if !crate::typed_array::same_content_type(source, target) {
				state.data[0] = TYPE_ERROR;
			} else if state.word(COUNT) == 0 {
				finish(state);
			} else if source.edges[0] == target.edges[0] {
				state.data[0] = CLONE;
			} else {
				begin_copy(heap, state, source, target);
			}
		}
	} else if object::is_nullish(source) {
		state.data[0] = TYPE_ERROR;
	} else {
		let slots = object::wrapper_slots(heap, source);
		if slots != 0 {
			heap.require(1 + slots)?;
			source = object::wrap(heap, Some(source))?;
			state.edges[SOURCE] = heap.allocate(source)?;
		}
		state.data[0] = GET_LENGTH;
	}
	Ok(())
}

fn begin_copy(
	heap: &Heap<'_>,
	state: &mut Record,
	source: Record,
	target: Record,
) {
	let src_element = buffer::element_type(source);
	let dst_element = buffer::element_type(target);
	let src_offset = buffer::view_byte_offset(source);
	let dst_offset = buffer::view_byte_offset(target)
		+ state.number(OFFSET) as u32 * dst_element.bytes();
	state.edges[FROM] = heap.read(source.edges[0]).edges[0];
	state.edges[TO] = heap.read(target.edges[0]).edges[0];
	state.edges[STAGE] = Id::NONE;
	state.set_word(FROM_SKIP, src_offset / PAGE);
	state.set_word(TO_SKIP, dst_offset / PAGE);
	state.data[FROM_OFFSET] = (src_offset % PAGE) as u8;
	state.data[TO_OFFSET] = (dst_offset % PAGE) as u8;
	state.data[SOURCE_ELEMENT] = src_element as u8;
	state.data[TARGET_ELEMENT] = dst_element as u8;
	state.data[0] = SEEK;
}

fn clone_source(
	heap: &mut Heap<'_>,
	state: &mut Record,
	source: Record,
) -> Result<(), MemoryError> {
	let clone = state.edges[STAGE];
	if clone == Id::NONE {
		let element = buffer::element_type(heap.read(source.edges[1]));
		state.edges[STAGE] =
			typed_array_input::start(heap, state.edges[SOURCE], element, None)?;
	} else {
		match typed_array_input::step(heap, clone)? {
			typed_array_input::Step::Pending => {}
			typed_array_input::Step::Done(result) => {
				begin_copy(
					heap,
					state,
					heap.read(result.edges[1]),
					heap.read(state.edges[TARGET]),
				);
			}
			_ => unreachable!(),
		}
	}
	Ok(())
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
	let src_element = Element::decode(state.data[SOURCE_ELEMENT]).unwrap();
	let dst_element = Element::decode(state.data[TARGET_ELEMENT]).unwrap();
	let position = state.word(POSITION);
	let count = state.word(COUNT);
	let copied = buffer::copy_elements(
		heap,
		&mut from,
		&mut to,
		src_element,
		dst_element,
		count - position,
	);
	if position + copied == count {
		finish(state);
	} else {
		state.set_word(POSITION, position + copied);
		state.edges[FROM] = from.page;
		state.edges[TO] = to.page;
		state.data[FROM_OFFSET] = from.offset;
		state.data[TO_OFFSET] = to.offset;
	}
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let source = heap
		.get(state.edges[SOURCE])
		.unwrap_or_else(|| Record::new(Kind::Operand));
	let outcome = match state.data[0] {
		CONVERT_OFFSET => Step::Request(Request::Number(
			heap.get(source.edges[0])
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		)),
		CHECK_TARGET => {
			check_target(heap, &mut state, source)?;
			Step::Pending
		}
		CLONE => {
			clone_source(heap, &mut state, source)?;
			Step::Pending
		}
		SEEK => {
			seek(heap, &mut state);
			Step::Pending
		}
		COPY => {
			copy(heap, &mut state);
			Step::Pending
		}
		GET_LENGTH => Step::Request(Request::Length(source)),
		CONVERT_LENGTH => {
			Step::Request(Request::Number(heap.read(state.edges[STAGE])))
		}
		ELEMENT => Step::Request(Request::Element {
			receiver: source,
			index: u64::from(state.word(POSITION)),
		}),
		WRITE => Step::Request(Request::SetElement {
			receiver: buffer::operand(
				intrinsic::TYPED_ARRAY,
				state.edges[TARGET],
			),
			index: state.number(OFFSET) + u64::from(state.word(POSITION)),
			value: heap.read(state.edges[STAGE]),
		}),
		DONE => Step::Done,
		TYPE_ERROR => Step::TypeError,
		RANGE_ERROR => Step::RangeError,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(outcome)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	match state.data[0] {
		CONVERT_OFFSET => {
			let offset = crate::coercion::integer_or_infinity(
				Value::decode(&value).unwrap().numeric(),
			);
			if offset < 0.0 {
				state.data[0] = RANGE_ERROR;
			} else {
				state.set_number(OFFSET, offset as u64);
				state.data[0] = CHECK_TARGET;
			}
		}
		GET_LENGTH | ELEMENT => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			state.edges[STAGE] = slot;
			state.data[0] = if state.data[0] == GET_LENGTH {
				CONVERT_LENGTH
			} else {
				WRITE
			};
		}
		CONVERT_LENGTH => {
			state.edges[STAGE] = Id::NONE;
			if check_range(
				&mut state,
				to_length(Value::decode(&value).unwrap().numeric()),
			) {
				if state.word(COUNT) == 0 {
					finish(&mut state);
				} else {
					state.data[0] = ELEMENT;
				}
			}
		}
		WRITE => {
			let position = state.word(POSITION) + 1;
			if position == state.word(COUNT) {
				finish(&mut state);
			} else {
				state.edges[STAGE] = Id::NONE;
				state.set_word(POSITION, position);
				state.data[0] = ELEMENT;
			}
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let phase = state.data[0];
	if phase == DONE {
		return state.edges.iter().all(|&edge| edge == Id::NONE);
	}
	let source = state.edges[SOURCE];
	let typed_source = heap.get(source).is_some_and(|source| {
		source.kind == Kind::Operand && source.data[0] == intrinsic::TYPED_ARRAY
	});
	let count = state.word(COUNT);
	let position = state.word(POSITION);
	let copying = matches!(phase, SEEK | COPY);
	let writing = matches!(phase, ELEMENT | WRITE);
	let within_target =
		|| state.number(OFFSET) <= u64::from(state.word(TARGET_LENGTH) - count);
	phase <= RANGE_ERROR
		&& is(state.edges[TARGET], Kind::TypedArray)
		&& optional(source, Kind::Operand)
		&& count <= state.word(TARGET_LENGTH)
		&& if copying || writing {
			position < count
		} else {
			position == 0
		}
		&& match phase {
			CLONE => {
				typed_source
					&& count != 0
					&& within_target()
					&& optional(state.edges[STAGE], Kind::TypedArrayInput)
			}
			CONVERT_LENGTH | WRITE => is(state.edges[STAGE], Kind::Operand),
			_ => state.edges[STAGE] == Id::NONE,
		}
		&& if copying {
			typed_source
				&& is(state.edges[FROM], Kind::Bytes)
				&& is(state.edges[TO], Kind::Bytes)
				&& match phase {
					SEEK => {
						position == 0
							&& state.word(FROM_SKIP) < heap.end()
							&& state.word(TO_SKIP) < heap.end()
					}
					_ => state.word(FROM_SKIP) == 0 && state.word(TO_SKIP) == 0,
				}
				&& [(FROM_OFFSET, SOURCE_ELEMENT), (TO_OFFSET, TARGET_ELEMENT)]
					.into_iter()
					.all(|(offset, element)| {
						Element::decode(state.data[element]).is_some_and(
							|element| {
								let offset = u32::from(state.data[offset]);
								offset < PAGE
									&& offset.is_multiple_of(element.bytes())
									&& count
										.checked_mul(element.bytes())
										.is_some()
							},
						)
					})
		} else {
			state.edges[FROM] == Id::NONE
				&& state.edges[TO] == Id::NONE
				&& (!writing || !typed_source && within_target())
				&& (!matches!(
					phase,
					GET_LENGTH | CONVERT_LENGTH | ELEMENT | WRITE
				) || heap
					.get(source)
					.is_some_and(|value| !crate::coercion::is_primitive(value)))
		}
}
