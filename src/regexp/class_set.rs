use super::*;

const PARENT: usize = 0;
const EXPRESSION: usize = 1;
const INSTRUCTION: usize = 2;
const MODE: usize = 0;
const AWAITING_OPERAND: usize = 1;
const COMPLEMENT: usize = 2;
const STRING: usize = 3;
const ALTERNATIVES: usize = 4;
const MAY_CONTAIN_STRINGS: usize = 1;
const MAX_WIDTH: usize = 4;
const PROPERTY_ID: usize = 0;

const EMPTY: u8 = 0;
const SINGLE: u8 = 1;
const UNION: u8 = 2;
const INTERSECTION: u8 = 3;
const SUBTRACTION: u8 = 4;
const NEGATION: u8 = 5;

const LEFT: usize = 0;
const RIGHT: usize = 1;
const PHASE: usize = 0;
const RESULT: usize = 1;
const RANGE_CURSOR: usize = 2;
const TEXT_CURSOR: usize = 3;
const TEXT_OFFSET: usize = 2;
const PROPERTY_NODE: usize = 4;
const PROPERTY_REMAINING: usize = 8;
const READ_LEFT: u8 = 0;
const APPLY_LEFT: u8 = 1;
const READ_RIGHT: u8 = 2;
const APPLY_RIGHT: u8 = 3;

pub(super) enum Compile {
	Advance { frame: Id, input: Position },
	Close(Position),
	Invalid,
}

pub(super) fn start(
	heap: &mut Heap<'_>,
	instruction: Id,
	parent: Id,
	complement: bool,
) -> Result<Id, MemoryError> {
	let mut frame = Record::new(Kind::RegExpSetCompile);
	frame.edges[PARENT] = parent;
	frame.edges[INSTRUCTION] = instruction;
	frame.data[COMPLEMENT] = u8::from(complement);
	heap.allocate(frame)
}

fn expression(
	heap: &mut Heap<'_>,
	op: u8,
	left: Id,
	right: Id,
) -> Result<Id, MemoryError> {
	let mut node = Record::new(Kind::RegExpSetExpression);
	node.data[0] = op;
	node.edges[LEFT] = left;
	node.edges[RIGHT] = right;
	let (left_width, left_strings) = contents(heap, left);
	let (right_width, right_strings) = contents(heap, right);
	let (width, strings) = match op {
		UNION => (left_width.max(right_width), left_strings || right_strings),
		INTERSECTION => {
			(left_width.min(right_width), left_strings && right_strings)
		}
		SUBTRACTION => (left_width, left_strings),
		NEGATION => (1, false),
		_ => unreachable!(),
	};
	node.data[MAY_CONTAIN_STRINGS] = u8::from(strings);
	node.set_word(MAX_WIDTH, width);
	heap.allocate(node)
}

fn contents(heap: &Heap<'_>, id: Id) -> (u32, bool) {
	let Some(value) = heap.get(id) else {
		return (0, false);
	};
	match value.kind {
		Kind::RegExpRange => (1, false),
		Kind::RegExpSetExpression => {
			(value.word(MAX_WIDTH), value.data[MAY_CONTAIN_STRINGS] != 0)
		}
		Kind::RegExpSetString => {
			(value.word(MAX_WIDTH), value.word(MAX_WIDTH) != 1)
		}
		_ => unreachable!(),
	}
}

pub(super) fn property_literal(id: u8) -> Record {
	let mut literal = Record::new(Kind::RegExpSetString);
	literal.data[PROPERTY_ID] = id;
	literal.set_word(MAX_WIDTH, unicode_strings::width(id).unwrap());
	literal
}

pub(super) fn property_id(heap: &Heap<'_>, literal: Id) -> Option<u8> {
	heap.get(literal)
		.filter(|literal| {
			literal.kind == Kind::RegExpSetString
				&& literal.data[PROPERTY_ID] != 0
		})
		.map(|literal| literal.data[PROPERTY_ID])
}

pub(super) fn populate_class(heap: &Heap<'_>, class: &mut Record, value: Id) {
	let (width, strings) = contents(heap, value);
	class.edges[ALTERNATE] = value;
	class.data[CLASS_SET_NODE] = if strings {
		2
	} else {
		u8::from(is(heap, value, Kind::RegExpSetExpression))
	};
	class.set_word(ARGUMENT, width);
}

fn accepts_operand(frame: Record, range: bool) -> bool {
	if frame.data[AWAITING_OPERAND] != 0 {
		!range
	} else {
		matches!(frame.data[MODE], EMPTY | SINGLE | UNION)
	}
}

fn operand(
	heap: &mut Heap<'_>,
	id: Id,
	mut frame: Record,
	value: Id,
	range: bool,
) -> Result<(), MemoryError> {
	let previous = frame.edges[EXPRESSION];
	frame.edges[EXPRESSION] = match frame.data[MODE] {
		EMPTY => {
			frame.data[MODE] = if range { UNION } else { SINGLE };
			value
		}
		SINGLE | UNION => {
			frame.data[MODE] = UNION;
			if previous == Id::NONE {
				value
			} else if value == Id::NONE {
				previous
			} else if let Some(mut leaf) = heap.get(value).filter(|node| {
				node.kind == Kind::RegExpRange
					&& node.edges[0] == Id::NONE
					&& is(heap, previous, Kind::RegExpRange)
			}) {
				leaf.edges[0] = previous;
				heap.write(value, leaf);
				value
			} else {
				expression(heap, UNION, value, previous)?
			}
		}
		mode => expression(heap, mode, previous, value)?,
	};
	frame.data[AWAITING_OPERAND] = 0;
	heap.write(id, frame);
	Ok(())
}

pub(super) fn compile(
	heap: &mut Heap<'_>,
	id: Id,
	input: Position,
	flags: u8,
) -> Result<Compile, MemoryError> {
	let Some((symbol, after)) = input.read(heap, true) else {
		return Ok(Compile::Invalid);
	};
	let mut frame = heap.read(id);
	let parent = frame.edges[PARENT];
	if frame.edges[STRING] != Id::NONE {
		return compile_string(heap, id, frame, input, symbol, after, flags);
	}
	if symbol == u32::from(b']') {
		if frame.data[AWAITING_OPERAND] != 0 {
			return Ok(Compile::Invalid);
		}
		let value = frame.edges[EXPRESSION];
		let (_, strings) = contents(heap, value);
		if parent == Id::NONE {
			let instruction = frame.edges[INSTRUCTION];
			let mut class = heap.read(instruction);
			if strings && class.data[NEGATED] != 0 {
				return Ok(Compile::Invalid);
			}
			populate_class(heap, &mut class, value);
			heap.write(instruction, class);
			return Ok(Compile::Close(after));
		}
		if strings && frame.data[COMPLEMENT] != 0 {
			return Ok(Compile::Invalid);
		}
		heap.require(1 + u32::from(frame.data[COMPLEMENT] != 0))?;
		let value = if frame.data[COMPLEMENT] == 0 {
			value
		} else {
			expression(heap, NEGATION, value, Id::NONE)?
		};
		operand(heap, parent, heap.read(parent), value, false)?;
		return Ok(Compile::Advance {
			frame: parent,
			input: after,
		});
	}
	if let Ok(byte @ (b'&' | b'-')) = u8::try_from(symbol)
		&& let Some((next, operand_start)) = after.ascii(heap)
		&& byte == next
	{
		let mode = if byte == b'&' {
			INTERSECTION
		} else {
			SUBTRACTION
		};
		if frame.data[AWAITING_OPERAND] != 0
			|| !matches!(frame.data[MODE], SINGLE) && frame.data[MODE] != mode
			|| byte == b'&'
				&& operand_start.ascii(heap).is_some_and(|(b, _)| b == byte)
		{
			return Ok(Compile::Invalid);
		}
		frame.data[MODE] = mode;
		frame.data[AWAITING_OPERAND] = 1;
		heap.write(id, frame);
		return Ok(Compile::Advance {
			frame: id,
			input: operand_start,
		});
	}
	if symbol == u32::from(b'[') {
		if !accepts_operand(frame, false) {
			return Ok(Compile::Invalid);
		}
		let complement = after.ascii(heap).filter(|(byte, _)| *byte == b'^');
		let frame = start(heap, Id::NONE, id, complement.is_some())?;
		return Ok(Compile::Advance {
			frame,
			input: complement.map_or(after, |(_, start)| start),
		});
	}
	if symbol == u32::from(b'\\')
		&& let Some((b'q', brace)) = after.ascii(heap)
		&& let Some((b'{', start)) = brace.ascii(heap)
	{
		if !accepts_operand(frame, false) {
			return Ok(Compile::Invalid);
		}
		frame.edges[STRING] =
			heap.allocate(Record::new(Kind::RegExpSetString))?;
		heap.write(id, frame);
		return Ok(Compile::Advance {
			frame: id,
			input: start,
		});
	}
	let Some((first, end, after)) = compile::class_range(heap, input, flags)
	else {
		return Ok(Compile::Invalid);
	};
	if !accepts_operand(frame, end.is_some()) {
		return Ok(Compile::Invalid);
	}
	heap.require(2)?;
	let value =
		heap.allocate(first.node(end.unwrap_or(first.value), Id::NONE))?;
	operand(heap, id, frame, value, end.is_some())?;
	Ok(Compile::Advance {
		frame: id,
		input: after,
	})
}

fn compile_string(
	heap: &mut Heap<'_>,
	id: Id,
	mut frame: Record,
	input: Position,
	symbol: u32,
	after: Position,
	flags: u8,
) -> Result<Compile, MemoryError> {
	let string = frame.edges[STRING];
	let mut literal = heap.read(string);
	if matches!(u8::try_from(symbol), Ok(b'|' | b'}')) {
		heap.require(3)?;
		let value = if literal.word(MAX_WIDTH) == 1 {
			let point = heap.read(literal.edges[0]).word(ARGUMENT);
			heap.allocate(Character::literal(point).node(point, Id::NONE))?
		} else {
			string
		};
		let alternatives = frame.edges[ALTERNATIVES];
		let value = if alternatives == Id::NONE {
			value
		} else {
			expression(heap, UNION, value, alternatives)?
		};
		if symbol == u32::from(b'|') {
			frame.edges[STRING] =
				heap.allocate(Record::new(Kind::RegExpSetString))?;
			frame.edges[ALTERNATIVES] = value;
			heap.write(id, frame);
		} else {
			frame.edges[STRING] = Id::NONE;
			frame.edges[ALTERNATIVES] = Id::NONE;
			operand(heap, id, frame, value, false)?;
		}
		return Ok(Compile::Advance {
			frame: id,
			input: after,
		});
	}
	let Some((character, after)) = compile::class_character(heap, input, flags)
	else {
		return Ok(Compile::Invalid);
	};
	if !matches!(character.kind, CharacterKind::Literal) {
		return Ok(Compile::Invalid);
	}
	let mut unit = Record::new(Kind::RegExpSetUnit);
	unit.set_word(ARGUMENT, character.value);
	let unit = heap.allocate(unit)?;
	let tail = literal.edges[1];
	if let Some(mut last) = heap.get(tail) {
		last.edges[0] = unit;
		heap.write(tail, last);
	} else {
		literal.edges[0] = unit;
	}
	literal.edges[1] = unit;
	literal.set_word(MAX_WIDTH, literal.word(MAX_WIDTH) + 1);
	heap.write(string, literal);
	Ok(Compile::Advance {
		frame: id,
		input: after,
	})
}

fn begin_match(
	heap: &mut Heap<'_>,
	parent: Id,
	expression: Id,
) -> Result<Id, MemoryError> {
	let mut frame = Record::new(Kind::RegExpSetMatch);
	frame.edges[PARENT] = parent;
	frame.edges[EXPRESSION] = expression;
	heap.allocate(frame)
}

fn receive(heap: &mut Heap<'_>, id: Id, mut frame: Record, result: bool) {
	frame.data[PHASE] += 1;
	frame.data[RESULT] = u8::from(result);
	frame.edges[RANGE_CURSOR] = Id::NONE;
	frame.edges[TEXT_CURSOR] = Id::NONE;
	frame.set_word(PROPERTY_REMAINING, 0);
	heap.write(id, frame);
}

#[derive(Clone, Copy)]
pub(super) struct Candidate {
	pub(super) start: Position,
	pub(super) width: u32,
	pub(super) first: Option<u32>,
}

fn string_match(
	heap: &mut Heap<'_>,
	id: Id,
	mut frame: Record,
	literal: Record,
	candidate: Candidate,
	flags: u8,
) -> Option<bool> {
	if literal.data[PROPERTY_ID] != 0 {
		return property_match(
			heap,
			id,
			frame,
			literal.data[PROPERTY_ID],
			candidate,
		);
	}
	if literal.word(MAX_WIDTH) != candidate.width {
		return Some(false);
	}
	let (unit, input) = if frame.edges[RANGE_CURSOR] == Id::NONE {
		(literal.edges[0], candidate.start)
	} else {
		(
			frame.edges[RANGE_CURSOR],
			Position {
				chunk: frame.edges[TEXT_CURSOR],
				offset: frame.data[TEXT_OFFSET],
			},
		)
	};
	let Some(unit) = heap.get(unit) else {
		return Some(true);
	};
	let Some((point, after)) = input.read(heap, true) else {
		return Some(false);
	};
	if matching::canonical(unit.word(ARGUMENT), flags)
		!= matching::canonical(point, flags)
	{
		return Some(false);
	}
	if unit.edges[0] == Id::NONE {
		return Some(true);
	}
	frame.edges[RANGE_CURSOR] = unit.edges[0];
	frame.edges[TEXT_CURSOR] = after.chunk;
	frame.data[TEXT_OFFSET] = after.offset;
	heap.write(id, frame);
	None
}

fn property_match(
	heap: &mut Heap<'_>,
	frame_id: Id,
	mut frame: Record,
	property: u8,
	candidate: Candidate,
) -> Option<bool> {
	let remaining = frame.word(PROPERTY_REMAINING);
	let (input, node, remaining) = if remaining == 0 {
		if candidate.width == 0
			|| candidate.width > unicode_strings::width(property).unwrap()
		{
			return Some(false);
		}
		(candidate.start, unicode_strings::ROOT, candidate.width)
	} else {
		(
			Position {
				chunk: frame.edges[TEXT_CURSOR],
				offset: frame.data[TEXT_OFFSET],
			},
			frame.word(PROPERTY_NODE) as u16,
			remaining,
		)
	};
	let Some((point, next)) = input.read(heap, true) else {
		return Some(false);
	};
	let Some(node) = unicode_strings::advance(node, point) else {
		return Some(false);
	};
	if remaining == 1 {
		return Some(unicode_strings::contains(node, property));
	}
	frame.edges[TEXT_CURSOR] = next.chunk;
	frame.data[TEXT_OFFSET] = next.offset;
	frame.set_word(PROPERTY_NODE, u32::from(node));
	frame.set_word(PROPERTY_REMAINING, remaining - 1);
	heap.write(frame_id, frame);
	None
}

fn match_operand(
	heap: &mut Heap<'_>,
	cursor: &mut Id,
	mut frame: Record,
	child: Id,
	candidate: Candidate,
	flags: u8,
) -> Result<(), MemoryError> {
	let id = *cursor;
	let matched = match heap.get(child) {
		Some(node) if node.kind == Kind::RegExpSetExpression => {
			*cursor = begin_match(heap, id, child)?;
			return Ok(());
		}
		Some(literal) if literal.kind == Kind::RegExpSetString => {
			let Some(matched) =
				string_match(heap, id, frame, literal, candidate, flags)
			else {
				return Ok(());
			};
			matched
		}
		Some(range) if candidate.width == 1 => {
			let range = heap.get(frame.edges[RANGE_CURSOR]).unwrap_or(range);
			let matched = candidate.first.is_some_and(|point| {
				matching::range_matches(range, point, flags)
			});
			if !matched && range.edges[0] != Id::NONE {
				frame.edges[RANGE_CURSOR] = range.edges[0];
				heap.write(id, frame);
				return Ok(());
			}
			matched
		}
		_ => false,
	};
	receive(heap, id, frame, matched);
	Ok(())
}

pub(super) fn match_step(
	heap: &mut Heap<'_>,
	cursor: &mut Id,
	root: Id,
	candidate: Candidate,
	flags: u8,
) -> Result<Option<bool>, MemoryError> {
	if *cursor == Id::NONE {
		*cursor = begin_match(heap, Id::NONE, root)?;
		return Ok(None);
	}
	let id = *cursor;
	let mut frame = heap.read(id);
	let node = heap.read(frame.edges[EXPRESSION]);
	let op = node.data[0];
	let result = frame.data[RESULT] != 0;
	let result = if node.kind == Kind::RegExpSetString {
		let Some(result) =
			string_match(heap, id, frame, node, candidate, flags)
		else {
			return Ok(None);
		};
		result
	} else {
		match frame.data[PHASE] {
			phase @ (READ_LEFT | READ_RIGHT) => {
				let child =
					node.edges[if phase == READ_LEFT { LEFT } else { RIGHT }];
				match_operand(heap, cursor, frame, child, candidate, flags)?;
				return Ok(None);
			}
			APPLY_LEFT if op == NEGATION => candidate.width == 1 && !result,
			APPLY_LEFT if op == UNION && result => true,
			APPLY_LEFT if op != UNION && !result => false,
			APPLY_LEFT => {
				frame.data[PHASE] = READ_RIGHT;
				heap.write(id, frame);
				return Ok(None);
			}
			APPLY_RIGHT => result != (op == SUBTRACTION),
			_ => unreachable!(),
		}
	};
	*cursor = frame.edges[PARENT];
	if let Some(parent) = heap.get(*cursor) {
		receive(heap, *cursor, parent, result);
		Ok(None)
	} else {
		Ok(Some(result))
	}
}

pub(super) fn valid_expression(heap: &Heap<'_>, id: Id) -> bool {
	id == Id::NONE
		|| is(heap, id, Kind::RegExpSetExpression)
		|| is(heap, id, Kind::RegExpRange)
		|| is(heap, id, Kind::RegExpSetString)
}

pub(super) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
		Kind::RegExpSetString => {
			if let Some(width) =
				unicode_strings::width(record.data[PROPERTY_ID])
			{
				return record.word(MAX_WIDTH) == width
					&& record.edges.iter().all(|&edge| edge == Id::NONE);
			}
			if record.data[PROPERTY_ID] != 0 {
				return false;
			}
			let mut cursor = record.edges[0];
			let mut last = Id::NONE;
			let count = record.word(MAX_WIDTH);
			if count >= heap.end() {
				return false;
			}
			for _ in 0..count {
				let Some(unit) = heap
					.get(cursor)
					.filter(|unit| unit.kind == Kind::RegExpSetUnit)
				else {
					return false;
				};
				last = cursor;
				cursor = unit.edges[0];
			}
			cursor == Id::NONE
				&& record.edges[1] == last
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpSetUnit => {
			record.word(ARGUMENT) <= 0x10ffff
				&& optional(heap, record.edges[0], Kind::RegExpSetUnit)
				&& record.edges[1..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpSetCompile => {
			record.data[MODE] <= SUBTRACTION
				&& record.data[AWAITING_OPERAND]
					<= u8::from(record.data[MODE] >= INTERSECTION)
				&& record.data[COMPLEMENT]
					<= u8::from(record.edges[PARENT] != Id::NONE)
				&& (record.data[MODE] != EMPTY
					|| record.edges[EXPRESSION] == Id::NONE)
				&& valid_expression(heap, record.edges[EXPRESSION])
				&& if record.edges[PARENT] == Id::NONE {
					instruction_is(heap, record.edges[INSTRUCTION], Op::Class)
				} else {
					is(heap, record.edges[PARENT], Kind::RegExpSetCompile)
						&& record.edges[INSTRUCTION] == Id::NONE
				}
				&& (record.edges[STRING] == Id::NONE
					&& record.edges[ALTERNATIVES] == Id::NONE
					|| is(heap, record.edges[STRING], Kind::RegExpSetString)
						&& accepts_operand(record, false)
						&& valid_expression(heap, record.edges[ALTERNATIVES]))
		}
		Kind::RegExpSetExpression => {
			(UNION..=NEGATION).contains(&record.data[0])
				&& record.data[MAY_CONTAIN_STRINGS] <= 1
				&& valid_expression(heap, record.edges[LEFT])
				&& valid_expression(heap, record.edges[RIGHT])
				&& (record.data[0] != NEGATION
					|| record.edges[RIGHT] == Id::NONE)
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpSetMatch => {
			record.data[PHASE] <= APPLY_RIGHT
				&& record.data[RESULT] <= 1
				&& optional(heap, record.edges[PARENT], Kind::RegExpSetMatch)
				&& (is(
					heap,
					record.edges[EXPRESSION],
					Kind::RegExpSetExpression,
				) || record.data[PHASE] == READ_LEFT
					&& is(
						heap,
						record.edges[EXPRESSION],
						Kind::RegExpSetString,
					))
				&& (record.edges[RANGE_CURSOR] == Id::NONE
					|| matches!(record.data[PHASE], READ_LEFT | READ_RIGHT)
						&& (is(
							heap,
							record.edges[RANGE_CURSOR],
							Kind::RegExpRange,
						) || is(
							heap,
							record.edges[RANGE_CURSOR],
							Kind::RegExpSetUnit,
						)))
				&& if record.word(PROPERTY_REMAINING) != 0 {
					record.edges[RANGE_CURSOR] == Id::NONE
						&& matches!(record.data[PHASE], READ_LEFT | READ_RIGHT)
						&& record.word(PROPERTY_REMAINING)
							<= unicode_strings::MAX_WIDTH
						&& unicode_strings::valid_node(
							record.word(PROPERTY_NODE),
						)
						&& syntax::valid_cursor(
							heap,
							record.edges[TEXT_CURSOR],
							record.data[TEXT_OFFSET],
						)
				} else if is(
					heap,
					record.edges[RANGE_CURSOR],
					Kind::RegExpSetUnit,
				) {
					syntax::valid_cursor(
						heap,
						record.edges[TEXT_CURSOR],
						record.data[TEXT_OFFSET],
					)
				} else {
					record.edges[TEXT_CURSOR] == Id::NONE
				}
				&& record.edges[4] == Id::NONE
		}
		_ => unreachable!(),
	}
}
