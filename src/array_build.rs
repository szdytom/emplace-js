use crate::apply_arguments::{Request, to_length};
use crate::array_output::{self, MAX_LENGTH, NEXT, RECEIVER, VALUE, Write};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, coercion, intrinsic, iterator_protocol, object,
	symbol,
};

const CONSTRUCTOR: usize = 0;
const ARGUMENTS: usize = 1;
const INPUT: usize = 2;
const OUTPUT: usize = 3;
const VARIADIC: usize = 0;
const PHASE: usize = 1;
const ITERABLE: usize = 2;
const WRITTEN: usize = 3;
const LENGTH: usize = 8;

const GET_METHOD: u8 = 0;
const TO_OBJECT: u8 = 1;
const GET_LENGTH: u8 = 2;
const CONVERT_LENGTH: u8 = 3;
const COUNT_ARGUMENTS: u8 = 4;
const CONSTRUCT: u8 = 5;
const START_ITERATOR: u8 = 6;
const READ: u8 = 7;
const MAP: u8 = 8;
const WRITE: u8 = 9;
const SET_LENGTH: u8 = 10;
const DONE: u8 = 11;
const INVALID: u8 = 12;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Construct {
		function: Id,
		length: Option<u64>,
	},
	Iterate(Id),
	Map {
		function: Id,
		receiver: Id,
		value: Id,
		index: u64,
	},
	ConvertNumber {
		cursor: Id,
		value: Record,
	},
	DefineProxy(Id),
	Written(Option<Id>),
	IndexLimit(Id),
	Done(Record),
	TypeError,
	RangeError,
}

pub(crate) fn valid_mapper(heap: &Heap<'_>, arguments: Id) -> bool {
	mapper(heap, arguments)
		.is_none_or(|mapper| intrinsic::callable(heap.read(mapper)))
}

fn mapper(heap: &Heap<'_>, arguments: Id) -> Option<Id> {
	let next = heap.get(arguments)?.edges[0];
	heap.get(next)
		.filter(|value| {
			value.data[0] != intrinsic::PRIMITIVE
				|| Value::decode(value) != Some(Value::Undefined)
		})
		.map(|_| next)
}

fn own_array(heap: &Heap<'_>, state: Record) -> bool {
	heap.get(state.edges[CONSTRUCTOR])
		.is_none_or(|constructor| {
			!intrinsic::constructable(heap, constructor)
				|| intrinsic::Builtin::from_operand(constructor)
					== Some(intrinsic::Builtin::Array)
		})
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	constructor: Id,
	arguments: Id,
	variadic: bool,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::ArrayBuild);
	state.edges[CONSTRUCTOR] = constructor;
	state.edges[ARGUMENTS] = arguments;
	state.edges[OUTPUT] = heap.allocate(Record::new(Kind::ArrayOutput))?;
	if variadic {
		state.data[VARIADIC] = 1;
		state.data[PHASE] = COUNT_ARGUMENTS;
		state.edges[INPUT] = arguments;
	}
	heap.allocate(state)
}

fn set_value(heap: &mut Heap<'_>, output: Id, value: Id) {
	let mut record = heap.read(output);
	record.edges[VALUE] = value;
	heap.write(output, record);
}

fn store_value(heap: &mut Heap<'_>, id: Id, mut state: Record, value: Id) {
	set_value(heap, state.edges[OUTPUT], value);
	state.data[PHASE] = if state.data[VARIADIC] == 0
		&& mapper(heap, state.edges[ARGUMENTS]).is_some()
	{
		MAP
	} else {
		WRITE
	};
	heap.write(id, state);
}

fn after_construction(state: Record) -> u8 {
	if state.data[ITERABLE] != 0 {
		START_ITERATOR
	} else {
		READ
	}
}

fn output_ready(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	slot: Id,
	ordinary: bool,
) {
	array_output::initialize(heap, state.edges[OUTPUT], slot, ordinary);
	state.data[PHASE] = after_construction(state);
	heap.write(id, state);
}

fn construct(
	heap: &mut Heap<'_>,
	id: Id,
	state: Record,
) -> Result<Step, MemoryError> {
	let length = (state.data[ITERABLE] == 0).then_some(state.number(LENGTH));
	if !own_array(heap, state) {
		return Ok(Step::Construct {
			function: state.edges[CONSTRUCTOR],
			length,
		});
	}
	let Ok(length) = u32::try_from(length.unwrap_or(0)) else {
		return Ok(Step::RangeError);
	};
	heap.require(2)?;
	let array = array::allocate(heap, length)?;
	let result = heap.allocate(object::from_id(heap, array).unwrap())?;
	output_ready(heap, id, state, result, true);
	Ok(Step::Pending)
}

pub(crate) fn yielded(heap: &mut Heap<'_>, id: Id) {
	let state = heap.read(id);
	let element =
		iterator_protocol::take_element(heap, state.edges[INPUT], true);
	store_value(heap, id, state, element);
}

pub(crate) fn exhausted(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[PHASE] = SET_LENGTH;
	heap.write(id, state);
}

fn read(heap: &mut Heap<'_>, id: Id, mut state: Record, index: u64) -> Step {
	if state.data[ITERABLE] != 0 {
		let protocol = state.edges[INPUT];
		return if index == MAX_LENGTH {
			Step::IndexLimit(protocol)
		} else {
			Step::Iterate(protocol)
		};
	}
	if index == state.number(LENGTH) {
		exhausted(heap, id);
		return Step::Pending;
	}
	let input = state.edges[INPUT];
	if state.data[VARIADIC] != 0 {
		state.edges[INPUT] = heap.read(input).edges[0];
		store_value(heap, id, state, input);
		Step::Pending
	} else {
		Step::Request(Request::Element {
			receiver: heap.read(input),
			index,
		})
	}
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let arguments = state.edges[ARGUMENTS];
	let input = state.edges[INPUT];
	let output_id = state.edges[OUTPUT];
	let mut output = heap.read(output_id);
	let index = output.number(NEXT);
	let phase = state.data[PHASE];
	Ok(match phase {
		READ if state.data[WRITTEN] != 0 => {
			state.data[WRITTEN] = 0;
			heap.write(id, state);
			Step::Written(Some(input))
		}
		GET_METHOD => Step::Request(Request::Symbol {
			receiver: heap.read(arguments),
			index: symbol::ITERATOR,
		}),
		TO_OBJECT => {
			let mut value = heap.read(arguments);
			let slots = object::wrapper_slots(heap, value);
			heap.require(1 + slots)?;
			if slots != 0 {
				value = object::wrap(heap, Some(value))?;
			}
			state.edges[INPUT] = save_operand(heap, value)?;
			state.data[PHASE] = GET_LENGTH;
			heap.write(id, state);
			Step::Pending
		}
		GET_LENGTH => Step::Request(Request::Length(heap.read(input))),
		CONVERT_LENGTH => {
			Step::Request(Request::Number(heap.read(output.edges[VALUE])))
		}
		COUNT_ARGUMENTS => {
			if let Some(argument) = heap.get(input) {
				state.edges[INPUT] = argument.edges[0];
				state.set_number(LENGTH, state.number(LENGTH) + 1);
			} else {
				state.edges[INPUT] = arguments;
				state.data[PHASE] = CONSTRUCT;
			}
			heap.write(id, state);
			Step::Pending
		}
		CONSTRUCT => return construct(heap, id, state),
		START_ITERATOR => {
			state.edges[INPUT] =
				iterator_protocol::start_with_method(heap, arguments, input)?;
			state.data[PHASE] = READ;
			heap.write(id, state);
			Step::Pending
		}
		READ => read(heap, id, state, index),
		MAP => {
			let function = mapper(heap, arguments).unwrap();
			Step::Map {
				function,
				receiver: heap.read(function).edges[0],
				value: output.edges[VALUE],
				index,
			}
		}
		WRITE => {
			let written = array_output::write(heap, &mut output, index)?;
			let action = match written {
				Write::Pending => Step::Pending,
				Write::ConvertNumber { cursor, value } => {
					Step::ConvertNumber { cursor, value }
				}
				Write::Proxy(definition) => Step::DefineProxy(definition),
				Write::TypeError => Step::TypeError,
				Write::Done => {
					output.set_number(NEXT, index + 1);
					state.data[PHASE] = READ;
					heap.write(id, state);
					Step::Written((state.data[ITERABLE] != 0).then_some(input))
				}
			};
			heap.write(output_id, output);
			action
		}
		SET_LENGTH if !own_array(heap, state) => {
			Step::Request(Request::SetLength {
				receiver: heap.read(output.edges[RECEIVER]),
				length: index,
			})
		}
		SET_LENGTH | DONE => Step::Done(heap.read(output.edges[RECEIVER])),
		INVALID => Step::TypeError,
		_ => unreachable!(),
	})
}

fn save_operand(
	heap: &mut Heap<'_>,
	mut value: Record,
) -> Result<Id, MemoryError> {
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.allocate(value)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let output = state.edges[OUTPUT];
	if state.data[PHASE] == WRITE
		&& let Some(rest) = array_output::take_proxy_result(heap, output, slot)
	{
		let mut record = heap.read(output);
		let index = record.number(NEXT);
		record.set_number(NEXT, index + 1);
		heap.write(output, record);
		state.data[PHASE] = READ;
		state.data[WRITTEN] = u8::from(state.data[ITERABLE] != 0);
		heap.write(id, state);
		return rest;
	}
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	state.data[PHASE] = match state.data[PHASE] {
		GET_METHOD if object::is_nullish(value) => TO_OBJECT,
		GET_METHOD if intrinsic::callable(value) => {
			state.data[ITERABLE] = 1;
			state.edges[INPUT] = slot;
			CONSTRUCT
		}
		GET_METHOD => INVALID,
		GET_LENGTH => {
			set_value(heap, output, slot);
			CONVERT_LENGTH
		}
		CONVERT_LENGTH => {
			state.set_number(
				LENGTH,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
			set_value(heap, output, Id::NONE);
			CONSTRUCT
		}
		CONSTRUCT if !coercion::is_primitive(value) => {
			output_ready(heap, id, state, slot, false);
			return rest;
		}
		CONSTRUCT => INVALID,
		READ => {
			store_value(heap, id, state, slot);
			return rest;
		}
		MAP => {
			set_value(heap, output, slot);
			WRITE
		}
		SET_LENGTH => DONE,
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let operand = |id| is(id, Kind::Operand);
	let optional_operand = |id| id == Id::NONE || operand(id);
	let arguments = state.edges[ARGUMENTS];
	let input = state.edges[INPUT];
	let variadic = state.data[VARIADIC] != 0;
	let iterable = state.data[ITERABLE] != 0;
	let phase = state.data[PHASE];
	let length = state.number(LENGTH);
	let Some(output) = heap
		.get(state.edges[OUTPUT])
		.filter(|entry| entry.kind == Kind::ArrayOutput)
	else {
		return false;
	};
	state.data[VARIADIC] <= 1
		&& state.data[ITERABLE] <= 1
		&& state.data[WRITTEN] <= 1
		&& (state.data[WRITTEN] == 0
			|| state.data[ITERABLE] != 0 && phase == READ)
		&& state.edges[4] == Id::NONE
		&& length <= MAX_LENGTH
		&& (iterable || output.number(NEXT) <= length)
		&& optional_operand(state.edges[CONSTRUCTOR])
		&& if variadic {
			optional_operand(arguments) && !iterable
		} else {
			operand(arguments) && valid_mapper(heap, arguments)
		}
		&& (output.edges[RECEIVER] != Id::NONE)
			== (START_ITERATOR..=DONE).contains(&phase)
		&& (output.edges[VALUE] != Id::NONE)
			== matches!(phase, CONVERT_LENGTH | MAP | WRITE)
		&& match phase {
			GET_METHOD | TO_OBJECT | INVALID => {
				!variadic && !iterable && input == Id::NONE
			}
			GET_LENGTH | CONVERT_LENGTH => {
				!variadic && !iterable && operand(input)
			}
			COUNT_ARGUMENTS => variadic && optional_operand(input),
			CONSTRUCT | START_ITERATOR if iterable => {
				heap.get(input).is_some_and(|method| {
					method.kind == Kind::Operand && intrinsic::callable(method)
				})
			}
			MAP if variadic => false,
			READ..=DONE if iterable => is(input, Kind::IteratorProtocol),
			CONSTRUCT | READ..=DONE if variadic => optional_operand(input),
			CONSTRUCT | READ..=DONE => operand(input),
			_ => false,
		}
}
