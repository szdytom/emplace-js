pub(crate) mod limit;

use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, evaluation, intrinsic, iterator_protocol, object,
};

const PROTOCOL: usize = 0;
const CALLBACK: usize = 1;
const ELEMENT: usize = 2;
const METHOD: usize = 0;
const PHASE: usize = 1;
const UNBOUNDED: usize = 2;
const INDEX: usize = 8;
const REMAINING: usize = 16;
const WIDE_LIMIT: usize = 3;

const ACQUIRE: u8 = 0;
const IDLE: u8 = 1;
const READ: u8 = 2;
const CALL: u8 = 3;
const EMIT: u8 = 4;
const CLOSE: u8 = 5;
const DONE: u8 = 6;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Method {
	Map,
	Filter,
	Take,
	Drop,
}

pub(crate) const METHODS: &[(&str, Method)] = &[
	("map", Method::Map),
	("filter", Method::Filter),
	("take", Method::Take),
	("drop", Method::Drop),
];

impl Method {
	pub(crate) fn has_callback(self) -> bool {
		matches!(self, Self::Map | Self::Filter)
	}

	pub(crate) fn decode(tag: u8) -> Option<Self> {
		METHODS.get(tag as usize).map(|&(_, method)| method)
	}
}

pub(crate) fn signature(tag: u8) -> Option<(&'static str, f64)> {
	METHODS.get(tag as usize).map(|&(name, _)| (name, 1.0))
}

pub(crate) enum Status {
	Idle,
	Running,
	Done,
}

pub(crate) enum Step {
	Acquire(Id),
	Iterate(Id, iterator_protocol::Mode),
	Call {
		protocol: Id,
		callback: Record,
		element: Record,
		index: Record,
	},
	Emit(Record),
}

pub(crate) fn backing(heap: &Heap<'_>, value: Record) -> Option<Id> {
	if value.data[0] != intrinsic::ORDINARY_OBJECT {
		return None;
	}
	let state = heap.read(value.edges[1]).edges[object::INTERNAL];
	heap.get(state)
		.is_some_and(|entry| entry.kind == Kind::IteratorHelper)
		.then_some(state)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Method,
	receiver: Id,
	callback: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::IteratorHelper);
	state.data[METHOD] = method as u8;
	state.edges[PROTOCOL] = iterator_protocol::start_direct(heap, receiver)?;
	state.edges[CALLBACK] = callback;
	heap.allocate(state)
}

pub(crate) fn start_limited(
	heap: &mut Heap<'_>,
	method: Method,
	protocol: Id,
	number: f64,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::IteratorHelper);
	state.data[METHOD] = method as u8;
	state.edges[PROTOCOL] = protocol;
	if number == f64::INFINITY {
		state.data[UNBOUNDED] = 1;
	} else if number >= 18_446_744_073_709_551_616.0 {
		heap.require(5)?;
		state.edges[WIDE_LIMIT] = limit::start(heap, number)?;
	} else {
		state.set_number(REMAINING, number as u64);
	}
	let state = heap.allocate(state)?;
	iterator_protocol::prepare_direct(heap, protocol);
	Ok(state)
}

fn exhausted(state: Record) -> bool {
	state.data[UNBOUNDED] == 0
		&& state.edges[WIDE_LIMIT] == Id::NONE
		&& state.number(REMAINING) == 0
}

fn decrement(heap: &mut Heap<'_>, state: &mut Record) {
	if state.data[UNBOUNDED] != 0 {
		return;
	}
	let wide = state.edges[WIDE_LIMIT];
	if wide != Id::NONE {
		if limit::decrement(heap, wide) {
			state.edges[WIDE_LIMIT] = Id::NONE;
		}
	} else {
		state.set_number(REMAINING, state.number(REMAINING) - 1);
	}
}

pub(crate) fn status(heap: &Heap<'_>, id: Id) -> Status {
	match heap.read(id).data[PHASE] {
		IDLE => Status::Idle,
		DONE => Status::Done,
		_ => Status::Running,
	}
}

pub(crate) fn created(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[PHASE] = IDLE;
	heap.write(id, state);
}

pub(crate) fn begin(heap: &mut Heap<'_>, id: Id, close: bool) {
	let mut state = heap.read(id);
	let method = Method::decode(state.data[METHOD]).unwrap();
	state.data[PHASE] =
		if close || matches!(method, Method::Take) && exhausted(state) {
			iterator_protocol::begin_close(heap, state.edges[PROTOCOL]);
			CLOSE
		} else {
			READ
		};
	heap.write(id, state);
}

pub(crate) fn step(heap: &Heap<'_>, id: Id) -> Step {
	let state = heap.read(id);
	let protocol = state.edges[PROTOCOL];
	match state.data[PHASE] {
		ACQUIRE => Step::Acquire(protocol),
		READ | CLOSE => {
			let method = Method::decode(state.data[METHOD]).unwrap();
			let mode = if state.data[PHASE] == READ
				&& matches!(method, Method::Drop)
				&& !exhausted(state)
			{
				iterator_protocol::Mode::Skip
			} else {
				iterator_protocol::Mode::Read
			};
			Step::Iterate(protocol, mode)
		}
		CALL => {
			let mut index = Record::new(Kind::Operand);
			Value::Number(state.number(INDEX) as f64).encode(&mut index);
			Step::Call {
				protocol,
				callback: heap.read(state.edges[CALLBACK]),
				element: heap.read(state.edges[ELEMENT]),
				index,
			}
		}
		EMIT => Step::Emit(heap.read(state.edges[ELEMENT])),
		_ => unreachable!(),
	}
}

pub(crate) fn yielded(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.edges[ELEMENT] =
		iterator_protocol::take_element(heap, state.edges[PROTOCOL], false);
	let method = Method::decode(state.data[METHOD]).unwrap();
	if matches!(method, Method::Take) {
		decrement(heap, &mut state);
	}
	state.data[PHASE] = if method.has_callback() { CALL } else { EMIT };
	heap.write(id, state);
}

pub(crate) fn skipped(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	iterator_protocol::take_element(heap, state.edges[PROTOCOL], false);
	decrement(heap, &mut state);
	heap.write(id, state);
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let handler = heap.read(value.edges[0]);
	let iteration = heap.read(handler.edges[0]);
	match Method::decode(state.data[METHOD]).unwrap() {
		Method::Map => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			state.edges[ELEMENT] = slot;
			state.data[PHASE] = EMIT;
		}
		Method::Filter if evaluation::truthy(heap, &value) => {
			state.data[PHASE] = EMIT
		}
		Method::Filter => {
			state.edges[ELEMENT] = Id::NONE;
			state.data[PHASE] = READ;
		}
		Method::Take | Method::Drop => unreachable!(),
	}
	state.set_number(INDEX, state.number(INDEX).saturating_add(1));
	iterator_protocol::leave_body(heap, state.edges[PROTOCOL]);
	heap.write(id, state);
	iteration.edges[0]
}

pub(crate) fn finish(heap: &mut Heap<'_>, id: Id, done: bool) {
	let mut state = heap.read(id);
	state.edges[ELEMENT] = Id::NONE;
	state.data[PHASE] = if done {
		state.edges[PROTOCOL] = Id::NONE;
		state.edges[CALLBACK] = Id::NONE;
		state.edges[WIDE_LIMIT] = Id::NONE;
		DONE
	} else {
		IDLE
	};
	heap.write(id, state);
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let phase = state.data[PHASE];
	let Some(method) = Method::decode(state.data[METHOD]) else {
		return false;
	};
	let wide = state.edges[WIDE_LIMIT];
	state.edges[4] == Id::NONE
		&& state.data[UNBOUNDED] <= 1
		&& (wide == Id::NONE
			|| !method.has_callback()
				&& state.data[UNBOUNDED] == 0
				&& state.number(REMAINING) == 0
				&& is(wide, Kind::IteratorLimit))
		&& (phase != CALL || method.has_callback())
		&& match phase {
			DONE => state.edges.iter().all(|&id| id == Id::NONE),
			ACQUIRE..=CLOSE => {
				is(state.edges[PROTOCOL], Kind::IteratorProtocol)
					&& if method.has_callback() {
						heap.get(state.edges[CALLBACK]).is_some_and(|operand| {
							operand.kind == Kind::Operand
								&& intrinsic::callable(operand)
						})
					} else {
						state.edges[CALLBACK] == Id::NONE
					}
					&& if matches!(phase, CALL | EMIT) {
						is(state.edges[ELEMENT], Kind::Operand)
					} else {
						state.edges[ELEMENT] == Id::NONE
					}
			}
			_ => false,
		}
}
