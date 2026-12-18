use super::*;
use crate::MemoryError;

const PROGRAM: usize = 0;
const INPUT: usize = 1;
const GROUP: usize = 2;
const CLASS_NODE: usize = 3;
const REFERENCES: usize = 4;
const MODE: usize = 0;
const OFFSET: usize = 1;
const DIGITS: usize = 2;
const NAMED_SYNTAX: usize = 3;
const MINIMUM: usize = 4;
const MAXIMUM: usize = 8;
const SAVED_OFFSET: usize = 12;
const SCAN_CLASS: usize = 13;
const NAMES_VALIDATED: usize = 14;

const FLAG_LIST: u8 = 0;
const PATTERN_BODY: u8 = 1;
const CHARACTER_CLASS: u8 = 2;
const QUANTIFIER_MIN: u8 = 3;
const QUANTIFIER_MAX: u8 = 4;
const DECIMAL_ESCAPE: u8 = 5;
const CAPTURE_IDENTIFIER: u8 = 6;
const REFERENCE_IDENTIFIER: u8 = 7;
const CHECK_CAPTURE_NAME: u8 = 8;
const RESOLVE_NAME: u8 = 9;
const SCAN_NAMED_SYNTAX: u8 = 10;
const CHECK_DUPLICATES: u8 = 11;
const EXPAND_REFERENCE: u8 = 12;
const UNKNOWN_NAMES: u8 = 0;
const IDENTITY_ESCAPE: u8 = 1;
const NAMED_ESCAPE: u8 = 2;

const PARENT: usize = 0;
const CHOICE: usize = 1;
const JOIN: usize = 2;
const TAIL: usize = 3;
const LAST_ATOM: usize = 4;
const LAST_CAPTURES: usize = 4;
const GROUP_FLAGS: usize = 0;
const GROUP_HAS_BRANCHES: usize = 1;
const GROUP_BACKWARD: usize = 2;
const GROUP_BASE: usize = 8;
const LAST_TAIL: usize = 12;
const ATOM_CONTINUATION: usize = 16;
const SET_SYNTAX: &[u8] = b"()[]{}/-\\|";
const SET_RESERVED: &[u8] = b"&-!#%,:;<=>@`~";
const SET_RESERVED_PAIRS: &[u8] = b"&!#$%*+,.:;<=>?@^`~";

enum GroupKind {
	Capture,
	Plain,
	Modified { add: u8, remove: u8 },
	LookAhead { negated: bool },
	LookBehind { negated: bool },
}

pub(crate) enum Step {
	Pending,
	Invalid,
	Done(Id),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	pattern: Id,
	flags: Id,
) -> Result<Id, MemoryError> {
	heap.require(5)?;
	let entry = heap.allocate(Op::Next.instruction())?;
	let join = heap.allocate(Op::Accept.instruction())?;
	let mut program = Record::new(Kind::RegExpProgram);
	program.edges[PATTERN] = pattern;
	program.edges[ENTRY] = entry;
	let program = heap.allocate(program)?;
	let mut group = Record::new(Kind::RegExpGroup);
	group.edges = [Id::NONE, entry, join, entry, Id::NONE];
	let mut compiler = Record::new(Kind::RegExpCompile);
	compiler.edges[PROGRAM] = program;
	compiler.edges[INPUT] = heap.read(flags).edges[0];
	compiler.edges[GROUP] = heap.allocate(group)?;
	heap.allocate(compiler)
}

fn seek(state: &mut Record, position: Position) {
	state.edges[INPUT] = position.chunk;
	state.data[OFFSET] = position.offset;
}

fn link(heap: &mut Heap<'_>, from: Id, to: Id) {
	let mut node = heap.read(from);
	node.edges[NEXT] = to;
	heap.write(from, node);
}

fn choice(
	heap: &mut Heap<'_>,
	state: Record,
	mut program: Record,
) -> Result<(), MemoryError> {
	let group_id = state.edges[GROUP];
	let mut group = heap.read(group_id);
	let backward = group.data[GROUP_BACKWARD] != 0;
	if backward && group.edges[TAIL] == Id::NONE {
		let marker = group.edges[CHOICE];
		link(heap, marker, group.edges[JOIN]);
	} else {
		link(heap, group.edges[TAIL], group.edges[JOIN]);
	}
	let other = heap.allocate(Op::Next.instruction())?;
	let choice = group.edges[CHOICE];
	let mut head = heap.read(choice);
	head.data[0] = Op::Choice as u8;
	head.edges[ALTERNATE] = other;
	head.edges[BRANCH_SCOPE] = group.edges[JOIN];
	head.edges[PREVIOUS_BRANCH] = program.edges[BRANCHES];
	head.set_word(BRANCH_BASE, group.word(GROUP_BASE));
	head.set_word(BRANCH_BOUNDARY, program.word(CAPTURE_COUNT));
	program.edges[BRANCHES] = choice;
	heap.write(state.edges[PROGRAM], program);
	heap.write(choice, head);
	group.edges[CHOICE] = other;
	group.edges[TAIL] = if backward { Id::NONE } else { other };
	group.edges[LAST_ATOM] = Id::NONE;
	group.data[GROUP_HAS_BRANCHES] = 1;
	heap.write(group_id, group);
	Ok(())
}

fn finish_scope(heap: &mut Heap<'_>, group: Record, count: u32) {
	if group.data[GROUP_HAS_BRANCHES] != 0 {
		let id = group.edges[JOIN];
		let mut join = heap.read(id);
		join.set_word(SCOPE_END, count);
		heap.write(id, join);
	}
}

fn begin_atom(
	heap: &mut Heap<'_>,
	group: &mut Record,
	captures: u32,
) -> Result<Id, MemoryError> {
	let start = heap.allocate(Op::Next.instruction())?;
	if group.data[GROUP_BACKWARD] != 0 {
		let marker = group.edges[CHOICE];
		let old = heap.read(marker).edges[NEXT];
		link(heap, marker, start);
		group.set_word(ATOM_CONTINUATION, old.get());
	} else {
		link(heap, group.edges[TAIL], start);
	}
	group.edges[LAST_ATOM] = start;
	group.set_word(LAST_CAPTURES, captures);
	Ok(start)
}

fn finish_backward_atom(heap: &mut Heap<'_>, group: &mut Record, tail: Id) {
	let continuation = Id::new(group.word(ATOM_CONTINUATION));
	link(heap, tail, continuation);
	group.set_word(ATOM_CONTINUATION, 0);
	if group.edges[TAIL] == Id::NONE {
		group.edges[TAIL] = tail;
	}
	group.set_word(LAST_TAIL, tail.get());
}

fn prepend_nonquantifiable(
	heap: &mut Heap<'_>,
	group: &mut Record,
	head: Id,
	tail: Id,
) {
	let marker = group.edges[CHOICE];
	let old = heap.read(marker).edges[NEXT];
	link(heap, marker, head);
	link(heap, tail, old);
	if group.edges[TAIL] == Id::NONE {
		group.edges[TAIL] = tail;
	}
	group.edges[LAST_ATOM] = Id::NONE;
	group.set_word(LAST_TAIL, 0);
}

fn atom(
	heap: &mut Heap<'_>,
	state: Record,
	program: Record,
	mut node: Record,
	quantifiable: bool,
) -> Result<Id, MemoryError> {
	heap.require(1 + u32::from(quantifiable))?;
	let group_id = state.edges[GROUP];
	let mut group = heap.read(group_id);
	node.data[LOCAL_FLAGS] = group.data[GROUP_FLAGS];
	if group.data[GROUP_BACKWARD] != 0 {
		node.data[0] |= BACKWARD;
		if quantifiable {
			let start =
				begin_atom(heap, &mut group, program.word(CAPTURE_COUNT))?;
			let body = heap.allocate(node)?;
			link(heap, start, body);
			finish_backward_atom(heap, &mut group, body);
			heap.write(group_id, group);
			return Ok(body);
		}
		let body = heap.allocate(node)?;
		let marker = group.edges[CHOICE];
		let old = heap.read(marker).edges[NEXT];
		link(heap, marker, body);
		link(heap, body, old);
		if group.edges[TAIL] == Id::NONE {
			group.edges[TAIL] = body;
		}
		group.edges[LAST_ATOM] = Id::NONE;
		heap.write(group_id, group);
		return Ok(body);
	}
	let start = if quantifiable {
		begin_atom(heap, &mut group, program.word(CAPTURE_COUNT))?
	} else {
		group.edges[LAST_ATOM] = Id::NONE;
		group.edges[TAIL]
	};
	let body = heap.allocate(node)?;
	link(heap, start, body);
	group.edges[TAIL] = body;
	heap.write(group_id, group);
	Ok(body)
}

fn open_group(
	heap: &mut Heap<'_>,
	state: &mut Record,
	mut program: Record,
	kind: GroupKind,
) -> Result<(), MemoryError> {
	heap.require(4 + u32::from(matches!(kind, GroupKind::Capture)))?;
	let parent_id = state.edges[GROUP];
	let mut parent = heap.read(parent_id);
	let captures = program.word(CAPTURE_COUNT);
	let parent_backward = parent.data[GROUP_BACKWARD] != 0;
	if matches!(
		kind,
		GroupKind::LookAhead { .. } | GroupKind::LookBehind { .. }
	) {
		let (negated, inner_backward) = match kind {
			GroupKind::LookAhead { negated } => (negated, false),
			GroupKind::LookBehind { negated } => (negated, true),
			_ => unreachable!(),
		};
		let entry = heap.allocate(Op::Next.instruction())?;
		let mut tail = Op::LookAheadEnd.instruction();
		tail.data[NEGATED] = u8::from(negated);
		let join = heap.allocate(tail)?;
		let mut head = Op::LookAhead.instruction();
		head.edges[NEXT] = entry;
		head.edges[ALTERNATE] = join;
		let body = heap.allocate(head)?;
		parent.edges[LAST_ATOM] = Id::NONE;
		if parent_backward {
			prepend_nonquantifiable(heap, &mut parent, body, join);
		} else {
			link(heap, parent.edges[TAIL], body);
			parent.edges[TAIL] = join;
		}
		heap.write(parent_id, parent);
		let mut group = Record::new(Kind::RegExpGroup);
		group.edges = [
			parent_id,
			entry,
			join,
			if inner_backward { Id::NONE } else { entry },
			Id::NONE,
		];
		group.data[GROUP_FLAGS] = parent.data[GROUP_FLAGS];
		group.data[GROUP_BACKWARD] = u8::from(inner_backward);
		group.set_word(GROUP_BASE, captures);
		state.edges[GROUP] = heap.allocate(group)?;
		return Ok(());
	}
	let entry = heap.allocate(Op::Next.instruction())?;
	let (join, body) = match kind {
		GroupKind::Capture => {
			let capture = captures + 1;
			program.set_word(CAPTURE_COUNT, capture);
			heap.write(state.edges[PROGRAM], program);
			if parent_backward {
				let mut head = Op::CaptureEnd.instruction();
				head.edges[NEXT] = entry;
				head.set_word(ARGUMENT, capture);
				let head = heap.allocate(head)?;
				let mut tail = Op::CaptureStart.instruction();
				tail.set_word(ARGUMENT, capture);
				(heap.allocate(tail)?, head)
			} else {
				let mut head = Op::CaptureStart.instruction();
				head.edges[NEXT] = entry;
				head.set_word(ARGUMENT, capture);
				let head = heap.allocate(head)?;
				let mut tail = Op::CaptureEnd.instruction();
				tail.set_word(ARGUMENT, capture);
				(heap.allocate(tail)?, head)
			}
		}
		GroupKind::Plain | GroupKind::Modified { .. } => {
			(heap.allocate(Op::Next.instruction())?, entry)
		}
		GroupKind::LookAhead { .. } | GroupKind::LookBehind { .. } => {
			unreachable!()
		}
	};
	if parent_backward {
		let start = begin_atom(heap, &mut parent, captures)?;
		link(heap, start, body);
		finish_backward_atom(heap, &mut parent, join);
	} else {
		let start = begin_atom(heap, &mut parent, captures)?;
		link(heap, start, body);
		parent.edges[TAIL] = join;
	}
	heap.write(parent_id, parent);
	let mut group = Record::new(Kind::RegExpGroup);
	group.edges = [
		parent_id,
		entry,
		join,
		if parent_backward { Id::NONE } else { entry },
		Id::NONE,
	];
	let flags = parent.data[GROUP_FLAGS];
	group.data[GROUP_FLAGS] = match kind {
		GroupKind::Modified { add, remove } => (flags | add) & !remove,
		_ => flags,
	};
	group.data[GROUP_BACKWARD] = u8::from(parent_backward);
	group.set_word(GROUP_BASE, program.word(CAPTURE_COUNT));
	state.edges[GROUP] = heap.allocate(group)?;
	Ok(())
}
fn repeat(
	heap: &mut Heap<'_>,
	state: &mut Record,
	program: Record,
	next: Position,
	min: u32,
	max: u32,
) -> Result<bool, MemoryError> {
	let group_id = state.edges[GROUP];
	let mut group = heap.read(group_id);
	let head = group.edges[LAST_ATOM];
	if head == Id::NONE || min > max {
		return Ok(false);
	}
	heap.require(2)?;
	let (lazy, next) = match next.ascii(heap) {
		Some((b'?', after)) => (true, after),
		_ => (false, next),
	};
	let backward = group.data[GROUP_BACKWARD] != 0;
	let atom_tail = if backward {
		Id::new(group.word(LAST_TAIL))
	} else {
		group.edges[TAIL]
	};
	let continuation = if backward {
		heap.read(atom_tail).edges[NEXT]
	} else {
		Id::NONE
	};
	let mut end = Op::RepeatEnd.instruction();
	end.edges[NEXT] = head;
	let end = heap.allocate(end)?;
	let exit = heap.allocate(Op::Next.instruction())?;
	if backward {
		link(heap, atom_tail, end);
		link(heap, exit, continuation);
	} else {
		link(heap, group.edges[TAIL], end);
	}
	let mut start = heap.read(head);
	start.data[0] = Op::Repeat as u8;
	start.data[NEGATED] = u8::from(lazy);
	start.edges[ALTERNATE] = exit;
	start.set_word(ARGUMENT, min);
	start.set_word(LIMIT, max);
	start.set_word(FIRST_CAPTURE, group.word(LAST_CAPTURES) + 1);
	start.set_word(END_CAPTURE, program.word(CAPTURE_COUNT) + 1);
	heap.write(head, start);
	if backward {
		if group.edges[TAIL] == atom_tail {
			group.edges[TAIL] = exit;
		}
		group.set_word(LAST_TAIL, 0);
	} else {
		group.edges[TAIL] = exit;
	}
	group.edges[LAST_ATOM] = Id::NONE;
	heap.write(group_id, group);
	state.data[MODE] = PATTERN_BODY;
	seek(state, next);
	Ok(true)
}
fn hex(
	heap: &Heap<'_>,
	mut position: Position,
	digits: usize,
) -> Option<(u32, Position)> {
	let mut value = 0;
	for _ in 0..digits {
		let (digit, next) = position.ascii(heap)?;
		value = value * 16 + char::from(digit).to_digit(16)?;
		position = next;
	}
	Some((value, position))
}

fn escaped_point(
	heap: &Heap<'_>,
	mut position: Position,
) -> Option<(u32, Position)> {
	let mut value = 0;
	for digits in 0..=6 {
		let (digit, next) = position.ascii(heap)?;
		if digit == b'}' {
			return (digits != 0 && value <= 0x10ffff).then_some((value, next));
		}
		value = value * 16 + char::from(digit).to_digit(16)?;
		position = next;
	}
	None
}

pub(super) fn unicode_escape(
	heap: &Heap<'_>,
	position: Position,
	unicode: bool,
) -> Option<(u32, Position)> {
	if unicode && let Some((b'{', digits)) = position.ascii(heap) {
		return escaped_point(heap, digits);
	}
	let (first, next) = hex(heap, position, 4)?;
	if unicode
		&& (0xd800..=0xdbff).contains(&first)
		&& let Some((b'\\', second_escape)) = next.ascii(heap)
		&& let Some((b'u', digits)) = second_escape.ascii(heap)
		&& let Some((second, after)) = hex(heap, digits, 4)
		&& (0xdc00..=0xdfff).contains(&second)
	{
		return Some((
			0x10000 + ((first - 0xd800) << 10) + second - 0xdc00,
			after,
		));
	}
	Some((first, next))
}

fn unicode_property(
	heap: &Heap<'_>,
	position: Position,
	negated: bool,
	allow_strings: bool,
) -> Option<(Character, Position)> {
	let (b'{', mut cursor) = position.ascii(heap)? else {
		return None;
	};
	// All supported property expressions fit in this buffer.
	let mut name = [0; 64];
	for length in 0..=name.len() {
		let (byte, next) = cursor.ascii(heap)?;
		if byte == b'}' {
			let name = core::str::from_utf8(&name[..length]).ok()?;
			let (kind, value) = if let Some(value) = unicode::property(name) {
				(CharacterKind::Property, value)
			} else if allow_strings && !negated {
				(
					CharacterKind::StringProperty,
					u32::from(unicode_strings::property(name)?),
				)
			} else {
				return None;
			};
			return Some((
				Character {
					kind,
					negated,
					value,
				},
				next,
			));
		}
		if !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'=')) {
			return None;
		}
		*name.get_mut(length)? = byte;
		cursor = next;
	}
	None
}

fn escape(
	heap: &Heap<'_>,
	position: Position,
	flags: u8,
	class: bool,
) -> Option<(Character, Position)> {
	let unicode = flags & UNICODE_MODE != 0;
	let (symbol, next) = position.read(heap, unicode)?;
	let byte = u8::try_from(symbol).ok().filter(u8::is_ascii);
	if unicode && matches!(byte, Some(b'p' | b'P')) {
		return unicode_property(
			heap,
			next,
			byte == Some(b'P'),
			flags & UNICODE_SETS != 0,
		);
	}
	let class_kind = match byte {
		Some(b'd' | b'D') => Some(CharacterKind::Digit),
		Some(b'w' | b'W') => Some(CharacterKind::Word),
		Some(b's' | b'S') => Some(CharacterKind::Space),
		_ => None,
	};
	if let Some(kind) = class_kind {
		return Some((
			Character {
				kind,
				negated: byte.unwrap().is_ascii_uppercase(),
				value: 0,
			},
			next,
		));
	}
	let (value, after) = match byte {
		Some(b'f') => (0x0c, next),
		Some(b'n') => (0x0a, next),
		Some(b'r') => (0x0d, next),
		Some(b't') => (0x09, next),
		Some(b'v') => (0x0b, next),
		Some(b'b') if class => (0x08, next),
		Some(b'0')
			if !next
				.ascii(heap)
				.is_some_and(|(digit, _)| digit.is_ascii_digit()) =>
		{
			(0, next)
		}
		Some(b'x') => hex(heap, next, 2)?,
		Some(b'u') => unicode_escape(heap, next, unicode)?,
		Some(b'c') => {
			let (letter, after) = next.ascii(heap)?;
			if !letter.is_ascii_alphabetic() {
				return None;
			}
			(u32::from(letter % 32), after)
		}
		Some(b'0'..=b'9') => return None,
		_ if !unicode
			|| byte.is_some_and(|byte| {
				b"^$\\.*+?()[]{}|/".contains(&byte)
					|| class
						&& (byte == b'-'
							|| flags & UNICODE_SETS != 0
								&& SET_RESERVED.contains(&byte))
			}) =>
		{
			(symbol, next)
		}
		_ => return None,
	};
	Some((Character::literal(value), after))
}

pub(super) fn class_character(
	heap: &Heap<'_>,
	position: Position,
	flags: u8,
) -> Option<(Character, Position)> {
	match position.read(heap, flags & UNICODE_MODE != 0)? {
		(0x5c, next) => escape(heap, next, flags, true),
		(value, next)
			if flags & UNICODE_SETS != 0
				&& u8::try_from(value).is_ok_and(|byte| {
					SET_SYNTAX.contains(&byte)
						|| SET_RESERVED_PAIRS.contains(&byte)
							&& next
								.ascii(heap)
								.is_some_and(|(next, _)| next == byte)
				}) =>
		{
			None
		}
		(value, next) => Some((Character::literal(value), next)),
	}
}

pub(super) fn class_range(
	heap: &Heap<'_>,
	position: Position,
	flags: u8,
) -> Option<(Character, Option<u32>, Position)> {
	let (first, next) = class_character(heap, position, flags)?;
	let (end, after) = if let Some((b'-', end)) = next.ascii(heap)
		&& end.chunk != Id::NONE
		&& !end.ascii(heap).is_some_and(|(byte, _)| {
			byte == b']' || byte == b'-' && flags & UNICODE_SETS != 0
		}) {
		let (last, after) = class_character(heap, end, flags)?;
		if !matches!(
			(first.kind, last.kind),
			(CharacterKind::Literal, CharacterKind::Literal)
		) || first.value > last.value
		{
			return None;
		}
		(Some(last.value), after)
	} else {
		(None, next)
	};
	Some((first, end, after))
}

fn class_step(
	heap: &mut Heap<'_>,
	state: &mut Record,
	position: Position,
	flags: u8,
) -> Result<bool, MemoryError> {
	if let Some((b']', next)) = position.ascii(heap) {
		seek(state, next);
		state.data[MODE] = PATTERN_BODY;
		state.edges[CLASS_NODE] = Id::NONE;
		return Ok(true);
	}
	let Some((first, end, after)) = class_range(heap, position, flags) else {
		return Ok(false);
	};
	let node = state.edges[CLASS_NODE];
	let mut class = heap.read(node);
	class.edges[ALTERNATE] = heap.allocate(
		first.node(end.unwrap_or(first.value), class.edges[ALTERNATE]),
	)?;
	heap.write(node, class);
	seek(state, after);
	Ok(true)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let program_id = state.edges[PROGRAM];
	let mut program = heap.read(program_id);
	let position = Position {
		chunk: state.edges[INPUT],
		offset: state.data[OFFSET],
	};
	let flags = program.data[PROGRAM_FLAGS];
	let unicode = flags & UNICODE_MODE != 0;
	if state.data[MODE] == FLAG_LIST {
		if position.chunk == Id::NONE {
			state.data[MODE] = PATTERN_BODY;
			if unicode {
				state.data[NAMED_SYNTAX] = NAMED_ESCAPE;
			}
			state.edges[INPUT] = heap.read(program.edges[PATTERN]).edges[0];
			let group_id = state.edges[GROUP];
			let mut group = heap.read(group_id);
			group.data[GROUP_FLAGS] = flags & SCOPED_FLAGS;
			heap.write(group_id, group);
		} else if let Some((byte, next)) = position.ascii(heap)
			&& let Some(index) = FLAGS.iter().position(|&flag| flag == byte)
		{
			let flag = 1 << index;
			if flags & flag != 0 || flag & UNICODE_MODE != 0 && unicode {
				return Ok(Step::Invalid);
			}
			program.data[PROGRAM_FLAGS] |= flag;
			heap.write(program_id, program);
			seek(&mut state, next);
		} else {
			return Ok(Step::Invalid);
		}
	} else if state.data[MODE] == CHARACTER_CLASS {
		if flags & UNICODE_SETS != 0 {
			match class_set::compile(
				heap,
				state.edges[CLASS_NODE],
				position,
				flags,
			)? {
				class_set::Compile::Advance { frame, input } => {
					state.edges[CLASS_NODE] = frame;
					seek(&mut state, input);
				}
				class_set::Compile::Close(input) => {
					state.edges[CLASS_NODE] = Id::NONE;
					state.data[MODE] = PATTERN_BODY;
					seek(&mut state, input);
				}
				class_set::Compile::Invalid => return Ok(Step::Invalid),
			}
		} else if !class_step(heap, &mut state, position, flags)? {
			return Ok(Step::Invalid);
		}
	} else if state.data[MODE] == DECIMAL_ESCAPE {
		decimal_escape(heap, &mut state, program, position)?;
	} else if state.data[MODE] >= CAPTURE_IDENTIFIER {
		if !named_step(heap, &mut state, program, position)? {
			return Ok(Step::Invalid);
		}
	} else if state.data[MODE] != PATTERN_BODY {
		if !quantifier_step(heap, &mut state, program, position)? {
			return Ok(Step::Invalid);
		}
	} else if let Some((point, next)) = position.read(heap, unicode) {
		if !pattern_step(heap, &mut state, program, point, next, unicode)? {
			return Ok(Step::Invalid);
		}
	} else {
		let group = heap.read(state.edges[GROUP]);
		if group.edges[PARENT] != Id::NONE {
			return Ok(Step::Invalid);
		}
		let reference = state.edges[REFERENCES];
		if state.data[NAMES_VALIDATED] == 0
			&& program.data[DUPLICATE_NAMES] != 0
		{
			state.edges[CLASS_NODE] =
				names::start_check(heap, program.edges[NAMES])?;
			finish_scope(heap, group, program.word(CAPTURE_COUNT));
			state.data[MODE] = CHECK_DUPLICATES;
		} else if reference == Id::NONE {
			link(heap, group.edges[TAIL], group.edges[JOIN]);
			program.data[PROGRAM_READY] = 1;
			program.edges[BRANCHES] = Id::NONE;
			heap.write(program_id, program);
			return Ok(Step::Done(program_id));
		} else {
			let mut node = heap.read(reference);
			if node.edges[REFERENCE_NAME] != Id::NONE {
				state.edges[CLASS_NODE] =
					names::start_lookup(heap, program.edges[NAMES])?;
				state.data[MODE] = RESOLVE_NAME;
			} else if node.word(ARGUMENT) > program.word(CAPTURE_COUNT) {
				return Ok(Step::Invalid);
			} else {
				state.edges[REFERENCES] = node.edges[PREVIOUS_REFERENCE];
				node.edges[PREVIOUS_REFERENCE] = Id::NONE;
				heap.write(reference, node);
			}
		}
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(super) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
		Kind::RegExpCompile => {
			let position = Position {
				chunk: record.edges[INPUT],
				offset: record.data[OFFSET],
			};
			is(heap, record.edges[PROGRAM], Kind::RegExpProgram)
				&& position.valid(heap)
				&& is(heap, record.edges[GROUP], Kind::RegExpGroup)
				&& (record.edges[REFERENCES] == Id::NONE
					|| instruction_is(
						heap,
						record.edges[REFERENCES],
						Op::Backreference,
					))
				&& record.data[DIGITS] <= 1
				&& record.data[NAMED_SYNTAX] <= NAMED_ESCAPE
				&& record.data[NAMES_VALIDATED] <= 1
				&& (record.data[MODE] != DECIMAL_ESCAPE
					|| record.word(MINIMUM) != 0)
				&& match record.data[MODE] {
					CHARACTER_CLASS => {
						if heap.read(record.edges[PROGRAM]).data[PROGRAM_FLAGS]
							& UNICODE_SETS
							!= 0
						{
							is(
								heap,
								record.edges[CLASS_NODE],
								Kind::RegExpSetCompile,
							)
						} else {
							instruction_is(
								heap,
								record.edges[CLASS_NODE],
								Op::Class,
							)
						}
					}
					CAPTURE_IDENTIFIER..=CHECK_CAPTURE_NAME => {
						names::has_parser(heap, record.edges[CLASS_NODE])
					}
					RESOLVE_NAME | EXPAND_REFERENCE => {
						is(
							heap,
							record.edges[CLASS_NODE],
							Kind::RegExpNameCompile,
						) && heap.get(record.edges[REFERENCES]).is_some_and(
							|node| node.edges[REFERENCE_NAME] != Id::NONE,
						)
					}
					CHECK_DUPLICATES => is(
						heap,
						record.edges[CLASS_NODE],
						Kind::RegExpNameCheck,
					),
					SCAN_NAMED_SYNTAX => {
						record.data[NAMED_SYNTAX] == UNKNOWN_NAMES
							&& record.data[SCAN_CLASS] <= 1
							&& is(heap, record.edges[CLASS_NODE], Kind::Source)
							&& syntax::valid_cursor(
								heap,
								record.edges[CLASS_NODE],
								record.data[SAVED_OFFSET],
							)
					}
					FLAG_LIST..=DECIMAL_ESCAPE => {
						record.edges[CLASS_NODE] == Id::NONE
					}
					_ => false,
				}
		}
		Kind::RegExpGroup => {
			let backward = record.data[GROUP_BACKWARD] != 0;
			optional(heap, record.edges[PARENT], Kind::RegExpGroup)
				&& record.data[GROUP_FLAGS] & !SCOPED_FLAGS == 0
				&& record.data[GROUP_HAS_BRANCHES] <= 1
				&& record.data[GROUP_BACKWARD] <= 1
				&& record.word(GROUP_BASE) < heap.end()
				&& is(heap, record.edges[CHOICE], Kind::RegExpInstruction)
				&& is(heap, record.edges[JOIN], Kind::RegExpInstruction)
				&& if backward {
					optional(heap, record.edges[TAIL], Kind::RegExpInstruction)
				} else {
					is(heap, record.edges[TAIL], Kind::RegExpInstruction)
				}
				&& optional(
					heap,
					record.edges[LAST_ATOM],
					Kind::RegExpInstruction,
				)
				&& record.word(LAST_CAPTURES) < heap.end()
				&& (record.word(LAST_TAIL) == 0
					|| is(
						heap,
						Id::new(record.word(LAST_TAIL)),
						Kind::RegExpInstruction,
					))
		}
		_ => false,
	}
}

fn quantifier_step(
	heap: &mut Heap<'_>,
	state: &mut Record,
	program: Record,
	position: Position,
) -> Result<bool, MemoryError> {
	let Some((byte, next)) = position.ascii(heap) else {
		return Ok(false);
	};
	let minimum = state.data[MODE] == QUANTIFIER_MIN;
	match byte {
		b'0'..=b'9' => {
			let field = if minimum { MINIMUM } else { MAXIMUM };
			let count = state
				.word(field)
				.saturating_mul(10)
				.saturating_add(u32::from(byte - b'0'));
			state.set_word(field, count);
			state.data[DIGITS] = 1;
		}
		b',' if minimum && state.data[DIGITS] != 0 => {
			state.data[MODE] = QUANTIFIER_MAX;
			state.data[DIGITS] = 0;
		}
		b'}' if !minimum || state.data[DIGITS] != 0 => {
			let min = state.word(MINIMUM);
			let max = if minimum {
				min
			} else if state.data[DIGITS] == 0 {
				u32::MAX
			} else {
				state.word(MAXIMUM)
			};
			return repeat(heap, state, program, next, min, max);
		}
		_ => return Ok(false),
	}
	seek(state, next);
	Ok(true)
}

fn decimal_escape(
	heap: &mut Heap<'_>,
	state: &mut Record,
	program: Record,
	position: Position,
) -> Result<(), MemoryError> {
	let number = state.word(MINIMUM);
	if let Some((digit @ b'0'..=b'9', next)) = position.ascii(heap) {
		state.set_word(
			MINIMUM,
			number
				.saturating_mul(10)
				.saturating_add(u32::from(digit - b'0')),
		);
		seek(state, next);
	} else {
		let mut node = Op::Backreference.instruction();
		node.set_word(ARGUMENT, number);
		node.edges[PREVIOUS_REFERENCE] = state.edges[REFERENCES];
		state.edges[REFERENCES] = atom(heap, *state, program, node, true)?;
		state.data[MODE] = PATTERN_BODY;
	}
	Ok(())
}

fn modifiers(
	heap: &Heap<'_>,
	mut position: Position,
) -> Option<(GroupKind, Position)> {
	let mut add = 0;
	let mut remove = 0;
	let mut removing = false;
	for _ in 0..5 {
		let (byte, next) = position.ascii(heap)?;
		position = next;
		let flag = match byte {
			b':' if add | remove != 0 => {
				return Some((GroupKind::Modified { add, remove }, next));
			}
			b'-' if !removing => {
				removing = true;
				continue;
			}
			b'i' => IGNORE_CASE,
			b'm' => MULTILINE,
			b's' => DOT_ALL,
			_ => return None,
		};
		if (add | remove) & flag != 0 {
			return None;
		}
		if removing {
			remove |= flag;
		} else {
			add |= flag;
		}
	}
	None
}

fn named_marker(heap: &Heap<'_>, position: Position) -> Option<Position> {
	let (b'?', next) = position.ascii(heap)? else {
		return None;
	};
	let (b'<', after) = next.ascii(heap)? else {
		return None;
	};
	(!matches!(after.ascii(heap), Some((b'=' | b'!', _)))).then_some(after)
}

fn resume_named_scan(state: &mut Record, syntax: u8) {
	let saved = Position {
		chunk: state.edges[CLASS_NODE],
		offset: state.data[SAVED_OFFSET],
	};
	seek(state, saved);
	state.data[NAMED_SYNTAX] = syntax;
	state.data[MODE] = PATTERN_BODY;
	state.edges[CLASS_NODE] = Id::NONE;
}

fn scan_named_syntax(heap: &Heap<'_>, state: &mut Record, position: Position) {
	let Some((point, mut next)) = position.read(heap, false) else {
		resume_named_scan(state, IDENTITY_ESCAPE);
		return;
	};
	match u8::try_from(point).ok() {
		Some(b'\\') => {
			if let Some((_, after)) = next.read(heap, false) {
				next = after;
			}
		}
		Some(b'[') => state.data[SCAN_CLASS] = 1,
		Some(b']') => state.data[SCAN_CLASS] = 0,
		Some(b'(')
			if state.data[SCAN_CLASS] == 0
				&& named_marker(heap, next).is_some() =>
		{
			resume_named_scan(state, NAMED_ESCAPE);
			return;
		}
		_ => {}
	}
	seek(state, next);
}

fn named_step(
	heap: &mut Heap<'_>,
	state: &mut Record,
	mut program: Record,
	position: Position,
) -> Result<bool, MemoryError> {
	let cursor = state.edges[CLASS_NODE];
	match state.data[MODE] {
		CAPTURE_IDENTIFIER | REFERENCE_IDENTIFIER => {
			match names::parse(heap, cursor, position)? {
				names::Parse::Pending(next) => seek(state, next),
				names::Parse::Invalid => return Ok(false),
				names::Parse::Done { name, after } => {
					if state.data[MODE] == CAPTURE_IDENTIFIER {
						names::prepare_lookup(
							heap,
							cursor,
							program.edges[NAMES],
						);
						state.data[MODE] = CHECK_CAPTURE_NAME;
					} else {
						let mut node = Op::Backreference.instruction();
						node.edges[REFERENCE_NAME] = name;
						node.edges[PREVIOUS_REFERENCE] =
							state.edges[REFERENCES];
						state.edges[REFERENCES] =
							atom(heap, *state, program, node, true)?;
						state.edges[CLASS_NODE] = Id::NONE;
						state.data[MODE] = PATTERN_BODY;
					}
					seek(state, after);
				}
			}
		}
		CHECK_CAPTURE_NAME => {
			let name = names::name(heap, cursor);
			let primary = match names::lookup(heap, cursor, name)? {
				names::Lookup::Pending => return Ok(true),
				names::Lookup::Found(primary) => primary,
				names::Lookup::Missing => Id::NONE,
			};
			heap.require(6)?;
			names::append(heap, &mut program, name, primary)?;
			open_group(heap, state, program, GroupKind::Capture)?;
			state.edges[CLASS_NODE] = Id::NONE;
			state.data[MODE] = PATTERN_BODY;
		}
		RESOLVE_NAME => {
			let node = heap.read(state.edges[REFERENCES]);
			match names::lookup(heap, cursor, node.edges[REFERENCE_NAME])? {
				names::Lookup::Pending => {}
				names::Lookup::Missing => return Ok(false),
				names::Lookup::Found(name) => {
					let entry = heap.read(name);
					let duplicates = entry.edges[names::DUPLICATES];
					let capture = entry.word(names::NUMBER);
					if duplicates == Id::NONE {
						resolve_reference(heap, state, node, capture);
					} else {
						names::prepare_lookup(heap, cursor, duplicates);
						state.set_word(MINIMUM, capture);
						state.data[MODE] = EXPAND_REFERENCE;
					}
				}
			}
		}
		EXPAND_REFERENCE => {
			let reference = state.edges[REFERENCES];
			let mut node = heap.read(reference);
			if let Some(entry) = heap.get(names::candidate(heap, cursor)) {
				let mut candidate = Op::Backreference.instruction();
				candidate.edges[NEXT] = node.edges[NEXT];
				candidate.data[LOCAL_FLAGS] = node.data[LOCAL_FLAGS];
				candidate.set_word(ARGUMENT, entry.word(names::NUMBER));
				node.edges[NEXT] = heap.allocate(candidate)?;
				heap.write(reference, node);
				let group = state.edges[GROUP];
				let mut root = heap.read(group);
				if root.edges[TAIL] == reference {
					root.edges[TAIL] = node.edges[NEXT];
					heap.write(group, root);
				}
				names::prepare_lookup(
					heap,
					cursor,
					entry.edges[names::DUPLICATES],
				);
			} else {
				resolve_reference(heap, state, node, state.word(MINIMUM));
			}
		}
		CHECK_DUPLICATES => {
			match names::check(heap, cursor, program.edges[BRANCHES]) {
				names::Check::Pending => {}
				names::Check::Invalid => return Ok(false),
				names::Check::Valid => {
					state.data[NAMES_VALIDATED] = 1;
					state.edges[CLASS_NODE] = Id::NONE;
					state.data[MODE] = PATTERN_BODY;
				}
			}
		}
		SCAN_NAMED_SYNTAX => scan_named_syntax(heap, state, position),
		_ => unreachable!(),
	}
	Ok(true)
}

fn resolve_reference(
	heap: &mut Heap<'_>,
	state: &mut Record,
	mut node: Record,
	capture: u32,
) {
	let reference = state.edges[REFERENCES];
	state.edges[REFERENCES] = node.edges[PREVIOUS_REFERENCE];
	node.edges[PREVIOUS_REFERENCE] = Id::NONE;
	node.edges[REFERENCE_NAME] = Id::NONE;
	node.set_word(ARGUMENT, capture);
	heap.write(reference, node);
	state.edges[CLASS_NODE] = Id::NONE;
	state.data[MODE] = PATTERN_BODY;
}

fn pattern_step(
	heap: &mut Heap<'_>,
	state: &mut Record,
	program: Record,
	point: u32,
	mut next: Position,
	unicode: bool,
) -> Result<bool, MemoryError> {
	match u8::try_from(point).ok() {
		Some(b'|') => choice(heap, *state, program)?,
		Some(b'(') => {
			if let Some(name) = named_marker(heap, next) {
				state.edges[CLASS_NODE] = names::start_parse(heap)?;
				state.data[MODE] = CAPTURE_IDENTIFIER;
				state.data[NAMED_SYNTAX] = NAMED_ESCAPE;
				seek(state, name);
				return Ok(true);
			}
			let kind = if let Some((b'?', prefix)) = next.ascii(heap) {
				let Some((marker, body)) = prefix.ascii(heap) else {
					return Ok(false);
				};
				let (kind, body) = match marker {
					b':' => (GroupKind::Plain, body),
					b'=' | b'!' => (
						GroupKind::LookAhead {
							negated: marker == b'!',
						},
						body,
					),
					b'<' => {
						let Some((kind, after)) = body.ascii(heap) else {
							return Ok(false);
						};
						match kind {
							b'=' => (
								GroupKind::LookBehind { negated: false },
								after,
							),
							b'!' => {
								(GroupKind::LookBehind { negated: true }, after)
							}
							_ => return Ok(false),
						}
					}
					_ => {
						let Some(modified) = modifiers(heap, prefix) else {
							return Ok(false);
						};
						modified
					}
				};
				next = body;
				kind
			} else {
				GroupKind::Capture
			};
			open_group(heap, state, program, kind)?;
		}
		Some(b')') => {
			let group = heap.read(state.edges[GROUP]);
			if group.edges[PARENT] == Id::NONE {
				return Ok(false);
			}
			if group.data[GROUP_BACKWARD] != 0 && group.edges[TAIL] == Id::NONE
			{
				link(heap, group.edges[CHOICE], group.edges[JOIN]);
			} else {
				link(heap, group.edges[TAIL], group.edges[JOIN]);
			}
			finish_scope(heap, group, program.word(CAPTURE_COUNT));
			state.edges[GROUP] = group.edges[PARENT];
		}
		Some(byte @ (b'*' | b'+' | b'?')) => {
			let minimum = u32::from(byte == b'+');
			let maximum = if byte == b'?' { 1 } else { u32::MAX };
			return repeat(heap, state, program, next, minimum, maximum);
		}
		Some(b'{') => {
			if heap.read(state.edges[GROUP]).edges[LAST_ATOM] == Id::NONE {
				return Ok(false);
			}
			state.data[MODE] = QUANTIFIER_MIN;
			state.data[DIGITS] = 0;
			state.set_word(MINIMUM, 0);
			state.set_word(MAXIMUM, 0);
		}
		Some(b'[') => {
			let mut node = Op::Class.instruction();
			if let Some((b'^', after)) = next.ascii(heap) {
				node.data[NEGATED] = 1;
				next = after;
			}
			let sets = program.data[PROGRAM_FLAGS] & UNICODE_SETS != 0;
			heap.require(2 + u32::from(sets))?;
			let class = atom(heap, *state, program, node, true)?;
			state.edges[CLASS_NODE] = if sets {
				class_set::start(heap, class, Id::NONE, false)?
			} else {
				class
			};
			state.data[MODE] = CHARACTER_CLASS;
		}
		Some(b'.') => {
			atom(heap, *state, program, Op::Any.instruction(), true)?;
		}
		Some(b'^' | b'$') => {
			let assertion = if point == u32::from(b'^') {
				Op::LineStart
			} else {
				Op::LineEnd
			};
			atom(heap, *state, program, assertion.instruction(), false)?;
		}
		Some(b'\\')
			if let Some((boundary @ (b'b' | b'B'), after)) =
				next.ascii(heap) =>
		{
			let mut node = Op::WordBoundary.instruction();
			node.data[NEGATED] = u8::from(boundary == b'B');
			atom(heap, *state, program, node, false)?;
			next = after;
		}
		Some(b'\\')
			if let Some((digit @ b'1'..=b'9', after)) = next.ascii(heap) =>
		{
			state.data[MODE] = DECIMAL_ESCAPE;
			state.set_word(MINIMUM, u32::from(digit - b'0'));
			next = after;
		}
		Some(b'\\') if let Some((b'k', after)) = next.ascii(heap) => {
			match state.data[NAMED_SYNTAX] {
				NAMED_ESCAPE => {
					let Some((b'<', name)) = after.ascii(heap) else {
						return Ok(false);
					};
					state.edges[CLASS_NODE] = names::start_parse(heap)?;
					state.data[MODE] = REFERENCE_IDENTIFIER;
					next = name;
				}
				UNKNOWN_NAMES => {
					state.edges[CLASS_NODE] = state.edges[INPUT];
					state.data[SAVED_OFFSET] = state.data[OFFSET];
					state.data[SCAN_CLASS] = 0;
					state.data[MODE] = SCAN_NAMED_SYNTAX;
					next = after;
				}
				_ => {
					let mut node = Op::Character.instruction();
					node.set_word(ARGUMENT, u32::from(b'k'));
					atom(heap, *state, program, node, true)?;
					next = after;
				}
			}
		}
		Some(b']' | b'}') if unicode => return Ok(false),
		byte => {
			let character = if byte == Some(b'\\') {
				let Some((character, after)) =
					escape(heap, next, program.data[PROGRAM_FLAGS], false)
				else {
					return Ok(false);
				};
				next = after;
				character
			} else {
				Character::literal(point)
			};
			let node = if matches!(character.kind, CharacterKind::Literal) {
				let mut node = Op::Character.instruction();
				node.set_word(ARGUMENT, character.value);
				node
			} else {
				heap.require(3)?;
				let mut node = Op::Class.instruction();
				let class = heap.allocate(character.node(0, Id::NONE))?;
				class_set::populate_class(heap, &mut node, class);
				node
			};
			atom(heap, *state, program, node, true)?;
		}
	}
	seek(state, next);
	Ok(true)
}
