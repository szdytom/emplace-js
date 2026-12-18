use crate::apply_arguments::Request;
use crate::collection::{self, Flavor};
use crate::heap::{Heap, Id, Kind, Record};
use crate::iterator_protocol::{self, Mode};
use crate::{MemoryError, coercion, intrinsic, object};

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
const COERCE_KEY: u8 = 8;
const PUT_PROPERTY: u8 = 9;
const OBJECT_ENTRIES: u8 = 2;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Iterate { protocol: Id, mode: Mode },
	Call,
	CoerceKey(Id),
	Stored(Id),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	flavor: Flavor,
	target: Record,
	input: Id,
) -> Result<Id, MemoryError> {
	start_input(heap, flavor as u8, target, input)
}

pub(crate) fn start_object(
	heap: &mut Heap<'_>,
	input: Id,
) -> Result<Id, MemoryError> {
	let prototype = object::object_prototype(heap)?;
	heap.require(3)?;
	let output = object::ordinary(object::with_prototype(heap, prototype)?);
	start_input(heap, OBJECT_ENTRIES, output, input)
}

fn start_input(
	heap: &mut Heap<'_>,
	flavor: u8,
	target: Record,
	input: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::CollectionInput);
	state.data[FLAVOR] = flavor;
	if flavor == OBJECT_ENTRIES {
		state.data[PHASE] = START_ITERATOR;
	}
	state.edges[TARGET] = heap.allocate(target)?;
	state.edges[INPUT] = input;
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	Ok(match state.data[PHASE] {
		GET_ADDER => Step::Request(Request::Named {
			receiver: heap.read(state.edges[TARGET]),
			name: if Flavor::decode(state.data[FLAVOR]).unwrap().map() {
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
		COERCE_KEY => Step::CoerceKey(state.edges[KEY]),
		PUT_PROPERTY => return put_property(heap, id, state),
		INVALID => Step::TypeError,
		_ => unreachable!(),
	})
}

fn put_property(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
) -> Result<Step, MemoryError> {
	let target = heap.read(state.edges[TARGET]).edges[1];
	let search = state.edges[ADDER];
	if search == Id::NONE {
		state.edges[ADDER] = object::prepare_search(heap, target, false)?;
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	let key =
		object::PropertyKey::from_operand(heap, heap.read(state.edges[KEY]))
			.unwrap();
	let property = match object::search(heap, search, key)? {
		object::Search::Proxy(_) => unreachable!(),
		object::Search::Pending => return Ok(Step::Pending),
		object::Search::Found(property) => property,
		object::Search::Missing
		| object::Search::ArrayLength(_)
		| object::Search::TypedElement(_, _)
		| object::Search::TypedInvalid(_) => Id::NONE,
	};
	let value = heap.read(state.edges[ENTRY]);
	object::set_data_property(
		heap,
		target,
		property,
		key,
		value,
		object::DATA_ATTRIBUTES,
	)?;
	state.edges[ADDER] = Id::NONE;
	state.edges[ENTRY] = Id::NONE;
	state.edges[KEY] = Id::NONE;
	state.data[PHASE] = READ;
	heap.write(id, state);
	Ok(Step::Stored(state.edges[INPUT]))
}

pub(crate) fn acquired(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[PHASE] = READ;
	heap.write(id, state);
}

pub(crate) fn entry(heap: &mut Heap<'_>, id: Id, value: Id) -> bool {
	let mut state = heap.read(id);
	let pair = Flavor::decode(state.data[FLAVOR]).is_none_or(Flavor::map);
	if pair && coercion::is_primitive(heap.read(value)) {
		return false;
	}
	state.edges[ENTRY] = value;
	state.data[PHASE] = if pair { READ_KEY } else { CALL_ADDER };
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
			if state.data[FLAVOR] == OBJECT_ENTRIES {
				COERCE_KEY
			} else {
				CALL_ADDER
			}
		}
		COERCE_KEY => {
			state.edges[KEY] = slot;
			PUT_PROPERTY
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
	let flavor = Flavor::decode(state.data[FLAVOR]);
	let object_entries = state.data[FLAVOR] == OBJECT_ENTRIES;
	let pair = flavor.is_some_and(Flavor::map) || object_entries;
	let is = |id, kind| heap.get(id).is_some_and(|value| value.kind == kind);
	let operand = |id| heap.get(id).filter(|value| value.kind == Kind::Operand);
	let phase = state.data[PHASE];
	let adder = state.edges[ADDER];
	(if object_entries {
		matches!(
			phase,
			START_ITERATOR..=READ_VALUE | COERCE_KEY | PUT_PROPERTY
		)
	} else {
		flavor.is_some() && phase <= INVALID
	}) && operand(state.edges[TARGET]).is_some_and(|target| {
		if let Some(flavor) = flavor {
			collection::backing(heap, target, flavor).is_some()
		} else {
			target.data[0] == intrinsic::ORDINARY_OBJECT
				&& is(target.edges[1], Kind::Object)
		}
	}) && (if matches!(phase, GET_ADDER | START_ITERATOR | INVALID) {
		is(state.edges[INPUT], Kind::Operand)
	} else {
		is(state.edges[INPUT], Kind::IteratorProtocol)
	}) && (if object_entries {
		adder == Id::NONE
			|| phase == PUT_PROPERTY && is(adder, Kind::PropertySearch)
	} else if matches!(phase, GET_ADDER | INVALID) {
		adder == Id::NONE
	} else {
		operand(adder).is_some_and(intrinsic::callable)
	}) && (if matches!(phase, READ_KEY | READ_VALUE) {
		pair && operand(state.edges[ENTRY])
			.is_some_and(|entry| !coercion::is_primitive(entry))
	} else if matches!(phase, CALL_ADDER | COERCE_KEY | PUT_PROPERTY) {
		is(state.edges[ENTRY], Kind::Operand)
	} else {
		state.edges[ENTRY] == Id::NONE
	}) && match phase {
		PUT_PROPERTY => operand(state.edges[KEY]).is_some_and(|key| {
			matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL)
		}),
		READ_VALUE | CALL_ADDER | COERCE_KEY if pair => {
			is(state.edges[KEY], Kind::Operand)
		}
		_ => state.edges[KEY] == Id::NONE,
	}
}
