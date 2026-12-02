use super::*;
use crate::compiler::Op as Instruction;

const FIRST: usize = 0;
const SECOND: usize = 1;
const CURSOR: usize = 2;
const EXTRA: usize = 3;
const PROTOTYPE: usize = 4;
const MODE: usize = 0;
const BUILTIN: usize = 1;
const VARIANT: usize = 2;
const OFFSET: usize = 3;
const ESCAPED: usize = 4;
const FLAGS_READ: usize = 5;
const CONSTRUCTING: usize = 6;
const START: usize = 8;

const SAME_CONSTRUCTOR: u8 = 0;
const PATTERN_TEXT: u8 = 1;
const FLAGS_TEXT: u8 = 2;
const COMPILE: u8 = 3;
const INPUT_TEXT: u8 = 4;
const TEST_READ: u8 = 5;
const TEST_CALL: u8 = 6;
const INDEX_NUMBER: u8 = 7;
const MATCH: u8 = 8;
const RESULT: u8 = 9;
const FLAG: u8 = 10;
const FLAGS_PROPERTIES: u8 = 11;
const SOURCE: u8 = 12;
const SOURCE_COPY: u8 = 13;
const RETURN_INPUT: u8 = 14;
const RETURN_BOOLEAN: u8 = 15;
const TYPE_ERROR: u8 = 16;
const ESCAPE_START: u8 = 17;
const ESCAPE_COPY: u8 = 18;
const READ_SOURCE: u8 = 19;
const CONVERT_SOURCE: u8 = 20;
const READ_FLAGS: u8 = 21;
const CONVERT_FLAGS: u8 = 22;
const STRINGIFY_PATTERN: u8 = 23;
const STRINGIFY_FLAGS: u8 = 24;
const READ_MATCH: u8 = 25;
const READ_PATTERN_OBJECT: u8 = 26;
const READ_FLAGS_OBJECT: u8 = 27;
const CONVERT_PATTERN_OBJECT: u8 = 28;
const RETURN_EXEC: u8 = 29;
pub(super) const INTERNAL_CALL: u8 = 1;

pub(crate) enum Step {
	Pending,
	Convert(Instruction, Record),
	Read(Record, &'static str),
	ReadSymbol(Record, usize),
	Write(Record, &'static str, Record),
	Call {
		method: Record,
		receiver: Record,
		argument: Record,
	},
	Done(Record),
	Type,
	Syntax,
}

pub(super) fn operand(heap: &Heap<'_>, id: Id) -> Record {
	heap.get(id).unwrap_or_else(|| Record::new(Kind::Operand))
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

pub(super) fn scalar(value: Value) -> Record {
	let mut operand = Record::new(Kind::Operand);
	value.encode(&mut operand);
	operand
}

pub(super) fn internal_call(
	builtin: Builtin,
	receiver: Record,
	argument: Record,
) -> Step {
	let mut method = intrinsic::callable_value(builtin);
	method.data[3] = INTERNAL_CALL;
	Step::Call {
		method,
		receiver,
		argument,
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	builtin: Builtin,
	variant: u8,
	arguments: Id,
	receiver: Id,
	constructing: bool,
	prototype: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::RegExpOperation);
	state.data[BUILTIN] = builtin as u8;
	state.data[VARIANT] = variant;
	state.edges[FIRST] = receiver;
	state.edges[SECOND] = arguments;
	state.data[MODE] = match builtin {
		Builtin::RegExp => {
			state.edges[FIRST] = arguments;
			state.edges[SECOND] = operand(heap, arguments).edges[0];
			state.edges[PROTOTYPE] = prototype;
			state.data[CONSTRUCTING] = u8::from(constructing);
			if variant == INTERNAL_CALL
				|| crate::coercion::is_primitive(operand(heap, arguments))
			{
				PATTERN_TEXT
			} else {
				READ_MATCH
			}
		}
		Builtin::RegExpExec if variant == INTERNAL_CALL => {
			state.edges[SECOND] = operand(heap, arguments).edges[1];
			TEST_READ
		}
		Builtin::RegExpExec | Builtin::RegExpTest => INPUT_TEXT,
		Builtin::RegExpFlag => FLAG,
		Builtin::RegExpFlags => FLAGS_PROPERTIES,
		Builtin::RegExpSource => SOURCE,
		Builtin::RegExpEscape => {
			state.edges[FIRST] = arguments;
			state.edges[SECOND] = Id::NONE;
			ESCAPE_START
		}
		Builtin::RegExpToString => READ_SOURCE,
		Builtin::RegExpSearch
		| Builtin::StringSearchRegExp
		| Builtin::StringMatchRegExp => super::search::entry(builtin),
		Builtin::RegExpMatch => {
			super::symbol_match::configure(
				&mut state,
				variant == INTERNAL_CALL,
			);
			super::symbol_match::ENTRY
		}
		_ => unreachable!(),
	};
	heap.allocate(state)
}

fn flags_text(heap: &mut Heap<'_>, flags: u8) -> Result<Id, MemoryError> {
	let mut bytes = [0; 8];
	let mut length = 0;
	for (position, &flag) in FLAGS.iter().enumerate() {
		if flags & (1 << position) != 0 {
			bytes[length] = flag;
			length += 1;
		}
	}
	heap.require(2)?;
	text::ascii(heap, core::str::from_utf8(&bytes[..length]).unwrap())
}

fn miss(
	heap: &mut Heap<'_>,
	receiver: Record,
	instance: Record,
	flags: u8,
	test: bool,
) -> Step {
	if flags & (GLOBAL | STICKY) != 0
		&& !write_index(heap, receiver, instance, 0)
	{
		Step::Type
	} else {
		Step::Done(scalar(if test {
			Value::Boolean(false)
		} else {
			Value::Null
		}))
	}
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let first = operand(heap, state.edges[FIRST]);
	let second = state.edges[SECOND];
	let cursor = state.edges[CURSOR];
	let builtin = Builtin::decode(state.data[BUILTIN]).unwrap();
	if builtin == Builtin::RegExpMatch {
		return super::symbol_match::step(heap, id, state);
	}
	if super::search::supports(builtin) {
		return super::search::step(heap, id, state, builtin);
	}
	let test = builtin == Builtin::RegExpTest;
	let instance = backing(heap, first);
	let result = match state.data[MODE] {
		READ_MATCH => Step::ReadSymbol(first, crate::symbol::MATCH),
		SAME_CONSTRUCTOR => Step::Read(first, "constructor"),
		READ_PATTERN_OBJECT => Step::Read(first, "source"),
		READ_FLAGS_OBJECT => Step::Read(first, "flags"),
		CONVERT_PATTERN_OBJECT => {
			let pattern = operand(heap, state.edges[EXTRA]);
			if undefined(pattern) {
				state.edges[EXTRA] = text::ascii(heap, "")?;
				state.data[MODE] = FLAGS_TEXT;
				Step::Pending
			} else {
				Step::Convert(Instruction::ToString, pattern)
			}
		}
		RETURN_INPUT => Step::Done(first),
		RETURN_EXEC => Step::Done(operand(heap, state.edges[EXTRA])),
		RETURN_BOOLEAN => {
			Step::Done(scalar(Value::Boolean(state.data[FLAGS_READ] != 0)))
		}
		TYPE_ERROR => Step::Type,
		PATTERN_TEXT => {
			if let Some(instance) =
				instance.filter(|_| state.data[VARIANT] != INTERNAL_CALL)
			{
				let program = instance.edges[INSTANCE_PROGRAM];
				if undefined(operand(heap, second)) {
					return Ok(Step::Done(create(
						heap,
						program,
						state.edges[PROTOTYPE],
					)?));
				}
				state.edges[EXTRA] = heap.read(program).edges[PATTERN];
				state.data[MODE] = FLAGS_TEXT;
				Step::Pending
			} else if undefined(first) {
				state.edges[EXTRA] = text::ascii(heap, "")?;
				state.data[MODE] = FLAGS_TEXT;
				Step::Pending
			} else {
				Step::Convert(Instruction::ToString, first)
			}
		}
		FLAGS_TEXT => {
			let value = operand(heap, second);
			if value.data[0] == intrinsic::TEXT || undefined(value) {
				let flags = if value.data[0] == intrinsic::TEXT {
					value.edges[1]
				} else {
					text::ascii(heap, "")?
				};
				state.edges[CURSOR] =
					compile::start(heap, state.edges[EXTRA], flags)?;
				state.data[MODE] = COMPILE;
				Step::Pending
			} else {
				Step::Convert(Instruction::ToString, value)
			}
		}
		COMPILE => match compile::step(heap, cursor)? {
			compile::Step::Pending => Step::Pending,
			compile::Step::Invalid => Step::Syntax,
			compile::Step::Done(program) => {
				Step::Done(create(heap, program, state.edges[PROTOTYPE])?)
			}
		},
		INPUT_TEXT => {
			if (test && crate::coercion::is_primitive(first))
				|| !test && instance.is_none()
			{
				Step::Type
			} else {
				Step::Convert(Instruction::ToString, operand(heap, second))
			}
		}
		TEST_READ => Step::Read(first, "exec"),
		TEST_CALL => Step::Call {
			method: heap.read(state.edges[EXTRA]),
			receiver: first,
			argument: text::operand(second),
		},
		INDEX_NUMBER => {
			if let Some(instance) = instance {
				Step::Convert(
					Instruction::Positive,
					index_value(heap, instance),
				)
			} else {
				Step::Type
			}
		}
		MATCH => {
			let instance = instance.unwrap();
			let program_id = instance.edges[INSTANCE_PROGRAM];
			let program = heap.read(program_id);
			let flags = program.data[PROGRAM_FLAGS];
			let update = flags & (GLOBAL | STICKY) != 0;
			if cursor == Id::NONE {
				let seek = if update { state.number(START) } else { 0 };
				if seek > u64::from(heap.read(second).word(0)) {
					miss(heap, first, instance, flags, test)
				} else {
					state.edges[CURSOR] =
						matching::start(heap, program_id, second, seek as u32)?;
					Step::Pending
				}
			} else {
				match matching::step(heap, cursor)? {
					matching::Step::Pending => Step::Pending,
					matching::Step::Miss => {
						miss(heap, first, instance, flags, test)
					}
					matching::Step::Match { start, end, .. } => {
						let output = if test {
							Id::NONE
						} else {
							result::start(heap, second, flags, start, end)?
						};
						if update && !write_index(heap, first, instance, end) {
							Step::Type
						} else if test {
							Step::Done(scalar(Value::Boolean(true)))
						} else {
							state.edges[EXTRA] = output;
							state.data[MODE] = RESULT;
							Step::Pending
						}
					}
				}
			}
		}
		RESULT => {
			let matching::Step::Match { captures, .. } =
				matching::step(heap, cursor)?
			else {
				unreachable!()
			};
			let program = heap.read(instance.unwrap().edges[INSTANCE_PROGRAM]);
			result::step(
				heap,
				state.edges[EXTRA],
				second,
				captures,
				program.word(CAPTURE_COUNT),
			)?
			.map_or(Step::Pending, Step::Done)
		}
		FLAG | SOURCE => {
			let constructor = object::find_builtin(heap, Builtin::RegExp, 0);
			let prototype =
				object::builtin_instance_prototype(heap, constructor);
			if let Some(instance) = instance {
				let program = heap.read(instance.edges[INSTANCE_PROGRAM]);
				if state.data[MODE] == FLAG {
					let set = program.data[PROGRAM_FLAGS]
						& (1 << state.data[VARIANT])
						!= 0;
					Step::Done(scalar(Value::Boolean(set)))
				} else {
					let pattern = heap.read(program.edges[PATTERN]);
					if pattern.word(0) == 0 {
						Step::Done(text::operand(text::ascii(heap, "(?:)")?))
					} else {
						state.edges[SECOND] = pattern.edges[0];
						state.edges[CURSOR] = text::start_output(heap)?;
						state.data[MODE] = SOURCE_COPY;
						Step::Pending
					}
				}
			} else if first.data[0] == intrinsic::ORDINARY_OBJECT
				&& first.edges[1] == prototype
			{
				let value = if state.data[MODE] == FLAG {
					Record::new(Kind::Operand)
				} else {
					text::operand(text::ascii(heap, "(?:)")?)
				};
				Step::Done(value)
			} else {
				Step::Type
			}
		}
		FLAGS_PROPERTIES => {
			if crate::coercion::is_primitive(first) {
				Step::Type
			} else if let Some(&name) =
				FLAG_NAMES.get(usize::from(state.data[VARIANT]))
			{
				Step::Read(first, name)
			} else {
				Step::Done(text::operand(flags_text(
					heap,
					state.data[FLAGS_READ],
				)?))
			}
		}
		SOURCE_COPY => source_step(heap, &mut state)?,
		ESCAPE_START => {
			if first.data[0] != intrinsic::TEXT {
				Step::Type
			} else {
				state.edges[SECOND] = heap.read(first.edges[1]).edges[0];
				state.edges[CURSOR] = text::start_output(heap)?;
				state.data[MODE] = ESCAPE_COPY;
				Step::Pending
			}
		}
		ESCAPE_COPY => {
			let position = Position {
				chunk: second,
				offset: state.data[OFFSET],
			};
			if let Some((point, next)) = position.read(heap, true) {
				escape::write(heap, cursor, point, state.data[ESCAPED] == 0)?;
				state.data[ESCAPED] = 1;
				state.edges[SECOND] = next.chunk;
				state.data[OFFSET] = next.offset;
				Step::Pending
			} else {
				Step::Done(text::output(heap, cursor))
			}
		}
		READ_SOURCE if crate::coercion::is_primitive(first) => Step::Type,
		READ_SOURCE => Step::Read(first, "source"),
		READ_FLAGS => Step::Read(first, "flags"),
		CONVERT_SOURCE | CONVERT_FLAGS => {
			Step::Convert(Instruction::ToString, operand(heap, second))
		}
		STRINGIFY_PATTERN | STRINGIFY_FLAGS => stringify(heap, &mut state)?,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(result)
}

fn stringify(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<Step, MemoryError> {
	let writer = state.edges[CURSOR];
	if writer == Id::NONE {
		heap.require(3)?;
		let writer = text::start_output(heap)?;
		text::write_ascii(heap, writer, b"/")?;
		text::append_text(heap, writer, state.edges[EXTRA]);
		state.edges[CURSOR] = writer;
	} else if let text::Build::Done(value) = text::step(heap, writer)? {
		if state.data[MODE] == STRINGIFY_FLAGS {
			return Ok(Step::Done(text::operand(value)));
		}
		text::write_ascii(heap, writer, b"/")?;
		text::append_text(heap, writer, state.edges[SECOND]);
		state.data[MODE] = STRINGIFY_FLAGS;
	}
	Ok(Step::Pending)
}

fn source_step(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<Step, MemoryError> {
	let writer = state.edges[CURSOR];
	let position = Position {
		chunk: state.edges[SECOND],
		offset: state.data[OFFSET],
	};
	let Some((point, after)) = position.read(heap, false) else {
		return Ok(Step::Done(text::output(heap, writer)));
	};
	let escaped = state.data[ESCAPED] != 0;
	let replacement = match point {
		0x2f if !escaped => Some(b"\\/".as_slice()),
		0x0a => Some(b"\\n".as_slice()),
		0x0d => Some(b"\\r".as_slice()),
		0x2028 => Some(b"\\u2028".as_slice()),
		0x2029 => Some(b"\\u2029".as_slice()),
		_ => None,
	};
	if let Some(mut replacement) = replacement {
		if escaped {
			replacement = &replacement[1..];
		}
		text::write_ascii(heap, writer, replacement)?;
	} else {
		text::write_short_units(heap, writer, &[point as u16])?;
	}
	state.data[ESCAPED] = u8::from(point == 0x5c && !escaped);
	state.edges[SECOND] = after.chunk;
	state.data[OFFSET] = after.offset;
	Ok(Step::Pending)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) {
	let mut state = heap.read(id);
	let builtin = Builtin::decode(state.data[BUILTIN]).unwrap();
	if builtin == Builtin::RegExpMatch {
		super::symbol_match::receive(heap, id, state, slot);
		return;
	}
	if super::search::supports(builtin) {
		super::search::receive(heap, id, state, slot);
		return;
	}
	let value = heap.read(slot);
	state.data[MODE] = match state.data[MODE] {
		READ_MATCH => {
			let pattern = operand(heap, state.edges[FIRST]);
			let internal = backing(heap, pattern).is_some();
			let is_regexp = if undefined(value) {
				internal
			} else {
				crate::evaluation::truthy(heap, &value)
			};
			if is_regexp
				&& state.data[CONSTRUCTING] == 0
				&& undefined(operand(heap, state.edges[SECOND]))
			{
				SAME_CONSTRUCTOR
			} else if is_regexp && !internal {
				READ_PATTERN_OBJECT
			} else {
				PATTERN_TEXT
			}
		}
		SAME_CONSTRUCTOR => {
			let constructor = object::find_builtin(heap, Builtin::RegExp, 0);
			if value.data[0] == intrinsic::BUILTIN_FUNCTION
				&& value.edges[1] == constructor
			{
				RETURN_INPUT
			} else if backing(heap, operand(heap, state.edges[FIRST])).is_none()
			{
				READ_PATTERN_OBJECT
			} else {
				PATTERN_TEXT
			}
		}
		READ_PATTERN_OBJECT => {
			state.edges[EXTRA] = slot;
			if undefined(operand(heap, state.edges[SECOND])) {
				READ_FLAGS_OBJECT
			} else {
				CONVERT_PATTERN_OBJECT
			}
		}
		READ_FLAGS_OBJECT => {
			state.edges[SECOND] = slot;
			CONVERT_PATTERN_OBJECT
		}
		PATTERN_TEXT | CONVERT_PATTERN_OBJECT => {
			state.edges[EXTRA] = value.edges[1];
			FLAGS_TEXT
		}
		FLAGS_TEXT => {
			state.edges[SECOND] = slot;
			FLAGS_TEXT
		}
		INPUT_TEXT => {
			state.edges[SECOND] = value.edges[1];
			if state.data[BUILTIN] == Builtin::RegExpTest as u8 {
				TEST_READ
			} else {
				INDEX_NUMBER
			}
		}
		TEST_READ => {
			if intrinsic::callable(value) {
				state.edges[EXTRA] = slot;
				TEST_CALL
			} else {
				INDEX_NUMBER
			}
		}
		TEST_CALL => {
			let null = value.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&value) == Some(Value::Null);
			if !null && crate::coercion::is_primitive(value) {
				TYPE_ERROR
			} else if builtin == Builtin::RegExpTest {
				state.data[FLAGS_READ] = u8::from(!null);
				RETURN_BOOLEAN
			} else {
				state.edges[EXTRA] = slot;
				RETURN_EXEC
			}
		}
		INDEX_NUMBER => {
			let number = Value::decode(&value).unwrap().numeric();
			state.set_number(START, crate::apply_arguments::to_length(number));
			MATCH
		}
		FLAGS_PROPERTIES => {
			let position = state.data[VARIANT];
			if crate::evaluation::truthy(heap, &value) {
				state.data[FLAGS_READ] |= 1 << position;
			}
			state.data[VARIANT] += 1;
			FLAGS_PROPERTIES
		}
		READ_SOURCE => {
			state.edges[SECOND] = slot;
			CONVERT_SOURCE
		}
		CONVERT_SOURCE => {
			state.edges[SECOND] = Id::NONE;
			state.edges[EXTRA] = value.edges[1];
			READ_FLAGS
		}
		READ_FLAGS => {
			state.edges[SECOND] = slot;
			CONVERT_FLAGS
		}
		CONVERT_FLAGS => {
			state.edges[SECOND] = value.edges[1];
			STRINGIFY_PATTERN
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(builtin) =
		Builtin::decode(state.data[BUILTIN]).filter(|builtin| builtin.regexp())
	else {
		return false;
	};
	if builtin == Builtin::RegExpMatch {
		return super::symbol_match::valid(heap, state);
	}
	if super::search::supports(builtin) {
		return super::search::valid(heap, state, builtin);
	}
	if !optional(heap, state.edges[FIRST], Kind::Operand)
		|| state.data[ESCAPED] > 1
		|| state.data[CONSTRUCTING] > u8::from(builtin == Builtin::RegExp)
		|| (state.edges[PROTOTYPE] != Id::NONE
			&& (builtin != Builtin::RegExp
				|| !object::property_owner(heap, state.edges[PROTOTYPE])))
	{
		return false;
	}
	let [first, second, cursor, extra, _] = state.edges;
	match state.data[MODE] {
		READ_MATCH | SAME_CONSTRUCTOR | READ_PATTERN_OBJECT | PATTERN_TEXT
		| RETURN_INPUT => {
			builtin == Builtin::RegExp
				&& optional(heap, second, Kind::Operand)
				&& cursor == Id::NONE
				&& extra == Id::NONE
		}
		READ_FLAGS_OBJECT | CONVERT_PATTERN_OBJECT => {
			builtin == Builtin::RegExp
				&& optional(heap, second, Kind::Operand)
				&& is(heap, extra, Kind::Operand)
				&& cursor == Id::NONE
		}
		FLAGS_TEXT | COMPILE => {
			builtin == Builtin::RegExp
				&& optional(heap, second, Kind::Operand)
				&& is(heap, extra, Kind::Text)
				&& if state.data[MODE] == COMPILE {
					is(heap, cursor, Kind::RegExpCompile)
				} else {
					cursor == Id::NONE
				}
		}
		INPUT_TEXT => {
			matches!(builtin, Builtin::RegExpExec | Builtin::RegExpTest)
				&& optional(heap, second, Kind::Operand)
				&& cursor == Id::NONE
				&& extra == Id::NONE
		}
		TEST_READ | TEST_CALL | RETURN_BOOLEAN | RETURN_EXEC | TYPE_ERROR => {
			(builtin == Builtin::RegExpTest && state.data[MODE] != RETURN_EXEC
				|| builtin == Builtin::RegExpExec
					&& state.data[VARIANT] == INTERNAL_CALL
					&& state.data[MODE] != RETURN_BOOLEAN)
				&& is(heap, second, Kind::Text)
				&& cursor == Id::NONE
				&& if state.data[MODE] == TEST_READ {
					extra == Id::NONE
				} else {
					is(heap, extra, Kind::Operand)
				}
		}
		INDEX_NUMBER | MATCH | RESULT => {
			matches!(builtin, Builtin::RegExpExec | Builtin::RegExpTest)
				&& is(heap, second, Kind::Text)
				&& match state.data[MODE] {
					INDEX_NUMBER => cursor == Id::NONE && extra == Id::NONE,
					MATCH => {
						extra == Id::NONE
							&& optional(heap, cursor, Kind::RegExpMatch)
							&& backing(heap, operand(heap, first)).is_some()
					}
					RESULT => {
						is(heap, cursor, Kind::RegExpMatch)
							&& is(heap, extra, Kind::RegExpResult)
							&& backing(heap, operand(heap, first)).is_some()
					}
					_ => unreachable!(),
				}
		}
		FLAG => {
			builtin == Builtin::RegExpFlag
				&& flag_name(state.data[VARIANT]).is_some()
				&& optional(heap, second, Kind::Operand)
				&& cursor == Id::NONE
				&& extra == Id::NONE
		}
		FLAGS_PROPERTIES => {
			builtin == Builtin::RegExpFlags
				&& state.data[VARIANT] <= FLAGS.len() as u8
				&& optional(heap, second, Kind::Operand)
				&& cursor == Id::NONE
				&& extra == Id::NONE
		}
		SOURCE => {
			builtin == Builtin::RegExpSource
				&& optional(heap, second, Kind::Operand)
				&& cursor == Id::NONE
				&& extra == Id::NONE
		}
		SOURCE_COPY => {
			builtin == Builtin::RegExpSource
				&& Position {
					chunk: second,
					offset: state.data[OFFSET],
				}
				.valid(heap)
				&& is(heap, cursor, Kind::TextBuilder)
				&& extra == Id::NONE
		}
		ESCAPE_START => {
			builtin == Builtin::RegExpEscape
				&& second == Id::NONE
				&& cursor == Id::NONE
				&& extra == Id::NONE
		}
		ESCAPE_COPY => {
			builtin == Builtin::RegExpEscape
				&& Position {
					chunk: second,
					offset: state.data[OFFSET],
				}
				.valid(heap)
				&& is(heap, cursor, Kind::TextBuilder)
				&& extra == Id::NONE
		}
		READ_SOURCE | CONVERT_SOURCE => {
			builtin == Builtin::RegExpToString
				&& optional(heap, second, Kind::Operand)
				&& extra == Id::NONE
				&& cursor == Id::NONE
		}
		READ_FLAGS | CONVERT_FLAGS => {
			builtin == Builtin::RegExpToString
				&& optional(heap, second, Kind::Operand)
				&& is(heap, extra, Kind::Text)
				&& cursor == Id::NONE
		}
		STRINGIFY_PATTERN | STRINGIFY_FLAGS => {
			builtin == Builtin::RegExpToString
				&& is(heap, second, Kind::Text)
				&& is(heap, extra, Kind::Text)
				&& (state.data[MODE] == STRINGIFY_PATTERN && cursor == Id::NONE
					|| is(heap, cursor, Kind::TextBuilder))
		}
		_ => false,
	}
}
