use crate::apply_arguments::{Request, to_length};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, array, buffer, coercion, object, typed_array};

const RECEIVER: usize = 0;
const ARGUMENTS_OR_OUTPUT: usize = 1;
const LOWER: usize = 2;
const UPPER: usize = 3;
const REPLACEMENT: usize = 4;
const METHOD: usize = 0;
const PHASE: usize = 1;
const SPLICE_APPLIED: usize = 2;
const TYPED: usize = 3;
const LENGTH: usize = 4;
const INDEX: usize = 12;
const CHANGE_INDEX: usize = 20;
const SKIP: usize = 28;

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
const CONVERT_START: u8 = 13;
const CONVERT_SKIP: u8 = 14;
const COUNT_INSERTIONS: u8 = 15;
const COLLECT_REMOVED: u8 = 16;
const MOVE_TAIL: u8 = 17;
const DELETE_TRAILING: u8 = 18;
const INSERT_ITEMS: u8 = 19;
const WRITE_LENGTH: u8 = 20;
const RETURN_VALUE: u8 = 21;
const READ_FIRST: u8 = 22;
const CONVERT_REPLACEMENT: u8 = 23;

pub(crate) enum Step {
	Pending,
	Request(Request),
	CollectRemoved {
		receiver: Record,
		start: u64,
		end: u64,
	},
	MoveTail {
		receiver: Record,
		from: u64,
		to: u64,
		count: u64,
		reverse: bool,
	},
	ConstructOutput {
		function: Record,
		length: u64,
	},
	Done(Record),
	Range,
	Type,
}

pub(crate) fn supports(builtin: Builtin) -> bool {
	matches!(
		builtin,
		Builtin::ArrayReverse
			| Builtin::ArrayToReversed
			| Builtin::ArrayWith
			| Builtin::ArrayToSpliced
			| Builtin::ArraySplice
			| Builtin::ArrayShift
			| Builtin::ArrayUnshift
	)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Builtin,
	mut receiver: Record,
	arguments: Id,
	typed: bool,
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
	state.data[TYPED] = u8::from(typed);
	if typed {
		let length = buffer::element_count(heap, heap.read(receiver.edges[1]));
		state.set_number(LENGTH, u64::from(length));
		state.data[PHASE] = match method {
			Builtin::ArrayReverse => HAS_LOWER,
			Builtin::ArrayWith => CONVERT_INDEX,
			_ => BUILD_OUTPUT,
		};
	}
	state.edges[RECEIVER] = heap.allocate(receiver)?;
	if uses_arguments(method) {
		state.edges[ARGUMENTS_OR_OUTPUT] = arguments;
	}
	heap.allocate(state)
}

fn uses_arguments(method: Builtin) -> bool {
	matches!(method, Builtin::ArrayWith | Builtin::ArrayUnshift)
		|| is_splice(method)
}

fn is_splice(method: Builtin) -> bool {
	matches!(method, Builtin::ArrayToSpliced | Builtin::ArraySplice)
}

fn mutates_length(method: Builtin) -> bool {
	matches!(
		method,
		Builtin::ArraySplice | Builtin::ArrayShift | Builtin::ArrayUnshift
	)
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
	let method = Builtin::decode(state.data[METHOD]).unwrap();
	let typed = state.data[TYPED] != 0;
	let start = state.number(CHANGE_INDEX);
	let skip = state.number(SKIP);
	let request = match phase {
		GET_LENGTH => Request::Length(receiver),
		CONVERT_LENGTH => Request::Number(heap.read(state.edges[LOWER])),
		HAS_LOWER if index == length / 2 => return Ok(Step::Done(receiver)),
		HAS_LOWER if typed => {
			state.data[PHASE] = GET_LOWER;
			heap.write(id, state);
			return Ok(Step::Pending);
		}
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
		CONVERT_INDEX | CONVERT_START => Request::Number(operand(heap, output)),
		CONVERT_REPLACEMENT => {
			let replacement = operand(heap, state.edges[REPLACEMENT]);
			if buffer::element_type(heap.read(receiver.edges[1])).uses_bigint()
			{
				Request::BigInt(replacement)
			} else {
				Request::Number(replacement)
			}
		}
		CONVERT_SKIP => Request::Number(heap.read(heap.read(output).edges[0])),
		COUNT_INSERTIONS => {
			if let Some(item) = heap.get(state.edges[UPPER]) {
				state.edges[UPPER] = item.edges[0];
				state.set_number(INDEX, index + 1);
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			let size = length - skip + index;
			if mutates_length(method) {
				if size > crate::array_output::MAX_LENGTH {
					return Ok(Step::Type);
				}
				state.data[PHASE] = if method == Builtin::ArraySplice {
					COLLECT_REMOVED
				} else {
					MOVE_TAIL
				};
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			state.set_number(INDEX, 0);
			return build_output(heap, id, state, size);
		}
		COLLECT_REMOVED => {
			return Ok(Step::CollectRemoved {
				receiver,
				start,
				end: start + skip,
			});
		}
		READ_FIRST => Request::Element { receiver, index: 0 },
		MOVE_TAIL => {
			let count = length - start - skip;
			if index != skip && count > 0 {
				return Ok(Step::MoveTail {
					receiver,
					from: start + skip,
					to: start + index,
					count,
					reverse: index > skip,
				});
			}
			state.data[PHASE] = prepare_mutation_writes(&mut state);
			heap.write(id, state);
			return Ok(Step::Pending);
		}
		DELETE_TRAILING if length <= skip => {
			state.data[PHASE] = INSERT_ITEMS;
			heap.write(id, state);
			return Ok(Step::Pending);
		}
		DELETE_TRAILING => Request::DeleteElement {
			receiver,
			index: length - 1,
		},
		INSERT_ITEMS => {
			if let Some(value) = heap.get(state.edges[REPLACEMENT]) {
				Request::SetElement {
					receiver,
					index: start,
					value,
				}
			} else {
				state.data[PHASE] = WRITE_LENGTH;
				heap.write(id, state);
				return Ok(Step::Pending);
			}
		}
		WRITE_LENGTH => Request::SetLength {
			receiver,
			length: skip,
		},
		RETURN_VALUE => {
			let value = if method == Builtin::ArrayUnshift {
				let mut value = Record::new(Kind::Operand);
				Value::Number(skip as f64).encode(&mut value);
				value
			} else {
				operand(heap, output)
			};
			return Ok(Step::Done(value));
		}
		BUILD_OUTPUT if typed => {
			let element = buffer::element_type(heap.read(receiver.edges[1]));
			let id = typed_array::constructor(heap, Some(element))?;
			return Ok(Step::ConstructOutput {
				function: object::from_id(heap, id).unwrap(),
				length,
			});
		}
		BUILD_OUTPUT => return build_output(heap, id, state, length),
		COPY_ELEMENT
			if method == Builtin::ArrayToSpliced
				&& state.data[SPLICE_APPLIED] == 0
				&& index == state.number(CHANGE_INDEX) =>
		{
			if let Some(item) = heap.get(state.edges[REPLACEMENT]) {
				array::append(heap, output, Some(item))?;
				state.edges[REPLACEMENT] = item.edges[0];
			} else {
				state.set_number(INDEX, index + state.number(SKIP));
				state.data[SPLICE_APPLIED] = 1;
			}
			heap.write(id, state);
			return Ok(Step::Pending);
		}
		COPY_ELEMENT if index == length => {
			return Ok(Step::Done(object::from_id(heap, output).unwrap()));
		}
		COPY_ELEMENT
			if method == Builtin::ArrayWith
				&& index == state.number(CHANGE_INDEX) =>
		{
			if typed {
				state.edges[LOWER] = state.edges[REPLACEMENT];
				state.data[PHASE] = APPEND_ELEMENT;
				heap.write(id, state);
			} else {
				append_element(heap, id, state, state.edges[REPLACEMENT])?;
			}
			return Ok(Step::Pending);
		}
		COPY_ELEMENT => Request::Element {
			receiver,
			index: if method == Builtin::ArrayToReversed {
				length - index - 1
			} else {
				index
			},
		},
		APPEND_ELEMENT if typed => Request::SetElement {
			receiver: object::from_id(heap, output).unwrap(),
			index,
			value: heap.read(state.edges[LOWER]),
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

fn build_output(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	size: u64,
) -> Result<Step, MemoryError> {
	if size > crate::array_output::MAX_LENGTH {
		return Ok(Step::Type);
	}
	if size > u64::from(u32::MAX) {
		return Ok(Step::Range);
	}
	state.edges[ARGUMENTS_OR_OUTPUT] = array::allocate(heap, 0)?;
	state.data[PHASE] = COPY_ELEMENT;
	heap.write(id, state);
	Ok(Step::Pending)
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

fn splice_bounds(heap: &Heap<'_>, state: &mut Record, skip: u64) -> u8 {
	let first = operand(heap, state.edges[ARGUMENTS_OR_OUTPUT]);
	let second = operand(heap, first.edges[0]);
	state.set_number(SKIP, skip);
	prepare_insertions(state, second.edges[0])
}

fn prepare_insertions(state: &mut Record, items: Id) -> u8 {
	state.edges[ARGUMENTS_OR_OUTPUT] = Id::NONE;
	state.edges[REPLACEMENT] = items;
	state.edges[UPPER] = items;
	COUNT_INSERTIONS
}

fn prepare_mutation_writes(state: &mut Record) -> u8 {
	let final_length =
		state.number(LENGTH) - state.number(SKIP) + state.number(INDEX);
	state.set_number(SKIP, final_length);
	DELETE_TRAILING
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	let phase = state.data[PHASE];
	let length = state.number(LENGTH);
	let method = Builtin::decode(state.data[METHOD]).unwrap();
	let typed = state.data[TYPED] != 0;
	state.data[PHASE] = match phase {
		GET_LENGTH | GET_LOWER | GET_UPPER | COPY_ELEMENT => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			let (edge, next) = match phase {
				GET_LENGTH => (LOWER, CONVERT_LENGTH),
				GET_LOWER if typed => (LOWER, GET_UPPER),
				GET_LOWER => (LOWER, HAS_UPPER),
				GET_UPPER => (UPPER, WRITE_LOWER),
				_ => (LOWER, APPEND_ELEMENT),
			};
			state.edges[edge] = slot;
			next
		}
		CONVERT_LENGTH => {
			state.edges[LOWER] = Id::NONE;
			let len = to_length(Value::decode(&value).unwrap().numeric());
			state.set_number(LENGTH, len);
			match method {
				Builtin::ArrayReverse => HAS_LOWER,
				Builtin::ArrayWith => CONVERT_INDEX,
				Builtin::ArrayToSpliced | Builtin::ArraySplice => CONVERT_START,
				Builtin::ArrayShift if len != 0 => {
					state.set_number(SKIP, 1);
					READ_FIRST
				}
				Builtin::ArrayShift => MOVE_TAIL,
				Builtin::ArrayUnshift => {
					let args = state.edges[ARGUMENTS_OR_OUTPUT];
					prepare_insertions(&mut state, args)
				}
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
			if typed {
				state.set_number(CHANGE_INDEX, index.to_bits());
				state.edges[REPLACEMENT] = args.edges[0];
				CONVERT_REPLACEMENT
			} else if (0.0..length as f64).contains(&index) {
				state.set_number(CHANGE_INDEX, index as u64);
				state.edges[REPLACEMENT] = args.edges[0];
				BUILD_OUTPUT
			} else {
				INVALID_INDEX
			}
		}
		CONVERT_REPLACEMENT => {
			let receiver = heap.read(state.edges[RECEIVER]);
			let live_length =
				buffer::element_count(heap, heap.read(receiver.edges[1]));
			let index = f64::from_bits(state.number(CHANGE_INDEX));
			if (0.0..f64::from(live_length)).contains(&index) {
				state.set_number(CHANGE_INDEX, index as u64);
				state.edges[REPLACEMENT] = slot;
				BUILD_OUTPUT
			} else {
				state.set_number(CHANGE_INDEX, 0);
				state.edges[REPLACEMENT] = Id::NONE;
				INVALID_INDEX
			}
		}
		BUILD_OUTPUT => {
			state.edges[ARGUMENTS_OR_OUTPUT] = value.edges[1];
			COPY_ELEMENT
		}
		APPEND_ELEMENT => {
			state.edges[LOWER] = Id::NONE;
			state.set_number(INDEX, state.number(INDEX) + 1);
			COPY_ELEMENT
		}
		CONVERT_START => {
			let args = state.edges[ARGUMENTS_OR_OUTPUT];
			let start = coercion::relative_index_wide(
				Value::decode(&value).unwrap().numeric(),
				length,
			);
			state.set_number(CHANGE_INDEX, start);
			if args == Id::NONE {
				splice_bounds(heap, &mut state, 0)
			} else if heap.read(args).edges[0] == Id::NONE {
				splice_bounds(heap, &mut state, length - start)
			} else {
				CONVERT_SKIP
			}
		}
		CONVERT_SKIP => {
			let count = coercion::integer_or_infinity(
				Value::decode(&value).unwrap().numeric(),
			);
			let skip = count
				.clamp(0.0, (length - state.number(CHANGE_INDEX)) as f64)
				as u64;
			splice_bounds(heap, &mut state, skip)
		}
		COLLECT_REMOVED | READ_FIRST => {
			state.edges[ARGUMENTS_OR_OUTPUT] = slot;
			MOVE_TAIL
		}
		MOVE_TAIL => prepare_mutation_writes(&mut state),
		DELETE_TRAILING => {
			state.set_number(LENGTH, length - 1);
			DELETE_TRAILING
		}
		INSERT_ITEMS => {
			state.edges[REPLACEMENT] =
				heap.read(state.edges[REPLACEMENT]).edges[0];
			state.set_number(CHANGE_INDEX, state.number(CHANGE_INDEX) + 1);
			INSERT_ITEMS
		}
		WRITE_LENGTH => RETURN_VALUE,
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
	let splicing = is_splice(method);
	let typed = state.data[TYPED] != 0;
	let [receiver, output, lower, upper, replacement] = state.edges;
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id| id == Id::NONE || is(id, Kind::Operand);
	heap.get(receiver).is_some_and(|receiver| {
		receiver.kind == Kind::Operand
			&& !coercion::is_primitive(receiver)
			&& (!typed || receiver.data[0] == intrinsic::TYPED_ARRAY)
	}) && length <= crate::array_output::MAX_LENGTH
		&& state.data[TYPED] <= 1
		&& (!typed
			|| length <= u64::from(u32::MAX)
				&& matches!(
					method,
					Builtin::ArrayReverse
						| Builtin::ArrayWith
						| Builtin::ArrayToReversed
				))
		&& state.data[SPLICE_APPLIED] <= 1
		&& (state.data[SPLICE_APPLIED] == 0
			|| splicing && matches!(phase, COPY_ELEMENT | APPEND_ELEMENT))
		&& (if typed {
			state.number(SKIP) == 0
		} else if mutates_length(method)
			&& matches!(phase, DELETE_TRAILING..=RETURN_VALUE)
		{
			state.number(SKIP) <= crate::array_output::MAX_LENGTH
				&& state.number(CHANGE_INDEX) <= state.number(SKIP)
		} else {
			state.number(CHANGE_INDEX) <= length
				&& state.number(SKIP) <= length - state.number(CHANGE_INDEX)
				&& (splicing
					|| method == Builtin::ArrayShift
					|| state.number(SKIP) == 0)
		})
		&& match phase {
			GET_LENGTH | CONVERT_LENGTH => {
				!typed
					&& index == 0
					&& length == 0
					&& (uses_arguments(method) && optional(output)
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
			CONVERT_REPLACEMENT => {
				typed
					&& method == Builtin::ArrayWith
					&& output == Id::NONE
					&& lower == Id::NONE
					&& index == 0
			}
			CONVERT_START | CONVERT_SKIP => {
				splicing
					&& optional(output)
					&& lower == Id::NONE
					&& index == 0
					&& (phase == CONVERT_START
						|| heap
							.get(output)
							.is_some_and(|arg| is(arg.edges[0], Kind::Operand)))
			}
			COUNT_INSERTIONS => {
				(splicing || method == Builtin::ArrayUnshift)
					&& output == Id::NONE
					&& lower == Id::NONE
					&& index <= u64::from(heap.end())
			}
			COLLECT_REMOVED => {
				method == Builtin::ArraySplice
					&& output == Id::NONE
					&& lower == Id::NONE
					&& index <= u64::from(heap.end())
			}
			READ_FIRST => {
				method == Builtin::ArrayShift
					&& output == Id::NONE
					&& lower == Id::NONE
					&& length != 0
					&& state.number(SKIP) == 1
					&& index == 0
			}
			MOVE_TAIL..=RETURN_VALUE => {
				mutates_length(method)
					&& lower == Id::NONE
					&& match method {
						Builtin::ArraySplice => is(output, Kind::Operand),
						Builtin::ArrayShift => optional(output),
						_ => output == Id::NONE,
					}
					&& index <= u64::from(heap.end())
			}
			BUILD_OUTPUT | INVALID_INDEX => {
				!mutates_length(method)
					&& method != Builtin::ArrayReverse
					&& output == Id::NONE
					&& lower == Id::NONE
			}
			COPY_ELEMENT | APPEND_ELEMENT => {
				!mutates_length(method)
					&& method != Builtin::ArrayReverse
					&& (splicing || length <= u64::from(u32::MAX))
					&& index <= length
					&& is(
						output,
						if typed { Kind::TypedArray } else { Kind::Array },
					)
					&& (phase == COPY_ELEMENT && lower == Id::NONE
						|| phase == APPEND_ELEMENT
							&& index < length
							&& is(lower, Kind::Operand))
			}
			_ => false,
		}
		&& (matches!(phase, WRITE_LOWER | WRITE_UPPER | COUNT_INSERTIONS)
			&& optional(upper)
			|| upper == Id::NONE)
		&& (uses_arguments(method) && optional(replacement)
			|| replacement == Id::NONE)
}
