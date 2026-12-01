use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, evaluation, intrinsic, symbol};

const SOURCE: usize = 0;
const ITERATOR: usize = 1;
const NEXT: usize = 2;
const METHOD: usize = 3;
const KEY: usize = 4;
const BODY_ACTIVE: usize = 1;
const ASYNC: usize = 2;

const GET_ITERATOR: u8 = 0;
const CALL_ITERATOR: u8 = 1;
const GET_NEXT: u8 = 2;
const NEXT_READY: u8 = 3;
const GET_DONE: u8 = 4;
const GET_VALUE: u8 = 5;
const VALUE: u8 = 6;
const DONE: u8 = 7;
const INVALID: u8 = 8;
const GET_RETURN: u8 = 9;
const CALL_RETURN: u8 = 10;
const SKIPPED: u8 = 11;
const AWAIT_NEXT: u8 = 12;
const AWAIT_RETURN: u8 = 13;

#[derive(Clone, Copy)]
pub(crate) enum Mode {
	Acquire,
	Read,
	Skip,
}

pub(crate) enum Key {
	Name(&'static str),
	Symbol(Id),
}

pub(crate) enum Step {
	Get { receiver: Record, key: Key },
	Call { receiver: Record, method: Record },
	Await(Record),
	Ready,
	Value,
	Skipped,
	Done,
	Invalid,
}

pub(crate) fn start(heap: &mut Heap<'_>, input: Id) -> Result<Id, MemoryError> {
	start_with_symbol(heap, input, false)
}

pub(crate) fn start_async(
	heap: &mut Heap<'_>,
	input: Id,
) -> Result<Id, MemoryError> {
	start_with_symbol(heap, input, true)
}

fn start_with_symbol(
	heap: &mut Heap<'_>,
	input: Id,
	asynchronous: bool,
) -> Result<Id, MemoryError> {
	let index = if asynchronous {
		symbol::ASYNC_ITERATOR
	} else {
		symbol::ITERATOR
	};
	heap.require(1 + symbol::well_known_slots(heap, index))?;
	let key = symbol::well_known(heap, index)?;
	let mut state = Record::new(Kind::IteratorProtocol);
	state.data[ASYNC] = u8::from(asynchronous);
	state.edges[SOURCE] = input;
	state.edges[KEY] = key;
	heap.allocate(state)
}

pub(crate) fn step(heap: &Heap<'_>, id: Id, mode: Mode) -> Step {
	let state = heap.read(id);
	match state.data[0] {
		GET_ITERATOR => Step::Get {
			receiver: heap.read(state.edges[SOURCE]),
			key: Key::Symbol(state.edges[KEY]),
		},
		NEXT_READY if matches!(mode, Mode::Acquire) => Step::Ready,
		CALL_ITERATOR | NEXT_READY | CALL_RETURN => {
			let (receiver, method) = match state.data[0] {
				CALL_ITERATOR => (SOURCE, METHOD),
				CALL_RETURN => (ITERATOR, METHOD),
				_ => (ITERATOR, NEXT),
			};
			let method = heap.read(state.edges[method]);
			if intrinsic::callable(method) {
				Step::Call {
					receiver: heap.read(state.edges[receiver]),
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
		GET_RETURN => Step::Get {
			receiver: heap.read(state.edges[ITERATOR]),
			key: Key::Name("return"),
		},
		AWAIT_NEXT | AWAIT_RETURN => {
			Step::Await(heap.read(state.edges[SOURCE]))
		}
		GET_DONE | GET_VALUE => Step::Get {
			receiver: heap.read(state.edges[SOURCE]),
			key: Key::Name(if state.data[0] == GET_DONE {
				"done"
			} else {
				"value"
			}),
		},
		VALUE => Step::Value,
		SKIPPED => Step::Skipped,
		DONE => Step::Done,
		INVALID => Step::Invalid,
		_ => unreachable!(),
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id, skip: bool) -> Id {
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
		NEXT_READY if state.data[ASYNC] != 0 => {
			state.edges[SOURCE] = slot;
			AWAIT_NEXT
		}
		NEXT_READY | AWAIT_NEXT if !coercion::is_primitive(value) => {
			state.edges[SOURCE] = slot;
			GET_DONE
		}
		CALL_ITERATOR | NEXT_READY | AWAIT_NEXT => {
			state.edges = [Id::NONE; crate::heap::EDGE_COUNT];
			INVALID
		}
		GET_DONE if evaluation::truthy(heap, &value) => {
			state.edges[SOURCE] = Id::NONE;
			DONE
		}
		GET_DONE if skip => {
			state.edges[SOURCE] = Id::NONE;
			SKIPPED
		}
		GET_DONE => GET_VALUE,
		GET_VALUE => {
			state.edges[SOURCE] = slot;
			VALUE
		}
		GET_RETURN
			if value.data[0] == intrinsic::PRIMITIVE
				&& matches!(
					Value::decode(&value),
					Some(Value::Null | Value::Undefined)
				) =>
		{
			DONE
		}
		GET_RETURN => {
			state.edges[METHOD] = slot;
			CALL_RETURN
		}
		CALL_RETURN if state.data[ASYNC] != 0 => {
			state.edges[METHOD] = Id::NONE;
			state.edges[SOURCE] = slot;
			AWAIT_RETURN
		}
		CALL_RETURN | AWAIT_RETURN if !coercion::is_primitive(value) => {
			state.edges[METHOD] = Id::NONE;
			state.edges[SOURCE] = Id::NONE;
			DONE
		}
		CALL_RETURN | AWAIT_RETURN => {
			state.edges = [Id::NONE; crate::heap::EDGE_COUNT];
			INVALID
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn value(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[SOURCE])
}

pub(crate) fn take_element(heap: &mut Heap<'_>, id: Id, loop_body: bool) -> Id {
	let mut state = heap.read(id);
	let slot = state.edges[SOURCE];
	state.edges[SOURCE] = Id::NONE;
	state.data[0] = NEXT_READY;
	state.data[BODY_ACTIVE] = u8::from(loop_body);
	heap.write(id, state);
	slot
}

pub(crate) fn closeable(heap: &Heap<'_>, id: Id) -> bool {
	heap.read(id).data[BODY_ACTIVE] != 0
}

pub(crate) fn enter_body(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[BODY_ACTIVE] = 1;
	heap.write(id, state);
}

pub(crate) fn leave_body(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	if state.data[BODY_ACTIVE] != 0 {
		state.data[BODY_ACTIVE] = 0;
		heap.write(id, state);
	}
}

pub(crate) fn begin_close(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[0] = GET_RETURN;
	state.data[BODY_ACTIVE] = 0;
	heap.write(id, state);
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
	let asynchronous = state.data[ASYNC] == 1;
	state.data[ASYNC] <= 1
		&& (state.data[BODY_ACTIVE] == 0
			|| state.data[BODY_ACTIVE] == 1 && phase == NEXT_READY)
		&& (match phase {
			GET_ITERATOR => {
				operand(SOURCE)
					&& heap.get(state.edges[KEY]).is_some_and(|key| {
						symbol::has_well_known_index(
							key,
							if asynchronous {
								symbol::ASYNC_ITERATOR
							} else {
								symbol::ITERATOR
							},
						)
					})
			}
			CALL_ITERATOR => operand(SOURCE) && operand(METHOD),
			GET_NEXT | NEXT_READY | DONE | GET_RETURN | SKIPPED => {
				absent(SOURCE)
			}
			CALL_RETURN => absent(SOURCE) && operand(METHOD),
			GET_DONE | GET_VALUE => object(SOURCE),
			VALUE => operand(SOURCE),
			AWAIT_NEXT | AWAIT_RETURN => asynchronous && operand(SOURCE),
			INVALID => state.edges.iter().all(|&edge| edge == Id::NONE),
			_ => false,
		})
		&& if (GET_NEXT..=DONE).contains(&phase)
			|| matches!(
				phase,
				GET_RETURN | CALL_RETURN | SKIPPED | AWAIT_NEXT | AWAIT_RETURN
			) {
			object(ITERATOR)
				&& (phase == CALL_RETURN || absent(METHOD))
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
