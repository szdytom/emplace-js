use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, truncated_modulo};

const PAGE: u32 = 32;
const LENGTH: usize = 0;
const OFFSET: usize = 4;
const ELEMENT: usize = 8;
const BIG_ENDIAN: usize = 9;
pub(crate) const PROPERTIES: usize = 2;
const PROTOTYPE: usize = 3;
const CUSTOM_PROTOTYPE: usize = 14;

pub(crate) const ACCESSORS: &[(&str, &str)] = &[
	("byteLength", "get byteLength"),
	("detached", "get detached"),
	("maxByteLength", "get maxByteLength"),
	("resizable", "get resizable"),
];

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Element {
	U8 = 1,
	U8Clamped,
	I8,
	U16,
	I16,
	U32,
	I32,
	F32,
	F64,
	F16,
}

impl Element {
	pub(crate) fn decode(id: u8) -> Option<Self> {
		Some(match id {
			1 => Self::U8,
			2 => Self::U8Clamped,
			3 => Self::I8,
			4 => Self::U16,
			5 => Self::I16,
			6 => Self::U32,
			7 => Self::I32,
			8 => Self::F32,
			9 => Self::F64,
			10 => Self::F16,
			_ => return None,
		})
	}

	pub(crate) fn lookup(name: &[u8]) -> Option<Self> {
		Some(match name {
			b"Uint8Array" => Self::U8,
			b"Uint8ClampedArray" => Self::U8Clamped,
			b"Int8Array" => Self::I8,
			b"Uint16Array" => Self::U16,
			b"Int16Array" => Self::I16,
			b"Uint32Array" => Self::U32,
			b"Int32Array" => Self::I32,
			b"Float32Array" => Self::F32,
			b"Float64Array" => Self::F64,
			b"Float16Array" => Self::F16,
			_ => return None,
		})
	}

	pub(crate) fn bytes(self) -> u32 {
		match self {
			Self::U8 | Self::U8Clamped | Self::I8 => 1,
			Self::U16 | Self::I16 | Self::F16 => 2,
			Self::U32 | Self::I32 | Self::F32 => 4,
			Self::F64 => 8,
		}
	}

	fn read(self, bytes: &[u8]) -> f64 {
		match self {
			Self::U8 | Self::U8Clamped => f64::from(bytes[0]),
			Self::I8 => f64::from(bytes[0] as i8),
			Self::U16 => {
				f64::from(u16::from_le_bytes(bytes.try_into().unwrap()))
			}
			Self::I16 => {
				f64::from(i16::from_le_bytes(bytes.try_into().unwrap()))
			}
			Self::U32 => {
				f64::from(u32::from_le_bytes(bytes.try_into().unwrap()))
			}
			Self::I32 => {
				f64::from(i32::from_le_bytes(bytes.try_into().unwrap()))
			}
			Self::F32 => {
				f64::from(f32::from_le_bytes(bytes.try_into().unwrap()))
			}
			Self::F64 => f64::from_le_bytes(bytes.try_into().unwrap()),
			Self::F16 => {
				from_half(u16::from_le_bytes(bytes.try_into().unwrap()))
			}
		}
	}

	fn write(self, bytes: &mut [u8], value: f64) {
		match self {
			Self::U8 | Self::I8 => bytes[0] = truncated_modulo(value, 8) as u8,
			Self::U8Clamped => {
				let integer = value as u8;
				let fraction = value - f64::from(integer);
				let round =
					fraction > 0.5 || fraction == 0.5 && integer % 2 == 1;
				bytes[0] = integer.saturating_add(u8::from(round));
			}
			Self::U16 | Self::I16 => bytes.copy_from_slice(
				&(truncated_modulo(value, 16) as u16).to_le_bytes(),
			),
			Self::U32 | Self::I32 => bytes
				.copy_from_slice(&truncated_modulo(value, 32).to_le_bytes()),
			Self::F32 => bytes.copy_from_slice(&(value as f32).to_le_bytes()),
			Self::F64 => bytes.copy_from_slice(&value.to_le_bytes()),
			Self::F16 => bytes.copy_from_slice(&to_half(value).to_le_bytes()),
		}
	}
}

pub(crate) fn f16_round(number: f64) -> f64 {
	from_half(to_half(number))
}

fn from_half(bits: u16) -> f64 {
	let mantissa = u32::from(bits & 0x3ff);
	let sign = u32::from(bits & 0x8000) << 16;
	match u32::from((bits >> 10) & 0x1f) {
		0 => {
			let magnitude = f64::from(mantissa) / 16_777_216.0;
			if sign == 0 { magnitude } else { -magnitude }
		}
		31 => f64::from(f32::from_bits(sign | 0x7f80_0000 | (mantissa << 13))),
		exponent => f64::from(f32::from_bits(
			sign | ((exponent + 112) << 23) | (mantissa << 13),
		)),
	}
}

fn to_half(number: f64) -> u16 {
	let bits = number.to_bits();
	let sign = ((bits >> 48) as u16) & 0x8000;
	let mantissa = bits & ((1 << 52) - 1);
	let exponent = ((bits >> 52) & 0x7ff) as i32 - 1023;
	if exponent == 1024 && mantissa != 0 {
		return sign | 0x7e00;
	}
	if exponent > 15 {
		return sign | 0x7c00;
	}
	if exponent < -25 {
		return sign;
	}
	let significant = mantissa | (1 << 52);
	let subnormal = exponent < -14;
	let shift = if subnormal { 28 - exponent } else { 42 };
	let high = significant >> shift;
	let low = significant & ((1 << shift) - 1);
	let halfway = 1 << (shift - 1);
	let round = low > halfway || low == halfway && high & 1 != 0;
	let rounded = high as u16 + u16::from(round);
	if subnormal {
		sign | rounded
	} else {
		sign | ((((exponent + 15) as u16) << 10) + (rounded - 1024))
	}
}

fn to_index(operand: Option<Record>) -> Option<u32> {
	let number = operand
		.as_ref()
		.and_then(Value::decode)
		.map_or(0.0, Value::numeric);
	crate::coercion::to_index(number)
		.and_then(|index| u32::try_from(index).ok())
}

#[derive(Clone, Copy)]
pub(crate) struct View {
	pub buffer: Id,
	pub element: Element,
	pub offset: u32,
	pub length: u32,
}

pub(crate) enum Request {
	Allocate {
		length: u32,
		element: Option<Element>,
	},
	View(View),
	Range,
	Type,
}

pub(crate) fn request(heap: &Heap<'_>, args: Id, element: Element) -> Request {
	let argument = heap.get(args);
	if let Some(first) = argument
		&& first.data[0] == intrinsic::ARRAY_BUFFER
	{
		let buffer = first.edges[1];
		let bytes = heap.read(buffer).word(LENGTH);
		let offset = heap.get(first.edges[0]);
		let Some(byte_offset) = to_index(offset) else {
			return Request::Range;
		};
		let size = element.bytes();
		if byte_offset > bytes || !byte_offset.is_multiple_of(size) {
			return Request::Range;
		}
		let available = bytes - byte_offset;
		let length = offset.and_then(|entry| heap.get(entry.edges[0]));
		let count = if length.is_none_or(|value| {
			value.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&value) == Some(Value::Undefined)
		}) {
			if !available.is_multiple_of(size) {
				return Request::Range;
			}
			available / size
		} else {
			let Some(count) = to_index(length) else {
				return Request::Range;
			};
			if count > available / size {
				return Request::Range;
			}
			count
		};
		return Request::View(View {
			buffer,
			element,
			offset: byte_offset,
			length: count,
		});
	}
	if argument.is_some_and(|value| value.data[0] != intrinsic::PRIMITIVE) {
		return Request::Type;
	}
	let Some(count) = to_index(argument) else {
		return Request::Range;
	};
	match count.checked_mul(element.bytes()) {
		Some(length) => Request::Allocate {
			length,
			element: Some(element),
		},
		None => Request::Range,
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	length: u32,
	element: Option<Element>,
	prototype: Option<Id>,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut buffer = Record::new(Kind::ArrayBuffer);
	buffer.set_word(LENGTH, length);
	if let Some(prototype) = prototype {
		set_prototype(&mut buffer, prototype);
	}
	let mut builder = Record::new(Kind::BufferBuilder);
	builder.edges[0] = heap.allocate(buffer)?;
	builder.data[ELEMENT] = element.map_or(0, |kind| kind as u8);
	builder.set_word(LENGTH, length.div_ceil(PAGE));
	heap.allocate(builder)
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut builder = heap.read(id);
	let buffer_id = builder.edges[0];
	let mut buffer = heap.read(buffer_id);
	let remaining = builder.word(LENGTH);
	if remaining == 0 {
		let result =
			if let Some(element) = Element::decode(builder.data[ELEMENT]) {
				create_view(
					heap,
					View {
						buffer: buffer_id,
						element,
						offset: 0,
						length: buffer.word(LENGTH) / element.bytes(),
					},
				)?
			} else {
				operand(intrinsic::ARRAY_BUFFER, buffer_id)
			};
		return Ok(Some(result));
	}
	let page = heap.allocate(Record::new(Kind::Bytes))?;
	if let Some(mut previous) = heap.get(buffer.edges[1]) {
		previous.edges[0] = page;
		heap.write(buffer.edges[1], previous);
	} else {
		buffer.edges[0] = page;
	}
	buffer.edges[1] = page;
	buffer.set_word(4, buffer.word(4) + 1);
	heap.write(buffer_id, buffer);
	builder.set_word(LENGTH, remaining - 1);
	heap.write(id, builder);
	Ok(None)
}

pub(crate) fn create_view(
	heap: &mut Heap<'_>,
	view: View,
) -> Result<Record, MemoryError> {
	let mut record = Record::new(Kind::TypedArray);
	record.edges[0] = view.buffer;
	record.set_word(LENGTH, view.length);
	record.set_word(OFFSET, view.offset);
	record.data[ELEMENT] = view.element as u8;
	heap.allocate(record)
		.map(|id| operand(intrinsic::TYPED_ARRAY, id))
}

pub(crate) fn operand(tag: u8, id: Id) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.data[0] = tag;
	value.edges[1] = id;
	value
}

pub(crate) fn element_count(view: Record) -> u32 {
	view.word(LENGTH)
}

pub(crate) fn byte_length(buffer: Record) -> u32 {
	buffer.word(LENGTH)
}

pub(crate) fn fixed_property(buffer: Record, accessor: u8) -> Value {
	match accessor {
		0 | 2 => Value::Number(f64::from(byte_length(buffer))),
		1 | 3 => Value::Boolean(false),
		_ => unreachable!(),
	}
}

pub(crate) fn prototype_override(buffer: Record) -> Option<Id> {
	(buffer.data[CUSTOM_PROTOTYPE] != 0).then_some(buffer.edges[PROTOTYPE])
}

pub(crate) fn set_prototype(buffer: &mut Record, prototype: Id) {
	buffer.data[CUSTOM_PROTOTYPE] = 1;
	buffer.edges[PROTOTYPE] = prototype;
}

pub(crate) fn allocated(buffer: Record) -> bool {
	buffer.word(4) == byte_length(buffer).div_ceil(PAGE)
}

pub(crate) fn object_tag(heap: &Heap<'_>, id: Id) -> &'static str {
	match Element::decode(heap.read(id).data[ELEMENT]).unwrap() {
		Element::U8 => "[object Uint8Array]",
		Element::U8Clamped => "[object Uint8ClampedArray]",
		Element::I8 => "[object Int8Array]",
		Element::U16 => "[object Uint16Array]",
		Element::I16 => "[object Int16Array]",
		Element::U32 => "[object Uint32Array]",
		Element::I32 => "[object Int32Array]",
		Element::F32 => "[object Float32Array]",
		Element::F64 => "[object Float64Array]",
		Element::F16 => "[object Float16Array]",
	}
}

pub(crate) fn property(heap: &Heap<'_>, owner: Record, name: &[u8]) -> Record {
	let record = heap.read(owner.edges[1]);
	if record.kind == Kind::TypedArray && name == b"buffer" {
		return operand(intrinsic::ARRAY_BUFFER, record.edges[0]);
	}
	if record.kind == Kind::TypedArray && name == b"values" {
		return intrinsic::callable_value(intrinsic::Builtin::TypedArrayValues);
	}
	let number = match (record.kind, name) {
		(Kind::TypedArray, b"length") => Some(record.word(LENGTH)),
		(Kind::TypedArray, b"byteOffset") => Some(record.word(OFFSET)),
		(Kind::TypedArray, b"byteLength") => Some(
			record.word(LENGTH)
				* Element::decode(record.data[ELEMENT]).unwrap().bytes(),
		),
		_ => None,
	};
	let mut value = Record::new(Kind::Operand);
	if let Some(number) = number {
		Value::Number(f64::from(number)).encode(&mut value);
	}
	value
}

pub(crate) fn start_access(
	heap: &mut Heap<'_>,
	object: Id,
	index: Record,
) -> Result<Id, MemoryError> {
	let view = heap.read(object);
	let Some(index) = crate::text::index_key(heap, index)
		.filter(|&index| index < view.word(LENGTH))
	else {
		return Ok(Id::NONE);
	};
	let element = Element::decode(view.data[ELEMENT]).unwrap();
	let position = view.word(OFFSET) + element.bytes() * index;
	start_byte_access(heap, view.edges[0], position, element, false)
}

pub(crate) fn start_byte_access(
	heap: &mut Heap<'_>,
	buffer: Id,
	position: u32,
	element: Element,
	big_endian: bool,
) -> Result<Id, MemoryError> {
	let buffer = heap.read(buffer);
	let mut access = Record::new(Kind::ByteAccess);
	access.edges[0] = buffer.edges[0];
	access.set_word(0, position / PAGE);
	access.set_word(4, position % PAGE);
	access.data[ELEMENT] = element as u8;
	access.data[BIG_ENDIAN] = u8::from(big_endian);
	heap.allocate(access)
}

pub(crate) fn access(
	heap: &mut Heap<'_>,
	id: Id,
	write: Option<f64>,
) -> Option<Value> {
	let mut access = heap.read(id);
	let page_id = access.edges[0];
	let mut page = heap.read(page_id);
	let remaining = access.word(0);
	if remaining != 0 {
		access.set_word(0, remaining - 1);
		access.edges[0] = page.edges[0];
		heap.write(id, access);
		return None;
	}
	let element = Element::decode(access.data[ELEMENT]).unwrap();
	let offset = access.word(4) as usize;
	let mut bytes = [0; 8];
	let bytes = &mut bytes[..element.bytes() as usize];
	let first = bytes.len().min(PAGE as usize - offset);
	let (head, tail) = bytes.split_at_mut(first);
	let second = (!tail.is_empty()).then(|| heap.read(page.edges[0]));
	if let Some(write) = write {
		element.write(bytes, write);
		if access.data[BIG_ENDIAN] != 0 {
			bytes.reverse();
		}
		let (head, tail) = bytes.split_at(first);
		page.data[offset..offset + first].copy_from_slice(head);
		heap.write(page_id, page);
		if let Some(mut second) = second {
			second.data[..tail.len()].copy_from_slice(tail);
			heap.write(page.edges[0], second);
		}
		Some(Value::Undefined)
	} else {
		head.copy_from_slice(&page.data[offset..offset + first]);
		if let Some(second) = second {
			tail.copy_from_slice(&second.data[..tail.len()]);
		}
		if access.data[BIG_ENDIAN] != 0 {
			bytes.reverse();
		}
		Some(Value::Number(element.read(bytes)))
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::ArrayBuffer => {
			let count = record.word(4);
			if count > record.word(LENGTH).div_ceil(PAGE) || count > heap.end()
			{
				return false;
			}
			let mut next = record.edges[0];
			let mut last = Id::NONE;
			for _ in 0..count {
				let Some(page) =
					heap.get(next).filter(|page| page.kind == Kind::Bytes)
				else {
					return false;
				};
				last = next;
				next = page.edges[0];
			}
			next == Id::NONE
				&& last == record.edges[1]
				&& optional(record.edges[PROPERTIES], Kind::Property)
				&& record.data[CUSTOM_PROTOTYPE] <= 1
				&& (record.edges[PROTOTYPE] == Id::NONE
					|| record.data[CUSTOM_PROTOTYPE] != 0
						&& crate::object::property_owner(
							heap,
							record.edges[PROTOTYPE],
						))
				&& record.edges[4] == Id::NONE
				&& record.data[crate::object::NON_EXTENSIBLE] <= 1
		}
		Kind::Bytes => optional(record.edges[0], Kind::Bytes),
		Kind::BufferBuilder => {
			is(record.edges[0], Kind::ArrayBuffer)
				&& (record.data[ELEMENT] == 0
					|| Element::decode(record.data[ELEMENT]).is_some())
		}
		Kind::TypedArray => match (
			heap.get(record.edges[0]),
			Element::decode(record.data[ELEMENT]),
		) {
			(Some(buffer), Some(element)) => {
				buffer.kind == Kind::ArrayBuffer
					&& allocated(buffer)
					&& record.word(OFFSET).is_multiple_of(element.bytes())
					&& record
						.word(LENGTH)
						.checked_mul(element.bytes())
						.and_then(|bytes| {
							bytes.checked_add(record.word(OFFSET))
						})
						.is_some_and(|end| end <= buffer.word(LENGTH))
			}
			_ => false,
		},
		Kind::ByteAccess => {
			is(record.edges[0], Kind::Bytes)
				&& record.data[BIG_ENDIAN] <= 1
				&& record.word(4) < PAGE
				&& Element::decode(record.data[ELEMENT]).is_some_and(
					|element| {
						record.word(0) != 0
							|| record.word(4) + element.bytes() <= PAGE
							|| is(
								heap.read(record.edges[0]).edges[0],
								Kind::Bytes,
							)
					},
				)
		}
		_ => unreachable!(),
	}
}
