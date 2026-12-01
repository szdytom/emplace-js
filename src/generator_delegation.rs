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
const ASYNC: usize = 2;
const ADAPTED: usize = 3;
const RESULT_DONE: usize = 4;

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
const AWAIT_RESULT: u8 = 11;
const AWAIT_VALUE: u8 = 12;
const AWAIT_ADAPTED_RESULT: u8 = 13;
const READ_AWAITED_DONE: u8 = 14;
const READ_AWAITED_VALUE: u8 = 15;
const AWAIT_RETURN: u8 = 16;
const ADAPTED_INVALID: u8 = 17;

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
	Await {
		value: Record,
		wrap: Option<bool>,
		close: Option<Id>,
	},
	Done {
		value: Id,
		returning: bool,
	},
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	input: Id,
	asynchronous: bool,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::GeneratorDelegation);
	state.edges[OUTER] = heap.read(input).edges[0];
	state.data[ASYNC] = u8::from(asynchronous);
	state.edges[PROTOCOL] = if asynchronous {
		iterator_protocol::start_async(heap, input)?
	} else {
		iterator_protocol::start(heap, input)?
	};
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
		GET_DONE | GET_VALUE | READ_AWAITED_DONE | READ_AWAITED_VALUE => {
			let receiver = heap.read(state.edges[VALUE]);
			let name = if matches!(state.data[0], GET_DONE | READ_AWAITED_DONE)
			{
				"done"
			} else {
				"value"
			};
			Step::Request(Request::Named { receiver, name })
		}
		YIELD_RESULT => Step::Yield(heap.read(state.edges[VALUE])),
		CLOSE => Step::Close(protocol),
		AWAIT_RESULT | AWAIT_VALUE | AWAIT_ADAPTED_RESULT | AWAIT_RETURN => {
			Step::Await {
				value: heap.read(state.edges[VALUE]),
				wrap: (state.data[0] == AWAIT_ADAPTED_RESULT)
					.then_some(state.data[RESULT_DONE] != 0),
				close: close_protocol(state),
			}
		}
		FINISHED => Step::Done {
			value: state.edges[VALUE],
			returning: matches!(completion, Resume::Return),
		},
		INVALID | ADAPTED_INVALID => Step::TypeError,
		_ => unreachable!(),
	}
}

pub(crate) fn acquired(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[0] = CALL_NEXT;
	state.data[ADAPTED] = u8::from(iterator_protocol::async_from_sync(
		heap.read(state.edges[PROTOCOL]),
	));
	heap.write(id, state);
}

pub(crate) fn guard_script_action(state: Record) -> bool {
	state.data[ADAPTED] != 0
		&& matches!(
			state.data[0],
			GET_METHOD | CALL_NEXT | CALL_METHOD | GET_DONE | GET_VALUE
		)
}

pub(crate) fn defer_type_error(state: Record) -> bool {
	guard_script_action(state)
		|| state.data[ADAPTED] != 0
			&& matches!(state.data[0], CLOSE | ADAPTED_INVALID)
}

pub(crate) fn close_protocol(state: Record) -> Option<Id> {
	(state.kind == Kind::GeneratorDelegation
		&& state.data[0] == AWAIT_VALUE
		&& state.data[RESULT_DONE] == 0
		&& state.data[COMPLETION] != Resume::Return as u8)
		.then_some(state.edges[PROTOCOL])
}

pub(crate) fn prepare_close_guard(
	heap: &mut Heap<'_>,
	state: Record,
	protocol: Id,
) {
	iterator_protocol::prepare_value_await(heap, protocol, state.edges[VALUE]);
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
				if state.data[ADAPTED] != 0 {
					state.data[RESULT_DONE] = 1;
					AWAIT_ADAPTED_RESULT
				} else if state.data[ASYNC] != 0 {
					AWAIT_RETURN
				} else {
					FINISHED
				}
			} else {
				if state.data[ADAPTED] != 0 {
					iterator_protocol::begin_synchronous_close(
						heap,
						state.edges[PROTOCOL],
					);
				} else {
					iterator_protocol::begin_close(heap, state.edges[PROTOCOL]);
				}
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
			if state.data[ASYNC] != 0 && state.data[ADAPTED] == 0 {
				state.edges[VALUE] = result;
				AWAIT_RESULT
			} else if coercion::is_primitive(value) {
				state.edges[VALUE] = Id::NONE;
				if state.data[ADAPTED] != 0 {
					ADAPTED_INVALID
				} else {
					INVALID
				}
			} else {
				state.edges[VALUE] = result;
				GET_DONE
			}
		}
		GET_DONE => {
			let done = evaluation::truthy(heap, &value);
			state.data[RESULT_DONE] = u8::from(done);
			if done || state.data[ADAPTED] != 0 {
				GET_VALUE
			} else {
				YIELD_RESULT
			}
		}
		GET_VALUE => {
			state.edges[VALUE] = result;
			if state.data[ADAPTED] != 0 {
				AWAIT_VALUE
			} else {
				FINISHED
			}
		}
		AWAIT_VALUE => {
			if let Some(protocol) = close_protocol(state) {
				iterator_protocol::take_element(heap, protocol, false);
			}
			state.edges[VALUE] = result;
			AWAIT_ADAPTED_RESULT
		}
		AWAIT_RESULT | AWAIT_ADAPTED_RESULT => {
			if coercion::is_primitive(value) {
				state.edges[VALUE] = Id::NONE;
				INVALID
			} else {
				state.edges[VALUE] = result;
				READ_AWAITED_DONE
			}
		}
		READ_AWAITED_DONE => {
			state.data[RESULT_DONE] =
				u8::from(evaluation::truthy(heap, &value));
			READ_AWAITED_VALUE
		}
		READ_AWAITED_VALUE => {
			state.edges[VALUE] = result;
			if state.data[RESULT_DONE] != 0 {
				FINISHED
			} else {
				YIELD_RESULT
			}
		}
		AWAIT_RETURN => {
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
		&& state.data[ASYNC] <= 1
		&& state.data[ADAPTED] <= state.data[ASYNC]
		&& state.data[RESULT_DONE] <= 1
		&& heap.get(state.edges[PROTOCOL]).is_some_and(|protocol| {
			protocol.kind == Kind::IteratorProtocol
				&& (matches!(phase, ACQUIRE | CLOSE | AWAIT_VALUE)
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
			GET_DONE | GET_VALUE | READ_AWAITED_DONE | READ_AWAITED_VALUE => {
				absent(RECEIVED)
					&& operand(VALUE)
					&& !coercion::is_primitive(heap.read(state.edges[VALUE]))
			}
			SUSPENDED | INVALID | ADAPTED_INVALID => {
				absent(RECEIVED) && absent(VALUE)
			}
			CLOSE => {
				matches!(completion, Resume::Throw)
					&& absent(RECEIVED)
					&& absent(VALUE)
			}
			FINISHED | YIELD_RESULT => absent(RECEIVED) && operand(VALUE),
			AWAIT_VALUE | AWAIT_ADAPTED_RESULT => {
				state.data[ADAPTED] == 1 && absent(RECEIVED) && operand(VALUE)
			}
			AWAIT_RESULT | AWAIT_RETURN => {
				state.data[ASYNC] == 1
					&& state.data[ADAPTED] == 0
					&& absent(RECEIVED)
					&& operand(VALUE)
			}
			_ => false,
		}
}
