use super::Class;
use crate::apply_arguments::Request;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, coercion, intrinsic, iterator_protocol, object,
	text,
};

const ERROR: usize = 0;
const MESSAGE: usize = 1;
const OPTIONS: usize = 2;
const INPUT: usize = 3;
const TEMP: usize = 4;
const PHASE: usize = 0;
const CONVERT_MESSAGE: u8 = 0;
const DEFINE_MESSAGE: u8 = 1;
const CHECK_OPTIONS: u8 = 2;
const HAS_CAUSE: u8 = 3;
const READ_CAUSE: u8 = 4;
const DEFINE_CAUSE: u8 = 5;
const PREPARE_ITERABLE: u8 = 6;
const ITERATE: u8 = 7;
const DEFINE_ERRORS: u8 = 8;
const DONE: u8 = 9;

pub(crate) enum Step {
	Pending,
	Convert(Record),
	Read(Request),
	Iterate(Id),
	Done(Record),
	Type,
}

fn next_argument(heap: &Heap<'_>, slot: Id) -> Id {
	heap.get(slot).map_or(Id::NONE, |value| value.edges[0])
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	class: Class,
	prototype: Option<Id>,
	arguments: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::ErrorInit);
	state.edges[ERROR] = super::allocate(heap, class, prototype)?;
	let message = if class == Class::Aggregate {
		state.edges[INPUT] = arguments;
		next_argument(heap, arguments)
	} else {
		arguments
	};
	state.edges[OPTIONS] = next_argument(heap, message);
	if heap.get(message).is_some_and(|value| {
		value.data[0] != intrinsic::PRIMITIVE
			|| Value::decode(&value) != Some(Value::Undefined)
	}) {
		state.edges[MESSAGE] = message;
	} else {
		state.data[PHASE] = CHECK_OPTIONS;
	}
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let [error, message, options, input, temp] = state.edges;
	let phase = state.data[PHASE];
	state.data[PHASE] = match phase {
		CONVERT_MESSAGE => return Ok(Step::Convert(heap.read(message))),
		DEFINE_MESSAGE => {
			super::define(heap, error, "message", text::operand(message))?;
			state.edges[MESSAGE] = Id::NONE;
			CHECK_OPTIONS
		}
		CHECK_OPTIONS => {
			if heap.get(options).is_none_or(coercion::is_primitive) {
				finish_options(heap, &mut state)
			} else {
				HAS_CAUSE
			}
		}
		HAS_CAUSE => {
			return Ok(Step::Read(Request::PresentNamed {
				receiver: heap.read(options),
				name: "cause",
			}));
		}
		READ_CAUSE => {
			return Ok(Step::Read(Request::Named {
				receiver: heap.read(options),
				name: "cause",
			}));
		}
		DEFINE_CAUSE => {
			super::define(heap, error, "cause", heap.read(temp))?;
			state.edges[TEMP] = Id::NONE;
			finish_options(heap, &mut state)
		}
		PREPARE_ITERABLE => {
			if heap.get(input).is_none_or(object::is_nullish) {
				return Ok(Step::Type);
			}
			heap.require(2)?;
			state.edges[INPUT] = iterator_protocol::start(heap, input)?;
			state.edges[TEMP] = array::allocate(heap, 0)?;
			ITERATE
		}
		ITERATE => return Ok(Step::Iterate(input)),
		DEFINE_ERRORS => {
			super::define(
				heap,
				error,
				"errors",
				object::from_id(heap, temp).unwrap(),
			)?;
			state.edges[TEMP] = Id::NONE;
			DONE
		}
		DONE => return Ok(Step::Done(object::from_id(heap, error).unwrap())),
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn append(
	heap: &mut Heap<'_>,
	id: Id,
	protocol: Id,
) -> Result<bool, MemoryError> {
	let target = heap.read(id).edges[TEMP];
	if array::length(heap, target) == u32::MAX {
		return Ok(false);
	}
	let value = iterator_protocol::value(heap, protocol);
	array::append(heap, target, Some(value))?;
	iterator_protocol::take_element(heap, protocol, false);
	Ok(true)
}

pub(crate) fn iteration_done(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[PHASE] = DEFINE_ERRORS;
	state.edges[INPUT] = Id::NONE;
	heap.write(id, state);
}

fn finish_options(heap: &Heap<'_>, state: &mut Record) -> u8 {
	state.edges[OPTIONS] = Id::NONE;
	if super::class(heap.read(state.edges[ERROR])) == Class::Aggregate {
		PREPARE_ITERABLE
	} else {
		DONE
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	state.data[PHASE] = match state.data[PHASE] {
		CONVERT_MESSAGE => {
			state.edges[MESSAGE] = value.edges[1];
			DEFINE_MESSAGE
		}
		HAS_CAUSE if Value::decode(&value) == Some(Value::Boolean(true)) => {
			READ_CAUSE
		}
		HAS_CAUSE => finish_options(heap, &mut state),
		READ_CAUSE => {
			state.edges[TEMP] = slot;
			DEFINE_CAUSE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	value.edges[0]
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [error, message, options, input, temp] = state.edges;
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let phase = state.data[PHASE];
	let Some(error) = heap
		.get(error)
		.filter(|entry| entry.kind == Kind::ErrorObject)
	else {
		return false;
	};
	phase <= DONE
		&& Class::decode(error.data[1]).is_some()
		&& match phase {
			CONVERT_MESSAGE => is(message, Kind::Operand),
			DEFINE_MESSAGE => is(message, Kind::Text),
			_ => message == Id::NONE,
		}
		&& match phase {
			HAS_CAUSE..=DEFINE_CAUSE => is(options, Kind::Operand),
			CONVERT_MESSAGE..=CHECK_OPTIONS => {
				options == Id::NONE || is(options, Kind::Operand)
			}
			_ => options == Id::NONE,
		}
		&& (if super::class(error) == Class::Aggregate {
			match phase {
				ITERATE => is(input, Kind::IteratorProtocol),
				DEFINE_ERRORS | DONE => input == Id::NONE,
				_ => input == Id::NONE || is(input, Kind::Operand),
			}
		} else {
			input == Id::NONE
				&& !matches!(phase, PREPARE_ITERABLE..=DEFINE_ERRORS)
		})
		&& match phase {
			DEFINE_CAUSE => is(temp, Kind::Operand),
			ITERATE | DEFINE_ERRORS => is(temp, Kind::Array),
			_ => temp == Id::NONE,
		}
}
