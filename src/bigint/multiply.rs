use super::{
	BUILDING, HEAD, LENGTH, LIMBS, NEXT, SIGN, TAIL, append_limb, finish,
	limb_count_valid, ready, trim_last,
};
use crate::MemoryError;
use crate::heap::{Heap, Id, Kind, Record};

const LEFT: usize = 0;
const RIGHT: usize = 1;
const ROW: usize = 2;
const WRITE: usize = 3;
const RESULT: usize = 4;
const PHASE: usize = 0;
const LEFT_INDEX: usize = 4;
const RIGHT_INDEX: usize = 8;
const LEFT_LENGTH: usize = 12;
const RIGHT_LENGTH: usize = 16;
const CARRY: usize = 20;

const ALLOCATE: u8 = 0;
const MULTIPLY: u8 = 1;
const DONE: u8 = 2;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	left: Record,
	right: Record,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::BigIntMultiply);
	let mut result = Record::new(Kind::BigInt);
	result.data[BUILDING] = 1;
	result.data[SIGN] = left.data[SIGN] ^ right.data[SIGN];
	state.edges[LEFT] = left.edges[HEAD];
	state.edges[RIGHT] = right.edges[HEAD];
	state.edges[RESULT] = heap.allocate(result)?;
	state.set_word(LEFT_LENGTH, left.word(LENGTH));
	state.set_word(RIGHT_LENGTH, right.word(LENGTH));
	heap.allocate(state)
}

fn offset(index: u32) -> usize {
	index as usize % LIMBS * 4
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	right: Record,
) -> Result<Option<Id>, MemoryError> {
	let mut state = heap.read(id);
	let result = state.edges[RESULT];
	let magnitude = heap.read(result);
	let left_length = state.word(LEFT_LENGTH);
	let right_length = state.word(RIGHT_LENGTH);
	let left_index = state.word(LEFT_INDEX);
	let right_index = state.word(RIGHT_INDEX);
	match state.data[PHASE] {
		ALLOCATE => {
			let total = left_length
				.checked_add(right_length)
				.ok_or(MemoryError::UnsupportedCapacity)?;
			if magnitude.word(LENGTH) == total {
				state.edges[ROW] = magnitude.edges[HEAD];
				state.edges[WRITE] = magnitude.edges[HEAD];
				state.data[PHASE] = MULTIPLY;
			} else {
				append_limb(heap, result, magnitude, 0)?;
			}
		}
		MULTIPLY if left_index == left_length => {
			let top = heap.read(magnitude.edges[TAIL]);
			if top.word(offset(magnitude.word(LENGTH) - 1)) == 0 {
				trim_last(heap, result, magnitude);
			}
			finish(heap, result);
			state.edges[..RESULT].fill(Id::NONE);
			state.data[PHASE] = DONE;
		}
		MULTIPLY if right_index == right_length => {
			let current = state.edges[WRITE];
			let mut chunk = heap.read(current);
			chunk.set_word(offset(left_index + right_index), state.word(CARRY));
			heap.write(current, chunk);
			if left_index as usize % LIMBS == LIMBS - 1 {
				state.edges[LEFT] = heap.read(state.edges[LEFT]).edges[NEXT];
				state.edges[ROW] = heap.read(state.edges[ROW]).edges[NEXT];
			}
			state.edges[WRITE] = state.edges[ROW];
			state.edges[RIGHT] = right.edges[HEAD];
			state.set_word(LEFT_INDEX, left_index + 1);
			state.set_word(RIGHT_INDEX, 0);
			state.set_word(CARRY, 0);
		}
		MULTIPLY => {
			let left = heap.read(state.edges[LEFT]);
			let right = heap.read(state.edges[RIGHT]);
			let current = state.edges[WRITE];
			let mut chunk = heap.read(current);
			let index = left_index + right_index;
			let product = u64::from(left.word(offset(left_index)))
				* u64::from(right.word(offset(right_index)))
				+ u64::from(chunk.word(offset(index)))
				+ u64::from(state.word(CARRY));
			chunk.set_word(offset(index), product as u32);
			heap.write(current, chunk);
			state.set_word(CARRY, (product >> 32) as u32);
			if index as usize % LIMBS == LIMBS - 1 {
				state.edges[WRITE] = chunk.edges[NEXT];
			}
			if right_index as usize % LIMBS == LIMBS - 1 {
				state.edges[RIGHT] = right.edges[NEXT];
			}
			state.set_word(RIGHT_INDEX, right_index + 1);
		}
		DONE => return Ok(Some(result)),
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(None)
}

fn cursor_at(heap: &Heap<'_>, mut cursor: Id, index: u32) -> Option<Id> {
	for _ in 0..index / LIMBS as u32 {
		cursor = heap
			.get(cursor)
			.filter(|chunk| chunk.kind == Kind::BigIntLimbs)?
			.edges[NEXT];
	}
	Some(cursor)
}

fn input_cursor(
	heap: &Heap<'_>,
	mut cursor: Id,
	index: u32,
	length: u32,
) -> bool {
	for _ in index / LIMBS as u32..length.div_ceil(LIMBS as u32) {
		let Some(chunk) = heap
			.get(cursor)
			.filter(|chunk| chunk.kind == Kind::BigIntLimbs)
		else {
			return false;
		};
		cursor = chunk.edges[NEXT];
	}
	cursor == Id::NONE
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(result) = heap
		.get(state.edges[RESULT])
		.filter(|entry| entry.kind == Kind::BigInt)
	else {
		return false;
	};
	let phase = state.data[PHASE];
	if phase == DONE {
		return ready(result)
			&& state.edges[..RESULT].iter().all(|&edge| edge == Id::NONE);
	}
	let left_length = state.word(LEFT_LENGTH);
	let right_length = state.word(RIGHT_LENGTH);
	let left = state.word(LEFT_INDEX);
	let right = state.word(RIGHT_INDEX);
	let Some(total) = left_length.checked_add(right_length) else {
		return false;
	};
	if left_length == 0
		|| right_length == 0
		|| !limb_count_valid(heap, left_length)
		|| !limb_count_valid(heap, right_length)
		|| left > left_length
		|| right > right_length
		|| ready(result)
		|| !input_cursor(heap, state.edges[LEFT], left, left_length)
		|| !input_cursor(heap, state.edges[RIGHT], right, right_length)
	{
		return false;
	}
	match phase {
		ALLOCATE => {
			left == 0
				&& right == 0
				&& result.word(LENGTH) <= total
				&& state.edges[ROW] == Id::NONE
				&& state.edges[WRITE] == Id::NONE
		}
		MULTIPLY => {
			result.word(LENGTH) == total
				&& (left < left_length || right == 0)
				&& cursor_at(heap, result.edges[HEAD], left)
					== Some(state.edges[ROW])
				&& cursor_at(
					heap,
					state.edges[ROW],
					left % LIMBS as u32 + right,
				) == Some(state.edges[WRITE])
		}
		_ => false,
	}
}
