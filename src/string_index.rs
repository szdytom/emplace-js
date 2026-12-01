use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, text};

const SOURCE: usize = 0;
const ARGUMENT: usize = 1;
const CURSOR: usize = 2;
const PHASE: usize = 1;
const POSITION: usize = 8;

const CONVERT_RECEIVER: u8 = 0;
const CONVERT_INDEX: u8 = 1;
const START_ACCESS: u8 = 2;
const ACCESS: u8 = 3;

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
	state.data[0] = method as u8;
	state.edges[SOURCE] = receiver;
	state.edges[ARGUMENT] = argument;
	let input = heap.read(receiver);
	if input.data[0] == intrinsic::TEXT {
		state.data[PHASE] = CONVERT_INDEX;
		state.edges[SOURCE] = input.edges[1];
	}
	heap.allocate(state)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut state = heap.read(id);
	if state.data[PHASE] == CONVERT_RECEIVER {
		state.data[PHASE] = CONVERT_INDEX;
		state.edges[SOURCE] = value.edges[1];
	} else {
		state.data[PHASE] = START_ACCESS;
		state.set_number(
			POSITION,
			Value::decode(&value).unwrap().numeric().to_bits(),
		);
		state.edges[ARGUMENT] = Id::NONE;
	}
	heap.write(id, state);
}

pub(crate) fn advance(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let method = Builtin::decode(state.data[0]).unwrap();
	match state.data[PHASE] {
		CONVERT_RECEIVER => {
			Ok(Step::Convert(Op::ToString, heap.read(state.edges[SOURCE])))
		}
		CONVERT_INDEX => Ok(Step::Convert(
			Op::Positive,
			heap.get(state.edges[ARGUMENT])
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		)),
		START_ACCESS => {
			let source = heap.read(state.edges[SOURCE]);
			let length = f64::from(source.word(0));
			let mut index = f64::from_bits(state.number(POSITION));
			index = if index.is_nan() {
				0.0
			} else {
				libm::trunc(index)
			};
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
				text::start_access(heap, source, index as u32)?;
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
		_ => unreachable!(),
	}
}

fn number(value: f64) -> Record {
	let mut operand = Record::new(Kind::Operand);
	Value::Number(value).encode(&mut operand);
	operand
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let phase = record.data[PHASE];
	Builtin::decode(record.data[0]).is_some_and(Builtin::string_index)
		&& phase <= ACCESS
		&& is(
			record.edges[SOURCE],
			if phase == CONVERT_RECEIVER {
				Kind::Operand
			} else {
				Kind::Text
			},
		)
		&& (record.edges[ARGUMENT] == Id::NONE
			|| phase <= CONVERT_INDEX
				&& is(record.edges[ARGUMENT], Kind::Operand))
		&& if phase == ACCESS {
			is(record.edges[CURSOR], Kind::TextAccess)
		} else {
			record.edges[CURSOR] == Id::NONE
		}
		&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
}
