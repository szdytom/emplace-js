use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, text};

const SOURCE: usize = 0;
const ARGUMENTS: usize = 1;
const WRITER: usize = 2;
const PHASE: usize = 1;
const COUNT: usize = 8;

const CONVERT_RECEIVER: u8 = 0;
const READY: u8 = 1;
const PREPARE_REPEAT: u8 = 2;
const COPY: u8 = 3;
const LENGTH_OVERFLOW: u8 = 4;

pub(crate) enum Step {
	Convert(Op, Record),
	Pending,
	Done(Record),
	RangeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Builtin,
	receiver: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::StringAssembly);
	state.data[0] = method as u8;
	state.edges[SOURCE] = receiver;
	state.edges[ARGUMENTS] = arguments;
	let input = heap.read(receiver);
	if input.data[0] == intrinsic::TEXT {
		state.edges[SOURCE] = input.edges[1];
		state.data[PHASE] = READY;
	}
	heap.allocate(state)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		CONVERT_RECEIVER => {
			state.edges[SOURCE] = value.edges[1];
			state.data[PHASE] = READY;
		}
		READY => {
			let count = Value::decode(&value).unwrap().numeric();
			state.set_number(COUNT, count.to_bits());
			state.edges[ARGUMENTS] = Id::NONE;
			state.data[PHASE] = PREPARE_REPEAT;
		}
		COPY => {
			let writer = state.edges[WRITER];
			let length = heap.read(text::output(heap, writer).edges[1]).word(4);
			let part = heap.read(value.edges[1]).word(4);
			if length.checked_add(part).is_none() {
				state.edges[ARGUMENTS] = Id::NONE;
				state.edges[WRITER] = Id::NONE;
				state.data[PHASE] = LENGTH_OVERFLOW;
			} else {
				text::append_text(heap, writer, value.edges[1]);
				state.edges[ARGUMENTS] =
					heap.read(state.edges[ARGUMENTS]).edges[0];
			}
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
}

pub(crate) fn advance(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let repeat = state.data[0] == Builtin::StringRepeat as u8;
	let source = state.edges[SOURCE];
	let argument = heap.get(state.edges[ARGUMENTS]);
	match state.data[PHASE] {
		CONVERT_RECEIVER => Ok(Step::Convert(Op::ToString, heap.read(source))),
		READY if repeat => Ok(Step::Convert(
			Op::Positive,
			argument.unwrap_or_else(|| Record::new(Kind::Operand)),
		)),
		READY if argument.is_none() => Ok(Step::Done(text::operand(source))),
		READY => begin_copy(heap, id, state, 0),
		PREPARE_REPEAT => {
			let count = f64::from_bits(state.number(COUNT));
			let count = if count.is_nan() {
				0.0
			} else {
				libm::trunc(count)
			};
			if count < 0.0 || !count.is_finite() {
				return Ok(Step::RangeError);
			}
			let bytes = heap.read(source).word(4);
			if count == 1.0 || bytes == 0 {
				return Ok(Step::Done(text::operand(source)));
			}
			if count == 0.0 {
				return Ok(Step::Done(text::operand(text::ascii(heap, "")?)));
			}
			if f64::from(bytes) * count > f64::from(u32::MAX) {
				return Ok(Step::RangeError);
			}
			begin_copy(heap, id, state, count as u32 - 1)
		}
		COPY => {
			let writer = state.edges[WRITER];
			match text::step(heap, writer)? {
				text::Build::Running => Ok(Step::Pending),
				text::Build::Invalid => unreachable!(),
				text::Build::Done(output) => {
					let remaining = state.word(COUNT);
					if remaining != 0 {
						text::append_text(heap, writer, source);
						state.set_word(COUNT, remaining - 1);
						heap.write(id, state);
						Ok(Step::Pending)
					} else if let Some(argument) = argument {
						Ok(Step::Convert(Op::ToString, argument))
					} else {
						Ok(Step::Done(text::operand(output)))
					}
				}
			}
		}
		LENGTH_OVERFLOW => Ok(Step::RangeError),
		_ => unreachable!(),
	}
}

fn begin_copy(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	remaining: u32,
) -> Result<Step, MemoryError> {
	let writer = text::start_output(heap)?;
	text::append_text(heap, writer, state.edges[SOURCE]);
	state.edges[WRITER] = writer;
	state.set_word(COUNT, remaining);
	state.data[PHASE] = COPY;
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let phase = record.data[PHASE];
	let repeat = record.data[0] == Builtin::StringRepeat as u8;
	Builtin::decode(record.data[0]).is_some_and(Builtin::string_assembly)
		&& match phase {
			CONVERT_RECEIVER | READY | COPY => true,
			PREPARE_REPEAT => repeat,
			LENGTH_OVERFLOW => !repeat,
			_ => false,
		}
		&& is(
			record.edges[SOURCE],
			if phase == CONVERT_RECEIVER {
				Kind::Operand
			} else {
				Kind::Text
			},
		)
		&& (record.edges[ARGUMENTS] == Id::NONE
			|| (phase <= READY || phase == COPY && !repeat)
				&& is(record.edges[ARGUMENTS], Kind::Operand))
		&& if phase == COPY {
			is(record.edges[WRITER], Kind::TextBuilder)
				&& (repeat || record.word(COUNT) == 0)
		} else {
			record.edges[WRITER] == Id::NONE
		}
		&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
}
