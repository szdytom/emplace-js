use crate::apply_arguments::Request;
use crate::generator::Resume;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, coercion, evaluation, intrinsic, iterator_protocol, object,
};

const OUTER: usize = 0;
const PROTOCOL: usize = 1;
const RECEIVED: usize = 2;
const VALUE: usize = 3;
const COMPLETION: usize = 1;

const ACQUIRE: u8 = 0;
const CALL_NEXT: u8 = 1;
const GET_METHOD: u8 = 2;
const CALL_METHOD: u8 = 3;
const GET_DONE: u8 = 4;
const GET_VALUE: u8 = 5;
const YIELD_RESULT: u8 = 6;
const SUSPENDED: u8 = 7;
const CLOSE: u8 = 8;
const FINISHED: u8 = 9;
const INVALID: u8 = 10;

pub(crate) enum Step {
	Acquire(Id),
	Request(Request),
	Call {
		receiver: Record,
		method: Record,
		argument: Record,
	},
	Yield(Record),
	Close(Id),
	Done {
		value: Id,
		returning: bool,
	},
	TypeError,
}

pub(crate) fn start(heap: &mut Heap<'_>, input: Id) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::GeneratorDelegation);
	state.edges[OUTER] = heap.read(input).edges[0];
	state.edges[PROTOCOL] = iterator_protocol::start(heap, input)?;
	heap.allocate(state)
}

pub(crate) fn step(heap: &Heap<'_>, state: Record) -> Step {
	let protocol = state.edges[PROTOCOL];
	let completion = Resume::decode(state.data[COMPLETION]).unwrap();
	match state.data[0] {
		ACQUIRE => Step::Acquire(protocol),
		CALL_NEXT | CALL_METHOD => {
			let (receiver, next) = iterator_protocol::acquired(heap, protocol);
			let method = if state.data[0] == CALL_NEXT {
				next
			} else {
				heap.read(state.edges[VALUE])
			};
			if intrinsic::callable(method) {
				Step::Call {
					receiver,
					method,
					argument: heap
						.get(state.edges[RECEIVED])
						.unwrap_or_else(|| Record::new(Kind::Operand)),
				}
			} else {
				Step::TypeError
			}
		}
		GET_METHOD => {
			let (receiver, _) = iterator_protocol::acquired(heap, protocol);
			let name = if matches!(completion, Resume::Return) {
				"return"
			} else {
				"throw"
			};
			Step::Request(Request::Named { receiver, name })
		}
		GET_DONE | GET_VALUE => {
			let receiver = heap.read(state.edges[VALUE]);
			let name = if state.data[0] == GET_DONE {
				"done"
			} else {
				"value"
			};
			Step::Request(Request::Named { receiver, name })
		}
		YIELD_RESULT => Step::Yield(heap.read(state.edges[VALUE])),
		CLOSE => Step::Close(protocol),
		FINISHED => Step::Done {
			value: state.edges[VALUE],
			returning: matches!(completion, Resume::Return),
		},
		INVALID => Step::TypeError,
		_ => unreachable!(),
	}
}

pub(crate) fn acquired(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[0] = CALL_NEXT;
	heap.write(id, state);
}

pub(crate) fn suspend(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[0] = SUSPENDED;
	state.edges[VALUE] = Id::NONE;
	heap.write(id, state);
}

pub(crate) fn resume(heap: &mut Heap<'_>, id: Id, action: Resume, value: Id) {
	let mut state = heap.read(id);
	state.data[0] = if matches!(action, Resume::Next) {
		CALL_NEXT
	} else {
		GET_METHOD
	};
	state.data[COMPLETION] = action as u8;
	state.edges[RECEIVED] = value;
	heap.write(id, state);
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, result: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(result);
	let outer = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(result, value);
	state.data[0] = match state.data[0] {
		GET_METHOD if object::is_nullish(value) => {
			if state.data[COMPLETION] == Resume::Return as u8 {
				state.edges[VALUE] = state.edges[RECEIVED];
				state.edges[RECEIVED] = Id::NONE;
				FINISHED
			} else {
				iterator_protocol::begin_close(heap, state.edges[PROTOCOL]);
				state.edges[RECEIVED] = Id::NONE;
				CLOSE
			}
		}
		GET_METHOD => {
			state.edges[VALUE] = result;
			CALL_METHOD
		}
		CALL_NEXT | CALL_METHOD => {
			state.edges[RECEIVED] = Id::NONE;
			if coercion::is_primitive(value) {
				state.edges[VALUE] = Id::NONE;
				INVALID
			} else {
				state.edges[VALUE] = result;
				GET_DONE
			}
		}
		GET_DONE => {
			if evaluation::truthy(heap, &value) {
				GET_VALUE
			} else {
				YIELD_RESULT
			}
		}
		GET_VALUE => {
			state.edges[VALUE] = result;
			FINISHED
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	outer
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let operand = |slot| {
		heap.get(state.edges[slot])
			.is_some_and(|record| record.kind == Kind::Operand)
	};
	let absent = |slot| state.edges[slot] == Id::NONE;
	let phase = state.data[0];
	let Some(completion) = Resume::decode(state.data[COMPLETION]) else {
		return false;
	};
	evaluation::valid_stack_slot(heap, state.edges[OUTER])
		&& heap.get(state.edges[PROTOCOL]).is_some_and(|protocol| {
			protocol.kind == Kind::IteratorProtocol
				&& (matches!(phase, ACQUIRE | CLOSE)
					|| iterator_protocol::ready(protocol))
		})
		&& state.edges[4] == Id::NONE
		&& match phase {
			ACQUIRE => {
				matches!(completion, Resume::Next)
					&& absent(RECEIVED)
					&& absent(VALUE)
			}
			CALL_NEXT => {
				matches!(completion, Resume::Next)
					&& (absent(RECEIVED) || operand(RECEIVED))
					&& absent(VALUE)
			}
			GET_METHOD => {
				!matches!(completion, Resume::Next)
					&& operand(RECEIVED)
					&& absent(VALUE)
			}
			CALL_METHOD => {
				!matches!(completion, Resume::Next)
					&& operand(RECEIVED)
					&& operand(VALUE)
			}
			GET_DONE | GET_VALUE | YIELD_RESULT => {
				absent(RECEIVED)
					&& operand(VALUE)
					&& !coercion::is_primitive(heap.read(state.edges[VALUE]))
			}
			SUSPENDED | INVALID => absent(RECEIVED) && absent(VALUE),
			CLOSE => {
				matches!(completion, Resume::Throw)
					&& absent(RECEIVED)
					&& absent(VALUE)
			}
			FINISHED => absent(RECEIVED) && operand(VALUE),
			_ => false,
		}
}
