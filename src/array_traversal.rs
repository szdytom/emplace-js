use core::cmp::Ordering;

use crate::apply_arguments::{Request, to_length};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, array, evaluation, object};

const SOURCE: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;
const ACCUMULATOR: usize = 3;
const CURSOR: usize = 4;
const PHASE: usize = 1;
const VISITED: usize = 8;
const LENGTH: usize = 16;
const REVISION: usize = 24;
const MAX_LENGTH: u64 = 9_007_199_254_740_991;

const READ_LENGTH: u8 = 0;
const CONVERT_LENGTH: u8 = 1;
const PRESENT: u8 = 2;
const ELEMENT: u8 = 3;
const CALLBACK: u8 = 4;
const SHORT_CIRCUIT: u8 = 5;

fn is_reduction(method: u8) -> bool {
	method == Builtin::ArrayReduce as u8
		|| method == Builtin::ArrayReduceRight as u8
}

fn index(state: Record) -> u64 {
	let visited = state.number(VISITED);
	if reverse(state) {
		state.number(LENGTH) - visited - 1
	} else {
		visited
	}
}

fn reverse(state: Record) -> bool {
	state.data[0] == Builtin::ArrayReduceRight as u8
}

fn begin_scan(state: &mut Record, owner: Record) {
	state.edges[CURSOR] = if reverse(*state) {
		array::last_item(owner)
	} else {
		array::first_item(owner)
	};
	state.set_number(REVISION, array::revision(owner));
}

fn advance(state: &mut Record) {
	state.set_number(VISITED, state.number(VISITED) + 1);
	state.data[PHASE] = PRESENT;
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Builtin,
	mut source: Record,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let wrapper = object::wrapper_slots(heap, source);
	heap.require(2 + wrapper)?;
	if wrapper != 0 {
		source = object::wrap(heap, Some(source))?;
	}
	let mut state = Record::new(Kind::ArrayTraversal);
	state.data[0] = method as u8;
	if source.data[0] == intrinsic::ARRAY {
		state.data[PHASE] = PRESENT;
		let owner = heap.read(source.edges[1]);
		state.set_number(LENGTH, u64::from(owner.word(0)));
		begin_scan(&mut state, owner);
	}
	source.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut source);
	state.edges[SOURCE] = heap.allocate(source)?;
	state.edges[ARGUMENTS] = arguments;
	if is_reduction(state.data[0]) {
		state.edges[ACCUMULATOR] = heap
			.get(arguments)
			.map_or(Id::NONE, |callback| callback.edges[0]);
	}
	heap.allocate(state)
}

pub(crate) enum Step {
	Pending,
	Request(Request),
	Call,
	Done(Record),
	TypeError,
}

fn scalar(value: Value) -> Record {
	let mut operand = Record::new(Kind::Operand);
	value.encode(&mut operand);
	operand
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let source = heap.read(state.edges[SOURCE]);
	Ok(match state.data[PHASE] {
		READ_LENGTH => Step::Request(Request::Length(source)),
		CONVERT_LENGTH => {
			Step::Request(Request::Number(heap.read(state.edges[VALUE])))
		}
		PRESENT => {
			if !heap
				.get(state.edges[ARGUMENTS])
				.is_some_and(intrinsic::callable)
			{
				Step::TypeError
			} else if state.number(VISITED) < state.number(LENGTH) {
				if source.data[0] == intrinsic::ARRAY {
					present_array(heap, id, &mut state, source)?
				} else {
					Step::Request(Request::Present {
						receiver: source,
						index: index(state),
					})
				}
			} else if is_reduction(state.data[0]) {
				heap.get(state.edges[ACCUMULATOR])
					.map_or(Step::TypeError, Step::Done)
			} else if state.data[0] == Builtin::ArrayForEach as u8 {
				Step::Done(scalar(Value::Undefined))
			} else {
				Step::Done(scalar(Value::Boolean(
					state.data[0] == Builtin::ArrayEvery as u8,
				)))
			}
		}
		ELEMENT => Step::Request(Request::Element {
			receiver: source,
			index: index(state),
		}),
		CALLBACK => Step::Call,
		SHORT_CIRCUIT => Step::Done(scalar(Value::Boolean(
			state.data[0] == Builtin::ArraySome as u8,
		))),
		_ => unreachable!(),
	})
}

fn present_array(
	heap: &mut Heap<'_>,
	id: Id,
	state: &mut Record,
	source: Record,
) -> Result<Step, MemoryError> {
	let owner = heap.read(source.edges[1]);
	if state.number(REVISION) != array::revision(owner) {
		begin_scan(state, owner);
	}
	let index = index(*state);
	if let Some(item) = heap.get(state.edges[CURSOR]) {
		let (next, own_index, value) = array::indexed_item(item);
		let mut order = u64::from(own_index).cmp(&index);
		let next = if reverse(*state) {
			order = order.reverse();
			array::previous_item(item)
		} else {
			next
		};
		if order != Ordering::Greater {
			if order == Ordering::Equal {
				if object::accessor(item).is_some() {
					state.data[PHASE] = ELEMENT;
				} else {
					let value = heap.allocate(value)?;
					receive_element(state, value);
				}
			}
			state.edges[CURSOR] = next;
			heap.write(id, *state);
			return Ok(Step::Pending);
		}
	}
	heap.write(id, *state);
	Ok(Step::Request(Request::Present {
		receiver: source,
		index,
	}))
}

fn receive_element(state: &mut Record, slot: Id) {
	if is_reduction(state.data[0]) && state.edges[ACCUMULATOR] == Id::NONE {
		state.edges[ACCUMULATOR] = slot;
		advance(state);
	} else {
		state.edges[VALUE] = slot;
		state.data[PHASE] = CALLBACK;
	}
}

pub(crate) struct Callback {
	pub(crate) function: Record,
	pub(crate) receiver: Record,
	arguments: [Record; 4],
	start: usize,
}

impl Callback {
	pub(crate) fn arguments(&self) -> &[Record] {
		&self.arguments[self.start..]
	}
}

pub(crate) fn callback(heap: &Heap<'_>, id: Id) -> Callback {
	let state = heap.read(id);
	let reducing = is_reduction(state.data[0]);
	let undefined = Record::new(Kind::Operand);
	let mut function = heap.read(state.edges[ARGUMENTS]);
	let receiver = if reducing {
		undefined
	} else {
		heap.get(function.edges[0]).unwrap_or(undefined)
	};
	intrinsic::detach_receiver(&mut function);
	Callback {
		function,
		receiver,
		arguments: [
			heap.get(state.edges[ACCUMULATOR]).unwrap_or(undefined),
			heap.read(state.edges[VALUE]),
			scalar(Value::Number(index(state) as f64)),
			heap.read(state.edges[SOURCE]),
		],
		start: usize::from(!reducing),
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let stack = value.edges[0];
	let phase = state.data[PHASE];
	let reducing = is_reduction(state.data[0]);
	if matches!(phase, READ_LENGTH | ELEMENT) || phase == CALLBACK && reducing {
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut value);
		heap.write(slot, value);
	}
	match phase {
		READ_LENGTH => {
			state.edges[VALUE] = slot;
			state.data[PHASE] = CONVERT_LENGTH;
		}
		CONVERT_LENGTH => {
			state.set_number(
				LENGTH,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
			state.edges[VALUE] = Id::NONE;
			state.data[PHASE] = PRESENT;
		}
		PRESENT => {
			if evaluation::truthy(heap, &value) {
				state.data[PHASE] = ELEMENT;
			} else {
				advance(&mut state);
			}
		}
		ELEMENT => receive_element(&mut state, slot),
		CALLBACK if reducing => {
			state.edges[VALUE] = Id::NONE;
			state.edges[ACCUMULATOR] = slot;
			advance(&mut state);
		}
		CALLBACK => {
			let truthy = evaluation::truthy(heap, &value);
			state.edges[VALUE] = Id::NONE;
			if state.data[0] == Builtin::ArrayEvery as u8 && !truthy
				|| state.data[0] == Builtin::ArraySome as u8 && truthy
			{
				state.data[PHASE] = SHORT_CIRCUIT;
			} else {
				advance(&mut state);
			}
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	stack
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let operand = |id| heap.get(id).filter(|r| r.kind == Kind::Operand);
	let phase = state.data[PHASE];
	let visited = state.number(VISITED);
	let length = state.number(LENGTH);
	let reducing = is_reduction(state.data[0]);
	let accumulator = state.edges[ACCUMULATOR];
	Builtin::decode(state.data[0]).is_some_and(Builtin::array_traversal)
		&& phase <= SHORT_CIRCUIT
		&& visited <= length
		&& length <= MAX_LENGTH
		&& match phase {
			READ_LENGTH | CONVERT_LENGTH => length == 0,
			ELEMENT | CALLBACK | SHORT_CIRCUIT => {
				visited < length
					&& operand(state.edges[ARGUMENTS])
						.is_some_and(intrinsic::callable)
			}
			_ => true,
		}
		&& (phase != SHORT_CIRCUIT
			|| !reducing && state.data[0] != Builtin::ArrayForEach as u8)
		&& operand(state.edges[SOURCE])
			.is_some_and(|source| !crate::coercion::is_primitive(source))
		&& (state.edges[ARGUMENTS] == Id::NONE
			|| operand(state.edges[ARGUMENTS]).is_some())
		&& if matches!(phase, CONVERT_LENGTH | CALLBACK) {
			operand(state.edges[VALUE]).is_some()
		} else {
			state.edges[VALUE] == Id::NONE
		}
		&& if reducing && (phase == CALLBACK || accumulator != Id::NONE) {
			operand(accumulator).is_some()
		} else {
			accumulator == Id::NONE
		}
		&& if operand(state.edges[SOURCE])
			.is_some_and(|source| source.data[0] == intrinsic::ARRAY)
		{
			state.edges[CURSOR] == Id::NONE
				|| heap
					.get(state.edges[CURSOR])
					.is_some_and(|item| item.kind == Kind::ArrayItem)
		} else {
			state.edges[CURSOR] == Id::NONE && state.number(REVISION) == 0
		}
		&& state.edges[5..].iter().all(|&edge| edge == Id::NONE)
}
