use super::{
	HEAD, LENGTH, LIMBS, NEXT, SIGN, TAIL, from_number, is_zero, multiply,
	ready,
};
use crate::MemoryError;
use crate::heap::{Heap, Id, Kind, Record};

const EXPONENT: usize = 0;
const BASE: usize = 1;
const ACCUMULATOR: usize = 2;
const PRODUCT: usize = 3;
const PHASE: usize = 0;
const OFFSET: usize = 4;
const REMAINING: usize = 8;

const BIT: u8 = 0;
const ACCUMULATE: u8 = 1;
const START_SQUARE: u8 = 2;
const SQUARE: u8 = 3;
const DONE: u8 = 4;

pub(crate) enum Start {
	Value(Id),
	Frame(Id),
	NegativeExponent,
}

fn magnitude_is_one(heap: &Heap<'_>, value: Record) -> bool {
	value.word(LENGTH) == 1 && heap.read(value.edges[HEAD]).word(0) == 1
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	base_id: Id,
	exponent_id: Id,
) -> Result<Start, MemoryError> {
	let exponent = heap.read(exponent_id);
	if exponent.data[SIGN] != 0 {
		return Ok(Start::NegativeExponent);
	}
	if is_zero(exponent) {
		return Ok(Start::Value(from_number(heap, 1.0)?));
	}
	let base = heap.read(base_id);
	if is_zero(base) || magnitude_is_one(heap, exponent) {
		return Ok(Start::Value(base_id));
	}
	let head = exponent.edges[HEAD];
	if magnitude_is_one(heap, base) {
		let odd = heap.read(head).word(0) & 1 != 0;
		let value = if base.data[SIGN] == 0 || odd {
			base_id
		} else {
			from_number(heap, 1.0)?
		};
		return Ok(Start::Value(value));
	}
	let high_index = exponent.word(LENGTH) - 1;
	let high = heap
		.read(exponent.edges[TAIL])
		.word(high_index as usize % LIMBS * 4);
	let bits =
		u64::from(high_index) * 32 + u64::from(32 - high.leading_zeros());
	let mut state = Record::new(Kind::BigIntPower);
	state.edges[EXPONENT] = head;
	state.edges[BASE] = base_id;
	state.set_number(REMAINING, bits);
	Ok(Start::Frame(heap.allocate(state)?))
}

fn advance(heap: &Heap<'_>, state: &mut Record) {
	let remaining = state.number(REMAINING) - 1;
	state.set_number(REMAINING, remaining);
	if remaining == 0 {
		state.edges[EXPONENT] = Id::NONE;
		state.edges[BASE] = Id::NONE;
		state.set_word(OFFSET, 0);
		state.data[PHASE] = DONE;
		return;
	}
	let offset = state.word(OFFSET) + 1;
	if offset as usize == LIMBS * 32 {
		state.edges[EXPONENT] = heap.read(state.edges[EXPONENT]).edges[NEXT];
		state.set_word(OFFSET, 0);
	} else {
		state.set_word(OFFSET, offset);
	}
	state.data[PHASE] = START_SQUARE;
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	frame: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut state = heap.read(frame);
	let base = state.edges[BASE];
	match state.data[PHASE] {
		BIT => {
			let offset = state.word(OFFSET) as usize;
			let chunk = heap.read(state.edges[EXPONENT]);
			let bit = chunk.word(offset / 32 * 4) & (1 << (offset % 32));
			if bit != 0 {
				if state.edges[ACCUMULATOR] == Id::NONE {
					state.edges[ACCUMULATOR] = base;
				} else {
					state.edges[PRODUCT] = multiply::start(
						heap,
						heap.read(state.edges[ACCUMULATOR]),
						heap.read(base),
					)?;
					state.data[PHASE] = ACCUMULATE;
					heap.write(frame, state);
					return Ok(None);
				}
			}
			advance(heap, &mut state);
		}
		START_SQUARE => {
			let base = heap.read(base);
			state.edges[PRODUCT] = multiply::start(heap, base, base)?;
			state.data[PHASE] = SQUARE;
		}
		phase @ (ACCUMULATE | SQUARE) => {
			let Some(product) =
				multiply::step(heap, state.edges[PRODUCT], heap.read(base))?
			else {
				return Ok(None);
			};
			state.edges[PRODUCT] = Id::NONE;
			if phase == ACCUMULATE {
				state.edges[ACCUMULATOR] = product;
				advance(heap, &mut state);
			} else {
				state.edges[BASE] = product;
				state.data[PHASE] = BIT;
			}
		}
		DONE => return Ok(Some(state.edges[ACCUMULATOR])),
		_ => unreachable!(),
	}
	heap.write(frame, state);
	Ok(None)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let remaining = state.number(REMAINING);
	let offset = state.word(OFFSET) as usize;
	let phase = state.data[PHASE];
	let accumulator = state.edges[ACCUMULATOR];
	let product = state.edges[PRODUCT];
	let ready = |id| heap.get(id).is_some_and(ready);
	if state.edges[4] != Id::NONE || phase > DONE || offset >= LIMBS * 32 {
		return false;
	}
	if phase == DONE {
		return remaining == 0
			&& offset == 0
			&& ready(accumulator)
			&& state.edges[EXPONENT] == Id::NONE
			&& state.edges[BASE] == Id::NONE
			&& product == Id::NONE;
	}
	let Some(bits) = remaining.checked_add(offset as u64) else {
		return false;
	};
	let count = bits.div_ceil((LIMBS * 32) as u64);
	if remaining == 0
		|| count > u64::from(heap.end())
		|| !ready(state.edges[BASE])
		|| accumulator != Id::NONE && !ready(accumulator)
		|| phase == ACCUMULATE && accumulator == Id::NONE
		|| if matches!(phase, ACCUMULATE | SQUARE) {
			!heap
				.get(product)
				.is_some_and(|entry| entry.kind == Kind::BigIntMultiply)
		} else {
			product != Id::NONE
		} {
		return false;
	}
	let mut cursor = state.edges[EXPONENT];
	for _ in 0..count {
		let Some(chunk) = heap
			.get(cursor)
			.filter(|entry| entry.kind == Kind::BigIntLimbs)
		else {
			return false;
		};
		cursor = chunk.edges[NEXT];
	}
	cursor == Id::NONE
}
