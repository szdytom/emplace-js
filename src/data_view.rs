use crate::buffer::{self, Element};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, evaluation, object};

use crate::object::INTERNAL;
const LENGTH: usize = 0;
const OFFSET: usize = 4;
const AUTO_LENGTH: usize = 8;
const CONSTRUCTOR: u8 = u8::MAX;

const TARGET: usize = 0;
const ARGUMENT: usize = 1;
const ACCESS: usize = 2;
const PHASE: usize = 1;
const TRACK_LENGTH: usize = 2;
const CONVERT_OFFSET: u8 = 0;
const CHECK_OFFSET: u8 = 1;
const CONVERT_SECOND: u8 = 2;
const PREPARE: u8 = 3;
const TRANSFER: u8 = 4;
const POSITION: usize = 8;
const SECOND: usize = 16;
const CAPTURED_LENGTH: usize = 24;

#[derive(Clone, Copy)]
pub(crate) enum Operation {
	Construct,
	Buffer,
	Length,
	Offset,
	Get(Element),
	Set(Element),
	GetBigInt(bool),
	SetBigInt,
}

pub(crate) const METHODS: &[(&str, Operation)] = &[
	("buffer", Operation::Buffer),
	("byteLength", Operation::Length),
	("byteOffset", Operation::Offset),
	("getInt8", Operation::Get(Element::I8)),
	("getUint8", Operation::Get(Element::U8)),
	("getInt16", Operation::Get(Element::I16)),
	("getUint16", Operation::Get(Element::U16)),
	("getInt32", Operation::Get(Element::I32)),
	("getUint32", Operation::Get(Element::U32)),
	("getFloat16", Operation::Get(Element::F16)),
	("getFloat32", Operation::Get(Element::F32)),
	("getFloat64", Operation::Get(Element::F64)),
	("setInt8", Operation::Set(Element::I8)),
	("setUint8", Operation::Set(Element::U8)),
	("setInt16", Operation::Set(Element::I16)),
	("setUint16", Operation::Set(Element::U16)),
	("setInt32", Operation::Set(Element::I32)),
	("setUint32", Operation::Set(Element::U32)),
	("setFloat16", Operation::Set(Element::F16)),
	("setFloat32", Operation::Set(Element::F32)),
	("setFloat64", Operation::Set(Element::F64)),
	("getBigInt64", Operation::GetBigInt(true)),
	("getBigUint64", Operation::GetBigInt(false)),
	("setBigInt64", Operation::SetBigInt),
	("setBigUint64", Operation::SetBigInt),
];

pub(crate) fn signature(method: u8) -> Option<(&'static str, f64)> {
	let (name, operation) = METHODS.get(usize::from(method)).copied()?;
	Some(match operation {
		Operation::Buffer => ("get buffer", 0.0),
		Operation::Length => ("get byteLength", 0.0),
		Operation::Offset => ("get byteOffset", 0.0),
		Operation::Set(_) | Operation::SetBigInt => (name, 2.0),
		_ => (name, 1.0),
	})
}

pub(crate) fn method_operand(method: u8) -> Record {
	let mut value = intrinsic::callable_value(Builtin::DataViewMethod);
	value.data[3] = method;
	value
}

pub(crate) enum Step {
	Convert(Record),
	ConvertBigInt(Record),
	Pending,
	Done(Record),
	RangeError,
	TypeError,
}

pub(crate) fn view(heap: &Heap<'_>, receiver: Record) -> Option<Id> {
	if receiver.data[0] != intrinsic::ORDINARY_OBJECT {
		return None;
	}
	let backing = heap.read(receiver.edges[1]).edges[INTERNAL];
	heap.get(backing)
		.is_some_and(|entry| entry.kind == Kind::DataView)
		.then_some(backing)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	arguments: Id,
	method: Option<u8>,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::DataViewOperation);
	state.data[0] = method.unwrap_or(CONSTRUCTOR);
	state.edges[TARGET] = target;
	state.edges[ARGUMENT] = arguments;
	heap.allocate(state)
}

fn operation(state: Record) -> Operation {
	METHODS
		.get(state.data[0] as usize)
		.map_or(Operation::Construct, |&(_, operation)| operation)
}

fn scalar(value: Value) -> Record {
	let mut result = Record::new(Kind::Operand);
	value.encode(&mut result);
	result
}

fn view_length(heap: &Heap<'_>, view: Record) -> Option<u32> {
	let buffer = heap.read(view.edges[0]);
	if buffer::detached(buffer) {
		return None;
	}
	let available =
		buffer::byte_length(buffer).checked_sub(view.word(OFFSET))?;
	if view.data[AUTO_LENGTH] != 0 {
		Some(available)
	} else {
		let length = view.word(LENGTH);
		(length <= available).then_some(length)
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut state = heap.read(id);
	let numeric = if value.data[0] == intrinsic::BIGINT {
		crate::bigint::to_bits(heap, heap.read(value.edges[1]))
	} else {
		Value::decode(&value).unwrap().numeric().to_bits()
	};
	let next = heap
		.get(state.edges[ARGUMENT])
		.map_or(Id::NONE, |argument| argument.edges[0]);
	if state.data[PHASE] == CONVERT_OFFSET {
		state.set_number(POSITION, numeric);
		state.data[PHASE] = CHECK_OFFSET;
	} else {
		state.set_number(SECOND, numeric);
		state.data[PHASE] = PREPARE;
	}
	state.edges[ARGUMENT] = next;
	heap.write(id, state);
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	new_target: Id,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let operation = operation(state);
	let target = heap.read(state.edges[TARGET]);
	let argument = heap.get(state.edges[ARGUMENT]);
	let value = || argument.unwrap_or_else(|| Record::new(Kind::Operand));
	match operation {
		Operation::Buffer => {
			return Ok(Step::Done(buffer::operand(
				intrinsic::ARRAY_BUFFER,
				target.edges[0],
			)));
		}
		Operation::Length | Operation::Offset => {
			let Some(length) = view_length(heap, target) else {
				return Ok(Step::TypeError);
			};
			let value = if matches!(operation, Operation::Length) {
				length
			} else {
				target.word(OFFSET)
			};
			return Ok(Step::Done(scalar(Value::Number(f64::from(value)))));
		}
		_ => {}
	}
	match state.data[PHASE] {
		CONVERT_SECOND if matches!(operation, Operation::SetBigInt) => {
			Ok(Step::ConvertBigInt(value()))
		}
		CONVERT_OFFSET | CONVERT_SECOND => Ok(Step::Convert(value())),
		CHECK_OFFSET => {
			let Some(position) = crate::coercion::to_index(f64::from_bits(
				state.number(POSITION),
			)) else {
				return Ok(Step::RangeError);
			};
			state.set_number(POSITION, position);
			match operation {
				Operation::Construct => {
					if buffer::detached(target) {
						return Ok(Step::TypeError);
					}
					let length = buffer::byte_length(target);
					state.set_word(CAPTURED_LENGTH, length);
					let length = u64::from(length);
					if position > length {
						return Ok(Step::RangeError);
					}
					if argument.is_none_or(|argument| {
						argument.data[0] == intrinsic::PRIMITIVE
							&& Value::decode(&argument)
								== Some(Value::Undefined)
					}) {
						let track = buffer::resizable(target);
						state.data[TRACK_LENGTH] = u8::from(track);
						let length = if track {
							0.0
						} else {
							(length - position) as f64
						};
						state.set_number(SECOND, length.to_bits());
						state.data[PHASE] = PREPARE;
						state.edges[ARGUMENT] = Id::NONE;
					} else {
						state.data[PHASE] = CONVERT_SECOND;
					}
				}
				Operation::Set(_) | Operation::SetBigInt => {
					state.data[PHASE] = CONVERT_SECOND
				}
				Operation::Get(_) | Operation::GetBigInt(_) => {
					state.data[PHASE] = PREPARE
				}
				_ => unreachable!(),
			}
			heap.write(id, state);
			Ok(Step::Pending)
		}
		PREPARE => {
			let position = state.number(POSITION);
			if matches!(operation, Operation::Construct) {
				let Some(length) = crate::coercion::to_index(f64::from_bits(
					state.number(SECOND),
				)) else {
					return Ok(Step::RangeError);
				};
				if position + length > u64::from(state.word(CAPTURED_LENGTH)) {
					return Ok(Step::RangeError);
				}
				if buffer::detached(target) {
					return Ok(Step::TypeError);
				}
				if position + length > u64::from(buffer::byte_length(target)) {
					return Ok(Step::RangeError);
				}
				let inherited = if new_target == Id::NONE {
					Id::NONE
				} else {
					let value =
						object::constructor_prototype(heap, new_target)?;
					if object::stores_properties(value) {
						value.edges[1]
					} else {
						Id::NONE
					}
				};
				let prototype = if inherited == Id::NONE {
					object::data_view_prototype(heap)?
				} else {
					inherited
				};
				heap.require(2)?;
				let mut view = Record::new(Kind::DataView);
				view.edges[0] = state.edges[TARGET];
				view.set_word(LENGTH, length as u32);
				view.set_word(OFFSET, position as u32);
				view.data[AUTO_LENGTH] = state.data[TRACK_LENGTH];
				let backing = heap.allocate(view)?;
				let object = object::with_prototype(heap, prototype)?;
				let mut record = heap.read(object);
				record.edges[INTERNAL] = backing;
				heap.write(object, record);
				return Ok(Step::Done(object::ordinary(object)));
			}
			let element = match operation {
				Operation::Get(element) | Operation::Set(element) => {
					Some(element)
				}
				Operation::GetBigInt(_) | Operation::SetBigInt => None,
				_ => unreachable!(),
			};
			let Some(length) = view_length(heap, target) else {
				return Ok(Step::TypeError);
			};
			if position + u64::from(element.map_or(8, Element::bytes))
				> u64::from(length)
			{
				return Ok(Step::RangeError);
			}
			let big_endian =
				!argument.is_some_and(|value| evaluation::truthy(heap, &value));
			let position = target.word(OFFSET) + position as u32;
			state.edges[ACCESS] = if let Some(element) = element {
				buffer::start_byte_access(
					heap,
					target.edges[0],
					position,
					element,
					big_endian,
				)?
			} else {
				buffer::start_raw_access(
					heap,
					target.edges[0],
					position,
					big_endian,
				)?
			};
			state.edges[ARGUMENT] = Id::NONE;
			state.data[PHASE] = TRANSFER;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		TRANSFER => match operation {
			Operation::GetBigInt(signed) => {
				let Some(bytes) =
					buffer::access_bytes(heap, state.edges[ACCESS], None)
				else {
					return Ok(Step::Pending);
				};
				let value = crate::bigint::from_bits(
					heap,
					u64::from_le_bytes(bytes),
					signed,
				)?;
				Ok(Step::Done(crate::bigint::operand(value)))
			}
			Operation::SetBigInt => Ok(buffer::access_bytes(
				heap,
				state.edges[ACCESS],
				Some(state.number(SECOND).to_le_bytes()),
			)
			.map_or(Step::Pending, |_| Step::Done(scalar(Value::Undefined)))),
			_ => {
				let write = matches!(operation, Operation::Set(_))
					.then(|| f64::from_bits(state.number(SECOND)));
				Ok(buffer::access(heap, state.edges[ACCESS], write)
					.map_or(Step::Pending, |value| Step::Done(scalar(value))))
			}
		},
		_ => unreachable!(),
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	match record.kind {
		Kind::DataView => {
			record.edges[1..].iter().all(|&edge| edge == Id::NONE)
				&& heap.get(record.edges[0]).is_some_and(|buffer| {
					buffer.kind == Kind::ArrayBuffer
						&& buffer::allocated(buffer)
						&& record.data[AUTO_LENGTH] <= 1
						&& (record.data[AUTO_LENGTH] == 0
							|| buffer::resizable(buffer)
								&& record.word(LENGTH) == 0)
						&& record
							.word(OFFSET)
							.checked_add(record.word(LENGTH))
							.is_some_and(|end| end <= buffer::maximum(buffer))
				})
		}
		Kind::DataViewOperation => {
			let construct = record.data[0] == CONSTRUCTOR;
			let operation = operation(record);
			let phase = record.data[PHASE];
			let transfer = phase == TRANSFER;
			(construct || signature(record.data[0]).is_some())
				&& is(
					record.edges[TARGET],
					if construct {
						Kind::ArrayBuffer
					} else {
						Kind::DataView
					},
				)
				&& (!construct || !transfer)
				&& record.data[TRACK_LENGTH]
					<= u8::from(construct && phase == PREPARE)
				&& phase <= TRANSFER
				&& (phase != CONVERT_SECOND
					|| matches!(
						operation,
						Operation::Construct
							| Operation::Set(_)
							| Operation::SetBigInt
					))
				&& (phase <= CHECK_OFFSET
					|| record.number(POSITION) <= 9_007_199_254_740_991)
				&& (record.edges[ARGUMENT] == Id::NONE
					|| !transfer && is(record.edges[ARGUMENT], Kind::Operand))
				&& if transfer {
					is(record.edges[ACCESS], Kind::ByteAccess)
				} else {
					record.edges[ACCESS] == Id::NONE
				}
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
		}
		_ => unreachable!(),
	}
}
