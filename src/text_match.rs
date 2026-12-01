use crate::MemoryError;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{syntax, text};

const SOURCE: usize = 0;
const NEEDLE: usize = 1;
const CANDIDATE: usize = 2;
const SOURCE_CURSOR: usize = 3;
const NEEDLE_CURSOR: usize = 4;
const OFFSET: usize = 0;
const MATCHED: usize = 3;
const START: usize = 4;
const INDEX: usize = 8;
const LIMIT: usize = 12;

pub(crate) enum Step {
	Pending,
	Found(Match),
	Done,
}

pub(crate) struct Match {
	pub(crate) index: u32,
	pub(crate) chunk: Id,
	pub(crate) offset: u8,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	source: Id,
	needle: Id,
	start: u32,
	limit: u32,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::TextMatch);
	state.edges[SOURCE] = source;
	state.edges[NEEDLE] = needle;
	state.edges[CANDIDATE] = heap.read(source).edges[0];
	state.set_word(START, start);
	state.set_word(LIMIT, limit);
	if start == 0 {
		reset_comparison(heap, &mut state);
	}
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Step {
	let mut state = heap.read(id);
	let index = state.word(INDEX);
	if let Some(found) = matched(state) {
		return Step::Found(found);
	}
	if index < state.word(START) {
		advance_candidate(heap, &mut state);
		if index + 1 == state.word(START) {
			reset_comparison(heap, &mut state);
		}
	} else {
		let (left, chunk, offset) = read(heap, state, SOURCE_CURSOR);
		let (right, next, next_offset) = read(heap, state, NEEDLE_CURSOR);
		if left == right {
			set_cursor(&mut state, SOURCE_CURSOR, chunk, offset);
			if next == Id::NONE {
				state.data[MATCHED] = 1;
			}
			set_cursor(&mut state, NEEDLE_CURSOR, next, next_offset);
		} else {
			return if next_candidate(heap, id) {
				Step::Pending
			} else {
				Step::Done
			};
		}
	}
	heap.write(id, state);
	matched(state).map_or(Step::Pending, Step::Found)
}

pub(crate) fn matched(state: Record) -> Option<Match> {
	(state.data[MATCHED] != 0).then(|| Match {
		index: state.word(INDEX),
		chunk: state.edges[SOURCE_CURSOR],
		offset: state.data[OFFSET + SOURCE_CURSOR - CANDIDATE],
	})
}

pub(crate) fn valid_split(
	heap: &Heap<'_>,
	state: Record,
	source: Id,
	delimiter_length: u32,
	position: u32,
	piece_end: Option<u32>,
) -> bool {
	let needle = heap.get(state.edges[NEEDLE]);
	state.edges[SOURCE] == source
		&& needle.is_some_and(|text| text.word(0) == delimiter_length)
		&& position <= state.word(INDEX)
		&& piece_end.is_none_or(|end| {
			state.word(INDEX) == end && matched(state).is_some()
		})
}

pub(crate) fn next_candidate(heap: &mut Heap<'_>, id: Id) -> bool {
	let mut state = heap.read(id);
	if state.word(INDEX) == state.word(LIMIT) {
		return false;
	}
	advance_candidate(heap, &mut state);
	reset_comparison(heap, &mut state);
	heap.write(id, state);
	true
}

pub(crate) fn resume_at(
	heap: &mut Heap<'_>,
	id: Id,
	index: u32,
	chunk: Id,
	offset: u8,
) -> bool {
	let mut state = heap.read(id);
	if index > state.word(LIMIT) {
		return false;
	}
	state.set_word(INDEX, index);
	set_cursor(&mut state, CANDIDATE, chunk, offset);
	reset_comparison(heap, &mut state);
	heap.write(id, state);
	true
}

fn read(heap: &Heap<'_>, state: Record, edge: usize) -> (u16, Id, u8) {
	text::read_unit(
		heap,
		state.edges[edge],
		state.data[OFFSET + edge - CANDIDATE],
	)
}

fn set_cursor(state: &mut Record, edge: usize, chunk: Id, offset: u8) {
	state.edges[edge] = chunk;
	state.data[OFFSET + edge - CANDIDATE] = offset;
}

fn advance_candidate(heap: &Heap<'_>, state: &mut Record) {
	let (_, chunk, offset) = read(heap, *state, CANDIDATE);
	set_cursor(state, CANDIDATE, chunk, offset);
	state.set_word(INDEX, state.word(INDEX) + 1);
}

fn reset_comparison(heap: &Heap<'_>, state: &mut Record) {
	state.data[MATCHED] = 0;
	let needle = heap.read(state.edges[NEEDLE]).edges[0];
	let chunk = state.edges[CANDIDATE];
	let offset = state.data[OFFSET];
	set_cursor(state, SOURCE_CURSOR, chunk, offset);
	set_cursor(state, NEEDLE_CURSOR, needle, 0);
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(source) = heap
		.get(state.edges[SOURCE])
		.filter(|r| r.kind == Kind::Text)
	else {
		return false;
	};
	let Some(needle) = heap
		.get(state.edges[NEEDLE])
		.filter(|r| r.kind == Kind::Text)
	else {
		return false;
	};
	let start = state.word(START);
	let index = state.word(INDEX);
	let limit = state.word(LIMIT);
	needle.word(0) != 0
		&& source
			.word(0)
			.checked_sub(needle.word(0))
			.is_some_and(|end| limit <= end)
		&& start <= limit
		&& index <= limit
		&& state.data[MATCHED] <= 1
		&& (state.data[MATCHED] == 0 || index >= start)
		&& (CANDIDATE..=NEEDLE_CURSOR).all(|edge| {
			let id = state.edges[edge];
			let offset = state.data[OFFSET + edge - CANDIDATE];
			let ended = (index < start && edge != CANDIDATE)
				|| (state.data[MATCHED] != 0
					&& (edge == NEEDLE_CURSOR
						|| edge == SOURCE_CURSOR
							&& index + needle.word(0) == source.word(0)));
			(id == Id::NONE) == ended && syntax::valid_cursor(heap, id, offset)
		})
}
