use core::cmp::Ordering;

use crate::apply_arguments::{Request, to_length};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{
	MemoryError, Value, array, coercion, equality, evaluation, object,
};

const SOURCE: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;
const ACCUMULATOR: usize = 3;
const COMPARISON: usize = 3;
const OUTPUT: usize = 3;
const CURSOR: usize = 4;
const PHASE: usize = 1;
const TYPED: usize = 2;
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
const FROM_INDEX: u8 = 6;
const COMPARE: u8 = 7;
const AT_INDEX: u8 = 8;
const AT_RESULT: u8 = 9;
const START_OUTPUT: u8 = 10;
const GET_CONSTRUCTOR: u8 = 11;
const GET_SPECIES: u8 = 12;
const CONSTRUCT_OUTPUT: u8 = 13;
const DEFAULT_OUTPUT: u8 = 14;
const WRITE_OUTPUT: u8 = 15;
const INVALID_OUTPUT: u8 = 16;
const WRITE_FILTER: u8 = 17;
const SLICE_START: u8 = 18;
const SLICE_END: u8 = 19;
const SLICE_LENGTH: u8 = 20;
const SLICE_DONE: u8 = 21;
const CHECK_ARRAY: u8 = 22;

use crate::array_output::{
	self, NEXT as OUTPUT_NEXT, RECEIVER as OUTPUT_RECEIVER,
	VALUE as OUTPUT_VALUE,
};

fn creates_array_output(method: u8) -> bool {
	method == Builtin::ArrayMap as u8
		|| method == Builtin::ArrayFilter as u8
		|| method == Builtin::ArraySlice as u8
}

fn slicing(state: Record) -> bool {
	state.data[0] == Builtin::ArraySlice as u8
}

fn typed_filter(state: Record) -> bool {
	state.data[TYPED] != 0 && state.data[0] == Builtin::ArrayFilter as u8
}

fn is_reduction(method: u8) -> bool {
	method == Builtin::ArrayReduce as u8
		|| method == Builtin::ArrayReduceRight as u8
}

fn is_search(method: u8) -> bool {
	method == Builtin::ArrayIncludes as u8
		|| method == Builtin::ArrayIndexOf as u8
		|| method == Builtin::ArrayLastIndexOf as u8
}

fn is_find(method: u8) -> bool {
	method == Builtin::ArrayFind as u8
		|| method == Builtin::ArrayFindIndex as u8
		|| method == Builtin::ArrayFindLast as u8
		|| method == Builtin::ArrayFindLastIndex as u8
}

fn reads_holes(state: Record) -> bool {
	let method = state.data[0];
	method == Builtin::ArrayIncludes as u8
		|| is_find(method)
		|| state.data[TYPED] != 0 && !is_search(method)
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
		|| state.data[0] == Builtin::ArrayLastIndexOf as u8
		|| state.data[0] == Builtin::ArrayFindLast as u8
		|| state.data[0] == Builtin::ArrayFindLastIndex as u8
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

fn finish_length(state: &mut Record, length: u64) {
	state.set_number(LENGTH, length);
	state.data[PHASE] = if state.data[0] == Builtin::ArrayAt as u8 {
		AT_INDEX
	} else if slicing(*state) {
		SLICE_START
	} else if creates_array_output(state.data[0]) && !typed_filter(*state) {
		START_OUTPUT
	} else if is_search(state.data[0]) {
		FROM_INDEX
	} else {
		PRESENT
	};
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Builtin,
	mut source: Record,
	arguments: Id,
	typed: bool,
) -> Result<Id, MemoryError> {
	let wrapper = object::wrapper_slots(heap, source);
	let produces_output = creates_array_output(method as u8);
	heap.require(2 + wrapper + u32::from(produces_output))?;
	if wrapper != 0 {
		source = object::wrap(heap, Some(source))?;
	}
	let mut state = Record::new(Kind::ArrayTraversal);
	state.data[0] = method as u8;
	state.data[TYPED] = u8::from(typed);
	if typed {
		let view = heap.read(source.edges[1]);
		finish_length(
			&mut state,
			u64::from(crate::buffer::element_count(heap, view)),
		);
	} else if source.data[0] == intrinsic::ARRAY {
		let owner = heap.read(source.edges[1]);
		finish_length(&mut state, u64::from(owner.word(0)));
		begin_scan(&mut state, owner);
	}
	source.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut source);
	state.edges[SOURCE] = heap.allocate(source)?;
	state.edges[ARGUMENTS] = arguments;
	if produces_output {
		state.edges[OUTPUT] = heap.allocate(Record::new(Kind::ArrayOutput))?;
	} else if is_reduction(state.data[0]) {
		state.edges[ACCUMULATOR] = heap
			.get(arguments)
			.map_or(Id::NONE, |callback| callback.edges[0]);
	}
	heap.allocate(state)
}

pub(crate) fn prepare_slice(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	let start = heap.read(state.edges[ARGUMENTS]);
	let end = heap.read(start.edges[0]);
	state.set_number(VISITED, Value::decode(&start).unwrap().numeric() as u64);
	finish_slice(
		heap,
		&mut state,
		Value::decode(&end).unwrap().numeric() as u64,
	);
	heap.write(id, state);
}

pub(crate) enum Step {
	Pending,
	Request(Request),
	ConvertNumber { cursor: Id, value: Record },
	Call,
	Construct { function: Record, length: u64 },
	DefineProxy(Id),
	Done(Record),
	TypeError,
	RangeError,
}

fn scalar(value: Value) -> Record {
	let mut operand = Record::new(Kind::Operand);
	value.encode(&mut operand);
	operand
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let source = heap.read(state.edges[SOURCE]);
	let searching = is_search(state.data[0]);
	Ok(match state.data[PHASE] {
		READ_LENGTH => Step::Request(Request::Length(source)),
		CONVERT_LENGTH => {
			Step::Request(Request::Number(heap.read(state.edges[VALUE])))
		}
		PRESENT => {
			if !searching
				&& !slicing(state)
				&& !heap
					.get(state.edges[ARGUMENTS])
					.is_some_and(intrinsic::callable)
			{
				Step::TypeError
			} else if state.number(VISITED) < state.number(LENGTH) {
				if source.data[0] == intrinsic::ARRAY {
					present_array(heap, id, &mut state, source)?
				} else {
					request_element(state, source)
				}
			} else if searching {
				Step::Done(search_result(state, false))
			} else if is_find(state.data[0]) {
				Step::Done(find_result(heap, state, false))
			} else if is_reduction(state.data[0]) {
				heap.get(state.edges[ACCUMULATOR])
					.map_or(Step::TypeError, Step::Done)
			} else if typed_filter(state) {
				state.data[PHASE] = GET_CONSTRUCTOR;
				heap.write(id, state);
				Step::Pending
			} else if slicing(state) {
				state.data[PHASE] = SLICE_LENGTH;
				heap.write(id, state);
				Step::Pending
			} else if creates_array_output(state.data[0]) {
				let output = heap.read(state.edges[OUTPUT]);
				Step::Done(heap.read(output.edges[OUTPUT_RECEIVER]))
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
		FROM_INDEX => {
			if state.number(LENGTH) == 0 {
				Step::Done(search_result(state, false))
			} else if let Some(value) = heap.get(second_argument(heap, state)) {
				Step::Request(Request::Number(value))
			} else {
				state.data[PHASE] = PRESENT;
				heap.write(id, state);
				Step::Pending
			}
		}
		SLICE_START => Step::Request(Request::Number(
			heap.get(state.edges[ARGUMENTS])
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		)),
		SLICE_END => {
			let end = heap.get(second_argument(heap, state));
			if let Some(end) = end.filter(|value| !undefined(*value)) {
				Step::Request(Request::Number(end))
			} else {
				let length = state.number(LENGTH);
				finish_slice(heap, &mut state, length);
				heap.write(id, state);
				Step::Pending
			}
		}
		SLICE_LENGTH => Step::Request(Request::SetLength {
			receiver: output_receiver(heap, state),
			length: output_length(heap, state),
		}),
		SLICE_DONE => Step::Done(output_receiver(heap, state)),
		COMPARE => compare_element(heap, id, &mut state)?,
		AT_INDEX => Step::Request(Request::Number(
			heap.get(state.edges[ARGUMENTS])
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		)),
		AT_RESULT => Step::Done(
			heap.get(state.edges[VALUE])
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		),
		START_OUTPUT => {
			if !slicing(state)
				&& !heap
					.get(state.edges[ARGUMENTS])
					.is_some_and(intrinsic::callable)
			{
				Step::TypeError
			} else {
				state.data[PHASE] = if state.data[TYPED] != 0
					|| source.data[0] == intrinsic::ARRAY
				{
					GET_CONSTRUCTOR
				} else {
					state.edges[CURSOR] = state.edges[SOURCE];
					CHECK_ARRAY
				};
				heap.write(id, state);
				Step::Pending
			}
		}
		CHECK_ARRAY => {
			let candidate = heap.read(state.edges[CURSOR]);
			match candidate.data[0] {
				intrinsic::PROXY => {
					let Some((target, _)) =
						crate::proxy::parts(heap, candidate)
					else {
						return Ok(Step::TypeError);
					};
					state.edges[CURSOR] = target;
					heap.write(id, state);
					return Ok(Step::Pending);
				}
				intrinsic::ARRAY => {
					state.edges[CURSOR] = Id::NONE;
					state.data[PHASE] = GET_CONSTRUCTOR;
				}
				_ => {
					state.edges[CURSOR] = Id::NONE;
					state.data[PHASE] = DEFAULT_OUTPUT;
				}
			}
			heap.write(id, state);
			Step::Pending
		}
		GET_CONSTRUCTOR => Step::Request(Request::Named {
			receiver: source,
			name: "constructor",
		}),
		GET_SPECIES => Step::Request(Request::Symbol {
			receiver: heap.read(state.edges[VALUE]),
			index: crate::symbol::SPECIES,
		}),
		CONSTRUCT_OUTPUT => {
			let function = heap.read(state.edges[VALUE]);
			if intrinsic::constructable(heap, function) {
				Step::Construct {
					function,
					length: output_length(heap, state),
				}
			} else {
				Step::TypeError
			}
		}
		DEFAULT_OUTPUT if state.data[TYPED] != 0 => {
			let element =
				crate::buffer::element_type(heap.read(source.edges[1]));
			let constructor =
				crate::typed_array::constructor(heap, Some(element))?;
			state.edges[VALUE] =
				heap.allocate(object::from_id(heap, constructor).unwrap())?;
			state.data[PHASE] = CONSTRUCT_OUTPUT;
			heap.write(id, state);
			Step::Pending
		}
		DEFAULT_OUTPUT => {
			let Ok(length) = u32::try_from(output_length(heap, state)) else {
				return Ok(Step::RangeError);
			};
			heap.require(2)?;
			let array = array::allocate(heap, length)?;
			let operand =
				heap.allocate(object::from_id(heap, array).unwrap())?;
			store_output(heap, &mut state, operand, true);
			heap.write(id, state);
			Step::Pending
		}
		WRITE_OUTPUT => write_output(heap, id, &mut state)?,
		WRITE_FILTER => {
			let output = heap.read(state.edges[OUTPUT]);
			let receiver = heap.read(output.edges[OUTPUT_RECEIVER]);
			if let Some(value) = heap.get(output.edges[array_output::KEPT_HEAD])
			{
				Step::Request(Request::SetElement {
					receiver,
					index: output.number(OUTPUT_NEXT),
					value,
				})
			} else {
				Step::Done(receiver)
			}
		}
		INVALID_OUTPUT => Step::TypeError,
		SHORT_CIRCUIT if searching => Step::Done(search_result(state, true)),
		SHORT_CIRCUIT if is_find(state.data[0]) => {
			Step::Done(find_result(heap, state, true))
		}
		SHORT_CIRCUIT => Step::Done(scalar(Value::Boolean(
			state.data[0] == Builtin::ArraySome as u8,
		))),
		_ => unreachable!(),
	})
}

fn second_argument(heap: &Heap<'_>, state: Record) -> Id {
	heap.get(state.edges[ARGUMENTS])
		.map_or(Id::NONE, |value| value.edges[0])
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

fn output_receiver(heap: &Heap<'_>, state: Record) -> Record {
	let output = heap.read(state.edges[OUTPUT]);
	heap.read(output.edges[OUTPUT_RECEIVER])
}

fn finish_slice(heap: &mut Heap<'_>, state: &mut Record, end: u64) {
	let start = state.number(VISITED);
	let output = state.edges[OUTPUT];
	let mut result = heap.read(output);
	result.set_number(array_output::START, start);
	heap.write(output, result);
	state.set_number(LENGTH, end.max(start));
	state.data[PHASE] = START_OUTPUT;
}

fn output_length(heap: &Heap<'_>, state: Record) -> u64 {
	if state.data[0] == Builtin::ArrayMap as u8 || slicing(state) {
		state.number(LENGTH)
			- heap.read(state.edges[OUTPUT]).number(array_output::START)
	} else if typed_filter(state) {
		heap.read(state.edges[OUTPUT])
			.number(array_output::KEPT_COUNT)
	} else {
		0
	}
}

fn store_output(
	heap: &mut Heap<'_>,
	state: &mut Record,
	receiver: Id,
	ordinary: bool,
) {
	array_output::initialize(heap, state.edges[OUTPUT], receiver, ordinary);
	state.edges[VALUE] = Id::NONE;
	state.data[PHASE] = if typed_filter(*state) {
		WRITE_FILTER
	} else {
		PRESENT
	};
}

fn write_output(
	heap: &mut Heap<'_>,
	id: Id,
	state: &mut Record,
) -> Result<Step, MemoryError> {
	let output_id = state.edges[OUTPUT];
	let mut output = heap.read(output_id);
	let filtering = state.data[0] == Builtin::ArrayFilter as u8;
	let position = if filtering {
		output.number(OUTPUT_NEXT)
	} else {
		index(*state) - output.number(array_output::START)
	};
	if state.data[TYPED] != 0 {
		return Ok(Step::Request(Request::SetElement {
			receiver: heap.read(output.edges[OUTPUT_RECEIVER]),
			index: position,
			value: heap.read(output.edges[OUTPUT_VALUE]),
		}));
	}
	match array_output::write(heap, &mut output, position)? {
		array_output::Write::ConvertNumber { cursor, value } => {
			return Ok(Step::ConvertNumber { cursor, value });
		}
		array_output::Write::Pending => {
			heap.write(output_id, output);
			return Ok(Step::Pending);
		}
		array_output::Write::Proxy(definition) => {
			heap.write(output_id, output);
			return Ok(Step::DefineProxy(definition));
		}
		array_output::Write::TypeError => return Ok(Step::TypeError),
		array_output::Write::Done => {}
	}
	if filtering {
		output.set_number(OUTPUT_NEXT, position + 1);
	}
	heap.write(output_id, output);
	advance(state);
	heap.write(id, *state);
	Ok(Step::Pending)
}

fn search_result(state: Record, found: bool) -> Record {
	scalar(if state.data[0] == Builtin::ArrayIncludes as u8 {
		Value::Boolean(found)
	} else {
		Value::Number(if found { index(state) as f64 } else { -1.0 })
	})
}

fn request_element(state: Record, receiver: Record) -> Step {
	let index = index(state);
	Step::Request(if reads_holes(state) {
		Request::Element { receiver, index }
	} else {
		Request::Present { receiver, index }
	})
}

fn find_result(heap: &Heap<'_>, state: Record, found: bool) -> Record {
	if state.data[0] == Builtin::ArrayFind as u8
		|| state.data[0] == Builtin::ArrayFindLast as u8
	{
		if found {
			heap.read(state.edges[VALUE])
		} else {
			scalar(Value::Undefined)
		}
	} else {
		search_result(state, found)
	}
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
					receive_element(heap, state, value);
				}
			}
			state.edges[CURSOR] = next;
			heap.write(id, *state);
			return Ok(Step::Pending);
		}
	}
	heap.write(id, *state);
	Ok(request_element(*state, source))
}

fn receive_from_index(state: &mut Record, number: f64) {
	let length = state.number(LENGTH);
	let magnitude = number.abs() as u64;
	let backward = reverse(*state);
	let visited = if number <= -1.0 {
		if backward {
			magnitude.min(length + 1) - 1
		} else {
			length.saturating_sub(magnitude)
		}
	} else if backward {
		length - 1 - magnitude.min(length - 1)
	} else {
		magnitude.min(length)
	};
	state.set_number(VISITED, visited);
	state.data[PHASE] = PRESENT;
}

fn compare_element(
	heap: &mut Heap<'_>,
	id: Id,
	state: &mut Record,
) -> Result<Step, MemoryError> {
	let wanted = heap
		.get(state.edges[ARGUMENTS])
		.unwrap_or_else(|| Record::new(Kind::Operand));
	let element = heap.read(state.edges[VALUE]);
	let mode = if state.data[0] == Builtin::ArrayIncludes as u8 {
		equality::Mode::SameValueZero
	} else {
		equality::Mode::Strict
	};
	let comparison = state.edges[COMPARISON];
	let Some(equal) = equality::compare(
		heap,
		&mut state.edges[COMPARISON],
		wanted,
		element,
		mode,
	)?
	else {
		if state.edges[COMPARISON] != comparison {
			heap.write(id, *state);
		}
		return Ok(Step::Pending);
	};
	state.edges[VALUE] = Id::NONE;
	state.edges[COMPARISON] = Id::NONE;
	if equal {
		state.data[PHASE] = SHORT_CIRCUIT;
	} else {
		advance(state);
	}
	heap.write(id, *state);
	Ok(Step::Pending)
}

fn receive_element(heap: &mut Heap<'_>, state: &mut Record, slot: Id) {
	if slicing(*state) {
		queue_output(heap, state, slot);
	} else if is_reduction(state.data[0])
		&& state.edges[ACCUMULATOR] == Id::NONE
	{
		state.edges[ACCUMULATOR] = slot;
		advance(state);
	} else {
		state.edges[VALUE] = slot;
		state.data[PHASE] = if state.data[0] == Builtin::ArrayAt as u8 {
			AT_RESULT
		} else if is_search(state.data[0]) {
			COMPARE
		} else {
			CALLBACK
		};
	}
}

fn queue_output(heap: &mut Heap<'_>, state: &mut Record, value: Id) {
	let output = state.edges[OUTPUT];
	let mut result = heap.read(output);
	result.edges[OUTPUT_VALUE] = value;
	heap.write(output, result);
	state.data[PHASE] = WRITE_OUTPUT;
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
	let phase = state.data[PHASE];
	if phase == WRITE_OUTPUT {
		let output_id = state.edges[OUTPUT];
		if let Some(rest) =
			array_output::take_proxy_result(heap, output_id, slot)
		{
			let mut output = heap.read(output_id);
			if state.data[0] == Builtin::ArrayFilter as u8 {
				output.set_number(OUTPUT_NEXT, output.number(OUTPUT_NEXT) + 1);
			}
			heap.write(output_id, output);
			advance(&mut state);
			heap.write(id, state);
			return rest;
		}
	}
	let mut value = heap.read(slot);
	let stack = value.edges[0];
	let reducing = is_reduction(state.data[0]);
	let reads_holes = reads_holes(state);
	let mapping = state.data[0] == Builtin::ArrayMap as u8;
	if matches!(
		phase,
		READ_LENGTH
			| ELEMENT
			| GET_CONSTRUCTOR
			| GET_SPECIES
			| CONSTRUCT_OUTPUT
	) || phase == CALLBACK && (reducing || mapping)
		|| phase == PRESENT && reads_holes
	{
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
			finish_length(
				&mut state,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
			state.edges[VALUE] = Id::NONE;
		}
		FROM_INDEX => receive_from_index(
			&mut state,
			Value::decode(&value).unwrap().numeric(),
		),
		AT_INDEX => {
			let number = Value::decode(&value).unwrap().numeric();
			let mut index = if number.is_nan() {
				0.0
			} else {
				libm::trunc(number)
			};
			let length = state.number(LENGTH) as f64;
			if index < 0.0 {
				index += length;
			}
			if (0.0..length).contains(&index) {
				state.set_number(VISITED, index as u64);
				state.data[PHASE] = ELEMENT;
			} else {
				state.data[PHASE] = AT_RESULT;
			}
		}
		SLICE_START | SLICE_END => {
			let offset = coercion::relative_index_wide(
				Value::decode(&value).unwrap().numeric(),
				state.number(LENGTH),
			);
			if phase == SLICE_START {
				state.set_number(VISITED, offset);
				state.data[PHASE] = SLICE_END;
			} else {
				finish_slice(heap, &mut state, offset);
			}
		}
		SLICE_LENGTH => state.data[PHASE] = SLICE_DONE,
		GET_CONSTRUCTOR => {
			if undefined(value)
				|| Builtin::from_operand(value) == Some(Builtin::Array)
			{
				state.edges[VALUE] = Id::NONE;
				state.data[PHASE] = DEFAULT_OUTPUT;
			} else {
				state.edges[VALUE] = slot;
				state.data[PHASE] = if crate::coercion::is_primitive(value) {
					CONSTRUCT_OUTPUT
				} else {
					GET_SPECIES
				};
			}
		}
		GET_SPECIES => {
			if object::is_nullish(value) {
				state.edges[VALUE] = Id::NONE;
				state.data[PHASE] = DEFAULT_OUTPUT;
			} else {
				state.edges[VALUE] = slot;
				state.data[PHASE] = CONSTRUCT_OUTPUT;
			}
		}
		CONSTRUCT_OUTPUT
			if state.data[TYPED] != 0
				&& (!crate::typed_array::in_bounds_receiver(heap, value)
					|| !crate::typed_array::same_content_type(
						heap.read(heap.read(state.edges[SOURCE]).edges[1]),
						heap.read(value.edges[1]),
					)
					|| u64::from(crate::buffer::element_count(
						heap,
						heap.read(value.edges[1]),
					)) < output_length(heap, state)) =>
		{
			state.edges[VALUE] = Id::NONE;
			state.data[PHASE] = INVALID_OUTPUT;
		}
		CONSTRUCT_OUTPUT => store_output(heap, &mut state, slot, false),
		WRITE_FILTER => {
			array_output::finish_kept_element(heap, state.edges[OUTPUT])
		}
		WRITE_OUTPUT if state.data[TYPED] != 0 => {
			let output = state.edges[OUTPUT];
			let mut result = heap.read(output);
			result.edges[OUTPUT_VALUE] = Id::NONE;
			heap.write(output, result);
			advance(&mut state);
		}
		PRESENT if reads_holes => receive_element(heap, &mut state, slot),
		PRESENT => {
			if evaluation::truthy(heap, &value) {
				state.data[PHASE] = ELEMENT;
			} else {
				advance(&mut state);
			}
		}
		ELEMENT => receive_element(heap, &mut state, slot),
		CALLBACK if reducing => {
			state.edges[VALUE] = Id::NONE;
			state.edges[ACCUMULATOR] = slot;
			advance(&mut state);
		}
		CALLBACK if typed_filter(state) => {
			if evaluation::truthy(heap, &value) {
				array_output::keep(
					heap,
					state.edges[OUTPUT],
					state.edges[VALUE],
				);
			}
			state.edges[VALUE] = Id::NONE;
			advance(&mut state);
		}
		CALLBACK if creates_array_output(state.data[0]) => {
			let element = state.edges[VALUE];
			state.edges[VALUE] = Id::NONE;
			if mapping || evaluation::truthy(heap, &value) {
				queue_output(
					heap,
					&mut state,
					if mapping { slot } else { element },
				);
			} else {
				advance(&mut state);
			}
		}
		CALLBACK => {
			let truthy = evaluation::truthy(heap, &value);
			let found = is_find(state.data[0]) && truthy;
			if !found {
				state.edges[VALUE] = Id::NONE;
			}
			if state.data[0] == Builtin::ArrayEvery as u8 && !truthy
				|| state.data[0] == Builtin::ArraySome as u8 && truthy
				|| found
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
	let searching = is_search(state.data[0]);
	let indexing = state.data[0] == Builtin::ArrayAt as u8;
	let transforming = creates_array_output(state.data[0]);
	let filtering_typed = typed_filter(state);
	let slicing = slicing(state);
	let first = if slicing {
		heap.get(state.edges[OUTPUT])
			.map_or(0, |output| output.number(array_output::START))
	} else {
		0
	};
	let species_visit = if filtering_typed { length } else { first };
	let max_phase = CHECK_ARRAY;
	let accumulator = state.edges[ACCUMULATOR];
	let comparison = state.edges[COMPARISON];
	Builtin::decode(state.data[0]).is_some_and(Builtin::array_traversal)
		&& phase <= max_phase
		&& state.data[TYPED] <= 1
		&& (state.data[TYPED] == 0
			|| crate::typed_array::traversal(state.data[0]).is_some()
				&& phase >= PRESENT)
		&& first <= visited
		&& visited <= length
		&& length <= MAX_LENGTH
		&& match phase {
			READ_LENGTH | CONVERT_LENGTH => length == 0,
			FROM_INDEX => searching && visited == 0,
			AT_INDEX => indexing && visited == 0,
			AT_RESULT => indexing,
			SLICE_START => slicing && visited == 0,
			SLICE_END => slicing && first == 0,
			SLICE_LENGTH | SLICE_DONE => slicing && visited == length,
			START_OUTPUT => {
				transforming && !filtering_typed && visited == first
			}
			CHECK_ARRAY => {
				transforming
					&& state.data[TYPED] == 0
					&& visited == species_visit
					&& heap
						.get(state.edges[CURSOR])
						.is_some_and(|item| item.kind == Kind::Operand)
			}
			GET_CONSTRUCTOR | GET_SPECIES | CONSTRUCT_OUTPUT
			| DEFAULT_OUTPUT => transforming && visited == species_visit,
			INVALID_OUTPUT => {
				transforming
					&& state.data[TYPED] != 0
					&& visited == species_visit
			}
			WRITE_OUTPUT => {
				transforming && !filtering_typed && visited < length
			}
			WRITE_FILTER => filtering_typed && visited == length,
			COMPARE => searching && visited < length,
			ELEMENT | CALLBACK | SHORT_CIRCUIT => {
				visited < length
					&& if indexing || slicing {
						phase == ELEMENT
					} else if searching {
						phase != CALLBACK
					} else {
						operand(state.edges[ARGUMENTS])
							.is_some_and(intrinsic::callable)
					}
			}
			_ => true,
		}
		&& (phase != SHORT_CIRCUIT
			|| !reducing && state.data[0] != Builtin::ArrayForEach as u8)
		&& operand(state.edges[SOURCE]).is_some_and(|source| {
			!crate::coercion::is_primitive(source)
				&& (state.data[TYPED] == 0
					|| source.data[0] == intrinsic::TYPED_ARRAY)
		})
		&& (state.edges[ARGUMENTS] == Id::NONE
			|| operand(state.edges[ARGUMENTS]).is_some())
		&& if matches!(
			phase,
			CONVERT_LENGTH
				| CALLBACK
				| COMPARE
				| GET_SPECIES
				| CONSTRUCT_OUTPUT
		) || phase == SHORT_CIRCUIT && is_find(state.data[0])
		{
			operand(state.edges[VALUE]).is_some()
		} else if phase == AT_RESULT {
			state.edges[VALUE] == Id::NONE
				|| visited < length && operand(state.edges[VALUE]).is_some()
		} else {
			state.edges[VALUE] == Id::NONE
		}
		&& if transforming {
			heap.get(state.edges[OUTPUT]).is_some_and(|out| {
				let count = out.number(array_output::KEPT_COUNT);
				let next = out.number(OUTPUT_NEXT);
				let has_kept = out.edges[array_output::KEPT_HEAD] != Id::NONE;
				let has_receiver = if filtering_typed {
					phase == WRITE_FILTER
				} else {
					matches!(
						phase,
						PRESENT
							| ELEMENT
							| CALLBACK
							| WRITE_OUTPUT
							| SLICE_LENGTH
							| SLICE_DONE
					)
				};
				out.kind == Kind::ArrayOutput
					&& (slicing || out.number(array_output::START) == 0)
					&& (out.edges[OUTPUT_RECEIVER] != Id::NONE) == has_receiver
					&& (out.edges[OUTPUT_VALUE] != Id::NONE)
						== (phase == WRITE_OUTPUT)
					&& if filtering_typed {
						count <= visited
							&& next <= count
							&& has_kept == (next < count)
							&& (phase == WRITE_FILTER || next == 0)
					} else {
						count == 0 && !has_kept
					}
			})
		} else if searching {
			comparison == Id::NONE
				|| phase == COMPARE && equality::valid_cursor(heap, comparison)
		} else if reducing && (phase == CALLBACK || accumulator != Id::NONE) {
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
			(phase == CHECK_ARRAY
				&& heap
					.get(state.edges[CURSOR])
					.is_some_and(|item| item.kind == Kind::Operand)
				|| phase != CHECK_ARRAY && state.edges[CURSOR] == Id::NONE)
				&& state.number(REVISION) == 0
		}
}
