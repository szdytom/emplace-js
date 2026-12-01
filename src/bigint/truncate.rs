use super::{
	ArithmeticStart, BUILDING, HEAD, LENGTH, LIMBS, NEXT, SIGN, TAIL,
	append_limb, bit_length, finish, from_number, is_zero, limb_count_valid,
	ready, trim_zero_limb,
};
use crate::MemoryError;
use crate::heap::{Heap, Id, Kind, Record};

const CURSOR: usize = 0;
const OUTPUT: usize = 1;
const PHASE: usize = 0;
const SIGNED: usize = 1;
const NEGATIVE: usize = 2;
const CARRY: usize = 3;
const FINAL_BITS: usize = 4;
const INDEX: usize = 8;
const WIDTH: usize = 12;
const INPUT_LENGTH: usize = 16;
const COPY: u8 = 0;
const NEGATE: u8 = 1;
const TRIM: u8 = 2;
const DONE: u8 = 3;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	value: Id,
	bits: u64,
	signed: bool,
) -> Result<ArithmeticStart, MemoryError> {
	let input = heap.read(value);
	if is_zero(input) {
		return Ok(ArithmeticStart::Value(value));
	}
	if bits == 0 {
		return Ok(ArithmeticStart::Value(from_number(heap, 0.0)?));
	}
	let negative = input.data[SIGN] != 0;
	let used = bit_length(heap, input);
	if (!negative || signed) && used <= bits - u64::from(signed) {
		return Ok(ArithmeticStart::Value(value));
	}
	let Ok(width) = u32::try_from(bits.div_ceil(32)) else {
		return Ok(ArithmeticStart::Range);
	};
	heap.require(2)?;
	let mut output = Record::new(Kind::BigInt);
	output.data[BUILDING] = 1;
	let mut frame = Record::new(Kind::BigIntTruncate);
	frame.edges[CURSOR] = input.edges[HEAD];
	frame.edges[OUTPUT] = heap.allocate(output)?;
	frame.data[SIGNED] = u8::from(signed);
	frame.data[NEGATIVE] = u8::from(negative);
	frame.data[CARRY] = u8::from(negative);
	frame.data[FINAL_BITS] = ((bits - 1) % 32 + 1) as u8;
	frame.set_word(WIDTH, width);
	frame.set_word(INPUT_LENGTH, input.word(LENGTH));
	Ok(ArithmeticStart::Frame(heap.allocate(frame)?))
}

fn complement(limb: u32, state: &mut Record) -> u32 {
	let (digit, carry) = (!limb).overflowing_add(u32::from(state.data[CARRY]));
	state.data[CARRY] = u8::from(carry);
	digit
}

fn last_mask(state: Record, index: u32, width: u32) -> u32 {
	if index + 1 == width {
		u32::MAX >> (32 - state.data[FINAL_BITS])
	} else {
		u32::MAX
	}
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	frame: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut state = heap.read(frame);
	let output = state.edges[OUTPUT];
	let mut value = heap.read(output);
	let cursor = state.edges[CURSOR];
	let index = state.word(INDEX);
	let width = state.word(WIDTH);
	let reads = width.min(state.word(INPUT_LENGTH));
	let offset = index as usize % LIMBS * 4;
	match state.data[PHASE] {
		COPY if index == width => {
			let top = heap
				.read(value.edges[TAIL])
				.word((width - 1) as usize % LIMBS * 4);
			let sign = 1 << (state.data[FINAL_BITS] - 1);
			if state.data[SIGNED] != 0 && top & sign != 0 {
				value.data[SIGN] = 1;
				heap.write(output, value);
				state.edges[CURSOR] = value.edges[HEAD];
				state.set_word(INDEX, 0);
				state.data[CARRY] = 1;
				state.data[PHASE] = NEGATE;
			} else {
				state.data[PHASE] = TRIM;
			}
		}
		COPY => {
			let mut digit = 0;
			if index < reads {
				let chunk = heap.read(cursor);
				digit = chunk.word(offset);
				if index + 1 == reads {
					state.edges[CURSOR] = Id::NONE;
				} else if offset == (LIMBS - 1) * 4 {
					state.edges[CURSOR] = chunk.edges[NEXT];
				}
			}
			if state.data[NEGATIVE] != 0 {
				digit = complement(digit, &mut state);
			}
			append_limb(
				heap,
				output,
				value,
				digit & last_mask(state, index, width),
			)?;
			state.set_word(INDEX, index + 1);
		}
		NEGATE if index == width => state.data[PHASE] = TRIM,
		NEGATE => {
			let mut chunk = heap.read(cursor);
			let digit = complement(chunk.word(offset), &mut state);
			chunk.set_word(offset, digit & last_mask(state, index, width));
			heap.write(cursor, chunk);
			if offset == (LIMBS - 1) * 4 || index + 1 == width {
				state.edges[CURSOR] = chunk.edges[NEXT];
			}
			state.set_word(INDEX, index + 1);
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
	let Some(output) = heap
		.get(state.edges[OUTPUT])
		.filter(|entry| entry.kind == Kind::BigInt)
	else {
		return false;
	};
	let phase = state.data[PHASE];
	let width = state.word(WIDTH);
	let index = state.word(INDEX);
	let input = state.word(INPUT_LENGTH);
	let mut cursor = state.edges[CURSOR];
	if width == 0
		|| index > width
		|| input == 0
		|| !limb_count_valid(heap, input)
		|| !matches!(state.data[FINAL_BITS], 1..=32)
		|| state.data[SIGNED..=CARRY].iter().any(|&flag| flag > 1)
		|| ready(output) != (phase == DONE)
		|| state.edges[2..].iter().any(|&id| id != Id::NONE)
	{
		return false;
	}
	let traversal_length = match phase {
		COPY if output.word(LENGTH) == index && output.data[SIGN] == 0 => {
			if index >= input.min(width) {
				index
			} else {
				input
			}
		}
		NEGATE if output.word(LENGTH) == width && output.data[SIGN] == 1 => {
			width
		}
		TRIM | DONE if index == width && output.word(LENGTH) <= width => index,
		_ => return false,
	};
	if index < traversal_length {
		for _ in index / LIMBS as u32..traversal_length.div_ceil(LIMBS as u32) {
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
