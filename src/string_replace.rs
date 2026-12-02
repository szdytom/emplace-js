mod literal;

use crate::apply_arguments::Request;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, coercion, evaluation, intrinsic, object, regexp,
	symbol, syntax, text,
};

const SOURCE: usize = 0;
const SEARCH: usize = 1;
const REPLACEMENT: usize = 2;
const TEMPORARY: usize = 3;
const PHASE: usize = 0;
const ALL: usize = 1;
const FLAG_OFFSET: usize = 2;

const IS_REGEXP: u8 = 0;
const READ_FLAGS: u8 = 1;
const CONVERT_FLAGS: u8 = 2;
const FIND_GLOBAL_FLAG: u8 = 3;
const READ_HOOK: u8 = 4;
const CALL_HOOK: u8 = 5;
const HOOK_RESULT: u8 = 6;
const CONVERT_SOURCE: u8 = 7;
const CONVERT_SEARCH: u8 = 8;
const CHOOSE_REPLACEMENT: u8 = 9;
const CONVERT_REPLACEMENT: u8 = 10;
const PREPARE: u8 = 11;
const LITERAL: u8 = 12;
const INVALID: u8 = 13;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Convert(Record),
	CallHook {
		function: Record,
		receiver: Record,
		arguments: [Record; 2],
	},
	CallReplacer {
		function: Record,
		arguments: [Record; 3],
	},
	Done(Record),
	Type,
	Range,
}

fn operand(heap: &Heap<'_>, id: Id) -> Record {
	heap.get(id).unwrap_or_else(|| Record::new(Kind::Operand))
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	arguments: Id,
	all: bool,
) -> Result<Id, MemoryError> {
	let search = operand(heap, arguments);
	let mut state = Record::new(Kind::StringReplace);
	state.edges[SOURCE] = receiver;
	state.edges[SEARCH] = arguments;
	state.edges[REPLACEMENT] = search.edges[0];
	state.data[ALL] = u8::from(all);
	state.data[PHASE] = if object::is_nullish(search) {
		CONVERT_SOURCE
	} else if all && !coercion::is_primitive(search) {
		IS_REGEXP
	} else {
		READ_HOOK
	};
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let source = state.edges[SOURCE];
	let search = state.edges[SEARCH];
	let replacement = state.edges[REPLACEMENT];
	let temporary = state.edges[TEMPORARY];
	let step = match state.data[PHASE] {
		IS_REGEXP | READ_HOOK => Step::Request(Request::Symbol {
			receiver: heap.read(search),
			index: if state.data[PHASE] == IS_REGEXP {
				symbol::MATCH
			} else {
				symbol::REPLACE
			},
		}),
		READ_FLAGS => Step::Request(Request::Named {
			receiver: heap.read(search),
			name: "flags",
		}),
		CONVERT_FLAGS => Step::Convert(heap.read(temporary)),
		FIND_GLOBAL_FLAG => {
			if temporary == Id::NONE {
				return Ok(Step::Type);
			}
			let (unit, next, offset) =
				text::read_unit(heap, temporary, state.data[FLAG_OFFSET]);
			if unit == u16::from(b'g') {
				state.edges[TEMPORARY] = Id::NONE;
				state.data[FLAG_OFFSET] = 0;
				state.data[PHASE] = READ_HOOK;
			} else {
				state.edges[TEMPORARY] = next;
				state.data[FLAG_OFFSET] = offset;
			}
			Step::Pending
		}
		CALL_HOOK => Step::CallHook {
			function: heap.read(temporary),
			receiver: heap.read(search),
			arguments: [heap.read(source), operand(heap, replacement)],
		},
		HOOK_RESULT => Step::Done(heap.read(temporary)),
		CONVERT_SOURCE => Step::Convert(heap.read(source)),
		CONVERT_SEARCH => Step::Convert(operand(heap, search)),
		CHOOSE_REPLACEMENT => {
			state.data[PHASE] =
				if intrinsic::callable(operand(heap, replacement)) {
					PREPARE
				} else {
					CONVERT_REPLACEMENT
				};
			Step::Pending
		}
		CONVERT_REPLACEMENT => Step::Convert(operand(heap, replacement)),
		PREPARE => {
			state.edges[TEMPORARY] = literal::start(heap, source, search)?;
			state.data[PHASE] = LITERAL;
			Step::Pending
		}
		LITERAL => {
			return literal::step(
				heap,
				temporary,
				source,
				search,
				replacement,
				state.data[ALL] != 0,
			);
		}
		INVALID => Step::Type,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(step)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let phase = state.data[PHASE];
	let value = heap.read(slot);
	if phase == LITERAL {
		literal::receive(heap, state.edges[TEMPORARY], slot);
		return value.edges[0];
	}
	state.data[PHASE] = match phase {
		IS_REGEXP => {
			let regex = if value.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&value) == Some(Value::Undefined)
			{
				regexp::backing(heap, heap.read(state.edges[SEARCH])).is_some()
			} else {
				evaluation::truthy(heap, &value)
			};
			if regex { READ_FLAGS } else { READ_HOOK }
		}
		READ_FLAGS if object::is_nullish(value) => INVALID,
		READ_FLAGS => {
			state.edges[TEMPORARY] = slot;
			CONVERT_FLAGS
		}
		CONVERT_FLAGS => {
			state.edges[TEMPORARY] = heap.read(value.edges[1]).edges[0];
			FIND_GLOBAL_FLAG
		}
		READ_HOOK if object::is_nullish(value) => CONVERT_SOURCE,
		READ_HOOK if !intrinsic::callable(value) => INVALID,
		READ_HOOK | CALL_HOOK => {
			state.edges[TEMPORARY] = slot;
			if phase == READ_HOOK {
				CALL_HOOK
			} else {
				HOOK_RESULT
			}
		}
		CONVERT_SOURCE => {
			state.edges[SOURCE] = value.edges[1];
			CONVERT_SEARCH
		}
		CONVERT_SEARCH => {
			state.edges[SEARCH] = value.edges[1];
			CHOOSE_REPLACEMENT
		}
		CONVERT_REPLACEMENT => {
			state.edges[REPLACEMENT] = value.edges[1];
			PREPARE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	value.edges[0]
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	if state.kind == Kind::StringReplaceLiteral {
		return literal::valid(heap, state);
	}
	let is = |id, kind| heap.get(id).is_some_and(|value| value.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let [source, search, replacement, temporary, unused] = state.edges;
	let phase = state.data[PHASE];
	state.data[ALL] <= 1
		&& unused == Id::NONE
		&& (phase == FIND_GLOBAL_FLAG || state.data[FLAG_OFFSET] == 0)
		&& match phase {
			IS_REGEXP..=FIND_GLOBAL_FLAG
			| READ_HOOK
			| CALL_HOOK
			| HOOK_RESULT
			| CONVERT_SOURCE
			| INVALID => {
				is(source, Kind::Operand)
					&& optional(search, Kind::Operand)
					&& optional(replacement, Kind::Operand)
					&& (matches!(phase, CONVERT_SOURCE | INVALID)
						|| search != Id::NONE)
					&& (phase >= READ_HOOK || state.data[ALL] != 0)
					&& match phase {
						FIND_GLOBAL_FLAG => syntax::valid_cursor(
							heap,
							temporary,
							state.data[FLAG_OFFSET],
						),
						CONVERT_FLAGS | HOOK_RESULT => {
							is(temporary, Kind::Operand)
						}
						CALL_HOOK => {
							is(temporary, Kind::Operand)
								&& heap
									.get(temporary)
									.is_some_and(intrinsic::callable)
						}
						_ => temporary == Id::NONE,
					}
			}
			CONVERT_SEARCH | CHOOSE_REPLACEMENT | CONVERT_REPLACEMENT => {
				is(source, Kind::Text)
					&& if phase == CONVERT_SEARCH {
						optional(search, Kind::Operand)
					} else {
						is(search, Kind::Text)
					}
					&& optional(replacement, Kind::Operand)
					&& temporary == Id::NONE
			}
			PREPARE | LITERAL => {
				is(source, Kind::Text)
					&& is(search, Kind::Text)
					&& (is(replacement, Kind::Text)
						|| is(replacement, Kind::Operand)
							&& heap
								.get(replacement)
								.is_some_and(intrinsic::callable))
					&& if phase == PREPARE {
						temporary == Id::NONE
					} else {
						is(temporary, Kind::StringReplaceLiteral)
							&& literal::valid_with_text(
								heap,
								temporary,
								source,
								search,
								replacement,
							)
					}
			}
			_ => false,
		}
}
