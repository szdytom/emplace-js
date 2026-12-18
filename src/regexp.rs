mod class_set;
mod class_strings;
mod compile;
pub(crate) mod derived;
mod escape;
mod matching;
mod names;
mod operation;
pub(crate) mod replace;
mod result;
mod search;
mod symbol_match;
mod unicode;
mod unicode_strings;

use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, object, syntax, text};

pub(crate) use compile::{
	Step as CompileStep, start as compile_start, step as compile_step,
};
pub(crate) use operation::{Step, receive, start, step};

const INDICES: u8 = 1 << 0;
const GLOBAL: u8 = 1 << 1;
const IGNORE_CASE: u8 = 1 << 2;
const MULTILINE: u8 = 1 << 3;
const DOT_ALL: u8 = 1 << 4;
const UNICODE: u8 = 1 << 5;
const UNICODE_SETS: u8 = 1 << 6;
const STICKY: u8 = 1 << 7;
const UNICODE_MODE: u8 = UNICODE | UNICODE_SETS;
const SCOPED_FLAGS: u8 = IGNORE_CASE | MULTILINE | DOT_ALL;
const FLAGS: &[u8] = b"dgimsuvy";

const PATTERN: usize = 0;
const ENTRY: usize = 1;
const NAMES: usize = 2;
const LAST_NAME: usize = 3;
const BRANCHES: usize = 4;
const PROGRAM_FLAGS: usize = 0;
const PROGRAM_READY: usize = 1;
const DUPLICATE_NAMES: usize = 2;
const CAPTURE_COUNT: usize = 4;
const NAME_COUNT: usize = 8;

const NEXT: usize = 0;
const ALTERNATE: usize = 1;
const PREVIOUS_REFERENCE: usize = 2;
const REFERENCE_NAME: usize = 3;
const BRANCH_SCOPE: usize = 3;
const PREVIOUS_BRANCH: usize = 4;
const BRANCH_BASE: usize = 4;
const BRANCH_BOUNDARY: usize = 8;
const SCOPE_END: usize = 20;
const ARGUMENT: usize = 4;
const LIMIT: usize = 8;
const FIRST_CAPTURE: usize = 12;
const END_CAPTURE: usize = 16;
const NEGATED: usize = 1;
const LOCAL_FLAGS: usize = 2;
const CLASS_SET_NODE: usize = 3;

const INSTANCE_PROGRAM: usize = 0;
const LAST_INDEX: usize = 1;

const FLAG_NAMES: [&str; 8] = [
	"hasIndices",
	"global",
	"ignoreCase",
	"multiline",
	"dotAll",
	"unicode",
	"unicodeSets",
	"sticky",
];

pub(crate) fn flag_name(index: u8) -> Option<&'static str> {
	[
		"get hasIndices",
		"get global",
		"get ignoreCase",
		"get multiline",
		"get dotAll",
		"get unicode",
		"get unicodeSets",
		"get sticky",
	]
	.get(usize::from(index))
	.copied()
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = object::find_builtin(heap, Builtin::RegExp, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function = object::function_prototype_intrinsic(heap)?;
	let parent = object::object_prototype(heap)?;
	heap.require(
		object::builtin_slots(heap)
			+ 67
			+ crate::symbol::well_known_slots(heap, crate::symbol::SPECIES)
			+ crate::symbol::well_known_slots(heap, crate::symbol::SEARCH)
			+ crate::symbol::well_known_slots(heap, crate::symbol::MATCH)
			+ crate::symbol::well_known_slots(heap, crate::symbol::REPLACE)
			+ crate::symbol::well_known_slots(heap, crate::symbol::SPLIT)
			+ crate::symbol::well_known_slots(heap, crate::symbol::MATCH_ALL),
	)?;
	let prototype = object::with_prototype(heap, parent)?;
	let constructor = object::allocate_builtin(
		heap,
		Builtin::RegExp,
		0,
		function,
		prototype,
	)?;
	object::define_constructor_properties(
		heap,
		constructor,
		prototype,
		"RegExp",
		2.0,
	)?;
	object::add_species_getter(heap, constructor)?;
	object::add_intrinsic_property(
		heap,
		constructor,
		"escape",
		intrinsic::callable_value(Builtin::RegExpEscape),
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	object::add_intrinsic_property(
		heap,
		prototype,
		"constructor",
		object::from_id(heap, constructor).unwrap(),
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	for (name, builtin) in [
		("exec", Builtin::RegExpExec),
		("test", Builtin::RegExpTest),
		("toString", Builtin::RegExpToString),
	] {
		object::add_intrinsic_property(
			heap,
			prototype,
			name,
			intrinsic::callable_value(builtin),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	for (index, builtin) in [
		(crate::symbol::SEARCH, Builtin::RegExpSearch),
		(crate::symbol::MATCH, Builtin::RegExpMatch),
		(crate::symbol::REPLACE, Builtin::RegExpReplace),
		(crate::symbol::SPLIT, Builtin::RegExpSplit),
		(crate::symbol::MATCH_ALL, Builtin::RegExpMatchAll),
	] {
		let id = crate::symbol::well_known(heap, index)?;
		object::set_data_property(
			heap,
			prototype,
			Id::NONE,
			object::PropertyKey::Symbol(id),
			intrinsic::callable_value(builtin),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	for (index, name) in FLAG_NAMES.into_iter().enumerate() {
		let mut getter = intrinsic::callable_value(Builtin::RegExpFlag);
		getter.data[3] = index as u8;
		add_getter(heap, prototype, name, getter)?;
	}
	add_getter(
		heap,
		prototype,
		"flags",
		intrinsic::callable_value(Builtin::RegExpFlags),
	)?;
	add_getter(
		heap,
		prototype,
		"source",
		intrinsic::callable_value(Builtin::RegExpSource),
	)?;
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

fn add_getter(
	heap: &mut Heap<'_>,
	prototype: Id,
	name: &'static str,
	getter: Record,
) -> Result<(), MemoryError> {
	let key = crate::linking::Name {
		cursor: syntax::store_source(heap, name, 0)?,
		offset: 0,
		length: name.len() as u32,
	};
	object::define_accessor_method(
		heap,
		prototype,
		Id::NONE,
		key,
		getter,
		false,
		object::CONFIGURABLE,
	)
}

pub(crate) fn backing(heap: &Heap<'_>, receiver: Record) -> Option<Record> {
	if receiver.data[0] != intrinsic::ORDINARY_OBJECT {
		return None;
	}
	let owner = heap.get(receiver.edges[1])?;
	heap.get(owner.edges[object::INTERNAL])
		.filter(|state| state.kind == Kind::RegExpInstance)
}

fn create(
	heap: &mut Heap<'_>,
	program: Id,
	prototype: Id,
) -> Result<Record, MemoryError> {
	let prototype = if prototype == Id::NONE {
		let constructor = constructor(heap)?;
		object::builtin_instance_prototype(heap, constructor)
	} else {
		prototype
	};
	heap.require(4)?;
	let owner = object::with_prototype(heap, prototype)?;
	let mut zero = Record::new(Kind::Operand);
	Value::Number(0.0).encode(&mut zero);
	object::add_intrinsic_property(
		heap,
		owner,
		"lastIndex",
		zero,
		object::WRITABLE,
	)?;
	let mut object = heap.read(owner);
	let mut state = Record::new(Kind::RegExpInstance);
	state.edges[INSTANCE_PROGRAM] = program;
	state.edges[LAST_INDEX] = object::first_property(object);
	object.edges[object::INTERNAL] = heap.allocate(state)?;
	heap.write(owner, object);
	Ok(object::ordinary(owner))
}

pub(crate) fn literal(
	heap: &mut Heap<'_>,
	program: Id,
	rest: Id,
) -> Result<Id, MemoryError> {
	let constructor = constructor(heap)?;
	let prototype = object::builtin_instance_prototype(heap, constructor);
	heap.require(5)?;
	let mut value = create(heap, program, prototype)?;
	value.edges[0] = rest;
	heap.allocate(value)
}

fn index_value(heap: &Heap<'_>, instance: Record) -> Record {
	object::operand(heap.read(instance.edges[LAST_INDEX]))
}

fn write_index(
	heap: &mut Heap<'_>,
	owner: Record,
	instance: Record,
	index: u32,
) -> bool {
	let property = instance.edges[LAST_INDEX];
	let old = heap.read(property);
	if object::attributes(old) & object::WRITABLE == 0 {
		return false;
	}
	let mut value = Record::new(Kind::Operand);
	Value::Number(f64::from(index)).encode(&mut value);
	object::set_property(
		heap,
		owner.edges[1],
		property,
		object::property_key(old),
		value,
	)
	.expect("existing RegExp index does not allocate");
	true
}

pub(super) const BACKWARD: u8 = 0x80;

pub(super) fn is_backward(record: Record) -> bool {
	record.data[0] & BACKWARD != 0
}

fn is(heap: &Heap<'_>, id: Id, kind: Kind) -> bool {
	heap.get(id).is_some_and(|record| record.kind == kind)
}

fn optional(heap: &Heap<'_>, id: Id, kind: Kind) -> bool {
	id == Id::NONE || is(heap, id, kind)
}

pub(crate) fn ready(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(|record| {
		record.kind == Kind::RegExpProgram && record.data[PROGRAM_READY] == 1
	})
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
		Kind::RegExpProgram => {
			is(heap, record.edges[PATTERN], Kind::Text)
				&& is(heap, record.edges[ENTRY], Kind::RegExpInstruction)
				&& optional(heap, record.edges[NAMES], Kind::RegExpName)
				&& if record.edges[NAMES] == Id::NONE {
					record.edges[LAST_NAME] == Id::NONE
				} else {
					is(heap, record.edges[LAST_NAME], Kind::RegExpName)
				}
				&& (record.edges[BRANCHES] == Id::NONE
					|| record.data[PROGRAM_READY] == 0
						&& instruction_is(
							heap,
							record.edges[BRANCHES],
							Op::Choice,
						))
				&& record.data[PROGRAM_FLAGS] & UNICODE_MODE != UNICODE_MODE
				&& record.data[PROGRAM_READY] <= 1
				&& record.data[DUPLICATE_NAMES] <= 1
				&& record.word(NAME_COUNT) <= record.word(CAPTURE_COUNT)
				&& record.word(CAPTURE_COUNT) < heap.end()
		}
		Kind::RegExpInstance => {
			ready(heap, record.edges[INSTANCE_PROGRAM])
				&& is(heap, record.edges[LAST_INDEX], Kind::Property)
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpInstruction => {
			let Some(op) = Op::decode(record.data[0]) else {
				return false;
			};
			(match op {
				Op::Choice => {
					is(
						heap,
						record.edges[BRANCH_SCOPE],
						Kind::RegExpInstruction,
					) && (record.edges[PREVIOUS_BRANCH] == Id::NONE
						|| instruction_is(
							heap,
							record.edges[PREVIOUS_BRANCH],
							Op::Choice,
						))
						&& record.word(BRANCH_BASE)
							<= record.word(BRANCH_BOUNDARY)
				}
				Op::Backreference => {
					record.edges[4] == Id::NONE
						&& optional(
							heap,
							record.edges[REFERENCE_NAME],
							Kind::Text,
						)
				}
				_ => record.edges[3..].iter().all(|&edge| edge == Id::NONE),
			}) && optional(heap, record.edges[NEXT], Kind::RegExpInstruction)
				&& (record.edges[PREVIOUS_REFERENCE] == Id::NONE
					|| op == Op::Backreference
						&& instruction_is(
							heap,
							record.edges[PREVIOUS_REFERENCE],
							Op::Backreference,
						))
				&& record.data[NEGATED] <= 1
				&& record.data[LOCAL_FLAGS] & !SCOPED_FLAGS == 0
				&& match op {
					Op::Accept => {
						record.edges[NEXT] == Id::NONE
							&& record.edges[ALTERNATE] == Id::NONE
					}
					Op::Class => match record.data[CLASS_SET_NODE] {
						0 => optional(
							heap,
							record.edges[ALTERNATE],
							Kind::RegExpRange,
						),
						1 => is(
							heap,
							record.edges[ALTERNATE],
							Kind::RegExpSetExpression,
						),
						2 => {
							record.data[NEGATED] == 0
								&& heap
									.get(record.edges[ALTERNATE])
									.is_some_and(|node| {
										matches!(
											node.kind,
											Kind::RegExpSetExpression
												| Kind::RegExpSetString
										)
									})
						}
						_ => false,
					},
					Op::Choice | Op::Repeat => {
						is(heap, record.edges[NEXT], Kind::RegExpInstruction)
							&& is(
								heap,
								record.edges[ALTERNATE],
								Kind::RegExpInstruction,
							)
							&& (op != Op::Repeat
								|| record.word(ARGUMENT) <= record.word(LIMIT)
									&& record.word(FIRST_CAPTURE)
										<= record.word(END_CAPTURE))
					}
					Op::RepeatEnd => {
						heap.get(record.edges[NEXT]).is_some_and(|next| {
							next.kind == Kind::RegExpInstruction
								&& next.data[0] == Op::Repeat as u8
						}) && record.edges[ALTERNATE] == Id::NONE
					}
					Op::Backreference => {
						(record.word(ARGUMENT) != 0)
							!= (record.edges[REFERENCE_NAME] != Id::NONE)
							&& record.edges[ALTERNATE] == Id::NONE
					}
					Op::LookAhead => {
						is(heap, record.edges[NEXT], Kind::RegExpInstruction)
							&& instruction_is(
								heap,
								record.edges[ALTERNATE],
								Op::LookAheadEnd,
							)
					}
					_ => record.edges[ALTERNATE] == Id::NONE,
				}
		}
		Kind::RegExpRange => {
			let valid_range = if record.data[0] == CharacterKind::Property as u8
			{
				unicode::valid_property(record.word(ARGUMENT))
					&& record.word(LIMIT) == 0
			} else {
				record.data[0] <= CharacterKind::Space as u8
					&& record.word(ARGUMENT) <= record.word(LIMIT)
					&& record.word(LIMIT) <= 0x10ffff
			};
			valid_range
				&& record.data[NEGATED] <= 1
				&& optional(heap, record.edges[0], Kind::RegExpRange)
				&& record.edges[1..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpCompile | Kind::RegExpGroup => compile::valid(heap, record),
		Kind::RegExpSetCompile
		| Kind::RegExpSetExpression
		| Kind::RegExpSetMatch
		| Kind::RegExpSetString
		| Kind::RegExpSetUnit => class_set::valid(heap, record),
		Kind::RegExpSetCandidate | Kind::RegExpSetEndpoint => {
			class_strings::valid(heap, record)
		}
		Kind::RegExpMatch
		| Kind::RegExpPosition
		| Kind::RegExpIteration
		| Kind::RegExpCapture => matching::valid(heap, record),
		Kind::RegExpOperation => operation::valid(heap, record),
		Kind::RegExpResult => result::valid(heap, record),
		Kind::RegExpName | Kind::RegExpNameCompile | Kind::RegExpNameCheck => {
			names::valid(heap, record)
		}
		Kind::RegExpNameUpdate => result::valid_update(heap, record),
		_ => false,
	}
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Op {
	Next,
	Choice,
	Character,
	Any,
	Class,
	LineStart,
	LineEnd,
	WordBoundary,
	CaptureStart,
	CaptureEnd,
	Repeat,
	RepeatEnd,
	Accept,
	Backreference,
	LookAhead,
	LookAheadEnd,
}

impl Op {
	const ALL: [Self; 16] = [
		Self::Next,
		Self::Choice,
		Self::Character,
		Self::Any,
		Self::Class,
		Self::LineStart,
		Self::LineEnd,
		Self::WordBoundary,
		Self::CaptureStart,
		Self::CaptureEnd,
		Self::Repeat,
		Self::RepeatEnd,
		Self::Accept,
		Self::Backreference,
		Self::LookAhead,
		Self::LookAheadEnd,
	];

	fn decode(value: u8) -> Option<Self> {
		if value & !(BACKWARD | 0x0f) != 0 {
			return None;
		}
		Self::ALL.get(usize::from(value & 0x0f)).copied()
	}

	fn instruction(self) -> Record {
		let mut node = Record::new(Kind::RegExpInstruction);
		node.data[0] = self as u8;
		node
	}
}

fn instruction_is(heap: &Heap<'_>, id: Id, op: Op) -> bool {
	heap.get(id).is_some_and(|record| {
		record.kind == Kind::RegExpInstruction
			&& Op::decode(record.data[0]) == Some(op)
	})
}

#[derive(Clone, Copy)]
struct Position {
	chunk: Id,
	offset: u8,
}

impl Position {
	fn read(self, heap: &Heap<'_>, unicode: bool) -> Option<(u32, Self)> {
		if self.chunk == Id::NONE {
			return None;
		}
		let (unit, chunk, offset) =
			text::read_unit(heap, self.chunk, self.offset);
		let next = Self { chunk, offset };
		if unicode
			&& (0xd800..=0xdbff).contains(&unit)
			&& let Some((second, after)) = next.read(heap, false)
			&& (0xdc00..=0xdfff).contains(&second)
		{
			let first = u32::from(unit) - 0xd800;
			return Some((0x10000 + (first << 10) + second - 0xdc00, after));
		}
		Some((u32::from(unit), next))
	}

	fn ascii(self, heap: &Heap<'_>) -> Option<(u8, Self)> {
		let (unit, next) = self.read(heap, false)?;
		(u8::try_from(unit).ok().filter(u8::is_ascii)).map(|byte| (byte, next))
	}

	fn valid(self, heap: &Heap<'_>) -> bool {
		syntax::valid_cursor(heap, self.chunk, self.offset)
	}
}

#[derive(Clone, Copy)]
#[repr(u8)]
enum CharacterKind {
	Literal,
	Digit,
	Word,
	Space,
	Property,
	StringProperty,
}

#[derive(Clone, Copy)]
struct Character {
	kind: CharacterKind,
	negated: bool,
	value: u32,
}

impl Character {
	fn literal(value: u32) -> Self {
		Self {
			kind: CharacterKind::Literal,
			negated: false,
			value,
		}
	}

	fn node(self, end: u32, next: Id) -> Record {
		if matches!(self.kind, CharacterKind::StringProperty) {
			return class_set::property_literal(self.value as u8);
		}
		let mut range = Record::new(Kind::RegExpRange);
		range.edges[0] = next;
		range.data[0] = self.kind as u8;
		range.data[NEGATED] = u8::from(self.negated);
		range.set_word(ARGUMENT, self.value);
		if matches!(self.kind, CharacterKind::Literal) {
			range.set_word(LIMIT, end);
		}
		range
	}
}
