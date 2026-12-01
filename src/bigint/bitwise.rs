use super::{
	BUILDING, HEAD, LENGTH, LIMBS, NEXT, SIGN, append_limb, finish,
	limb_count_valid, ready, trim_zero_limb,
};
use crate::MemoryError;
use crate::heap::{Heap, Id, Kind, Record};

const LEFT: usize = 0;
const RIGHT: usize = 1;
const RESULT: usize = 2;
const MODE: usize = 0;
const FLAGS: usize = 1;
const PHASE: usize = 2;
const INDEX: usize = 4;
const LEFT_LENGTH: usize = 8;
const RIGHT_LENGTH: usize = 12;
const LEFT_NEGATIVE: u8 = 1;
const RIGHT_NEGATIVE: u8 = 2;
const LEFT_CARRY: u8 = 4;
const RIGHT_CARRY: u8 = 8;
const RESULT_CARRY: u8 = 16;
const CALCULATE: u8 = 0;
const TRIM: u8 = 1;
const DONE: u8 = 2;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Mode {
	And,
	Or,
	Xor,
	Not,
}

impl Mode {
	fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			0 => Self::And,
			1 => Self::Or,
			2 => Self::Xor,
			3 => Self::Not,
			_ => return None,
		})
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	left: Record,
	right: Option<Record>,
	mode: Mode,
) -> Result<Id, MemoryError> {
	let a = left.data[SIGN] != 0;
	let b = right.is_some_and(|right| right.data[SIGN] != 0);
	let negative = match mode {
		Mode::And => a && b,
		Mode::Or => a || b,
		Mode::Xor => a != b,
		Mode::Not => !a,
	};
	heap.require(2)?;
	let mut magnitude = Record::new(Kind::BigInt);
	magnitude.data[BUILDING] = 1;
	magnitude.data[SIGN] = u8::from(negative);
	let mut frame = Record::new(Kind::BigIntBitwise);
	frame.edges[RESULT] = heap.allocate(magnitude)?;
	frame.edges[LEFT] = left.edges[HEAD];
	frame.set_word(LEFT_LENGTH, left.word(LENGTH));
	if let Some(right) = right {
		frame.edges[RIGHT] = right.edges[HEAD];
		frame.set_word(RIGHT_LENGTH, right.word(LENGTH));
	}
	frame.data[MODE] = mode as u8;
	frame.data[FLAGS] = (u8::from(a) * (LEFT_NEGATIVE | LEFT_CARRY))
		| (u8::from(b) * (RIGHT_NEGATIVE | RIGHT_CARRY))
		| (u8::from(negative) * RESULT_CARRY);
	heap.allocate(frame)
}

fn invert(limb: u32, flags: &mut u8, carry_mask: u8) -> u32 {
	let (digit, carry) =
		(!limb).overflowing_add(u32::from(*flags & carry_mask != 0));
	*flags = (*flags & !carry_mask) | (u8::from(carry) * carry_mask);
	digit
}

fn input(
	heap: &Heap<'_>,
	state: &mut Record,
	edge: usize,
	length: usize,
	index: u32,
	negative: u8,
	carry: u8,
) -> u32 {
	let mut limb = 0;
	if index < state.word(length) {
		let offset = index as usize % LIMBS;
		let chunk = heap.read(state.edges[edge]);
		limb = chunk.word(offset * 4);
		if offset == LIMBS - 1 || index + 1 == state.word(length) {
			state.edges[edge] = chunk.edges[NEXT];
		}
	}
	if state.data[FLAGS] & negative != 0 {
		invert(limb, &mut state.data[FLAGS], carry)
	} else {
		limb
	}
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut state = heap.read(id);
	let output = state.edges[RESULT];
	let magnitude = heap.read(output);
	let index = state.word(INDEX);
	let length = state.word(LEFT_LENGTH).max(state.word(RIGHT_LENGTH));
	match state.data[PHASE] {
		CALCULATE if index > length => state.data[PHASE] = TRIM,
		CALCULATE => {
			let left = input(
				heap,
				&mut state,
				LEFT,
				LEFT_LENGTH,
				index,
				LEFT_NEGATIVE,
				LEFT_CARRY,
			);
			let right = input(
				heap,
				&mut state,
				RIGHT,
				RIGHT_LENGTH,
				index,
				RIGHT_NEGATIVE,
				RIGHT_CARRY,
			);
			let digit = match Mode::decode(state.data[MODE]).unwrap() {
				Mode::And => left & right,
				Mode::Or => left | right,
				Mode::Xor => left ^ right,
				Mode::Not => !left,
			};
			let digit = if magnitude.data[SIGN] == 0 {
				digit
			} else {
				invert(digit, &mut state.data[FLAGS], RESULT_CARRY)
			};
			append_limb(heap, output, magnitude, digit)?;
			state.set_word(INDEX, index + 1);
		}
		TRIM => {
			if !trim_zero_limb(heap, output, magnitude) {
				finish(heap, output);
				state.data[PHASE] = DONE;
			}
		}
		DONE => return Ok(Some(output)),
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(None)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(magnitude) = heap
		.get(state.edges[RESULT])
		.filter(|entry| entry.kind == Kind::BigInt)
	else {
		return false;
	};
	let phase = state.data[PHASE];
	let index = state.word(INDEX);
	let left = state.word(LEFT_LENGTH);
	let right = state.word(RIGHT_LENGTH);
	if state.edges[3..].iter().any(|&edge| edge != Id::NONE)
		|| state.data[FLAGS] >= 32
		|| !limb_count_valid(heap, left)
		|| !limb_count_valid(heap, right)
		|| Mode::decode(state.data[MODE]).is_none()
		|| (state.data[MODE] == Mode::Not as u8 && right != 0)
	{
		return false;
	}
	let length = u64::from(left.max(right)) + 1;
	match phase {
		CALCULATE
			if !ready(magnitude)
				&& u64::from(index) <= length
				&& magnitude.word(LENGTH) == index =>
		{
			[(LEFT, left), (RIGHT, right)]
				.into_iter()
				.all(|(edge, length)| {
					let mut cursor = state.edges[edge];
					if index < length {
						for _ in
							index / LIMBS as u32..length.div_ceil(LIMBS as u32)
						{
							let Some(chunk) =
								heap.get(cursor).filter(|entry| {
									entry.kind == Kind::BigIntLimbs
								})
							else {
								return false;
							};
							cursor = chunk.edges[NEXT];
						}
					}
					cursor == Id::NONE
				})
		}
		TRIM | DONE => {
			ready(magnitude) == (phase == DONE)
				&& u64::from(index) == length
				&& magnitude.word(LENGTH) <= index
				&& state.edges[LEFT] == Id::NONE
				&& state.edges[RIGHT] == Id::NONE
		}
		_ => false,
	}
}
