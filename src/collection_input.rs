use crate::apply_arguments::Request;
use crate::collection::{self, Flavor};
use crate::heap::{Heap, Id, Kind, Record};
use crate::iterator_protocol::{self, Mode};
use crate::{MemoryError, coercion, intrinsic};

const TARGET: usize = 0;
const INPUT: usize = 1;
const ADDER: usize = 2;
const ENTRY: usize = 3;
const KEY: usize = 4;

const PHASE: usize = 0;
const FLAVOR: usize = 1;
const GET_ADDER: u8 = 0;
const START_ITERATOR: u8 = 1;
const ACQUIRE: u8 = 2;
const READ: u8 = 3;
const READ_KEY: u8 = 4;
const READ_VALUE: u8 = 5;
const CALL_ADDER: u8 = 6;
const INVALID: u8 = 7;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Iterate { protocol: Id, mode: Mode },
	Call,
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	flavor: Flavor,
	target: Record,
	input: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::CollectionInput);
	state.data[FLAVOR] = flavor as u8;
	state.edges[TARGET] = heap.allocate(target)?;
	state.edges[INPUT] = input;
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	Ok(match state.data[PHASE] {
		GET_ADDER => Step::Request(Request::Named {
			receiver: heap.read(state.edges[TARGET]),
			name: if state.data[FLAVOR] == Flavor::Map as u8 {
				"set"
			} else {
				"add"
			},
		}),
		START_ITERATOR => {
			state.edges[INPUT] =
				iterator_protocol::start(heap, state.edges[INPUT])?;
			state.data[PHASE] = ACQUIRE;
			heap.write(id, state);
			Step::Pending
		}
		ACQUIRE | READ => Step::Iterate {
			protocol: state.edges[INPUT],
			mode: if state.data[PHASE] == ACQUIRE {
				Mode::Acquire
			} else {
				Mode::Read
			},
		},
		READ_KEY | READ_VALUE => Step::Request(Request::Element {
			receiver: heap.read(state.edges[ENTRY]),
			index: u64::from(state.data[PHASE] == READ_VALUE),
		}),
		CALL_ADDER => Step::Call,
		INVALID => Step::TypeError,
		_ => unreachable!(),
	})
}

pub(crate) fn acquired(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[PHASE] = READ;
	heap.write(id, state);
}

pub(crate) fn entry(heap: &mut Heap<'_>, id: Id, value: Id) -> bool {
	let mut state = heap.read(id);
	let map = state.data[FLAVOR] == Flavor::Map as u8;
	if map && coercion::is_primitive(heap.read(value)) {
		return false;
	}
	state.edges[ENTRY] = value;
	state.data[PHASE] = if map { READ_KEY } else { CALL_ADDER };
	heap.write(id, state);
	true
}

pub(crate) struct Adder {
	pub(crate) function: Record,
	pub(crate) receiver: Record,
	arguments: [Record; 2],
	start: usize,
}

impl Adder {
	pub(crate) fn arguments(&self) -> &[Record] {
		&self.arguments[self.start..]
	}
}

pub(crate) fn adder(heap: &Heap<'_>, id: Id) -> Adder {
	let state = heap.read(id);
	let key = heap.get(state.edges[KEY]);
	Adder {
		function: heap.read(state.edges[ADDER]),
		receiver: heap.read(state.edges[TARGET]),
		start: usize::from(key.is_none()),
		arguments: [
			key.unwrap_or_else(|| Record::new(Kind::Operand)),
			heap.read(state.edges[ENTRY]),
		],
	}
}

pub(crate) fn result(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[TARGET])
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> (Id, bool) {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	let called = state.data[PHASE] == CALL_ADDER;
	if !called {
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut value);
		heap.write(slot, value);
	}
	state.data[PHASE] = match state.data[PHASE] {
		GET_ADDER if intrinsic::callable(value) => {
			state.edges[ADDER] = slot;
			START_ITERATOR
		}
		GET_ADDER => INVALID,
		READ_KEY => {
			state.edges[KEY] = slot;
			READ_VALUE
		}
		READ_VALUE => {
			state.edges[ENTRY] = slot;
			CALL_ADDER
		}
		CALL_ADDER => {
			state.edges[KEY] = Id::NONE;
			state.edges[ENTRY] = Id::NONE;
			iterator_protocol::leave_body(heap, state.edges[INPUT]);
			READ
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	(rest, called)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(flavor) = Flavor::decode(state.data[FLAVOR]) else {
		return false;
	};
	let is = |id, kind| heap.get(id).is_some_and(|value| value.kind == kind);
	let operand = |id| heap.get(id).filter(|value| value.kind == Kind::Operand);
	let phase = state.data[PHASE];
	phase <= INVALID
		&& operand(state.edges[TARGET]).is_some_and(|target| {
			collection::backing(heap, target, flavor).is_some()
		})
		&& (if matches!(phase, GET_ADDER | START_ITERATOR | INVALID) {
			is(state.edges[INPUT], Kind::Operand)
		} else {
			is(state.edges[INPUT], Kind::IteratorProtocol)
		})
		&& (if matches!(phase, GET_ADDER | INVALID) {
			state.edges[ADDER] == Id::NONE
		} else {
			operand(state.edges[ADDER]).is_some_and(intrinsic::callable)
		})
		&& (if matches!(phase, READ_KEY | READ_VALUE) {
			flavor == Flavor::Map
				&& operand(state.edges[ENTRY])
					.is_some_and(|entry| !coercion::is_primitive(entry))
		} else if phase == CALL_ADDER {
			is(state.edges[ENTRY], Kind::Operand)
		} else {
			state.edges[ENTRY] == Id::NONE
		})
		&& if flavor == Flavor::Map && matches!(phase, READ_VALUE | CALL_ADDER)
		{
			is(state.edges[KEY], Kind::Operand)
		} else {
			state.edges[KEY] == Id::NONE
		}
}
