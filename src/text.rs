use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, syntax};
use core::cmp::Ordering;
use core::fmt::{self, Write};

const INPUT: usize = 0;
const OUTPUT: usize = 1;
const TAIL: usize = 2;
const SECOND: usize = 3;

const MODE: usize = 0;
const OFFSET: usize = 1;
const DIGITS: usize = 2;
const RAW: usize = 3;
const REMAINING: usize = 4;
const POINT: usize = 8;
const JSON_STRING: usize = 12;
const TEMPLATE: usize = 13;
const LENGTH_ORDER: usize = 2;

const NORMAL: u8 = 0;
const ESCAPE: u8 = 1;
const UNICODE: u8 = 2;
const HEX: u8 = 3;
const CODE_POINT: u8 = 4;

pub(crate) enum Build {
	Running,
	Invalid,
	Done(Id),
}

pub(crate) fn literal(
	heap: &mut Heap<'_>,
	token: Record,
) -> Result<Id, MemoryError> {
	let (_, cursor, offset) =
		syntax::read_source(heap, token.edges[1], token.data[2]);
	build_span(heap, cursor, offset, token.word(8) - 2, false)
}

pub(crate) fn identifier(
	heap: &mut Heap<'_>,
	token: Record,
) -> Result<Id, MemoryError> {
	build_span(heap, token.edges[1], token.data[2], token.word(8), true)
}

pub(crate) fn template_segment(
	heap: &mut Heap<'_>,
	token: Record,
	substitution: bool,
	raw: bool,
) -> Result<Id, MemoryError> {
	let (_, cursor, offset) =
		syntax::read_source(heap, token.edges[1], token.data[2]);
	let id = build_span(
		heap,
		cursor,
		offset,
		token.word(8) - 2 - u32::from(substitution),
		raw,
	)?;
	let mut builder = heap.read(id);
	builder.data[TEMPLATE] = 1;
	heap.write(id, builder);
	Ok(id)
}

pub(crate) fn json_literal(
	heap: &mut Heap<'_>,
	token: Record,
) -> Result<Id, MemoryError> {
	let id = literal(heap, token)?;
	let mut builder = heap.read(id);
	builder.data[JSON_STRING] = 1;
	heap.write(id, builder);
	Ok(id)
}

pub(crate) fn copy_name(
	heap: &mut Heap<'_>,
	name: crate::linking::Name,
) -> Result<Id, MemoryError> {
	build_span(heap, name.cursor, name.offset, name.length, true)
}

fn build_span(
	heap: &mut Heap<'_>,
	cursor: Id,
	offset: u8,
	length: u32,
	raw: bool,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut builder = Record::new(Kind::TextBuilder);
	builder.edges[INPUT] = cursor;
	builder.edges[OUTPUT] = heap.allocate(Record::new(Kind::Text))?;
	builder.data[OFFSET] = offset;
	builder.data[RAW] = u8::from(raw);
	builder.set_word(REMAINING, length);
	heap.allocate(builder)
}

pub(crate) fn ascii(
	heap: &mut Heap<'_>,
	text: &str,
) -> Result<Id, MemoryError> {
	let source = syntax::store_source(heap, text, 1)?;
	let mut record = Record::new(Kind::Text);
	record.edges[0] = source;
	record.set_word(0, text.len() as u32);
	record.set_word(4, text.len() as u32);
	heap.allocate(record)
}

struct Ascii {
	bytes: [u8; 32],
	length: usize,
}

impl Ascii {
	fn new() -> Self {
		Self {
			bytes: [0; 32],
			length: 0,
		}
	}

	fn as_str(&self) -> &str {
		core::str::from_utf8(&self.bytes[..self.length]).unwrap()
	}
}

impl Write for Ascii {
	fn write_str(&mut self, value: &str) -> fmt::Result {
		let end = self.length + value.len();
		self.bytes
			.get_mut(self.length..end)
			.ok_or(fmt::Error)?
			.copy_from_slice(value.as_bytes());
		self.length = end;
		Ok(())
	}
}

fn number_ascii(number: f64) -> Ascii {
	let mut scientific = Ascii::new();
	write!(scientific, "{:e}", number.abs()).unwrap();
	let (mantissa, exponent) = scientific.as_str().split_once('e').unwrap();
	let power = exponent.parse::<i32>().unwrap();
	let mut value = Ascii::new();
	if number.is_sign_negative() {
		value.write_char('-').unwrap();
	}
	if !(-6..21).contains(&power) {
		value.write_str(mantissa).unwrap();
		value.write_char('e').unwrap();
		if power >= 0 {
			value.write_char('+').unwrap();
		}
		value.write_str(exponent).unwrap();
		return value;
	}
	let mut digits = Ascii::new();
	for digit in mantissa.chars().filter(|&digit| digit != '.') {
		digits.write_char(digit).unwrap();
	}
	let digits = digits.as_str();
	let point = (power + 1).max(0) as usize;
	if point == 0 {
		value.write_str("0.").unwrap();
		for _ in 0..(-power - 1) {
			value.write_char('0').unwrap();
		}
		value.write_str(digits).unwrap();
	} else if point < digits.len() {
		value.write_str(&digits[..point]).unwrap();
		value.write_char('.').unwrap();
		value.write_str(&digits[point..]).unwrap();
	} else {
		value.write_str(digits).unwrap();
		for _ in digits.len()..point {
			value.write_char('0').unwrap();
		}
	}
	value
}

pub(crate) fn primitive_text(
	heap: &mut Heap<'_>,
	operand: Record,
) -> Result<Option<Id>, MemoryError> {
	if operand.data[0] == intrinsic::TEXT {
		return Ok(Some(operand.edges[1]));
	}
	if operand.data[0] != intrinsic::PRIMITIVE {
		return Ok(None);
	}
	let number_text;
	let value = match Value::decode(&operand).unwrap() {
		Value::Undefined => "undefined",
		Value::Null => "null",
		Value::Boolean(true) => "true",
		Value::Boolean(false) => "false",
		Value::Number(number) if number.is_nan() => "NaN",
		Value::Number(f64::INFINITY) => "Infinity",
		Value::Number(f64::NEG_INFINITY) => "-Infinity",
		Value::Number(0.0) => "0",
		Value::Number(number) => {
			number_text = number_ascii(number);
			number_text.as_str()
		}
	};
	ascii(heap, value).map(Some)
}

pub(crate) fn concat(
	heap: &mut Heap<'_>,
	first: Id,
	second: Id,
) -> Result<Id, MemoryError> {
	let mut builder = Record::new(Kind::TextBuilder);
	let left = heap.read(first);
	if left.word(4) == 0 {
		builder.edges[OUTPUT] = second;
	} else if heap.read(second).word(4) == 0 {
		builder.edges[OUTPUT] = first;
	} else {
		heap.require(2)?;
		builder.edges[OUTPUT] = heap.allocate(Record::new(Kind::Text))?;
		builder.edges[SECOND] = second;
		builder.edges[INPUT] = left.edges[0];
		builder.set_word(REMAINING, left.word(4));
	}
	heap.allocate(builder)
}

fn read(heap: &Heap<'_>, builder: &mut Record) -> Option<u8> {
	let remaining = builder.word(REMAINING);
	if remaining == 0 {
		return None;
	}
	let (byte, next, offset) =
		syntax::read_source(heap, builder.edges[INPUT], builder.data[OFFSET]);
	builder.edges[INPUT] = next;
	builder.data[OFFSET] = offset;
	builder.set_word(REMAINING, remaining - 1);
	Some(byte)
}

fn peek(heap: &Heap<'_>, builder: &Record) -> Option<u8> {
	(builder.word(REMAINING) != 0).then(|| {
		syntax::read_source(heap, builder.edges[INPUT], builder.data[OFFSET]).0
	})
}

fn raw_point(heap: &Heap<'_>, builder: &mut Record, first: u8) -> Option<u32> {
	decode_point(first, || read(heap, builder))
}

pub(crate) fn decode_point(
	first: u8,
	mut next: impl FnMut() -> Option<u8>,
) -> Option<u32> {
	if first < 0x80 {
		return Some(u32::from(first));
	}
	let (width, mask, minimum) = match first {
		0xc2..=0xdf => (2, 0x1f, 0x80),
		0xe0..=0xef => (3, 0x0f, 0x800),
		0xf0..=0xf4 => (4, 0x07, 0x10000),
		_ => return None,
	};
	let mut point = u32::from(first & mask);
	for _ in 1..width {
		let byte = next()?;
		if byte & 0xc0 != 0x80 {
			return None;
		}
		point = (point << 6) | u32::from(byte & 0x3f);
	}
	(minimum..=0x10ffff).contains(&point).then_some(point)
}

fn write_unit(output: &mut [u8], unit: u32) -> usize {
	match unit {
		0..=0x7f => {
			output[0] = unit as u8;
			1
		}
		0x80..=0x7ff => {
			output[0] = 0xc0 | (unit >> 6) as u8;
			output[1] = 0x80 | (unit & 0x3f) as u8;
			2
		}
		_ => {
			output[0] = 0xe0 | (unit >> 12) as u8;
			output[1] = 0x80 | ((unit >> 6) & 0x3f) as u8;
			output[2] = 0x80 | (unit & 0x3f) as u8;
			3
		}
	}
}

fn append(
	heap: &mut Heap<'_>,
	builder: &mut Record,
	point: u32,
) -> Result<(), MemoryError> {
	let mut bytes = [0; 6];
	let (units, length) = if point <= 0xffff {
		(1, write_unit(&mut bytes, point))
	} else {
		let subtracted = point - 0x10000;
		let first = write_unit(&mut bytes, 0xd800 | (subtracted >> 10));
		let second =
			write_unit(&mut bytes[first..], 0xdc00 | (subtracted & 0x3ff));
		(2, first + second)
	};
	append_encoded(heap, builder, &bytes[..length], units)
}

fn append_encoded(
	heap: &mut Heap<'_>,
	builder: &mut Record,
	bytes: &[u8],
	units: u32,
) -> Result<(), MemoryError> {
	let length = bytes.len();
	let text_id = builder.edges[OUTPUT];
	let mut text = heap.read(text_id);
	let unit_count = text
		.word(0)
		.checked_add(units)
		.ok_or(MemoryError::UnsupportedCapacity)?;
	let byte_count = text
		.word(4)
		.checked_add(length as u32)
		.ok_or(MemoryError::UnsupportedCapacity)?;

	let previous = builder.edges[TAIL];
	let mut chunk = heap
		.get(previous)
		.unwrap_or_else(|| Record::new(Kind::Source));
	let used = chunk.data[0] as usize;
	if previous != Id::NONE && used + length <= syntax::CHUNK_BYTES {
		chunk.data[1 + used..1 + used + length].copy_from_slice(bytes);
		chunk.data[0] += length as u8;
		heap.write(previous, chunk);
	} else {
		let mut next = Record::new(Kind::Source);
		next.data[1..1 + length].copy_from_slice(bytes);
		next.data[0] = length as u8;
		let next = heap.allocate(next)?;
		if previous == Id::NONE {
			text.edges[0] = next;
		} else {
			chunk.edges[0] = next;
			heap.write(previous, chunk);
		}
		builder.edges[TAIL] = next;
	}
	text.set_word(0, unit_count);
	text.set_word(4, byte_count);
	heap.write(text_id, text);
	Ok(())
}

pub(crate) fn start_output(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut builder = Record::new(Kind::TextBuilder);
	builder.edges[OUTPUT] = heap.allocate(Record::new(Kind::Text))?;
	heap.allocate(builder)
}

pub(crate) fn prepend_ascii(
	heap: &mut Heap<'_>,
	id: Id,
	byte: u8,
) -> Result<(), MemoryError> {
	let mut text = heap.read(id);
	clear_cursor(&mut text);
	let head = text.edges[0];
	let Some(length) = text.word(4).checked_add(1) else {
		return Err(MemoryError::UnsupportedCapacity);
	};
	let existing = heap
		.get(head)
		.filter(|chunk| usize::from(chunk.data[0]) < syntax::CHUNK_BYTES);
	if let Some(mut chunk) = existing {
		let used = usize::from(chunk.data[0]);
		chunk.data.copy_within(1..1 + used, 2);
		chunk.data[0] += 1;
		chunk.data[1] = byte;
		heap.write(head, chunk);
	} else {
		let mut chunk = Record::new(Kind::Source);
		chunk.edges[0] = head;
		chunk.data[0] = 1;
		chunk.data[1] = byte;
		text.edges[0] = heap.allocate(chunk)?;
	}
	text.set_word(0, length);
	text.set_word(4, length);
	heap.write(id, text);
	Ok(())
}

pub(crate) fn output(heap: &Heap<'_>, writer: Id) -> Record {
	operand(heap.read(writer).edges[OUTPUT])
}

pub(crate) fn append_text(heap: &mut Heap<'_>, writer: Id, string: Id) {
	let mut builder = heap.read(writer);
	let string = heap.read(string);
	builder.edges[INPUT] = string.edges[0];
	builder.set_word(REMAINING, string.word(4));
	builder.data[OFFSET] = 0;
	builder.data[RAW] = 1;
	heap.write(writer, builder);
}

pub(crate) fn write_ascii(
	heap: &mut Heap<'_>,
	writer: Id,
	value: &[u8],
) -> Result<(), MemoryError> {
	let mut builder = heap.read(writer);
	append_encoded(heap, &mut builder, value, value.len() as u32)?;
	heap.write(writer, builder);
	Ok(())
}

pub(crate) fn write_short_units(
	heap: &mut Heap<'_>,
	writer: Id,
	units: &[u16],
) -> Result<(), MemoryError> {
	assert!(units.len() <= syntax::CHUNK_BYTES / 3);
	let mut buffer = [0; syntax::CHUNK_BYTES];
	let mut length = 0;
	for &unit in units {
		length += write_unit(&mut buffer[length..], u32::from(unit));
	}
	let mut builder = heap.read(writer);
	append_encoded(heap, &mut builder, &buffer[..length], units.len() as u32)?;
	heap.write(writer, builder);
	Ok(())
}

pub(crate) fn write_point(
	heap: &mut Heap<'_>,
	writer: Id,
	point: u32,
) -> Result<(), MemoryError> {
	let mut builder = heap.read(writer);
	append(heap, &mut builder, point)?;
	heap.write(writer, builder);
	Ok(())
}

pub(crate) fn write_number(
	heap: &mut Heap<'_>,
	writer: Id,
	number: f64,
) -> Result<(), MemoryError> {
	if number == 0.0 {
		write_ascii(heap, writer, b"0")
	} else if number.is_finite() {
		write_ascii(heap, writer, number_ascii(number).as_str().as_bytes())
	} else {
		write_ascii(heap, writer, b"null")
	}
}

fn step_concat(
	heap: &mut Heap<'_>,
	id: Id,
	mut builder: Record,
) -> Result<Build, MemoryError> {
	let remaining = builder.word(REMAINING);
	if remaining != 0 {
		let chunk = heap.read(builder.edges[INPUT]);
		let length = remaining.min(u32::from(chunk.data[0]));
		let bytes = &chunk.data[1..1 + length as usize];
		let units = bytes.iter().filter(|&&byte| byte & 0xc0 != 0x80).count();
		append_encoded(heap, &mut builder, bytes, units as u32)?;
		builder.edges[INPUT] = chunk.edges[0];
		builder.set_word(REMAINING, remaining - length);
		heap.write(id, builder);
		return Ok(Build::Running);
	}
	let output = builder.edges[OUTPUT];
	let mut text = heap.read(output);
	let right = heap.read(builder.edges[SECOND]);
	let bytes = text
		.word(4)
		.checked_add(right.word(4))
		.ok_or(MemoryError::UnsupportedCapacity)?;
	text.set_word(0, text.word(0) + right.word(0));
	text.set_word(4, bytes);
	let tail_id = builder.edges[TAIL];
	let mut tail = heap.read(tail_id);
	tail.edges[0] = right.edges[0];
	heap.write(tail_id, tail);
	heap.write(output, text);
	Ok(Build::Done(output))
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Build, MemoryError> {
	let mut builder = heap.read(id);
	if builder.edges[SECOND] != Id::NONE {
		return step_concat(heap, id, builder);
	}
	let mode = builder.data[MODE];
	let Some(byte) = read(heap, &mut builder) else {
		return Ok(if mode == NORMAL {
			Build::Done(builder.edges[OUTPUT])
		} else {
			Build::Invalid
		});
	};
	let mut point = None;
	match mode {
		NORMAL if builder.data[RAW] == 0 && byte == b'\\' => {
			builder.data[MODE] = ESCAPE
		}
		NORMAL if builder.data[TEMPLATE] != 0 && byte == b'\r' => {
			if peek(heap, &builder) == Some(b'\n') {
				read(heap, &mut builder);
			}
			point = Some(u32::from(b'\n'));
		}
		NORMAL => {
			point = raw_point(heap, &mut builder, byte);
			if point.is_none() {
				return Ok(Build::Invalid);
			}
		}
		ESCAPE => {
			if builder.data[JSON_STRING] != 0
				&& !matches!(
					byte,
					b'"' | b'\\'
						| b'/'
						| b'b'
						| b'f'
						| b'n'
						| b'r'
						| b't'
						| b'u'
				) {
				return Ok(Build::Invalid);
			}
			builder.data[MODE] = NORMAL;
			match byte {
				b'x' | b'u' => {
					builder.data[MODE] =
						if byte == b'x' { HEX } else { UNICODE };
					builder.data[DIGITS] = if byte == b'x' { 2 } else { 4 };
					builder.set_word(POINT, 0);
				}
				b'\r' => {
					if peek(heap, &builder) == Some(b'\n') {
						read(heap, &mut builder);
					}
				}
				b'\n' => {}
				b'0' if !peek(heap, &builder)
					.is_some_and(|next| next.is_ascii_digit()) =>
				{
					point = Some(0)
				}
				b'0'..=b'9' => return Ok(Build::Invalid),
				_ => {
					point = match byte {
						b'b' => Some(8),
						b't' => Some(9),
						b'n' => Some(10),
						b'v' => Some(11),
						b'f' => Some(12),
						b'r' => Some(13),
						_ => raw_point(heap, &mut builder, byte),
					};
					if matches!(point, Some(0x2028 | 0x2029)) {
						point = None;
					}
				}
			}
		}
		UNICODE if byte == b'{' && builder.data[JSON_STRING] == 0 => {
			builder.data[MODE] = CODE_POINT;
			builder.data[DIGITS] = 0;
		}
		CODE_POINT if byte == b'}' => {
			if builder.data[DIGITS] == 0 {
				return Ok(Build::Invalid);
			}
			builder.data[MODE] = NORMAL;
			point = Some(builder.word(POINT));
		}
		UNICODE | HEX | CODE_POINT => {
			let Some(digit) = char::from(byte).to_digit(16) else {
				return Ok(Build::Invalid);
			};
			let value = (builder.word(POINT) << 4) | digit;
			if value > 0x10ffff {
				return Ok(Build::Invalid);
			}
			builder.set_word(POINT, value);
			if mode == CODE_POINT {
				builder.data[DIGITS] = 1;
			} else {
				builder.data[MODE] = HEX;
				builder.data[DIGITS] -= 1;
				if builder.data[DIGITS] == 0 {
					point = Some(value);
					builder.data[MODE] = NORMAL;
				}
			}
		}
		_ => unreachable!(),
	}
	if let Some(point) = point {
		append(heap, &mut builder, point)?;
	}
	heap.write(id, builder);
	Ok(Build::Running)
}

pub(crate) fn operand(id: Id) -> Record {
	let mut operand = Record::new(Kind::Operand);
	operand.data[0] = intrinsic::TEXT;
	operand.edges[1] = id;
	operand
}

pub(crate) fn compare_start(
	heap: &mut Heap<'_>,
	left: Record,
	right: Record,
) -> Result<Id, MemoryError> {
	compare_names(
		heap,
		crate::linking::Name {
			cursor: left.edges[0],
			offset: 0,
			length: left.word(4),
		},
		crate::linking::Name {
			cursor: right.edges[0],
			offset: 0,
			length: right.word(4),
		},
	)
}

pub(crate) fn compare_names(
	heap: &mut Heap<'_>,
	left: crate::linking::Name,
	right: crate::linking::Name,
) -> Result<Id, MemoryError> {
	let mut record = Record::new(Kind::TextCompare);
	record.edges[0] = left.cursor;
	record.edges[1] = right.cursor;
	record.data[0] = left.offset;
	record.data[1] = right.offset;
	record.set_word(4, left.length.min(right.length));
	record.data[LENGTH_ORDER] = match left.length.cmp(&right.length) {
		Ordering::Equal => 0,
		Ordering::Less => 1,
		Ordering::Greater => 2,
	};
	heap.allocate(record)
}

pub(crate) fn compare_step(heap: &mut Heap<'_>, id: Id) -> Option<Ordering> {
	let mut state = heap.read(id);
	let left = state.word(4);
	if left == 0 {
		return Some(match state.data[LENGTH_ORDER] {
			0 => Ordering::Equal,
			1 => Ordering::Less,
			_ => Ordering::Greater,
		});
	}
	let (a, a_next, a_offset) =
		syntax::read_source(heap, state.edges[0], state.data[0]);
	let (b, b_next, b_offset) =
		syntax::read_source(heap, state.edges[1], state.data[1]);
	if a != b {
		return Some(a.cmp(&b));
	}
	state.edges[0] = a_next;
	state.edges[1] = b_next;
	state.data[0] = a_offset;
	state.data[1] = b_offset;
	state.set_word(4, left - 1);
	heap.write(id, state);
	None
}

pub(crate) fn index_key(heap: &Heap<'_>, operand: Record) -> Option<u32> {
	if operand.data[0] != intrinsic::TEXT {
		let Some(Value::Number(number)) = Value::decode(&operand) else {
			return None;
		};
		let integer = number as u32;
		return (integer != u32::MAX && number == f64::from(integer))
			.then_some(integer);
	}
	index_name(
		heap,
		crate::linking::Name::from_text(heap, operand).unwrap(),
	)
}

pub(crate) fn index_name(
	heap: &Heap<'_>,
	name: crate::linking::Name,
) -> Option<u32> {
	let length = name.length;
	if !(1..=10).contains(&length) {
		return None;
	}
	let mut id = name.cursor;
	let mut offset = name.offset;
	let mut index = 0u32;
	for position in 0..length {
		let (byte, next, next_offset) = syntax::read_source(heap, id, offset);
		if !byte.is_ascii_digit() || position == 0 && byte == b'0' && length > 1
		{
			return None;
		}
		index = index.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
		id = next;
		offset = next_offset;
	}
	(index < u32::MAX).then_some(index)
}

pub(crate) fn canonical_numeric_name(
	heap: &Heap<'_>,
	name: crate::linking::Name,
) -> bool {
	let mut input = Ascii::new();
	let length = name.length as usize;
	let Some(bytes) = input.bytes.get_mut(..length) else {
		return false;
	};
	let (mut cursor, mut offset) = (name.cursor, name.offset);
	for byte in bytes {
		(*byte, cursor, offset) = syntax::read_source(heap, cursor, offset);
		if !byte.is_ascii() {
			return false;
		}
	}
	input.length = length;
	let input = input.as_str();
	if matches!(input, "0" | "-0" | "NaN" | "Infinity" | "-Infinity") {
		return true;
	}
	input.parse::<f64>().is_ok_and(|number| {
		number.is_finite()
			&& number != 0.0
			&& number_ascii(number).as_str() == input
	})
}

pub(crate) enum StringProperty {
	Length,
	Index(u32),
}

pub(crate) fn own_property(
	heap: &Heap<'_>,
	string: Record,
	name: crate::linking::Name,
) -> Option<StringProperty> {
	if syntax::span_matches(
		heap,
		name.cursor,
		name.offset,
		name.length,
		b"length",
	) {
		Some(StringProperty::Length)
	} else {
		index_name(heap, name)
			.filter(|index| *index < string.word(0))
			.map(StringProperty::Index)
	}
}

const CURSOR: usize = 1;
const CURSOR_INDEX: usize = 8;
const CURSOR_OFFSET: usize = 12;

// The text cursor and the access frame's back link are optional hints.
// A restored access can finish from its own remaining count.
pub(crate) fn clear_cursor(record: &mut Record) {
	record.edges[CURSOR] = Id::NONE;
	record.set_word(CURSOR_INDEX, 0);
	record.data[CURSOR_OFFSET] = 0;
}

pub(crate) fn start_access(
	heap: &mut Heap<'_>,
	id: Id,
	index: u32,
) -> Result<Id, MemoryError> {
	let string = heap.read(id);
	let mut access = Record::new(Kind::TextAccess);
	access.edges[CURSOR] = id;
	access.set_word(CURSOR_INDEX, index);
	let cached = string.word(CURSOR_INDEX);
	if string.edges[CURSOR] != Id::NONE && cached <= index {
		access.edges[0] = string.edges[CURSOR];
		access.data[0] = string.data[CURSOR_OFFSET];
		access.set_word(4, index - cached);
	} else {
		access.edges[0] = string.edges[0];
		access.set_word(4, index);
	}
	heap.allocate(access)
}

pub(crate) fn access(heap: &mut Heap<'_>, id: Id) -> Option<u16> {
	access_unit(heap, id).map(|(unit, _, _)| unit)
}

pub(crate) fn access_code_point(heap: &mut Heap<'_>, id: Id) -> Option<u32> {
	let (first, next, offset) = access_unit(heap, id)?;
	Some(combine_surrogates(heap, first, next, offset).0)
}

pub(crate) fn read_point(heap: &Heap<'_>, id: Id, offset: u8) -> (u32, Id, u8) {
	let (first, next, offset) = read_unit(heap, id, offset);
	combine_surrogates(heap, first, next, offset)
}

fn combine_surrogates(
	heap: &Heap<'_>,
	first: u16,
	next: Id,
	offset: u8,
) -> (u32, Id, u8) {
	if (0xd800..=0xdbff).contains(&first) && next != Id::NONE {
		let (second, after, after_offset) = read_unit(heap, next, offset);
		if (0xdc00..=0xdfff).contains(&second) {
			return (
				0x10000
					+ (u32::from(first - 0xd800) << 10)
					+ u32::from(second - 0xdc00),
				after,
				after_offset,
			);
		}
	}
	(u32::from(first), next, offset)
}

fn access_unit(heap: &mut Heap<'_>, id: Id) -> Option<(u16, Id, u8)> {
	let mut access = heap.read(id);
	let (unit, next, offset) = read_unit(heap, access.edges[0], access.data[0]);
	if access.word(4) == 0 {
		let owner = access.edges[CURSOR];
		if next != Id::NONE
			&& let Some(mut string) = heap.get(owner)
		{
			string.edges[CURSOR] = next;
			string.data[CURSOR_OFFSET] = offset;
			string.set_word(CURSOR_INDEX, access.word(CURSOR_INDEX) + 1);
			heap.write(owner, string);
		}
		return Some((unit, next, offset));
	}
	access.edges[0] = next;
	access.data[0] = offset;
	access.set_word(4, access.word(4) - 1);
	heap.write(id, access);
	None
}

pub(crate) fn read_unit(heap: &Heap<'_>, id: Id, offset: u8) -> (u16, Id, u8) {
	let (first, mut next, mut offset) = syntax::read_source(heap, id, offset);
	let (mut unit, remaining) = match first {
		0..=0x7f => (u16::from(first), 0),
		0xc2..=0xdf => (u16::from(first & 0x1f), 1),
		_ => (u16::from(first & 0x0f), 2),
	};
	for _ in 0..remaining {
		let (byte, after, after_offset) =
			syntax::read_source(heap, next, offset);
		unit = (unit << 6) | u16::from(byte & 0x3f);
		next = after;
		offset = after_offset;
	}
	(unit, next, offset)
}

fn previous_chunk_before(heap: &Heap<'_>, text: Id, target: Id) -> Option<Id> {
	let head = heap.read(text).edges[0];
	if head == target {
		return None;
	}
	let mut cursor = head;
	while cursor != Id::NONE {
		let next = heap.read(cursor).edges[0];
		if next == target {
			return Some(cursor);
		}
		cursor = next;
	}
	None
}

fn previous_byte(
	heap: &Heap<'_>,
	text: Id,
	mut chunk: Id,
	mut offset: u8,
) -> Option<(u8, Id, u8)> {
	if chunk == Id::NONE {
		if offset != 0 {
			return None;
		}
		chunk = previous_chunk_before(heap, text, Id::NONE)?;
		let length = heap.read(chunk).data[0];
		if length == 0 {
			return None;
		}
		offset = length - 1;
	} else if offset == 0 {
		chunk = previous_chunk_before(heap, text, chunk)?;
		let length = heap.read(chunk).data[0];
		if length == 0 {
			return None;
		}
		offset = length - 1;
	} else {
		offset -= 1;
	}
	Some((
		heap.read(chunk).data[1 + usize::from(offset)],
		chunk,
		offset,
	))
}

fn previous_unit(
	heap: &Heap<'_>,
	text: Id,
	mut chunk: Id,
	mut offset: u8,
) -> Option<(u16, Id, u8)> {
	let mut reverse = [0u8; 4];
	let mut length = 0;
	loop {
		let (byte, next_chunk, next_offset) =
			previous_byte(heap, text, chunk, offset)?;
		reverse[length] = byte;
		length += 1;
		chunk = next_chunk;
		offset = next_offset;
		if byte & 0xc0 != 0x80 {
			break;
		}
		if length == reverse.len() {
			return None;
		}
	}
	let lead = reverse[length - 1];
	let unit = match length {
		1 if lead < 0x80 => u32::from(lead),
		2 if (0xc2..=0xdf).contains(&lead) => {
			(u32::from(lead & 0x1f) << 6) | u32::from(reverse[0] & 0x3f)
		}
		3 if (0xe0..=0xef).contains(&lead) => {
			(u32::from(lead & 0x0f) << 12)
				| (u32::from(reverse[1] & 0x3f) << 6)
				| u32::from(reverse[0] & 0x3f)
		}
		_ => return None,
	};
	Some((unit as u16, chunk, offset))
}

/// Reads the code point immediately before a forward cursor boundary.
pub(crate) fn read_previous(
	heap: &Heap<'_>,
	text: Id,
	chunk: Id,
	offset: u8,
	unicode: bool,
) -> Option<(u32, Id, u8)> {
	let (first, first_chunk, first_offset) =
		previous_unit(heap, text, chunk, offset)?;
	if !unicode || !(0xdc00..=0xdfff).contains(&first) {
		return Some((u32::from(first), first_chunk, first_offset));
	}
	let Some((second, second_chunk, second_offset)) =
		previous_unit(heap, text, first_chunk, first_offset)
	else {
		return Some((u32::from(first), first_chunk, first_offset));
	};
	if (0xd800..=0xdbff).contains(&second) {
		let point = 0x10000
			+ (u32::from(second - 0xd800) << 10)
			+ u32::from(first - 0xdc00);
		Some((point, second_chunk, second_offset))
	} else {
		Some((u32::from(first), first_chunk, first_offset))
	}
}
pub(crate) fn units<'view>(
	heap: &'view Heap<'_>,
	text: Record,
) -> impl Iterator<Item = u16> + 'view {
	let mut cursor = text.edges[0];
	let mut offset = 0;
	(0..text.word(0)).map(move |_| {
		let (unit, next, next_offset) = read_unit(heap, cursor, offset);
		cursor = next;
		offset = next_offset;
		unit
	})
}

pub(crate) fn single_unit(
	heap: &mut Heap<'_>,
	unit: u16,
) -> Result<Id, MemoryError> {
	text_from_units(heap, &[unit])
}

pub(crate) fn take_code_point(
	heap: &mut Heap<'_>,
	cursor: Id,
	offset: u8,
	remaining: u32,
) -> Result<(Id, u8, u32, Record), MemoryError> {
	let (first, next, offset) = read_unit(heap, cursor, offset);
	if (0xd800..=0xdbff).contains(&first) && remaining > 1 {
		let (second, after, after_offset) = read_unit(heap, next, offset);
		if (0xdc00..=0xdfff).contains(&second) {
			return Ok((
				after,
				after_offset,
				2,
				operand(text_from_units(heap, &[first, second])?),
			));
		}
	}
	Ok((next, offset, 1, operand(single_unit(heap, first)?)))
}

fn text_from_units(
	heap: &mut Heap<'_>,
	units: &[u16],
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut source = Record::new(Kind::Source);
	let mut length = 0;
	for &unit in units {
		length += write_unit(&mut source.data[1 + length..], u32::from(unit));
	}
	source.data[0] = length as u8;
	let mut text = Record::new(Kind::Text);
	text.edges[0] = heap.allocate(source)?;
	text.set_word(0, units.len() as u32);
	text.set_word(4, length as u32);
	heap.allocate(text)
}

pub(crate) fn length_operand(string: Record) -> Record {
	let mut value = Record::new(Kind::Operand);
	Value::Number(f64::from(string.word(0))).encode(&mut value);
	value
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Text => {
			record.edges[CURSOR] == Id::NONE
				&& record.word(0) <= record.word(4)
				&& (record.word(4) == 0) == (record.edges[0] == Id::NONE)
				&& syntax::has_span(heap, record.edges[0], 0, record.word(4))
		}
		Kind::TextBuilder => {
			record.data[MODE] <= CODE_POINT
				&& record.data[JSON_STRING] <= 1
				&& record.data[TEMPLATE] <= 1
				&& syntax::valid_cursor(
					heap,
					record.edges[INPUT],
					record.data[OFFSET],
				)
				&& syntax::has_span(
					heap,
					record.edges[INPUT],
					record.data[OFFSET],
					record.word(REMAINING),
				)
				&& is(record.edges[OUTPUT], Kind::Text)
				&& optional(record.edges[TAIL], Kind::Source)
				&& optional(record.edges[SECOND], Kind::Text)
				&& record.data[RAW] <= 1
				&& (record.edges[SECOND] == Id::NONE
					|| record.data[OFFSET] == 0
						&& record.data[MODE] == NORMAL
						&& (record.word(REMAINING) != 0
							|| record.edges[TAIL] != Id::NONE))
		}
		Kind::TextCompare => {
			record.data[LENGTH_ORDER] <= 2
				&& syntax::valid_cursor(heap, record.edges[0], record.data[0])
				&& syntax::valid_cursor(heap, record.edges[1], record.data[1])
				&& syntax::has_span(
					heap,
					record.edges[0],
					record.data[0],
					record.word(4),
				)
				&& syntax::has_span(
					heap,
					record.edges[1],
					record.data[1],
					record.word(4),
				)
		}
		Kind::TextAccess => {
			record.edges[CURSOR] == Id::NONE
				&& record.edges[0] != Id::NONE
				&& syntax::valid_cursor(heap, record.edges[0], record.data[0])
		}
		_ => unreachable!(),
	}
}
