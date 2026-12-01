use super::{
	ArithmeticStart, BUILDING, HEAD, LENGTH, LIMBS, NEXT, SIGN, append_limb,
	finish, from_number, is_zero, limb_count_valid, ready, trim_zero_limb,
};
use crate::MemoryError;
use crate::heap::{Heap, Id, Kind, Record};

const INPUT: usize = 0;
const OUTPUT: usize = 1;
const PHASE: usize = 0;
const RIGHT: usize = 1;
const BITS: usize = 2;
const WORDS: usize = 4;
const INDEX: usize = 8;
const INPUT_LENGTH: usize = 12;
const CARRY: usize = 16;
const SKIP: u8 = 0;
const COPY: u8 = 1;
const TRIM: u8 = 2;
const DONE: u8 = 3;

fn absolute_count(heap: &Heap<'_>, count: Record) -> Option<u64> {
	let length = count.word(LENGTH);
	if length > 2 {
		return None;
	}
	let chunk = heap.read(count.edges[HEAD]);
	let low = u64::from(chunk.word(0));
	Some(if length == 2 {
		low | (u64::from(chunk.word(4)) << 32)
	} else {
		low
	})
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	value_id: Id,
	count_id: Id,
	right: bool,
) -> Result<ArithmeticStart, MemoryError> {
	let value = heap.read(value_id);
	let count = heap.read(count_id);
	if is_zero(value) || is_zero(count) {
		return Ok(ArithmeticStart::Value(value_id));
	}
	let right = right ^ (count.data[SIGN] != 0);
	let count = absolute_count(heap, count);
	let length = value.word(LENGTH);
	if right && count.is_none_or(|count| count >= u64::from(length) * 32) {
		let rounded = if value.data[SIGN] == 0 { 0.0 } else { -1.0 };
		return Ok(ArithmeticStart::Value(from_number(heap, rounded)?));
	}
	let Some(count) = count else {
		return Ok(ArithmeticStart::Range);
	};
	let words = count / 32;
	if !right && words + u64::from(length) + 1 > u64::from(u32::MAX) {
		return Ok(ArithmeticStart::Range);
	}
	heap.require(2)?;
	let mut output = Record::new(Kind::BigInt);
	output.data[BUILDING] = 1;
	output.data[SIGN] = value.data[SIGN];
	let mut state = Record::new(Kind::BigIntShift);
	state.edges[INPUT] = value.edges[HEAD];
	state.edges[OUTPUT] = heap.allocate(output)?;
	state.data[RIGHT] = u8::from(right);
	state.data[BITS] = (count % 32) as u8;
	state.set_word(WORDS, words as u32);
	state.set_word(INPUT_LENGTH, length);
	Ok(ArithmeticStart::Frame(heap.allocate(state)?))
}

fn consume(state: &mut Record, chunk: Record, index: u32) {
	let next = index + 1;
	if (next as usize).is_multiple_of(LIMBS) || next == state.word(INPUT_LENGTH)
	{
		state.edges[INPUT] = chunk.edges[NEXT];
	}
	state.set_word(INDEX, next);
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	frame: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut state = heap.read(frame);
	let output = state.edges[OUTPUT];
	let value = heap.read(output);
	let index = state.word(INDEX);
	let words = state.word(WORDS);
	let bits = state.data[BITS];
	let length = state.word(INPUT_LENGTH);
	let carry = state.word(CARRY);
	let right = state.data[RIGHT] != 0;
	let offset = index as usize % LIMBS * 4;
	match state.data[PHASE] {
		SKIP if words == 0 => {
			if right {
				let limb = heap.read(state.edges[INPUT]).word(offset);
				let low_mask = (1u32 << bits) - 1;
				let discarded = carry != 0 || limb & low_mask != 0;
				state.set_word(
					CARRY,
					u32::from(discarded && value.data[SIGN] != 0),
				);
			}
			state.data[PHASE] = COPY;
		}
		SKIP => {
			if right {
				let chunk = heap.read(state.edges[INPUT]);
				let discarded = carry != 0 || chunk.word(offset) != 0;
				state.set_word(CARRY, u32::from(discarded));
				consume(&mut state, chunk, index);
			} else {
				append_limb(heap, output, value, 0)?;
			}
			state.set_word(WORDS, words - 1);
		}
		COPY if index == length => {
			if carry != 0 {
				append_limb(heap, output, value, carry)?;
			}
			state.set_word(CARRY, 0);
			state.data[PHASE] = TRIM;
		}
		COPY => {
			let chunk = heap.read(state.edges[INPUT]);
			let limb = chunk.word(offset);
			let shifted = if right {
				let high = if bits == 0 || index + 1 == length {
					0
				} else if offset == (LIMBS - 1) * 4 {
					heap.read(chunk.edges[NEXT]).word(0)
				} else {
					chunk.word(offset + 4)
				};
				let part =
					((u64::from(high) << 32 | u64::from(limb)) >> bits) as u32;
				u64::from(part) + u64::from(carry)
			} else {
				(u64::from(limb) << bits) | u64::from(carry)
			};
			append_limb(heap, output, value, shifted as u32)?;
			state.set_word(CARRY, (shifted >> 32) as u32);
			consume(&mut state, chunk, index);
		}
		TRIM => {
			if !trim_zero_limb(heap, output, value) {
				finish(heap, output);
				state.data[PHASE] = DONE;
			}
		}
		DONE => return Ok(Some(output)),
		_ => unreachable!(),
	}
	heap.write(frame, state);
	Ok(None)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(value) = heap
		.get(state.edges[OUTPUT])
		.filter(|entry| entry.kind == Kind::BigInt)
	else {
		return false;
	};
	let length = state.word(INPUT_LENGTH);
	let index = state.word(INDEX);
	let words = state.word(WORDS);
	let carry = state.word(CARRY);
	let right = state.data[RIGHT] != 0;
	let phase = state.data[PHASE];
	if state.edges[2..].iter().any(|&edge| edge != Id::NONE)
		|| state.data[RIGHT] > 1
		|| state.data[BITS] >= 32
		|| length == 0
		|| !limb_count_valid(heap, length)
		|| index > length
		|| ready(value) != (phase == DONE)
		|| (right
			&& (carry > 1
				|| u64::from(value.word(LENGTH)) > u64::from(index) + 1))
		|| (!right
			&& u64::from(value.word(LENGTH))
				+ u64::from(words)
				+ u64::from(length - index)
				+ u64::from(phase <= COPY)
				> u64::from(u32::MAX))
	{
		return false;
	}
	let mut cursor = state.edges[INPUT];
	if index < length {
		for _ in index / LIMBS as u32..length.div_ceil(LIMBS as u32) {
			let Some(chunk) = heap
				.get(cursor)
				.filter(|entry| entry.kind == Kind::BigIntLimbs)
			else {
				return false;
			};
			cursor = chunk.edges[NEXT];
		}
	}
	cursor == Id::NONE
		&& match phase {
			SKIP if right => {
				index < length && words < length - index && is_zero(value)
			}
			SKIP => index == 0 && carry == 0,
			COPY => words == 0,
			TRIM | DONE => index == length && words == 0 && carry == 0,
			_ => false,
		}
}
