use crate::apply_arguments::to_length;
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, text};

const SOURCE: usize = 0;
const ARGUMENTS: usize = 1;
const WRITER: usize = 2;
const FILL: usize = 3;
const FILL_CURSOR: usize = 4;
const PHASE: usize = 1;
const FILL_OFFSET: usize = 2;
const COUNT: usize = 8;
const PADDING_LEFT: usize = 16;

const CONVERT_RECEIVER: u8 = 0;
const READY: u8 = 1;
const PREPARE_REPEAT: u8 = 2;
const COPY: u8 = 3;
const LENGTH_OVERFLOW: u8 = 4;
const PADDING_FILL: u8 = 5;
const PADDING_PLAN: u8 = 6;
const PADDING_SOURCE: u8 = 7;
const PADDING_COPY: u8 = 8;

fn pads(method: Builtin) -> bool {
	matches!(method, Builtin::StringPadStart | Builtin::StringPadEnd)
}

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
	let method = Builtin::decode(state.data[0]).unwrap();
	match state.data[PHASE] {
		CONVERT_RECEIVER => {
			state.edges[SOURCE] = value.edges[1];
			state.data[PHASE] = READY;
		}
		READY if pads(method) => {
			let count = to_length(Value::decode(&value).unwrap().numeric());
			let source = heap.read(state.edges[SOURCE]);
			state.set_number(
				PADDING_LEFT,
				count.saturating_sub(u64::from(source.word(0))),
			);
			state.edges[ARGUMENTS] = heap
				.get(state.edges[ARGUMENTS])
				.map_or(Id::NONE, |argument| argument.edges[0]);
			state.data[PHASE] = PADDING_FILL;
		}
		READY => {
			let count = Value::decode(&value).unwrap().numeric();
			state.set_number(COUNT, count.to_bits());
			state.edges[ARGUMENTS] = Id::NONE;
			state.data[PHASE] = PREPARE_REPEAT;
		}
		PADDING_FILL => {
			state.edges[FILL] = value.edges[1];
			state.edges[ARGUMENTS] = Id::NONE;
			state.data[PHASE] = PADDING_PLAN;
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
	let method = Builtin::decode(state.data[0]).unwrap();
	let repeat = method == Builtin::StringRepeat;
	let source = state.edges[SOURCE];
	let argument = heap.get(state.edges[ARGUMENTS]);
	match state.data[PHASE] {
		CONVERT_RECEIVER => Ok(Step::Convert(Op::ToString, heap.read(source))),
		READY if repeat || pads(method) => Ok(Step::Convert(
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
		PADDING_FILL if state.number(PADDING_LEFT) == 0 => {
			Ok(Step::Done(text::operand(source)))
		}
		PADDING_FILL => {
			if let Some(argument) = argument.filter(|value| {
				value.data[0] != intrinsic::PRIMITIVE
					|| Value::decode(value) != Some(Value::Undefined)
			}) {
				return Ok(Step::Convert(Op::ToString, argument));
			}
			state.edges[FILL] = text::ascii(heap, " ")?;
			state.edges[ARGUMENTS] = Id::NONE;
			state.data[PHASE] = PADDING_PLAN;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		PADDING_PLAN => begin_padding(heap, id, state, method),
		PADDING_SOURCE => {
			let writer = state.edges[WRITER];
			match text::step(heap, writer)? {
				text::Build::Running => {}
				text::Build::Done(_) => {
					state.data[PHASE] = PADDING_COPY;
					heap.write(id, state);
				}
				text::Build::Invalid => unreachable!(),
			}
			Ok(Step::Pending)
		}
		PADDING_COPY => copy_padding(heap, id, state, method),
		LENGTH_OVERFLOW => Ok(Step::RangeError),
		_ => unreachable!(),
	}
}

fn begin_padding(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	method: Builtin,
) -> Result<Step, MemoryError> {
	let source_id = state.edges[SOURCE];
	let source = heap.read(source_id);
	let fill = heap.read(state.edges[FILL]);
	let units = u64::from(fill.word(0));
	if units == 0 {
		return Ok(Step::Done(text::operand(source_id)));
	}
	let remaining = state.number(PADDING_LEFT);
	let complete_copies = remaining / units;
	let min_bytes = complete_copies
		.saturating_mul(u64::from(fill.word(4)))
		.saturating_add(remaining % units + u64::from(source.word(4)));
	if min_bytes > u64::from(u32::MAX) {
		return Ok(Step::RangeError);
	}
	let writer = text::start_output(heap)?;
	state.edges[WRITER] = writer;
	state.edges[FILL_CURSOR] = fill.edges[0];
	state.data[PHASE] = if method == Builtin::StringPadEnd {
		text::append_text(heap, writer, source_id);
		PADDING_SOURCE
	} else {
		PADDING_COPY
	};
	heap.write(id, state);
	Ok(Step::Pending)
}

fn copy_padding(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	method: Builtin,
) -> Result<Step, MemoryError> {
	let writer = state.edges[WRITER];
	let remaining = state.number(PADDING_LEFT);
	if remaining == 0 {
		if method == Builtin::StringPadEnd {
			return Ok(Step::Done(text::output(heap, writer)));
		}
		text::append_text(heap, writer, state.edges[SOURCE]);
		state.edges[FILL] = Id::NONE;
		state.edges[FILL_CURSOR] = Id::NONE;
		state.data[FILL_OFFSET] = 0;
		state.data[PHASE] = COPY;
		heap.write(id, state);
		return Ok(Step::Pending);
	}

	const CHUNK: usize = crate::syntax::CHUNK_BYTES / 3;
	let head = heap.read(state.edges[FILL]).edges[0];
	let mut cursor = state.edges[FILL_CURSOR];
	let mut offset = state.data[FILL_OFFSET];
	let mut units = [0; CHUNK];
	let count = remaining.min(CHUNK as u64) as usize;
	let mut bytes = 0u64;
	for unit in &mut units[..count] {
		if cursor == Id::NONE {
			cursor = head;
			offset = 0;
		}
		(*unit, cursor, offset) = text::read_unit(heap, cursor, offset);
		bytes += 1 + u64::from(*unit >= 0x80) + u64::from(*unit >= 0x800);
	}
	bytes += u64::from(heap.read(text::output(heap, writer).edges[1]).word(4));
	if method == Builtin::StringPadStart {
		bytes += u64::from(heap.read(state.edges[SOURCE]).word(4));
	}
	if bytes > u64::from(u32::MAX) {
		return Ok(Step::RangeError);
	}
	text::write_short_units(heap, writer, &units[..count])?;
	state.edges[FILL_CURSOR] = cursor;
	state.data[FILL_OFFSET] = offset;
	state.set_number(PADDING_LEFT, remaining - count as u64);
	heap.write(id, state);
	Ok(Step::Pending)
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
	let Some(method) = Builtin::decode(record.data[0])
		.filter(|method| method.string_assembly())
	else {
		return false;
	};
	let padding = pads(method);
	let repeat = method == Builtin::StringRepeat;
	let writing = matches!(phase, COPY | PADDING_SOURCE | PADDING_COPY);
	let has_fill =
		matches!(phase, PADDING_PLAN | PADDING_SOURCE | PADDING_COPY);
	let phase_valid = match phase {
		CONVERT_RECEIVER | READY | COPY => true,
		PREPARE_REPEAT => repeat,
		LENGTH_OVERFLOW => method == Builtin::StringConcat,
		PADDING_FILL | PADDING_PLAN | PADDING_COPY => padding,
		PADDING_SOURCE => method == Builtin::StringPadEnd,
		_ => false,
	};
	let fill_cursor = record.edges[FILL_CURSOR];
	let offset = record.data[FILL_OFFSET];
	phase_valid
		&& is(
			record.edges[SOURCE],
			if phase == CONVERT_RECEIVER {
				Kind::Operand
			} else {
				Kind::Text
			},
		)
		&& (record.edges[ARGUMENTS] == Id::NONE
			|| (phase <= READY
				|| phase == PADDING_FILL
				|| phase == COPY && method == Builtin::StringConcat)
				&& is(record.edges[ARGUMENTS], Kind::Operand))
		&& if writing {
			is(record.edges[WRITER], Kind::TextBuilder)
				&& (repeat || record.word(COUNT) == 0)
		} else {
			record.edges[WRITER] == Id::NONE
		}
		&& if has_fill {
			heap.get(record.edges[FILL]).is_some_and(|fill| {
				fill.kind == Kind::Text && (!writing || fill.word(0) > 0)
			})
		} else {
			record.edges[FILL] == Id::NONE
		}
		&& if fill_cursor == Id::NONE {
			offset == 0
		} else {
			matches!(phase, PADDING_SOURCE | PADDING_COPY)
				&& crate::syntax::valid_cursor(heap, fill_cursor, offset)
		}
		&& if padding {
			record.number(PADDING_LEFT) <= crate::array_output::MAX_LENGTH
				&& (!writing
					|| record.number(PADDING_LEFT) <= u64::from(u32::MAX))
		} else {
			record.number(PADDING_LEFT) == 0
		}
}
