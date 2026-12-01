use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, array, evaluation, intrinsic, object, promise, reaction,
	thenable,
};

const RESULT: usize = 0;
const INPUT: usize = 1;
const VALUES: usize = 2;
const LOOKUP: usize = 3;
const LENGTH: usize = 4;
const INDEX: usize = 8;
const REMAINING: usize = 12;

pub(crate) enum Start {
	Ready(Record),
	Iterating(Id),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	iterable: Record,
	race: bool,
) -> Result<Start, MemoryError> {
	if iterable.data[0] != intrinsic::ARRAY {
		let result = heap.allocate(Record::new(Kind::Promise))?;
		promise::reject_phase(
			heap,
			result,
			evaluation::TYPE,
			Record::new(Kind::Promise),
		);
		return Ok(Start::Ready(promise::operand(result)));
	}
	let input = heap.read(iterable.edges[1]);
	let length = input.word(0);
	heap.require(1 + u32::from(!race) + u32::from(length != 0))?;
	let result = heap.allocate(Record::new(Kind::Promise))?;
	let values = if race {
		Id::NONE
	} else {
		array::allocate(heap, 0)?
	};
	if length == 0 {
		if !race {
			let value = object::from_id(heap, values).unwrap();
			promise::settle_value(heap, result, value, false);
		}
		return Ok(Start::Ready(promise::operand(result)));
	}
	let mut combinator = Record::new(Kind::PromiseCombinator);
	combinator.edges[RESULT] = result;
	combinator.edges[INPUT] = array::first_item(input);
	combinator.edges[VALUES] = values;
	combinator.set_word(LENGTH, length);
	combinator.set_word(REMAINING, length);
	Ok(Start::Iterating(heap.allocate(combinator)?))
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut combinator = heap.read(id);
	let index = combinator.word(INDEX);
	if index == combinator.word(LENGTH) {
		return Ok(Some(promise::operand(combinator.edges[RESULT])));
	}
	let (next, mut value) =
		array::take_at(heap, combinator.edges[INPUT], index);
	if combinator.edges[LOOKUP] != Id::NONE {
		let Some(target) = thenable::step(heap, combinator.edges[LOOKUP])?
		else {
			return Ok(None);
		};
		value = promise::operand(target);
	} else if let Some((receiver, property)) = thenable::probe(heap, value) {
		combinator.edges[LOOKUP] = thenable::wrap(heap, receiver, property)?;
		heap.write(id, combinator);
		return Ok(None);
	}
	let values = combinator.edges[VALUES];
	reaction::reserve_queue(
		heap,
		1 + u32::from(value.data[0] != intrinsic::PROMISE)
			+ u32::from(values != Id::NONE),
	)?;
	let position = if values == Id::NONE {
		Id::NONE
	} else {
		array::append(heap, values, Some(Record::new(Kind::Operand)))?;
		array::last_item(heap.read(values))
	};
	reaction::subscribe_combinator(heap, id, position, value)?;
	combinator.edges[INPUT] = next;
	combinator.edges[LOOKUP] = Id::NONE;
	combinator.set_word(INDEX, index + 1);
	heap.write(id, combinator);
	Ok(None)
}

pub(crate) fn settle(
	heap: &mut Heap<'_>,
	id: Id,
	position: Id,
	origin: Record,
) {
	let mut combinator = heap.read(id);
	let result = combinator.edges[RESULT];
	if promise::already_resolved(heap, result) {
		return;
	}
	if position == Id::NONE || origin.data[0] == promise::REJECTED {
		promise::forward(heap, result, origin);
		return;
	}
	array::replace_item(heap, position, promise::result(origin));
	let left = combinator.word(REMAINING) - 1;
	combinator.set_word(REMAINING, left);
	heap.write(id, combinator);
	if left == 0 {
		let values = object::from_id(heap, combinator.edges[VALUES]).unwrap();
		promise::settle_value(heap, result, values, false);
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	is(record.edges[RESULT], Kind::Promise)
		&& optional(record.edges[INPUT], Kind::ArrayItem)
		&& optional(record.edges[VALUES], Kind::Array)
		&& optional(record.edges[LOOKUP], Kind::ThenableLookup)
		&& record.word(INDEX) <= record.word(LENGTH)
		&& record.word(REMAINING) <= record.word(LENGTH)
}
