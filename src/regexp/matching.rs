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
const REPEATS: usize = 3;
const RANGE_OR_NEXT_CHOICE: usize = 4;
const OFFSET: usize = 0;
const SCANNING_CLASS: usize = 1;
const INDEX: usize = 4;
const PREVIOUS: usize = 8;

const REPEAT_PARENT: usize = 0;
const REPEAT_INSTRUCTION: usize = 1;
const ITERATIONS: usize = 4;
const ITERATION_START: usize = 8;

const EVENT_TYPE: usize = 0;
const GROUP_NUMBER: usize = 4;
const EVENT_VALUE: usize = 8;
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

fn canonical(point: u32, flags: u8) -> u32 {
	if flags & IGNORE_CASE == 0 {
		return point;
	}
	let Some(character) = char::from_u32(point) else {
		return point;
	};
	if flags & UNICODE_MODE != 0 {
		return match character {
			'ſ' => u32::from(b's'),
			'ς' => u32::from('σ'),
			_ => only_case(character.to_lowercase(), point),
		};
	}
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

fn space(point: u32) -> bool {
	matches!(point, 0x09..=0x0d | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a
		| 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff)
}

fn in_range(point: u32, first: u32, last: u32, flags: u8) -> bool {
	let range = first..=last;
	if range.contains(&point) {
		return true;
	}
	if flags & IGNORE_CASE == 0 {
		return false;
	}
	let folded = canonical(point, flags);
	if first == last {
		return canonical(first, flags) == folded;
	}
	range.contains(&folded)
		|| char::from_u32(folded).is_some_and(|ch| {
			let alternate = if flags & UNICODE_MODE != 0 {
				only_case(ch.to_uppercase(), folded)
			} else {
				only_case(ch.to_lowercase(), folded)
			};
			range.contains(&alternate) && canonical(alternate, flags) == folded
		})
}

fn range_matches(range: Record, point: u32, flags: u8) -> bool {
	let matched = match range.data[0] {
		value if value == CharacterKind::Literal as u8 => {
			in_range(point, range.word(ARGUMENT), range.word(LIMIT), flags)
		}
		value if value == CharacterKind::Digit as u8 => {
			(0x30..=0x39).contains(&point)
		}
		value if value == CharacterKind::Word as u8 => word(point, flags),
		value if value == CharacterKind::Space as u8 => space(point),
		_ => unreachable!(),
	};
	matched != (range.data[NEGATED] != 0)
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
	let range = if position.data[SCANNING_CLASS] == 0 {
		node.edges[ALTERNATE]
	} else {
		position.edges[RANGE_OR_NEXT_CHOICE]
	};
	let negated = node.data[NEGATED] != 0;
	match heap.get(range) {
		Some(entry) if range_matches(entry, point, flags) => Some(!negated),
		Some(entry) => {
			position.edges[RANGE_OR_NEXT_CHOICE] = entry.edges[0];
			position.data[SCANNING_CLASS] = 1;
			None
		}
		None => Some(negated),
	}
}

fn choose(
	heap: &mut Heap<'_>,
	matcher: &mut Record,
	mut alternative: Record,
) -> Result<(), MemoryError> {
	alternative.edges[RANGE_OR_NEXT_CHOICE] = matcher.edges[CHOICES];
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
		matcher.edges[CHOICES] = alternative.edges[RANGE_OR_NEXT_CHOICE];
		alternative.edges[RANGE_OR_NEXT_CHOICE] = Id::NONE;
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

fn capture_event(
	heap: &mut Heap<'_>,
	previous: Id,
	mode: u8,
	group: u32,
	value: u32,
) -> Result<Id, MemoryError> {
	let mut event = Record::new(Kind::RegExpCapture);
	event.edges[0] = previous;
	event.data[EVENT_TYPE] = mode;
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
	let active = position.edges[REPEATS];
	let current = heap
		.get(active)
		.filter(|state| state.edges[REPEAT_INSTRUCTION] == instruction);
	let count = current.map_or(0, |state| state.word(ITERATIONS));
	let parent = current.map_or(active, |state| state.edges[REPEAT_PARENT]);
	let mut exit = *position;
	exit.edges[INSTRUCTION] = node.edges[ALTERNATE];
	exit.edges[REPEATS] = parent;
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
	body.edges[REPEATS] = heap.allocate(iteration)?;
	body.edges[INSTRUCTION] = node.edges[NEXT];
	if clear {
		body.edges[CAPTURES] =
			capture_event(heap, position.edges[CAPTURES], CLEAR, first, end)?;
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
	let flags = program.data[PROGRAM_FLAGS];
	let unicode = flags & UNICODE_MODE != 0;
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
	let input = Position {
		chunk: position.edges[INPUT_CHUNK],
		offset: position.data[OFFSET],
	};
	let character = input.read(heap, unicode);
	let point = character.map(|(point, _)| point);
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
		Op::Character => point.is_some_and(|point| {
			canonical(point, flags) == canonical(node.word(ARGUMENT), flags)
		}),
		Op::Any => {
			point.is_some_and(|point| flags & DOT_ALL != 0 || !line(point))
		}
		Op::Class => {
			let Some(matched) =
				class_step(heap, &mut position, node, point, flags)
			else {
				heap.write(current, position);
				return Ok(Step::Pending);
			};
			position.data[SCANNING_CLASS] = 0;
			position.edges[RANGE_OR_NEXT_CHOICE] = Id::NONE;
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
				position.edges[CAPTURES],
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
			let repeat = heap.read(position.edges[REPEATS]);
			let start = heap.read(node.edges[NEXT]);
			position.word(INDEX) != repeat.word(ITERATION_START)
				|| repeat.word(ITERATIONS) <= start.word(ARGUMENT)
		}
	};
	if matched {
		position.edges[INSTRUCTION] = node.edges[NEXT];
		if matches!(op, Op::Character | Op::Any | Op::Class) {
			let (point, next) = character.unwrap();
			position.edges[INPUT_CHUNK] = next.chunk;
			position.data[OFFSET] = next.offset;
			position.set_word(INDEX, position.word(INDEX) + width(point));
			position.set_word(PREVIOUS, point);
		}
	} else {
		outcome = fail(heap, &mut matcher, &mut position, program);
	}
	heap.write(current, position);
	heap.write(id, matcher);
	Ok(outcome)
}

pub(super) enum CapturePart {
	Missing,
	Start(u32),
	End(u32),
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
		OPEN if number == group => CapturePart::Start(value),
		CLOSE if number == group => CapturePart::End(value),
		CLEAR if (number..value).contains(&group) => CapturePart::Missing,
		_ => CapturePart::Skip,
	};
	(part, event.edges[0])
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
			let input = Position {
				chunk: record.edges[INPUT_CHUNK],
				offset: record.data[OFFSET],
			};
			optional(heap, record.edges[INSTRUCTION], Kind::RegExpInstruction)
				&& input.valid(heap)
				&& optional(heap, record.edges[CAPTURES], Kind::RegExpCapture)
				&& optional(heap, record.edges[REPEATS], Kind::RegExpIteration)
				&& match record.data[SCANNING_CLASS] {
					0 => optional(
						heap,
						record.edges[RANGE_OR_NEXT_CHOICE],
						Kind::RegExpPosition,
					),
					1 => optional(
						heap,
						record.edges[RANGE_OR_NEXT_CHOICE],
						Kind::RegExpRange,
					),
					_ => false,
				}
		}
		Kind::RegExpIteration => {
			optional(heap, record.edges[REPEAT_PARENT], Kind::RegExpIteration)
				&& heap.get(record.edges[REPEAT_INSTRUCTION]).is_some_and(
					|instruction| {
						instruction.kind == Kind::RegExpInstruction
							&& instruction.data[0] == Op::Repeat as u8
							&& (1..=instruction.word(LIMIT))
								.contains(&record.word(ITERATIONS))
					},
				)
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpCapture => {
			optional(heap, record.edges[0], Kind::RegExpCapture)
				&& record.edges[1..].iter().all(|&edge| edge == Id::NONE)
				&& record.data[EVENT_TYPE] <= CLEAR
				&& record.word(GROUP_NUMBER) != 0
				&& (record.data[EVENT_TYPE] != CLEAR
					|| record.word(GROUP_NUMBER) < record.word(EVENT_VALUE))
		}
		_ => false,
	}
}
