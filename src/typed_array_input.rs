use crate::apply_arguments::{Request, to_length};
use crate::buffer::{self, Element, PagePosition};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, array, intrinsic, object, symbol};

const SOURCE: usize = 0;
const PROTOTYPE_OR_PAGE: usize = 1;
const TARGET: usize = 2;
const INPUT: usize = 3;
const VALUE: usize = 4;

const ELEMENT: usize = 1;
const INPUT_KIND: usize = 2;
const FROM_OFFSET: usize = 3;
const TO_OFFSET: usize = 4;
const LENGTH: usize = 8;
const POSITION: usize = 12;
const SKIP_PAGES: usize = 16;
const NUMBER: usize = 24;

const ARRAY_LIKE: u8 = 0;
const ITERABLE: u8 = 1;
const TYPED: u8 = 2;
const SAME_TYPE: u8 = 3;

const GET_ITERATOR: u8 = 0;
const START_ITERATOR: u8 = 1;
const COLLECT: u8 = 2;
const GET_LENGTH: u8 = 3;
const CONVERT_LENGTH: u8 = 4;
const MEASURE_VIEW: u8 = 5;
const ALLOCATE: u8 = 6;
const ELEMENT_VALUE: u8 = 7;
const CONVERT_ELEMENT: u8 = 8;
const WRITE: u8 = 9;
const SKIP: u8 = 10;
const COPY: u8 = 11;
const DONE: u8 = 12;
const TYPE_ERROR: u8 = 13;
const RANGE_ERROR: u8 = 14;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Collect(Id),
	Done(Record),
	TypeError,
	RangeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	source: Id,
	element: Element,
	prototype: Option<Id>,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::TypedArrayInput);
	state.edges[SOURCE] = source;
	state.edges[PROTOTYPE_OR_PAGE] = prototype.unwrap_or(Id::NONE);
	state.data[ELEMENT] = element as u8;
	if heap.read(source).data[0] == intrinsic::TYPED_ARRAY {
		state.data[0] = MEASURE_VIEW;
		state.data[INPUT_KIND] = TYPED;
	}
	heap.allocate(state)
}

fn save_length(state: &mut Record, length: u64) {
	let element = Element::decode(state.data[ELEMENT]).unwrap();
	if length * u64::from(element.bytes()) > u64::from(u32::MAX) {
		state.edges[INPUT] = Id::NONE;
		state.data[0] = RANGE_ERROR;
	} else {
		state.set_word(LENGTH, length as u32);
		state.data[0] = ALLOCATE;
	}
}

fn layout(heap: &Heap<'_>, view: Id) -> (Id, u32) {
	let view = heap.read(view);
	let buffer = heap.read(view.edges[0]);
	(buffer.edges[0], buffer::view_byte_offset(view))
}

fn begin_copy(heap: &Heap<'_>, state: &mut Record, source: Record, target: Id) {
	state.edges[TARGET] = target;
	state.edges[PROTOTYPE_OR_PAGE] = layout(heap, target).0;
	if state.word(LENGTH) == 0 {
		finish(state);
	} else if state.data[INPUT_KIND] >= TYPED {
		let (page, offset) = layout(heap, source.edges[1]);
		state.edges[INPUT] = page;
		state.set_word(SKIP_PAGES, offset / buffer::PAGE);
		state.data[FROM_OFFSET] = (offset % buffer::PAGE) as u8;
		state.data[0] = SKIP;
	} else {
		state.data[0] = ELEMENT_VALUE;
	}
}

fn finish(state: &mut Record) {
	let target = state.edges[TARGET];
	*state = Record::new(Kind::TypedArrayInput);
	state.data[0] = DONE;
	state.edges[TARGET] = target;
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	if state.data[0] == DONE {
		return Ok(Step::Done(buffer::operand(
			intrinsic::TYPED_ARRAY,
			state.edges[TARGET],
		)));
	}
	let source = heap.read(state.edges[SOURCE]);
	let element = Element::decode(state.data[ELEMENT]).unwrap();
	let position = state.word(POSITION);
	let length = state.word(LENGTH);
	let outcome = match state.data[0] {
		GET_ITERATOR => Step::Request(Request::Symbol {
			receiver: source,
			index: symbol::ITERATOR,
		}),
		START_ITERATOR => {
			state.edges[INPUT] = array::start_spread_with_method(
				heap,
				state.edges[SOURCE],
				state.edges[VALUE],
			)?;
			state.edges[VALUE] = Id::NONE;
			state.data[0] = COLLECT;
			Step::Pending
		}
		COLLECT => Step::Collect(state.edges[INPUT]),
		GET_LENGTH => Step::Request(Request::Length(source)),
		CONVERT_LENGTH | CONVERT_ELEMENT => {
			Step::Request(Request::Number(heap.read(state.edges[VALUE])))
		}
		MEASURE_VIEW => {
			let view = heap.read(source.edges[1]);
			if !buffer::view_in_bounds(heap, view) {
				return Ok(Step::TypeError);
			}
			if buffer::element_type(view) == element {
				state.data[INPUT_KIND] = SAME_TYPE;
			}
			save_length(
				&mut state,
				u64::from(buffer::element_count(heap, view)),
			);
			Step::Pending
		}
		ALLOCATE => {
			let builder = state.edges[TARGET];
			if builder == Id::NONE {
				let prototype = state.edges[PROTOTYPE_OR_PAGE];
				state.edges[TARGET] = buffer::start(
					heap,
					length * element.bytes(),
					Some(element),
					(prototype != Id::NONE).then_some(prototype),
					None,
				)?;
			} else if let Some(target) = buffer::step(heap, builder)? {
				begin_copy(heap, &mut state, source, target.edges[1]);
			}
			Step::Pending
		}
		ELEMENT_VALUE if state.data[INPUT_KIND] == ITERABLE => {
			let (next, _, value) =
				array::indexed_item(heap.read(state.edges[INPUT]));
			state.edges[VALUE] = heap.allocate(value)?;
			state.edges[INPUT] = next;
			state.data[0] = CONVERT_ELEMENT;
			Step::Pending
		}
		ELEMENT_VALUE => Step::Request(Request::Element {
			receiver: source,
			index: u64::from(position),
		}),
		WRITE => {
			let mut to = PagePosition {
				page: state.edges[PROTOTYPE_OR_PAGE],
				offset: state.data[TO_OFFSET],
			};
			buffer::write_page_element(
				heap,
				&mut to,
				element,
				f64::from_bits(state.number(NUMBER)),
			);
			state.edges[PROTOTYPE_OR_PAGE] = to.page;
			state.data[TO_OFFSET] = to.offset;
			if position + 1 == length {
				finish(&mut state);
			} else {
				state.set_word(POSITION, position + 1);
				state.data[0] = ELEMENT_VALUE;
			}
			Step::Pending
		}
		SKIP => {
			let remaining = state.word(SKIP_PAGES);
			if remaining == 0 {
				state.data[0] = COPY;
			} else {
				state.edges[INPUT] = heap.read(state.edges[INPUT]).edges[0];
				state.set_word(SKIP_PAGES, remaining - 1);
			}
			Step::Pending
		}
		COPY => {
			copy_pages(heap, &mut state, element, source);
			Step::Pending
		}
		TYPE_ERROR => Step::TypeError,
		RANGE_ERROR => Step::RangeError,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(outcome)
}

fn copy_pages(
	heap: &mut Heap<'_>,
	state: &mut Record,
	element: Element,
	source: Record,
) {
	let position = state.word(POSITION);
	let length = state.word(LENGTH);
	let mut from = PagePosition {
		page: state.edges[INPUT],
		offset: state.data[FROM_OFFSET],
	};
	let mut to = PagePosition {
		page: state.edges[PROTOTYPE_OR_PAGE],
		offset: state.data[TO_OFFSET],
	};
	let new_position;
	let limit;
	if state.data[INPUT_KIND] == SAME_TYPE {
		limit = length * element.bytes();
		new_position = position
			+ buffer::copy_span(heap, &mut from, &mut to, limit - position);
	} else {
		let source_element = buffer::element_type(heap.read(source.edges[1]));
		let value = buffer::read_page_element(heap, &mut from, source_element);
		buffer::write_page_element(heap, &mut to, element, value);
		limit = length;
		new_position = position + 1;
	}
	if new_position == limit {
		finish(state);
	} else {
		state.set_word(POSITION, new_position);
		state.edges[INPUT] = from.page;
		state.edges[PROTOTYPE_OR_PAGE] = to.page;
		state.data[FROM_OFFSET] = from.offset;
		state.data[TO_OFFSET] = to.offset;
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	match state.data[0] {
		GET_ITERATOR if object::is_nullish(value) => state.data[0] = GET_LENGTH,
		GET_ITERATOR if intrinsic::callable(value) => {
			state.edges[VALUE] = slot;
			state.data[INPUT_KIND] = ITERABLE;
			state.data[0] = START_ITERATOR;
		}
		GET_ITERATOR => state.data[0] = TYPE_ERROR,
		GET_LENGTH => {
			state.edges[VALUE] = slot;
			state.data[0] = CONVERT_LENGTH;
		}
		CONVERT_LENGTH => {
			state.edges[VALUE] = Id::NONE;
			save_length(
				&mut state,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
		}
		ELEMENT_VALUE => {
			state.edges[VALUE] = slot;
			state.data[0] = CONVERT_ELEMENT;
		}
		CONVERT_ELEMENT => {
			state.set_number(
				NUMBER,
				Value::decode(&value).unwrap().numeric().to_bits(),
			);
			state.edges[VALUE] = Id::NONE;
			state.data[0] = WRITE;
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	rest
}

pub(crate) fn collected(heap: &mut Heap<'_>, id: Id, values: Id) {
	let mut state = heap.read(id);
	let values = heap.read(values);
	state.edges[INPUT] = array::first_item(values);
	save_length(&mut state, u64::from(values.word(0)));
	heap.write(id, state);
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let kind = |id, flag| heap.get(id).is_some_and(|entry| entry.kind == flag);
	let optional = |id, flag| id == Id::NONE || kind(id, flag);
	let phase = state.data[0];
	let target = state.edges[TARGET];
	let prototype = state.edges[PROTOTYPE_OR_PAGE];
	let input = state.edges[INPUT];
	let value = state.edges[VALUE];
	if phase == DONE {
		return kind(target, Kind::TypedArray)
			&& [state.edges[SOURCE], prototype, input, value]
				.into_iter()
				.all(|id| id == Id::NONE);
	}
	let Some(element) = Element::decode(state.data[ELEMENT]) else {
		return false;
	};
	let Some(bytes) = state.word(LENGTH).checked_mul(element.bytes()) else {
		return false;
	};
	let mode = state.data[INPUT_KIND];
	let position = state.word(POSITION);
	let building = phase <= ALLOCATE || phase >= TYPE_ERROR;
	phase <= RANGE_ERROR
		&& mode <= SAME_TYPE
		&& match phase {
			GET_ITERATOR | GET_LENGTH | CONVERT_LENGTH | TYPE_ERROR => {
				mode == ARRAY_LIKE
			}
			START_ITERATOR | COLLECT => mode == ITERABLE,
			MEASURE_VIEW => mode == TYPED,
			ELEMENT_VALUE | CONVERT_ELEMENT | WRITE => mode <= ITERABLE,
			SKIP | COPY => mode >= TYPED,
			_ => true,
		}
		&& heap.get(state.edges[SOURCE]).is_some_and(|value| {
			value.kind == Kind::Operand
				&& !crate::coercion::is_primitive(value)
				&& (mode >= TYPED) == (value.data[0] == intrinsic::TYPED_ARRAY)
		})
		&& u32::from(state.data[FROM_OFFSET]) < buffer::PAGE
		&& u32::from(state.data[TO_OFFSET]) < buffer::PAGE
		&& match phase {
			COPY if mode == SAME_TYPE => position < bytes,
			ELEMENT_VALUE | CONVERT_ELEMENT | WRITE | SKIP | COPY => {
				position < state.word(LENGTH)
			}
			_ => position == 0,
		}
		&& if building {
			state.data[TO_OFFSET] == 0
		} else {
			let to_offset = if mode == SAME_TYPE {
				position
			} else {
				position * element.bytes()
			};
			u32::from(state.data[TO_OFFSET]) == to_offset % buffer::PAGE
		}
		&& if building {
			(prototype == Id::NONE || object::property_owner(heap, prototype))
				&& if phase == ALLOCATE {
					optional(target, Kind::BufferBuilder)
				} else {
					target == Id::NONE
				}
		} else {
			kind(prototype, Kind::Bytes) && kind(target, Kind::TypedArray)
		}
		&& match phase {
			COLLECT => mode == ITERABLE && kind(input, Kind::ArraySpread),
			ALLOCATE if mode == ITERABLE => {
				(state.word(LENGTH) == 0 && input == Id::NONE)
					|| kind(input, Kind::ArrayItem)
			}
			ELEMENT_VALUE if mode == ITERABLE => kind(input, Kind::ArrayItem),
			CONVERT_ELEMENT | WRITE if mode == ITERABLE => {
				(position + 1 == state.word(LENGTH) && input == Id::NONE)
					|| kind(input, Kind::ArrayItem)
			}
			SKIP | COPY => mode >= TYPED && kind(input, Kind::Bytes),
			_ => input == Id::NONE,
		}
		&& match phase {
			START_ITERATOR | CONVERT_LENGTH | CONVERT_ELEMENT => {
				kind(value, Kind::Operand)
			}
			_ => value == Id::NONE,
		}
}
