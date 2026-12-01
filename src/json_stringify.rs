pub(crate) mod keys;

use crate::apply_arguments::{self, Mode, Request, Sequence};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, intrinsic, linking, object, property_keys,
	syntax, text,
};

const OUTPUT: usize = 0;
const STACK: usize = 1;
const REPLACER: usize = 2;
const ROOT_HOLDER: usize = 3;
const PROPERTY_LIST: usize = 4;

const PARENT: usize = 0;
const VALUE: usize = 1;
const CURSOR: usize = 2;
const SUBTASK: usize = 3;
const STRING_CURSOR: usize = 4;
const OFFSET: usize = 1;
const INDEX: usize = 4;
const REMAINING: usize = 8;

const READ_VALUE: u8 = 0;
const GET_HOOK: u8 = 1;
const CALL_HOOK: u8 = 2;
const PREFIX: u8 = 3;
const SERIALIZE_VALUE: u8 = 4;
const CHECK_CYCLE: u8 = 5;
const ARRAY_ITEMS: u8 = 6;
const OBJECT_KEYS: u8 = 7;
const OBJECT_VALUE: u8 = 8;
const QUOTED_STRING: u8 = 9;
const QUOTED_KEY: u8 = 10;
const REPLACE: u8 = 11;

pub(crate) enum Step {
	Pending,
	Read(Request),
	Array {
		sequence: Id,
		request: Request,
	},
	Call {
		method: Record,
		receiver: Record,
		key: Record,
		value: Option<Record>,
	},
	Convert {
		value: Record,
		numeric: bool,
	},
	Circular,
	Done(Record),
}

fn omitted(value: Record) -> bool {
	intrinsic::callable(value)
		|| value.data[0] == intrinsic::SYMBOL
		|| value.data[0] == intrinsic::PRIMITIVE
			&& Value::decode(&value) == Some(Value::Undefined)
}

fn frame(
	heap: &mut Heap<'_>,
	parent: Id,
	key: Id,
	value: Id,
) -> Result<Id, MemoryError> {
	let mut frame = Record::new(Kind::JsonFrame);
	frame.data[0] = if value == Id::NONE {
		READ_VALUE
	} else {
		GET_HOOK
	};
	frame.edges[PARENT] = parent;
	frame.edges[VALUE] = value;
	frame.edges[CURSOR] = key;
	heap.allocate(frame)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut value: Record,
	replacer: Option<Record>,
) -> Result<Id, MemoryError> {
	let key_list = replacer.filter(|value| value.data[0] == intrinsic::ARRAY);
	let replacer = replacer.filter(|value| intrinsic::callable(*value));
	heap.require(
		7 + 3 * u32::from(replacer.is_some())
			+ 4 * u32::from(key_list.is_some()),
	)?;
	let mut state = Record::new(Kind::JsonStringify);
	state.edges[OUTPUT] = text::start_output(heap)?;
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	let key = text::ascii(heap, "")?;
	if let Some(mut replacer) = replacer {
		replacer.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut replacer);
		state.edges[REPLACER] = heap.allocate(replacer)?;
		let holder = object::wrap(heap, None)?.edges[1];
		let name = linking::Name::from_text(heap, text::operand(key)).unwrap();
		object::set_property(heap, holder, Id::NONE, name, value)?;
		state.edges[ROOT_HOLDER] = holder;
	}
	if let Some(key_list) = key_list {
		state.edges[PROPERTY_LIST] = keys::start(heap, key_list)?;
	}
	let value = heap.allocate(value)?;
	state.edges[STACK] = frame(heap, Id::NONE, key, value)?;
	heap.allocate(state)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Id) -> Id {
	let state = heap.read(id);
	let frame = state.edges[STACK];
	let mut entry = heap.read(frame);
	let mut operand = heap.read(value);
	let rest = operand.edges[0];
	operand.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut operand);
	heap.write(value, operand);
	let key_list = state.edges[PROPERTY_LIST];
	if heap
		.get(key_list)
		.is_some_and(|keys| keys.kind == Kind::JsonKeys)
	{
		keys::receive(heap, key_list, value);
		return rest;
	}
	match entry.data[0] {
		READ_VALUE => {
			entry.edges[VALUE] = value;
			entry.data[0] = GET_HOOK;
		}
		GET_HOOK if intrinsic::callable(operand) => {
			entry.edges[SUBTASK] = value;
			entry.data[0] = CALL_HOOK;
		}
		GET_HOOK => entry.data[0] = REPLACE,
		CALL_HOOK => {
			entry.edges[VALUE] = value;
			entry.edges[SUBTASK] = Id::NONE;
			entry.data[0] = REPLACE;
		}
		REPLACE => {
			entry.edges[VALUE] = value;
			entry.data[0] = PREFIX;
		}
		SERIALIZE_VALUE => entry.edges[VALUE] = value,
		_ => unreachable!(),
	}
	heap.write(frame, entry);
	rest
}

fn start_quote(heap: &Heap<'_>, frame: &mut Record, string: Record, phase: u8) {
	let source = heap.read(string.edges[1]);
	frame.data[0] = phase;
	frame.data[OFFSET] = 0;
	frame.edges[STRING_CURSOR] = source.edges[0];
	frame.set_word(REMAINING, source.word(0));
}

fn write_escape(
	heap: &mut Heap<'_>,
	writer: Id,
	unit: u16,
) -> Result<(), MemoryError> {
	let short: &[u8] = match unit {
		0x08 => b"\\b",
		0x09 => b"\\t",
		0x0a => b"\\n",
		0x0c => b"\\f",
		0x0d => b"\\r",
		0x22 => b"\\\"",
		0x5c => b"\\\\",
		_ => {
			let digits = b"0123456789abcdef";
			let mut escape = *b"\\u0000";
			for (index, digit) in escape[2..].iter_mut().enumerate() {
				*digit = digits[usize::from(unit >> (12 - index * 4) & 0xf)];
			}
			return text::write_ascii(heap, writer, &escape);
		}
	};
	text::write_ascii(heap, writer, short)
}

fn quote_step(
	heap: &mut Heap<'_>,
	writer: Id,
	frame: &mut Record,
) -> Result<(), MemoryError> {
	let remaining = frame.word(REMAINING);
	let (first, mut next, mut offset) =
		text::read_unit(heap, frame.edges[STRING_CURSOR], frame.data[OFFSET]);
	let mut consumed = 1;
	if (0xd800..=0xdbff).contains(&first) && remaining > 1 {
		let (second, after, after_offset) = text::read_unit(heap, next, offset);
		if (0xdc00..=0xdfff).contains(&second) {
			let point = 0x10000
				+ ((u32::from(first) - 0xd800) << 10)
				+ u32::from(second)
				- 0xdc00;
			text::write_point(heap, writer, point)?;
			consumed = 2;
			next = after;
			offset = after_offset;
		}
	}
	if consumed == 1 {
		if matches!(first, 0..=0x1f | 0x22 | 0x5c | 0xd800..=0xdfff) {
			write_escape(heap, writer, first)?;
		} else {
			text::write_point(heap, writer, u32::from(first))?;
		}
	}
	frame.edges[STRING_CURSOR] = next;
	frame.data[OFFSET] = offset;
	frame.set_word(REMAINING, remaining - consumed);
	Ok(())
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let list = state.edges[PROPERTY_LIST];
	if heap
		.get(list)
		.is_some_and(|keys| keys.kind == Kind::JsonKeys)
	{
		return Ok(match keys::step(heap, list)? {
			keys::Step::Pending => Step::Pending,
			keys::Step::Fetch { sequence, request } => {
				Step::Array { sequence, request }
			}
			keys::Step::Convert(value) => Step::Convert {
				value,
				numeric: false,
			},
			keys::Step::Done(array) => {
				state.edges[PROPERTY_LIST] = array;
				heap.write(id, state);
				Step::Pending
			}
		});
	}
	let writer = state.edges[OUTPUT];
	let current = state.edges[STACK];
	let Some(mut entry) = heap.get(current) else {
		return Ok(Step::Done(text::output(heap, writer)));
	};
	let value = heap
		.get(entry.edges[VALUE])
		.unwrap_or_else(|| Record::new(Kind::Operand));
	let cursor = entry.edges[CURSOR];
	match entry.data[0] {
		READ_VALUE => {
			let parent = heap.read(entry.edges[PARENT]);
			return Ok(Step::Read(Request::Key {
				receiver: heap.read(parent.edges[VALUE]),
				key: text::operand(cursor),
			}));
		}
		GET_HOOK => {
			if !crate::coercion::is_primitive(value) {
				return Ok(Step::Read(Request::Named {
					receiver: value,
					name: "toJSON",
				}));
			}
			entry.data[0] = REPLACE;
		}
		CALL_HOOK => {
			return Ok(Step::Call {
				method: heap.read(entry.edges[SUBTASK]),
				receiver: value,
				key: text::operand(cursor),
				value: None,
			});
		}
		REPLACE => {
			if let Some(method) = heap.get(state.edges[REPLACER]) {
				let receiver =
					if let Some(parent) = heap.get(entry.edges[PARENT]) {
						heap.read(parent.edges[VALUE])
					} else {
						object::ordinary(state.edges[ROOT_HOLDER])
					};
				return Ok(Step::Call {
					method,
					receiver,
					key: text::operand(cursor),
					value: Some(value),
				});
			}
			entry.data[0] = PREFIX;
		}
		PREFIX => {
			let parent = entry.edges[PARENT];
			if let Some(mut outer) = heap.get(parent) {
				if outer.data[0] == ARRAY_ITEMS {
					if outer.word(INDEX) > 1 {
						text::write_ascii(heap, writer, b",")?;
					}
					ready_to_serialize(&mut entry);
				} else if omitted(value) {
					state.edges[STACK] = parent;
				} else {
					let opening: &[u8] = if outer.word(INDEX) == 0 {
						b"\""
					} else {
						b",\""
					};
					text::write_ascii(heap, writer, opening)?;
					start_quote(
						heap,
						&mut entry,
						text::operand(cursor),
						QUOTED_KEY,
					);
					entry.edges[CURSOR] = Id::NONE;
					outer.set_word(INDEX, 1);
					heap.write(parent, outer);
				}
			} else if omitted(value) {
				return Ok(Step::Done(Record::new(Kind::Operand)));
			} else {
				ready_to_serialize(&mut entry);
			}
		}
		SERIALIZE_VALUE => {
			let scalar = if let Some(boxed) = object::boxed_value(heap, value) {
				let numeric = crate::number::primitive(boxed).is_some();
				if numeric || boxed.data[0] == intrinsic::TEXT {
					return Ok(Step::Convert { value, numeric });
				}
				if boxed.data[0] == intrinsic::SYMBOL {
					value
				} else {
					boxed
				}
			} else {
				value
			};
			if scalar.data[0] == intrinsic::TEXT {
				text::write_ascii(heap, writer, b"\"")?;
				start_quote(heap, &mut entry, scalar, QUOTED_STRING);
			} else if scalar.data[0] == intrinsic::PRIMITIVE || omitted(scalar)
			{
				let fragment: &[u8] = match Value::decode(&scalar).unwrap() {
					Value::Boolean(true) => b"true",
					Value::Boolean(false) => b"false",
					Value::Number(number) => {
						text::write_number(heap, writer, number)?;
						state.edges[STACK] = entry.edges[PARENT];
						heap.write(id, state);
						return Ok(Step::Pending);
					}
					_ => b"null",
				};
				text::write_ascii(heap, writer, fragment)?;
				state.edges[STACK] = entry.edges[PARENT];
			} else {
				entry.data[0] = CHECK_CYCLE;
				entry.edges[CURSOR] = entry.edges[PARENT];
			}
		}
		CHECK_CYCLE => {
			if let Some(ancestor) = heap.get(cursor) {
				if object::operand_id(value).is_some_and(|value| {
					object::operand_id(heap.read(ancestor.edges[VALUE]))
						== Some(value)
				}) {
					return Ok(Step::Circular);
				}
				entry.edges[CURSOR] = ancestor.edges[PARENT];
			} else if value.data[0] == intrinsic::ARRAY {
				heap.require(2)?;
				text::write_ascii(heap, writer, b"[")?;
				entry.data[0] = ARRAY_ITEMS;
				entry.edges[SUBTASK] =
					apply_arguments::start_sequence(heap, value, Mode::Join)?;
			} else if list != Id::NONE {
				text::write_ascii(heap, writer, b"{")?;
				entry.data[0] = OBJECT_VALUE;
				entry.edges[CURSOR] = array::first_item(heap.read(list));
			} else {
				heap.require(3)?;
				text::write_ascii(heap, writer, b"{")?;
				entry.data[0] = OBJECT_KEYS;
				entry.edges[SUBTASK] = property_keys::start(
					heap,
					value,
					property_keys::Mode::Enumerable,
				)?;
			}
		}
		ARRAY_ITEMS => {
			let sequence = entry.edges[SUBTASK];
			heap.require(4)?;
			match apply_arguments::advance(heap, sequence)? {
				Sequence::Pending => return Ok(Step::Pending),
				Sequence::Request(request) => {
					return Ok(Step::Array { sequence, request });
				}
				Sequence::Done => {
					text::write_ascii(heap, writer, b"]")?;
					state.edges[STACK] = entry.edges[PARENT];
				}
				Sequence::Element(value) => {
					let index = entry.word(INDEX);
					let mut key = Record::new(Kind::Operand);
					Value::Number(f64::from(index)).encode(&mut key);
					let key = text::primitive_text(heap, key)?.unwrap();
					state.edges[STACK] = frame(heap, current, key, value)?;
					entry.set_word(INDEX, index + 1);
				}
			}
		}
		OBJECT_KEYS => {
			if let Some(keys) = property_keys::step(heap, entry.edges[SUBTASK])?
			{
				entry.data[0] = OBJECT_VALUE;
				entry.edges[CURSOR] =
					array::first_item(heap.read(keys.edges[1]));
				entry.edges[SUBTASK] = Id::NONE;
			}
		}
		OBJECT_VALUE => {
			if let Some(item) = heap.get(cursor) {
				let (next, _, key) = array::indexed_item(item);
				state.edges[STACK] =
					frame(heap, current, key.edges[1], Id::NONE)?;
				entry.edges[CURSOR] = next;
			} else {
				text::write_ascii(heap, writer, b"}")?;
				state.edges[STACK] = entry.edges[PARENT];
			}
		}
		QUOTED_STRING | QUOTED_KEY => {
			if entry.word(REMAINING) != 0 {
				quote_step(heap, writer, &mut entry)?;
			} else if entry.data[0] == QUOTED_STRING {
				text::write_ascii(heap, writer, b"\"")?;
				state.edges[STACK] = entry.edges[PARENT];
			} else {
				text::write_ascii(heap, writer, b"\":")?;
				ready_to_serialize(&mut entry);
			}
		}
		_ => unreachable!(),
	}
	heap.write(current, entry);
	heap.write(id, state);
	Ok(Step::Pending)
}

fn ready_to_serialize(entry: &mut Record) {
	entry.data[0] = SERIALIZE_VALUE;
	entry.edges[CURSOR] = Id::NONE;
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	if record.kind == Kind::JsonStringify {
		return is(record.edges[OUTPUT], Kind::TextBuilder)
			&& optional(record.edges[STACK], Kind::JsonFrame)
			&& (optional(record.edges[PROPERTY_LIST], Kind::Array)
				|| is(record.edges[PROPERTY_LIST], Kind::JsonKeys))
			&& if let Some(replacer) = heap.get(record.edges[REPLACER]) {
				replacer.kind == Kind::Operand
					&& intrinsic::callable(replacer)
					&& is(record.edges[ROOT_HOLDER], Kind::Object)
			} else {
				record.edges[REPLACER] == Id::NONE
					&& record.edges[ROOT_HOLDER] == Id::NONE
			};
	}
	let cursor = record.edges[CURSOR];
	let subtask = record.edges[SUBTASK];
	let parent = record.edges[PARENT];
	let value = record.edges[VALUE];
	optional(parent, Kind::JsonFrame)
		&& if record.data[0] == READ_VALUE {
			value == Id::NONE && parent != Id::NONE
		} else {
			is(value, Kind::Operand)
		}
		&& match record.data[0] {
			READ_VALUE | GET_HOOK | REPLACE | PREFIX => {
				is(cursor, Kind::Text) && subtask == Id::NONE
			}
			CALL_HOOK => {
				is(cursor, Kind::Text)
					&& heap.get(subtask).is_some_and(|value| {
						value.kind == Kind::Operand
							&& intrinsic::callable(value)
					})
			}
			SERIALIZE_VALUE => cursor == Id::NONE && subtask == Id::NONE,
			CHECK_CYCLE => {
				optional(cursor, Kind::JsonFrame) && subtask == Id::NONE
			}
			ARRAY_ITEMS => {
				cursor == Id::NONE && is(subtask, Kind::ApplyArguments)
			}
			OBJECT_KEYS => {
				cursor == Id::NONE && is(subtask, Kind::PropertyKeys)
			}
			OBJECT_VALUE => {
				optional(cursor, Kind::ArrayItem) && subtask == Id::NONE
			}
			QUOTED_STRING | QUOTED_KEY => {
				cursor == Id::NONE
					&& subtask == Id::NONE
					&& syntax::valid_cursor(
						heap,
						record.edges[STRING_CURSOR],
						record.data[OFFSET],
					)
					&& (record.edges[STRING_CURSOR] == Id::NONE)
						== (record.word(REMAINING) == 0)
			}
			_ => false,
		}
}
