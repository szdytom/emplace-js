use super::*;
use crate::MemoryError;

const PROGRAM: usize = 0;
const INPUT: usize = 1;
const START_CHUNK: usize = 2;
const CURRENT: usize = 3;
const CHOICES: usize = 4;
const MODE: usize = 0;
const START_OFFSET: usize = 1;
const START_INDEX: usize = 4;
const START_PREVIOUS: usize = 8;
const SEEK_TO: usize = 12;
const SEEK: u8 = 0;
const MATCH: u8 = 1;

const INSTRUCTION: usize = 0;
const INPUT_CHUNK: usize = 1;
const CAPTURES: usize = 2;
const CONTROL: usize = 3;
const SCAN_OR_NEXT_CHOICE: usize = 4;
const OFFSET: usize = 0;
const SCAN: usize = 1;
const REFERENCE_OFFSET: usize = 2;
const ASSERTION_FAILED: usize = 3;
const INDEX: usize = 4;
const PREVIOUS: usize = 8;
const REFERENCE_COUNT: usize = 12;
const CAPTURE_START_INDEX: usize = 16;
const CAPTURE_START_CHUNK: usize = 20;
const CAPTURE_START_OFFSET: usize = 24;
const CAPTURE_END_CHUNK: usize = 28;
const CAPTURE_END_OFFSET: usize = 32;
const CLASS_RANGES: u8 = 1;
const REFERENCE_END: u8 = 2;
const REFERENCE_AFTER_START: u8 = 8;
const REFERENCE_AFTER_END: u8 = 9;
const REFERENCE_TEXT: u8 = 4;
const CLASS_SET: u8 = 5;
const CLASS_STRINGS: u8 = 6;
const CLASS_STRINGS_ALTERNATIVE: u8 = 7;

const REPEAT_PARENT: usize = 0;
const REPEAT_INSTRUCTION: usize = 1;
const ITERATIONS: usize = 4;
const ITERATION_START: usize = 8;

const EVENT_TYPE: usize = 0;
const GROUP_NUMBER: usize = 4;
const EVENT_VALUE: usize = 8;
const OPEN_INPUT: usize = 1;
const OPEN_OFFSET: usize = 1;
const OPEN: u8 = 0;
const CLOSE: u8 = 1;
const CLEAR: u8 = 2;
const NO_POINT: u32 = u32::MAX;

pub(super) enum Step {
	Pending,
	Miss,
	Match { start: u32, end: u32, captures: Id },
}

pub(super) fn start(
	heap: &mut Heap<'_>,
	program: Id,
	input: Id,
	seek: u32,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut matcher = Record::new(Kind::RegExpMatch);
	matcher.edges[PROGRAM] = program;
	matcher.edges[INPUT] = input;
	matcher.edges[START_CHUNK] = heap.read(input).edges[0];
	matcher.edges[CURRENT] =
		heap.allocate(Record::new(Kind::RegExpPosition))?;
	matcher.set_word(SEEK_TO, seek);
	matcher.set_word(START_PREVIOUS, NO_POINT);
	heap.allocate(matcher)
}

fn initial(matcher: Record, entry: Id) -> Record {
	let mut position = Record::new(Kind::RegExpPosition);
	position.edges[INSTRUCTION] = entry;
	position.edges[INPUT_CHUNK] = matcher.edges[START_CHUNK];
	position.data[OFFSET] = matcher.data[START_OFFSET];
	position.set_word(INDEX, matcher.word(START_INDEX));
	position.set_word(PREVIOUS, matcher.word(START_PREVIOUS));
	position
}

fn start_cursor(matcher: Record) -> Position {
	Position {
		chunk: matcher.edges[START_CHUNK],
		offset: matcher.data[START_OFFSET],
	}
}

fn next_start(matcher: &mut Record, point: u32, next: Position) {
	matcher.edges[START_CHUNK] = next.chunk;
	matcher.data[START_OFFSET] = next.offset;
	matcher.set_word(START_INDEX, matcher.word(START_INDEX) + width(point));
	matcher.set_word(START_PREVIOUS, point);
}

fn width(point: u32) -> u32 {
	1 + u32::from(point > 0xffff)
}

fn input_cursor(position: Record) -> Position {
	Position {
		chunk: position.edges[INPUT_CHUNK],
		offset: position.data[OFFSET],
	}
}

fn advance(position: &mut Record, point: u32, next: Position) {
	position.edges[INPUT_CHUNK] = next.chunk;
	position.data[OFFSET] = next.offset;
	position.set_word(INDEX, position.word(INDEX) + width(point));
	position.set_word(PREVIOUS, point);
}

fn line(point: u32) -> bool {
	matches!(point, 0x0a | 0x0d | 0x2028 | 0x2029)
}

fn only_case(mut characters: impl Iterator<Item = char>, original: u32) -> u32 {
	let first = characters.next().unwrap();
	if characters.next().is_none() {
		u32::from(first)
	} else {
		original
	}
}

pub(super) fn canonical(point: u32, flags: u8) -> u32 {
	if flags & IGNORE_CASE == 0 {
		return point;
	}
	if flags & UNICODE_MODE != 0 {
		return unicode::simple_fold(point);
	}
	let Some(character) = char::from_u32(point) else {
		return point;
	};
	let uppercase = only_case(character.to_uppercase(), point);
	if uppercase < 128 && point >= 128 {
		point
	} else {
		uppercase
	}
}

fn word(point: u32, flags: u8) -> bool {
	let point = if flags & UNICODE_MODE != 0 {
		canonical(point, flags)
	} else {
		point
	};
	u8::try_from(point)
		.is_ok_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn in_range(point: u32, first: u32, last: u32, flags: u8) -> bool {
	let range = first..=last;
	if range.contains(&point) {
		return true;
	}
	if flags & IGNORE_CASE == 0 {
		return false;
	}
	if flags & UNICODE_MODE != 0 {
		return unicode::in_case_group(point, |member| range.contains(&member));
	}
	let folded = canonical(point, flags);
	if first == last {
		return canonical(first, flags) == folded;
	}
	range.contains(&folded)
		|| char::from_u32(folded).is_some_and(|ch| {
			let alternate = only_case(ch.to_lowercase(), folded);
			range.contains(&alternate) && canonical(alternate, flags) == folded
		})
}

pub(super) fn range_matches(range: Record, point: u32, flags: u8) -> bool {
	let negated = range.data[NEGATED] != 0;
	let matched = match range.data[0] {
		value if value == CharacterKind::Literal as u8 => {
			in_range(point, range.word(ARGUMENT), range.word(LIMIT), flags)
		}
		value if value == CharacterKind::Digit as u8 => {
			(0x30..=0x39).contains(&point)
		}
		value if value == CharacterKind::Word as u8 => word(point, flags),
		value if value == CharacterKind::Space as u8 => {
			escape::whitespace(point)
		}
		value if value == CharacterKind::Property as u8 => {
			return unicode::matches(
				range.word(ARGUMENT),
				point,
				flags,
				negated,
			);
		}
		_ => unreachable!(),
	};
	matched != negated
}

fn class_step(
	heap: &Heap<'_>,
	position: &mut Record,
	node: Record,
	point: Option<u32>,
	flags: u8,
) -> Option<bool> {
	let Some(point) = point else {
		return Some(false);
	};
	let range = if position.data[SCAN] == 0 {
		node.edges[ALTERNATE]
	} else {
		position.edges[SCAN_OR_NEXT_CHOICE]
	};
	let negated = node.data[NEGATED] != 0;
	match heap.get(range) {
		Some(entry) if range_matches(entry, point, flags) => Some(!negated),
		Some(entry) => {
			position.edges[SCAN_OR_NEXT_CHOICE] = entry.edges[0];
			position.data[SCAN] = CLASS_RANGES;
			None
		}
		None => Some(negated),
	}
}

fn reference_cursor(position: Record) -> Position {
	Position {
		chunk: position.edges[SCAN_OR_NEXT_CHOICE],
		offset: position.data[REFERENCE_OFFSET],
	}
}

fn retreat(
	heap: &Heap<'_>,
	input: Id,
	position: &mut Record,
	point: u32,
	chunk: Id,
	offset: u8,
	unicode: bool,
) {
	position.edges[INPUT_CHUNK] = chunk;
	position.data[OFFSET] = offset;
	let index = position.word(INDEX) - width(point);
	position.set_word(INDEX, index);
	let previous = if index == 0 {
		NO_POINT
	} else {
		text::read_previous(heap, input, chunk, offset, unicode)
			.map_or(NO_POINT, |(point, ..)| point)
	};
	position.set_word(PREVIOUS, previous);
}

fn finish_reference(position: &mut Record, backward: bool) -> Option<bool> {
	let start = position.word(CAPTURE_START_INDEX);
	let end = position.word(REFERENCE_COUNT);
	let remaining = end.saturating_sub(start);
	if remaining == 0 {
		return Some(true);
	}
	if backward {
		position.edges[SCAN_OR_NEXT_CHOICE] =
			Id::new(position.word(CAPTURE_END_CHUNK));
		position.data[REFERENCE_OFFSET] =
			u8::try_from(position.word(CAPTURE_END_OFFSET)).unwrap();
	} else {
		position.edges[SCAN_OR_NEXT_CHOICE] =
			Id::new(position.word(CAPTURE_START_CHUNK));
		position.data[REFERENCE_OFFSET] =
			u8::try_from(position.word(CAPTURE_START_OFFSET)).unwrap();
	}
	position.set_word(REFERENCE_COUNT, remaining);
	position.data[SCAN] = REFERENCE_TEXT;
	None
}

fn backreference_step(
	heap: &Heap<'_>,
	input: Id,
	position: &mut Record,
	group: u32,
	character: Option<(u32, Position)>,
	flags: u8,
	backward: bool,
) -> Option<bool> {
	let mode = position.data[SCAN];
	if mode == 0 {
		position.data[SCAN] = REFERENCE_END;
		position.edges[SCAN_OR_NEXT_CHOICE] = position.edges[CAPTURES];
		return None;
	}
	let unicode = flags & UNICODE_MODE != 0;
	if mode == REFERENCE_TEXT {
		let remaining = position.word(REFERENCE_COUNT);
		if backward {
			let capture = reference_cursor(*position);
			let Some((captured, capture_chunk, capture_offset)) =
				text::read_previous(
					heap,
					input,
					capture.chunk,
					capture.offset,
					unicode,
				)
			else {
				return Some(false);
			};
			let current = input_cursor(*position);
			let Some((point, chunk, offset)) = text::read_previous(
				heap,
				input,
				current.chunk,
				current.offset,
				unicode,
			) else {
				return Some(false);
			};
			let units = width(captured);
			if units > remaining
				|| canonical(captured, flags) != canonical(point, flags)
			{
				return Some(false);
			}
			retreat(heap, input, position, point, chunk, offset, unicode);
			position.edges[SCAN_OR_NEXT_CHOICE] = capture_chunk;
			position.data[REFERENCE_OFFSET] = capture_offset;
			if remaining == units {
				return Some(true);
			}
			position.set_word(REFERENCE_COUNT, remaining - units);
			return None;
		}
		let Some((captured, next_capture)) =
			reference_cursor(*position).read(heap, unicode)
		else {
			return Some(false);
		};
		let Some((point, next)) = character else {
			return Some(false);
		};
		let units = width(captured);
		if units > remaining
			|| canonical(captured, flags) != canonical(point, flags)
		{
			return Some(false);
		}
		advance(position, point, next);
		if remaining == units {
			return Some(true);
		}
		position.edges[SCAN_OR_NEXT_CHOICE] = next_capture.chunk;
		position.data[REFERENCE_OFFSET] = next_capture.offset;
		position.set_word(REFERENCE_COUNT, remaining - units);
		return None;
	}
	if mode != REFERENCE_END
		&& mode != REFERENCE_AFTER_START
		&& mode != REFERENCE_AFTER_END
	{
		return Some(true);
	}
	let (part, previous) =
		capture(heap, position.edges[SCAN_OR_NEXT_CHOICE], group);
	position.edges[SCAN_OR_NEXT_CHOICE] = previous;
	match part {
		CapturePart::Missing => return Some(true),
		CapturePart::Start(start, cursor) => {
			position.set_word(CAPTURE_START_INDEX, start);
			position.set_word(CAPTURE_START_CHUNK, cursor.chunk.get());
			position.set_word(CAPTURE_START_OFFSET, u32::from(cursor.offset));
			match mode {
				REFERENCE_END => {
					position.data[SCAN] = REFERENCE_AFTER_START;
				}
				REFERENCE_AFTER_END => {
					return finish_reference(position, backward);
				}
				_ => {}
			}
		}
		CapturePart::End(end, cursor) => {
			position.set_word(REFERENCE_COUNT, end);
			position.set_word(CAPTURE_END_CHUNK, cursor.chunk.get());
			position.set_word(CAPTURE_END_OFFSET, u32::from(cursor.offset));
			match mode {
				REFERENCE_END => {
					position.data[SCAN] = REFERENCE_AFTER_END;
				}
				REFERENCE_AFTER_START => {
					return finish_reference(position, backward);
				}
				_ => {}
			}
		}
		CapturePart::Skip => {}
	}
	None
}
fn choose(
	heap: &mut Heap<'_>,
	matcher: &mut Record,
	mut alternative: Record,
) -> Result<(), MemoryError> {
	alternative.edges[SCAN_OR_NEXT_CHOICE] = matcher.edges[CHOICES];
	matcher.edges[CHOICES] = heap.allocate(alternative)?;
	Ok(())
}

fn fail(
	heap: &Heap<'_>,
	matcher: &mut Record,
	position: &mut Record,
	program: Record,
) -> Step {
	if let Some(mut alternative) = heap.get(matcher.edges[CHOICES]) {
		matcher.edges[CHOICES] = alternative.edges[SCAN_OR_NEXT_CHOICE];
		alternative.edges[SCAN_OR_NEXT_CHOICE] = Id::NONE;
		if alternative.data[SCAN] == CLASS_STRINGS_ALTERNATIVE {
			let state = alternative.edges[CONTROL];
			alternative.data[SCAN] = CLASS_STRINGS;
			alternative.edges[CONTROL] =
				class_strings::saved_control(heap, state);
			alternative.edges[SCAN_OR_NEXT_CHOICE] = state;
		}
		*position = alternative;
	} else {
		let flags = program.data[PROGRAM_FLAGS];
		if flags & STICKY != 0 {
			return Step::Miss;
		}
		let Some((first, next)) =
			start_cursor(*matcher).read(heap, flags & UNICODE_MODE != 0)
		else {
			return Step::Miss;
		};
		next_start(matcher, first, next);
		*position = initial(*matcher, program.edges[ENTRY]);
	}
	Step::Pending
}

fn match_class_strings(
	heap: &mut Heap<'_>,
	matcher: &mut Record,
	position: &mut Record,
	node: Record,
	first: Option<u32>,
	text: Id,
	flags: u8,
) -> Result<Option<bool>, MemoryError> {
	let input = input_cursor(*position);
	let backward = is_backward(node);
	let state = position.edges[SCAN_OR_NEXT_CHOICE];
	if state == Id::NONE {
		if !backward && !class_strings::can_start(heap, node, first) {
			return Ok(Some(false));
		}
		position.edges[SCAN_OR_NEXT_CHOICE] =
			class_strings::start(heap, input, backward)?;
		position.data[SCAN] = CLASS_STRINGS;
		return Ok(None);
	}
	match class_strings::step(heap, state, node, input, first, text, flags)? {
		class_strings::Step::Pending => Ok(None),
		class_strings::Step::Miss => Ok(Some(false)),
		class_strings::Step::Matched {
			end,
			consumed,
			last_point,
			shorter,
		} => {
			if shorter {
				heap.require(1)?;
				class_strings::choose_shorter(
					heap,
					state,
					position.edges[CONTROL],
				);
				let mut alternative = *position;
				alternative.data[SCAN] = CLASS_STRINGS_ALTERNATIVE;
				alternative.edges[CONTROL] = state;
				choose(heap, matcher, alternative)?;
			}
			if consumed != 0 {
				position.edges[INPUT_CHUNK] = end.chunk;
				position.data[OFFSET] = end.offset;
				if backward {
					let index = position.word(INDEX) - consumed;
					position.set_word(INDEX, index);
					let unicode = flags & UNICODE_MODE != 0;
					let previous = if index == 0 {
						NO_POINT
					} else {
						text::read_previous(
							heap, text, end.chunk, end.offset, unicode,
						)
						.map_or(NO_POINT, |(point, ..)| point)
					};
					position.set_word(PREVIOUS, previous);
				} else {
					position.set_word(INDEX, position.word(INDEX) + consumed);
					position.set_word(PREVIOUS, last_point);
				}
			}
			Ok(Some(true))
		}
	}
}

fn finish_lookahead(
	heap: &Heap<'_>,
	matcher: &mut Record,
	position: &mut Record,
	negated: bool,
) -> bool {
	let body_matched = position.data[ASSERTION_FAILED] == 0;
	if body_matched {
		let captures = position.edges[CAPTURES];
		*position = heap.read(position.edges[CONTROL]);
		matcher.edges[CHOICES] = position.edges[SCAN_OR_NEXT_CHOICE];
		position.edges[SCAN_OR_NEXT_CHOICE] = Id::NONE;
		if !negated {
			position.edges[CAPTURES] = captures;
		}
	}
	position.data[ASSERTION_FAILED] = 0;
	body_matched != negated
}

fn capture_event(
	heap: &mut Heap<'_>,
	position: Record,
	mode: u8,
	group: u32,
	value: u32,
) -> Result<Id, MemoryError> {
	let mut event = Record::new(Kind::RegExpCapture);
	event.edges[0] = position.edges[CAPTURES];
	event.data[EVENT_TYPE] = mode;
	if mode != CLEAR {
		let input = input_cursor(position);
		event.edges[OPEN_INPUT] = input.chunk;
		event.data[OPEN_OFFSET] = input.offset;
	}
	event.set_word(GROUP_NUMBER, group);
	event.set_word(EVENT_VALUE, value);
	heap.allocate(event)
}

fn repeat(
	heap: &mut Heap<'_>,
	matcher: &mut Record,
	position: &mut Record,
	node: Record,
) -> Result<(), MemoryError> {
	let instruction = position.edges[INSTRUCTION];
	let active = position.edges[CONTROL];
	let current = heap.get(active).filter(|state| {
		state.kind == Kind::RegExpIteration
			&& state.edges[REPEAT_INSTRUCTION] == instruction
	});
	let count = current.map_or(0, |state| state.word(ITERATIONS));
	let parent = current.map_or(active, |state| state.edges[REPEAT_PARENT]);
	let mut exit = *position;
	exit.edges[INSTRUCTION] = node.edges[ALTERNATE];
	exit.edges[CONTROL] = parent;
	if count == node.word(LIMIT) {
		*position = exit;
		return Ok(());
	}
	let optional = count >= node.word(ARGUMENT);
	let first = node.word(FIRST_CAPTURE);
	let end = node.word(END_CAPTURE);
	let clear = first < end;
	heap.require(1 + u32::from(optional) + u32::from(clear))?;
	let mut body = *position;
	let mut iteration = Record::new(Kind::RegExpIteration);
	iteration.edges[REPEAT_PARENT] = parent;
	iteration.edges[REPEAT_INSTRUCTION] = instruction;
	iteration.set_word(ITERATIONS, count + 1);
	iteration.set_word(ITERATION_START, position.word(INDEX));
	body.edges[CONTROL] = heap.allocate(iteration)?;
	body.edges[INSTRUCTION] = node.edges[NEXT];
	if clear {
		body.edges[CAPTURES] =
			capture_event(heap, *position, CLEAR, first, end)?;
	}
	if optional && node.data[NEGATED] != 0 {
		choose(heap, matcher, body)?;
		*position = exit;
	} else {
		if optional {
			choose(heap, matcher, exit)?;
		}
		*position = body;
	}
	Ok(())
}

pub(super) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut matcher = heap.read(id);
	let program = heap.read(matcher.edges[PROGRAM]);
	let program_flags = program.data[PROGRAM_FLAGS];
	let unicode = program_flags & UNICODE_MODE != 0;
	let current = matcher.edges[CURRENT];
	if matcher.data[MODE] == SEEK {
		if matcher.word(START_INDEX) < matcher.word(SEEK_TO) {
			let Some((point, next)) = start_cursor(matcher).read(heap, unicode)
			else {
				return Ok(Step::Miss);
			};
			if matcher.word(START_INDEX) + width(point) <= matcher.word(SEEK_TO)
			{
				next_start(&mut matcher, point, next);
				heap.write(id, matcher);
				return Ok(Step::Pending);
			}
		}
		matcher.data[MODE] = MATCH;
		heap.write(current, initial(matcher, program.edges[ENTRY]));
		heap.write(id, matcher);
		return Ok(Step::Pending);
	}
	let mut position = heap.read(current);
	let node = heap.read(position.edges[INSTRUCTION]);
	let op = Op::decode(node.data[0]).unwrap();
	let backward = is_backward(node);
	let flags = (program_flags & !SCOPED_FLAGS) | node.data[LOCAL_FLAGS];
	let input = input_cursor(position);
	let character = input.read(heap, unicode);
	let point = character.map(|(point, _)| point);
	let back_character = if backward {
		text::read_previous(
			heap,
			matcher.edges[INPUT],
			input.chunk,
			input.offset,
			unicode,
		)
	} else {
		None
	};
	let match_point = if backward {
		back_character.map(|(point, _, _)| point)
	} else {
		point
	};
	let mut outcome = Step::Pending;
	let matched = match op {
		Op::Accept => {
			return Ok(Step::Match {
				start: matcher.word(START_INDEX),
				end: position.word(INDEX),
				captures: position.edges[CAPTURES],
			});
		}
		Op::Next => true,
		Op::Choice => {
			let mut alternative = position;
			alternative.edges[INSTRUCTION] = node.edges[ALTERNATE];
			choose(heap, &mut matcher, alternative)?;
			true
		}
		Op::LookAhead => {
			let mut failure = position;
			failure.edges[INSTRUCTION] = node.edges[ALTERNATE];
			failure.data[ASSERTION_FAILED] = 1;
			choose(heap, &mut matcher, failure)?;
			position.edges[CONTROL] = matcher.edges[CHOICES];
			true
		}
		Op::LookAheadEnd => finish_lookahead(
			heap,
			&mut matcher,
			&mut position,
			node.data[NEGATED] != 0,
		),
		Op::Character => match_point.is_some_and(|point| {
			canonical(point, flags) == canonical(node.word(ARGUMENT), flags)
		}),
		Op::Any => match_point
			.is_some_and(|point| flags & DOT_ALL != 0 || !line(point)),
		Op::Class => {
			let matched = if node.data[CLASS_SET_NODE] == 0 {
				class_step(heap, &mut position, node, match_point, flags)
			} else if node.data[CLASS_SET_NODE] == 2 {
				let text_id = matcher.edges[INPUT];
				match_class_strings(
					heap,
					&mut matcher,
					&mut position,
					node,
					match_point,
					text_id,
					flags,
				)?
			} else if let Some(point) = match_point {
				position.data[SCAN] = CLASS_SET;
				class_set::match_step(
					heap,
					&mut position.edges[SCAN_OR_NEXT_CHOICE],
					node.edges[ALTERNATE],
					class_set::Candidate {
						start: input,
						width: 1,
						first: Some(point),
					},
					flags,
				)?
				.map(|included| included != (node.data[NEGATED] != 0))
			} else {
				Some(false)
			};
			let Some(matched) = matched else {
				heap.write(current, position);
				return Ok(Step::Pending);
			};
			position.data[SCAN] = 0;
			position.edges[SCAN_OR_NEXT_CHOICE] = Id::NONE;
			matched
		}
		Op::Backreference => {
			let Some(matched) = backreference_step(
				heap,
				matcher.edges[INPUT],
				&mut position,
				node.word(ARGUMENT),
				character,
				flags,
				backward,
			) else {
				heap.write(current, position);
				return Ok(Step::Pending);
			};
			position.data[SCAN] = 0;
			position.edges[SCAN_OR_NEXT_CHOICE] = Id::NONE;
			matched
		}
		Op::LineStart => {
			position.word(INDEX) == 0
				|| flags & MULTILINE != 0 && line(position.word(PREVIOUS))
		}
		Op::LineEnd => {
			point.is_none_or(|point| flags & MULTILINE != 0 && line(point))
		}
		Op::WordBoundary => {
			let different = word(position.word(PREVIOUS), flags)
				!= word(point.unwrap_or(NO_POINT), flags);
			different != (node.data[NEGATED] != 0)
		}
		Op::CaptureStart | Op::CaptureEnd => {
			let mode = if op == Op::CaptureStart { OPEN } else { CLOSE };
			position.edges[CAPTURES] = capture_event(
				heap,
				position,
				mode,
				node.word(ARGUMENT),
				position.word(INDEX),
			)?;
			true
		}
		Op::Repeat => {
			repeat(heap, &mut matcher, &mut position, node)?;
			heap.write(current, position);
			heap.write(id, matcher);
			return Ok(Step::Pending);
		}
		Op::RepeatEnd => {
			let repeat = heap.read(position.edges[CONTROL]);
			let start = heap.read(node.edges[NEXT]);
			position.word(INDEX) != repeat.word(ITERATION_START)
				|| repeat.word(ITERATIONS) <= start.word(ARGUMENT)
		}
	};
	if matched {
		position.edges[INSTRUCTION] = node.edges[NEXT];
		if matches!(op, Op::Character | Op::Any)
			|| op == Op::Class && node.data[CLASS_SET_NODE] != 2
		{
			if backward {
				let (point, chunk, offset) = back_character.unwrap();
				retreat(
					heap,
					matcher.edges[INPUT],
					&mut position,
					point,
					chunk,
					offset,
					unicode,
				);
			} else {
				let (point, next) = character.unwrap();
				advance(&mut position, point, next);
			}
		}
	} else {
		outcome = fail(heap, &mut matcher, &mut position, program);
	}
	if !matches!(outcome, Step::Miss) {
		heap.write(current, position);
		heap.write(id, matcher);
	}
	Ok(outcome)
}

pub(super) enum CapturePart {
	Missing,
	Start(u32, Position),
	End(u32, Position),
	Skip,
}

pub(super) fn capture(
	heap: &Heap<'_>,
	event: Id,
	group: u32,
) -> (CapturePart, Id) {
	let Some(event) = heap.get(event) else {
		return (CapturePart::Missing, Id::NONE);
	};
	let number = event.word(GROUP_NUMBER);
	let value = event.word(EVENT_VALUE);
	let part = match event.data[EVENT_TYPE] {
		OPEN if number == group => CapturePart::Start(
			value,
			Position {
				chunk: event.edges[OPEN_INPUT],
				offset: event.data[OPEN_OFFSET],
			},
		),
		CLOSE if number == group => CapturePart::End(
			value,
			Position {
				chunk: event.edges[OPEN_INPUT],
				offset: event.data[OPEN_OFFSET],
			},
		),
		CLEAR if (number..value).contains(&group) => CapturePart::Missing,
		_ => CapturePart::Skip,
	};
	(part, event.edges[0])
}

pub(super) fn optional_control(heap: &Heap<'_>, id: Id) -> bool {
	optional(heap, id, Kind::RegExpIteration) || assertion_marker(heap, id)
}

fn assertion_marker(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(|position| {
		position.kind == Kind::RegExpPosition
			&& position.data[ASSERTION_FAILED] == 1
	})
}

fn stored_cursor_valid(
	heap: &Heap<'_>,
	record: Record,
	chunk_word: usize,
	offset_word: usize,
) -> bool {
	u8::try_from(record.word(offset_word)).is_ok_and(|offset| {
		syntax::valid_cursor(heap, Id::new(record.word(chunk_word)), offset)
	})
}

pub(super) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
		Kind::RegExpMatch => {
			ready(heap, record.edges[PROGRAM])
				&& heap.get(record.edges[INPUT]).is_some_and(|input| {
					input.kind == Kind::Text
						&& record.word(START_INDEX) <= input.word(0)
				})
				&& start_cursor(record).valid(heap)
				&& (record.word(START_PREVIOUS) <= 0x10ffff
					|| record.word(START_PREVIOUS) == NO_POINT)
				&& optional(heap, record.edges[CHOICES], Kind::RegExpPosition)
				&& heap.get(record.edges[CURRENT]).is_some_and(|position| {
					position.kind == Kind::RegExpPosition
						&& match record.data[MODE] {
							SEEK => {
								position.edges[INSTRUCTION] == Id::NONE
									&& record.edges[CHOICES] == Id::NONE
							}
							MATCH => is(
								heap,
								position.edges[INSTRUCTION],
								Kind::RegExpInstruction,
							),
							_ => false,
						}
				})
		}
		Kind::RegExpPosition => {
			let instruction = record.edges[INSTRUCTION];
			let control = record.edges[CONTROL];
			let look_end = instruction_is(heap, instruction, Op::LookAheadEnd);
			let string_class = || {
				heap.get(instruction).is_some_and(|node| {
					node.kind == Kind::RegExpInstruction
						&& Op::decode(node.data[0]) == Some(Op::Class)
						&& node.data[CLASS_SET_NODE] == 2
				})
			};
			optional(heap, instruction, Kind::RegExpInstruction)
				&& input_cursor(record).valid(heap)
				&& optional(heap, record.edges[CAPTURES], Kind::RegExpCapture)
				&& if record.data[SCAN] == CLASS_STRINGS_ALTERNATIVE {
					is(heap, control, Kind::RegExpSetCandidate)
				} else {
					optional_control(heap, control)
				}
				&& match record.data[ASSERTION_FAILED] {
					0 => !look_end || assertion_marker(heap, control),
					1 => look_end && record.data[SCAN] == 0,
					_ => false,
				}
				&& match record.data[SCAN] {
					0 => optional(
						heap,
						record.edges[SCAN_OR_NEXT_CHOICE],
						Kind::RegExpPosition,
					),
					CLASS_RANGES => optional(
						heap,
						record.edges[SCAN_OR_NEXT_CHOICE],
						Kind::RegExpRange,
					),
					REFERENCE_END => {
						instruction_is(heap, instruction, Op::Backreference)
							&& optional(
								heap,
								record.edges[SCAN_OR_NEXT_CHOICE],
								Kind::RegExpCapture,
							)
					}
					REFERENCE_AFTER_START => {
						instruction_is(heap, instruction, Op::Backreference)
							&& optional(
								heap,
								record.edges[SCAN_OR_NEXT_CHOICE],
								Kind::RegExpCapture,
							)
							&& stored_cursor_valid(
								heap,
								record,
								CAPTURE_START_CHUNK,
								CAPTURE_START_OFFSET,
							)
					}
					REFERENCE_AFTER_END => {
						instruction_is(heap, instruction, Op::Backreference)
							&& optional(
								heap,
								record.edges[SCAN_OR_NEXT_CHOICE],
								Kind::RegExpCapture,
							)
							&& stored_cursor_valid(
								heap,
								record,
								CAPTURE_END_CHUNK,
								CAPTURE_END_OFFSET,
							)
					}
					REFERENCE_TEXT => {
						instruction_is(heap, instruction, Op::Backreference)
							&& reference_cursor(record).valid(heap)
							&& stored_cursor_valid(
								heap,
								record,
								CAPTURE_START_CHUNK,
								CAPTURE_START_OFFSET,
							)
							&& stored_cursor_valid(
								heap,
								record,
								CAPTURE_END_CHUNK,
								CAPTURE_END_OFFSET,
							)
							&& record.word(REFERENCE_COUNT) != 0
					}
					CLASS_SET => {
						is(
							heap,
							record.edges[SCAN_OR_NEXT_CHOICE],
							Kind::RegExpSetMatch,
						) && heap.get(instruction).is_some_and(|node| {
							node.kind == Kind::RegExpInstruction
								&& Op::decode(node.data[0]) == Some(Op::Class)
								&& node.data[CLASS_SET_NODE] == 1
						})
					}
					CLASS_STRINGS => {
						string_class()
							&& is(
								heap,
								record.edges[SCAN_OR_NEXT_CHOICE],
								Kind::RegExpSetCandidate,
							)
					}
					CLASS_STRINGS_ALTERNATIVE => {
						string_class()
							&& optional(
								heap,
								record.edges[SCAN_OR_NEXT_CHOICE],
								Kind::RegExpPosition,
							)
					}
					_ => false,
				}
		}
		Kind::RegExpIteration => {
			optional_control(heap, record.edges[REPEAT_PARENT])
				&& heap.get(record.edges[REPEAT_INSTRUCTION]).is_some_and(
					|instruction| {
						instruction.kind == Kind::RegExpInstruction
							&& Op::decode(instruction.data[0])
								== Some(Op::Repeat)
							&& (1..=instruction.word(LIMIT))
								.contains(&record.word(ITERATIONS))
					},
				)
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpCapture => {
			optional(heap, record.edges[0], Kind::RegExpCapture)
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
				&& record.word(GROUP_NUMBER) != 0
				&& match record.data[EVENT_TYPE] {
					OPEN => Position {
						chunk: record.edges[OPEN_INPUT],
						offset: record.data[OPEN_OFFSET],
					}
					.valid(heap),
					CLOSE => Position {
						chunk: record.edges[OPEN_INPUT],
						offset: record.data[OPEN_OFFSET],
					}
					.valid(heap),
					CLEAR => {
						record.edges[OPEN_INPUT] == Id::NONE
							&& record.word(GROUP_NUMBER)
								< record.word(EVENT_VALUE)
					}
					_ => false,
				}
		}
		_ => false,
	}
}
