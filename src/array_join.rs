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

const NEXT: u8 = 0;
const COPY_SEPARATOR: u8 = 1;
const COERCE: u8 = 2;
const COPY_ELEMENT: u8 = 3;

pub(crate) enum Step {
	Pending,
	Request { sequence: Id, request: Request },
	Done(Record),
	Invalid,
}

fn as_text(heap: &mut Heap<'_>, value: Record) -> Result<Id, MemoryError> {
	let value = object::boxed_value(heap, value).unwrap_or(value);
	if let Some(id) = text::primitive_text(heap, value)? {
		Ok(id)
	} else {
		text::ascii(heap, intrinsic::object_tag(heap, value))
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Record,
	separator: Record,
) -> Result<Id, MemoryError> {
	heap.require(6)?;
	let separator = if separator.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&separator) == Some(Value::Undefined)
	{
		text::ascii(heap, ",")?
	} else {
		as_text(heap, separator)?
	};
	let mut state = Record::new(Kind::ArrayJoin);
	state.edges[INPUT] = apply_arguments::start_sequence(heap, receiver, true)?;
	state.edges[OUTPUT] = text::start_output(heap)?;
	state.edges[SEPARATOR] = separator;
	heap.allocate(state)
}

fn copy(state: &mut Record, source: Record, phase: u8) {
	state.data[0] = phase;
	state.data[OFFSET] = 0;
	state.edges[CHUNK] = source.edges[0];
	state.set_word(REMAINING, source.word(0));
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	match state.data[0] {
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
					state.data[0] = COERCE;
				} else {
					let separator = heap.read(state.edges[SEPARATOR]);
					copy(&mut state, separator, COPY_SEPARATOR);
				}
			}
		},
		COERCE => {
			let value = heap.read(state.edges[ELEMENT]);
			if object::boxed_value(heap, value).unwrap_or(value).data[0]
				== intrinsic::SYMBOL
			{
				return Ok(Step::Invalid);
			}
			if value.data[0] == intrinsic::PRIMITIVE
				&& matches!(
					Value::decode(&value),
					Some(Value::Undefined | Value::Null)
				) {
				state.data[0] = NEXT;
			} else {
				let source = as_text(heap, value)?;
				let source = heap.read(source);
				copy(&mut state, source, COPY_ELEMENT);
			}
			state.edges[ELEMENT] = Id::NONE;
		}
		phase @ (COPY_SEPARATOR | COPY_ELEMENT) => {
			let remaining = state.word(REMAINING);
			if remaining == 0 {
				state.data[0] = if phase == COPY_SEPARATOR {
					COERCE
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
	phase <= COPY_ELEMENT
		&& state.data[SEPARATE] <= 1
		&& is(state.edges[INPUT], Kind::ApplyArguments)
		&& is(state.edges[OUTPUT], Kind::TextBuilder)
		&& is(state.edges[SEPARATOR], Kind::Text)
		&& if matches!(phase, COERCE | COPY_SEPARATOR) {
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
