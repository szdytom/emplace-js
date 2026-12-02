use super::{Step, append_unit, captures, template};
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, array, object, syntax, text};

const RESULTS: usize = 0;
const WRITER: usize = 1;
const INPUT: usize = 2;
const CAPTURE: usize = 3;
const TEMP: usize = 4;
const PHASE: usize = 0;
const INPUT_OFFSET: usize = 1;
const INPUT_INDEX: usize = 4;
const NEXT_POSITION: usize = 8;

const NEXT_MATCH: u8 = 0;
const CAPTURE_VALUES: u8 = 1;
const CALL: u8 = 2;
const CONVERT_RESULT: u8 = 3;
const TEMPLATE: u8 = 4;
const APPLY: u8 = 5;
const COPY_GAP: u8 = 6;
const DRAIN: u8 = 7;
const SKIP_MATCH: u8 = 8;
const COPY_SUFFIX: u8 = 9;

pub(super) fn start(
	heap: &mut Heap<'_>,
	source: Id,
	first: Id,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut state = Record::new(Kind::RegExpReplaceRender);
	state.edges[RESULTS] = first;
	state.edges[WRITER] = text::start_output(heap)?;
	state.edges[INPUT] = heap.read(source).edges[0];
	heap.allocate(state)
}

fn next(state: &mut Record, heap: &Heap<'_>) {
	state.edges[RESULTS] = heap.read(state.edges[RESULTS]).edges[0];
	state.edges[CAPTURE] = Id::NONE;
	state.edges[TEMP] = Id::NONE;
	state.data[PHASE] = NEXT_MATCH;
}

fn advance_input(
	heap: &mut Heap<'_>,
	state: &mut Record,
	write: bool,
) -> Result<bool, MemoryError> {
	let (unit, chunk, offset) =
		text::read_unit(heap, state.edges[INPUT], state.data[INPUT_OFFSET]);
	if write && !append_unit(heap, state.edges[WRITER], unit)? {
		return Ok(false);
	}
	state.edges[INPUT] = chunk;
	state.data[INPUT_OFFSET] = offset;
	state.set_word(INPUT_INDEX, state.word(INPUT_INDEX) + 1);
	Ok(true)
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	source: Id,
	replacement: Id,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let length = heap.read(source).word(0);
	let captured = state.edges[CAPTURE];
	let temp = state.edges[TEMP];
	let writer = state.edges[WRITER];
	let index = state.word(INPUT_INDEX);
	let next_position = state.number(NEXT_POSITION);
	state.data[PHASE] = match state.data[PHASE] {
		NEXT_MATCH if state.edges[RESULTS] == Id::NONE => COPY_SUFFIX,
		NEXT_MATCH => {
			state.edges[CAPTURE] = captures::start(heap)?;
			CAPTURE_VALUES
		}
		CAPTURE_VALUES => {
			let (_, _, result) =
				array::indexed_item(heap.read(state.edges[RESULTS]));
			if let Some(step) = captures::step(heap, captured, result) {
				return Ok(step);
			}
			if heap.read(replacement).kind == Kind::Operand {
				state.edges[TEMP] =
					captures::callback_arguments(heap, captured, source)?;
				CALL
			} else {
				let groups = captures::groups(heap, captured);
				if heap.get(groups).is_some_and(object::is_nullish) {
					return Ok(Step::Type);
				}
				state.edges[TEMP] = template::start(heap, replacement, groups)?;
				TEMPLATE
			}
		}
		CALL => {
			return Ok(Step::Call {
				function: heap.read(replacement),
				arguments: temp,
			});
		}
		CONVERT_RESULT => {
			return Ok(Step::Convert(Op::ToString, heap.read(temp)));
		}
		TEMPLATE => match template::step(heap, temp, source, captured)? {
			Step::Done(value) => {
				state.edges[TEMP] = value.edges[1];
				APPLY
			}
			step => return Ok(step),
		},
		APPLY
			if u64::from(captures::position(heap, captured))
				< next_position =>
		{
			next(&mut state, heap);
			NEXT_MATCH
		}
		APPLY => COPY_GAP,
		COPY_GAP if index == captures::position(heap, captured) => {
			text::append_text(heap, writer, temp);
			DRAIN
		}
		COPY_GAP => {
			if !advance_input(heap, &mut state, true)? {
				return Ok(Step::Range);
			}
			COPY_GAP
		}
		DRAIN => match text::step(heap, writer) {
			Ok(text::Build::Running) => DRAIN,
			Ok(text::Build::Done(_)) => {
				let matched =
					heap.read(captures::matched(heap, captured)).word(0);
				let position = captures::position(heap, captured);
				state.set_number(
					NEXT_POSITION,
					u64::from(position) + u64::from(matched),
				);
				SKIP_MATCH
			}
			Err(MemoryError::UnsupportedCapacity) => return Ok(Step::Range),
			Err(error) => return Err(error),
			Ok(text::Build::Invalid) => unreachable!(),
		},
		SKIP_MATCH
			if u64::from(index) < next_position.min(u64::from(length)) =>
		{
			advance_input(heap, &mut state, false)?;
			SKIP_MATCH
		}
		SKIP_MATCH => {
			next(&mut state, heap);
			NEXT_MATCH
		}
		COPY_SUFFIX if index == length => {
			return Ok(Step::Done(text::output(heap, writer)));
		}
		COPY_SUFFIX => {
			if !advance_input(heap, &mut state, true)? {
				return Ok(Step::Range);
			}
			COPY_SUFFIX
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(super) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id, source: Id) {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		CAPTURE_VALUES => captures::receive(
			heap,
			state.edges[CAPTURE],
			slot,
			heap.read(source).word(0),
		),
		CALL => {
			state.edges[TEMP] = slot;
			state.data[PHASE] = CONVERT_RESULT;
		}
		CONVERT_RESULT => {
			state.edges[TEMP] = heap.read(slot).edges[1];
			state.data[PHASE] = APPLY;
		}
		TEMPLATE => template::receive(heap, state.edges[TEMP], slot),
		_ => unreachable!(),
	}
	heap.write(id, state);
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [results, writer, input, captured, temp] = state.edges;
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let phase = state.data[PHASE];
	is(writer, Kind::TextBuilder)
		&& syntax::valid_cursor(heap, input, state.data[INPUT_OFFSET])
		&& (if phase == COPY_SUFFIX {
			results == Id::NONE
		} else {
			phase == NEXT_MATCH && results == Id::NONE
				|| is(results, Kind::ArrayItem)
		})
		&& (if (CAPTURE_VALUES..=SKIP_MATCH).contains(&phase) {
			is(captured, Kind::RegExpReplaceMatch)
		} else {
			captured == Id::NONE
		})
		&& match phase {
			NEXT_MATCH | CAPTURE_VALUES | COPY_SUFFIX => temp == Id::NONE,
			CALL | CONVERT_RESULT => is(temp, Kind::Operand),
			TEMPLATE => is(temp, Kind::RegExpReplaceTemplate),
			APPLY..=SKIP_MATCH => is(temp, Kind::Text),
			_ => false,
		}
}

pub(super) fn valid_with_source(heap: &Heap<'_>, id: Id, source: Id) -> bool {
	let state = heap.read(id);
	let length = heap.read(source).word(0);
	let index = state.word(INPUT_INDEX);
	let phase = state.data[PHASE];
	let next = state.number(NEXT_POSITION);
	index <= length
		&& (index == length) == (state.edges[INPUT] == Id::NONE)
		&& next <= u64::from(length) + u64::from(u32::MAX)
		&& (!matches!(phase, COPY_GAP | DRAIN)
			|| heap.get(state.edges[CAPTURE]).is_some_and(|_| {
				index <= captures::position(heap, state.edges[CAPTURE])
			}))
		&& heap.get(state.edges[CAPTURE]).is_none_or(|_| {
			captures::position(heap, state.edges[CAPTURE]) <= length
		})
}
