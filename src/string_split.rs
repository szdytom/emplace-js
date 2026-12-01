use crate::apply_arguments::Request;
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, intrinsic, object, symbol, syntax, text,
	text_match, truncated_modulo,
};

const SOURCE: usize = 0;
const SEPARATOR: usize = 1;
const LIMIT_ARG: usize = 2;
const OUTPUT: usize = 3;
const CURSOR: usize = 4;
const WRITER: usize = SEPARATOR;
const MATCHER: usize = LIMIT_ARG;

const PHASE: usize = 0;
const OFFSET: usize = 1;
const LIMIT: usize = 4;
const POSITION: usize = 8;
const PIECE_END: usize = 12;
const DELIMITER_LENGTH: usize = 16;

const HOOK: u8 = 0;
const CALL_HOOK: u8 = 1;
const HOOK_RESULT: u8 = 2;
const SOURCE_STRING: u8 = 3;
const CONVERT_LIMIT: u8 = 4;
const SEPARATOR_STRING: u8 = 5;
const PREPARE: u8 = 6;
const UNITS: u8 = 7;
const FIND: u8 = 8;
const COPY: u8 = 9;
const DONE: u8 = 10;
const INVALID: u8 = 11;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Convert(Op, Record),
	Call {
		function: Record,
		receiver: Record,
		arguments: [Record; 2],
	},
	Done(Record),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::StringSplit);
	state.edges[SOURCE] = receiver;
	state.edges[SEPARATOR] = arguments;
	state.edges[LIMIT_ARG] =
		heap.get(arguments).map_or(Id::NONE, |value| value.edges[0]);
	if object::is_nullish(argument(heap, arguments)) {
		state.data[PHASE] = SOURCE_STRING;
	}
	state.set_word(LIMIT, u32::MAX);
	heap.allocate(state)
}

fn argument(heap: &Heap<'_>, id: Id) -> Record {
	heap.get(id).unwrap_or_else(|| Record::new(Kind::Operand))
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let output = state.edges[OUTPUT];
	Ok(match state.data[PHASE] {
		HOOK => Step::Request(Request::Symbol {
			receiver: heap.read(state.edges[SEPARATOR]),
			index: symbol::SPLIT,
		}),
		CALL_HOOK => Step::Call {
			function: heap.read(output),
			receiver: heap.read(state.edges[SEPARATOR]),
			arguments: [
				heap.read(state.edges[SOURCE]),
				argument(heap, state.edges[LIMIT_ARG]),
			],
		},
		HOOK_RESULT => Step::Done(heap.read(output)),
		SOURCE_STRING => {
			Step::Convert(Op::ToString, heap.read(state.edges[SOURCE]))
		}
		CONVERT_LIMIT => {
			Step::Convert(Op::Positive, heap.read(state.edges[LIMIT_ARG]))
		}
		SEPARATOR_STRING => {
			Step::Convert(Op::ToString, heap.read(state.edges[SEPARATOR]))
		}
		PREPARE => {
			let source_id = state.edges[SOURCE];
			let source = heap.read(source_id);
			let separator = state.edges[SEPARATOR];
			let separator_length =
				heap.get(separator).map(|value| value.word(0));
			let limit = state.word(LIMIT);
			heap.require(2)?;
			let output = array::allocate(heap, 0)?;
			state.edges[OUTPUT] = output;
			state.edges[WRITER] = Id::NONE;
			state.edges[CURSOR] = source.edges[0];
			state.data[PHASE] = match separator_length {
				_ if limit == 0 => DONE,
				None => {
					array::append(
						heap,
						output,
						Some(text::operand(source_id)),
					)?;
					DONE
				}
				Some(0) => UNITS,
				Some(length) => {
					state.set_word(DELIMITER_LENGTH, length);
					if let Some(last) = source.word(0).checked_sub(length) {
						state.edges[MATCHER] = text_match::start(
							heap, source_id, separator, 0, last,
						)?;
					}
					FIND
				}
			};
			heap.write(id, state);
			Step::Pending
		}
		UNITS => {
			let cursor = state.edges[CURSOR];
			if cursor == Id::NONE
				|| array::length(heap, output) >= state.word(LIMIT)
			{
				return Ok(array_result(heap, output));
			}
			heap.require(3)?;
			let (unit, chunk, offset) =
				text::read_unit(heap, cursor, state.data[OFFSET]);
			let unit = text::single_unit(heap, unit)?;
			array::append(heap, output, Some(text::operand(unit)))?;
			let next = state.word(POSITION) + 1;
			set_position(&mut state, next, chunk, offset);
			heap.write(id, state);
			Step::Pending
		}
		FIND => {
			let matcher = state.edges[MATCHER];
			let source = state.edges[SOURCE];
			let position = state.word(POSITION);
			let found = if matcher == Id::NONE {
				text_match::Step::Done
			} else {
				text_match::step(heap, matcher)
			};
			let end = match found {
				text_match::Step::Pending => return Ok(Step::Pending),
				text_match::Step::Found(found) => found.index,
				text_match::Step::Done if position == 0 => {
					append_piece(heap, state, text::operand(source))?;
					return Ok(array_result(heap, output));
				}
				text_match::Step::Done => {
					state.edges[MATCHER] = Id::NONE;
					heap.read(source).word(0)
				}
			};
			state.edges[WRITER] = text::start_output(heap)?;
			state.set_word(PIECE_END, end);
			state.data[PHASE] = COPY;
			heap.write(id, state);
			Step::Pending
		}
		COPY => copy(heap, id, state)?,
		DONE => array_result(heap, output),
		INVALID => Step::TypeError,
		_ => unreachable!(),
	})
}

fn copy(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
) -> Result<Step, MemoryError> {
	let position = state.word(POSITION);
	let writer = state.edges[WRITER];
	if position < state.word(PIECE_END) {
		let (unit, chunk, offset) =
			text::read_unit(heap, state.edges[CURSOR], state.data[OFFSET]);
		text::write_point(heap, writer, u32::from(unit))?;
		set_position(&mut state, position + 1, chunk, offset);
	} else {
		let output = state.edges[OUTPUT];
		let room = append_piece(heap, state, text::output(heap, writer))?;
		let matcher = state.edges[MATCHER];
		if matcher == Id::NONE || !room {
			return Ok(array_result(heap, output));
		}
		let found = text_match::matched(heap.read(matcher)).unwrap();
		let next = found.index + state.word(DELIMITER_LENGTH);
		if !text_match::resume_at(
			heap,
			matcher,
			next,
			found.chunk,
			found.offset,
		) {
			state.edges[MATCHER] = Id::NONE;
		}
		set_position(&mut state, next, found.chunk, found.offset);
		state.edges[WRITER] = Id::NONE;
		state.data[PHASE] = FIND;
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

fn append_piece(
	heap: &mut Heap<'_>,
	state: Record,
	value: Record,
) -> Result<bool, MemoryError> {
	let output = state.edges[OUTPUT];
	let length = array::length(heap, output);
	let limit = state.word(LIMIT);
	if length >= limit {
		return Ok(false);
	}
	array::append(heap, output, Some(value))?;
	Ok(length + 1 < limit)
}

fn set_position(state: &mut Record, index: u32, chunk: Id, offset: u8) {
	state.edges[CURSOR] = chunk;
	state.set_word(POSITION, index);
	state.data[OFFSET] = offset;
}

fn array_result(heap: &Heap<'_>, id: Id) -> Step {
	Step::Done(object::from_id(heap, id).unwrap())
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let stack = value.edges[0];
	state.data[PHASE] = match state.data[PHASE] {
		HOOK if object::is_nullish(value) => SOURCE_STRING,
		HOOK if !intrinsic::callable(value) => INVALID,
		HOOK | CALL_HOOK => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			state.edges[OUTPUT] = slot;
			if state.data[PHASE] == HOOK {
				CALL_HOOK
			} else {
				HOOK_RESULT
			}
		}
		SOURCE_STRING => {
			state.edges[SOURCE] = value.edges[1];
			let limit = argument(heap, state.edges[LIMIT_ARG]);
			if undefined(limit) {
				finish_limit(heap, &mut state)
			} else {
				CONVERT_LIMIT
			}
		}
		CONVERT_LIMIT => {
			state.set_word(
				LIMIT,
				truncated_modulo(Value::decode(&value).unwrap().numeric(), 32),
			);
			finish_limit(heap, &mut state)
		}
		SEPARATOR_STRING => {
			state.edges[SEPARATOR] = value.edges[1];
			PREPARE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	stack
}

fn finish_limit(heap: &Heap<'_>, state: &mut Record) -> u8 {
	state.edges[LIMIT_ARG] = Id::NONE;
	let separator = argument(heap, state.edges[SEPARATOR]);
	if undefined(separator) {
		state.edges[SEPARATOR] = Id::NONE;
		PREPARE
	} else {
		SEPARATOR_STRING
	}
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let phase = state.data[PHASE];
	let [source, separator, limit, output, cursor] = state.edges;
	match phase {
		HOOK | CALL_HOOK | HOOK_RESULT | SOURCE_STRING | INVALID => {
			is(source, Kind::Operand)
				&& optional(separator, Kind::Operand)
				&& (phase == SOURCE_STRING || is(separator, Kind::Operand))
				&& optional(limit, Kind::Operand)
				&& cursor == Id::NONE
				&& if matches!(phase, CALL_HOOK | HOOK_RESULT) {
					is(output, Kind::Operand)
						&& (phase != CALL_HOOK
							|| intrinsic::callable(heap.read(output)))
				} else {
					output == Id::NONE
				}
		}
		CONVERT_LIMIT | SEPARATOR_STRING | PREPARE => {
			is(source, Kind::Text)
				&& output == Id::NONE
				&& cursor == Id::NONE
				&& match phase {
					CONVERT_LIMIT => {
						is(limit, Kind::Operand)
							&& optional(separator, Kind::Operand)
					}
					SEPARATOR_STRING => {
						limit == Id::NONE && is(separator, Kind::Operand)
					}
					_ => limit == Id::NONE && optional(separator, Kind::Text),
				}
		}
		UNITS | FIND | COPY | DONE => {
			let Some(source) =
				heap.get(source).filter(|entry| entry.kind == Kind::Text)
			else {
				return false;
			};
			let position = state.word(POSITION);
			let end = state.word(PIECE_END);
			let valid_matcher = |piece_end| {
				limit == Id::NONE
					|| (is(limit, Kind::TextMatch)
						&& text_match::valid_split(
							heap,
							heap.read(limit),
							state.edges[SOURCE],
							state.word(DELIMITER_LENGTH),
							position,
							piece_end,
						))
			};
			is(output, Kind::Array)
				&& position <= source.word(0)
				&& (cursor == Id::NONE) == (position == source.word(0))
				&& syntax::valid_cursor(heap, cursor, state.data[OFFSET])
				&& if phase == COPY {
					position <= end
						&& end <= source.word(0)
						&& is(separator, Kind::TextBuilder)
						&& valid_matcher(Some(end))
						&& (limit != Id::NONE || end == source.word(0))
				} else {
					separator == Id::NONE
						&& if phase == FIND {
							valid_matcher(None)
						} else {
							limit == Id::NONE
						}
				}
		}
		_ => false,
	}
}
