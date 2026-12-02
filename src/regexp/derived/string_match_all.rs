use super::Step;
use crate::apply_arguments::Request;
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::regexp::{
	Position, backing, is,
	operation::{operand, undefined},
	optional,
};
use crate::{
	MemoryError, coercion, evaluation, intrinsic, object, symbol, text,
};

const SOURCE: usize = 0;
const PATTERN: usize = 1;
const TEMP: usize = 2;
const PHASE: usize = 0;
const OFFSET: usize = 1;
const IS_REGEXP: u8 = 0;
const READ_FLAGS: u8 = 1;
const CONVERT_FLAGS: u8 = 2;
const SCAN_FLAGS: u8 = 3;
const READ_HOOK: u8 = 4;
const CALL_HOOK: u8 = 5;
const CONVERT_SOURCE: u8 = 6;
const PREPARE_GLOBAL: u8 = 7;
const CREATE: u8 = 8;
const READ_FALLBACK: u8 = 9;
const CALL_FALLBACK: u8 = 10;
const DONE: u8 = 11;
const INVALID: u8 = 12;
const INVALID_FALLBACK: u8 = 13;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	pattern: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::StringMatchAll);
	state.edges[SOURCE] = receiver;
	state.edges[PATTERN] = pattern;
	let value = operand(heap, pattern);
	state.data[PHASE] = if object::is_nullish(value) {
		CONVERT_SOURCE
	} else if coercion::is_primitive(value) {
		READ_HOOK
	} else {
		IS_REGEXP
	};
	heap.allocate(state)
}

pub(super) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let phase = state.data[PHASE];
	let source = state.edges[SOURCE];
	let receiver = operand(heap, state.edges[PATTERN]);
	let temp = state.edges[TEMP];
	let next = match phase {
		IS_REGEXP | READ_HOOK | READ_FALLBACK => {
			Step::Request(Request::Symbol {
				receiver,
				index: if phase == IS_REGEXP {
					symbol::MATCH
				} else {
					symbol::MATCH_ALL
				},
			})
		}
		READ_FLAGS => Step::Request(Request::Named {
			receiver,
			name: "flags",
		}),
		CONVERT_FLAGS => Step::Convert(Op::ToString, heap.read(temp)),
		SCAN_FLAGS => {
			let position = Position {
				chunk: temp,
				offset: state.data[OFFSET],
			};
			let Some((unit, after)) = position.read(heap, false) else {
				return Ok(Step::Type);
			};
			if unit == u32::from(b'g') {
				state.data[PHASE] = READ_HOOK;
				state.edges[TEMP] = Id::NONE;
				state.data[OFFSET] = 0;
			} else {
				state.edges[TEMP] = after.chunk;
				state.data[OFFSET] = after.offset;
			}
			Step::Pending
		}
		CALL_HOOK | CALL_FALLBACK => Step::Call {
			method: heap.read(temp),
			receiver,
			argument: if phase == CALL_HOOK {
				heap.read(source)
			} else {
				text::operand(source)
			},
		},
		CONVERT_SOURCE => Step::Convert(Op::ToString, heap.read(source)),
		PREPARE_GLOBAL => {
			state.edges[TEMP] = text::ascii(heap, "g")?;
			state.data[PHASE] = CREATE;
			Step::Pending
		}
		CREATE => Step::CreateGlobal {
			pattern: receiver,
			flags: text::operand(temp),
		},
		DONE => Step::Done(heap.read(temp)),
		INVALID | INVALID_FALLBACK => Step::Type,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(next)
}

pub(super) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let phase = state.data[PHASE];
	let value = heap.read(slot);
	state.data[PHASE] = match phase {
		IS_REGEXP => {
			let yes = if undefined(value) {
				backing(heap, heap.read(state.edges[PATTERN])).is_some()
			} else {
				evaluation::truthy(heap, &value)
			};
			if yes { READ_FLAGS } else { READ_HOOK }
		}
		READ_FLAGS if object::is_nullish(value) => INVALID,
		READ_FLAGS => {
			state.edges[TEMP] = slot;
			CONVERT_FLAGS
		}
		CONVERT_FLAGS => {
			state.edges[TEMP] = heap.read(value.edges[1]).edges[0];
			SCAN_FLAGS
		}
		READ_HOOK if object::is_nullish(value) => CONVERT_SOURCE,
		READ_HOOK | READ_FALLBACK if intrinsic::callable(value) => {
			state.edges[TEMP] = slot;
			if phase == READ_HOOK {
				CALL_HOOK
			} else {
				CALL_FALLBACK
			}
		}
		READ_HOOK => INVALID,
		READ_FALLBACK => INVALID_FALLBACK,
		CONVERT_SOURCE => {
			state.edges[SOURCE] = value.edges[1];
			PREPARE_GLOBAL
		}
		CREATE => {
			state.edges[PATTERN] = slot;
			state.edges[TEMP] = Id::NONE;
			READ_FALLBACK
		}
		CALL_HOOK | CALL_FALLBACK => {
			state.edges[SOURCE] = Id::NONE;
			state.edges[PATTERN] = Id::NONE;
			state.edges[TEMP] = slot;
			DONE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	value.edges[0]
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [source, pattern, temp, a, b] = state.edges;
	let phase = state.data[PHASE];
	a == Id::NONE
		&& b == Id::NONE
		&& optional(heap, pattern, Kind::Operand)
		&& (if phase == DONE {
			source == Id::NONE && pattern == Id::NONE
		} else if (PREPARE_GLOBAL..=CALL_FALLBACK).contains(&phase)
			|| phase == INVALID_FALLBACK
		{
			is(heap, source, Kind::Text)
		} else {
			is(heap, source, Kind::Operand)
		})
		&& (phase == SCAN_FLAGS || state.data[OFFSET] == 0)
		&& match phase {
			SCAN_FLAGS => {
				(Position {
					chunk: temp,
					offset: state.data[OFFSET],
				})
				.valid(heap)
					&& pattern != Id::NONE
			}
			CONVERT_FLAGS | CALL_HOOK | CALL_FALLBACK => {
				is(heap, temp, Kind::Operand) && pattern != Id::NONE
			}
			DONE => is(heap, temp, Kind::Operand),
			CREATE => is(heap, temp, Kind::Text),
			IS_REGEXP | READ_FLAGS | READ_HOOK | READ_FALLBACK => {
				pattern != Id::NONE && temp == Id::NONE
			}
			CONVERT_SOURCE | PREPARE_GLOBAL | INVALID | INVALID_FALLBACK => {
				temp == Id::NONE
			}
			_ => false,
		}
}
