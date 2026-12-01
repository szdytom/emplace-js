use core::cmp::Ordering;

use super::{
	ArithmeticStart, BUILDING, HEAD, LENGTH, LIMBS, NEXT, PREVIOUS, SIGN, TAIL,
	append_limb, compare_start, compare_step, finish, from_number, is_zero,
	limb_ref, ready, trim_last,
};
use crate::MemoryError;
use crate::heap::{Heap, Id, Kind, Record};

const DIVIDEND: usize = 0;
const DIVISOR: usize = 1;
const REMAINDER: usize = 2;
const QUOTIENT: usize = 3;
const CURSORS: usize = 4;
const INPUT: usize = 0;
const OUTPUT: usize = 1;
const WORK: usize = 2;
const OTHER: usize = 3;

const PHASE: usize = 0;
const CARRY: usize = 1;
const SET_BIT: usize = 2;
const INDEX: usize = 4;
const REMAINING: usize = 8;
const ALLOCATE: u8 = 0;
const NEXT_BIT: u8 = 1;
const SHIFT: u8 = 2;
const COMPARE: u8 = 3;
const COMPARE_LIMBS: u8 = 4;
const SUBTRACT: u8 = 5;
const TRIM_REMAINDER: u8 = 6;
const EMIT: u8 = 7;
const TRIM_QUOTIENT: u8 = 8;
const DONE: u8 = 9;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	left: Id,
	right: Id,
	remainder: bool,
) -> Result<ArithmeticStart, MemoryError> {
	let dividend = heap.read(left);
	let divisor = heap.read(right);
	if is_zero(divisor) {
		return Ok(ArithmeticStart::Range);
	}
	if is_zero(dividend) {
		return Ok(ArithmeticStart::Value(left));
	}
	let length = dividend.word(LENGTH);
	let negative =
		dividend.data[SIGN] ^ if remainder { 0 } else { divisor.data[SIGN] };
	if length < divisor.word(LENGTH) {
		return Ok(ArithmeticStart::Value(if remainder {
			left
		} else {
			from_number(heap, 0.0)?
		}));
	}
	if length == 1 {
		let a = heap.read(dividend.edges[HEAD]).word(0);
		let b = heap.read(divisor.edges[HEAD]).word(0);
		let value = f64::from(if remainder { a % b } else { a / b });
		return Ok(ArithmeticStart::Value(from_number(
			heap,
			if negative == 0 { value } else { -value },
		)?));
	}
	heap.require(3 + u32::from(!remainder))?;
	let mut scratch = Record::new(Kind::BigInt);
	scratch.data[BUILDING] = 1;
	let mut state = Record::new(Kind::BigIntDivide);
	state.edges[DIVIDEND] = left;
	state.edges[DIVISOR] = right;
	state.edges[REMAINDER] = heap.allocate(scratch)?;
	if remainder {
		state.data[PHASE] = NEXT_BIT;
	} else {
		scratch.data[SIGN] = negative;
		state.edges[QUOTIENT] = heap.allocate(scratch)?;
	}
	let mut cursors = Record::new(Kind::BigIntDivisionCursors);
	cursors.edges[INPUT] = dividend.edges[TAIL];
	state.edges[CURSORS] = heap.allocate(cursors)?;
	let high = heap
		.read(dividend.edges[TAIL])
		.word(limb_offset(length - 1));
	let bits =
		u64::from(length - 1) * 32 + u64::from(32 - high.leading_zeros());
	state.set_number(REMAINING, bits);
	Ok(ArithmeticStart::Frame(heap.allocate(state)?))
}

fn limb_offset(index: u32) -> usize {
	index as usize % LIMBS * 4
}

fn start_subtract(
	state: &mut Record,
	cursors: &mut Record,
	remainder: Record,
	divisor: Record,
) {
	state.data[PHASE] = SUBTRACT;
	state.data[SET_BIT] = 1;
	state.data[CARRY] = 0;
	state.set_word(INDEX, 0);
	cursors.edges[WORK] = remainder.edges[HEAD];
	cursors.edges[OTHER] = divisor.edges[HEAD];
}

fn trim_top(heap: &mut Heap<'_>, id: Id, magnitude: Record) -> bool {
	let length = magnitude.word(LENGTH);
	if length != 0
		&& heap
			.read(magnitude.edges[TAIL])
			.word(limb_offset(length - 1))
			== 0
	{
		trim_last(heap, id, magnitude);
		return true;
	}
	false
}

fn complete(state: &mut Record, value: Id) {
	state.edges = [Id::NONE, Id::NONE, value, Id::NONE, Id::NONE];
	state.data[PHASE] = DONE;
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	frame: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut state = heap.read(frame);
	let phase = state.data[PHASE];
	let scratch = state.edges[REMAINDER];
	if phase == DONE {
		return Ok(Some(scratch));
	}
	let quotient_id = state.edges[QUOTIENT];
	let cursors_id = state.edges[CURSORS];
	let mut cursors = heap.read(cursors_id);
	let mut remainder = heap.read(scratch);
	let dividend = heap.read(state.edges[DIVIDEND]);
	let divisor = heap.read(state.edges[DIVISOR]);
	let bits = state.number(REMAINING);
	let index = state.word(INDEX);
	match phase {
		ALLOCATE => {
			let quotient = heap.read(quotient_id);
			if quotient.word(LENGTH) < dividend.word(LENGTH) {
				append_limb(heap, quotient_id, quotient, 0)?;
			} else {
				cursors.edges[OUTPUT] = quotient.edges[TAIL];
				state.data[PHASE] = NEXT_BIT;
			}
		}
		NEXT_BIT => {
			let bit = bits - 1;
			let limb = heap
				.read(cursors.edges[INPUT])
				.word(limb_offset((bit / 32) as u32));
			state.data[CARRY] = ((limb >> (bit % 32)) & 1) as u8;
			state.set_word(INDEX, 0);
			cursors.edges[WORK] = remainder.edges[HEAD];
			state.data[SET_BIT] = 0;
			state.data[PHASE] = SHIFT;
		}
		SHIFT if index == remainder.word(LENGTH) => {
			let carry = u32::from(state.data[CARRY]);
			if carry != 0 {
				append_limb(heap, scratch, remainder, carry)?;
			}
			cursors.edges[WORK] = Id::NONE;
			state.data[PHASE] = COMPARE;
		}
		SHIFT => {
			let cursor = cursors.edges[WORK];
			let mut chunk = heap.read(cursor);
			let offset = limb_offset(index);
			let limb = chunk.word(offset);
			chunk.set_word(offset, (limb << 1) | u32::from(state.data[CARRY]));
			heap.write(cursor, chunk);
			state.data[CARRY] = (limb >> 31) as u8;
			state.set_word(INDEX, index + 1);
			if offset == (LIMBS - 1) * 4 {
				cursors.edges[WORK] = chunk.edges[NEXT];
			}
		}
		COMPARE => match remainder.word(LENGTH).cmp(&divisor.word(LENGTH)) {
			Ordering::Less => state.data[PHASE] = EMIT,
			Ordering::Greater => {
				start_subtract(&mut state, &mut cursors, remainder, divisor)
			}
			Ordering::Equal => {
				cursors.edges[OTHER] = compare_start(heap, remainder, divisor)?;
				state.data[PHASE] = COMPARE_LIMBS;
			}
		},
		COMPARE_LIMBS => {
			let Some(order) = compare_step(heap, cursors.edges[OTHER]) else {
				return Ok(None);
			};
			cursors.edges[OTHER] = Id::NONE;
			if order.is_lt() {
				state.data[PHASE] = EMIT;
			} else {
				start_subtract(&mut state, &mut cursors, remainder, divisor);
			}
		}
		SUBTRACT if index == remainder.word(LENGTH) => {
			cursors.edges[WORK] = Id::NONE;
			cursors.edges[OTHER] = Id::NONE;
			state.data[PHASE] = TRIM_REMAINDER;
		}
		SUBTRACT => {
			let cursor = cursors.edges[WORK];
			let mut chunk = heap.read(cursor);
			let offset = limb_offset(index);
			let other = (index < divisor.word(LENGTH))
				.then(|| heap.read(cursors.edges[OTHER]));
			let amount = other.map_or(0, |other| u64::from(other.word(offset)))
				+ u64::from(state.data[CARRY]);
			let (difference, borrow) =
				u64::from(chunk.word(offset)).overflowing_sub(amount);
			chunk.set_word(offset, difference as u32);
			heap.write(cursor, chunk);
			state.data[CARRY] = u8::from(borrow);
			state.set_word(INDEX, index + 1);
			if offset == (LIMBS - 1) * 4 {
				cursors.edges[WORK] = chunk.edges[NEXT];
				cursors.edges[OTHER] =
					other.map_or(Id::NONE, |other| other.edges[NEXT]);
			}
		}
		TRIM_REMAINDER => {
			if !trim_top(heap, scratch, remainder) {
				state.data[PHASE] = EMIT;
			}
		}
		EMIT => {
			let bit = bits - 1;
			let output = cursors.edges[OUTPUT];
			if quotient_id != Id::NONE {
				let mut chunk = heap.read(output);
				if state.data[SET_BIT] != 0 {
					let offset = limb_offset((bit / 32) as u32);
					chunk.set_word(
						offset,
						chunk.word(offset) | (1 << (bit % 32)),
					);
					heap.write(output, chunk);
				}
				if bit.is_multiple_of((32 * LIMBS) as u64) {
					cursors.edges[OUTPUT] = chunk.edges[PREVIOUS];
				}
			}
			if bit.is_multiple_of((32 * LIMBS) as u64) {
				cursors.edges[INPUT] =
					heap.read(cursors.edges[INPUT]).edges[PREVIOUS];
			}
			state.set_number(REMAINING, bit);
			state.data[PHASE] = if bit == 0 { TRIM_QUOTIENT } else { NEXT_BIT };
		}
		TRIM_QUOTIENT if quotient_id == Id::NONE => {
			remainder.data[SIGN] = dividend.data[SIGN];
			heap.write(scratch, remainder);
			finish(heap, scratch);
			complete(&mut state, scratch);
		}
		TRIM_QUOTIENT => {
			let quotient = heap.read(quotient_id);
			if !trim_top(heap, quotient_id, quotient) {
				finish(heap, quotient_id);
				complete(&mut state, quotient_id);
			}
		}
		_ => unreachable!(),
	}
	heap.write(cursors_id, cursors);
	heap.write(frame, state);
	Ok(None)
}

pub(crate) fn valid_cursors(heap: &Heap<'_>, cursors: Record) -> bool {
	cursors.edges[4] == Id::NONE
		&& cursors.edges[..OTHER].iter().all(|&id| limb_ref(heap, id))
		&& (limb_ref(heap, cursors.edges[OTHER])
			|| heap
				.get(cursors.edges[OTHER])
				.is_some_and(|entry| entry.kind == Kind::BigIntCompare))
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let phase = state.data[PHASE];
	let Some(remainder) = heap
		.get(state.edges[REMAINDER])
		.filter(|entry| entry.kind == Kind::BigInt)
	else {
		return false;
	};
	if phase == DONE {
		return ready(remainder)
			&& state
				.edges
				.iter()
				.enumerate()
				.all(|(index, &edge)| index == REMAINDER || edge == Id::NONE);
	}
	let Some(cursors) = heap
		.get(state.edges[CURSORS])
		.filter(|entry| entry.kind == Kind::BigIntDivisionCursors)
	else {
		return false;
	};
	let Some(dividend) = heap
		.get(state.edges[DIVIDEND])
		.filter(|entry| ready(*entry))
	else {
		return false;
	};
	let Some(divisor) = heap
		.get(state.edges[DIVISOR])
		.filter(|entry| ready(*entry) && !is_zero(*entry))
	else {
		return false;
	};
	let length = dividend.word(LENGTH);
	let bits = state.number(REMAINING);
	let index = state.word(INDEX);
	let quotient = heap.get(state.edges[QUOTIENT]);
	let is_limb = |id| id != Id::NONE && limb_ref(heap, id);
	state.data[CARRY] <= 1
		&& state.data[SET_BIT] <= 1
		&& remainder.data[BUILDING] == 1
		&& remainder.data[SIGN] == 0
		&& length >= 2
		&& length >= divisor.word(LENGTH)
		&& remainder.word(LENGTH) <= divisor.word(LENGTH).saturating_add(1)
		&& bits <= u64::from(length) * 32
		&& (if let Some(quotient) = quotient {
			quotient.kind == Kind::BigInt
				&& quotient.data[BUILDING] == 1
				&& (if matches!(phase, ALLOCATE | TRIM_QUOTIENT) {
					quotient.word(LENGTH) <= length
				} else {
					quotient.word(LENGTH) == length
						&& is_limb(cursors.edges[OUTPUT])
				})
		} else {
			phase != ALLOCATE && cursors.edges[OUTPUT] == Id::NONE
		})
		&& if phase == TRIM_QUOTIENT {
			bits == 0
				&& cursors.edges[INPUT] == Id::NONE
				&& cursors.edges[OUTPUT] == Id::NONE
		} else {
			bits != 0
				&& is_limb(cursors.edges[INPUT])
				&& match phase {
					ALLOCATE | NEXT_BIT | COMPARE | TRIM_REMAINDER | EMIT => {
						cursors.edges[WORK] == Id::NONE
							&& cursors.edges[OTHER] == Id::NONE
					}
					SHIFT | SUBTRACT => {
						index <= remainder.word(LENGTH)
							&& (index == remainder.word(LENGTH)
								|| is_limb(cursors.edges[WORK]))
							&& if phase == SHIFT {
								cursors.edges[OTHER] == Id::NONE
							} else {
								index >= divisor.word(LENGTH)
									|| is_limb(cursors.edges[OTHER])
							}
					}
					COMPARE_LIMBS => heap
						.get(cursors.edges[OTHER])
						.is_some_and(|entry| entry.kind == Kind::BigIntCompare),
					_ => false,
				}
		}
}
