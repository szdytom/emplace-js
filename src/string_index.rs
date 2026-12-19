use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, text};

const SOURCE: usize = 0;
const ARGUMENT: usize = 1;
const CURSOR: usize = 2;
const RANGE_SOURCE: usize = 3;
const PHASE: usize = 1;
const RANGE_OFFSET: usize = 2;
const POSITION: usize = 8;
const END: usize = 16;
const SKIP_UNITS: usize = 24;
const COPY_UNITS: usize = 28;

const CONVERT_RECEIVER: u8 = 0;
const CONVERT_INDEX: u8 = 1;
const START_ACCESS: u8 = 2;
const ACCESS: u8 = 3;
const CONVERT_END: u8 = 4;
const START_RANGE: u8 = 5;
const COPY_RANGE: u8 = 6;
const START_TRIM: u8 = 7;
const SCAN_TRIM: u8 = 8;

pub(crate) enum Step {
	Convert(Op, Record),
	Pending,
	Done(Record),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Builtin,
	receiver: Id,
	argument: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::StringIndex);
	let [low, high] = (method as u16).to_le_bytes();
	state.data[0] = low;
	state.data[3] = high;
	state.edges[SOURCE] = receiver;
	state.edges[ARGUMENT] = if trims(method) { Id::NONE } else { argument };
	let input = heap.read(receiver);
	if input.data[0] == intrinsic::TEXT {
		store_receiver(&mut state, input.edges[1]);
	}
	heap.allocate(state)
}

fn method(state: &Record) -> Builtin {
	Builtin::decode(u16::from_le_bytes([state.data[0], state.data[3]])).unwrap()
}

fn store_receiver(state: &mut Record, string: Id) {
	state.data[PHASE] = if trims(method(state)) {
		START_TRIM
	} else {
		CONVERT_INDEX
	};
	state.edges[SOURCE] = string;
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		CONVERT_RECEIVER => {
			store_receiver(&mut state, value.edges[1]);
		}
		CONVERT_INDEX => {
			state.set_number(
				POSITION,
				Value::decode(&value).unwrap().numeric().to_bits(),
			);
			let argument = state.edges[ARGUMENT];
			state.edges[ARGUMENT] = Id::NONE;
			state.data[PHASE] = START_ACCESS;
			if uses_range(method(&state)) {
				let end =
					heap.get(argument).map_or(Id::NONE, |first| first.edges[0]);
				if heap.get(end).is_none_or(|value| {
					value.data[0] == intrinsic::PRIMITIVE
						&& Value::decode(&value) == Some(Value::Undefined)
				}) {
					state.data[PHASE] = START_RANGE;
					state.set_number(END, f64::INFINITY.to_bits());
				} else {
					state.data[PHASE] = CONVERT_END;
					state.edges[ARGUMENT] = end;
				}
			}
		}
		CONVERT_END => {
			state.set_number(
				END,
				Value::decode(&value).unwrap().numeric().to_bits(),
			);
			state.edges[ARGUMENT] = Id::NONE;
			state.data[PHASE] = START_RANGE;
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
	let method = method(&state);
	match state.data[PHASE] {
		CONVERT_RECEIVER => {
			Ok(Step::Convert(Op::ToString, heap.read(state.edges[SOURCE])))
		}
		CONVERT_INDEX | CONVERT_END => Ok(Step::Convert(
			Op::Positive,
			heap.get(state.edges[ARGUMENT])
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		)),
		START_ACCESS => {
			let source = heap.read(state.edges[SOURCE]);
			let length = f64::from(source.word(0));
			let mut index = integer(state.number(POSITION));
			if matches!(method, Builtin::StringAt) && index < 0.0 {
				index += length;
			}
			if index < 0.0 || index >= length {
				return Ok(Step::Done(match method {
					Builtin::StringCharAt => {
						text::operand(text::ascii(heap, "")?)
					}
					Builtin::StringCharCodeAt => number(f64::NAN),
					_ => Record::new(Kind::Operand),
				}));
			}
			state.edges[CURSOR] =
				text::start_access(heap, state.edges[SOURCE], index as u32)?;
			state.data[PHASE] = ACCESS;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		ACCESS => {
			let cursor = state.edges[CURSOR];
			if matches!(method, Builtin::StringCodePointAt) {
				return Ok(text::access_code_point(heap, cursor)
					.map_or(Step::Pending, |point| {
						Step::Done(number(f64::from(point)))
					}));
			}
			let Some(unit) = text::access(heap, cursor) else {
				return Ok(Step::Pending);
			};
			let value = if matches!(method, Builtin::StringCharCodeAt) {
				number(f64::from(unit))
			} else {
				text::operand(text::single_unit(heap, unit)?)
			};
			Ok(Step::Done(value))
		}
		START_RANGE => {
			let source = heap.read(state.edges[SOURCE]);
			let length = f64::from(source.word(0));
			let relative =
				matches!(method, Builtin::StringSlice | Builtin::StringSubstr);
			let position = |offset| {
				let index = integer(state.number(offset));
				let index = if relative && index < 0.0 {
					length + index
				} else {
					index
				};
				index.clamp(0.0, length) as u32
			};
			let substr = matches!(method, Builtin::StringSubstr);
			let mut start = position(POSITION);
			let end = if substr {
				let count = integer(state.number(END));
				let count = if count < 0.0 { 0.0 } else { count };
				(f64::from(start) + count).min(length) as u32
			} else {
				position(END)
			};
			let end = if !relative && !substr && end < start {
				core::mem::replace(&mut start, end)
			} else {
				end
			};
			begin_range(heap, id, state, source, start, end)
		}
		START_TRIM => {
			state.edges[RANGE_SOURCE] = heap.read(state.edges[SOURCE]).edges[0];
			state.data[PHASE] = SCAN_TRIM;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		SCAN_TRIM => {
			let source = heap.read(state.edges[SOURCE]);
			let start = state.word(SKIP_UNITS);
			let end = state.word(END);
			let cursor = state.edges[RANGE_SOURCE];
			if cursor == Id::NONE {
				return begin_range(heap, id, state, source, start, end);
			}
			let (unit, next, offset) =
				text::read_unit(heap, cursor, state.data[RANGE_OFFSET]);
			let index = state.word(POSITION) + 1;
			if whitespace(unit) {
				if end == 0 && !matches!(method, Builtin::StringTrimEnd) {
					state.set_word(SKIP_UNITS, index);
				}
			} else if matches!(method, Builtin::StringTrimStart) {
				return begin_range(
					heap,
					id,
					state,
					source,
					start,
					source.word(0),
				);
			} else {
				state.set_word(END, index);
			}
			state.set_word(POSITION, index);
			state.edges[RANGE_SOURCE] = next;
			state.data[RANGE_OFFSET] = offset;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		COPY_RANGE => {
			let writer = state.edges[CURSOR];
			let remaining = state.word(COPY_UNITS);
			if remaining == 0 {
				return Ok(Step::Done(text::output(heap, writer)));
			}
			let (unit, next, offset) = text::read_unit(
				heap,
				state.edges[RANGE_SOURCE],
				state.data[RANGE_OFFSET],
			);
			let skip = state.word(SKIP_UNITS);
			if skip == 0 {
				text::write_point(heap, writer, u32::from(unit))?;
				state.set_word(COPY_UNITS, remaining - 1);
			} else {
				state.set_word(SKIP_UNITS, skip - 1);
			}
			state.edges[RANGE_SOURCE] = next;
			state.data[RANGE_OFFSET] = offset;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		_ => unreachable!(),
	}
}

fn begin_range(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	source: Record,
	start: u32,
	end: u32,
) -> Result<Step, MemoryError> {
	if start == 0 && end == source.word(0) {
		return Ok(Step::Done(text::operand(state.edges[SOURCE])));
	}
	if end <= start {
		return Ok(Step::Done(text::operand(text::ascii(heap, "")?)));
	}
	state.edges[CURSOR] = text::start_output(heap)?;
	state.edges[RANGE_SOURCE] = source.edges[0];
	state.data[RANGE_OFFSET] = 0;
	state.set_word(SKIP_UNITS, start);
	state.set_word(COPY_UNITS, end - start);
	state.data[PHASE] = COPY_RANGE;
	heap.write(id, state);
	Ok(Step::Pending)
}

fn trims(method: Builtin) -> bool {
	matches!(
		method,
		Builtin::StringTrim | Builtin::StringTrimStart | Builtin::StringTrimEnd
	)
}

fn whitespace(unit: u16) -> bool {
	matches!(
		unit,
		0x0009..=0x000d | 0x0020 | 0x00a0 | 0x1680 | 0x2000..=0x200a
			| 0x2028..=0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
	)
}

fn uses_range(method: Builtin) -> bool {
	matches!(
		method,
		Builtin::StringSlice | Builtin::StringSubstring | Builtin::StringSubstr
	)
}

fn integer(bits: u64) -> f64 {
	let value = f64::from_bits(bits);
	if value.is_nan() {
		0.0
	} else {
		libm::trunc(value)
	}
}

fn number(value: f64) -> Record {
	let mut operand = Record::new(Kind::Operand);
	Value::Number(value).encode(&mut operand);
	operand
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let Some(method) =
		Builtin::decode(u16::from_le_bytes([record.data[0], record.data[3]]))
			.filter(|method| method.string_index())
	else {
		return false;
	};
	let phase = record.data[PHASE];
	let supported_phase = if trims(method) {
		matches!(
			phase,
			CONVERT_RECEIVER | START_TRIM | SCAN_TRIM | COPY_RANGE
		)
	} else {
		phase <= CONVERT_INDEX
			|| if uses_range(method) {
				(CONVERT_END..=COPY_RANGE).contains(&phase)
			} else {
				(START_ACCESS..=ACCESS).contains(&phase)
			}
	};
	supported_phase
		&& is(
			record.edges[SOURCE],
			if phase == CONVERT_RECEIVER {
				Kind::Operand
			} else {
				Kind::Text
			},
		)
		&& match phase {
			_ if trims(method) => record.edges[ARGUMENT] == Id::NONE,
			CONVERT_RECEIVER | CONVERT_INDEX => {
				record.edges[ARGUMENT] == Id::NONE
					|| is(record.edges[ARGUMENT], Kind::Operand)
			}
			CONVERT_END => is(record.edges[ARGUMENT], Kind::Operand),
			_ => record.edges[ARGUMENT] == Id::NONE,
		}
		&& match phase {
			ACCESS => is(record.edges[CURSOR], Kind::TextAccess),
			COPY_RANGE => is(record.edges[CURSOR], Kind::TextBuilder),
			_ => record.edges[CURSOR] == Id::NONE,
		}
		&& if matches!(phase, COPY_RANGE | SCAN_TRIM) {
			let cursor = record.edges[RANGE_SOURCE];
			(phase == SCAN_TRIM
				|| record.word(COPY_UNITS) == 0
				|| cursor != Id::NONE)
				&& crate::syntax::valid_cursor(
					heap,
					cursor,
					record.data[RANGE_OFFSET],
				)
				&& (phase != SCAN_TRIM || {
					let index = record.word(POSITION);
					let length = heap.read(record.edges[SOURCE]).word(0);
					record.word(SKIP_UNITS) <= index
						&& record.word(END) <= index
						&& index <= length
						&& (index == length) == (cursor == Id::NONE)
				})
		} else {
			record.edges[RANGE_SOURCE] == Id::NONE
				&& record.data[RANGE_OFFSET] == 0
		}
		&& record.edges[4] == Id::NONE
}
