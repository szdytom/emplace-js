use super::Step;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, syntax, text, text_match};

const MATCHER: usize = 0;
const WRITER: usize = 1;
const INPUT: usize = 2;
const TEMPLATE: usize = 3;
const EXTRA: usize = 4;
const PHASE: usize = 0;
const INPUT_OFFSET: usize = 1;
const TEMPLATE_OFFSET: usize = 2;
const EXTRA_OFFSET: usize = 3;
const HAS_MATCH: usize = 4;
const STOP: usize = 5;
const POSITION: usize = 8;
const MATCH_INDEX: usize = 12;
const NEXT_EMPTY_MATCH: usize = 16;
const EXTRA_LEFT: usize = 20;

const FIND: u8 = 0;
const GAP: u8 = 1;
const CALL: u8 = 2;
const COERCE: u8 = 3;
const START_RESULT: u8 = 4;
const COPY_RESULT: u8 = 5;
const REPLACE_TEMPLATE: u8 = 6;
const COPY_SUBSTITUTION: u8 = 7;
const ADVANCE: u8 = 8;

pub(super) fn start(
	heap: &mut Heap<'_>,
	source: Id,
	needle: Id,
) -> Result<Id, MemoryError> {
	let input = heap.read(source);
	let size = heap.read(needle).word(0);
	let mut state = Record::new(Kind::StringReplaceLiteral);
	state.edges[INPUT] = input.edges[0];
	heap.require(2)?;
	if size > 0
		&& let Some(last) = input.word(0).checked_sub(size)
	{
		state.edges[MATCHER] =
			text_match::start(heap, source, needle, 0, last)?;
	}
	heap.allocate(state)
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	source: Id,
	needle: Id,
	replacement: Id,
	all: bool,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let input = heap.read(source);
	let size = heap.read(needle).word(0);
	let writer = state.edges[WRITER];
	let match_index = state.word(MATCH_INDEX);
	let phase = state.data[PHASE];
	let result = match phase {
		FIND => {
			let found = if state.data[STOP] != 0 {
				None
			} else if size == 0 {
				Some(state.word(NEXT_EMPTY_MATCH))
			} else if state.edges[MATCHER] != Id::NONE {
				match text_match::step(heap, state.edges[MATCHER]) {
					text_match::Step::Pending => return Ok(Step::Pending),
					text_match::Step::Found(found) => Some(found.index),
					text_match::Step::Done => None,
				}
			} else {
				None
			};
			if found.is_none() {
				if writer == Id::NONE {
					return Ok(Step::Done(text::operand(source)));
				}
				state.edges[MATCHER] = Id::NONE;
			} else if writer == Id::NONE {
				state.edges[WRITER] = text::start_output(heap)?;
			}
			state.set_word(MATCH_INDEX, found.unwrap_or_else(|| input.word(0)));
			state.data[HAS_MATCH] = u8::from(found.is_some());
			state.data[PHASE] = GAP;
			Step::Pending
		}
		GAP if state.word(POSITION) < match_index => {
			let position = state.word(POSITION);
			let (unit, next, offset) = text::read_unit(
				heap,
				state.edges[INPUT],
				state.data[INPUT_OFFSET],
			);
			if !write_unit(heap, writer, unit)? {
				return Ok(Step::Range);
			}
			set_input(&mut state, next, offset, position + 1);
			Step::Pending
		}
		GAP if state.data[HAS_MATCH] == 0 => {
			Step::Done(text::output(heap, writer))
		}
		GAP => {
			let replacement = heap.read(replacement);
			state.data[PHASE] = if replacement.kind == Kind::Text {
				state.edges[TEMPLATE] = replacement.edges[0];
				REPLACE_TEMPLATE
			} else {
				CALL
			};
			Step::Pending
		}
		CALL => {
			let mut index = Record::new(Kind::Operand);
			Value::Number(f64::from(match_index)).encode(&mut index);
			Step::CallReplacer {
				function: heap.read(replacement),
				arguments: [
					text::operand(needle),
					index,
					text::operand(source),
				],
			}
		}
		COERCE => Step::Convert(heap.read(state.edges[EXTRA])),
		START_RESULT => {
			let result = heap.read(state.edges[EXTRA]);
			set_extra(&mut state, result.edges[0], 0, result.word(0));
			state.data[PHASE] = COPY_RESULT;
			Step::Pending
		}
		COPY_RESULT | COPY_SUBSTITUTION => {
			let left = state.word(EXTRA_LEFT);
			if left == 0 {
				set_extra(&mut state, Id::NONE, 0, 0);
				state.data[PHASE] = if phase == COPY_RESULT {
					ADVANCE
				} else {
					REPLACE_TEMPLATE
				};
			} else {
				let (unit, next, offset) = text::read_unit(
					heap,
					state.edges[EXTRA],
					state.data[EXTRA_OFFSET],
				);
				if !write_unit(heap, writer, unit)? {
					return Ok(Step::Range);
				}
				set_extra(&mut state, next, offset, left - 1);
			}
			Step::Pending
		}
		REPLACE_TEMPLATE if state.edges[TEMPLATE] == Id::NONE => {
			state.data[PHASE] = ADVANCE;
			Step::Pending
		}
		REPLACE_TEMPLATE => substitute(heap, &mut state, input, needle, size)?,
		ADVANCE => {
			let (chunk, offset) = match_end(heap, state, size);
			let end = match_index + size;
			set_input(&mut state, chunk, offset, end);
			if !all || size == 0 && end == input.word(0) {
				state.data[STOP] = 1;
				state.edges[MATCHER] = Id::NONE;
			} else if size == 0 {
				state.set_word(NEXT_EMPTY_MATCH, end + 1);
			} else if !text_match::resume_at(
				heap,
				state.edges[MATCHER],
				end,
				chunk,
				offset,
			) {
				state.edges[MATCHER] = Id::NONE;
			}
			state.data[HAS_MATCH] = 0;
			state.data[PHASE] = FIND;
			Step::Pending
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(result)
}

fn write_unit(
	heap: &mut Heap<'_>,
	writer: Id,
	unit: u16,
) -> Result<bool, MemoryError> {
	match text::write_point(heap, writer, u32::from(unit)) {
		Ok(()) => Ok(true),
		Err(MemoryError::UnsupportedCapacity) => Ok(false),
		Err(error) => Err(error),
	}
}

fn set_input(state: &mut Record, chunk: Id, offset: u8, index: u32) {
	state.edges[INPUT] = chunk;
	state.data[INPUT_OFFSET] = offset;
	state.set_word(POSITION, index);
}

fn set_extra(state: &mut Record, chunk: Id, offset: u8, count: u32) {
	state.edges[EXTRA] = chunk;
	state.data[EXTRA_OFFSET] = offset;
	state.set_word(EXTRA_LEFT, count);
}

fn match_end(heap: &Heap<'_>, state: Record, size: u32) -> (Id, u8) {
	if size == 0 {
		(state.edges[INPUT], state.data[INPUT_OFFSET])
	} else {
		let found =
			text_match::matched(heap.read(state.edges[MATCHER])).unwrap();
		(found.chunk, found.offset)
	}
}

fn substitute(
	heap: &mut Heap<'_>,
	state: &mut Record,
	input: Record,
	needle: Id,
	size: u32,
) -> Result<Step, MemoryError> {
	let (unit, mut next, mut offset) = text::read_unit(
		heap,
		state.edges[TEMPLATE],
		state.data[TEMPLATE_OFFSET],
	);
	if unit == u16::from(b'$') && next != Id::NONE {
		let (look, after, after_offset) = text::read_unit(heap, next, offset);
		let index = state.word(MATCH_INDEX);
		let range = match u8::try_from(look).ok() {
			Some(b'&') => Some((heap.read(needle).edges[0], 0, size)),
			Some(b'`') => Some((input.edges[0], 0, index)),
			Some(b'\'') => {
				let (chunk, offset) = match_end(heap, *state, size);
				Some((chunk, offset, input.word(0) - index - size))
			}
			Some(b'$') => {
				next = after;
				offset = after_offset;
				None
			}
			_ => None,
		};
		if let Some((chunk, offset, count)) = range {
			set_extra(state, chunk, offset, count);
			state.edges[TEMPLATE] = after;
			state.data[TEMPLATE_OFFSET] = after_offset;
			state.data[PHASE] = COPY_SUBSTITUTION;
			return Ok(Step::Pending);
		}
	}
	if !write_unit(heap, state.edges[WRITER], unit)? {
		return Ok(Step::Range);
	}
	state.edges[TEMPLATE] = next;
	state.data[TEMPLATE_OFFSET] = offset;
	Ok(Step::Pending)
}

pub(super) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		CALL => {
			state.edges[EXTRA] = slot;
			state.data[PHASE] = COERCE;
		}
		COERCE => {
			state.edges[EXTRA] = heap.read(slot).edges[1];
			state.data[PHASE] = START_RESULT;
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let [matcher, writer, input, template, extra] = state.edges;
	let phase = state.data[PHASE];
	let extra_offset = state.data[EXTRA_OFFSET];
	let left = state.word(EXTRA_LEFT);
	phase <= ADVANCE
		&& state.data[HAS_MATCH] <= 1
		&& state.data[STOP] <= 1
		&& (phase <= GAP || state.data[HAS_MATCH] == 1)
		&& (matcher == Id::NONE || is(matcher, Kind::TextMatch))
		&& (phase == FIND && writer == Id::NONE
			|| is(writer, Kind::TextBuilder))
		&& syntax::valid_cursor(heap, input, state.data[INPUT_OFFSET])
		&& (matches!(phase, REPLACE_TEMPLATE | COPY_SUBSTITUTION)
			|| template == Id::NONE)
		&& syntax::valid_cursor(heap, template, state.data[TEMPLATE_OFFSET])
		&& match phase {
			COERCE => {
				left == 0 && extra_offset == 0 && is(extra, Kind::Operand)
			}
			START_RESULT => {
				left == 0 && extra_offset == 0 && is(extra, Kind::Text)
			}
			COPY_RESULT | COPY_SUBSTITUTION => {
				(left == 0 || extra != Id::NONE)
					&& syntax::valid_cursor(heap, extra, extra_offset)
			}
			_ => extra == Id::NONE && extra_offset == 0 && left == 0,
		}
}

pub(super) fn valid_with_text(
	heap: &Heap<'_>,
	id: Id,
	source: Id,
	needle: Id,
	replacement: Id,
) -> bool {
	let state = heap.read(id);
	let phase = state.data[PHASE];
	let position = state.word(POSITION);
	let matched = state.word(MATCH_INDEX);
	let length = heap.read(source).word(0);
	let size = heap.read(needle).word(0);
	let matcher = state.edges[MATCHER];
	let has_match = state.data[HAS_MATCH] != 0;
	let functional = heap.read(replacement).kind == Kind::Operand;
	position <= length
		&& matched <= length
		&& (state.edges[INPUT] == Id::NONE) == (position == length)
		&& state.word(NEXT_EMPTY_MATCH) <= length
		&& (phase == FIND
			|| if phase == GAP {
				position <= matched
			} else {
				position == matched
			})
		&& if matcher == Id::NONE {
			!has_match || size == 0
		} else {
			size > 0
				&& heap.get(matcher).is_some_and(|matcher| {
					matcher.kind == Kind::TextMatch
						&& text_match::valid_split(
							heap,
							matcher,
							source,
							size,
							position,
							has_match.then_some(matched),
						)
				})
		}
		&& (!has_match || size <= length - matched)
		&& (phase <= GAP
			|| phase == ADVANCE
			|| functional == matches!(phase, CALL..=COPY_RESULT))
}
