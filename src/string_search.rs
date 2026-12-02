use crate::apply_arguments::Request;
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, coercion, evaluation, symbol, text_match};

const SOURCE: usize = 0;
const NEEDLE: usize = 1;
const POSITION_ARG: usize = 2;
const MATCHER: usize = 3;
const PHASE: usize = 1;
const POSITION: usize = 8;
const BEST: usize = 16;

const CONVERT_SOURCE: u8 = 0;
const MATCH_PROPERTY: u8 = 1;
const CONVERT_NEEDLE: u8 = 2;
const CONVERT_POSITION: u8 = 3;
const PREPARE: u8 = 4;
const SEARCH: u8 = 5;
const INVALID: u8 = 6;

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
	state.edges[POSITION_ARG] =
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
	state.edges[POSITION_ARG] = Id::NONE;
	state.data[PHASE] = PREPARE;
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let method = Builtin::decode(state.data[0]).unwrap();
	match state.data[PHASE] {
		CONVERT_SOURCE => {
			return Ok(Step::Convert(
				Op::ToString,
				heap.read(state.edges[SOURCE]),
			));
		}
		MATCH_PROPERTY => {
			let needle = get_argument(heap, state.edges[NEEDLE]);
			if boolean_method(method) && !coercion::is_primitive(needle) {
				return Ok(Step::Request(Request::Symbol {
					receiver: needle,
					index: symbol::MATCH,
				}));
			}
			state.data[PHASE] = CONVERT_NEEDLE;
		}
		CONVERT_NEEDLE => {
			let needle = get_argument(heap, state.edges[NEEDLE]);
			if needle.data[0] != intrinsic::TEXT {
				return Ok(Step::Convert(Op::ToString, needle));
			}
			state.edges[NEEDLE] = needle.edges[1];
			state.data[PHASE] = CONVERT_POSITION;
		}
		CONVERT_POSITION => {
			let input = get_argument(heap, state.edges[POSITION_ARG]);
			if matches!(method, Builtin::StringEndsWith)
				&& input.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&input) == Some(Value::Undefined)
			{
				position(&mut state, f64::INFINITY);
			} else {
				return Ok(Step::Convert(Op::Positive, input));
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
				return Ok(if boolean_method(method) {
					Step::Done(Value::Boolean(true))
				} else {
					Step::Done(Value::Number(f64::from(position)))
				});
			}
			let Some(end) = length.checked_sub(needle) else {
				return Ok(result(method, u32::MAX));
			};
			let (start, limit) = match method {
				Builtin::StringEndsWith => {
					let Some(start) = position.checked_sub(needle) else {
						return Ok(result(method, u32::MAX));
					};
					(start, start)
				}
				Builtin::StringStartsWith => (position, position),
				Builtin::StringLastIndexOf => (0, position.min(end)),
				_ => (position, end),
			};
			if start > limit || limit > end {
				return Ok(result(method, u32::MAX));
			}
			state.edges[MATCHER] = text_match::start(
				heap,
				state.edges[SOURCE],
				state.edges[NEEDLE],
				start,
				limit,
			)?;
			state.edges[SOURCE] = Id::NONE;
			state.edges[NEEDLE] = Id::NONE;
			state.set_word(BEST, u32::MAX);
			state.data[PHASE] = SEARCH;
		}
		SEARCH => {
			let matcher = state.edges[MATCHER];
			match text_match::step(heap, matcher) {
				text_match::Step::Pending => return Ok(Step::Pending),
				text_match::Step::Done => {
					return Ok(result(method, state.word(BEST)));
				}
				text_match::Step::Found(found) => {
					let index = found.index;
					if !matches!(method, Builtin::StringLastIndexOf)
						|| !text_match::next_candidate(heap, matcher)
					{
						return Ok(result(method, index));
					}
					state.set_word(BEST, index);
				}
			}
		}
		INVALID => return Ok(Step::TypeError),
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		CONVERT_SOURCE => {
			state.edges[SOURCE] = value.edges[1];
			state.data[PHASE] = MATCH_PROPERTY;
		}
		MATCH_PROPERTY => {
			let is_regexp = if value.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&value) == Some(Value::Undefined)
			{
				let needle = get_argument(heap, state.edges[NEEDLE]);
				crate::regexp::backing(heap, needle).is_some()
			} else {
				evaluation::truthy(heap, &value)
			};
			state.data[PHASE] =
				if is_regexp { INVALID } else { CONVERT_NEEDLE };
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
		|| state.edges[4] != Id::NONE
	{
		return false;
	}
	if phase == SEARCH {
		return state.edges[..MATCHER].iter().all(|&id| id == Id::NONE)
			&& is(state.edges[MATCHER], Kind::TextMatch);
	}
	if !is(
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
	let candidate = state.edges[POSITION_ARG];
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
			}) && state.edges[MATCHER] == Id::NONE
		}
		_ => false,
	}
}
