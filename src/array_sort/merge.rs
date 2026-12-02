use crate::MemoryError;
use crate::heap::{Heap, Id, Kind, Record};

const REMAINDER: usize = 0;
const LEFT: usize = 1;
const RIGHT: usize = 2;
const HEAD: usize = 3;
const TAIL: usize = 4;
const PHASE: usize = 0;
const COUNT: usize = 4;
const WIDTH: usize = 8;
const REMAINING: usize = 12;
const LEFT_COUNT: usize = 16;
const RIGHT_COUNT: usize = 20;
const SPLIT_COUNT: usize = 24;

const PREPARE: u8 = 0;
const SPLIT: u8 = 1;
const MERGE: u8 = 2;

pub(super) enum Step {
	Pending,
	Compare,
	Done(Id),
}

pub(super) fn start(
	heap: &mut Heap<'_>,
	head: Id,
	count: u32,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::ArrayMerge);
	state.edges[REMAINDER] = head;
	state.set_word(COUNT, count);
	state.set_word(WIDTH, 1);
	state.set_word(REMAINING, count);
	heap.allocate(state)
}

pub(super) fn pair(heap: &Heap<'_>, id: Id) -> [Record; 2] {
	let state = heap.read(id);
	[LEFT, RIGHT].map(|edge| heap.read(state.edges[edge]))
}

pub(super) fn comparing(heap: &Heap<'_>, id: Id) -> bool {
	let state = heap.read(id);
	state.data[PHASE] == MERGE
		&& state.word(LEFT_COUNT) != 0
		&& state.word(RIGHT_COUNT) != 0
}

pub(super) fn step(heap: &mut Heap<'_>, id: Id) -> Step {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		PREPARE => {
			let width = state.word(WIDTH);
			let remaining = state.word(REMAINING);
			if remaining == 0 {
				let count = state.word(COUNT);
				if width >= count.div_ceil(2) {
					return Step::Done(state.edges[HEAD]);
				}
				state.edges[REMAINDER] = state.edges[HEAD];
				state.edges[HEAD] = Id::NONE;
				state.edges[TAIL] = Id::NONE;
				state.set_word(WIDTH, width * 2);
				state.set_word(REMAINING, count);
			} else {
				let left = width.min(remaining);
				let right = width.min(remaining - left);
				state.edges[LEFT] = state.edges[REMAINDER];
				state.edges[RIGHT] = state.edges[REMAINDER];
				state.edges[REMAINDER] = Id::NONE;
				state.set_word(LEFT_COUNT, left);
				state.set_word(RIGHT_COUNT, right);
				state.set_word(SPLIT_COUNT, left);
				state.set_word(REMAINING, remaining - left - right);
				state.data[PHASE] = SPLIT;
			}
		}
		SPLIT => {
			let count = state.word(SPLIT_COUNT) - 1;
			state.edges[RIGHT] = heap.read(state.edges[RIGHT]).edges[0];
			state.set_word(SPLIT_COUNT, count);
			if count == 0 {
				state.data[PHASE] = MERGE;
			}
		}
		MERGE => match (state.word(LEFT_COUNT), state.word(RIGHT_COUNT)) {
			(0, 0) => {
				state.edges[REMAINDER] = state.edges[RIGHT];
				state.edges[RIGHT] = Id::NONE;
				state.data[PHASE] = PREPARE;
			}
			(0, _) => {
				take(heap, id, state, false);
				return Step::Pending;
			}
			(_, 0) => {
				take(heap, id, state, true);
				return Step::Pending;
			}
			_ => return Step::Compare,
		},
		_ => unreachable!(),
	}
	heap.write(id, state);
	Step::Pending
}

pub(super) fn choose(heap: &mut Heap<'_>, id: Id, left: bool) {
	let state = heap.read(id);
	take(heap, id, state, left);
}

fn take(heap: &mut Heap<'_>, id: Id, mut state: Record, left: bool) {
	let (edge, count) = if left {
		(LEFT, LEFT_COUNT)
	} else {
		(RIGHT, RIGHT_COUNT)
	};
	let selected = state.edges[edge];
	let mut element = heap.read(selected);
	let remaining = state.word(count) - 1;
	state.set_word(count, remaining);
	state.edges[edge] = if left && remaining == 0 {
		Id::NONE
	} else {
		element.edges[0]
	};
	if let Some(mut tail) = heap.get(state.edges[TAIL]) {
		tail.edges[0] = selected;
		heap.write(state.edges[TAIL], tail);
	} else {
		state.edges[HEAD] = selected;
	}
	element.edges[0] = Id::NONE;
	heap.write(selected, element);
	state.edges[TAIL] = selected;
	heap.write(id, state);
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [remainder, left, right, head, tail] = state.edges;
	let count = state.word(COUNT);
	let width = state.word(WIDTH);
	let remaining = state.word(REMAINING);
	let left_count = state.word(LEFT_COUNT);
	let right_count = state.word(RIGHT_COUNT);
	let split = state.word(SPLIT_COUNT);
	(2..=heap.end()).contains(&count)
		&& width.is_power_of_two()
		&& width <= count
		&& u64::from(remaining) + u64::from(left_count) + u64::from(right_count)
			<= u64::from(count)
		&& left_count <= width
		&& right_count <= width
		&& state.edges.iter().all(|&edge| {
			edge == Id::NONE
				|| heap
					.get(edge)
					.is_some_and(|operand| operand.kind == Kind::Operand)
		})
		&& (head == Id::NONE) == (tail == Id::NONE)
		&& match state.data[PHASE] {
			PREPARE => {
				left == Id::NONE
					&& right == Id::NONE
					&& left_count == 0
					&& right_count == 0
					&& split == 0
					&& (remainder == Id::NONE) == (remaining == 0)
			}
			SPLIT => {
				remainder == Id::NONE
					&& left != Id::NONE
					&& right != Id::NONE
					&& (1..=left_count).contains(&split)
			}
			MERGE => {
				remainder == Id::NONE
					&& split == 0
					&& (left == Id::NONE) == (left_count == 0)
					&& (right_count == 0 || right != Id::NONE)
			}
			_ => false,
		}
}
