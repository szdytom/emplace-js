use super::{Step, species};
use crate::apply_arguments::{Request, to_length};
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::regexp::operation::{operand, scalar, undefined};
use crate::regexp::{Position, UNICODE_MODE, is, optional};
use crate::{MemoryError, Value, array, object, text, truncated_modulo};

const SPECIES: usize = 0;
const LIMIT_OR_CURSOR: usize = 1;
const OUTPUT: usize = 2;
const RESULT: usize = 3;
const TEMP: usize = 4;
const PHASE: usize = 0;
const TAIL: usize = 1;
const LIMIT: usize = 4;
const CAPTURE_COUNT: usize = 8;
const NEXT_CAPTURE: usize = 16;
const MATCH_END: usize = 24;

const PIECE: usize = 0;
const SEARCH: usize = 1;
const WRITER: usize = 2;
const PIECE_OFFSET: usize = 0;
const SEARCH_OFFSET: usize = 1;
const PIECE_INDEX: usize = 4;
const SEARCH_INDEX: usize = 8;

const PREPARE: u8 = 0;
const CONVERT_LIMIT: u8 = 1;
const INIT: u8 = 2;
const EMPTY_EXEC: u8 = 3;
const EMPTY_APPEND: u8 = 4;
const SET_INDEX: u8 = 5;
const EXEC: u8 = 6;
const ADVANCE: u8 = 7;
const READ_END: u8 = 8;
const CONVERT_END: u8 = 9;
const START_PIECE: u8 = 10;
const COPY: u8 = 11;
const READ_LENGTH: u8 = 12;
const CONVERT_LENGTH: u8 = 13;
const READ_CAPTURE: u8 = 14;
const APPEND_CAPTURE: u8 = 15;
const ALIGN_START: u8 = 16;
const ALIGN: u8 = 17;
const DONE: u8 = 18;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::RegExpSplit);
	state.edges[SPECIES] = species::start(heap, receiver, arguments, true)?;
	state.edges[LIMIT_OR_CURSOR] = operand(heap, arguments).edges[0];
	state.set_word(LIMIT, u32::MAX);
	heap.allocate(state)
}

fn position(cursor: Record, edge: usize, offset: usize) -> Position {
	Position {
		chunk: cursor.edges[edge],
		offset: cursor.data[offset],
	}
}

fn update_piece(cursor: &mut Record, position: Position, index: u32) {
	cursor.edges[PIECE] = position.chunk;
	cursor.data[PIECE_OFFSET] = position.offset;
	cursor.set_word(PIECE_INDEX, index);
}

fn output_full(heap: &Heap<'_>, state: Record) -> bool {
	array::length(heap, state.edges[OUTPUT]) >= state.word(LIMIT)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let preparation = state.edges[SPECIES];
	let cursor_id = state.edges[LIMIT_OR_CURSOR];
	let phase = state.data[PHASE];
	if phase == PREPARE {
		if let Some(step) = species::step(heap, preparation)? {
			return Ok(step);
		}
		state.edges[OUTPUT] = array::allocate(heap, 0)?;
		state.data[PHASE] = if undefined(operand(heap, cursor_id)) {
			state.edges[LIMIT_OR_CURSOR] = Id::NONE;
			INIT
		} else {
			CONVERT_LIMIT
		};
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	let source = species::source(heap, preparation);
	let input = heap.read(source);
	let length = input.word(0);
	let splitter = species::matcher(heap, preparation);
	let output = state.edges[OUTPUT];
	let mut cursor = heap
		.get(cursor_id)
		.unwrap_or_else(|| Record::new(Kind::RegExpSplitCursor));
	let piece = cursor.word(PIECE_INDEX);
	let search = cursor.word(SEARCH_INDEX);
	state.data[PHASE] = match phase {
		CONVERT_LIMIT => {
			return Ok(Step::Convert(Op::Positive, heap.read(cursor_id)));
		}
		INIT if state.word(LIMIT) == 0 => DONE,
		INIT if length == 0 => EMPTY_EXEC,
		INIT => {
			cursor.edges[PIECE] = input.edges[0];
			cursor.edges[SEARCH] = input.edges[0];
			state.edges[LIMIT_OR_CURSOR] = heap.allocate(cursor)?;
			SET_INDEX
		}
		EMPTY_EXEC | EXEC => {
			return Ok(Step::Exec {
				receiver: splitter,
				input: text::operand(source),
			});
		}
		EMPTY_APPEND => {
			array::append(heap, output, Some(text::operand(source)))?;
			DONE
		}
		SET_INDEX if search == length => {
			state.data[TAIL] = 1;
			START_PIECE
		}
		SET_INDEX => {
			return Ok(Step::Request(Request::SetNamed {
				receiver: splitter,
				name: "lastIndex",
				value: scalar(Value::Number(f64::from(search))),
			}));
		}
		ADVANCE => {
			let unicode = species::flags(heap, preparation) & UNICODE_MODE != 0;
			let (point, after) = position(cursor, SEARCH, SEARCH_OFFSET)
				.read(heap, unicode)
				.unwrap();
			cursor.edges[SEARCH] = after.chunk;
			cursor.data[SEARCH_OFFSET] = after.offset;
			cursor
				.set_word(SEARCH_INDEX, search + 1 + u32::from(point > 0xffff));
			state.edges[RESULT] = Id::NONE;
			SET_INDEX
		}
		READ_END => {
			return Ok(Step::Request(Request::Named {
				receiver: splitter,
				name: "lastIndex",
			}));
		}
		CONVERT_END | CONVERT_LENGTH => {
			return Ok(Step::Convert(
				Op::Positive,
				heap.read(state.edges[TEMP]),
			));
		}
		START_PIECE => {
			cursor.edges[WRITER] = text::start_output(heap)?;
			COPY
		}
		COPY if piece < search => {
			let (unit, next) = position(cursor, PIECE, PIECE_OFFSET)
				.read(heap, false)
				.unwrap();
			match text::write_point(heap, cursor.edges[WRITER], unit) {
				Ok(()) => {}
				Err(MemoryError::UnsupportedCapacity) => {
					return Ok(Step::Range);
				}
				Err(error) => return Err(error),
			}
			update_piece(&mut cursor, next, piece + 1);
			COPY
		}
		COPY => {
			array::append(
				heap,
				output,
				Some(text::output(heap, cursor.edges[WRITER])),
			)?;
			cursor.edges[WRITER] = Id::NONE;
			if state.data[TAIL] != 0 || output_full(heap, state) {
				DONE
			} else {
				READ_LENGTH
			}
		}
		READ_LENGTH => {
			return Ok(Step::Request(Request::Length(
				heap.read(state.edges[RESULT]),
			)));
		}
		READ_CAPTURE
			if state.number(NEXT_CAPTURE) > state.number(CAPTURE_COUNT) =>
		{
			ALIGN_START
		}
		READ_CAPTURE => {
			return Ok(Step::Request(Request::Element {
				receiver: heap.read(state.edges[RESULT]),
				index: state.number(NEXT_CAPTURE),
			}));
		}
		APPEND_CAPTURE => {
			array::append(heap, output, Some(heap.read(state.edges[TEMP])))?;
			state.edges[TEMP] = Id::NONE;
			state.set_number(NEXT_CAPTURE, state.number(NEXT_CAPTURE) + 1);
			if output_full(heap, state) {
				DONE
			} else {
				READ_CAPTURE
			}
		}
		ALIGN_START => {
			state.edges[RESULT] = Id::NONE;
			if state.word(MATCH_END) < piece {
				update_piece(
					&mut cursor,
					Position {
						chunk: input.edges[0],
						offset: 0,
					},
					0,
				);
			}
			ALIGN
		}
		ALIGN if piece < state.word(MATCH_END) => {
			let (_, next) = position(cursor, PIECE, PIECE_OFFSET)
				.read(heap, false)
				.unwrap();
			update_piece(&mut cursor, next, piece + 1);
			ALIGN
		}
		ALIGN => {
			cursor.edges[SEARCH] = cursor.edges[PIECE];
			cursor.data[SEARCH_OFFSET] = cursor.data[PIECE_OFFSET];
			cursor.set_word(SEARCH_INDEX, piece);
			SET_INDEX
		}
		DONE => return Ok(Step::Done(object::from_id(heap, output).unwrap())),
		_ => unreachable!(),
	};
	if state.data[PHASE] == DONE {
		state.edges[LIMIT_OR_CURSOR] = Id::NONE;
		state.edges[RESULT] = Id::NONE;
	} else if is(heap, cursor_id, Kind::RegExpSplitCursor) {
		heap.write(cursor_id, cursor);
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	let preparation = state.edges[SPECIES];
	let stack = value.edges[0];
	if state.data[PHASE] == PREPARE {
		species::receive(heap, preparation, slot);
		return stack;
	}
	state.data[PHASE] = match state.data[PHASE] {
		CONVERT_LIMIT => {
			state.set_word(
				LIMIT,
				truncated_modulo(Value::decode(&value).unwrap().numeric(), 32),
			);
			state.edges[LIMIT_OR_CURSOR] = Id::NONE;
			INIT
		}
		EMPTY_EXEC => {
			if object::is_nullish(value) {
				EMPTY_APPEND
			} else {
				DONE
			}
		}
		SET_INDEX => EXEC,
		EXEC if object::is_nullish(value) => ADVANCE,
		EXEC => {
			state.edges[RESULT] = slot;
			READ_END
		}
		READ_END | READ_LENGTH => {
			state.edges[TEMP] = slot;
			state.data[PHASE] + 1
		}
		CONVERT_END => {
			let length = heap.read(species::source(heap, preparation)).word(0);
			let end = to_length(Value::decode(&value).unwrap().numeric())
				.min(u64::from(length)) as u32;
			state.set_word(MATCH_END, end);
			state.edges[TEMP] = Id::NONE;
			if end == heap.read(state.edges[LIMIT_OR_CURSOR]).word(PIECE_INDEX)
			{
				ADVANCE
			} else {
				START_PIECE
			}
		}
		CONVERT_LENGTH => {
			let length = to_length(Value::decode(&value).unwrap().numeric());
			state.set_number(CAPTURE_COUNT, length.saturating_sub(1));
			state.set_number(NEXT_CAPTURE, 1);
			state.edges[TEMP] = Id::NONE;
			READ_CAPTURE
		}
		READ_CAPTURE => {
			state.edges[TEMP] = slot;
			APPEND_CAPTURE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	stack
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	if state.kind == Kind::RegExpSplitCursor {
		return position(state, PIECE, PIECE_OFFSET).valid(heap)
			&& position(state, SEARCH, SEARCH_OFFSET).valid(heap)
			&& optional(heap, state.edges[WRITER], Kind::TextBuilder)
			&& state.edges[3..].iter().all(|&edge| edge == Id::NONE);
	}
	let [preparation, cursor, output, result, temp] = state.edges;
	let phase = state.data[PHASE];
	if phase == PREPARE {
		return is(heap, preparation, Kind::RegExpSpecies)
			&& optional(heap, cursor, Kind::Operand)
			&& [output, result, temp]
				.into_iter()
				.all(|edge| edge == Id::NONE);
	}
	if !species::ready(heap, preparation)
		|| !is(heap, output, Kind::Array)
		|| phase > DONE
	{
		return false;
	}
	(if phase == CONVERT_LIMIT {
		is(heap, cursor, Kind::Operand)
	} else if (SET_INDEX..=ALIGN).contains(&phase) {
		heap.get(cursor).is_some_and(|cursor| {
			let Some(input) = heap.get(species::source(heap, preparation))
			else {
				return false;
			};
			let length = input.word(0);
			cursor.kind == Kind::RegExpSplitCursor
				&& cursor.word(PIECE_INDEX) <= length
				&& cursor.word(SEARCH_INDEX) <= length
				&& (cursor.word(PIECE_INDEX) == length)
					== (cursor.edges[PIECE] == Id::NONE)
				&& (cursor.word(SEARCH_INDEX) == length)
					== (cursor.edges[SEARCH] == Id::NONE)
				&& (phase != COPY
					|| cursor.word(PIECE_INDEX) <= cursor.word(SEARCH_INDEX))
				&& (phase == COPY) == (cursor.edges[WRITER] != Id::NONE)
				&& state.word(MATCH_END) <= length
		})
	} else {
		cursor == Id::NONE
	}) && state.data[TAIL] <= 1
		&& (if matches!(phase, ADVANCE | START_PIECE | COPY) {
			optional(heap, result, Kind::Operand)
		} else if (READ_END..=ALIGN_START).contains(&phase) {
			is(heap, result, Kind::Operand)
		} else {
			result == Id::NONE
		})
		&& (if matches!(phase, CONVERT_END | CONVERT_LENGTH | APPEND_CAPTURE) {
			is(heap, temp, Kind::Operand)
		} else {
			temp == Id::NONE
		})
}
