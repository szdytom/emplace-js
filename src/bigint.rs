pub(crate) mod bitwise;
pub(crate) mod divide;
pub(crate) mod format;
pub(crate) mod multiply;
pub(crate) mod power;
pub(crate) mod shift;
pub(crate) mod truncate;

use core::cmp::Ordering;

use crate::heap::{DATA_BYTES, Heap, Id, Kind, Record};
use crate::intrinsic::Builtin;
use crate::{
	MemoryError, intrinsic, linking::Name, object, symbol, syntax, text,
};

const LIMBS: usize = DATA_BYTES / 4;
const HEAD: usize = 0;
const TAIL: usize = 1;
const NEXT: usize = 0;
const PREVIOUS: usize = 1;
const SIGN: usize = 0;
const BUILDING: usize = 1;
const LENGTH: usize = 4;

const SOURCE: usize = 0;
const RESULT: usize = 1;
const CURSOR: usize = 2;
const PHASE: usize = 0;
const RADIX: usize = 1;
const OFFSET: usize = 2;
const INPUT_MODE: usize = 3;
const REMAINING: usize = 4;
const INDEX: usize = 8;
const CARRY: usize = 16;
const READ: u8 = 0;
const MULTIPLY: u8 = 1;
const LITERAL: u8 = 0;
const STRING_LEADING: u8 = 1;
const STRING_NEEDS_DIGIT: u8 = 2;
const STRING_DIGITS: u8 = 3;
const STRING_TRAILING: u8 = 4;

const METHODS: &[(&str, Builtin)] = &[
	("toLocaleString", Builtin::BigIntToLocaleString),
	("toString", Builtin::BigIntToString),
	("valueOf", Builtin::BigIntValueOf),
];
const STATICS: &[(&str, Builtin)] = &[
	("asIntN", Builtin::BigIntAsIntN),
	("asUintN", Builtin::BigIntAsUintN),
];
const PROPERTIES: u32 = 14 + 2 * (METHODS.len() + STATICS.len()) as u32;

pub(crate) enum ArithmeticStart {
	Value(Id),
	Frame(Id),
	Range,
}

pub(crate) fn slots(heap: &Heap<'_>) -> u32 {
	if object::find_builtin(heap, Builtin::BigInt, 0) != Id::NONE {
		0
	} else {
		object::function_prototype_slots(heap)
			+ object::builtin_slots(heap)
			+ symbol::well_known_slots(heap, symbol::TO_STRING_TAG)
			+ PROPERTIES
	}
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = object::find_builtin(heap, Builtin::BigInt, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	heap.require(slots(heap))?;
	let function = object::function_prototype_intrinsic(heap)?;
	let parent = object::object_prototype(heap)?;
	let prototype = object::with_prototype(heap, parent)?;
	let constructor = object::allocate_builtin(
		heap,
		Builtin::BigInt,
		0,
		function,
		prototype,
	)?;
	object::define_constructor_properties(
		heap,
		constructor,
		prototype,
		"BigInt",
		1.0,
	)?;
	for (owner, methods) in [(prototype, METHODS), (constructor, STATICS)] {
		for &(name, builtin) in methods {
			object::add_intrinsic_property(
				heap,
				owner,
				name,
				intrinsic::callable_value(builtin),
				object::WRITABLE | object::CONFIGURABLE,
			)?;
		}
	}
	let symbol = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	let tag = text::operand(text::ascii(heap, "BigInt")?);
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(symbol),
		tag,
		object::CONFIGURABLE,
	)?;
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let constructor = constructor(heap)?;
	Ok(object::builtin_instance_prototype(heap, constructor))
}

pub(crate) fn value(heap: &Heap<'_>, value: Record) -> Option<Id> {
	let value = object::boxed_value(heap, value).unwrap_or(value);
	(value.data[0] == intrinsic::BIGINT).then_some(value.edges[1])
}

pub(crate) fn operand(value: Id) -> Record {
	let mut operand = Record::new(Kind::Operand);
	operand.data[0] = intrinsic::BIGINT;
	operand.edges[1] = value;
	operand
}

pub(crate) fn is_zero(value: Record) -> bool {
	value.word(LENGTH) == 0
}

fn bit_length(heap: &Heap<'_>, value: Record) -> u64 {
	let length = value.word(LENGTH);
	if length == 0 {
		return 0;
	}
	let index = length - 1;
	let high = heap
		.read(value.edges[TAIL])
		.word(index as usize % LIMBS * 4);
	u64::from(index) * 32 + u64::from(32 - high.leading_zeros())
}

pub(crate) fn ready(value: Record) -> bool {
	value.kind == Kind::BigInt && value.data[BUILDING] == 0
}

pub(crate) fn from_bits(
	heap: &mut Heap<'_>,
	bits: u64,
	signed: bool,
) -> Result<Id, MemoryError> {
	let negative = signed && bits >> 63 != 0;
	let magnitude = if negative { bits.wrapping_neg() } else { bits };
	let mut value = Record::new(Kind::BigInt);
	value.data[SIGN] = u8::from(negative);
	heap.require(1 + u32::from(magnitude != 0))?;
	let id = heap.allocate(value)?;
	if magnitude != 0 {
		append_limb(heap, id, value, magnitude as u32)?;
		let high = (magnitude >> 32) as u32;
		if high != 0 {
			append_limb(heap, id, heap.read(id), high)?;
		}
	}
	Ok(id)
}

pub(crate) fn to_bits(heap: &Heap<'_>, value: Record) -> u64 {
	let length = value.word(LENGTH);
	if length == 0 {
		return 0;
	}
	let chunk = heap.read(value.edges[HEAD]);
	let mut result = u64::from(chunk.word(0));
	if length > 1 {
		result |= u64::from(chunk.word(4)) << 32;
	}
	if value.data[SIGN] != 0 {
		result.wrapping_neg()
	} else {
		result
	}
}

pub(crate) fn negate(heap: &mut Heap<'_>, id: Id) -> Result<Id, MemoryError> {
	let mut value = heap.read(id);
	if is_zero(value) {
		return Ok(id);
	}
	value.data[SIGN] ^= 1;
	heap.allocate(value)
}

fn append_limb(
	heap: &mut Heap<'_>,
	id: Id,
	mut value: Record,
	limb: u32,
) -> Result<(), MemoryError> {
	let length = value.word(LENGTH);
	let offset = length as usize % LIMBS;
	let tail = value.edges[TAIL];
	if offset == 0 {
		let mut chunk = Record::new(Kind::BigIntLimbs);
		chunk.edges[PREVIOUS] = tail;
		chunk.set_word(0, limb);
		let chunk = heap.allocate(chunk)?;
		if let Some(mut previous) = heap.get(tail) {
			previous.edges[NEXT] = chunk;
			heap.write(tail, previous);
		} else {
			value.edges[HEAD] = chunk;
		}
		value.edges[TAIL] = chunk;
	} else {
		let mut chunk = heap.read(tail);
		chunk.set_word(offset * 4, limb);
		heap.write(tail, chunk);
	}
	value.set_word(LENGTH, length + 1);
	heap.write(id, value);
	Ok(())
}

fn trim_last(heap: &mut Heap<'_>, id: Id, mut value: Record) {
	let last = value.word(LENGTH) - 1;
	value.set_word(LENGTH, last);
	if (last as usize).is_multiple_of(LIMBS) {
		let tail = heap.read(value.edges[TAIL]).edges[PREVIOUS];
		value.edges[TAIL] = tail;
		if let Some(mut previous) = heap.get(tail) {
			previous.edges[NEXT] = Id::NONE;
			heap.write(tail, previous);
		} else {
			value.edges[HEAD] = Id::NONE;
		}
	}
	heap.write(id, value);
}

fn trim_zero_limb(heap: &mut Heap<'_>, id: Id, magnitude: Record) -> bool {
	let length = magnitude.word(LENGTH);
	if length != 0
		&& heap
			.read(magnitude.edges[TAIL])
			.word((length - 1) as usize % LIMBS * 4)
			== 0
	{
		trim_last(heap, id, magnitude);
		return true;
	}
	false
}
pub(crate) fn start_literal(
	heap: &mut Heap<'_>,
	mut name: Name,
) -> Result<Id, MemoryError> {
	let mut radix = 10;
	if name.length > 2 {
		let (first, cursor, offset) =
			syntax::read_source(heap, name.cursor, name.offset);
		if first == b'0' {
			let (prefix, cursor, offset) =
				syntax::read_source(heap, cursor, offset);
			if let Some(base) = syntax::base_prefix(prefix) {
				radix = base;
				name = Name {
					cursor,
					offset,
					length: name.length - 2,
				};
			}
		}
	}
	start_parse(heap, name, radix, LITERAL)
}

pub(crate) fn start_string(
	heap: &mut Heap<'_>,
	text: Record,
) -> Result<Id, MemoryError> {
	let name = Name {
		cursor: text.edges[0],
		offset: 0,
		length: text.word(4),
	};
	start_parse(heap, name, 10, STRING_LEADING)
}

fn start_parse(
	heap: &mut Heap<'_>,
	name: Name,
	radix: u8,
	mode: u8,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut magnitude = Record::new(Kind::BigInt);
	magnitude.data[BUILDING] = 1;
	let mut state = Record::new(Kind::BigIntParse);
	state.edges[SOURCE] = name.cursor;
	state.edges[RESULT] = heap.allocate(magnitude)?;
	state.set_word(REMAINING, name.length);
	state.data[RADIX] = radix;
	state.data[OFFSET] = name.offset;
	state.data[INPUT_MODE] = mode;
	heap.allocate(state)
}

pub(crate) enum Parse {
	Pending,
	Done(Id),
	Invalid,
}

pub(crate) fn parse_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Parse, MemoryError> {
	let mut state = heap.read(id);
	let result = state.edges[RESULT];
	let magnitude = heap.read(result);
	let length = magnitude.word(LENGTH);
	let radix = state.data[RADIX];
	if state.data[PHASE] == READ {
		let remaining = state.word(REMAINING);
		if remaining == 0 {
			return Ok(if state.data[INPUT_MODE] == STRING_NEEDS_DIGIT {
				Parse::Invalid
			} else {
				Parse::Done(result)
			});
		}
		let source = state.edges[SOURCE];
		let input_offset = state.data[OFFSET];
		if source == Id::NONE {
			return Ok(Parse::Invalid);
		}
		let (byte, cursor, offset) =
			syntax::read_source(heap, source, input_offset);
		let mode = state.data[INPUT_MODE];
		if mode != LITERAL {
			let width =
				syntax::source_spacing(heap, source, input_offset, byte).0;
			if width != 0 {
				if mode == STRING_NEEDS_DIGIT || u32::from(width) > remaining {
					return Ok(Parse::Invalid);
				}
				let (mut cursor, mut offset) = (cursor, offset);
				for _ in 1..width {
					(_, cursor, offset) =
						syntax::read_source(heap, cursor, offset);
				}
				if mode == STRING_DIGITS {
					state.data[INPUT_MODE] = STRING_TRAILING;
				}
				consume_input(&mut state, cursor, offset, u32::from(width));
				heap.write(id, state);
				return Ok(Parse::Pending);
			}
			if mode == STRING_TRAILING {
				return Ok(Parse::Invalid);
			}
			if mode == STRING_LEADING {
				if matches!(byte, b'+' | b'-') {
					let mut magnitude = magnitude;
					magnitude.data[SIGN] = u8::from(byte == b'-');
					heap.write(result, magnitude);
					state.data[INPUT_MODE] = STRING_NEEDS_DIGIT;
					consume_input(&mut state, cursor, offset, 1);
					heap.write(id, state);
					return Ok(Parse::Pending);
				}
				if byte == b'0' && remaining >= 2 && cursor != Id::NONE {
					let (prefix, cursor, offset) =
						syntax::read_source(heap, cursor, offset);
					if let Some(base) = syntax::base_prefix(prefix) {
						state.data[RADIX] = base;
						state.data[INPUT_MODE] = STRING_NEEDS_DIGIT;
						consume_input(&mut state, cursor, offset, 2);
						heap.write(id, state);
						return Ok(Parse::Pending);
					}
				}
			}
			state.data[INPUT_MODE] = STRING_DIGITS;
		}
		if mode != LITERAL || byte != b'_' {
			let Some(digit) = syntax::radix_digit(byte, radix) else {
				return Ok(Parse::Invalid);
			};
			if length == 0 {
				if digit != 0 {
					append_limb(heap, result, magnitude, u32::from(digit))?;
				}
			} else {
				state.data[PHASE] = MULTIPLY;
				state.edges[CURSOR] = magnitude.edges[HEAD];
				state.set_word(INDEX, 0);
				state.set_number(CARRY, u64::from(digit));
			}
		}
		consume_input(&mut state, cursor, offset, 1);
	} else {
		let carry = state.number(CARRY);
		let index = state.word(INDEX);
		if index == length {
			if carry != 0 {
				append_limb(heap, result, magnitude, carry as u32)?;
			}
			state.data[PHASE] = READ;
			state.edges[CURSOR] = Id::NONE;
		} else {
			let current = state.edges[CURSOR];
			let mut chunk = heap.read(current);
			let limb = index as usize % LIMBS;
			let product =
				u64::from(chunk.word(limb * 4)) * u64::from(radix) + carry;
			chunk.set_word(limb * 4, product as u32);
			heap.write(current, chunk);
			state.set_word(INDEX, index + 1);
			state.set_number(CARRY, product >> 32);
			if limb == LIMBS - 1 {
				state.edges[CURSOR] = chunk.edges[NEXT];
			}
		}
	}
	heap.write(id, state);
	Ok(Parse::Pending)
}

fn consume_input(state: &mut Record, cursor: Id, offset: u8, width: u32) {
	state.set_word(REMAINING, state.word(REMAINING) - width);
	state.edges[SOURCE] = cursor;
	state.data[OFFSET] = offset;
}

pub(crate) fn finish(heap: &mut Heap<'_>, value: Id) {
	let mut magnitude = heap.read(value);
	magnitude.data[BUILDING] = 0;
	if is_zero(magnitude) {
		magnitude.data[SIGN] = 0;
	}
	heap.write(value, magnitude);
}

pub(crate) fn simple_order(left: Record, right: Record) -> Option<Ordering> {
	if left.data[SIGN] != right.data[SIGN] {
		return Some(right.data[SIGN].cmp(&left.data[SIGN]));
	}
	let order = left.word(LENGTH).cmp(&right.word(LENGTH));
	if !order.is_eq() {
		return Some(signed_order(order, left.data[SIGN] != 0));
	}
	(left.edges[HEAD] == right.edges[HEAD]).then_some(Ordering::Equal)
}

fn signed_order(order: Ordering, negative: bool) -> Ordering {
	if negative { order.reverse() } else { order }
}

fn binary_limb(significand: u64, shift: i32, index: u32) -> u32 {
	let offset = index as i32 * 32 - shift;
	match offset {
		-31..=-1 => (significand << -offset) as u32,
		0..=63 => (significand >> offset) as u32,
		_ => 0,
	}
}

pub(crate) fn from_number(
	heap: &mut Heap<'_>,
	number: f64,
) -> Result<Id, MemoryError> {
	let mut value = Record::new(Kind::BigInt);
	if number == 0.0 {
		return heap.allocate(value);
	}
	let bits = number.abs().to_bits();
	let exponent = (bits >> 52) as i32 - 1023;
	let length = exponent as u32 / 32 + 1;
	let significand = (bits & ((1 << 52) - 1)) | (1 << 52);
	let shift = exponent - 52;
	heap.require(1 + length.div_ceil(LIMBS as u32))?;
	value.data[SIGN] = u8::from(number < 0.0);
	let id = heap.allocate(value)?;
	for index in 0..length {
		let value = heap.read(id);
		append_limb(heap, id, value, binary_limb(significand, shift, index))?;
	}
	Ok(id)
}

pub(crate) fn compare_number(
	heap: &Heap<'_>,
	integer: Record,
	number: f64,
) -> Option<Ordering> {
	if number.is_nan() {
		return None;
	}
	if !number.is_finite() || is_zero(integer) {
		return 0.0f64.partial_cmp(&number);
	}
	let negative = integer.data[SIGN] != 0;
	if number == 0.0 || negative != (number < 0.0) {
		return Some(signed_order(Ordering::Greater, negative));
	}
	let magnitude = number.abs();
	if magnitude < 1.0 {
		return Some(signed_order(Ordering::Greater, negative));
	}
	let bits = magnitude.to_bits();
	let exponent = (bits >> 52) as i32 - 1023;
	let mut significand = (bits & ((1 << 52) - 1)) | (1 << 52);
	let mut shift = exponent - 52;
	let fraction = shift < 0 && significand.trailing_zeros() < (-shift) as u32;
	if shift < 0 {
		significand >>= -shift;
		shift = 0;
	}
	let length = integer.word(LENGTH);
	let order = length.cmp(&(exponent as u32 / 32 + 1));
	if !order.is_eq() {
		return Some(signed_order(order, negative));
	}
	let mut tail = integer.edges[TAIL];
	for index in (0..length).rev() {
		let component = binary_limb(significand, shift, index);
		let chunk = heap.read(tail);
		let offset = index as usize % LIMBS;
		let order = chunk.word(offset * 4).cmp(&component);
		if !order.is_eq() {
			return Some(signed_order(order, negative));
		}
		if offset == 0 {
			tail = chunk.edges[PREVIOUS];
		}
	}
	let order = if fraction {
		Ordering::Less
	} else {
		Ordering::Equal
	};
	Some(signed_order(order, negative))
}

pub(crate) fn to_number(heap: &Heap<'_>, integer: Record) -> f64 {
	let length = integer.word(LENGTH);
	let negative = integer.data[SIGN] != 0;
	if length == 0 {
		return 0.0;
	}
	if length > 32 {
		return if negative {
			f64::NEG_INFINITY
		} else {
			f64::INFINITY
		};
	}
	let mut cursor = integer.edges[TAIL];
	let mut top = 0u64;
	let mut collected = 0u32;
	let mut sticky = false;
	let first = heap.read(cursor).word((length as usize - 1) % LIMBS * 4);
	let bits = length * 32 - first.leading_zeros();
	for index in (0..length).rev() {
		let offset = index as usize % LIMBS;
		let chunk = heap.read(cursor);
		let word = chunk.word(offset * 4);
		let available = if index == length - 1 {
			32 - word.leading_zeros()
		} else {
			32
		};
		let taken = available.min(54 - collected);
		let skipped = available - taken;
		top = (top << taken) | (u64::from(word) >> skipped);
		collected += taken;
		sticky |= u64::from(word) & ((1 << skipped) - 1) != 0;
		if offset == 0 {
			cursor = chunk.edges[PREVIOUS];
		}
	}
	let number = syntax::integer_binary64(top, bits, sticky);
	if negative { -number } else { number }
}

pub(crate) fn compare_start(
	heap: &mut Heap<'_>,
	left: Record,
	right: Record,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::BigIntCompare);
	state.edges[0] = left.edges[TAIL];
	state.edges[1] = right.edges[TAIL];
	state.data[0] = left.data[SIGN];
	state.set_word(4, left.word(LENGTH));
	heap.allocate(state)
}

pub(crate) fn compare_step(heap: &mut Heap<'_>, id: Id) -> Option<Ordering> {
	let mut state = heap.read(id);
	let remaining = state.word(4);
	if remaining == 0 {
		return Some(Ordering::Equal);
	}
	let offset = (remaining as usize - 1) % LIMBS * 4;
	let left = heap.read(state.edges[0]);
	let right = heap.read(state.edges[1]);
	let order = left.word(offset).cmp(&right.word(offset));
	if !order.is_eq() {
		return Some(signed_order(order, state.data[0] != 0));
	}
	if offset == 0 {
		state.edges[0] = left.edges[PREVIOUS];
		state.edges[1] = right.edges[PREVIOUS];
	}
	state.set_word(4, remaining - 1);
	heap.write(id, state);
	None
}

const SUM_LEFT: usize = 0;
const SUM_RIGHT: usize = 1;
const SUM_RESULT: usize = 2;
const SUM_AUXILIARY: usize = 3;
const SUM_PHASE: usize = 0;
const SUM_FLAGS: usize = 1;
const SUM_CARRY: usize = 2;
const SUM_INDEX: usize = 4;
const SUM_LEFT_LENGTH: usize = 8;
const SUM_RIGHT_LENGTH: usize = 12;
const SUM_NONZERO_LENGTH: usize = 16;
const SUM_COMPARE: u8 = 0;
const SUM_CALCULATE: u8 = 1;
const SUM_DONE: u8 = 2;
const SUM_SUBTRACT: u8 = 1;
const SUM_RIGHT_MINUS: u8 = 2;

pub(crate) fn start_sum(
	heap: &mut Heap<'_>,
	left: Id,
	right: Id,
	subtract: bool,
) -> Result<Id, MemoryError> {
	let a = heap.read(left);
	let mut b = heap.read(right);
	b.data[SIGN] ^= u8::from(subtract);
	let difference = a.data[SIGN] != b.data[SIGN];
	let order = a.word(LENGTH).cmp(&b.word(LENGTH));
	let compare = difference && order.is_eq() && a.edges[HEAD] != b.edges[HEAD];
	heap.require(2 + u32::from(compare))?;
	let mut result = Record::new(Kind::BigInt);
	result.data[BUILDING] = 1;
	let mut state = Record::new(Kind::BigIntSum);
	state.edges[SUM_RESULT] = heap.allocate(result)?;
	state.data[SUM_FLAGS] =
		u8::from(difference) | (u8::from(subtract) * SUM_RIGHT_MINUS);
	if compare {
		let mut unsigned_a = a;
		let mut unsigned_b = b;
		unsigned_a.data[SIGN] = 0;
		unsigned_b.data[SIGN] = 0;
		state.edges[SUM_LEFT] = left;
		state.edges[SUM_RIGHT] = right;
		state.edges[SUM_AUXILIARY] =
			compare_start(heap, unsigned_a, unsigned_b)?;
	} else {
		begin_sum(heap, &mut state, a, b, order);
	}
	heap.allocate(state)
}

fn begin_sum(
	heap: &mut Heap<'_>,
	state: &mut Record,
	mut left: Record,
	mut right: Record,
	order: Ordering,
) {
	let subtract = state.data[SUM_FLAGS] & SUM_SUBTRACT != 0;
	if subtract && order.is_lt() {
		core::mem::swap(&mut left, &mut right);
	}
	let result = state.edges[SUM_RESULT];
	let mut magnitude = heap.read(result);
	let zero = subtract && order.is_eq();
	magnitude.data[SIGN] = if zero { 0 } else { left.data[SIGN] };
	heap.write(result, magnitude);
	state.edges[SUM_AUXILIARY] = Id::NONE;
	state.data[SUM_PHASE] = SUM_CALCULATE;
	if !zero {
		state.edges[SUM_LEFT] = left.edges[HEAD];
		state.edges[SUM_RIGHT] = right.edges[HEAD];
		state.set_word(SUM_LEFT_LENGTH, left.word(LENGTH));
		state.set_word(SUM_RIGHT_LENGTH, right.word(LENGTH));
	} else {
		state.edges[SUM_LEFT] = Id::NONE;
		state.edges[SUM_RIGHT] = Id::NONE;
	}
}

fn sum_limb(
	heap: &Heap<'_>,
	state: &mut Record,
	edge: usize,
	length: usize,
	index: u32,
) -> u64 {
	if index >= state.word(length) {
		return 0;
	}
	let chunk = heap.read(state.edges[edge]);
	let offset = index as usize % LIMBS;
	if offset == LIMBS - 1 || index + 1 == state.word(length) {
		state.edges[edge] = chunk.edges[NEXT];
	}
	u64::from(chunk.word(offset * 4))
}

pub(crate) fn sum_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut state = heap.read(id);
	if state.data[SUM_PHASE] == SUM_COMPARE {
		if let Some(order) = compare_step(heap, state.edges[SUM_AUXILIARY]) {
			let left = heap.read(state.edges[SUM_LEFT]);
			let mut right = heap.read(state.edges[SUM_RIGHT]);
			right.data[SIGN] ^=
				u8::from(state.data[SUM_FLAGS] & SUM_RIGHT_MINUS != 0);
			begin_sum(heap, &mut state, left, right, order);
			heap.write(id, state);
		}
		return Ok(None);
	}
	let index = state.word(SUM_INDEX);
	let length = state
		.word(SUM_LEFT_LENGTH)
		.max(state.word(SUM_RIGHT_LENGTH));
	let carry = u64::from(state.data[SUM_CARRY]);
	let result = state.edges[SUM_RESULT];
	let mut magnitude = heap.read(result);
	if index >= length && carry == 0 {
		let length = state.word(SUM_NONZERO_LENGTH);
		let tail = state.edges[SUM_AUXILIARY];
		magnitude.edges[TAIL] = tail;
		magnitude.set_word(LENGTH, length);
		if let Some(mut chunk) = heap.get(tail) {
			chunk.edges[NEXT] = Id::NONE;
			heap.write(tail, chunk);
		} else {
			magnitude.edges[HEAD] = Id::NONE;
			magnitude.data[SIGN] = 0;
		}
		magnitude.data[BUILDING] = 0;
		heap.write(result, magnitude);
		state.edges[SUM_LEFT] = Id::NONE;
		state.edges[SUM_RIGHT] = Id::NONE;
		state.edges[SUM_AUXILIARY] = Id::NONE;
		state.data[SUM_PHASE] = SUM_DONE;
		heap.write(id, state);
		return Ok(Some(result));
	}
	let left = sum_limb(heap, &mut state, SUM_LEFT, SUM_LEFT_LENGTH, index);
	let right = sum_limb(heap, &mut state, SUM_RIGHT, SUM_RIGHT_LENGTH, index);
	let (limb, carry) = if state.data[SUM_FLAGS] & SUM_SUBTRACT != 0 {
		let (difference, borrow) = left.overflowing_sub(right + carry);
		(difference as u32, u8::from(borrow))
	} else {
		let total = left + right + carry;
		(total as u32, (total >> 32) as u8)
	};
	append_limb(heap, result, magnitude, limb)?;
	state.set_word(SUM_INDEX, index + 1);
	state.data[SUM_CARRY] = carry;
	if limb != 0 {
		state.set_word(SUM_NONZERO_LENGTH, index + 1);
		state.edges[SUM_AUXILIARY] = heap.read(result).edges[TAIL];
	}
	heap.write(id, state);
	Ok(None)
}

fn limb_count_valid(heap: &Heap<'_>, length: u32) -> bool {
	length.div_ceil(LIMBS as u32) <= heap.end()
}

fn limb_ref(heap: &Heap<'_>, id: Id) -> bool {
	id == Id::NONE
		|| heap
			.get(id)
			.is_some_and(|chunk| chunk.kind == Kind::BigIntLimbs)
}

fn valid_magnitude(heap: &Heap<'_>, value: Record) -> bool {
	let length = value.word(LENGTH);
	if value.data[SIGN] > 1
		|| value.data[BUILDING] > 1
		|| !limb_count_valid(heap, length)
		|| value.edges[2..].iter().any(|&edge| edge != Id::NONE)
	{
		return false;
	}
	if length == 0 {
		return (value.data[SIGN] == 0 || value.data[BUILDING] == 1)
			&& value.edges[HEAD] == Id::NONE
			&& value.edges[TAIL] == Id::NONE;
	}
	let mut previous = Id::NONE;
	let mut next = value.edges[HEAD];
	for _ in 0..length.div_ceil(LIMBS as u32) {
		let Some(chunk) = heap
			.get(next)
			.filter(|chunk| chunk.kind == Kind::BigIntLimbs)
		else {
			return false;
		};
		if chunk.edges[PREVIOUS] != previous {
			return false;
		}
		previous = next;
		next = chunk.edges[NEXT];
	}
	next == Id::NONE
		&& previous == value.edges[TAIL]
		&& (value.data[BUILDING] != 0
			|| heap.read(previous).word((length as usize - 1) % LIMBS * 4) != 0)
}

fn valid_parse(heap: &Heap<'_>, state: Record) -> bool {
	let phase = state.data[PHASE];
	let index = state.word(INDEX);
	let radix = state.data[RADIX];
	let Some(value) = heap
		.get(state.edges[RESULT])
		.filter(|value| value.kind == Kind::BigInt)
	else {
		return false;
	};
	if !matches!(radix, 2 | 8 | 10 | 16)
		|| state.data[INPUT_MODE] > STRING_TRAILING
		|| !syntax::valid_cursor(heap, state.edges[SOURCE], state.data[OFFSET])
		|| state.edges[3..].iter().any(|&edge| edge != Id::NONE)
	{
		return false;
	}
	if phase == READ {
		return state.edges[CURSOR] == Id::NONE
			&& (value.data[BUILDING] == 1 || state.word(REMAINING) == 0);
	}
	if phase != MULTIPLY
		|| value.data[BUILDING] != 1
		|| !matches!(state.data[INPUT_MODE], LITERAL | STRING_DIGITS)
		|| index > value.word(LENGTH)
		|| !limb_count_valid(heap, index)
		|| state.number(CARRY) >= u64::from(radix)
	{
		return false;
	}
	let mut expected = value.edges[HEAD];
	for _ in 0..index / LIMBS as u32 {
		let Some(chunk) = heap
			.get(expected)
			.filter(|chunk| chunk.kind == Kind::BigIntLimbs)
		else {
			return false;
		};
		expected = chunk.edges[NEXT];
	}
	state.edges[CURSOR] == expected
		&& limb_ref(heap, expected)
		&& (index == value.word(LENGTH) || expected != Id::NONE)
}

fn valid_comparison(heap: &Heap<'_>, state: Record) -> bool {
	let remaining = state.word(4);
	state.data[0] <= 1
		&& limb_count_valid(heap, remaining)
		&& state.edges[2..].iter().all(|&edge| edge == Id::NONE)
		&& state.edges[..2].iter().all(|&tail| {
			let mut tail = tail;
			for _ in 0..remaining.div_ceil(LIMBS as u32) {
				let Some(chunk) = heap
					.get(tail)
					.filter(|chunk| chunk.kind == Kind::BigIntLimbs)
				else {
					return false;
				};
				tail = chunk.edges[PREVIOUS];
			}
			tail == Id::NONE
		})
}

fn valid_sum(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let result = state.edges[SUM_RESULT];
	let Some(result) = heap
		.get(result)
		.filter(|result| result.kind == Kind::BigInt)
	else {
		return false;
	};
	if state.data[SUM_PHASE] == SUM_DONE {
		return ready(result)
			&& state
				.edges
				.iter()
				.enumerate()
				.all(|(index, &edge)| index == SUM_RESULT || edge == Id::NONE);
	}
	let index = state.word(SUM_INDEX);
	let left_length = state.word(SUM_LEFT_LENGTH);
	let right_length = state.word(SUM_RIGHT_LENGTH);
	let length = left_length.max(right_length);
	let nonzero = state.word(SUM_NONZERO_LENGTH);
	let flags = state.data[SUM_FLAGS];
	let carry = state.data[SUM_CARRY];
	let auxiliary = state.edges[SUM_AUXILIARY];
	result.data[BUILDING] == 1
		&& flags <= (SUM_SUBTRACT | SUM_RIGHT_MINUS)
		&& state.edges[4] == Id::NONE
		&& carry <= 1
		&& result.word(LENGTH) == index
		&& if state.data[SUM_PHASE] == SUM_COMPARE {
			index == 0
				&& is(auxiliary, Kind::BigIntCompare)
				&& state.edges[..2]
					.iter()
					.all(|&value| heap.get(value).is_some_and(ready))
		} else {
			state.data[SUM_PHASE] == SUM_CALCULATE
				&& limb_count_valid(heap, length)
				&& index <= length + 1
				&& (index < length || flags & SUM_SUBTRACT == 0 || carry == 0)
				&& nonzero <= index
				&& (if nonzero == 0 {
					auxiliary == Id::NONE
				} else {
					is(auxiliary, Kind::BigIntLimbs)
				})
				&& [(SUM_LEFT, left_length), (SUM_RIGHT, right_length)]
					.into_iter()
					.all(|(edge, size)| {
						let mut cursor = state.edges[edge];
						for _ in index as usize / LIMBS
							..size.div_ceil(LIMBS as u32) as usize
						{
							if index >= size {
								break;
							}
							let Some(chunk) =
								heap.get(cursor).filter(|chunk| {
									chunk.kind == Kind::BigIntLimbs
								})
							else {
								return false;
							};
							cursor = chunk.edges[NEXT];
						}
						cursor == Id::NONE
					})
		}
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	match state.kind {
		Kind::BigInt => valid_magnitude(heap, state),
		Kind::BigIntLimbs => {
			limb_ref(heap, state.edges[NEXT])
				&& limb_ref(heap, state.edges[PREVIOUS])
				&& state.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::BigIntParse => valid_parse(heap, state),
		Kind::BigIntCompare => valid_comparison(heap, state),
		Kind::BigIntSum => valid_sum(heap, state),
		_ => unreachable!(),
	}
}
