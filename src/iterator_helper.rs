use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, evaluation, intrinsic, iterator_protocol, object,
};

const PROTOCOL: usize = 0;
const CALLBACK: usize = 1;
const ELEMENT: usize = 2;
const METHOD: usize = 0;
const PHASE: usize = 1;
const INDEX: usize = 8;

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
}

pub(crate) const METHODS: &[(&str, Method)] =
	&[("map", Method::Map), ("filter", Method::Filter)];

impl Method {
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
	Iterate(Id),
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
	state.data[PHASE] = if close {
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
		READ | CLOSE => Step::Iterate(protocol),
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
	state.data[PHASE] = CALL;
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
		DONE
	} else {
		IDLE
	};
	heap.write(id, state);
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let phase = state.data[PHASE];
	Method::decode(state.data[METHOD]).is_some()
		&& state.edges[3..].iter().all(|&id| id == Id::NONE)
		&& match phase {
			DONE => state.edges[..3].iter().all(|&id| id == Id::NONE),
			ACQUIRE..=CLOSE => {
				is(state.edges[PROTOCOL], Kind::IteratorProtocol)
					&& heap.get(state.edges[CALLBACK]).is_some_and(|operand| {
						operand.kind == Kind::Operand
							&& intrinsic::callable(operand)
					})
					&& if matches!(phase, CALL | EMIT) {
						is(state.edges[ELEMENT], Kind::Operand)
					} else {
						state.edges[ELEMENT] == Id::NONE
					}
			}
			_ => false,
		}
}
