use crate::apply_arguments::{Request, to_length};
use crate::array_output::{self, MAX_LENGTH};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, coercion, evaluation, intrinsic, object, symbol,
};

const SOURCE: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;
const OUTPUT: usize = 3;
const CURSOR: usize = 4;

const SINGLE: usize = 1;
const INDEX: usize = 8;
const LENGTH: usize = 16;
const REVISION: usize = 24;

const CONSTRUCTOR: u8 = 0;
const SPECIES: u8 = 1;
const CONSTRUCT: u8 = 2;
const ALLOCATE: u8 = 3;
const SPREAD: u8 = 4;
const READ_LENGTH: u8 = 5;
const CONVERT_LENGTH: u8 = 6;
const PRESENT: u8 = 7;
const ELEMENT: u8 = 8;
const WRITE: u8 = 9;
const NEXT_SOURCE: u8 = 10;
const SET_LENGTH: u8 = 11;
const DONE: u8 = 12;
const INVALID: u8 = 13;
const CHECK_RECEIVER_ARRAY: u8 = 14;
const CHECK_SPREAD_ARRAY: u8 = 15;

pub(crate) enum Step {
	Pending,
	Request(Request),
	ConvertNumber { cursor: Id, value: Record },
	Construct(Record),
	DefineProxy(Id),
	Done(Record),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut source: Record,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let wrapper = object::wrapper_slots(heap, source);
	heap.require(3 + wrapper)?;
	if wrapper != 0 {
		source = object::wrap(heap, Some(source))?;
	}
	source.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut source);
	let mut state = Record::new(Kind::ArrayConcat);
	state.edges[SOURCE] = heap.allocate(source)?;
	state.data[0] = if source.data[0] == intrinsic::ARRAY {
		CONSTRUCTOR
	} else {
		state.edges[CURSOR] = state.edges[SOURCE];
		CHECK_RECEIVER_ARRAY
	};
	state.edges[ARGUMENTS] = arguments;
	state.edges[OUTPUT] = heap.allocate(Record::new(Kind::ArrayOutput))?;
	heap.allocate(state)
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

fn queue(
	heap: &mut Heap<'_>,
	state: &mut Record,
	mut output: Record,
	value: Id,
) {
	output.edges[array_output::VALUE] = value;
	heap.write(state.edges[OUTPUT], output);
	state.data[0] = WRITE;
}

fn advance(state: &mut Record, output: &mut Record) {
	let index = state.number(INDEX) + 1;
	state.set_number(INDEX, index);
	output
		.set_number(array_output::NEXT, output.number(array_output::NEXT) + 1);
	state.data[0] = PRESENT;
}

fn set_length(state: &mut Record, output: Record, length: u64) {
	state.set_number(LENGTH, length);
	state.data[0] = if output.number(array_output::NEXT) + length <= MAX_LENGTH
	{
		PRESENT
	} else {
		INVALID
	};
}

fn begin_scan(state: &mut Record, array: Record) {
	state.edges[CURSOR] = array::first_item(array);
	state.set_number(REVISION, array::revision(array));
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let source = heap.read(state.edges[SOURCE]);
	let output_id = state.edges[OUTPUT];
	let mut output = heap.read(output_id);
	let index = state.number(INDEX);
	let position = output.number(array_output::NEXT);
	let outcome = match state.data[0] {
		CONSTRUCTOR => Step::Request(Request::Named {
			receiver: source,
			name: "constructor",
		}),
		SPECIES => Step::Request(Request::Symbol {
			receiver: heap.read(state.edges[VALUE]),
			index: symbol::SPECIES,
		}),
		CONSTRUCT => {
			let function = heap.read(state.edges[VALUE]);
			if intrinsic::constructable(heap, function) {
				Step::Construct(function)
			} else {
				Step::TypeError
			}
		}
		ALLOCATE => {
			heap.require(2)?;
			let array = array::allocate(heap, 0)?;
			let result =
				heap.allocate(object::from_id(heap, array).unwrap())?;
			array_output::initialize(heap, output_id, result, true);
			state.data[0] = SPREAD;
			Step::Pending
		}
		CHECK_RECEIVER_ARRAY => {
			let candidate = heap.read(state.edges[CURSOR]);
			match candidate.data[0] {
				intrinsic::PROXY => {
					let Some((target, _)) =
						crate::proxy::parts(heap, candidate)
					else {
						return Ok(Step::TypeError);
					};
					state.edges[CURSOR] = target;
				}
				intrinsic::ARRAY => {
					state.edges[CURSOR] = Id::NONE;
					state.data[0] = CONSTRUCTOR;
				}
				_ => {
					state.edges[CURSOR] = Id::NONE;
					state.data[0] = ALLOCATE;
				}
			}
			Step::Pending
		}
		CHECK_SPREAD_ARRAY => {
			let candidate = heap.read(state.edges[CURSOR]);
			match candidate.data[0] {
				intrinsic::PROXY => {
					let Some((target, _)) =
						crate::proxy::parts(heap, candidate)
					else {
						return Ok(Step::TypeError);
					};
					state.edges[CURSOR] = target;
				}
				intrinsic::ARRAY => {
					state.edges[CURSOR] = Id::NONE;
					state.data[0] = READ_LENGTH;
				}
				_ => {
					state.edges[CURSOR] = Id::NONE;
					include_single(heap, &mut state, output);
				}
			}
			Step::Pending
		}
		SPREAD if !coercion::is_primitive(source) => {
			Step::Request(Request::Symbol {
				receiver: source,
				index: symbol::IS_CONCAT_SPREADABLE,
			})
		}
		SPREAD => {
			include_single(heap, &mut state, output);
			Step::Pending
		}
		READ_LENGTH if source.data[0] == intrinsic::ARRAY => {
			let array = heap.read(source.edges[1]);
			set_length(&mut state, output, u64::from(array.word(0)));
			begin_scan(&mut state, array);
			Step::Pending
		}
		READ_LENGTH => Step::Request(Request::Length(source)),
		CONVERT_LENGTH => {
			Step::Request(Request::Number(heap.read(state.edges[VALUE])))
		}
		PRESENT if index == state.number(LENGTH) => {
			state.data[0] = NEXT_SOURCE;
			Step::Pending
		}
		PRESENT => present(heap, &mut state, source, output)?,
		ELEMENT => Step::Request(Request::Element {
			receiver: source,
			index,
		}),
		WRITE => match array_output::write(heap, &mut output, position)? {
			array_output::Write::ConvertNumber { cursor, value } => {
				Step::ConvertNumber { cursor, value }
			}
			array_output::Write::Pending => {
				heap.write(output_id, output);
				Step::Pending
			}
			array_output::Write::Proxy(definition) => {
				heap.write(output_id, output);
				return Ok(Step::DefineProxy(definition));
			}
			array_output::Write::Done => {
				if state.data[SINGLE] != 0 {
					output.set_number(array_output::NEXT, position + 1);
					state.data[0] = NEXT_SOURCE;
				} else {
					advance(&mut state, &mut output);
				}
				heap.write(output_id, output);
				Step::Pending
			}
			array_output::Write::TypeError => Step::TypeError,
		},
		NEXT_SOURCE => {
			state.edges[CURSOR] = Id::NONE;
			state.data[SINGLE] = 0;
			for offset in [INDEX, LENGTH, REVISION] {
				state.set_number(offset, 0);
			}
			let argument = state.edges[ARGUMENTS];
			if let Some(value) = heap.get(argument) {
				state.edges[SOURCE] = argument;
				state.edges[ARGUMENTS] = value.edges[0];
				state.data[0] = SPREAD;
			} else {
				state.data[0] = SET_LENGTH;
			}
			Step::Pending
		}
		SET_LENGTH => Step::Request(Request::SetLength {
			receiver: heap.read(output.edges[array_output::RECEIVER]),
			length: position,
		}),
		DONE => Step::Done(heap.read(output.edges[array_output::RECEIVER])),
		INVALID => Step::TypeError,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(outcome)
}

fn include_single(heap: &mut Heap<'_>, state: &mut Record, output: Record) {
	if output.number(array_output::NEXT) == MAX_LENGTH {
		state.data[0] = INVALID;
	} else {
		state.data[SINGLE] = 1;
		queue(heap, state, output, state.edges[SOURCE]);
	}
}

fn present(
	heap: &mut Heap<'_>,
	state: &mut Record,
	source: Record,
	output: Record,
) -> Result<Step, MemoryError> {
	let index = state.number(INDEX);
	if source.data[0] == intrinsic::ARRAY {
		let array = heap.read(source.edges[1]);
		if state.number(REVISION) != array::revision(array) {
			begin_scan(state, array);
		}
		if let Some(item) = heap.get(state.edges[CURSOR]) {
			let (next, own_index, value) = array::indexed_item(item);
			let own_index = u64::from(own_index);
			if own_index <= index {
				if own_index == index {
					if object::accessor(item).is_some() {
						state.data[0] = ELEMENT;
					} else {
						let slot = heap.allocate(value)?;
						queue(heap, state, output, slot);
					}
				}
				state.edges[CURSOR] = next;
				return Ok(Step::Pending);
			}
		}
	}
	Ok(Step::Request(Request::Present {
		receiver: source,
		index,
	}))
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let output_id = state.edges[OUTPUT];
	if state.data[0] == WRITE
		&& let Some(rest) =
			array_output::take_proxy_result(heap, output_id, slot)
	{
		let mut output = heap.read(output_id);
		if state.data[SINGLE] != 0 {
			let position = output.number(array_output::NEXT);
			output.set_number(array_output::NEXT, position + 1);
			state.data[0] = NEXT_SOURCE;
		} else {
			advance(&mut state, &mut output);
		}
		heap.write(output_id, output);
		heap.write(id, state);
		return rest;
	}
	let mut value = heap.read(slot);
	let stack = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	let mut output = heap.read(output_id);
	match state.data[0] {
		CONSTRUCTOR
			if undefined(value)
				|| intrinsic::Builtin::from_operand(value)
					== Some(intrinsic::Builtin::Array) =>
		{
			state.edges[VALUE] = Id::NONE;
			state.data[0] = ALLOCATE;
		}
		CONSTRUCTOR if coercion::is_primitive(value) => state.data[0] = INVALID,
		CONSTRUCTOR => {
			state.edges[VALUE] = slot;
			state.data[0] = SPECIES;
		}
		SPECIES if object::is_nullish(value) => {
			state.edges[VALUE] = Id::NONE;
			state.data[0] = ALLOCATE;
		}
		SPECIES => {
			state.edges[VALUE] = slot;
			state.data[0] = CONSTRUCT;
		}
		CONSTRUCT => {
			state.edges[VALUE] = Id::NONE;
			array_output::initialize(heap, output_id, slot, false);
			state.data[0] = SPREAD;
		}
		SPREAD => {
			let is_undefined = undefined(value);
			if is_undefined
				&& heap.read(state.edges[SOURCE]).data[0] == intrinsic::PROXY
			{
				state.edges[CURSOR] = state.edges[SOURCE];
				state.data[0] = CHECK_SPREAD_ARRAY;
			} else {
				let spread = if is_undefined {
					heap.read(state.edges[SOURCE]).data[0] == intrinsic::ARRAY
				} else {
					evaluation::truthy(heap, &value)
				};
				if spread {
					state.data[0] = READ_LENGTH;
				} else {
					include_single(heap, &mut state, output);
				}
			}
		}
		READ_LENGTH => {
			state.edges[VALUE] = slot;
			state.data[0] = CONVERT_LENGTH;
		}
		CONVERT_LENGTH => {
			state.edges[VALUE] = Id::NONE;
			set_length(
				&mut state,
				output,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
		}
		PRESENT => {
			if evaluation::truthy(heap, &value) {
				state.data[0] = ELEMENT;
			} else {
				advance(&mut state, &mut output);
				heap.write(output_id, output);
			}
		}
		ELEMENT => queue(heap, &mut state, output, slot),
		SET_LENGTH => state.data[0] = DONE,
		_ => unreachable!(),
	}
	heap.write(id, state);
	stack
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let operand = |id| heap.get(id).filter(|entry| entry.kind == Kind::Operand);
	let phase = state.data[0];
	let index = state.number(INDEX);
	let length = state.number(LENGTH);
	phase <= CHECK_SPREAD_ARRAY
		&& state.data[SINGLE] <= 1
		&& index <= length
		&& length <= MAX_LENGTH
		&& operand(state.edges[SOURCE]).is_some_and(|source| {
			if matches!(phase, CHECK_RECEIVER_ARRAY | CHECK_SPREAD_ARRAY) {
				heap.get(state.edges[CURSOR])
					.is_some_and(|item| item.kind == Kind::Operand)
			} else {
				state.edges[CURSOR] == Id::NONE
					|| source.data[0] == intrinsic::ARRAY
						&& heap
							.get(state.edges[CURSOR])
							.is_some_and(|item| item.kind == Kind::ArrayItem)
			}
		})
		&& (state.edges[ARGUMENTS] == Id::NONE
			|| operand(state.edges[ARGUMENTS]).is_some())
		&& if matches!(phase, SPECIES | CONSTRUCT | CONVERT_LENGTH) {
			operand(state.edges[VALUE]).is_some()
		} else {
			state.edges[VALUE] == Id::NONE
		}
		&& heap.get(state.edges[OUTPUT]).is_some_and(|output| {
			output.kind == Kind::ArrayOutput
				&& (phase == INVALID
					|| (output.edges[array_output::RECEIVER] != Id::NONE)
						== ((SPREAD..=INVALID).contains(&phase)
							|| phase == CHECK_SPREAD_ARRAY))
				&& (output.edges[array_output::VALUE] != Id::NONE)
					== (phase == WRITE)
				&& (phase != WRITE
					|| output.number(array_output::NEXT) < MAX_LENGTH)
		})
}
