use super::operation::{Step, internal_call, operand, scalar};
use super::*;
use crate::array;
use crate::compiler::Op as Instruction;

const RECEIVER: usize = 0;
const INPUT: usize = 1;
const CURSOR: usize = 2;
const OUTPUT: usize = 3;
const MODE: usize = 0;
const FLAGS_FOUND: usize = 2;
const OFFSET: usize = 3;
const RAW_RESULTS: usize = 7;
const INDEX: usize = 8;

pub(super) const ENTRY: u8 = 0;
const READ_FLAGS: u8 = 1;
const CONVERT_FLAGS: u8 = 2;
const SCAN_FLAGS: u8 = 3;
const RESET_INDEX: u8 = 4;
const BUILD_ARRAY: u8 = 5;
const EXEC: u8 = 6;
const READ_MATCH: u8 = 7;
const CONVERT_MATCH: u8 = 8;
const APPEND: u8 = 9;
const READ_INDEX: u8 = 10;
const CONVERT_INDEX: u8 = 11;
const ADVANCE_INDEX: u8 = 12;
const WRITE_INDEX: u8 = 13;
const DONE: u8 = 14;
const DONE_GLOBAL: u8 = 15;
const APPEND_RESULT: u8 = 16;

pub(super) fn configure(state: &mut Record, raw_results: bool) {
	state.data[FLAGS_FOUND] = 0;
	state.data[RAW_RESULTS] = u8::from(raw_results);
}

fn flag_cursor(state: Record) -> Position {
	Position {
		chunk: state.edges[CURSOR],
		offset: state.data[OFFSET],
	}
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
) -> Result<Step, MemoryError> {
	let receiver = operand(heap, state.edges[RECEIVER]);
	let input = state.edges[INPUT];
	let cursor = state.edges[CURSOR];
	let output = state.edges[OUTPUT];
	let raw_results = state.data[RAW_RESULTS] != 0;
	let global = state.data[FLAGS_FOUND] & GLOBAL != 0;
	let request = match state.data[MODE] {
		ENTRY => {
			if crate::coercion::is_primitive(receiver) {
				Step::Type
			} else {
				Step::Convert(Instruction::ToString, operand(heap, input))
			}
		}
		READ_FLAGS => Step::Read(receiver, "flags"),
		CONVERT_FLAGS | CONVERT_MATCH => {
			Step::Convert(Instruction::ToString, operand(heap, cursor))
		}
		SCAN_FLAGS => {
			if let Some((point, next)) = flag_cursor(state).read(heap, false) {
				state.data[FLAGS_FOUND] |= match point {
					0x67 => GLOBAL,
					0x75 => UNICODE,
					0x76 => UNICODE_SETS,
					_ => 0,
				};
				state.edges[CURSOR] = next.chunk;
				state.data[OFFSET] = next.offset;
			} else {
				state.data[MODE] = if global {
					RESET_INDEX
				} else if raw_results {
					BUILD_ARRAY
				} else {
					EXEC
				};
			}
			Step::Pending
		}
		RESET_INDEX => {
			Step::Write(receiver, "lastIndex", scalar(Value::Number(0.0)))
		}
		BUILD_ARRAY => {
			state.edges[OUTPUT] = array::allocate(heap, 0)?;
			state.data[MODE] = EXEC;
			Step::Pending
		}
		EXEC => {
			internal_call(Builtin::RegExpExec, receiver, text::operand(input))
		}
		READ_MATCH => Step::Read(operand(heap, cursor), "0"),
		APPEND_RESULT => {
			array::append(heap, output, Some(operand(heap, cursor)))?;
			state.data[MODE] = if global {
				READ_MATCH
			} else {
				state.edges[CURSOR] = Id::NONE;
				DONE_GLOBAL
			};
			Step::Pending
		}
		APPEND => {
			if !raw_results {
				array::append(heap, output, Some(text::operand(cursor)))?;
			}
			state.data[MODE] = if heap.read(cursor).word(0) == 0 {
				READ_INDEX
			} else {
				EXEC
			};
			state.edges[CURSOR] = Id::NONE;
			Step::Pending
		}
		READ_INDEX => Step::Read(receiver, "lastIndex"),
		CONVERT_INDEX => {
			Step::Convert(Instruction::Positive, operand(heap, cursor))
		}
		ADVANCE_INDEX => {
			let index = state.number(INDEX);
			let text = heap.read(input);
			let width = if state.data[FLAGS_FOUND] & UNICODE_MODE == 0
				|| index + 1 >= u64::from(text.word(0))
			{
				Some(1)
			} else if cursor == Id::NONE {
				state.edges[CURSOR] =
					text::start_access(heap, input, index as u32)?;
				None
			} else {
				text::access_code_point(heap, cursor)
					.map(|point| 1 + u64::from(point > 0xffff))
			};
			if let Some(width) = width {
				state.edges[CURSOR] = Id::NONE;
				state.set_number(INDEX, index + width);
				state.data[MODE] = WRITE_INDEX;
			}
			Step::Pending
		}
		WRITE_INDEX => Step::Write(
			receiver,
			"lastIndex",
			scalar(Value::Number(state.number(INDEX) as f64)),
		),
		DONE => Step::Done(operand(heap, cursor)),
		DONE_GLOBAL => {
			Step::Done(if !raw_results && array::length(heap, output) == 0 {
				scalar(Value::Null)
			} else {
				object::from_id(heap, output).unwrap()
			})
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(request)
}

pub(super) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	slot: Id,
) {
	let value = heap.read(slot);
	state.data[MODE] = match state.data[MODE] {
		ENTRY => {
			state.edges[INPUT] = value.edges[1];
			READ_FLAGS
		}
		READ_FLAGS => {
			state.edges[CURSOR] = slot;
			CONVERT_FLAGS
		}
		CONVERT_FLAGS => {
			state.edges[CURSOR] = heap.read(value.edges[1]).edges[0];
			SCAN_FLAGS
		}
		RESET_INDEX => BUILD_ARRAY,
		EXEC if state.edges[OUTPUT] == Id::NONE => {
			state.edges[CURSOR] = slot;
			DONE
		}
		EXEC if object::is_nullish(value) => DONE_GLOBAL,
		EXEC => {
			state.edges[CURSOR] = slot;
			if state.data[RAW_RESULTS] != 0 {
				APPEND_RESULT
			} else {
				READ_MATCH
			}
		}
		READ_MATCH => {
			state.edges[CURSOR] = slot;
			CONVERT_MATCH
		}
		CONVERT_MATCH => {
			state.edges[CURSOR] = value.edges[1];
			APPEND
		}
		READ_INDEX => {
			state.edges[CURSOR] = slot;
			CONVERT_INDEX
		}
		CONVERT_INDEX => {
			let index = crate::apply_arguments::to_length(
				Value::decode(&value).unwrap().numeric(),
			);
			state.set_number(INDEX, index);
			state.edges[CURSOR] = Id::NONE;
			ADVANCE_INDEX
		}
		WRITE_INDEX => EXEC,
		_ => unreachable!(),
	};
	heap.write(id, state);
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [receiver, input, cursor, output, unused] = state.edges;
	let mode = state.data[MODE];
	let global = state.data[FLAGS_FOUND] & GLOBAL != 0;
	let raw = state.data[RAW_RESULTS] != 0;
	optional(heap, receiver, Kind::Operand)
		&& unused == Id::NONE
		&& state.data[RAW_RESULTS] <= 1
		&& state.data[FLAGS_FOUND] & !(GLOBAL | UNICODE_MODE) == 0
		&& state.number(INDEX) <= 1 << 53
		&& if mode == ENTRY {
			optional(heap, input, Kind::Operand)
		} else {
			is(heap, input, Kind::Text)
		}
		&& if matches!(
			mode,
			READ_MATCH..=WRITE_INDEX | DONE_GLOBAL | APPEND_RESULT
		) || mode == EXEC && (global || raw)
		{
			(global || raw) && is(heap, output, Kind::Array)
		} else {
			output == Id::NONE
		}
		&& match mode {
			ENTRY | READ_FLAGS | RESET_INDEX | BUILD_ARRAY | EXEC
			| READ_INDEX | WRITE_INDEX | DONE_GLOBAL => cursor == Id::NONE,
			CONVERT_FLAGS | READ_MATCH | CONVERT_MATCH | CONVERT_INDEX
			| DONE => is(heap, cursor, Kind::Operand),
			APPEND_RESULT => raw && is(heap, cursor, Kind::Operand),
			SCAN_FLAGS => flag_cursor(state).valid(heap),
			APPEND => is(heap, cursor, Kind::Text),
			ADVANCE_INDEX => optional(heap, cursor, Kind::TextAccess),
			_ => false,
		}
}
