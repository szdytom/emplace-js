use crate::apply_arguments::{Request, to_length};
use crate::array_output::{self, MAX_LENGTH};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, array, coercion, intrinsic, object, symbol};

const SCAN: usize = 0;
const ARGUMENTS: usize = 1;
const OUTPUT: usize = 2;
const VALUE: usize = 3;
const PHASE: usize = 0;
const MAPPED: usize = 1;

const PARENT: usize = 0;
const SOURCE: usize = 1;
const LENGTH: usize = 0;
const INDEX: usize = 8;
const DEPTH: usize = 16;

const READ_LENGTH: u8 = 0;
const CONVERT_LENGTH: u8 = 1;
const PREPARE: u8 = 2;
const CONVERT_DEPTH: u8 = 3;
const CONSTRUCTOR: u8 = 4;
const SPECIES: u8 = 5;
const CONSTRUCT: u8 = 6;
const ALLOCATE: u8 = 7;
const PRESENT: u8 = 8;
const ELEMENT: u8 = 9;
const MAP: u8 = 10;
const CLASSIFY: u8 = 11;
const WRITE: u8 = 12;
const INVALID: u8 = 13;
const CHECK_ARRAY: u8 = 14;
const CLASSIFY_ARRAY: u8 = 15;
const CHILD_LENGTH: u8 = 16;

pub(crate) enum Step {
	Pending,
	Request(Request),
	ConvertNumber {
		cursor: Id,
		value: Record,
	},
	Construct(Record),
	Map {
		function: Record,
		receiver: Record,
		arguments: [Record; 3],
	},
	DefineProxy(Id),
	Done(Record),
	Type,
}

fn operand(heap: &Heap<'_>, id: Id) -> Record {
	heap.get(id).unwrap_or_else(|| Record::new(Kind::Operand))
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

fn scan(source: Id, parent: Id, length: u64, depth: f64) -> Record {
	let mut cursor = Record::new(Kind::ArrayFlattenSource);
	cursor.edges[PARENT] = parent;
	cursor.edges[SOURCE] = source;
	cursor.set_number(LENGTH, length);
	cursor.set_number(DEPTH, depth.to_bits());
	cursor
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut receiver: Record,
	arguments: Id,
	mapped: bool,
) -> Result<Id, MemoryError> {
	let wrapper = object::wrapper_slots(heap, receiver);
	heap.require(4 + wrapper)?;
	if wrapper != 0 {
		receiver = object::wrap(heap, Some(receiver))?;
	}
	receiver.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut receiver);
	let source = heap.allocate(receiver)?;
	let mut state = Record::new(Kind::ArrayFlatten);
	state.data[MAPPED] = u8::from(mapped);
	state.edges[SCAN] = heap.allocate(scan(source, Id::NONE, 0, 1.0))?;
	state.edges[ARGUMENTS] = arguments;
	state.edges[OUTPUT] = heap.allocate(Record::new(Kind::ArrayOutput))?;
	heap.allocate(state)
}

fn advance(heap: &mut Heap<'_>, id: Id, mut scan: Record) {
	scan.set_number(INDEX, scan.number(INDEX) + 1);
	heap.write(id, scan);
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let scan_id = state.edges[SCAN];
	let mut cursor = heap.read(scan_id);
	let source = heap.read(cursor.edges[SOURCE]);
	let output_id = state.edges[OUTPUT];
	let mut output = heap.read(output_id);
	let output_index = output.number(array_output::NEXT);
	let index = cursor.number(INDEX);
	let phase = state.data[PHASE];
	let pending = state.edges[VALUE];
	let argument = operand(heap, state.edges[ARGUMENTS]);
	let mapped = state.data[MAPPED] != 0;
	let step = match phase {
		READ_LENGTH if source.data[0] == intrinsic::ARRAY => {
			let length = heap.read(source.edges[1]).word(0);
			cursor.set_number(LENGTH, u64::from(length));
			heap.write(scan_id, cursor);
			state.data[PHASE] = PREPARE;
			Step::Pending
		}
		READ_LENGTH => Step::Request(Request::Length(source)),
		CONVERT_LENGTH => Step::Request(Request::Number(heap.read(pending))),
		PREPARE if mapped && !intrinsic::callable(argument) => Step::Type,
		PREPARE => {
			state.data[PHASE] = if !mapped && !undefined(argument) {
				CONVERT_DEPTH
			} else {
				state.edges[4] = cursor.edges[SOURCE];
				CHECK_ARRAY
			};
			Step::Pending
		}
		CONVERT_DEPTH => Step::Request(Request::Number(argument)),
		CHECK_ARRAY => {
			let candidate = heap.read(state.edges[4]);
			match candidate.data[0] {
				intrinsic::PROXY => {
					let Some((target, _)) =
						crate::proxy::parts(heap, candidate)
					else {
						return Ok(Step::Type);
					};
					state.edges[4] = target;
					Step::Pending
				}
				intrinsic::ARRAY => {
					state.edges[4] = Id::NONE;
					state.data[PHASE] = CONSTRUCTOR;
					Step::Pending
				}
				_ => {
					state.edges[4] = Id::NONE;
					state.data[PHASE] = ALLOCATE;
					Step::Pending
				}
			}
		}
		CONSTRUCTOR => Step::Request(Request::Named {
			receiver: source,
			name: "constructor",
		}),
		SPECIES => Step::Request(Request::Symbol {
			receiver: heap.read(pending),
			index: symbol::SPECIES,
		}),
		CONSTRUCT => {
			let function = heap.read(pending);
			if intrinsic::constructable(heap, function) {
				Step::Construct(function)
			} else {
				Step::Type
			}
		}
		ALLOCATE => {
			heap.require(2)?;
			let array = array::allocate(heap, 0)?;
			let result =
				heap.allocate(object::from_id(heap, array).unwrap())?;
			array_output::initialize(heap, output_id, result, true);
			state.data[PHASE] = PRESENT;
			Step::Pending
		}
		PRESENT if index == cursor.number(LENGTH) => {
			let parent = cursor.edges[PARENT];
			if parent == Id::NONE {
				return Ok(Step::Done(
					heap.read(output.edges[array_output::RECEIVER]),
				));
			}
			state.edges[SCAN] = parent;
			Step::Pending
		}
		PRESENT => Step::Request(Request::Present {
			receiver: source,
			index,
		}),
		ELEMENT => Step::Request(Request::Element {
			receiver: source,
			index,
		}),
		MAP => {
			let mut position = Record::new(Kind::Operand);
			Value::Number(index as f64).encode(&mut position);
			Step::Map {
				function: argument,
				receiver: operand(heap, argument.edges[0]),
				arguments: [heap.read(pending), position, source],
			}
		}
		CLASSIFY => {
			let value = heap.read(pending);
			let depth = f64::from_bits(cursor.number(DEPTH));
			if depth > 0.0 && value.data[0] == intrinsic::ARRAY {
				let length = u64::from(heap.read(value.edges[1]).word(0));
				let child =
					heap.allocate(scan(pending, scan_id, length, depth - 1.0))?;
				advance(heap, scan_id, cursor);
				state.edges[SCAN] = child;
				state.data[PHASE] = PRESENT;
				state.edges[VALUE] = Id::NONE;
			} else if depth > 0.0 && value.data[0] == intrinsic::PROXY {
				state.edges[4] = pending;
				state.data[PHASE] = CLASSIFY_ARRAY;
			} else {
				if output_index >= MAX_LENGTH {
					return Ok(Step::Type);
				}
				output.edges[array_output::VALUE] = pending;
				heap.write(output_id, output);
				state.data[PHASE] = WRITE;
				state.edges[VALUE] = Id::NONE;
			}
			Step::Pending
		}
		CLASSIFY_ARRAY => {
			let candidate = heap.read(state.edges[4]);
			match candidate.data[0] {
				intrinsic::PROXY => {
					let Some((target, _)) =
						crate::proxy::parts(heap, candidate)
					else {
						return Ok(Step::Type);
					};
					state.edges[4] = target;
					Step::Pending
				}
				intrinsic::ARRAY => {
					state.edges[4] = Id::NONE;
					let depth = f64::from_bits(cursor.number(DEPTH));
					let child =
						heap.allocate(scan(pending, scan_id, 0, depth - 1.0))?;
					advance(heap, scan_id, cursor);
					state.edges[SCAN] = child;
					state.edges[VALUE] = Id::NONE;
					state.data[PHASE] = CHILD_LENGTH;
					Step::Pending
				}
				_ => {
					state.edges[4] = Id::NONE;
					if output_index >= MAX_LENGTH {
						return Ok(Step::Type);
					}
					output.edges[array_output::VALUE] = pending;
					heap.write(output_id, output);
					state.edges[VALUE] = Id::NONE;
					state.data[PHASE] = WRITE;
					Step::Pending
				}
			}
		}
		CHILD_LENGTH => Step::Request(Request::Length(source)),
		WRITE => match array_output::write(heap, &mut output, output_index)? {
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
				output.set_number(array_output::NEXT, output_index + 1);
				heap.write(output_id, output);
				advance(heap, scan_id, cursor);
				state.data[PHASE] = PRESENT;
				Step::Pending
			}
			array_output::Write::TypeError => Step::Type,
		},
		INVALID => Step::Type,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(step)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let scan_id = state.edges[SCAN];
	let mut cursor = heap.read(scan_id);
	let phase = state.data[PHASE];
	let output_id = state.edges[OUTPUT];
	if phase == WRITE
		&& let Some(rest) =
			array_output::take_proxy_result(heap, output_id, slot)
	{
		let mut output = heap.read(output_id);
		let next = output.number(array_output::NEXT);
		output.set_number(array_output::NEXT, next + 1);
		heap.write(output_id, output);
		advance(heap, scan_id, cursor);
		state.data[PHASE] = PRESENT;
		heap.write(id, state);
		return rest;
	}
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	if matches!(
		phase,
		READ_LENGTH
			| CONSTRUCTOR
			| SPECIES
			| CONSTRUCT
			| ELEMENT
			| MAP
			| CHILD_LENGTH
	) {
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut value);
		heap.write(slot, value);
	}
	state.data[PHASE] = match phase {
		READ_LENGTH => {
			state.edges[VALUE] = slot;
			CONVERT_LENGTH
		}
		CONVERT_LENGTH => {
			let length = to_length(Value::decode(&value).unwrap().numeric());
			cursor.set_number(LENGTH, length);
			heap.write(scan_id, cursor);
			state.edges[VALUE] = Id::NONE;
			PREPARE
		}
		CONVERT_DEPTH => {
			let number = Value::decode(&value).unwrap().numeric();
			let depth = coercion::integer_or_infinity(number).max(0.0);
			cursor.set_number(DEPTH, depth.to_bits());
			heap.write(scan_id, cursor);
			state.edges[4] = cursor.edges[SOURCE];
			CHECK_ARRAY
		}
		CHILD_LENGTH => {
			let length = to_length(Value::decode(&value).unwrap().numeric());
			cursor.set_number(LENGTH, length);
			heap.write(scan_id, cursor);
			PRESENT
		}
		CONSTRUCTOR
			if undefined(value)
				|| intrinsic::Builtin::from_operand(value)
					== Some(intrinsic::Builtin::Array) =>
		{
			ALLOCATE
		}
		CONSTRUCTOR if coercion::is_primitive(value) => INVALID,
		CONSTRUCTOR => {
			state.edges[VALUE] = slot;
			SPECIES
		}
		SPECIES if object::is_nullish(value) => {
			state.edges[VALUE] = Id::NONE;
			ALLOCATE
		}
		SPECIES => {
			state.edges[VALUE] = slot;
			CONSTRUCT
		}
		CONSTRUCT => {
			array_output::initialize(heap, state.edges[OUTPUT], slot, false);
			state.edges[VALUE] = Id::NONE;
			PRESENT
		}
		PRESENT => {
			if Value::decode(&value) == Some(Value::Boolean(true)) {
				ELEMENT
			} else {
				advance(heap, scan_id, cursor);
				PRESENT
			}
		}
		ELEMENT | MAP => {
			state.edges[VALUE] = slot;
			if phase == ELEMENT
				&& state.data[MAPPED] != 0
				&& cursor.edges[PARENT] == Id::NONE
			{
				MAP
			} else {
				CLASSIFY
			}
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	if state.kind == Kind::ArrayFlattenSource {
		let length = state.number(LENGTH);
		let depth = f64::from_bits(state.number(DEPTH));
		let parent = state.edges[PARENT];
		return state.number(INDEX) <= length
			&& length <= MAX_LENGTH
			&& depth >= 0.0
			&& (depth.is_infinite() || libm::trunc(depth) == depth)
			&& state.edges[2..].iter().all(|&edge| edge == Id::NONE)
			&& (parent == Id::NONE || is(parent, Kind::ArrayFlattenSource))
			&& heap.get(state.edges[SOURCE]).is_some_and(|source| {
				source.kind == Kind::Operand
					&& !coercion::is_primitive(source)
					&& (parent == Id::NONE
						|| matches!(
							source.data[0],
							intrinsic::ARRAY | intrinsic::PROXY
						))
			});
	}
	let phase = state.data[PHASE];
	let mapped = state.data[MAPPED] != 0;
	let args = state.edges[ARGUMENTS];
	let mut cursor = state.edges[SCAN];
	let mut remaining = heap.end();
	while cursor != Id::NONE {
		let Some(scan) = heap
			.get(cursor)
			.filter(|record| record.kind == Kind::ArrayFlattenSource)
		else {
			return false;
		};
		if remaining == 0 {
			return false;
		}
		remaining -= 1;
		cursor = scan.edges[PARENT];
	}
	let candidate = state.edges[4];
	is(state.edges[SCAN], Kind::ArrayFlattenSource)
		&& phase <= CHILD_LENGTH
		&& state.data[MAPPED] <= 1
		&& if matches!(phase, CHECK_ARRAY | CLASSIFY_ARRAY) {
			is(candidate, Kind::Operand)
		} else {
			candidate == Id::NONE
		}
		&& (args == Id::NONE || is(args, Kind::Operand))
		&& if mapped
			&& (matches!(phase, CONSTRUCTOR..=WRITE)
				|| matches!(phase, CHECK_ARRAY | CLASSIFY_ARRAY | CHILD_LENGTH))
		{
			heap.get(args).is_some_and(intrinsic::callable)
		} else {
			phase != MAP && (!mapped || phase != CONVERT_DEPTH)
		}
		&& if matches!(
			phase,
			CONVERT_LENGTH
				| SPECIES
				| CONSTRUCT
				| MAP
				| CLASSIFY
				| CLASSIFY_ARRAY
		) {
			is(state.edges[VALUE], Kind::Operand)
		} else {
			state.edges[VALUE] == Id::NONE
		}
		&& heap.get(state.edges[OUTPUT]).is_some_and(|output| {
			output.kind == Kind::ArrayOutput
				&& (output.edges[array_output::RECEIVER] != Id::NONE)
					== (matches!(phase, PRESENT..=WRITE)
						|| matches!(phase, CLASSIFY_ARRAY | CHILD_LENGTH))
				&& (output.edges[array_output::VALUE] != Id::NONE)
					== (phase == WRITE)
				&& (phase != WRITE
					|| output.number(array_output::NEXT) < MAX_LENGTH)
		})
}
