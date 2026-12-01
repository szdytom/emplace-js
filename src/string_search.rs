use crate::apply_arguments::Request;
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, coercion, evaluation, symbol, syntax, text};

const SOURCE: usize = 0;
const NEEDLE: usize = 1;
const CANDIDATE: usize = 2;
const SOURCE_CURSOR: usize = 3;
const NEEDLE_CURSOR: usize = 4;
const OFFSET: usize = 2;
const PHASE: usize = 1;
const POSITION: usize = 8;
const INDEX: usize = 12;
const LIMIT: usize = 16;
const BEST: usize = 20;

const CONVERT_SOURCE: u8 = 0;
const MATCH_PROPERTY: u8 = 1;
const CONVERT_NEEDLE: u8 = 2;
const CONVERT_POSITION: u8 = 3;
const PREPARE: u8 = 4;
const SEEK: u8 = 5;
const COMPARE: u8 = 6;
const INVALID: u8 = 7;

pub(crate) enum Step {
	Convert(Op, Record),
	Request(Request),
	Pending,
	Done(Value),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Builtin,
	receiver: Id,
	argument: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::StringSearch);
	state.data[0] = method as u8;
	state.edges[SOURCE] = receiver;
	state.edges[NEEDLE] = argument;
	state.edges[CANDIDATE] =
		heap.get(argument).map_or(Id::NONE, |arg| arg.edges[0]);
	let source = heap.read(receiver);
	if source.data[0] == intrinsic::TEXT {
		state.data[PHASE] = MATCH_PROPERTY;
		state.edges[SOURCE] = source.edges[1];
	}
	heap.allocate(state)
}

fn boolean_method(method: Builtin) -> bool {
	matches!(
		method,
		Builtin::StringIncludes
			| Builtin::StringStartsWith
			| Builtin::StringEndsWith
	)
}

fn result(method: Builtin, index: u32) -> Step {
	Step::Done(if boolean_method(method) {
		Value::Boolean(index != u32::MAX)
	} else {
		Value::Number(if index == u32::MAX {
			-1.0
		} else {
			f64::from(index)
		})
	})
}

fn get_argument(heap: &Heap<'_>, id: Id) -> Record {
	heap.get(id).unwrap_or_else(|| Record::new(Kind::Operand))
}

fn position(state: &mut Record, number: f64) {
	state.set_number(POSITION, number.to_bits());
	state.edges[CANDIDATE] = Id::NONE;
	state.data[PHASE] = PREPARE;
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Step {
	let mut state = heap.read(id);
	let method = Builtin::decode(state.data[0]).unwrap();
	match state.data[PHASE] {
		CONVERT_SOURCE => {
			return Step::Convert(Op::ToString, heap.read(state.edges[SOURCE]));
		}
		MATCH_PROPERTY => {
			let needle = get_argument(heap, state.edges[NEEDLE]);
			if boolean_method(method) && !coercion::is_primitive(needle) {
				return Step::Request(Request::Symbol {
					receiver: needle,
					index: symbol::MATCH,
				});
			}
			state.data[PHASE] = CONVERT_NEEDLE;
		}
		CONVERT_NEEDLE => {
			let needle = get_argument(heap, state.edges[NEEDLE]);
			if needle.data[0] != intrinsic::TEXT {
				return Step::Convert(Op::ToString, needle);
			}
			state.edges[NEEDLE] = needle.edges[1];
			state.data[PHASE] = CONVERT_POSITION;
		}
		CONVERT_POSITION => {
			let input = get_argument(heap, state.edges[CANDIDATE]);
			if matches!(method, Builtin::StringEndsWith)
				&& input.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&input) == Some(Value::Undefined)
			{
				position(&mut state, f64::INFINITY);
			} else {
				return Step::Convert(Op::Positive, input);
			}
		}
		PREPARE => {
			let source = heap.read(state.edges[SOURCE]);
			let length = source.word(0);
			let needle = heap.read(state.edges[NEEDLE]).word(0);
			let position = f64::from_bits(state.number(POSITION));
			let last = matches!(method, Builtin::StringLastIndexOf);
			let position = if last && position.is_nan() {
				length
			} else {
				coercion::integer_or_infinity(position)
					.clamp(0.0, f64::from(length)) as u32
			};
			if needle == 0 {
				return if boolean_method(method) {
					Step::Done(Value::Boolean(true))
				} else {
					Step::Done(Value::Number(f64::from(position)))
				};
			}
			let Some(end) = length.checked_sub(needle) else {
				return result(method, u32::MAX);
			};
			let (start, limit) = match method {
				Builtin::StringEndsWith => {
					let Some(start) = position.checked_sub(needle) else {
						return result(method, u32::MAX);
					};
					(start, start)
				}
				Builtin::StringStartsWith => (position, position),
				Builtin::StringLastIndexOf => (0, position.min(end)),
				_ => (position, end),
			};
			if start > limit || limit > end {
				return result(method, u32::MAX);
			}
			state.edges[CANDIDATE] = source.edges[0];
			state.set_word(POSITION, start);
			state.set_word(INDEX, 0);
			state.set_word(LIMIT, limit);
			state.set_word(BEST, u32::MAX);
			state.data[PHASE] = SEEK;
		}
		SEEK => {
			let index = state.word(INDEX);
			if index == state.word(POSITION) {
				reset_comparison(heap, &mut state);
				state.data[PHASE] = COMPARE;
			} else {
				advance_candidate(heap, &mut state, index);
			}
		}
		COMPARE => {
			let (left, left_chunk, left_offset) =
				read(heap, state, SOURCE_CURSOR);
			let (right, right_chunk, right_offset) =
				read(heap, state, NEEDLE_CURSOR);
			let index = state.word(INDEX);
			if left == right && right_chunk != Id::NONE {
				set_cursor(&mut state, SOURCE_CURSOR, left_chunk, left_offset);
				set_cursor(
					&mut state,
					NEEDLE_CURSOR,
					right_chunk,
					right_offset,
				);
			} else {
				if left == right {
					if !matches!(method, Builtin::StringLastIndexOf) {
						return result(method, index);
					}
					state.set_word(BEST, index);
				}
				if index == state.word(LIMIT) {
					return result(method, state.word(BEST));
				}
				advance_candidate(heap, &mut state, index);
				reset_comparison(heap, &mut state);
			}
		}
		INVALID => return Step::TypeError,
		_ => unreachable!(),
	}
	heap.write(id, state);
	Step::Pending
}

fn read(heap: &Heap<'_>, state: Record, edge: usize) -> (u16, Id, u8) {
	text::read_unit(
		heap,
		state.edges[edge],
		state.data[OFFSET + edge - CANDIDATE],
	)
}

fn set_cursor(state: &mut Record, edge: usize, chunk: Id, offset: u8) {
	state.edges[edge] = chunk;
	state.data[OFFSET + edge - CANDIDATE] = offset;
}

fn advance_candidate(heap: &Heap<'_>, state: &mut Record, index: u32) {
	let (_, chunk, offset) = read(heap, *state, CANDIDATE);
	set_cursor(state, CANDIDATE, chunk, offset);
	state.set_word(INDEX, index + 1);
}

fn reset_comparison(heap: &Heap<'_>, state: &mut Record) {
	let chunk = state.edges[CANDIDATE];
	let offset = state.data[OFFSET];
	let needle = heap.read(state.edges[NEEDLE]).edges[0];
	set_cursor(state, SOURCE_CURSOR, chunk, offset);
	set_cursor(state, NEEDLE_CURSOR, needle, 0);
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		CONVERT_SOURCE => {
			state.edges[SOURCE] = value.edges[1];
			state.data[PHASE] = MATCH_PROPERTY;
		}
		MATCH_PROPERTY => {
			state.data[PHASE] = if evaluation::truthy(heap, &value) {
				INVALID
			} else {
				CONVERT_NEEDLE
			};
		}
		CONVERT_NEEDLE => {
			state.edges[NEEDLE] = value.edges[1];
			state.data[PHASE] = CONVERT_POSITION;
		}
		CONVERT_POSITION => {
			position(&mut state, Value::decode(&value).unwrap().numeric())
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let phase = state.data[PHASE];
	if !Builtin::decode(state.data[0]).is_some_and(Builtin::string_search)
		|| !is(
			state.edges[SOURCE],
			if phase == CONVERT_SOURCE {
				Kind::Operand
			} else {
				Kind::Text
			},
		) {
		return false;
	}
	let needle = state.edges[NEEDLE];
	let candidate = state.edges[CANDIDATE];
	match phase {
		CONVERT_SOURCE | MATCH_PROPERTY | CONVERT_NEEDLE | CONVERT_POSITION
		| PREPARE | INVALID => {
			(if matches!(phase, CONVERT_POSITION | PREPARE) {
				is(needle, Kind::Text)
			} else {
				optional(needle, Kind::Operand)
			}) && (if phase == PREPARE {
				candidate == Id::NONE
			} else {
				optional(candidate, Kind::Operand)
			}) && state.edges[SOURCE_CURSOR..]
				.iter()
				.all(|&id| id == Id::NONE)
		}
		SEEK | COMPARE => {
			if !is(needle, Kind::Text) {
				return false;
			}
			let length = heap.read(state.edges[SOURCE]).word(0);
			let needle_length = heap.read(needle).word(0);
			let start = state.word(POSITION);
			let index = state.word(INDEX);
			let limit = state.word(LIMIT);
			needle_length != 0
				&& length
					.checked_sub(needle_length)
					.is_some_and(|end| limit <= end)
				&& start <= limit
				&& index <= limit
				&& (phase != SEEK || index <= start)
				&& (phase != COMPARE || index >= start)
				&& (state.word(BEST) == u32::MAX || state.word(BEST) <= index)
				&& (CANDIDATE..=NEEDLE_CURSOR).all(|edge| {
					let id = state.edges[edge];
					let offset = state.data[OFFSET + edge - CANDIDATE];
					if phase == SEEK && edge != CANDIDATE {
						id == Id::NONE && offset == 0
					} else {
						id != Id::NONE && syntax::valid_cursor(heap, id, offset)
					}
				})
		}
		_ => false,
	}
}
