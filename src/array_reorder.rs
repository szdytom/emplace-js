use crate::apply_arguments::{Request, to_length};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, array, coercion, object};

const RECEIVER: usize = 0;
const ARGUMENTS_OR_OUTPUT: usize = 1;
const LOWER: usize = 2;
const UPPER: usize = 3;
const REPLACEMENT: usize = 4;
const METHOD: usize = 0;
const PHASE: usize = 1;
const LENGTH: usize = 8;
const INDEX: usize = 16;
const REPLACEMENT_INDEX: usize = 24;

const GET_LENGTH: u8 = 0;
const CONVERT_LENGTH: u8 = 1;
const HAS_LOWER: u8 = 2;
const GET_LOWER: u8 = 3;
const HAS_UPPER: u8 = 4;
const GET_UPPER: u8 = 5;
const WRITE_LOWER: u8 = 6;
const WRITE_UPPER: u8 = 7;
const CONVERT_INDEX: u8 = 8;
const BUILD_OUTPUT: u8 = 9;
const COPY_ELEMENT: u8 = 10;
const APPEND_ELEMENT: u8 = 11;
const INVALID_INDEX: u8 = 12;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Done(Record),
	Range,
}

pub(crate) fn supports(builtin: Builtin) -> bool {
	matches!(
		builtin,
		Builtin::ArrayReverse | Builtin::ArrayToReversed | Builtin::ArrayWith
	)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Builtin,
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
	let mut state = Record::new(Kind::ArrayReorder);
	state.data[METHOD] = method as u8;
	state.edges[RECEIVER] = heap.allocate(receiver)?;
	if method == Builtin::ArrayWith {
		state.edges[ARGUMENTS_OR_OUTPUT] = arguments;
	}
	heap.allocate(state)
}

fn operand(heap: &Heap<'_>, id: Id) -> Record {
	heap.get(id).unwrap_or_else(|| Record::new(Kind::Operand))
}

fn write_element(
	heap: &Heap<'_>,
	receiver: Record,
	index: u64,
	value: Id,
) -> Request {
	match heap.get(value) {
		Some(value) => Request::SetElement {
			receiver,
			index,
			value,
		},
		None => Request::DeleteElement { receiver, index },
	}
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let receiver = heap.read(state.edges[RECEIVER]);
	let length = state.number(LENGTH);
	let index = state.number(INDEX);
	let output = state.edges[ARGUMENTS_OR_OUTPUT];
	let phase = state.data[PHASE];
	let request = match phase {
		GET_LENGTH => Request::Length(receiver),
		CONVERT_LENGTH => Request::Number(heap.read(state.edges[LOWER])),
		HAS_LOWER if index == length / 2 => return Ok(Step::Done(receiver)),
		HAS_LOWER => Request::Present { receiver, index },
		GET_LOWER => Request::Element { receiver, index },
		HAS_UPPER => Request::Present {
			receiver,
			index: length - index - 1,
		},
		GET_UPPER => Request::Element {
			receiver,
			index: length - index - 1,
		},
		WRITE_LOWER => {
			if state.edges[LOWER] == Id::NONE && state.edges[UPPER] == Id::NONE
			{
				state.data[PHASE] = next_pair(&mut state);
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			write_element(heap, receiver, index, state.edges[UPPER])
		}
		WRITE_UPPER => write_element(
			heap,
			receiver,
			length - index - 1,
			state.edges[LOWER],
		),
		CONVERT_INDEX => Request::Number(operand(heap, output)),
		BUILD_OUTPUT => {
			if length > u64::from(u32::MAX) {
				return Ok(Step::Range);
			}
			state.edges[ARGUMENTS_OR_OUTPUT] = array::allocate(heap, 0)?;
			state.data[PHASE] = COPY_ELEMENT;
			heap.write(id, state);
			return Ok(Step::Pending);
		}
		COPY_ELEMENT if index == length => {
			return Ok(Step::Done(object::from_id(heap, output).unwrap()));
		}
		COPY_ELEMENT
			if state.data[METHOD] == Builtin::ArrayWith as u8
				&& index == state.number(REPLACEMENT_INDEX) =>
		{
			append_element(heap, id, state, state.edges[REPLACEMENT])?;
			return Ok(Step::Pending);
		}
		COPY_ELEMENT => Request::Element {
			receiver,
			index: if state.data[METHOD] == Builtin::ArrayWith as u8 {
				index
			} else {
				length - index - 1
			},
		},
		APPEND_ELEMENT => {
			append_element(heap, id, state, state.edges[LOWER])?;
			return Ok(Step::Pending);
		}
		INVALID_INDEX => return Ok(Step::Range),
		_ => unreachable!(),
	};
	Ok(Step::Request(request))
}

fn next_pair(state: &mut Record) -> u8 {
	state.edges[LOWER] = Id::NONE;
	state.edges[UPPER] = Id::NONE;
	state.set_number(INDEX, state.number(INDEX) + 1);
	HAS_LOWER
}

fn append_element(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	element: Id,
) -> Result<(), MemoryError> {
	array::append(
		heap,
		state.edges[ARGUMENTS_OR_OUTPUT],
		Some(operand(heap, element)),
	)?;
	state.edges[LOWER] = Id::NONE;
	state.set_number(INDEX, state.number(INDEX) + 1);
	state.data[PHASE] = COPY_ELEMENT;
	heap.write(id, state);
	Ok(())
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	let phase = state.data[PHASE];
	let length = state.number(LENGTH);
	let method = Builtin::decode(state.data[METHOD]).unwrap();
	state.data[PHASE] = match phase {
		GET_LENGTH | GET_LOWER | GET_UPPER | COPY_ELEMENT => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			let (edge, next) = match phase {
				GET_LENGTH => (LOWER, CONVERT_LENGTH),
				GET_LOWER => (LOWER, HAS_UPPER),
				GET_UPPER => (UPPER, WRITE_LOWER),
				_ => (LOWER, APPEND_ELEMENT),
			};
			state.edges[edge] = slot;
			next
		}
		CONVERT_LENGTH => {
			state.edges[LOWER] = Id::NONE;
			state.set_number(
				LENGTH,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
			match method {
				Builtin::ArrayReverse => HAS_LOWER,
				Builtin::ArrayWith => CONVERT_INDEX,
				_ => BUILD_OUTPUT,
			}
		}
		HAS_LOWER | HAS_UPPER => {
			let present = Value::decode(&value) == Some(Value::Boolean(true));
			match (phase, present) {
				(HAS_LOWER, true) => GET_LOWER,
				(HAS_LOWER, false) => HAS_UPPER,
				(_, true) => GET_UPPER,
				(_, false) => WRITE_LOWER,
			}
		}
		WRITE_LOWER => WRITE_UPPER,
		WRITE_UPPER => next_pair(&mut state),
		CONVERT_INDEX => {
			let args = operand(heap, state.edges[ARGUMENTS_OR_OUTPUT]);
			state.edges[ARGUMENTS_OR_OUTPUT] = Id::NONE;
			let relative = coercion::integer_or_infinity(
				Value::decode(&value).unwrap().numeric(),
			);
			let index = if relative < 0.0 {
				length as f64 + relative
			} else {
				relative
			};
			if (0.0..length as f64).contains(&index) {
				state.set_number(REPLACEMENT_INDEX, index as u64);
				state.edges[REPLACEMENT] = args.edges[0];
				BUILD_OUTPUT
			} else {
				INVALID_INDEX
			}
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(method) =
		Builtin::decode(state.data[METHOD]).filter(|&method| supports(method))
	else {
		return false;
	};
	let phase = state.data[PHASE];
	let length = state.number(LENGTH);
	let index = state.number(INDEX);
	let [receiver, output, lower, upper, replacement] = state.edges;
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id| id == Id::NONE || is(id, Kind::Operand);
	heap.get(receiver).is_some_and(|receiver| {
		receiver.kind == Kind::Operand && !coercion::is_primitive(receiver)
	}) && length <= crate::array_output::MAX_LENGTH
		&& match phase {
			GET_LENGTH | CONVERT_LENGTH => {
				index == 0
					&& length == 0
					&& (method == Builtin::ArrayWith && optional(output)
						|| output == Id::NONE)
					&& if phase == GET_LENGTH {
						lower == Id::NONE
					} else {
						is(lower, Kind::Operand)
					}
			}
			HAS_LOWER..=WRITE_UPPER => {
				method == Builtin::ArrayReverse
					&& output == Id::NONE
					&& (phase == HAS_LOWER && index <= length / 2
						|| index < length / 2)
					&& (phase >= HAS_UPPER && optional(lower)
						|| lower == Id::NONE)
			}
			CONVERT_INDEX => {
				method == Builtin::ArrayWith
					&& optional(output)
					&& lower == Id::NONE
			}
			BUILD_OUTPUT | INVALID_INDEX => {
				method != Builtin::ArrayReverse
					&& output == Id::NONE
					&& lower == Id::NONE
			}
			COPY_ELEMENT | APPEND_ELEMENT => {
				method != Builtin::ArrayReverse
					&& length <= u64::from(u32::MAX)
					&& index <= length
					&& is(output, Kind::Array)
					&& (phase == COPY_ELEMENT && lower == Id::NONE
						|| phase == APPEND_ELEMENT
							&& index < length
							&& is(lower, Kind::Operand))
			}
			_ => false,
		}
		&& (matches!(phase, WRITE_LOWER | WRITE_UPPER) && optional(upper)
			|| upper == Id::NONE)
		&& (method == Builtin::ArrayWith && optional(replacement)
			|| replacement == Id::NONE)
}
