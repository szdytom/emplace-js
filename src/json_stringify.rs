use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, intrinsic, linking, object, property_keys,
	syntax, text,
};

const OUTPUT: usize = 0;
const STACK: usize = 1;

const PARENT: usize = 0;
const VALUE: usize = 1;
const CURSOR: usize = 2;
const SUBTASK: usize = 3;
const STRING_CURSOR: usize = 4;
const OFFSET: usize = 1;
const INDEX: usize = 4;
const REMAINING: usize = 8;

const SERIALIZE_VALUE: u8 = 0;
const CHECK_CYCLE: u8 = 1;
const ARRAY_ITEMS: u8 = 2;
const OBJECT_KEYS: u8 = 3;
const OBJECT_VALUE: u8 = 4;
const QUOTED_STRING: u8 = 5;
const QUOTED_KEY: u8 = 6;

pub(crate) enum Step {
	Pending,
	Circular,
	Done(Record),
}

pub(crate) fn omitted(value: Record) -> bool {
	intrinsic::callable(value)
		|| value.data[0] == intrinsic::SYMBOL
		|| value.data[0] == intrinsic::PRIMITIVE
			&& Value::decode(&value) == Some(Value::Undefined)
}

fn frame(
	heap: &mut Heap<'_>,
	parent: Id,
	mut value: Record,
) -> Result<Id, MemoryError> {
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	let mut frame = Record::new(Kind::JsonFrame);
	frame.edges[PARENT] = parent;
	frame.edges[VALUE] = heap.allocate(value)?;
	heap.allocate(frame)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	value: Record,
) -> Result<Id, MemoryError> {
	heap.require(5)?;
	let mut state = Record::new(Kind::JsonStringify);
	state.edges[OUTPUT] = text::start_output(heap)?;
	state.edges[STACK] = frame(heap, Id::NONE, value)?;
	heap.allocate(state)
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
	let writer = state.edges[OUTPUT];
	let current = state.edges[STACK];
	let Some(mut entry) = heap.get(current) else {
		return Ok(Step::Done(text::output(heap, writer)));
	};
	let value = heap.read(entry.edges[VALUE]);
	let cursor = entry.edges[CURSOR];
	match entry.data[0] {
		SERIALIZE_VALUE => {
			let scalar = object::boxed_value(heap, value)
				.filter(|primitive| primitive.data[0] != intrinsic::SYMBOL)
				.unwrap_or(value);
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
				text::write_ascii(heap, writer, b"[")?;
				entry.data[0] = ARRAY_ITEMS;
				entry.edges[CURSOR] =
					array::first_item(heap.read(value.edges[1]));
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
			let index = entry.word(INDEX);
			if index == array::length(heap, value.edges[1]) {
				text::write_ascii(heap, writer, b"]")?;
				state.edges[STACK] = entry.edges[PARENT];
			} else {
				heap.require(2 + u32::from(index != 0))?;
				if index != 0 {
					text::write_ascii(heap, writer, b",")?;
				}
				let (next, value) = array::take_at(heap, cursor, index);
				state.edges[STACK] = frame(heap, current, value)?;
				entry.edges[CURSOR] = next;
				entry.set_word(INDEX, index + 1);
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
				object_value(heap, writer, current, &mut entry, value, item)?;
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
				state.edges[STACK] = entry.edges[SUBTASK];
				entry.edges[SUBTASK] = Id::NONE;
				entry.data[0] = OBJECT_VALUE;
			}
		}
		_ => unreachable!(),
	}
	heap.write(current, entry);
	heap.write(id, state);
	Ok(Step::Pending)
}

fn object_value(
	heap: &mut Heap<'_>,
	writer: Id,
	parent: Id,
	entry: &mut Record,
	owner: Record,
	item: Record,
) -> Result<(), MemoryError> {
	let search = entry.edges[SUBTASK];
	if search == Id::NONE {
		entry.edges[SUBTASK] =
			object::prepare_search(heap, owner.edges[1], false)?;
		return Ok(());
	}
	let (next, _, key) = array::indexed_item(item);
	let name = linking::Name::from_text(heap, key).unwrap();
	match object::search(heap, search, name)? {
		object::Search::Pending => return Ok(()),
		object::Search::Found(property) => {
			let value = object::operand(heap.read(property));
			if !omitted(value) {
				heap.require(3)?;
				let opening: &[u8] = if entry.word(INDEX) == 0 {
					b"\""
				} else {
					b",\""
				};
				text::write_ascii(heap, writer, opening)?;
				entry.edges[SUBTASK] = frame(heap, parent, value)?;
				entry.set_word(INDEX, 1);
				entry.edges[CURSOR] = next;
				start_quote(heap, entry, key, QUOTED_KEY);
				return Ok(());
			}
		}
		object::Search::Missing => {}
	}
	entry.edges[CURSOR] = next;
	entry.edges[SUBTASK] = Id::NONE;
	Ok(())
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	if record.kind == Kind::JsonStringify {
		return is(record.edges[OUTPUT], Kind::TextBuilder)
			&& optional(record.edges[STACK], Kind::JsonFrame);
	}
	let cursor = record.edges[CURSOR];
	let subtask = record.edges[SUBTASK];
	optional(record.edges[PARENT], Kind::JsonFrame)
		&& is(record.edges[VALUE], Kind::Operand)
		&& match record.data[0] {
			SERIALIZE_VALUE => cursor == Id::NONE && subtask == Id::NONE,
			CHECK_CYCLE => {
				optional(cursor, Kind::JsonFrame) && subtask == Id::NONE
			}
			ARRAY_ITEMS => {
				optional(cursor, Kind::ArrayItem) && subtask == Id::NONE
			}
			OBJECT_KEYS => {
				cursor == Id::NONE && is(subtask, Kind::PropertyKeys)
			}
			OBJECT_VALUE => {
				optional(cursor, Kind::ArrayItem)
					&& optional(subtask, Kind::PropertySearch)
			}
			QUOTED_STRING | QUOTED_KEY => {
				syntax::valid_cursor(
					heap,
					record.edges[STRING_CURSOR],
					record.data[OFFSET],
				) && (record.edges[STRING_CURSOR] == Id::NONE)
					== (record.word(REMAINING) == 0)
					&& if record.data[0] == QUOTED_STRING {
						cursor == Id::NONE && subtask == Id::NONE
					} else {
						optional(cursor, Kind::ArrayItem)
							&& is(subtask, Kind::JsonFrame)
					}
			}
			_ => false,
		}
}
