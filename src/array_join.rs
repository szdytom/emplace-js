use crate::apply_arguments::{self, Request, Sequence};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, object, syntax, text};

const INPUT: usize = 0;
const OUTPUT: usize = 1;
const SEPARATOR: usize = 2;
const CHUNK: usize = 3;
const ELEMENT: usize = 4;
const OFFSET: usize = 1;
const SEPARATE: usize = 2;
const REMAINING: usize = 4;
pub(crate) const LOCALE: usize = 3;

const NEXT: u8 = 0;
const COPY_SEPARATOR: u8 = 1;
const COERCE: u8 = 2;
const COPY_ELEMENT: u8 = 3;
const PREPARE: u8 = 4;
const ENTER: u8 = 5;
pub(crate) const GET_LOCALE: u8 = 6;
pub(crate) const CALL_LOCALE: u8 = 7;

pub(crate) enum Step {
	Pending,
	Enter(Id),
	Request { sequence: Id, request: Request },
	ToString(Record),
	GetLocaleString(Record),
	Done(Record),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Record,
	separator: Record,
	typed: bool,
) -> Result<Id, MemoryError> {
	start_with(heap, receiver, Some(separator), typed, false)
}

pub(crate) fn start_locale(
	heap: &mut Heap<'_>,
	receiver: Record,
	typed: bool,
) -> Result<Id, MemoryError> {
	start_with(heap, receiver, None, typed, true)
}

fn start_with(
	heap: &mut Heap<'_>,
	mut receiver: Record,
	separator: Option<Record>,
	typed: bool,
	locale: bool,
) -> Result<Id, MemoryError> {
	let wrapper_slots = if receiver.data[0] == intrinsic::TEXT {
		0
	} else {
		object::wrapper_slots(heap, receiver)
	};
	heap.require(5 + wrapper_slots)?;
	if wrapper_slots != 0 {
		receiver = object::wrap(heap, Some(receiver))?;
	}
	let mut separator = separator.unwrap_or_else(|| Record::new(Kind::Operand));
	separator.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut separator);
	let mut state = Record::new(Kind::ArrayJoin);
	state.data[0] = PREPARE;
	state.data[LOCALE] = u8::from(locale);
	let mode = if typed {
		apply_arguments::Mode::TypedJoin
	} else {
		apply_arguments::Mode::Join
	};
	state.edges[INPUT] = apply_arguments::start_sequence(heap, receiver, mode)?;
	state.edges[OUTPUT] = text::start_output(heap)?;
	state.edges[SEPARATOR] = heap.allocate(separator)?;
	heap.allocate(state)
}

fn copy(state: &mut Record, source: Record, phase: u8) {
	state.data[0] = phase;
	state.data[OFFSET] = 0;
	state.edges[CHUNK] = source.edges[0];
	state.set_word(REMAINING, source.word(0));
}

fn set_separator(state: &mut Record, text: Id) {
	state.edges[SEPARATOR] = text;
	state.data[0] = ENTER;
}

pub(crate) fn source_array(heap: &Heap<'_>, id: Id) -> Id {
	apply_arguments::source_array(heap, heap.read(id).edges[INPUT])
}

pub(crate) fn enter(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[0] = NEXT;
	heap.write(id, state);
}

pub(crate) fn receive_string(heap: &mut Heap<'_>, id: Id, text: Id) {
	let mut state = heap.read(id);
	if state.data[0] == PREPARE {
		set_separator(&mut state, text);
	} else {
		copy(&mut state, heap.read(text), COPY_ELEMENT);
		state.edges[ELEMENT] = Id::NONE;
	}
	heap.write(id, state);
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	match state.data[0] {
		ENTER => return Ok(Step::Enter(source_array(heap, id))),
		PREPARE => {
			let sequence = state.edges[INPUT];
			if !apply_arguments::length_ready(heap, sequence) {
				return Ok(match apply_arguments::advance(heap, sequence)? {
					Sequence::Request(request) => {
						Step::Request { sequence, request }
					}
					Sequence::Pending => Step::Pending,
					_ => unreachable!(),
				});
			}
			let separator = heap.read(state.edges[SEPARATOR]);
			let converted = if separator.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&separator) == Some(Value::Undefined)
			{
				text::ascii(heap, ",")?
			} else if let Some(text) = text::primitive_text(heap, separator)? {
				text
			} else {
				return Ok(Step::ToString(separator));
			};
			set_separator(&mut state, converted);
		}
		NEXT => match apply_arguments::advance(heap, state.edges[INPUT])? {
			Sequence::Pending => return Ok(Step::Pending),
			Sequence::Request(request) => {
				return Ok(Step::Request {
					sequence: state.edges[INPUT],
					request,
				});
			}
			Sequence::Done => {
				return Ok(Step::Done(text::output(heap, state.edges[OUTPUT])));
			}
			Sequence::Element(value) => {
				state.edges[ELEMENT] = value;
				if state.data[SEPARATE] == 0 {
					state.data[SEPARATE] = 1;
					state.data[0] = if state.data[LOCALE] != 0 {
						GET_LOCALE
					} else {
						COERCE
					};
				} else {
					let separator = heap.read(state.edges[SEPARATOR]);
					copy(&mut state, separator, COPY_SEPARATOR);
				}
			}
		},
		COERCE => {
			let value = heap.read(state.edges[ELEMENT]);
			if value.data[0] == intrinsic::PRIMITIVE
				&& matches!(
					Value::decode(&value),
					Some(Value::Undefined | Value::Null)
				) {
				state.data[0] = NEXT;
			} else if let Some(source) = text::primitive_text(heap, value)? {
				let source = heap.read(source);
				copy(&mut state, source, COPY_ELEMENT);
			} else {
				return Ok(Step::ToString(value));
			}
			state.edges[ELEMENT] = Id::NONE;
		}
		GET_LOCALE => {
			let value = heap.read(state.edges[ELEMENT]);
			if value.data[0] == intrinsic::PRIMITIVE
				&& matches!(
					Value::decode(&value),
					Some(Value::Undefined | Value::Null)
				) {
				state.data[0] = NEXT;
				state.edges[ELEMENT] = Id::NONE;
			} else {
				return Ok(Step::GetLocaleString(value));
			}
		}
		phase @ (COPY_SEPARATOR | COPY_ELEMENT) => {
			let remaining = state.word(REMAINING);
			if remaining == 0 {
				state.data[0] = if phase == COPY_SEPARATOR {
					if state.data[LOCALE] != 0 {
						GET_LOCALE
					} else {
						COERCE
					}
				} else {
					NEXT
				};
			} else {
				let (unit, next, offset) = text::read_unit(
					heap,
					state.edges[CHUNK],
					state.data[OFFSET],
				);
				text::write_point(heap, state.edges[OUTPUT], u32::from(unit))?;
				state.edges[CHUNK] = next;
				state.data[OFFSET] = offset;
				state.set_word(REMAINING, remaining - 1);
			}
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let phase = state.data[0];
	let copy_text = matches!(phase, COPY_SEPARATOR | COPY_ELEMENT);
	let locale = state.data[LOCALE] != 0;
	phase <= CALL_LOCALE
		&& state.data[LOCALE] <= 1
		&& (!matches!(phase, GET_LOCALE | CALL_LOCALE) || locale)
		&& (!locale || phase != COERCE)
		&& state.data[SEPARATE] <= 1
		&& is(state.edges[INPUT], Kind::ApplyArguments)
		&& is(state.edges[OUTPUT], Kind::TextBuilder)
		&& is(
			state.edges[SEPARATOR],
			if phase == PREPARE {
				Kind::Operand
			} else {
				Kind::Text
			},
		)
		&& if matches!(
			phase,
			COERCE | COPY_SEPARATOR | GET_LOCALE | CALL_LOCALE
		) {
			is(state.edges[ELEMENT], Kind::Operand)
		} else {
			state.edges[ELEMENT] == Id::NONE
		}
		&& if copy_text && state.word(REMAINING) != 0 {
			state.edges[CHUNK] != Id::NONE
				&& syntax::valid_cursor(
					heap,
					state.edges[CHUNK],
					state.data[OFFSET],
				)
		} else {
			state.edges[CHUNK] == Id::NONE
		}
}
