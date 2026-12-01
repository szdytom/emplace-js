use crate::apply_arguments::{Request, to_length};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, array, evaluation, object};

const SOURCE: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;
const PHASE: usize = 1;
const INDEX: usize = 8;
const LENGTH: usize = 16;
const MAX_LENGTH: u64 = 9_007_199_254_740_991;

const READ_LENGTH: u8 = 0;
const CONVERT_LENGTH: u8 = 1;
const PRESENT: u8 = 2;
const ELEMENT: u8 = 3;
const CALLBACK: u8 = 4;
const SHORT_CIRCUIT: u8 = 5;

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
		state.set_number(
			LENGTH,
			u64::from(array::length(heap, source.edges[1])),
		);
	}
	source.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut source);
	state.edges[SOURCE] = heap.allocate(source)?;
	state.edges[ARGUMENTS] = arguments;
	heap.allocate(state)
}

pub(crate) enum Step {
	Request(Request),
	Call,
	Done(Value),
	InvalidCallback,
}

pub(crate) fn step(heap: &Heap<'_>, id: Id) -> Step {
	let state = heap.read(id);
	let source = heap.read(state.edges[SOURCE]);
	let index = state.number(INDEX);
	match state.data[PHASE] {
		READ_LENGTH => Step::Request(Request::Length(source)),
		CONVERT_LENGTH => {
			Step::Request(Request::Number(heap.read(state.edges[VALUE])))
		}
		PRESENT => {
			if !heap
				.get(state.edges[ARGUMENTS])
				.is_some_and(intrinsic::callable)
			{
				Step::InvalidCallback
			} else if index < state.number(LENGTH) {
				Step::Request(Request::Present {
					receiver: source,
					index,
				})
			} else if state.data[0] == Builtin::ArrayForEach as u8 {
				Step::Done(Value::Undefined)
			} else {
				Step::Done(Value::Boolean(
					state.data[0] == Builtin::ArrayEvery as u8,
				))
			}
		}
		ELEMENT => Step::Request(Request::Element {
			receiver: source,
			index,
		}),
		CALLBACK => Step::Call,
		SHORT_CIRCUIT => Step::Done(Value::Boolean(
			state.data[0] == Builtin::ArraySome as u8,
		)),
		_ => unreachable!(),
	}
}

pub(crate) fn callback(
	heap: &Heap<'_>,
	id: Id,
) -> (Record, Record, [Record; 3]) {
	let state = heap.read(id);
	let mut index = Record::new(Kind::Operand);
	Value::Number(state.number(INDEX) as f64).encode(&mut index);
	let mut function = heap.read(state.edges[ARGUMENTS]);
	let receiver = heap
		.get(function.edges[0])
		.unwrap_or_else(|| Record::new(Kind::Operand));
	intrinsic::detach_receiver(&mut function);
	(
		function,
		receiver,
		[
			heap.read(state.edges[VALUE]),
			index,
			heap.read(state.edges[SOURCE]),
		],
	)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let stack = value.edges[0];
	match state.data[PHASE] {
		READ_LENGTH | ELEMENT => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			state.edges[VALUE] = slot;
			state.data[PHASE] = if state.data[PHASE] == READ_LENGTH {
				CONVERT_LENGTH
			} else {
				CALLBACK
			};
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
				state.set_number(INDEX, state.number(INDEX) + 1);
			}
		}
		CALLBACK => {
			let truthy = evaluation::truthy(heap, &value);
			state.edges[VALUE] = Id::NONE;
			state.data[PHASE] = if state.data[0] == Builtin::ArrayEvery as u8
				&& !truthy
				|| state.data[0] == Builtin::ArraySome as u8 && truthy
			{
				SHORT_CIRCUIT
			} else {
				state.set_number(INDEX, state.number(INDEX) + 1);
				PRESENT
			};
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	stack
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let operand = |id| heap.get(id).filter(|r| r.kind == Kind::Operand);
	let phase = state.data[PHASE];
	let index = state.number(INDEX);
	let length = state.number(LENGTH);
	Builtin::decode(state.data[0]).is_some_and(Builtin::array_traversal)
		&& phase <= SHORT_CIRCUIT
		&& index <= length
		&& length <= MAX_LENGTH
		&& match phase {
			READ_LENGTH | CONVERT_LENGTH => length == 0,
			ELEMENT | CALLBACK | SHORT_CIRCUIT => {
				index < length
					&& operand(state.edges[ARGUMENTS])
						.is_some_and(intrinsic::callable)
			}
			_ => true,
		}
		&& (phase != SHORT_CIRCUIT
			|| state.data[0] != Builtin::ArrayForEach as u8)
		&& operand(state.edges[SOURCE])
			.is_some_and(|source| !crate::coercion::is_primitive(source))
		&& (state.edges[ARGUMENTS] == Id::NONE
			|| operand(state.edges[ARGUMENTS]).is_some())
		&& if matches!(phase, CONVERT_LENGTH | CALLBACK) {
			operand(state.edges[VALUE]).is_some()
		} else {
			state.edges[VALUE] == Id::NONE
		}
		&& state.edges[3..].iter().all(|&edge| edge == Id::NONE)
}
