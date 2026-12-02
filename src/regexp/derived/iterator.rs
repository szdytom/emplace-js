use super::Step;
use crate::apply_arguments::{Request, to_length};
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::regexp::{GLOBAL, UNICODE_MODE, is, operation::scalar};
use crate::{MemoryError, Value, iterator_object, object, symbol, text};

const MATCHER: usize = 0;
const SOURCE: usize = 1;
const MATCH_RESULT: usize = 2;
const TEMP: usize = 3;
const PHASE: usize = 0;
const FLAGS: usize = 1;
const INDEX: usize = 8;
const RESUME: u8 = 0;
const COMPLETE: u8 = 1;
const EXEC: u8 = 2;
const READ_MATCH: u8 = 3;
const CONVERT_MATCH: u8 = 4;
const READ_INDEX: u8 = 5;
const CONVERT_INDEX: u8 = 6;
const ADVANCE_INDEX: u8 = 7;
const WRITE_INDEX: u8 = 8;
const YIELD: u8 = 9;

pub(crate) enum Entry {
	Ready(Id),
	Done,
	Invalid,
}

fn prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let constructor = crate::regexp::constructor(heap)?;
	let mut owner = heap.read(constructor);
	let existing = owner.edges[object::INTERNAL];
	if existing != Id::NONE {
		return Ok(existing);
	}
	let parent = iterator_object::base_prototype(heap)?;
	let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	heap.require(6)?;
	let prototype = object::with_prototype(heap, parent)?;
	object::add_intrinsic_property(
		heap,
		prototype,
		"next",
		intrinsic::callable_value(Builtin::RegExpIteratorNext),
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	let name = text::ascii(heap, "RegExp String Iterator")?;
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(tag),
		text::operand(name),
		object::CONFIGURABLE,
	)?;
	owner.edges[object::INTERNAL] = prototype;
	heap.write(constructor, owner);
	Ok(prototype)
}

pub(super) fn create(
	heap: &mut Heap<'_>,
	matcher: Id,
	source: Id,
	flags: u8,
) -> Result<Record, MemoryError> {
	let prototype = prototype(heap)?;
	heap.require(2)?;
	let mut iterator = Record::new(Kind::RegExpIterator);
	iterator.edges[MATCHER] = matcher;
	iterator.edges[SOURCE] = source;
	iterator.data[FLAGS] = flags & (GLOBAL | UNICODE_MODE);
	let iterator = heap.allocate(iterator)?;
	let owner = object::with_prototype(heap, prototype)?;
	let mut value = heap.read(owner);
	value.edges[object::INTERNAL] = iterator;
	heap.write(owner, value);
	Ok(object::ordinary(owner))
}

pub(crate) fn entry(heap: &Heap<'_>, receiver: Id) -> Entry {
	let Some(receiver) = heap
		.get(receiver)
		.filter(|value| value.data[0] == intrinsic::ORDINARY_OBJECT)
	else {
		return Entry::Invalid;
	};
	let id = heap.read(receiver.edges[1]).edges[object::INTERNAL];
	let Some(state) = heap
		.get(id)
		.filter(|state| state.kind == Kind::RegExpIterator)
	else {
		return Entry::Invalid;
	};
	match state.data[PHASE] {
		RESUME => Entry::Ready(id),
		COMPLETE => Entry::Done,
		_ => Entry::Invalid,
	}
}

pub(crate) fn begin(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[PHASE] = EXEC;
	heap.write(id, state);
}

pub(crate) fn finish(heap: &mut Heap<'_>, id: Id) {
	let mut state = Record::new(Kind::RegExpIterator);
	state.data[PHASE] = COMPLETE;
	heap.write(id, state);
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let matcher = heap.read(state.edges[MATCHER]);
	let input = state.edges[SOURCE];
	let temp = state.edges[TEMP];
	let step = match state.data[PHASE] {
		EXEC => Step::Exec {
			receiver: matcher,
			input: text::operand(input),
		},
		READ_MATCH => Step::Request(Request::Element {
			receiver: heap.read(state.edges[MATCH_RESULT]),
			index: 0,
		}),
		CONVERT_MATCH => Step::Convert(Op::ToString, heap.read(temp)),
		READ_INDEX => Step::Request(Request::Named {
			receiver: matcher,
			name: "lastIndex",
		}),
		CONVERT_INDEX => Step::Convert(Op::Positive, heap.read(temp)),
		ADVANCE_INDEX => {
			let index = state.number(INDEX);
			let source = heap.read(input);
			if state.data[FLAGS] & UNICODE_MODE == 0
				|| index + 1 >= u64::from(source.word(0))
			{
				state.set_number(INDEX, index + 1);
				state.data[PHASE] = WRITE_INDEX;
			} else if temp == Id::NONE {
				state.edges[TEMP] =
					text::start_access(heap, source, index as u32)?;
			} else if let Some(point) = text::access_code_point(heap, temp) {
				state.set_number(INDEX, index + 1 + u64::from(point > 0xffff));
				state.edges[TEMP] = Id::NONE;
				state.data[PHASE] = WRITE_INDEX;
			}
			Step::Pending
		}
		WRITE_INDEX => Step::Request(Request::SetNamed {
			receiver: matcher,
			name: "lastIndex",
			value: scalar(Value::Number(state.number(INDEX) as f64)),
		}),
		YIELD => {
			let result = heap.get(state.edges[MATCH_RESULT]);
			let done = result.is_none();
			let value = result.unwrap_or_else(|| Record::new(Kind::Operand));
			let value = iterator_object::result(heap, value, done)?;
			if done || state.data[FLAGS] & GLOBAL == 0 {
				finish(heap, id);
			} else {
				state.edges[MATCH_RESULT] = Id::NONE;
				state.data[PHASE] = RESUME;
				heap.write(id, state);
			}
			return Ok(Step::Done(value));
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(step)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	state.data[PHASE] = match state.data[PHASE] {
		EXEC if object::is_nullish(value) => YIELD,
		EXEC => {
			state.edges[MATCH_RESULT] = slot;
			if state.data[FLAGS] & GLOBAL == 0 {
				YIELD
			} else {
				READ_MATCH
			}
		}
		READ_MATCH => {
			state.edges[TEMP] = slot;
			CONVERT_MATCH
		}
		CONVERT_MATCH => {
			state.edges[TEMP] = Id::NONE;
			if heap.read(value.edges[1]).word(0) == 0 {
				READ_INDEX
			} else {
				YIELD
			}
		}
		READ_INDEX => {
			state.edges[TEMP] = slot;
			CONVERT_INDEX
		}
		CONVERT_INDEX => {
			state.set_number(
				INDEX,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
			state.edges[TEMP] = Id::NONE;
			ADVANCE_INDEX
		}
		WRITE_INDEX => YIELD,
		_ => unreachable!(),
	};
	heap.write(id, state);
	value.edges[0]
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [matcher, source, result, temp, unused] = state.edges;
	let phase = state.data[PHASE];
	if phase == COMPLETE {
		return state.edges.into_iter().all(|edge| edge == Id::NONE);
	}
	is(heap, matcher, Kind::Operand)
		&& is(heap, source, Kind::Text)
		&& unused == Id::NONE
		&& state.data[FLAGS] & !(GLOBAL | UNICODE_MODE) == 0
		&& state.number(INDEX) <= crate::array_output::MAX_LENGTH + 1
		&& (if (READ_MATCH..=WRITE_INDEX).contains(&phase) {
			is(heap, result, Kind::Operand) && state.data[FLAGS] & GLOBAL != 0
		} else {
			result == Id::NONE
				|| phase == YIELD && is(heap, result, Kind::Operand)
		})
		&& match phase {
			ADVANCE_INDEX => {
				temp == Id::NONE || is(heap, temp, Kind::TextAccess)
			}
			CONVERT_MATCH | CONVERT_INDEX => is(heap, temp, Kind::Operand),
			RESUME | EXEC | READ_MATCH | READ_INDEX | WRITE_INDEX | YIELD => {
				temp == Id::NONE
			}
			_ => false,
		}
}
