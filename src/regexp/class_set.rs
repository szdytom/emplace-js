use super::*;

const PARENT: usize = 0;
const EXPRESSION: usize = 1;
const INSTRUCTION: usize = 2;
const MODE: usize = 0;
const AWAITING_OPERAND: usize = 1;
const COMPLEMENT: usize = 2;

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
	heap.allocate(node)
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
	if symbol == u32::from(b']') {
		if frame.data[AWAITING_OPERAND] != 0 {
			return Ok(Compile::Invalid);
		}
		let value = frame.edges[EXPRESSION];
		if parent == Id::NONE {
			let instruction = frame.edges[INSTRUCTION];
			let mut class = heap.read(instruction);
			class.edges[ALTERNATE] = value;
			class.data[CLASS_SET_NODE] =
				u8::from(is(heap, value, Kind::RegExpSetExpression));
			heap.write(instruction, class);
			return Ok(Compile::Close(after));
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
	heap.write(id, frame);
}

pub(super) fn match_step(
	heap: &mut Heap<'_>,
	cursor: &mut Id,
	root: Id,
	point: u32,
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
	let result = match frame.data[PHASE] {
		phase @ (READ_LEFT | READ_RIGHT) => {
			let child = if frame.edges[RANGE_CURSOR] != Id::NONE {
				frame.edges[RANGE_CURSOR]
			} else {
				node.edges[if phase == READ_LEFT { LEFT } else { RIGHT }]
			};
			match heap.get(child) {
				Some(child_node)
					if child_node.kind == Kind::RegExpSetExpression =>
				{
					*cursor = begin_match(heap, id, child)?;
				}
				Some(leaf) => {
					let matched = matching::range_matches(leaf, point, flags);
					if matched || leaf.edges[0] == Id::NONE {
						receive(heap, id, frame, matched);
					} else {
						frame.edges[RANGE_CURSOR] = leaf.edges[0];
						heap.write(id, frame);
					}
				}
				None => receive(heap, id, frame, false),
			}
			return Ok(None);
		}
		APPLY_LEFT if op == NEGATION => !result,
		APPLY_LEFT if op == UNION && result => true,
		APPLY_LEFT if op != UNION && !result => false,
		APPLY_LEFT => {
			frame.data[PHASE] = READ_RIGHT;
			heap.write(id, frame);
			return Ok(None);
		}
		APPLY_RIGHT => result != (op == SUBTRACTION),
		_ => unreachable!(),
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
}

pub(super) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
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
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpSetExpression => {
			(UNION..=NEGATION).contains(&record.data[0])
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
				&& is(heap, record.edges[EXPRESSION], Kind::RegExpSetExpression)
				&& (record.edges[RANGE_CURSOR] == Id::NONE
					|| matches!(record.data[PHASE], READ_LEFT | READ_RIGHT)
						&& is(
							heap,
							record.edges[RANGE_CURSOR],
							Kind::RegExpRange,
						))
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
		}
		_ => unreachable!(),
	}
}
