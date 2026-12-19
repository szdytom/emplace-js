use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, truncated_modulo};

pub(crate) const PAGE: u32 = 32;
const LENGTH: usize = 0;
const OFFSET: usize = 4;
const ELEMENT: usize = 8;
const BIG_ENDIAN: usize = 9;
const ACCESS_DONE: usize = 16;
const RAW_64: u8 = 0;
const AUTO_LENGTH: usize = 9;
const VIEW_NULL_PROTOTYPE: usize = 10;
pub(crate) const VIEW_PROPERTIES: usize = 1;
const VIEW_PROTOTYPE: usize = 2;
pub(crate) const PROPERTIES: usize = 2;
const PROTOTYPE: usize = 3;
const CUSTOM_PROTOTYPE: usize = 14;
const MAXIMUM: usize = 8;
const RESIZABLE: usize = 12;
const DETACHED: usize = 13;
const CACHED_PAGE: usize = 4;
const PAGE_INDEX: usize = 16;
const RESIZE_BUFFER: usize = 0;
const RESIZE_FIRST: usize = 1;
const RESIZE_LAST: usize = 2;
const RESIZE_LENGTH: usize = 4;
const RESIZE_REMAINING: usize = 8;
const GROW: u8 = 0;
const SHRINK: u8 = 1;
const RESIZE_DONE: u8 = 2;
const TRANSFER_SOURCE: usize = 0;
const TRANSFER_BUILDER: usize = 1;
const TRANSFER_FROM: usize = 2;
const TRANSFER_TO: usize = 3;
const TRANSFER_RESULT: usize = 4;
const TRANSFER_REMAINING: usize = 4;
const TRANSFER_ALLOCATE: u8 = 0;
const TRANSFER_COPY: u8 = 1;
const TRANSFER_DONE: u8 = 2;

pub(crate) const ACCESSORS: &[(&str, &str)] = &[
	("byteLength", "get byteLength"),
	("detached", "get detached"),
	("maxByteLength", "get maxByteLength"),
	("resizable", "get resizable"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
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
	BigI64,
	BigU64,
}

impl Element {
	const NAMES: [&str; 12] = [
		"Uint8Array",
		"Uint8ClampedArray",
		"Int8Array",
		"Uint16Array",
		"Int16Array",
		"Uint32Array",
		"Int32Array",
		"Float32Array",
		"Float64Array",
		"Float16Array",
		"BigInt64Array",
		"BigUint64Array",
	];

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
			11 => Self::BigI64,
			12 => Self::BigU64,
			_ => return None,
		})
	}

	pub(crate) fn lookup(name: &[u8]) -> Option<Self> {
		let index = Self::NAMES
			.iter()
			.position(|entry| entry.as_bytes() == name)?;
		Self::decode((index + 1) as u8)
	}

	pub(crate) fn name(self) -> &'static str {
		Self::NAMES[self as usize - 1]
	}

	pub(crate) fn bytes(self) -> u32 {
		match self {
			Self::U8 | Self::U8Clamped | Self::I8 => 1,
			Self::U16 | Self::I16 | Self::F16 => 2,
			Self::U32 | Self::I32 | Self::F32 => 4,
			Self::F64 | Self::BigI64 | Self::BigU64 => 8,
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
			Self::BigI64 | Self::BigU64 => unreachable!(),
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
			Self::BigI64 | Self::BigU64 => unreachable!(),
		}
	}

	pub(crate) fn uses_bigint(self) -> bool {
		matches!(self, Self::BigI64 | Self::BigU64)
	}

	fn read_bits(self, bytes: &[u8]) -> u64 {
		if self.uses_bigint() {
			u64::from_le_bytes(bytes.try_into().unwrap())
		} else {
			self.read(bytes).to_bits()
		}
	}

	fn write_bits(self, bytes: &mut [u8], bits: u64) {
		if self.uses_bigint() {
			bytes.copy_from_slice(&bits.to_le_bytes());
		} else {
			self.write(bytes, f64::from_bits(bits));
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

#[derive(Clone, Copy)]
pub(crate) struct View {
	pub buffer: Id,
	pub element: Element,
	pub offset: u32,
	pub length: Option<u32>,
}

pub(crate) enum Request {
	Allocate {
		length: u32,
		element: Option<Element>,
		maximum: Option<u32>,
	},
	View(View),
	Range,
	Type,
}

pub(crate) fn request_view(
	heap: &Heap<'_>,
	buffer: Id,
	element: Element,
	offset: u64,
	length: Option<u64>,
) -> Request {
	let backing = heap.read(buffer);
	if detached(backing) {
		return Request::Type;
	}
	let Some(available) = u64::from(byte_length(backing)).checked_sub(offset)
	else {
		return Request::Range;
	};
	let size = u64::from(element.bytes());
	let length = match length {
		Some(count) if count <= available / size => Some(count as u32),
		Some(_) => return Request::Range,
		None if resizable(backing) => None,
		None if !available.is_multiple_of(size) => return Request::Range,
		None => Some((available / size) as u32),
	};
	Request::View(View {
		buffer,
		element,
		offset: offset as u32,
		length,
	})
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	length: u32,
	element: Option<Element>,
	prototype: Option<Id>,
	maximum: Option<u32>,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut buffer = Record::new(Kind::ArrayBuffer);
	buffer.set_word(LENGTH, length);
	buffer.set_word(MAXIMUM, maximum.unwrap_or(length));
	buffer.data[RESIZABLE] = u8::from(maximum.is_some());
	let mut builder = Record::new(Kind::BufferBuilder);
	if element.is_some() {
		builder.edges[1] = prototype.unwrap_or(Id::NONE);
	} else if let Some(prototype) = prototype {
		set_prototype(&mut buffer, prototype);
	}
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
						length: Some(buffer.word(LENGTH) / element.bytes()),
					},
					(builder.edges[1] != Id::NONE).then_some(builder.edges[1]),
				)?
			} else {
				operand(intrinsic::ARRAY_BUFFER, buffer_id)
			};
		return Ok(Some(result));
	}
	(buffer.edges[0], buffer.edges[1]) =
		append_zero_page(heap, buffer.edges[0], buffer.edges[1])?;
	buffer.set_word(4, buffer.word(4) + 1);
	heap.write(buffer_id, buffer);
	builder.set_word(LENGTH, remaining - 1);
	heap.write(id, builder);
	Ok(None)
}

fn append_zero_page(
	heap: &mut Heap<'_>,
	first: Id,
	last: Id,
) -> Result<(Id, Id), MemoryError> {
	let mut page = Record::new(Kind::Bytes);
	page.edges[1] = last;
	let page = heap.allocate(page)?;
	if let Some(mut previous) = heap.get(last) {
		previous.edges[0] = page;
		heap.write(last, previous);
		Ok((first, page))
	} else {
		Ok((page, page))
	}
}

pub(crate) fn start_resize(
	heap: &mut Heap<'_>,
	id: Id,
	length: u32,
) -> Result<Id, MemoryError> {
	let target = heap.read(id);
	let pages = length.div_ceil(PAGE);
	let old_pages = target.word(4);
	let mut resize = Record::new(Kind::BufferResize);
	resize.edges[RESIZE_BUFFER] = id;
	resize.set_word(RESIZE_LENGTH, length);
	if length >= byte_length(target) {
		resize.set_word(RESIZE_REMAINING, pages - old_pages);
	} else {
		resize.data[0] = SHRINK;
		if pages != 0 {
			if pages == old_pages {
				resize.edges[RESIZE_FIRST] = target.edges[1];
			} else {
				resize.edges[RESIZE_FIRST] = target.edges[0];
				resize.set_word(RESIZE_REMAINING, pages - 1);
			}
		}
	}
	heap.allocate(resize)
}

pub(crate) fn resize_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<bool, MemoryError> {
	let mut resize = heap.read(id);
	if resize.data[0] == RESIZE_DONE {
		return Ok(true);
	}
	let target = resize.edges[RESIZE_BUFFER];
	let mut buffer = heap.read(target);
	let length = resize.word(RESIZE_LENGTH);
	let remaining = resize.word(RESIZE_REMAINING);
	let first = resize.edges[RESIZE_FIRST];
	let last = resize.edges[RESIZE_LAST];
	match (resize.data[0], remaining) {
		(GROW, 0) => {
			if first != Id::NONE {
				if let Some(mut previous) = heap.get(buffer.edges[1]) {
					previous.edges[0] = first;
					heap.write(buffer.edges[1], previous);
					let mut new_head = heap.read(first);
					new_head.edges[1] = buffer.edges[1];
					heap.write(first, new_head);
				} else {
					buffer.edges[0] = first;
				}
				buffer.edges[1] = last;
			}
		}
		(GROW, _) => {
			(resize.edges[RESIZE_FIRST], resize.edges[RESIZE_LAST]) =
				append_zero_page(heap, first, last)?;
			resize.set_word(RESIZE_REMAINING, remaining - 1);
			heap.write(id, resize);
			return Ok(false);
		}
		(SHRINK, 0) => {
			if let Some(mut page) = heap.get(first) {
				let remainder = (length % PAGE) as usize;
				if remainder != 0 {
					page.data[remainder..PAGE as usize].fill(0);
				}
				if let Some(mut discarded) = heap.get(page.edges[0]) {
					discarded.edges[1] = Id::NONE;
					heap.write(page.edges[0], discarded);
				}
				page.edges[0] = Id::NONE;
				heap.write(first, page);
			} else {
				buffer.edges[0] = Id::NONE;
			}
			buffer.edges[1] = first;
		}
		(SHRINK, _) => {
			resize.edges[RESIZE_FIRST] = heap.read(first).edges[0];
			resize.set_word(RESIZE_REMAINING, remaining - 1);
			heap.write(id, resize);
			return Ok(false);
		}
		_ => unreachable!(),
	}
	buffer.set_word(LENGTH, length);
	buffer.set_word(4, length.div_ceil(PAGE));
	clear_cursor(&mut buffer);
	heap.write(target, buffer);
	let mut finished = Record::new(Kind::BufferResize);
	finished.data[0] = RESIZE_DONE;
	heap.write(id, finished);
	Ok(true)
}

pub(crate) fn start_transfer(
	heap: &mut Heap<'_>,
	source: Id,
	length: u32,
	maximum: Option<u32>,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut state = Record::new(Kind::BufferTransfer);
	state.edges[TRANSFER_SOURCE] = source;
	state.edges[TRANSFER_BUILDER] = start(heap, length, None, None, maximum)?;
	heap.allocate(state)
}

pub(crate) fn transfer_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut transfer = heap.read(id);
	let source_id = transfer.edges[TRANSFER_SOURCE];
	match transfer.data[0] {
		TRANSFER_ALLOCATE => {
			let source = heap.read(source_id);
			let builder = transfer.edges[TRANSFER_BUILDER];
			let target_id = heap.read(builder).edges[0];
			let mut target = heap.read(target_id);
			if byte_length(source) == byte_length(target) {
				target.edges[..2].copy_from_slice(&source.edges[..2]);
				target.set_word(4, source.word(4));
				heap.write(target_id, target);
				return Ok(Some(finish_transfer(
					heap, id, source_id, target_id,
				)));
			}
			if step(heap, builder)?.is_none() {
				return Ok(None);
			}
			let target = heap.read(target_id);
			let copy = byte_length(source).min(byte_length(target));
			transfer.edges[TRANSFER_BUILDER] = Id::NONE;
			transfer.edges[TRANSFER_RESULT] = target_id;
			if copy != 0 {
				transfer.edges[TRANSFER_FROM] = source.edges[0];
				transfer.edges[TRANSFER_TO] = target.edges[0];
			}
			transfer.set_word(TRANSFER_REMAINING, copy);
			transfer.data[0] = TRANSFER_COPY;
			heap.write(id, transfer);
			Ok(None)
		}
		TRANSFER_COPY => {
			let remaining = transfer.word(TRANSFER_REMAINING);
			let target_id = transfer.edges[TRANSFER_RESULT];
			if remaining == 0 {
				return Ok(Some(finish_transfer(
					heap, id, source_id, target_id,
				)));
			}
			let from = heap.read(transfer.edges[TRANSFER_FROM]);
			let to_id = transfer.edges[TRANSFER_TO];
			let mut to = heap.read(to_id);
			let length = remaining.min(PAGE) as usize;
			to.data[..length].copy_from_slice(&from.data[..length]);
			heap.write(to_id, to);
			let remaining = remaining - length as u32;
			transfer.edges[TRANSFER_FROM] = if remaining == 0 {
				Id::NONE
			} else {
				from.edges[0]
			};
			transfer.edges[TRANSFER_TO] = if remaining == 0 {
				Id::NONE
			} else {
				to.edges[0]
			};
			transfer.set_word(TRANSFER_REMAINING, remaining);
			heap.write(id, transfer);
			Ok(None)
		}
		TRANSFER_DONE => Ok(Some(operand(
			intrinsic::ARRAY_BUFFER,
			transfer.edges[TRANSFER_RESULT],
		))),
		_ => unreachable!(),
	}
}

fn finish_transfer(
	heap: &mut Heap<'_>,
	id: Id,
	source_id: Id,
	target_id: Id,
) -> Record {
	let mut source = heap.read(source_id);
	clear_cursor(&mut source);
	source.edges[..2].fill(Id::NONE);
	source.set_word(LENGTH, 0);
	source.set_word(4, 0);
	source.data[DETACHED] = 1;
	heap.write(source_id, source);
	let mut complete = Record::new(Kind::BufferTransfer);
	complete.data[0] = TRANSFER_DONE;
	complete.edges[TRANSFER_RESULT] = target_id;
	heap.write(id, complete);
	operand(intrinsic::ARRAY_BUFFER, target_id)
}

pub(crate) fn create_view(
	heap: &mut Heap<'_>,
	view: View,
	prototype: Option<Id>,
) -> Result<Record, MemoryError> {
	let prototype = match prototype {
		Some(id) => id,
		None => {
			let constructor =
				crate::typed_array::constructor(heap, Some(view.element))?;
			crate::object::builtin_instance_prototype(heap, constructor)
		}
	};
	let mut record = Record::new(Kind::TypedArray);
	record.edges[0] = view.buffer;
	record.edges[VIEW_PROTOTYPE] = prototype;
	record.set_word(LENGTH, view.length.unwrap_or(0));
	record.set_word(OFFSET, view.offset);
	record.data[ELEMENT] = view.element as u8;
	record.data[AUTO_LENGTH] = u8::from(view.length.is_none());
	heap.allocate(record)
		.map(|id| operand(intrinsic::TYPED_ARRAY, id))
}

pub(crate) fn operand(tag: u8, id: Id) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.data[0] = tag;
	value.edges[1] = id;
	value
}

fn view_count(heap: &Heap<'_>, view: Record) -> Option<u32> {
	let buffer = heap.read(view.edges[0]);
	if detached(buffer) {
		return None;
	}
	view_count_at(view, byte_length(buffer))
}

fn view_count_at(view: Record, bytes: u32) -> Option<u32> {
	let element = Element::decode(view.data[ELEMENT]).unwrap();
	let available = bytes.checked_sub(view.word(OFFSET))? / element.bytes();
	if view.data[AUTO_LENGTH] != 0 {
		Some(available)
	} else {
		let count = view.word(LENGTH);
		(count <= available).then_some(count)
	}
}

pub(crate) fn element_count(heap: &Heap<'_>, view: Record) -> u32 {
	view_count(heap, view).unwrap_or(0)
}

pub(crate) fn element_type(view: Record) -> Element {
	Element::decode(view.data[ELEMENT]).unwrap()
}

pub(crate) fn view_offset(heap: &Heap<'_>, view: Record) -> u32 {
	view_count(heap, view).map_or(0, |_| view.word(OFFSET))
}

pub(crate) fn view_length_tracking(view: Record) -> bool {
	view.data[AUTO_LENGTH] != 0
}

pub(crate) fn view_byte_offset(view: Record) -> u32 {
	view.word(OFFSET)
}

pub(crate) struct PagePosition {
	pub(crate) page: Id,
	pub(crate) offset: u8,
}

impl PagePosition {
	fn advance(&mut self, length: u32, next: Id) {
		let offset = u32::from(self.offset) + length;
		if offset == PAGE {
			self.page = next;
		}
		self.offset = (offset % PAGE) as u8;
	}

	fn range(&self, length: u32) -> core::ops::Range<usize> {
		let start = usize::from(self.offset);
		start..start + length as usize
	}

	fn retreat(
		&mut self,
		length: u32,
		previous: Id,
	) -> core::ops::Range<usize> {
		let end = u32::from(self.offset);
		let start = end - length;
		self.offset = if start == 0 {
			self.page = previous;
			PAGE as u8
		} else {
			start as u8
		};
		start as usize..end as usize
	}
}

pub(crate) fn copy_span(
	heap: &mut Heap<'_>,
	from: &mut PagePosition,
	to: &mut PagePosition,
	length: u32,
) -> u32 {
	let source = heap.read(from.page);
	let mut target = heap.read(to.page);
	let count = length
		.min(PAGE - u32::from(from.offset))
		.min(PAGE - u32::from(to.offset));
	target.data[to.range(count)]
		.copy_from_slice(&source.data[from.range(count)]);
	heap.write(to.page, target);
	from.advance(count, source.edges[0]);
	to.advance(count, target.edges[0]);
	count
}

pub(crate) fn copy_span_backward(
	heap: &mut Heap<'_>,
	from: &mut PagePosition,
	to: &mut PagePosition,
	length: u32,
) -> u32 {
	let source = heap.read(from.page);
	let target_id = to.page;
	let mut target = heap.read(target_id);
	let count = length.min(u32::from(from.offset)).min(u32::from(to.offset));
	let source_range = from.retreat(count, source.edges[1]);
	let target_range = to.retreat(count, target.edges[1]);
	target.data[target_range].copy_from_slice(&source.data[source_range]);
	heap.write(target_id, target);
	count
}

fn read_page_element(
	heap: &Heap<'_>,
	position: &mut PagePosition,
	element: Element,
) -> u64 {
	let page = heap.read(position.page);
	let value = element.read_bits(&page.data[position.range(element.bytes())]);
	position.advance(element.bytes(), page.edges[0]);
	value
}

pub(crate) fn write_page_element(
	heap: &mut Heap<'_>,
	position: &mut PagePosition,
	element: Element,
	bits: u64,
) {
	let mut page = heap.read(position.page);
	element.write_bits(&mut page.data[position.range(element.bytes())], bits);
	heap.write(position.page, page);
	position.advance(element.bytes(), page.edges[0]);
}

pub(crate) fn copy_elements(
	heap: &mut Heap<'_>,
	from: &mut PagePosition,
	to: &mut PagePosition,
	source: Element,
	target: Element,
	count: u32,
) -> u32 {
	if source == target || source.uses_bigint() && target.uses_bigint() {
		copy_span(heap, from, to, count * source.bytes()) / source.bytes()
	} else {
		let bits = read_page_element(heap, from, source);
		write_page_element(heap, to, target, bits);
		1
	}
}

pub(crate) fn fill_page(
	heap: &mut Heap<'_>,
	position: &mut PagePosition,
	element: Element,
	bits: u64,
	count: u32,
) -> u32 {
	let width = element.bytes();
	let count = count.min((PAGE - u32::from(position.offset)) / width);
	let length = count * width;
	let mut encoded = [0; 8];
	let encoded = &mut encoded[..width as usize];
	element.write_bits(encoded, bits);
	let mut page = heap.read(position.page);
	for destination in
		page.data[position.range(length)].chunks_exact_mut(width as usize)
	{
		destination.copy_from_slice(encoded);
	}
	heap.write(position.page, page);
	position.advance(length, page.edges[0]);
	count
}

pub(crate) fn valid_page_offset(view: Record, offset: u8) -> bool {
	let offset = u32::from(offset);
	Element::decode(view.data[ELEMENT]).is_some_and(|element| {
		offset < PAGE && offset.is_multiple_of(element.bytes())
	})
}

pub(crate) fn view_prototype(view: Record) -> Id {
	view.edges[VIEW_PROTOTYPE]
}

pub(crate) fn set_view_prototype(view: &mut Record, prototype: Id) {
	view.data[VIEW_NULL_PROTOTYPE] = u8::from(prototype == Id::NONE);
	view.edges[VIEW_PROTOTYPE] = prototype;
}

pub(crate) fn max_element_count(heap: &Heap<'_>, view: Record) -> u32 {
	view_count_at(view, maximum(heap.read(view.edges[0]))).unwrap_or(0)
}

pub(crate) fn view_in_bounds(heap: &Heap<'_>, view: Record) -> bool {
	view_count(heap, view).is_some()
}

pub(crate) fn byte_length(buffer: Record) -> u32 {
	buffer.word(LENGTH)
}

pub(crate) fn accessor(buffer: Record, accessor: u8) -> Value {
	match accessor {
		0 => Value::Number(f64::from(byte_length(buffer))),
		1 => Value::Boolean(detached(buffer)),
		2 => Value::Number(f64::from(if detached(buffer) {
			0
		} else {
			maximum(buffer)
		})),
		3 => Value::Boolean(resizable(buffer)),
		_ => unreachable!(),
	}
}

pub(crate) fn maximum(buffer: Record) -> u32 {
	buffer.word(MAXIMUM)
}

pub(crate) fn resizable(buffer: Record) -> bool {
	buffer.data[RESIZABLE] != 0
}

pub(crate) fn detached(buffer: Record) -> bool {
	buffer.data[DETACHED] != 0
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

pub(crate) fn start_access(
	heap: &mut Heap<'_>,
	object: Id,
	index: Record,
) -> Result<Id, MemoryError> {
	let view = heap.read(object);
	let Some(index) = crate::text::index_key(heap, index)
		.filter(|&index| index < element_count(heap, view))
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
	start_access_kind(heap, buffer, position, element as u8, big_endian)
}

pub(crate) fn start_raw_access(
	heap: &mut Heap<'_>,
	buffer: Id,
	position: u32,
	big_endian: bool,
) -> Result<Id, MemoryError> {
	start_access_kind(heap, buffer, position, RAW_64, big_endian)
}

// The cursor only points into the current page list and is omitted from snapshots.
pub(crate) fn clear_cursor(owner: &mut Record) {
	owner.edges[CACHED_PAGE] = Id::NONE;
	owner.set_word(PAGE_INDEX, 0);
}

fn start_access_kind(
	heap: &mut Heap<'_>,
	buffer: Id,
	position: u32,
	kind: u8,
	big_endian: bool,
) -> Result<Id, MemoryError> {
	let mut owner = heap.read(buffer);
	let target = position / PAGE;
	let cached = owner.edges[CACHED_PAGE];
	let (mut index, mut page) =
		if cached != Id::NONE && owner.word(PAGE_INDEX) <= target {
			(owner.word(PAGE_INDEX), cached)
		} else {
			(0, owner.edges[0])
		};
	if index < target {
		page = heap.read(page).edges[0];
		index += 1;
		owner.edges[CACHED_PAGE] = page;
		owner.set_word(PAGE_INDEX, index);
		heap.write(buffer, owner);
	}
	let mut access = Record::new(Kind::ByteAccess);
	access.edges[0] = page;
	access.set_word(0, target - index);
	access.set_word(4, position % PAGE);
	access.data[ELEMENT] = kind;
	access.data[BIG_ENDIAN] = u8::from(big_endian);
	heap.allocate(access)
}

pub(crate) fn access(
	heap: &mut Heap<'_>,
	id: Id,
	write: Option<f64>,
) -> Option<Value> {
	let element = Element::decode(heap.read(id).data[ELEMENT])
		.filter(|element| !element.uses_bigint())
		.unwrap_or(Element::F64);
	let width = element.bytes() as usize;
	let write = write.map(|number| {
		let mut bytes = [0; 8];
		element.write(&mut bytes[..width], number);
		bytes
	});
	let bits = access_bytes(heap, id, write)?;
	Some(if write.is_some() {
		Value::Undefined
	} else {
		Value::Number(element.read(&bits[..width]))
	})
}

pub(crate) fn converted_bits(heap: &Heap<'_>, value: Record) -> u64 {
	if value.data[0] == intrinsic::BIGINT {
		crate::bigint::to_bits(heap, heap.read(value.edges[1]))
	} else {
		Value::decode(&value).unwrap().numeric().to_bits()
	}
}

pub(crate) fn access_element(
	heap: &mut Heap<'_>,
	id: Id,
	write: Option<u64>,
) -> Result<Option<Record>, MemoryError> {
	let mode = Element::decode(heap.read(id).data[ELEMENT]);
	if let Some(element) = mode.filter(|element| element.uses_bigint()) {
		let Some(bytes) = access_bytes(heap, id, write.map(u64::to_le_bytes))
		else {
			return Ok(None);
		};
		if write.is_some() {
			return Ok(Some(Record::new(Kind::Operand)));
		}
		let bits = u64::from_le_bytes(bytes);
		let value =
			crate::bigint::from_bits(heap, bits, element == Element::BigI64)?;
		Ok(Some(crate::bigint::operand(value)))
	} else {
		Ok(access(heap, id, write.map(f64::from_bits)).map(|value| {
			let mut result = Record::new(Kind::Operand);
			value.encode(&mut result);
			result
		}))
	}
}

fn access_width(kind: u8) -> Option<u32> {
	match kind {
		RAW_64 => Some(8),
		_ => Element::decode(kind).map(Element::bytes),
	}
}

pub(crate) fn access_bytes(
	heap: &mut Heap<'_>,
	id: Id,
	write: Option<[u8; 8]>,
) -> Option<[u8; 8]> {
	let mut access = heap.read(id);
	if access.data[ACCESS_DONE] != 0 {
		return Some(access.data[..8].try_into().unwrap());
	}
	let page_id = access.edges[0];
	let mut page = heap.read(page_id);
	let remaining = access.word(0);
	if remaining != 0 {
		access.set_word(0, remaining - 1);
		access.edges[0] = page.edges[0];
		heap.write(id, access);
		return None;
	}
	let width = access_width(access.data[ELEMENT]).unwrap() as usize;
	let offset = access.word(4) as usize;
	let mut bits = write.unwrap_or([0; 8]);
	let bytes = &mut bits[..width];
	let first = bytes.len().min(PAGE as usize - offset);
	let (head, tail) = bytes.split_at_mut(first);
	let second = (!tail.is_empty()).then(|| heap.read(page.edges[0]));
	if write.is_some() {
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
	} else {
		head.copy_from_slice(&page.data[offset..offset + first]);
		if let Some(second) = second {
			tail.copy_from_slice(&second.data[..tail.len()]);
		}
		if access.data[BIG_ENDIAN] != 0 {
			bytes.reverse();
		}
	}
	let mut finished = Record::new(Kind::ByteAccess);
	finished.data[..8].copy_from_slice(&bits);
	finished.data[ELEMENT] = access.data[ELEMENT];
	finished.data[ACCESS_DONE] = 1;
	heap.write(id, finished);
	Some(bits)
}

fn valid_pages(heap: &Heap<'_>, mut next: Id, tail: Id, count: u32) -> bool {
	if count > heap.end() {
		return false;
	}
	let mut last = Id::NONE;
	for _ in 0..count {
		let Some(page) = heap.get(next).filter(|page| page.kind == Kind::Bytes)
		else {
			return false;
		};
		if page.edges[1] != last {
			return false;
		}
		last = next;
		next = page.edges[0];
	}
	next == Id::NONE && last == tail
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::ArrayBuffer => {
			let count = record.word(4);
			count <= byte_length(record).div_ceil(PAGE)
				&& valid_pages(heap, record.edges[0], record.edges[1], count)
				&& record.data[RESIZABLE] <= 1
				&& record.data[DETACHED] <= 1
				&& if detached(record) {
					byte_length(record) == 0
				} else if resizable(record) {
					byte_length(record) <= maximum(record)
				} else {
					byte_length(record) == maximum(record)
				}
				&& optional(record.edges[PROPERTIES], Kind::Property)
				&& record.data[CUSTOM_PROTOTYPE] <= 1
				&& (record.edges[PROTOTYPE] == Id::NONE
					|| record.data[CUSTOM_PROTOTYPE] != 0
						&& crate::object::valid_prototype(
							heap,
							record.edges[PROTOTYPE],
						))
				&& record.edges[CACHED_PAGE] == Id::NONE
				&& record.word(PAGE_INDEX) == 0
				&& record.data[crate::object::NON_EXTENSIBLE] <= 1
		}
		Kind::Bytes => {
			optional(record.edges[0], Kind::Bytes)
				&& optional(record.edges[1], Kind::Bytes)
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::BufferBuilder => {
			is(record.edges[0], Kind::ArrayBuffer)
				&& if record.data[ELEMENT] == 0 {
					record.edges[1] == Id::NONE
				} else {
					Element::decode(record.data[ELEMENT]).is_some()
						&& (record.edges[1] == Id::NONE
							|| crate::object::valid_prototype(
								heap,
								record.edges[1],
							))
				}
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::BufferTransfer => {
			let source = record.edges[TRANSFER_SOURCE];
			let builder = record.edges[TRANSFER_BUILDER];
			let from = record.edges[TRANSFER_FROM];
			let to = record.edges[TRANSFER_TO];
			let result = record.edges[TRANSFER_RESULT];
			let remaining = record.word(TRANSFER_REMAINING);
			match record.data[0] {
				TRANSFER_ALLOCATE => {
					is(source, Kind::ArrayBuffer)
						&& is(builder, Kind::BufferBuilder)
						&& result == Id::NONE
						&& from == Id::NONE
						&& to == Id::NONE
						&& remaining == 0
				}
				TRANSFER_COPY => {
					is(source, Kind::ArrayBuffer)
						&& is(result, Kind::ArrayBuffer)
						&& builder == Id::NONE
						&& remaining
							<= byte_length(heap.read(source))
								.min(byte_length(heap.read(result)))
						&& if remaining == 0 {
							from == Id::NONE && to == Id::NONE
						} else {
							is(from, Kind::Bytes) && is(to, Kind::Bytes)
						}
				}
				TRANSFER_DONE => {
					is(result, Kind::ArrayBuffer)
						&& record.edges[..TRANSFER_RESULT]
							.iter()
							.all(|&edge| edge == Id::NONE)
						&& remaining == 0
				}
				_ => false,
			}
		}
		Kind::BufferResize => {
			if record.data[0] == RESIZE_DONE {
				return record.edges.iter().all(|&edge| edge == Id::NONE);
			}
			let Some(buffer) = heap.get(record.edges[RESIZE_BUFFER]) else {
				return false;
			};
			let length = record.word(RESIZE_LENGTH);
			let pages = length.div_ceil(PAGE);
			let old_pages = buffer.word(4);
			let first = record.edges[RESIZE_FIRST];
			let last = record.edges[RESIZE_LAST];
			let remaining = record.word(RESIZE_REMAINING);
			buffer.kind == Kind::ArrayBuffer
				&& resizable(buffer)
				&& allocated(buffer)
				&& length <= maximum(buffer)
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
				&& match record.data[0] {
					GROW => {
						length >= byte_length(buffer)
							&& pages
								.checked_sub(old_pages)
								.and_then(|count| count.checked_sub(remaining))
								.is_some_and(|count| {
									valid_pages(heap, first, last, count)
								})
					}
					SHRINK => {
						length < byte_length(buffer)
							&& last == Id::NONE
							&& if pages == 0 {
								first == Id::NONE && remaining == 0
							} else {
								is(first, Kind::Bytes) && remaining < pages
							}
					}
					_ => false,
				}
		}
		Kind::TypedArray => match (
			heap.get(record.edges[0]),
			Element::decode(record.data[ELEMENT]),
		) {
			(Some(buffer), Some(element)) => {
				buffer.kind == Kind::ArrayBuffer
					&& allocated(buffer)
					&& match record.data[VIEW_NULL_PROTOTYPE] {
						0 => crate::object::valid_prototype(
							heap,
							record.edges[VIEW_PROTOTYPE],
						),
						1 => record.edges[VIEW_PROTOTYPE] == Id::NONE,
						_ => false,
					}
					&& (record.edges[VIEW_PROPERTIES] == Id::NONE
						|| is(record.edges[VIEW_PROPERTIES], Kind::Property))
					&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
					&& record.data[crate::object::NON_EXTENSIBLE] <= 1
					&& record.data[AUTO_LENGTH] <= 1
					&& (record.data[AUTO_LENGTH] == 0
						|| resizable(buffer) && record.word(LENGTH) == 0)
					&& record.word(OFFSET).is_multiple_of(element.bytes())
					&& record
						.word(LENGTH)
						.checked_mul(element.bytes())
						.and_then(|bytes| {
							bytes.checked_add(record.word(OFFSET))
						})
						.is_some_and(|end| end <= maximum(buffer))
			}
			_ => false,
		},
		Kind::ByteAccess => {
			if record.data[ACCESS_DONE] == 1 && record.edges[0] == Id::NONE {
				return record.edges[1..].iter().all(|&edge| edge == Id::NONE)
					&& access_width(record.data[ELEMENT]).is_some();
			}
			is(record.edges[0], Kind::Bytes)
				&& record.data[ACCESS_DONE] == 0
				&& record.data[BIG_ENDIAN] <= 1
				&& record.word(4) < PAGE
				&& access_width(record.data[ELEMENT]).is_some_and(|width| {
					record.word(0) != 0
						|| record.word(4) + width <= PAGE
						|| is(heap.read(record.edges[0]).edges[0], Kind::Bytes)
				})
		}
		_ => unreachable!(),
	}
}
