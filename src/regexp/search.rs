use super::operation::{Step, internal_call, operand, scalar};
use super::*;
use crate::compiler::Op as Instruction;
use crate::{coercion, equality, symbol};

const RECEIVER: usize = 0;
const INPUT: usize = 1;
const SAVED: usize = 2;
const RESULT: usize = 3;
const COMPARISON: usize = 4;
const MODE: usize = 0;

const REGEXP_INPUT: u8 = 0;
const READ_PREVIOUS: u8 = 1;
const WRITE_ZERO: u8 = 2;
const EXEC: u8 = 3;
const READ_CURRENT: u8 = 4;
const COMPARE: u8 = 5;
const RESTORE: u8 = 6;
const READ_RESULT: u8 = 7;

const STRING_LOOKUP: u8 = 8;
const STRING_INPUT: u8 = 9;
const STRING_CREATE: u8 = 10;
const STRING_INVOKE: u8 = 11;
const STRING_CALL: u8 = 12;
const STRING_CALL_CREATED: u8 = 13;
const DONE: u8 = 14;

pub(super) fn supports(builtin: Builtin) -> bool {
	matches!(
		builtin,
		Builtin::RegExpSearch
			| Builtin::StringSearchRegExp
			| Builtin::StringMatchRegExp
	)
}

pub(super) fn entry(builtin: Builtin) -> u8 {
	if builtin == Builtin::RegExpSearch {
		REGEXP_INPUT
	} else {
		STRING_LOOKUP
	}
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	builtin: Builtin,
) -> Result<Step, MemoryError> {
	let receiver = operand(heap, state.edges[RECEIVER]);
	let input = state.edges[INPUT];
	let saved = state.edges[SAVED];
	let result = operand(heap, state.edges[RESULT]);
	let hook = if builtin == Builtin::StringMatchRegExp {
		symbol::MATCH
	} else {
		symbol::SEARCH
	};
	let request = match state.data[MODE] {
		REGEXP_INPUT => {
			if coercion::is_primitive(receiver) {
				Step::Type
			} else {
				Step::Convert(Instruction::ToString, operand(heap, input))
			}
		}
		READ_PREVIOUS | READ_CURRENT => Step::Read(receiver, "lastIndex"),
		WRITE_ZERO => {
			Step::Write(receiver, "lastIndex", scalar(Value::Number(0.0)))
		}
		EXEC => {
			internal_call(Builtin::RegExpExec, receiver, text::operand(input))
		}
		COMPARE => {
			let current = operand(heap, input);
			let previous = operand(heap, saved);
			if let Some(equal) = equality::compare(
				heap,
				&mut state.edges[COMPARISON],
				current,
				previous,
				equality::Mode::SameValue,
			)? {
				state.edges[COMPARISON] = Id::NONE;
				state.data[MODE] = if equal { READ_RESULT } else { RESTORE };
			}
			Step::Pending
		}
		RESTORE => Step::Write(receiver, "lastIndex", operand(heap, saved)),
		READ_RESULT => {
			if object::is_nullish(result) {
				Step::Done(scalar(Value::Number(-1.0)))
			} else {
				Step::Read(result, "index")
			}
		}
		STRING_LOOKUP => {
			let regexp = operand(heap, input);
			if object::is_nullish(receiver) {
				Step::Type
			} else if object::is_nullish(regexp) {
				state.data[MODE] = STRING_INPUT;
				Step::Pending
			} else {
				Step::ReadSymbol(regexp, hook)
			}
		}
		STRING_INPUT => Step::Convert(Instruction::ToString, receiver),
		STRING_CREATE => internal_call(
			Builtin::RegExp,
			Record::new(Kind::Operand),
			operand(heap, input),
		),
		STRING_INVOKE => Step::ReadSymbol(operand(heap, input), hook),
		STRING_CALL | STRING_CALL_CREATED => {
			if intrinsic::callable(result) {
				let argument = if state.data[MODE] == STRING_CALL {
					receiver
				} else {
					text::operand(saved)
				};
				Step::Call {
					method: result,
					receiver: operand(heap, input),
					argument,
				}
			} else {
				Step::Type
			}
		}
		DONE => Step::Done(result),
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
		REGEXP_INPUT => {
			state.edges[INPUT] = value.edges[1];
			READ_PREVIOUS
		}
		READ_PREVIOUS => {
			state.edges[SAVED] = slot;
			if crate::evaluation::same_value(
				&value,
				&scalar(Value::Number(0.0)),
			) {
				EXEC
			} else {
				WRITE_ZERO
			}
		}
		WRITE_ZERO => EXEC,
		EXEC => {
			state.edges[RESULT] = slot;
			READ_CURRENT
		}
		READ_CURRENT => {
			state.edges[INPUT] = slot;
			COMPARE
		}
		RESTORE => READ_RESULT,
		STRING_LOOKUP if object::is_nullish(value) => STRING_INPUT,
		STRING_LOOKUP | STRING_INVOKE => {
			state.edges[RESULT] = slot;
			if state.data[MODE] == STRING_LOOKUP {
				STRING_CALL
			} else {
				STRING_CALL_CREATED
			}
		}
		STRING_INPUT => {
			state.edges[SAVED] = value.edges[1];
			STRING_CREATE
		}
		STRING_CREATE => {
			state.edges[INPUT] = slot;
			STRING_INVOKE
		}
		READ_RESULT | STRING_CALL | STRING_CALL_CREATED => {
			state.edges[RESULT] = slot;
			DONE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
}

pub(super) fn valid(heap: &Heap<'_>, state: Record, builtin: Builtin) -> bool {
	let [receiver, input, saved, result, comparison] = state.edges;
	let operand = |id| is(heap, id, Kind::Operand);
	let mode = state.data[MODE];
	optional(heap, receiver, Kind::Operand)
		&& (comparison == Id::NONE
			|| mode == COMPARE && equality::valid_cursor(heap, comparison))
		&& match (builtin, mode) {
			(Builtin::RegExpSearch, REGEXP_INPUT)
			| (
				Builtin::StringSearchRegExp | Builtin::StringMatchRegExp,
				STRING_LOOKUP | STRING_INPUT,
			) => {
				optional(heap, input, Kind::Operand)
					&& saved == Id::NONE
					&& result == Id::NONE
			}
			(Builtin::RegExpSearch, READ_PREVIOUS) => {
				is(heap, input, Kind::Text)
					&& saved == Id::NONE
					&& result == Id::NONE
			}
			(Builtin::RegExpSearch, WRITE_ZERO | EXEC | READ_CURRENT) => {
				is(heap, input, Kind::Text)
					&& operand(saved)
					&& if mode == READ_CURRENT {
						operand(result)
					} else {
						result == Id::NONE
					}
			}
			(Builtin::RegExpSearch, COMPARE | RESTORE | READ_RESULT | DONE) => {
				operand(input) && operand(saved) && operand(result)
			}
			(
				Builtin::StringSearchRegExp | Builtin::StringMatchRegExp,
				STRING_CREATE | STRING_INVOKE,
			) => {
				optional(heap, input, Kind::Operand)
					&& is(heap, saved, Kind::Text)
					&& result == Id::NONE
			}
			(
				Builtin::StringSearchRegExp | Builtin::StringMatchRegExp,
				STRING_CALL | STRING_CALL_CREATED | DONE,
			) => {
				operand(input)
					&& optional(heap, saved, Kind::Text)
					&& operand(result)
			}
			_ => false,
		}
}
