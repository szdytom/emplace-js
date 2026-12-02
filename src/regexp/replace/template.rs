use super::{Step, append_unit, captures};
use crate::apply_arguments::Request;
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, object, syntax, text};

const WRITER: usize = 0;
const TEMPLATE: usize = 1;
const SEGMENT: usize = 2;
const GROUPS: usize = 3;
const PENDING: usize = 4;
const PHASE: usize = 0;
const TEMPLATE_OFFSET: usize = 1;
const SEGMENT_OFFSET: usize = 2;
const SKIP: usize = 4;
const LEFT: usize = 8;

const SCAN: u8 = 0;
const COPY: u8 = 1;
const NAME: u8 = 2;
const READ_GROUP: u8 = 3;
const CONVERT_GROUP: u8 = 4;

pub(super) fn start(
	heap: &mut Heap<'_>,
	replacement: Id,
	groups: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::RegExpReplaceTemplate);
	let slots = heap
		.get(groups)
		.map_or(0, |value| object::wrapper_slots(heap, value));
	heap.require(3 + slots + u32::from(slots != 0))?;
	state.edges[GROUPS] = if slots == 0 {
		groups
	} else {
		let value = object::wrap(heap, heap.get(groups))?;
		heap.allocate(value)?
	};
	state.edges[WRITER] = text::start_output(heap)?;
	state.edges[TEMPLATE] = heap.read(replacement).edges[0];
	heap.allocate(state)
}

fn segment(state: &mut Record, chunk: Id, skip: u32, left: u32) {
	state.edges[SEGMENT] = chunk;
	state.data[SEGMENT_OFFSET] = 0;
	state.set_word(SKIP, skip);
	state.set_word(LEFT, left);
	state.data[PHASE] = COPY;
}

fn read(
	heap: &Heap<'_>,
	state: Record,
	edge: usize,
	offset: usize,
) -> (u16, Id, u8) {
	text::read_unit(heap, state.edges[edge], state.data[offset])
}

fn position(
	state: &mut Record,
	edge: usize,
	offset: usize,
	chunk: Id,
	byte: u8,
) {
	state.edges[edge] = chunk;
	state.data[offset] = byte;
}

fn digit(unit: u16) -> Option<u8> {
	u8::try_from(unit)
		.ok()
		.filter(u8::is_ascii_digit)
		.map(|byte| byte - b'0')
}

fn substitution(
	heap: &mut Heap<'_>,
	state: &mut Record,
	source: Id,
	captured: Id,
	unit: u16,
	next: Id,
	offset: u8,
) -> Result<bool, MemoryError> {
	let input = heap.read(source);
	let match_position = captures::position(heap, captured);
	let matched = heap.read(captures::matched(heap, captured));
	match u8::try_from(unit).ok() {
		Some(b'&') => segment(state, matched.edges[0], 0, matched.word(0)),
		Some(b'`') => segment(state, input.edges[0], 0, match_position),
		Some(b'\'') => {
			let end = match_position
				.saturating_add(matched.word(0))
				.min(input.word(0));
			segment(state, input.edges[0], end, input.word(0) - end);
		}
		Some(b'<') if state.edges[GROUPS] != Id::NONE => {
			state.edges[PENDING] = text::start_output(heap)?;
			position(state, SEGMENT, SEGMENT_OFFSET, next, offset);
			state.data[PHASE] = NAME;
			return Ok(true);
		}
		Some(b'0'..=b'9') => {
			let first = digit(unit).unwrap();
			let captures = captures::count(heap, captured);
			let mut index = first;
			let mut rest = (next, offset);
			if next != Id::NONE {
				let (look, after, after_offset) =
					text::read_unit(heap, next, offset);
				if let Some(second) = digit(look) {
					let both = first * 10 + second;
					if both != 0 && u64::from(both) <= captures {
						index = both;
						rest = (after, after_offset);
					}
				}
			}
			if index == 0 || u64::from(index) > captures {
				return Ok(false);
			}
			let string = captures::capture_text(heap, captured, index);
			if let Some(string) = heap.get(string) {
				segment(state, string.edges[0], 0, string.word(0));
			}
			position(state, TEMPLATE, TEMPLATE_OFFSET, rest.0, rest.1);
			return Ok(true);
		}
		_ => return Ok(false),
	}
	position(state, TEMPLATE, TEMPLATE_OFFSET, next, offset);
	Ok(true)
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	source: Id,
	captured: Id,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let writer = state.edges[WRITER];
	let result = match state.data[PHASE] {
		SCAN if state.edges[TEMPLATE] == Id::NONE => {
			Step::Done(text::output(heap, writer))
		}
		SCAN => {
			let (unit, mut next, mut offset) =
				read(heap, state, TEMPLATE, TEMPLATE_OFFSET);
			if unit == u16::from(b'$') && next != Id::NONE {
				let (look, after, after_offset) =
					text::read_unit(heap, next, offset);
				if look == u16::from(b'$') {
					(next, offset) = (after, after_offset);
				} else if substitution(
					heap,
					&mut state,
					source,
					captured,
					look,
					after,
					after_offset,
				)? {
					heap.write(id, state);
					return Ok(Step::Pending);
				}
			}
			if !append_unit(heap, writer, unit)? {
				return Ok(Step::Range);
			}
			position(&mut state, TEMPLATE, TEMPLATE_OFFSET, next, offset);
			Step::Pending
		}
		COPY => {
			let skip = state.word(SKIP);
			let left = state.word(LEFT);
			if left == 0 {
				segment(&mut state, Id::NONE, 0, 0);
				state.data[PHASE] = SCAN;
			} else {
				let (unit, next, offset) =
					read(heap, state, SEGMENT, SEGMENT_OFFSET);
				if skip == 0 {
					if !append_unit(heap, writer, unit)? {
						return Ok(Step::Range);
					}
					state.set_word(LEFT, left - 1);
				} else {
					state.set_word(SKIP, skip - 1);
				}
				position(&mut state, SEGMENT, SEGMENT_OFFSET, next, offset);
			}
			Step::Pending
		}
		NAME if state.edges[SEGMENT] == Id::NONE => {
			let (unit, next, offset) =
				read(heap, state, TEMPLATE, TEMPLATE_OFFSET);
			if !append_unit(heap, writer, unit)? {
				return Ok(Step::Range);
			}
			position(&mut state, TEMPLATE, TEMPLATE_OFFSET, next, offset);
			state.edges[PENDING] = Id::NONE;
			state.data[PHASE] = SCAN;
			Step::Pending
		}
		NAME => {
			let (unit, next, offset) =
				read(heap, state, SEGMENT, SEGMENT_OFFSET);
			if unit == u16::from(b'>') {
				position(&mut state, TEMPLATE, TEMPLATE_OFFSET, next, offset);
				position(&mut state, SEGMENT, SEGMENT_OFFSET, Id::NONE, 0);
				state.data[PHASE] = READ_GROUP;
			} else {
				if !append_unit(heap, state.edges[PENDING], unit)? {
					return Ok(Step::Range);
				}
				position(&mut state, SEGMENT, SEGMENT_OFFSET, next, offset);
			}
			Step::Pending
		}
		READ_GROUP => Step::Request(Request::Key {
			receiver: heap.read(state.edges[GROUPS]),
			key: text::output(heap, state.edges[PENDING]),
		}),
		CONVERT_GROUP => {
			Step::Convert(Op::ToString, heap.read(state.edges[PENDING]))
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(result)
}

pub(super) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	match state.data[PHASE] {
		READ_GROUP
			if value.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&value) == Some(Value::Undefined) =>
		{
			state.edges[PENDING] = Id::NONE;
			state.data[PHASE] = SCAN;
		}
		READ_GROUP => {
			state.edges[PENDING] = slot;
			state.data[PHASE] = CONVERT_GROUP;
		}
		CONVERT_GROUP => {
			let string = heap.read(value.edges[1]);
			state.edges[PENDING] = Id::NONE;
			segment(&mut state, string.edges[0], 0, string.word(0));
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [writer, template, segment, groups, pending] = state.edges;
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let phase = state.data[PHASE];
	is(writer, Kind::TextBuilder)
		&& (groups == Id::NONE || is(groups, Kind::Operand))
		&& syntax::valid_cursor(heap, template, state.data[TEMPLATE_OFFSET])
		&& syntax::valid_cursor(heap, segment, state.data[SEGMENT_OFFSET])
		&& (matches!(phase, COPY | NAME) || segment == Id::NONE)
		&& match phase {
			SCAN => {
				pending == Id::NONE
					&& state.word(SKIP) == 0
					&& state.word(LEFT) == 0
			}
			COPY => {
				pending == Id::NONE
					&& (state.word(LEFT) == 0 || segment != Id::NONE)
			}
			NAME | READ_GROUP => {
				groups != Id::NONE && is(pending, Kind::TextBuilder)
			}
			CONVERT_GROUP => groups != Id::NONE && is(pending, Kind::Operand),
			_ => false,
		}
}
