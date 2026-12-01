use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, coercion, evaluation, intrinsic, symbol};

const SOURCE: usize = 0;
const ITERATOR: usize = 1;
const NEXT: usize = 2;
const METHOD: usize = 3;
const BODY_ACTIVE: usize = 1;
const ITERATOR_KIND: usize = 2;
const RESULT_DONE: usize = 3;
const CLOSING: usize = 4;
const DEFER_SYNC_CLOSE: usize = 5;
const DIRECT_FALLBACK: usize = 6;

const SYNC: u8 = 0;
const ASYNC: u8 = 1;
const ASYNC_FROM_SYNC: u8 = 2;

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
const AWAIT_SYNC_VALUE: u8 = 14;
const AWAIT_SYNC_CONTINUATION: u8 = 15;
const AWAIT_MISSING_RETURN: u8 = 16;
const REJECT_SYNC_RESULT: u8 = 17;
const GET_ADAPTED_DONE: u8 = 18;
const GET_ADAPTED_VALUE: u8 = 19;

#[derive(Clone, Copy)]
pub(crate) enum Mode {
	Acquire,
	Read,
	Skip,
}

pub(crate) enum Key {
	Name(&'static str),
	Symbol(usize),
}

pub(crate) enum Step {
	Get { receiver: Record, key: Key },
	Call { receiver: Record, method: Record },
	Await(Record),
	AwaitResult { value: Record, done: bool },
	RejectType,
	Ready,
	Value,
	Skipped,
	Done,
	Invalid,
}

pub(crate) fn start(heap: &mut Heap<'_>, input: Id) -> Result<Id, MemoryError> {
	start_with_kind(heap, input, SYNC)
}

pub(crate) fn start_direct(
	heap: &mut Heap<'_>,
	iterator: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::IteratorProtocol);
	state.data[0] = GET_NEXT;
	state.edges[ITERATOR] = iterator;
	heap.allocate(state)
}

pub(crate) fn start_direct_for_close(
	heap: &mut Heap<'_>,
	iterator: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::IteratorProtocol);
	state.data[0] = NEXT_READY;
	state.data[BODY_ACTIVE] = 1;
	state.edges[ITERATOR] = iterator;
	state.edges[NEXT] = heap.allocate(Record::new(Kind::Operand))?;
	heap.allocate(state)
}

pub(crate) fn prepare_direct(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[0] = GET_NEXT;
	state.data[BODY_ACTIVE] = 0;
	state.edges[NEXT] = Id::NONE;
	heap.write(id, state);
}

pub(crate) fn start_flattenable(
	heap: &mut Heap<'_>,
	input: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::IteratorProtocol);
	state.edges[SOURCE] = input;
	state.data[DIRECT_FALLBACK] = 1;
	heap.allocate(state)
}

pub(crate) fn start_with_method(
	heap: &mut Heap<'_>,
	input: Id,
	method: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::IteratorProtocol);
	state.data[0] = CALL_ITERATOR;
	state.edges[SOURCE] = input;
	state.edges[METHOD] = method;
	heap.allocate(state)
}

pub(crate) fn start_async(
	heap: &mut Heap<'_>,
	input: Id,
) -> Result<Id, MemoryError> {
	start_with_kind(heap, input, ASYNC)
}

fn start_with_kind(
	heap: &mut Heap<'_>,
	input: Id,
	kind: u8,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::IteratorProtocol);
	state.data[ITERATOR_KIND] = kind;
	state.edges[SOURCE] = input;
	heap.allocate(state)
}

pub(crate) fn step(heap: &Heap<'_>, id: Id, mode: Mode) -> Step {
	let state = heap.read(id);
	match state.data[0] {
		GET_ITERATOR => Step::Get {
			receiver: heap.read(state.edges[SOURCE]),
			key: Key::Symbol(if state.data[ITERATOR_KIND] == ASYNC {
				symbol::ASYNC_ITERATOR
			} else {
				symbol::ITERATOR
			}),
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
			} else if state.data[ITERATOR_KIND] == ASYNC_FROM_SYNC
				&& state.data[0] != CALL_ITERATOR
			{
				Step::RejectType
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
		AWAIT_NEXT | AWAIT_RETURN | AWAIT_SYNC_VALUE => {
			Step::Await(heap.read(state.edges[SOURCE]))
		}
		AWAIT_SYNC_CONTINUATION => Step::AwaitResult {
			value: heap.read(state.edges[SOURCE]),
			done: state.data[RESULT_DONE] != 0,
		},
		AWAIT_MISSING_RETURN => Step::AwaitResult {
			value: Record::new(Kind::Operand),
			done: true,
		},
		GET_DONE | GET_VALUE | GET_ADAPTED_DONE | GET_ADAPTED_VALUE => {
			Step::Get {
				receiver: heap.read(state.edges[SOURCE]),
				key: Key::Name(
					if matches!(state.data[0], GET_DONE | GET_ADAPTED_DONE) {
						"done"
					} else {
						"value"
					},
				),
			}
		}
		VALUE => Step::Value,
		SKIPPED => Step::Skipped,
		DONE => Step::Done,
		REJECT_SYNC_RESULT => Step::RejectType,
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
	let kind = state.data[ITERATOR_KIND];
	state.data[0] = match state.data[0] {
		GET_ITERATOR if kind == ASYNC && crate::object::is_nullish(value) => {
			state.data[ITERATOR_KIND] = ASYNC_FROM_SYNC;
			GET_ITERATOR
		}
		GET_ITERATOR
			if state.data[DIRECT_FALLBACK] != 0
				&& crate::object::is_nullish(value)
				&& !coercion::is_primitive(heap.read(state.edges[SOURCE])) =>
		{
			state.edges[ITERATOR] = state.edges[SOURCE];
			state.edges[SOURCE] = Id::NONE;
			GET_NEXT
		}
		GET_ITERATOR => {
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
		NEXT_READY if kind == ASYNC => {
			state.edges[SOURCE] = slot;
			AWAIT_NEXT
		}
		NEXT_READY | AWAIT_NEXT if !coercion::is_primitive(value) => {
			state.edges[SOURCE] = slot;
			GET_DONE
		}
		NEXT_READY | CALL_RETURN
			if kind == ASYNC_FROM_SYNC && coercion::is_primitive(value) =>
		{
			state.edges = [Id::NONE; crate::heap::EDGE_COUNT];
			REJECT_SYNC_RESULT
		}
		CALL_ITERATOR | NEXT_READY | AWAIT_NEXT => {
			state.edges = [Id::NONE; crate::heap::EDGE_COUNT];
			INVALID
		}
		GET_DONE if kind == ASYNC_FROM_SYNC => {
			state.data[RESULT_DONE] =
				u8::from(evaluation::truthy(heap, &value));
			GET_VALUE
		}
		GET_DONE | GET_ADAPTED_DONE if evaluation::truthy(heap, &value) => {
			state.edges[SOURCE] = Id::NONE;
			DONE
		}
		GET_DONE if skip => {
			state.edges[SOURCE] = Id::NONE;
			SKIPPED
		}
		GET_DONE => GET_VALUE,
		GET_ADAPTED_DONE => GET_ADAPTED_VALUE,
		GET_VALUE if kind == ASYNC_FROM_SYNC => {
			state.edges[SOURCE] = slot;
			AWAIT_SYNC_VALUE
		}
		AWAIT_SYNC_VALUE => {
			state.edges[SOURCE] = slot;
			AWAIT_SYNC_CONTINUATION
		}
		AWAIT_SYNC_CONTINUATION | AWAIT_MISSING_RETURN => {
			let closing = state.data[CLOSING] != 0
				|| state.data[0] == AWAIT_MISSING_RETURN;
			state.data[RESULT_DONE] = 0;
			state.data[CLOSING] = 0;
			if coercion::is_primitive(value) {
				state.edges = [Id::NONE; crate::heap::EDGE_COUNT];
				INVALID
			} else if closing {
				state.edges[SOURCE] = Id::NONE;
				DONE
			} else {
				state.edges[SOURCE] = slot;
				GET_ADAPTED_DONE
			}
		}
		GET_VALUE | GET_ADAPTED_VALUE => {
			state.edges[SOURCE] = slot;
			VALUE
		}
		GET_RETURN
			if crate::object::is_nullish(value) && kind == ASYNC_FROM_SYNC =>
		{
			AWAIT_MISSING_RETURN
		}
		GET_RETURN if crate::object::is_nullish(value) => DONE,
		GET_RETURN => {
			state.edges[METHOD] = slot;
			CALL_RETURN
		}
		CALL_RETURN if kind == ASYNC => {
			state.edges[METHOD] = Id::NONE;
			state.edges[SOURCE] = slot;
			AWAIT_RETURN
		}
		CALL_RETURN
			if kind == ASYNC_FROM_SYNC && !coercion::is_primitive(value) =>
		{
			state.edges[METHOD] = Id::NONE;
			state.edges[SOURCE] = slot;
			state.data[CLOSING] = 1;
			GET_DONE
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

pub(crate) fn acquired(heap: &Heap<'_>, id: Id) -> (Record, Record) {
	let state = heap.read(id);
	(
		heap.read(state.edges[ITERATOR]),
		heap.read(state.edges[NEXT]),
	)
}

pub(crate) fn ready(state: Record) -> bool {
	state.data[0] == NEXT_READY
		&& state.edges[ITERATOR] != Id::NONE
		&& state.edges[NEXT] != Id::NONE
}

pub(crate) fn async_from_sync(state: Record) -> bool {
	state.data[ITERATOR_KIND] == ASYNC_FROM_SYNC
}

pub(crate) fn prepare_value_await(heap: &mut Heap<'_>, id: Id, value: Id) {
	let mut state = heap.read(id);
	state.edges[SOURCE] = value;
	state.data[0] = AWAIT_SYNC_VALUE;
	heap.write(id, state);
}

pub(crate) fn begin_synchronous_close(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[ITERATOR_KIND] = SYNC;
	state.data[DEFER_SYNC_CLOSE] = 1;
	heap.write(id, state);
	begin_close(heap, id);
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
	let state = heap.read(id);
	state.data[BODY_ACTIVE] != 0 || closes_on_rejection(state)
}

pub(crate) fn closes_on_rejection(state: Record) -> bool {
	state.data[0] == AWAIT_SYNC_VALUE
		&& state.data[RESULT_DONE] == 0
		&& state.data[CLOSING] == 0
}

pub(crate) fn defers_errors(heap: &Heap<'_>, id: Id) -> bool {
	let state = heap.read(id);
	(state.data[DEFER_SYNC_CLOSE] == 1
		&& matches!(state.data[0], GET_RETURN | CALL_RETURN))
		|| state.data[ITERATOR_KIND] == ASYNC_FROM_SYNC
			&& (matches!(
				state.data[0],
				NEXT_READY | GET_DONE | GET_VALUE | GET_RETURN | CALL_RETURN
			) || state.data[0] == AWAIT_SYNC_VALUE
				&& !closes_on_rejection(state))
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
	if closes_on_rejection(state) {
		state.data[ITERATOR_KIND] = SYNC;
		state.edges[SOURCE] = Id::NONE;
	}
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
	let kind = state.data[ITERATOR_KIND];
	let from_sync = kind == ASYNC_FROM_SYNC;
	kind <= ASYNC_FROM_SYNC
		&& (state.data[DIRECT_FALLBACK] == 0
			|| state.data[DIRECT_FALLBACK] == 1 && kind == SYNC)
		&& state.edges[4] == Id::NONE
		&& state.data[RESULT_DONE] <= 1
		&& state.data[CLOSING] <= 1
		&& (state.data[DEFER_SYNC_CLOSE] == 0
			|| state.data[DEFER_SYNC_CLOSE] == 1
				&& kind == SYNC
				&& matches!(phase, GET_RETURN | CALL_RETURN | DONE | INVALID))
		&& (state.data[RESULT_DONE] == 0
			|| from_sync
				&& matches!(
					phase,
					GET_VALUE | AWAIT_SYNC_VALUE | AWAIT_SYNC_CONTINUATION
				))
		&& (state.data[CLOSING] == 0
			|| from_sync
				&& matches!(
					phase,
					GET_DONE
						| GET_VALUE
						| AWAIT_SYNC_VALUE
						| AWAIT_SYNC_CONTINUATION
				))
		&& (state.data[BODY_ACTIVE] == 0
			|| state.data[BODY_ACTIVE] == 1 && phase == NEXT_READY)
		&& (match phase {
			GET_ITERATOR => operand(SOURCE),
			CALL_ITERATOR => operand(SOURCE) && operand(METHOD),
			GET_NEXT | NEXT_READY | DONE | GET_RETURN | SKIPPED => {
				absent(SOURCE)
			}
			CALL_RETURN => absent(SOURCE) && operand(METHOD),
			GET_DONE | GET_VALUE => object(SOURCE),
			GET_ADAPTED_DONE | GET_ADAPTED_VALUE => from_sync && object(SOURCE),
			VALUE => operand(SOURCE),
			AWAIT_NEXT | AWAIT_RETURN => kind == ASYNC && operand(SOURCE),
			AWAIT_SYNC_VALUE | AWAIT_SYNC_CONTINUATION => {
				from_sync && operand(SOURCE)
			}
			AWAIT_MISSING_RETURN => from_sync && absent(SOURCE),
			REJECT_SYNC_RESULT => {
				from_sync && state.edges.iter().all(|&edge| edge == Id::NONE)
			}
			INVALID => state.edges.iter().all(|&edge| edge == Id::NONE),
			_ => false,
		})
		&& if (GET_NEXT..=DONE).contains(&phase)
			|| matches!(
				phase,
				GET_RETURN
					| CALL_RETURN
					| SKIPPED
					| AWAIT_NEXT
					| AWAIT_RETURN
					| AWAIT_SYNC_VALUE
					| AWAIT_SYNC_CONTINUATION
					| AWAIT_MISSING_RETURN
					| GET_ADAPTED_DONE
					| GET_ADAPTED_VALUE
			) {
			object(ITERATOR)
				&& (phase == CALL_RETURN || absent(METHOD))
				&& if phase == GET_NEXT {
					absent(NEXT)
				} else {
					operand(NEXT)
				}
		} else {
			absent(ITERATOR)
				&& absent(NEXT)
				&& (phase == CALL_ITERATOR || absent(METHOD))
		}
}
