use super::capability;
use crate::apply_arguments::Request;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, evaluation, intrinsic};

const CONSTRUCTOR: usize = 0;
const INPUT: usize = 1;
const CAPABILITY: usize = 2;
const CALLBACK_RESULT: usize = 3;
const PHASE: usize = 0;
const METHOD: usize = 1;
const CALLBACK_REJECTED: usize = 2;
const COMPARE: u8 = 0;
const PREPARE: u8 = 1;
const CREATE: u8 = 2;
const SETTLE: u8 = 3;
const RETURN: u8 = 4;
const IDENTICAL: u8 = 5;
const CALL_CALLBACK: u8 = 6;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Method {
	Resolve,
	Reject,
	WithResolvers,
	Try,
}

impl Method {
	fn decode(value: u8) -> Option<Self> {
		[Self::Resolve, Self::Reject, Self::WithResolvers, Self::Try]
			.get(usize::from(value))
			.copied()
	}
}

pub(crate) enum Step {
	Pending,
	Read(Request),
	Construct {
		constructor: Record,
		executor: Record,
	},
	Settle {
		method: Record,
		argument: Record,
	},
	Try {
		callback: Record,
		arguments: Id,
	},
	Done(Record),
	Type,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Method,
	constructor: Id,
	input: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::PromiseStatic);
	state.data[METHOD] = method as u8;
	state.edges[CONSTRUCTOR] = constructor;
	state.edges[INPUT] = input;
	state.data[PHASE] = if matches!(method, Method::Resolve)
		&& heap
			.get(input)
			.is_some_and(|value| value.data[0] == intrinsic::PROMISE)
	{
		COMPARE
	} else {
		PREPARE
	};
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let cap = state.edges[CAPABILITY];
	let method = Method::decode(state.data[METHOD]).unwrap();
	let input = heap
		.get(state.edges[INPUT])
		.unwrap_or_else(|| Record::new(Kind::Operand));
	Ok(match state.data[PHASE] {
		COMPARE => Step::Read(Request::Named {
			receiver: input,
			name: "constructor",
		}),
		PREPARE => {
			state.edges[CAPABILITY] =
				capability::start(heap, state.edges[CONSTRUCTOR])?;
			state.data[PHASE] = CREATE;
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
			capability::Step::Type => Step::Type,
			capability::Step::Ready
				if matches!(method, Method::WithResolvers) =>
			{
				Step::Done(capability::with_resolvers(heap, cap)?)
			}
			capability::Step::Ready => {
				state.data[PHASE] = if matches!(method, Method::Try) {
					CALL_CALLBACK
				} else {
					SETTLE
				};
				heap.write(id, state);
				Step::Pending
			}
		},
		SETTLE => Step::Settle {
			method: capability::settlement(
				heap,
				cap,
				matches!(method, Method::Reject)
					|| state.data[CALLBACK_REJECTED] != 0,
			),
			argument: heap.get(state.edges[CALLBACK_RESULT]).unwrap_or(input),
		},
		RETURN => Step::Done(capability::promise(heap, cap)),
		IDENTICAL => Step::Done(input),
		CALL_CALLBACK => Step::Try {
			callback: input,
			arguments: input.edges[0],
		},
		_ => unreachable!(),
	})
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	state.data[PHASE] = match state.data[PHASE] {
		COMPARE => {
			let constructor = heap.read(state.edges[CONSTRUCTOR]);
			if evaluation::same_value(&constructor, &value) {
				IDENTICAL
			} else {
				PREPARE
			}
		}
		CREATE => {
			capability::receive(heap, state.edges[CAPABILITY], slot);
			return rest;
		}
		SETTLE => RETURN,
		CALL_CALLBACK => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			state.edges[CALLBACK_RESULT] = slot;
			state.edges[INPUT] = Id::NONE;
			SETTLE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn reject_callback(heap: &mut Heap<'_>, id: Id, reason: Id) {
	let mut state = heap.read(id);
	state.edges[CALLBACK_RESULT] = reason;
	state.edges[INPUT] = Id::NONE;
	state.data[PHASE] = SETTLE;
	state.data[CALLBACK_REJECTED] = 1;
	heap.write(id, state);
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [constructor, input, cap, result, unused] = state.edges;
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let phase = state.data[PHASE];
	let is_try = state.data[METHOD] == Method::Try as u8;
	phase <= CALL_CALLBACK
		&& Method::decode(state.data[METHOD]).is_some()
		&& is(constructor, Kind::Operand)
		&& (input == Id::NONE || is(input, Kind::Operand))
		&& (!matches!(phase, COMPARE | IDENTICAL)
			|| state.data[METHOD] == Method::Resolve as u8
				&& heap
					.get(input)
					.is_some_and(|value| value.data[0] == intrinsic::PROMISE))
		&& (phase != CALL_CALLBACK || is_try)
		&& (if (CREATE..=RETURN).contains(&phase) || phase == CALL_CALLBACK {
			is(cap, Kind::PromiseCapability)
		} else {
			cap == Id::NONE
		})
		&& (if is_try && matches!(phase, SETTLE | RETURN) {
			is(result, Kind::Operand)
		} else {
			result == Id::NONE
		})
		&& state.data[CALLBACK_REJECTED]
			<= u8::from(is_try && matches!(phase, SETTLE | RETURN))
		&& unused == Id::NONE
}
