use super::capability;
use crate::apply_arguments::Request;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, intrinsic, object, symbol};

const RECEIVER: usize = 0;
const CONSTRUCTOR: usize = 1;
const CAPABILITY: usize = 2;

const READ_CONSTRUCTOR: u8 = 0;
const READ_SPECIES: u8 = 1;
const DEFAULT: u8 = 2;
const PREPARE: u8 = 3;
const CREATE: u8 = 4;
const INVALID: u8 = 5;

pub(crate) enum Step {
	Pending,
	Read(Request),
	Construct {
		constructor: Record,
		executor: Record,
	},
	Ready(Id),
	Finally(Id),
	Type,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	finally: bool,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::PromiseSpecies);
	state.data[1] = u8::from(finally);
	state.edges[RECEIVER] = receiver;
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let cap = state.edges[CAPABILITY];
	Ok(match state.data[0] {
		READ_CONSTRUCTOR => Step::Read(Request::Named {
			receiver: heap.read(state.edges[RECEIVER]),
			name: "constructor",
		}),
		READ_SPECIES => Step::Read(Request::Symbol {
			receiver: heap.read(state.edges[CONSTRUCTOR]),
			index: symbol::SPECIES,
		}),
		DEFAULT if state.data[1] != 0 => Step::Finally(Id::NONE),
		DEFAULT => Step::Ready(Id::NONE),
		PREPARE if state.data[1] != 0 => {
			Step::Finally(state.edges[CONSTRUCTOR])
		}
		PREPARE => {
			state.edges[CAPABILITY] =
				capability::start(heap, state.edges[CONSTRUCTOR])?;
			state.data[0] = CREATE;
			heap.write(id, state);
			Step::Pending
		}
		CREATE => match capability::step(heap, cap)? {
			capability::Step::Pending => Step::Pending,
			capability::Step::Construct {
				constructor,
				executor,
			} => Step::Construct {
				constructor,
				executor,
			},
			capability::Step::Ready => Step::Ready(cap),
			capability::Step::Type => Step::Type,
		},
		INVALID => Step::Type,
		_ => unreachable!(),
	})
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	state.data[0] = match state.data[0] {
		READ_CONSTRUCTOR => {
			if value.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&value) == Some(Value::Undefined)
			{
				DEFAULT
			} else if coercion::is_primitive(value) {
				INVALID
			} else {
				state.edges[CONSTRUCTOR] = slot;
				READ_SPECIES
			}
		}
		READ_SPECIES => {
			state.edges[CONSTRUCTOR] = Id::NONE;
			if object::is_nullish(value)
				|| intrinsic::is_promise_constructor(value)
			{
				DEFAULT
			} else if intrinsic::constructable(heap, value) {
				state.edges[CONSTRUCTOR] = slot;
				PREPARE
			} else {
				INVALID
			}
		}
		CREATE => {
			capability::receive(heap, state.edges[CAPABILITY], slot);
			return rest;
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [receiver, constructor, cap, unused, extra] = state.edges;
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	heap.get(receiver).is_some_and(|record| {
		record.kind == Kind::Operand
			&& if state.data[1] == 0 {
				record.data[0] == intrinsic::PROMISE
			} else {
				!coercion::is_primitive(record)
			}
	}) && unused == Id::NONE
		&& extra == Id::NONE
		&& state.data[1] <= 1
		&& match state.data[0] {
			READ_CONSTRUCTOR | DEFAULT | INVALID => {
				constructor == Id::NONE && cap == Id::NONE
			}
			READ_SPECIES | PREPARE => {
				is(constructor, Kind::Operand) && cap == Id::NONE
			}
			CREATE => {
				state.data[1] == 0
					&& is(constructor, Kind::Operand)
					&& is(cap, Kind::PromiseCapability)
			}
			_ => false,
		}
}
