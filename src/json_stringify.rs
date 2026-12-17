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
const GAP_LENGTH: usize = 1;
const GAP_START: usize = 4;
const MAX_GAP: usize = 10;
const RUN: u8 = 0;
const PREPARE_GAP: u8 = 1;
const PREPARE_HOLDER: u8 = 2;
const PREPARE_THROW: u8 = 3;
const PREPARE_REPLACER: u8 = 4;

const PARENT: usize = 0;
const VALUE: usize = 1;
const CURSOR: usize = 2;
const SUBTASK: usize = 3;
const STRING_CURSOR: usize = 4;
const OFFSET: usize = 1;
const INDEX: usize = 4;
const REMAINING: usize = 8;
const DEPTH: usize = 12;
const INDENT_REMAINING: usize = 16;
const REPLACER_CURSOR: usize = 24;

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
const INDENT_VALUE: u8 = 12;
const INDENT_CLOSE: u8 = 13;
const PROXY_KEYS: u8 = 14;
const RESOLVE_ARRAY: u8 = 15;
const CONTAINER_ARRAY: usize = 2;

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
	ProxyKeys {
		proxy: Record,
		mode: property_keys::Mode,
	},
	TypeError,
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
	if let Some(parent) = heap.get(parent) {
		frame.set_word(DEPTH, parent.word(DEPTH) + 1);
	}
	heap.allocate(frame)
}

enum ProxyTarget {
	NextProxy(Id),
	Array,
	Other,
	Revoked,
}

fn inspect_proxy(heap: &Heap<'_>, backing: Id) -> ProxyTarget {
	let Some(backing) = heap.get(backing) else {
		return ProxyTarget::Revoked;
	};
	let (target, handler) = (backing.edges[0], backing.edges[1]);
	if target == Id::NONE || handler == Id::NONE {
		return ProxyTarget::Revoked;
	}
	let Some(target) = heap.get(target) else {
		return ProxyTarget::Revoked;
	};
	match target.data[0] {
		intrinsic::PROXY => ProxyTarget::NextProxy(target.edges[1]),
		intrinsic::ARRAY => ProxyTarget::Array,
		_ => ProxyTarget::Other,
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut value = heap
		.get(arguments)
		.unwrap_or_else(|| Record::new(Kind::Operand));
	let candidate = heap.get(value.edges[0]);
	let space = candidate.and_then(|operand| heap.get(operand.edges[0]));
	let (mut replacer, mut candidate_replacer) = (None, None);
	if let Some(candidate) = candidate {
		if intrinsic::callable(candidate) {
			replacer = Some(candidate);
		} else if !crate::coercion::is_primitive(candidate) {
			candidate_replacer = Some(candidate);
		}
	}
	heap.require(
		7 + u32::from(replacer.is_some())
			+ u32::from(space.is_some())
			+ u32::from(candidate_replacer.is_some()),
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
		state.data[0] = PREPARE_HOLDER;
	}
	if let Some(mut space) = space {
		space.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut space);
		state.edges[ROOT_HOLDER] = heap.allocate(space)?;
		state.data[0] = PREPARE_GAP;
	}
	if let Some(mut candidate) = candidate_replacer {
		candidate.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut candidate);
		if candidate.data[0] == intrinsic::PROXY {
			state.set_word(REPLACER_CURSOR, candidate.edges[1].get());
		}
		state.edges[PROPERTY_LIST] = heap.allocate(candidate)?;
		state.data[0] = PREPARE_REPLACER;
	}
	let value = heap.allocate(value)?;
	state.edges[STACK] = frame(heap, Id::NONE, key, value)?;
	heap.allocate(state)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Id) -> Id {
	let mut state = heap.read(id);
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
	if state.data[0] == PREPARE_GAP {
		state.edges[ROOT_HOLDER] = value;
		heap.write(id, state);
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
		PROXY_KEYS => {
			entry.data[0] = OBJECT_VALUE;
			entry.edges[CURSOR] =
				array::first_item(heap.read(operand.edges[1]));
			entry.edges[SUBTASK] = Id::NONE;
		}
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
	if state.data[0] != RUN {
		return prepare(heap, id, state);
	}
	let writer = state.edges[OUTPUT];
	let pretty = state.data[GAP_LENGTH] != 0;
	let current = state.edges[STACK];
	let Some(mut entry) = heap.get(current) else {
		return Ok(Step::Done(text::output(heap, writer)));
	};
	let value = heap
		.get(entry.edges[VALUE])
		.unwrap_or_else(|| Record::new(Kind::Operand));
	let cursor = entry.edges[CURSOR];
	let subtask = entry.edges[SUBTASK];
	match entry.data[0] {
		READ_VALUE => {
			let parent = heap.read(entry.edges[PARENT]);
			return Ok(Step::Read(Request::Key {
				receiver: heap.read(parent.edges[VALUE]),
				key: text::operand(cursor),
			}));
		}
		GET_HOOK => {
			if !crate::coercion::is_primitive(value)
				|| value.data[0] == intrinsic::BIGINT
			{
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
		INDENT_VALUE => {
			if write_indent(heap, writer, state, &mut entry)? {
				let parent = heap.read(entry.edges[PARENT]);
				if parent.data[0] == ARRAY_ITEMS {
					ready_to_serialize(&mut entry);
				} else {
					text::write_ascii(heap, writer, b"\"")?;
					start_quote(
						heap,
						&mut entry,
						text::operand(cursor),
						QUOTED_KEY,
					);
					entry.edges[CURSOR] = Id::NONE;
				}
			}
		}
		INDENT_CLOSE => {
			if write_indent(heap, writer, state, &mut entry)? {
				let mark = if entry.data[CONTAINER_ARRAY] != 0 {
					b"]"
				} else {
					b"}"
				};
				text::write_ascii(heap, writer, mark)?;
				state.edges[STACK] = entry.edges[PARENT];
			}
		}
		PREFIX => {
			let parent = entry.edges[PARENT];
			if let Some(mut outer) = heap.get(parent) {
				let array = outer.data[0] == ARRAY_ITEMS;
				if !array && omitted(value) {
					state.edges[STACK] = parent;
				} else if pretty {
					let prefix: &[u8] = if outer.word(INDEX) > u32::from(array)
					{
						b",\n"
					} else {
						b"\n"
					};
					text::write_ascii(heap, writer, prefix)?;
					begin_indent(&mut entry, INDENT_VALUE);
					if !array {
						outer.set_word(INDEX, 1);
						heap.write(parent, outer);
					}
				} else if array {
					if outer.word(INDEX) > 1 {
						text::write_ascii(heap, writer, b",")?;
					}
					ready_to_serialize(&mut entry);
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
			if scalar.data[0] == intrinsic::BIGINT {
				return Ok(Step::TypeError);
			}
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
					return Ok(Step::TypeError);
				}
				entry.edges[CURSOR] = ancestor.edges[PARENT];
			} else if value.data[0] == intrinsic::ARRAY {
				heap.require(2)?;
				text::write_ascii(heap, writer, b"[")?;
				entry.data[0] = ARRAY_ITEMS;
				entry.data[CONTAINER_ARRAY] = 1;
				entry.edges[SUBTASK] =
					apply_arguments::start_sequence(heap, value, Mode::Json)?;
			} else if list != Id::NONE {
				text::write_ascii(heap, writer, b"{")?;
				entry.data[0] = OBJECT_VALUE;
				entry.data[CONTAINER_ARRAY] = 0;
				entry.edges[CURSOR] = array::first_item(heap.read(list));
			} else if value.data[0] == intrinsic::PROXY {
				heap.require(1)?;
				entry.data[0] = RESOLVE_ARRAY;
				entry.data[CONTAINER_ARRAY] = 0;
				entry.edges[SUBTASK] = value.edges[1];
			} else {
				heap.require(3)?;
				text::write_ascii(heap, writer, b"{")?;
				entry.data[0] = OBJECT_KEYS;
				entry.data[CONTAINER_ARRAY] = 0;
				entry.edges[SUBTASK] = property_keys::start(
					heap,
					value,
					property_keys::Mode::Enumerable,
				)?;
			}
		}
		RESOLVE_ARRAY => match inspect_proxy(heap, subtask) {
			ProxyTarget::Revoked => return Ok(Step::TypeError),
			ProxyTarget::NextProxy(next) => {
				entry.edges[SUBTASK] = next;
			}
			ProxyTarget::Array => {
				heap.require(2)?;
				text::write_ascii(heap, writer, b"[")?;
				entry.data[0] = ARRAY_ITEMS;
				entry.data[CONTAINER_ARRAY] = 1;
				entry.edges[SUBTASK] =
					apply_arguments::start_sequence(heap, value, Mode::Json)?;
			}
			ProxyTarget::Other => {
				heap.require(1)?;
				text::write_ascii(heap, writer, b"{")?;
				entry.data[0] = PROXY_KEYS;
				entry.edges[CURSOR] = Id::NONE;
				entry.edges[SUBTASK] = Id::NONE;
				heap.write(current, entry);
				heap.write(id, state);
				return Ok(Step::ProxyKeys {
					proxy: value,
					mode: property_keys::Mode::Enumerable,
				});
			}
		},
		ARRAY_ITEMS => {
			let sequence = entry.edges[SUBTASK];
			heap.require(4)?;
			match apply_arguments::advance(heap, sequence)? {
				Sequence::Pending => return Ok(Step::Pending),
				Sequence::Request(request) => {
					return Ok(Step::Array { sequence, request });
				}
				Sequence::Done => {
					close_container(
						heap, writer, &mut state, &mut entry, b"]",
					)?;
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
				close_container(heap, writer, &mut state, &mut entry, b"}")?;
			}
		}
		QUOTED_STRING | QUOTED_KEY => {
			if entry.word(REMAINING) != 0 {
				quote_step(heap, writer, &mut entry)?;
			} else if entry.data[0] == QUOTED_STRING {
				text::write_ascii(heap, writer, b"\"")?;
				state.edges[STACK] = entry.edges[PARENT];
			} else {
				text::write_ascii(
					heap,
					writer,
					if pretty { b"\": " } else { b"\":" },
				)?;
				ready_to_serialize(&mut entry);
			}
		}
		_ => unreachable!(),
	}
	heap.write(current, entry);
	heap.write(id, state);
	Ok(Step::Pending)
}

fn prepare(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
) -> Result<Step, MemoryError> {
	if state.data[0] == PREPARE_THROW {
		return Ok(Step::TypeError);
	}
	if state.data[0] == PREPARE_REPLACER {
		let candidate = heap.read(state.edges[PROPERTY_LIST]);
		let resolved = if candidate.data[0] == intrinsic::ARRAY {
			Some(true)
		} else if candidate.data[0] == intrinsic::PROXY {
			let cursor = Id::new(state.word(REPLACER_CURSOR));
			match inspect_proxy(heap, cursor) {
				ProxyTarget::NextProxy(next) => {
					state.set_word(REPLACER_CURSOR, next.get());
					heap.write(id, state);
					return Ok(Step::Pending);
				}
				ProxyTarget::Array => Some(true),
				ProxyTarget::Other => Some(false),
				ProxyTarget::Revoked => None,
			}
		} else {
			Some(false)
		};
		state.set_word(REPLACER_CURSOR, 0);
		match resolved {
			Some(true) => {
				state.edges[PROPERTY_LIST] = keys::start(heap, candidate)?;
			}
			Some(false) => {
				state.edges[PROPERTY_LIST] = Id::NONE;
			}
			None => {
				state.edges[PROPERTY_LIST] = Id::NONE;
				state.edges[ROOT_HOLDER] = Id::NONE;
				state.data[0] = PREPARE_THROW;
				heap.write(id, state);
				return Ok(Step::Pending);
			}
		}
		state.data[0] = if state.edges[ROOT_HOLDER] != Id::NONE {
			PREPARE_GAP
		} else {
			RUN
		};
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	if state.data[0] == PREPARE_GAP {
		let value = heap.read(state.edges[ROOT_HOLDER]);
		if let Some(boxed) = object::boxed_value(heap, value) {
			let numeric = crate::number::primitive(boxed).is_some();
			if numeric || boxed.data[0] == intrinsic::TEXT {
				return Ok(Step::Convert { value, numeric });
			}
		}
		if let Some(number) = crate::number::primitive(value) {
			let count = crate::coercion::integer_or_infinity(number)
				.clamp(0.0, MAX_GAP as f64) as usize;
			for index in 0..count {
				store_gap_unit(&mut state, index, 0x20);
			}
			state.data[GAP_LENGTH] = count as u8;
		} else if value.data[0] == intrinsic::TEXT {
			let string = heap.read(value.edges[1]);
			let count = string.word(0).min(MAX_GAP as u32) as usize;
			let (mut cursor, mut offset) = (string.edges[0], 0);
			for index in 0..count {
				let unit;
				(unit, cursor, offset) = text::read_unit(heap, cursor, offset);
				store_gap_unit(&mut state, index, unit);
			}
			state.data[GAP_LENGTH] = count as u8;
		}
		state.edges[ROOT_HOLDER] = Id::NONE;
		state.data[0] = if state.edges[REPLACER] == Id::NONE {
			RUN
		} else {
			PREPARE_HOLDER
		};
	} else {
		heap.require(2)?;
		let frame = heap.read(state.edges[STACK]);
		let name =
			linking::Name::from_text(heap, text::operand(frame.edges[CURSOR]))
				.unwrap();
		let holder = object::wrap(heap, None)?.edges[1];
		let value = heap.read(frame.edges[VALUE]);
		object::set_property(heap, holder, Id::NONE, name, value)?;
		state.edges[ROOT_HOLDER] = holder;
		state.data[0] = RUN;
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

fn store_gap_unit(state: &mut Record, index: usize, unit: u16) {
	let offset = GAP_START + 2 * index;
	state.data[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
}

fn begin_indent(entry: &mut Record, phase: u8) {
	entry.data[0] = phase;
	entry.set_word(INDENT_REMAINING, entry.word(DEPTH));
}

fn write_indent(
	heap: &mut Heap<'_>,
	writer: Id,
	state: Record,
	entry: &mut Record,
) -> Result<bool, MemoryError> {
	let remaining = entry.word(INDENT_REMAINING);
	if remaining == 0 {
		return Ok(true);
	}
	let length = state.data[GAP_LENGTH] as usize;
	let mut units = [0; MAX_GAP];
	for (index, unit) in units[..length].iter_mut().enumerate() {
		let offset = GAP_START + 2 * index;
		*unit =
			u16::from_le_bytes([state.data[offset], state.data[offset + 1]]);
	}
	text::write_short_units(heap, writer, &units[..length])?;
	entry.set_word(INDENT_REMAINING, remaining - 1);
	Ok(false)
}

fn close_container(
	heap: &mut Heap<'_>,
	writer: Id,
	state: &mut Record,
	entry: &mut Record,
	mark: &[u8],
) -> Result<(), MemoryError> {
	if state.data[GAP_LENGTH] != 0 && entry.word(INDEX) != 0 {
		text::write_ascii(heap, writer, b"\n")?;
		begin_indent(entry, INDENT_CLOSE);
		entry.edges[SUBTASK] = Id::NONE;
	} else {
		text::write_ascii(heap, writer, mark)?;
		state.edges[STACK] = entry.edges[PARENT];
	}
	Ok(())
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
				|| is(record.edges[PROPERTY_LIST], Kind::JsonKeys)
				|| record.data[0] == PREPARE_REPLACER
					&& is(record.edges[PROPERTY_LIST], Kind::Operand))
			&& record.data[GAP_LENGTH] as usize <= MAX_GAP
			&& (record.edges[REPLACER] == Id::NONE
				|| heap.get(record.edges[REPLACER]).is_some_and(|value| {
					value.kind == Kind::Operand && intrinsic::callable(value)
				}))
			&& match record.data[0] {
				PREPARE_GAP => {
					is(record.edges[ROOT_HOLDER], Kind::Operand)
						&& is(record.edges[STACK], Kind::JsonFrame)
				}
				PREPARE_HOLDER => {
					record.edges[ROOT_HOLDER] == Id::NONE
						&& record.edges[REPLACER] != Id::NONE
						&& is(record.edges[STACK], Kind::JsonFrame)
				}
				PREPARE_THROW => {
					record.edges[ROOT_HOLDER] == Id::NONE
						&& record.edges[REPLACER] == Id::NONE
						&& record.edges[PROPERTY_LIST] == Id::NONE
						&& record.word(REPLACER_CURSOR) == 0
						&& is(record.edges[STACK], Kind::JsonFrame)
				}
				PREPARE_REPLACER => {
					record.edges[REPLACER] == Id::NONE
						&& is(record.edges[PROPERTY_LIST], Kind::Operand)
						&& optional(record.edges[ROOT_HOLDER], Kind::Operand)
						&& is(record.edges[STACK], Kind::JsonFrame)
						&& (record.word(REPLACER_CURSOR) == 0
							|| heap
								.get(Id::new(record.word(REPLACER_CURSOR)))
								.is_some_and(|backing| {
									backing.kind == Kind::Proxy
								}))
				}
				RUN if record.edges[REPLACER] != Id::NONE => {
					is(record.edges[ROOT_HOLDER], Kind::Object)
				}
				RUN => record.edges[ROOT_HOLDER] == Id::NONE,
				_ => false,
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
			INDENT_VALUE => {
				parent != Id::NONE
					&& is(cursor, Kind::Text)
					&& subtask == Id::NONE
					&& record.word(INDENT_REMAINING) <= record.word(DEPTH)
			}
			INDENT_CLOSE => {
				cursor == Id::NONE
					&& subtask == Id::NONE
					&& record.data[CONTAINER_ARRAY] <= 1
					&& record.word(INDENT_REMAINING) <= record.word(DEPTH)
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
			RESOLVE_ARRAY => cursor == Id::NONE && is(subtask, Kind::Proxy),
			PROXY_KEYS => cursor == Id::NONE && subtask == Id::NONE,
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
