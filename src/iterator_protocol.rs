use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, coercion, evaluation, intrinsic, symbol};

const SOURCE: usize = 0;
const ITERATOR: usize = 1;
const NEXT: usize = 2;
const METHOD: usize = 3;
const KEY: usize = 4;

const GET_ITERATOR: u8 = 0;
const CALL_ITERATOR: u8 = 1;
const GET_NEXT: u8 = 2;
const NEXT_READY: u8 = 3;
const GET_DONE: u8 = 4;
const GET_VALUE: u8 = 5;
const VALUE: u8 = 6;
const DONE: u8 = 7;
const INVALID: u8 = 8;

pub(crate) enum Key {
	Name(&'static str),
	Symbol(Id),
}

pub(crate) enum Step {
	Get { receiver: Record, key: Key },
	Call { receiver: Record, method: Record },
	Ready,
	Value,
	Done,
	Invalid,
}

pub(crate) fn start(heap: &mut Heap<'_>, input: Id) -> Result<Id, MemoryError> {
	let key = symbol::well_known(heap, symbol::ITERATOR)?;
	let mut state = Record::new(Kind::IteratorProtocol);
	state.edges[SOURCE] = input;
	state.edges[KEY] = key;
	heap.allocate(state)
}

pub(crate) fn step(heap: &Heap<'_>, id: Id, acquiring: bool) -> Step {
	let state = heap.read(id);
	match state.data[0] {
		GET_ITERATOR => Step::Get {
			receiver: heap.read(state.edges[SOURCE]),
			key: Key::Symbol(state.edges[KEY]),
		},
		CALL_ITERATOR | NEXT_READY
			if state.data[0] != NEXT_READY || !acquiring =>
		{
			let (receiver, method) = if state.data[0] == CALL_ITERATOR {
				(state.edges[SOURCE], state.edges[METHOD])
			} else {
				(state.edges[ITERATOR], state.edges[NEXT])
			};
			let method = heap.read(method);
			if intrinsic::callable(method) {
				Step::Call {
					receiver: heap.read(receiver),
					method,
				}
			} else {
				Step::Invalid
			}
		}
		GET_NEXT => Step::Get {
			receiver: heap.read(state.edges[ITERATOR]),
			key: Key::Name("next"),
		},
		NEXT_READY => Step::Ready,
		GET_DONE | GET_VALUE => Step::Get {
			receiver: heap.read(state.edges[SOURCE]),
			key: Key::Name(if state.data[0] == GET_DONE {
				"done"
			} else {
				"value"
			}),
		},
		VALUE => Step::Value,
		DONE => Step::Done,
		INVALID => Step::Invalid,
		_ => unreachable!(),
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	state.data[0] = match state.data[0] {
		GET_ITERATOR => {
			state.edges[KEY] = Id::NONE;
			state.edges[METHOD] = slot;
			CALL_ITERATOR
		}
		CALL_ITERATOR if !coercion::is_primitive(value) => {
			state.edges[SOURCE] = Id::NONE;
			state.edges[METHOD] = Id::NONE;
			state.edges[ITERATOR] = slot;
			GET_NEXT
		}
		GET_NEXT => {
			state.edges[NEXT] = slot;
			NEXT_READY
		}
		NEXT_READY if !coercion::is_primitive(value) => {
			state.edges[SOURCE] = slot;
			GET_DONE
		}
		CALL_ITERATOR | NEXT_READY => {
			state.edges = [Id::NONE; crate::heap::EDGE_COUNT];
			INVALID
		}
		GET_DONE if evaluation::truthy(heap, &value) => {
			state.edges[SOURCE] = Id::NONE;
			DONE
		}
		GET_DONE => GET_VALUE,
		GET_VALUE => {
			state.edges[SOURCE] = slot;
			VALUE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn take_value(heap: &mut Heap<'_>, id: Id, rest: Id) -> Id {
	let mut state = heap.read(id);
	let slot = state.edges[SOURCE];
	let mut value = heap.read(slot);
	value.edges[0] = rest;
	heap.write(slot, value);
	state.edges[SOURCE] = Id::NONE;
	state.data[0] = NEXT_READY;
	heap.write(id, state);
	slot
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let operand = |index| {
		heap.get(state.edges[index])
			.is_some_and(|value| value.kind == Kind::Operand)
	};
	let object = |index| {
		heap.get(state.edges[index]).is_some_and(|value| {
			value.kind == Kind::Operand && !coercion::is_primitive(value)
		})
	};
	let absent = |index| state.edges[index] == Id::NONE;
	let phase = state.data[0];
	(match phase {
		GET_ITERATOR => {
			operand(SOURCE)
				&& heap.get(state.edges[KEY]).is_some_and(|key| {
					symbol::has_well_known_index(key, symbol::ITERATOR)
				})
		}
		CALL_ITERATOR => operand(SOURCE) && operand(METHOD),
		GET_NEXT | NEXT_READY | DONE => absent(SOURCE),
		GET_DONE | GET_VALUE => object(SOURCE),
		VALUE => operand(SOURCE),
		INVALID => state.edges.iter().all(|&edge| edge == Id::NONE),
		_ => false,
	}) && if (GET_NEXT..=DONE).contains(&phase) {
		object(ITERATOR)
			&& absent(METHOD)
			&& absent(KEY)
			&& if phase == GET_NEXT {
				absent(NEXT)
			} else {
				operand(NEXT)
			}
	} else {
		absent(ITERATOR)
			&& absent(NEXT)
			&& (phase == CALL_ITERATOR || absent(METHOD))
			&& (phase == GET_ITERATOR || absent(KEY))
	}
}
