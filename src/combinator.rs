use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, array, error, evaluation, intrinsic, linking, object, promise,
	reaction, syntax, text, thenable,
};

const RESULT: usize = 0;
const INPUT: usize = 1;
const VALUES: usize = 2;
const LOOKUP: usize = 3;
const LENGTH: usize = 4;
const INDEX: usize = 8;
const REMAINING: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Mode {
	All,
	Race,
	AllSettled,
	Any,
}

impl Mode {
	fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			0 => Self::All,
			1 => Self::Race,
			2 => Self::AllSettled,
			3 => Self::Any,
			_ => return None,
		})
	}
}

pub(crate) enum Start {
	Ready(Record),
	Iterating(Id),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	iterable: Record,
	mode: Mode,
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
	let race = mode == Mode::Race;
	heap.require(
		1 + u32::from(!race) + u32::from(length != 0 || mode == Mode::Any),
	)?;
	let result = heap.allocate(Record::new(Kind::Promise))?;
	let values = if race {
		Id::NONE
	} else {
		array::allocate(heap, 0)?
	};
	if length == 0 {
		if mode == Mode::Any {
			let error = aggregate(heap, values)?;
			promise::settle_value(heap, result, error, true);
		} else if !race {
			let value = object::from_id(heap, values).unwrap();
			promise::settle_value(heap, result, value, false);
		}
		return Ok(Start::Ready(promise::operand(result)));
	}
	let mut combinator = Record::new(Kind::PromiseCombinator);
	combinator.data[0] = mode as u8;
	combinator.edges[RESULT] = result;
	combinator.edges[INPUT] = array::first_item(input);
	combinator.edges[VALUES] = values;
	combinator.set_word(LENGTH, length);
	combinator.set_word(REMAINING, length);
	Ok(Start::Iterating(heap.allocate(combinator)?))
}

pub(crate) enum Step {
	Pending,
	ReadGetter {
		lookup: Id,
		getter: Record,
		receiver: Record,
	},
	Done(Record),
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut combinator = heap.read(id);
	let index = combinator.word(INDEX);
	if index == combinator.word(LENGTH) {
		return Ok(Step::Done(promise::operand(combinator.edges[RESULT])));
	}
	let (next, mut value) =
		array::take_at(heap, combinator.edges[INPUT], index);
	if combinator.edges[LOOKUP] != Id::NONE {
		let lookup = combinator.edges[LOOKUP];
		let target = match thenable::step(heap, lookup)? {
			thenable::Step::Done(target) => target,
			thenable::Step::Pending => return Ok(Step::Pending),
			thenable::Step::ReadGetter { getter, receiver } => {
				return Ok(Step::ReadGetter {
					lookup,
					getter,
					receiver,
				});
			}
		};
		value = promise::operand(target);
	} else if value.data[0] != intrinsic::PROMISE
		&& let Some((receiver, property)) = thenable::probe(heap, value)
	{
		combinator.edges[LOOKUP] = thenable::wrap(heap, receiver, property)?;
		heap.write(id, combinator);
		return Ok(Step::Pending);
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
	Ok(Step::Pending)
}

pub(crate) fn settle(
	heap: &mut Heap<'_>,
	id: Id,
	position: Id,
	origin: Record,
) -> Result<(), MemoryError> {
	let mut combinator = heap.read(id);
	let result = combinator.edges[RESULT];
	if promise::already_resolved(heap, result) {
		return Ok(());
	}
	let mode = Mode::decode(combinator.data[0]).unwrap();
	let rejected = origin.data[0] == promise::REJECTED;
	if mode == Mode::Race
		|| mode == Mode::All && rejected
		|| mode == Mode::Any && !rejected
	{
		promise::forward(heap, result, origin);
		return Ok(());
	}
	let left = combinator.word(REMAINING) - 1;
	let materialize = rejected && origin.data[1] != evaluation::THROW;
	let finishing_any = mode == Mode::Any && left == 0;
	heap.require(
		u32::from(materialize)
			+ u32::from(finishing_any)
			+ if mode == Mode::AllSettled { 7 } else { 0 },
	)?;
	let value = if materialize {
		evaluation::error_argument(heap, origin.data[1], origin)?
	} else {
		promise::result(origin)
	};
	let value = if mode == Mode::AllSettled {
		settlement_object(heap, value, rejected)?
	} else {
		value
	};
	let values = combinator.edges[VALUES];
	let aggregate = if finishing_any {
		Some(aggregate(heap, values)?)
	} else {
		None
	};
	array::replace_item(heap, position, value);
	combinator.set_word(REMAINING, left);
	heap.write(id, combinator);
	if left == 0 {
		let completion =
			aggregate.unwrap_or_else(|| object::from_id(heap, values).unwrap());
		promise::settle_value(heap, result, completion, finishing_any);
	}
	Ok(())
}

fn aggregate(heap: &mut Heap<'_>, errors: Id) -> Result<Record, MemoryError> {
	heap.require(3)?;
	let error = error::allocate(heap, error::Class::Aggregate, None)?;
	error::define(
		heap,
		error,
		"errors",
		object::from_id(heap, errors).unwrap(),
	)?;
	Ok(object::from_id(heap, error).unwrap())
}

fn settlement_object(
	heap: &mut Heap<'_>,
	value: Record,
	rejected: bool,
) -> Result<Record, MemoryError> {
	let object = heap.allocate(Record::new(Kind::Object))?;
	let status = text::operand(text::ascii(
		heap,
		if rejected { "rejected" } else { "fulfilled" },
	)?);
	let payload = if rejected { "reason" } else { "value" };
	for (name, property) in [("status", status), (payload, value)] {
		let key = linking::Name {
			cursor: syntax::store_source(heap, name, 0)?,
			offset: 0,
			length: name.len() as u32,
		};
		object::set_property(heap, object, Id::NONE, key, property)?;
	}
	Ok(object::ordinary(object))
}

pub(crate) fn valid_position(heap: &Heap<'_>, group: Id, position: Id) -> bool {
	if heap.read(group).data[0] == Mode::Race as u8 {
		position == Id::NONE
	} else {
		heap.get(position)
			.is_some_and(|entry| entry.kind == Kind::ArrayItem)
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let Some(mode) = Mode::decode(record.data[0]) else {
		return false;
	};
	is(record.edges[RESULT], Kind::Promise)
		&& optional(record.edges[INPUT], Kind::ArrayItem)
		&& if mode == Mode::Race {
			record.edges[VALUES] == Id::NONE
		} else {
			is(record.edges[VALUES], Kind::Array)
		}
		&& optional(record.edges[LOOKUP], Kind::ThenableLookup)
		&& record.word(INDEX) <= record.word(LENGTH)
		&& (record.word(INDEX) < record.word(LENGTH)
			|| record.edges[LOOKUP] == Id::NONE)
		&& record.word(REMAINING) <= record.word(LENGTH)
}
