use crate::apply_arguments::{Request, to_length};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, intrinsic, object};

const RECEIVER: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;
const METHOD: usize = 0;
const PHASE: usize = 1;
const REVERSE: usize = 2;
const LENGTH_OR_COUNT: usize = 8;
const TARGET: usize = 16;
const SOURCE: usize = 24;

const GET_LENGTH: u8 = 0;
const CONVERT_LENGTH: u8 = 1;
const CONVERT_TARGET: u8 = 2;
const CONVERT_START: u8 = 3;
const CONVERT_END: u8 = 4;
const PRESENT: u8 = 5;
const GET: u8 = 6;
const SET: u8 = 7;
const DELETE: u8 = 8;
const DONE: u8 = 9;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Method {
	Fill,
	CopyWithin,
}

pub(crate) enum Step {
	Pending,
	Request(Request),
	Done(Record),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Method,
	mut receiver: Record,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let slots = object::wrapper_slots(heap, receiver);
	heap.require(2 + slots)?;
	if slots != 0 {
		receiver = object::wrap(heap, Some(receiver))?;
	}
	receiver.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut receiver);
	let mut state = Record::new(Kind::ArrayMutation);
	state.data[METHOD] = method as u8;
	state.edges[RECEIVER] = heap.allocate(receiver)?;
	state.edges[ARGUMENTS] = arguments;
	heap.allocate(state)
}

fn argument(heap: &Heap<'_>, state: Record, index: usize) -> Record {
	let mut head = state.edges[ARGUMENTS];
	for _ in 0..index {
		head = heap.get(head).map_or(Id::NONE, |value| value.edges[0]);
	}
	heap.get(head).unwrap_or_else(|| Record::new(Kind::Operand))
}

fn filling(state: Record) -> bool {
	state.data[METHOD] == Method::Fill as u8
}

fn finish_bounds(heap: &mut Heap<'_>, id: Id, mut state: Record, end: u64) {
	let to = state.number(TARGET);
	let from = state.number(SOURCE);
	let length = state.number(LENGTH_OR_COUNT);
	let count = if filling(state) {
		end.saturating_sub(to)
	} else {
		end.saturating_sub(from).min(length - to)
	};
	let reverse = !filling(state) && from < to && to < from + count;
	set_range(&mut state, from, to, count, reverse);
	heap.write(id, state);
}

fn set_range(
	state: &mut Record,
	from: u64,
	to: u64,
	count: u64,
	reverse: bool,
) {
	state.data[REVERSE] = u8::from(reverse);
	let end = if reverse { count.saturating_sub(1) } else { 0 };
	state.set_number(SOURCE, from + end);
	state.set_number(TARGET, to + end);
	state.set_number(LENGTH_OR_COUNT, count);
	state.data[PHASE] = if count == 0 {
		DONE
	} else if filling(*state) {
		SET
	} else {
		PRESENT
	};
}

pub(crate) fn prepare_copy(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	let [from, to, count, reverse] = [0, 1, 2, 3]
		.map(|index| Value::decode(&argument(heap, state, index)).unwrap());
	set_range(
		&mut state,
		from.numeric() as u64,
		to.numeric() as u64,
		count.numeric() as u64,
		reverse == Value::Boolean(true),
	);
	heap.write(id, state);
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Step {
	let state = heap.read(id);
	let receiver = heap.read(state.edges[RECEIVER]);
	let request = match state.data[PHASE] {
		GET_LENGTH => Request::Length(receiver),
		CONVERT_LENGTH => Request::Number(heap.read(state.edges[VALUE])),
		CONVERT_TARGET => Request::Number(argument(heap, state, 0)),
		CONVERT_START => Request::Number(argument(heap, state, 1)),
		CONVERT_END => {
			let end = argument(heap, state, 2);
			if end.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&end) == Some(Value::Undefined)
			{
				finish_bounds(heap, id, state, state.number(LENGTH_OR_COUNT));
				return Step::Pending;
			}
			Request::Number(end)
		}
		PRESENT => Request::Present {
			receiver,
			index: state.number(SOURCE),
		},
		GET => Request::Element {
			receiver,
			index: state.number(SOURCE),
		},
		SET => Request::SetElement {
			receiver,
			index: state.number(TARGET),
			value: if filling(state) {
				argument(heap, state, 0)
			} else {
				heap.read(state.edges[VALUE])
			},
		},
		DELETE => Request::DeleteElement {
			receiver,
			index: state.number(TARGET),
		},
		DONE => return Step::Done(receiver),
		_ => unreachable!(),
	};
	Step::Request(request)
}

fn after_write(state: &mut Record) -> u8 {
	let count = state.number(LENGTH_OR_COUNT) - 1;
	state.set_number(LENGTH_OR_COUNT, count);
	state.edges[VALUE] = Id::NONE;
	if count == 0 {
		return DONE;
	}
	if state.data[REVERSE] != 0 {
		state.set_number(TARGET, state.number(TARGET) - 1);
		state.set_number(SOURCE, state.number(SOURCE) - 1);
	} else {
		state.set_number(TARGET, state.number(TARGET) + 1);
		if !filling(*state) {
			state.set_number(SOURCE, state.number(SOURCE) + 1);
		}
	}
	if filling(*state) { SET } else { PRESENT }
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	let phase = state.data[PHASE];
	let numeric = || Value::decode(&value).unwrap().numeric();
	let relative = || {
		coercion::relative_index_wide(numeric(), state.number(LENGTH_OR_COUNT))
	};
	state.data[PHASE] = match phase {
		GET_LENGTH | GET => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			state.edges[VALUE] = slot;
			if phase == GET_LENGTH {
				CONVERT_LENGTH
			} else {
				SET
			}
		}
		CONVERT_LENGTH => {
			state.edges[VALUE] = Id::NONE;
			state.set_number(LENGTH_OR_COUNT, to_length(numeric()));
			if filling(state) {
				CONVERT_START
			} else {
				CONVERT_TARGET
			}
		}
		CONVERT_TARGET => {
			state.set_number(TARGET, relative());
			CONVERT_START
		}
		CONVERT_START => {
			state.set_number(
				if filling(state) { TARGET } else { SOURCE },
				relative(),
			);
			CONVERT_END
		}
		CONVERT_END => {
			let end = relative();
			finish_bounds(heap, id, state, end);
			return rest;
		}
		PRESENT => {
			if Value::decode(&value) == Some(Value::Boolean(true)) {
				GET
			} else {
				DELETE
			}
		}
		SET | DELETE => after_write(&mut state),
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let phase = state.data[PHASE];
	let active = (PRESENT..=DELETE).contains(&phase);
	let count = state.number(LENGTH_OR_COUNT);
	let target = state.number(TARGET);
	let source = state.number(SOURCE);
	let max = crate::array_output::MAX_LENGTH;
	state.data[METHOD] <= Method::CopyWithin as u8
		&& phase <= DONE
		&& state.data[REVERSE] <= 1
		&& (state.data[REVERSE] == 0 || !filling(state) && phase >= PRESENT)
		&& (!filling(state)
			|| !matches!(phase, CONVERT_TARGET | PRESENT | GET | DELETE))
		&& heap.get(state.edges[RECEIVER]).is_some_and(|receiver| {
			receiver.kind == Kind::Operand && !coercion::is_primitive(receiver)
		})
		&& (state.edges[ARGUMENTS] == Id::NONE
			|| is(state.edges[ARGUMENTS], Kind::Operand))
		&& state.edges[3..].iter().all(|&edge| edge == Id::NONE)
		&& if phase == CONVERT_LENGTH || phase == SET && !filling(state) {
			is(state.edges[VALUE], Kind::Operand)
		} else {
			state.edges[VALUE] == Id::NONE
		}
		&& count <= max
		&& target <= max
		&& source <= max
		&& if active {
			count > 0
				&& (state.data[REVERSE] == 0
					|| target >= count - 1 && source >= count - 1)
		} else {
			phase == DONE || target <= count && source <= count
		}
}
