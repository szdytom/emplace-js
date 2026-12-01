use super::{
	BUILDING, HEAD, LENGTH, LIMBS, NEXT, PREVIOUS, SIGN, TAIL, append_limb,
	limb_count_valid,
};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, text};

const CURSOR: usize = 0;
const QUOTIENT: usize = 1;
const OUTPUT: usize = 2;
const PHASE: usize = 0;
const RADIX: usize = 1;
const NEGATIVE: usize = 2;
const REMAINDER: usize = 3;
const INDEX: usize = 4;
const INPUT_LENGTH: usize = 8;

const COPY: u8 = 0;
const DIVIDE: u8 = 1;
const EMIT: u8 = 2;
const PREFIX: u8 = 3;
const DONE: u8 = 4;
const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

pub(crate) fn start(
	heap: &mut Heap<'_>,
	value: Record,
	radix: u8,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut scratch = Record::new(Kind::BigInt);
	scratch.data[BUILDING] = 1;
	let mut state = Record::new(Kind::BigIntFormat);
	state.edges[CURSOR] = value.edges[HEAD];
	state.edges[QUOTIENT] = heap.allocate(scratch)?;
	state.edges[OUTPUT] = heap.allocate(Record::new(Kind::Text))?;
	state.data[RADIX] = radix;
	state.data[NEGATIVE] = value.data[SIGN];
	state.set_word(INPUT_LENGTH, value.word(LENGTH));
	heap.allocate(state)
}

fn divide(state: &mut Record, quotient: Record) {
	state.data[PHASE] = DIVIDE;
	state.data[REMAINDER] = 0;
	state.set_word(INDEX, quotient.word(LENGTH));
	state.edges[CURSOR] = quotient.edges[TAIL];
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	frame: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut state = heap.read(frame);
	let index = state.word(INDEX);
	let current = state.edges[CURSOR];
	let scratch = state.edges[QUOTIENT];
	let mut quotient = heap.read(scratch);
	let output = state.edges[OUTPUT];
	match state.data[PHASE] {
		COPY if index == state.word(INPUT_LENGTH) => {
			divide(&mut state, quotient)
		}
		COPY => {
			let chunk = heap.read(current);
			let offset = index as usize % LIMBS;
			append_limb(heap, scratch, quotient, chunk.word(offset * 4))?;
			if offset == LIMBS - 1 || index + 1 == state.word(INPUT_LENGTH) {
				state.edges[CURSOR] = chunk.edges[NEXT];
			}
			state.set_word(INDEX, index + 1);
		}
		DIVIDE if index == 0 => state.data[PHASE] = EMIT,
		DIVIDE => {
			let mut chunk = heap.read(current);
			let offset = (index as usize - 1) % LIMBS;
			let numerator = (u64::from(state.data[REMAINDER]) << 32)
				| u64::from(chunk.word(offset * 4));
			let radix = u64::from(state.data[RADIX]);
			let digit = (numerator / radix) as u32;
			state.data[REMAINDER] = (numerator % radix) as u8;
			chunk.set_word(offset * 4, digit);
			heap.write(current, chunk);
			if offset == 0 {
				state.edges[CURSOR] = chunk.edges[PREVIOUS];
			}
			if index == quotient.word(LENGTH) && digit == 0 {
				quotient.set_word(LENGTH, index - 1);
				if offset == 0 {
					let tail = chunk.edges[PREVIOUS];
					quotient.edges[TAIL] = tail;
					if let Some(mut previous) = heap.get(tail) {
						previous.edges[NEXT] = Id::NONE;
						heap.write(tail, previous);
					} else {
						quotient.edges[HEAD] = Id::NONE;
					}
				}
				heap.write(scratch, quotient);
			}
			state.set_word(INDEX, index - 1);
		}
		EMIT => {
			text::prepend_ascii(
				heap,
				output,
				DIGITS[usize::from(state.data[REMAINDER])],
			)?;
			if quotient.word(LENGTH) != 0 {
				divide(&mut state, quotient);
			} else {
				state.data[PHASE] = if state.data[NEGATIVE] != 0 {
					PREFIX
				} else {
					DONE
				};
			}
		}
		PREFIX => {
			text::prepend_ascii(heap, output, b'-')?;
			state.data[PHASE] = DONE;
		}
		DONE => return Ok(Some(output)),
		_ => unreachable!(),
	}
	heap.write(frame, state);
	Ok(None)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let basis = state.data[RADIX];
	let index = state.word(INDEX);
	let length = state.word(INPUT_LENGTH);
	let mut cursor = state.edges[CURSOR];
	let Some(quotient) = heap.get(state.edges[QUOTIENT]).filter(|entry| {
		entry.kind == Kind::BigInt
			&& entry.data[BUILDING] == 1
			&& entry.data[SIGN] == 0
	}) else {
		return false;
	};
	if !(2..=36).contains(&basis)
		|| !limb_count_valid(heap, length)
		|| index > length
		|| quotient.word(LENGTH) > length
		|| state.data[NEGATIVE] > 1
		|| state.data[REMAINDER] >= basis
		|| !heap
			.get(state.edges[OUTPUT])
			.is_some_and(|entry| entry.kind == Kind::Text)
		|| state.edges[3..].iter().any(|&edge| edge != Id::NONE)
	{
		return false;
	}
	match state.data[PHASE] {
		COPY if quotient.word(LENGTH) == index => {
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
		}
		DIVIDE if index <= quotient.word(LENGTH) => {
			let mut expected = quotient.edges[HEAD];
			if index != 0 {
				for _ in 0..(index - 1) / LIMBS as u32 {
					let Some(chunk) = heap
						.get(expected)
						.filter(|entry| entry.kind == Kind::BigIntLimbs)
					else {
						return false;
					};
					expected = chunk.edges[NEXT];
				}
				cursor == expected
					&& super::limb_ref(heap, cursor)
					&& cursor != Id::NONE
			} else {
				cursor == Id::NONE
			}
		}
		EMIT | PREFIX | DONE => {
			index == 0
				&& cursor == Id::NONE
				&& (state.data[PHASE] == EMIT || quotient.word(LENGTH) == 0)
		}
		_ => false,
	}
}
