use crate::heap::{Heap, Id, Kind, Record};
use crate::promise::capability;
use crate::{MemoryError, array, error, intrinsic, iterator_protocol, object};
use intrinsic::Builtin;

const CREATE: u8 = 0;
const GET_RESOLVE: u8 = 1;
const GET_ITERATOR: u8 = 2;
const ITERATE: u8 = 3;
const CALL_RESOLVE: u8 = 4;
const GET_THEN: u8 = 5;
const CALL_THEN: u8 = 6;
const FULFILL: u8 = 7;
const REJECT: u8 = 8;
const DONE: u8 = 9;

const GUARD: usize = 1;
const GROUP: usize = 0;
const INPUT_OR_THEN: usize = 1;
const ITERATOR: usize = 2;
const RESOLVE: usize = 3;
const CURRENT: usize = 4;

const CAPABILITY: usize = 0;
const VALUES: usize = 1;
const REMAINING: usize = 4;

const POSITION: usize = 1;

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
		[Self::All, Self::Race, Self::AllSettled, Self::Any]
			.get(usize::from(byte))
			.copied()
	}
}

pub(crate) enum Step {
	Pending,
	Construct {
		constructor: Record,
		executor: Record,
	},
	Guard,
	Read {
		receiver: Record,
		name: &'static str,
	},
	Iterate(Id),
	Resolve {
		method: Record,
		receiver: Record,
		argument: Record,
	},
	Then {
		method: Record,
		receiver: Record,
		handlers: [Record; 2],
	},
	Settle {
		method: Record,
		argument: Record,
		unguard: bool,
	},
	Done {
		value: Record,
		guarded: bool,
	},
	Type,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	constructor: Id,
	iterable: Id,
	mode: Mode,
) -> Result<Id, MemoryError> {
	heap.require(
		3 + u32::from(mode != Mode::Race) + u32::from(iterable == Id::NONE),
	)?;
	let mut group = Record::new(Kind::PromiseCombinatorGroup);
	group.data[0] = mode as u8;
	group.edges[CAPABILITY] = capability::start(heap, constructor)?;
	if mode != Mode::Race {
		group.edges[VALUES] = array::allocate(heap, 0)?;
		group.set_number(REMAINING, 1);
	}
	let mut operation = Record::new(Kind::PromiseCombinator);
	operation.edges[GROUP] = heap.allocate(group)?;
	operation.edges[INPUT_OR_THEN] = if iterable == Id::NONE {
		heap.allocate(Record::new(Kind::Operand))?
	} else {
		iterable
	};
	heap.allocate(operation)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let group = heap.read(state.edges[GROUP]);
	let cap = group.edges[CAPABILITY];
	Ok(match state.data[0] {
		CREATE => match capability::step(heap, cap)? {
			capability::Step::Pending => Step::Pending,
			capability::Step::Construct {
				constructor,
				executor,
			} => Step::Construct {
				constructor,
				executor,
			},
			capability::Step::Ready => Step::Guard,
			capability::Step::Type => Step::Type,
		},
		GET_RESOLVE => Step::Read {
			receiver: capability::constructor(heap, cap),
			name: "resolve",
		},
		GET_ITERATOR => {
			if !intrinsic::callable(heap.read(state.edges[RESOLVE])) {
				return Ok(Step::Type);
			}
			state.edges[ITERATOR] =
				iterator_protocol::start(heap, state.edges[INPUT_OR_THEN])?;
			state.edges[INPUT_OR_THEN] = Id::NONE;
			state.data[0] = ITERATE;
			heap.write(id, state);
			Step::Pending
		}
		ITERATE => Step::Iterate(state.edges[ITERATOR]),
		CALL_RESOLVE => Step::Resolve {
			method: heap.read(state.edges[RESOLVE]),
			receiver: capability::constructor(heap, cap),
			argument: heap.read(state.edges[CURRENT]),
		},
		GET_THEN => Step::Read {
			receiver: heap.read(state.edges[CURRENT]),
			name: "then",
		},
		CALL_THEN => {
			let method = heap.read(state.edges[INPUT_OR_THEN]);
			if !intrinsic::callable(method) {
				return Ok(Step::Type);
			}
			Step::Then {
				method,
				receiver: heap.read(state.edges[CURRENT]),
				handlers: handlers(heap, state.edges[GROUP], group)?,
			}
		}
		FULFILL => Step::Settle {
			method: capability::settlement(heap, cap, false),
			argument: object::from_id(heap, group.edges[VALUES]).unwrap(),
			unguard: false,
		},
		REJECT => Step::Settle {
			method: capability::settlement(heap, cap, true),
			argument: heap.read(state.edges[CURRENT]),
			unguard: state.data[GUARD] != 0,
		},
		DONE => Step::Done {
			value: capability::promise(heap, cap),
			guarded: state.data[GUARD] != 0,
		},
		_ => unreachable!(),
	})
}

pub(crate) fn guarded(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[0] = GET_RESOLVE;
	state.data[GUARD] = 1;
	heap.write(id, state);
}

pub(crate) fn unguard(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[GUARD] = 0;
	heap.write(id, state);
}

pub(crate) fn reject(heap: &mut Heap<'_>, id: Id, reason: Id) {
	let mut state = heap.read(id);
	state.data[0] = REJECT;
	state.data[GUARD] = 0;
	state.edges[INPUT_OR_THEN] = Id::NONE;
	state.edges[ITERATOR] = Id::NONE;
	state.edges[RESOLVE] = Id::NONE;
	state.edges[CURRENT] = reason;
	heap.write(id, state);
}

pub(crate) fn yielded(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<bool, MemoryError> {
	let mut state = heap.read(id);
	let group_id = state.edges[GROUP];
	let mut group = heap.read(group_id);
	let values = group.edges[VALUES];
	if values != Id::NONE {
		if heap.read(values).word(0) == u32::MAX {
			return Ok(false);
		}
		array::append(heap, values, Some(Record::new(Kind::Operand)))?;
		group.set_number(REMAINING, group.number(REMAINING) + 1);
		heap.write(group_id, group);
	}
	state.edges[CURRENT] =
		iterator_protocol::take_element(heap, state.edges[ITERATOR], true);
	state.data[0] = CALL_RESOLVE;
	heap.write(id, state);
	Ok(true)
}

pub(crate) fn exhausted(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<(), MemoryError> {
	let mut state = heap.read(id);
	let group_id = state.edges[GROUP];
	let mut group = heap.read(group_id);
	let values = group.edges[VALUES];
	state.data[0] = DONE;
	if values != Id::NONE {
		let remaining = group.number(REMAINING) - 1;
		if remaining == 0 {
			if group.data[0] == Mode::Any as u8 {
				heap.require(4)?;
				let failure = aggregate(heap, values)?;
				state.edges[CURRENT] = heap.allocate(failure)?;
				state.data[0] = REJECT;
			} else {
				state.data[0] = FULFILL;
			}
		}
		group.set_number(REMAINING, remaining);
		heap.write(group_id, group);
	}
	state.edges[ITERATOR] = Id::NONE;
	state.edges[RESOLVE] = Id::NONE;
	heap.write(id, state);
	Ok(())
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	slot: Id,
) -> (Id, Option<Id>) {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	let mut body = None;
	let field = match state.data[0] {
		CREATE => {
			let group = heap.read(state.edges[GROUP]);
			capability::receive(heap, group.edges[CAPABILITY], slot);
			return (rest, None);
		}
		GET_RESOLVE => {
			state.data[0] = GET_ITERATOR;
			Some(RESOLVE)
		}
		CALL_RESOLVE => {
			state.data[0] = GET_THEN;
			Some(CURRENT)
		}
		GET_THEN => {
			state.data[0] = CALL_THEN;
			Some(INPUT_OR_THEN)
		}
		CALL_THEN => {
			state.data[0] = ITERATE;
			state.edges[CURRENT] = Id::NONE;
			state.edges[INPUT_OR_THEN] = Id::NONE;
			body = Some(state.edges[ITERATOR]);
			None
		}
		FULFILL | REJECT => {
			state.data[0] = DONE;
			state.edges[CURRENT] = Id::NONE;
			None
		}
		_ => unreachable!(),
	};
	if let Some(field) = field {
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut value);
		heap.write(slot, value);
		state.edges[field] = slot;
	}
	heap.write(id, state);
	(rest, body)
}

fn handlers(
	heap: &mut Heap<'_>,
	id: Id,
	group: Record,
) -> Result<[Record; 2], MemoryError> {
	let mode = Mode::decode(group.data[0]).unwrap();
	let cap = group.edges[CAPABILITY];
	let mut resolve = capability::settlement(heap, cap, false);
	let mut reject = capability::settlement(heap, cap, true);
	if mode != Mode::Race {
		let prototype = object::function_prototype_intrinsic(heap)?;
		let count = if mode == Mode::AllSettled { 2 } else { 1 };
		// Also reserve the call to `.then` so allocated closures survive a retry.
		heap.require(1 + 6 * count + 6)?;
		let mut element = Record::new(Kind::PromiseCombinatorElement);
		element.edges[GROUP] = id;
		element.edges[POSITION] =
			array::last_item(heap.read(group.edges[VALUES]));
		let element = heap.allocate(element)?;
		if mode != Mode::Any {
			resolve = capability::builtin_function(
				heap,
				Builtin::PromiseElementResolve,
				prototype,
				element,
				1.0,
			)?;
		}
		if mode != Mode::All {
			reject = capability::builtin_function(
				heap,
				Builtin::PromiseElementReject,
				prototype,
				element,
				1.0,
			)?;
		}
	}
	Ok([resolve, reject])
}

pub(crate) fn settle_element(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
	rejected: bool,
) -> Result<Option<(Record, Record)>, MemoryError> {
	let mut element = heap.read(id);
	if element.data[0] != 0 {
		return Ok(None);
	}
	let group_id = element.edges[GROUP];
	let mut group = heap.read(group_id);
	let mode = Mode::decode(group.data[0]).unwrap();
	let remaining = group.number(REMAINING) - 1;
	let finishing_any = remaining == 0 && mode == Mode::Any;
	let allocations = if mode == Mode::AllSettled {
		7
	} else if finishing_any {
		3
	} else {
		0
	};
	heap.require(allocations + if remaining == 0 { 5 } else { 0 })?;
	let value = if mode == Mode::AllSettled {
		settlement_object(heap, value, rejected)?
	} else {
		value
	};
	let values = group.edges[VALUES];
	let result = if finishing_any {
		Some(aggregate(heap, values)?)
	} else if remaining == 0 {
		object::from_id(heap, values)
	} else {
		None
	};
	array::replace_item(heap, element.edges[POSITION], value);
	element.edges = [Id::NONE; crate::heap::EDGE_COUNT];
	element.data[0] = 1;
	heap.write(id, element);
	group.set_number(REMAINING, remaining);
	heap.write(group_id, group);
	Ok(result.map(|result| {
		(
			capability::settlement(
				heap,
				group.edges[CAPABILITY],
				finishing_any,
			),
			result,
		)
	}))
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
	let result = object::wrap(heap, None)?;
	let name = if rejected { "rejected" } else { "fulfilled" };
	let status = crate::text::operand(crate::text::ascii(heap, name)?);
	for (name, property) in [
		("status", status),
		(if rejected { "reason" } else { "value" }, value),
	] {
		object::add_intrinsic_property(
			heap,
			result.edges[1],
			name,
			property,
			object::DATA_ATTRIBUTES,
		)?;
	}
	Ok(result)
}

fn is(heap: &Heap<'_>, id: Id, kind: Kind) -> bool {
	heap.get(id).is_some_and(|entry| entry.kind == kind)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let [group, input, iterator, resolve, current] = record.edges;
	let phase = record.data[0];
	let guarded = record.data[GUARD];
	is(heap, group, Kind::PromiseCombinatorGroup)
		&& guarded <= 1
		&& match phase {
			CREATE => guarded == 0,
			GET_RESOLVE..=FULFILL => guarded == 1,
			REJECT | DONE => true,
			_ => false,
		}
		&& if matches!(phase, CREATE | GET_RESOLVE | GET_ITERATOR | CALL_THEN) {
			is(heap, input, Kind::Operand)
		} else {
			input == Id::NONE
		}
		&& if (ITERATE..=CALL_THEN).contains(&phase) {
			is(heap, iterator, Kind::IteratorProtocol)
		} else {
			iterator == Id::NONE
		}
		&& if (GET_ITERATOR..=CALL_THEN).contains(&phase) {
			is(heap, resolve, Kind::Operand)
		} else {
			resolve == Id::NONE
		}
		&& if matches!(phase, CALL_RESOLVE | GET_THEN | CALL_THEN | REJECT) {
			is(heap, current, Kind::Operand)
		} else {
			current == Id::NONE
		}
}

pub(crate) fn valid_group(heap: &Heap<'_>, record: Record) -> bool {
	let [capability, values, a, b, c] = record.edges;
	let Some(mode) = Mode::decode(record.data[0]) else {
		return false;
	};
	is(heap, capability, Kind::PromiseCapability)
		&& [a, b, c] == [Id::NONE; 3]
		&& if mode == Mode::Race {
			values == Id::NONE && record.number(REMAINING) == 0
		} else {
			heap.get(values).is_some_and(|array| {
				array.kind == Kind::Array
					&& record.number(REMAINING) <= u64::from(array.word(0)) + 1
			})
		}
}

pub(crate) fn valid_element(heap: &Heap<'_>, record: Record) -> bool {
	match record.data[0] {
		0 => {
			is(heap, record.edges[GROUP], Kind::PromiseCombinatorGroup)
				&& is(heap, record.edges[POSITION], Kind::ArrayItem)
				&& record.edges[2..] == [Id::NONE; 3]
		}
		1 => record.edges == [Id::NONE; crate::heap::EDGE_COUNT],
		_ => false,
	}
}
