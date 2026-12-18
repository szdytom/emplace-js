use crate::apply_arguments::{Request, to_length};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, coercion, intrinsic, linking, object,
	property_keys, text,
};

const CALLBACK: usize = 0;
const FRAME: usize = 1;
const RESULT: usize = 2;
const PARENT: usize = 0;
const HOLDER: usize = 1;
const KEY: usize = 2;
const VALUE: usize = 3;
const CURSOR: usize = 4;
const INDEX: usize = 8;
const LENGTH: usize = 16;
const PROXY: usize = 24;

const READ: u8 = 0;
const INSPECT: u8 = 1;
const IS_ARRAY: u8 = 2;
const LENGTH_READ: u8 = 3;
const LENGTH_CONVERT: u8 = 4;
const ARRAY: u8 = 5;
const ENUMERATE: u8 = 6;
const PROXY_KEYS: u8 = 7;
const OBJECT: u8 = 8;
const CALL: u8 = 9;
const APPLY: u8 = 10;

pub(crate) enum Step {
	Pending,
	Read(Request),
	ProxyKeys {
		proxy: Record,
		mode: property_keys::Mode,
	},
	Call {
		callback: Record,
		holder: Record,
		key: Record,
		value: Record,
	},
	Apply {
		holder: Record,
		key: Record,
		replacement: Record,
	},
	Done(Record),
	TypeError,
	ReferenceError,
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

fn push(
	heap: &mut Heap<'_>,
	parent: Id,
	holder: Id,
	key: Id,
) -> Result<Id, MemoryError> {
	let mut frame = Record::new(Kind::JsonReviveFrame);
	frame.edges[PARENT] = parent;
	frame.edges[HOLDER] = holder;
	frame.edges[KEY] = key;
	heap.allocate(frame)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	value: Record,
	callback: Id,
) -> Result<Id, MemoryError> {
	heap.require(7)?;
	let holder = object::wrap(heap, None)?;
	let key = text::ascii(heap, "")?;
	let name = linking::Name::from_text(heap, text::operand(key)).unwrap();
	object::set_property(heap, holder.edges[1], Id::NONE, name, value)?;
	let holder = heap.allocate(holder)?;
	let mut state = Record::new(Kind::JsonRevive);
	state.edges[CALLBACK] = callback;
	state.edges[FRAME] = push(heap, Id::NONE, holder, key)?;
	heap.allocate(state)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Id) -> Id {
	let mut state = heap.read(id);
	let frame = state.edges[FRAME];
	let mut entry = heap.read(frame);
	let mut operand = heap.read(value);
	let rest = operand.edges[0];
	match entry.data[0] {
		READ | CALL => {
			operand.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut operand);
			heap.write(value, operand);
			entry.edges[VALUE] = value;
			entry.data[0] = if entry.data[0] == READ {
				INSPECT
			} else {
				APPLY
			};
			heap.write(frame, entry);
		}
		LENGTH_READ => {
			operand.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut operand);
			heap.write(value, operand);
			entry.edges[CURSOR] = value;
			entry.data[0] = LENGTH_CONVERT;
			heap.write(frame, entry);
		}
		LENGTH_CONVERT => {
			let number = Value::decode(&operand).unwrap().numeric();
			entry.set_number(LENGTH, to_length(number));
			entry.set_number(INDEX, 0);
			entry.edges[CURSOR] = Id::NONE;
			entry.data[0] = ARRAY;
			heap.write(frame, entry);
		}
		PROXY_KEYS => {
			let keys = heap.read(operand.edges[1]);
			entry.edges[CURSOR] = array::first_item(keys);
			entry.data[0] = OBJECT;
			heap.write(frame, entry);
		}
		APPLY => {
			state.edges[FRAME] = entry.edges[PARENT];
			heap.write(id, state);
		}
		_ => unreachable!(),
	}
	rest
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let current = state.edges[FRAME];
	let mut entry = heap.read(current);
	match entry.data[0] {
		READ => {
			return Ok(Step::Read(Request::Key {
				receiver: heap.read(entry.edges[HOLDER]),
				key: text::operand(entry.edges[KEY]),
			}));
		}
		INSPECT => {
			let value = heap.read(entry.edges[VALUE]);
			if coercion::is_primitive(value) {
				entry.data[0] = CALL;
			} else if value.data[0] == intrinsic::PROXY {
				entry.set_word(PROXY, value.edges[1].get());
				entry.data[0] = IS_ARRAY;
			} else if value.data[0] == intrinsic::ARRAY {
				entry.data[0] = LENGTH_READ;
			} else {
				entry.edges[CURSOR] = property_keys::start_any(
					heap,
					value,
					property_keys::Mode::Enumerable,
				)?;
				entry.data[0] = ENUMERATE;
			}
		}
		IS_ARRAY => {
			let cursor = entry.word(PROXY);
			match inspect_proxy(heap, Id::new(cursor)) {
				ProxyTarget::Revoked => return Ok(Step::TypeError),
				ProxyTarget::NextProxy(next) => {
					entry.set_word(PROXY, next.get());
				}
				ProxyTarget::Array => {
					entry.set_word(PROXY, 0);
					entry.data[0] = LENGTH_READ;
				}
				ProxyTarget::Other => {
					entry.set_word(PROXY, 0);
					entry.data[0] = PROXY_KEYS;
					let proxy = heap.read(entry.edges[VALUE]);
					heap.write(current, entry);
					heap.write(id, state);
					return Ok(Step::ProxyKeys {
						proxy,
						mode: property_keys::Mode::Enumerable,
					});
				}
			}
		}
		LENGTH_READ => {
			return Ok(Step::Read(Request::Named {
				receiver: heap.read(entry.edges[VALUE]),
				name: "length",
			}));
		}
		LENGTH_CONVERT => {
			return Ok(Step::Read(Request::Number(
				heap.read(entry.edges[CURSOR]),
			)));
		}
		ARRAY => {
			let index = entry.number(INDEX);
			if index == entry.number(LENGTH) {
				entry.data[0] = CALL;
			} else {
				heap.require(3)?;
				let mut key = Record::new(Kind::Operand);
				Value::Number(index as f64).encode(&mut key);
				let key = text::primitive_text(heap, key)?.unwrap();
				state.edges[FRAME] =
					push(heap, current, entry.edges[VALUE], key)?;
				entry.set_number(INDEX, index + 1);
			}
		}
		ENUMERATE => match property_keys::advance(heap, entry.edges[CURSOR])? {
			crate::namespace_keys::Step::Pending => {
				return Ok(Step::Pending);
			}
			crate::namespace_keys::Step::Uninitialized => {
				return Ok(Step::ReferenceError);
			}
			crate::namespace_keys::Step::Done(keys) => {
				entry.edges[CURSOR] =
					array::first_item(heap.read(keys.edges[1]));
				entry.data[0] = OBJECT;
			}
		},
		OBJECT => {
			if let Some(item) = heap.get(entry.edges[CURSOR]) {
				let (next, _, key) = array::indexed_item(item);
				state.edges[FRAME] =
					push(heap, current, entry.edges[VALUE], key.edges[1])?;
				entry.edges[CURSOR] = next;
			} else {
				entry.data[0] = CALL;
			}
		}
		CALL => {
			return Ok(Step::Call {
				callback: heap.read(state.edges[CALLBACK]),
				holder: heap.read(entry.edges[HOLDER]),
				key: text::operand(entry.edges[KEY]),
				value: heap.read(entry.edges[VALUE]),
			});
		}
		APPLY => {
			let replacement = heap.read(entry.edges[VALUE]);
			if entry.edges[PARENT] == Id::NONE {
				return Ok(Step::Done(replacement));
			}
			return Ok(Step::Apply {
				holder: heap.read(entry.edges[HOLDER]),
				key: text::operand(entry.edges[KEY]),
				replacement,
			});
		}
		_ => unreachable!(),
	}
	heap.write(current, entry);
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	if record.kind == Kind::JsonRevive {
		return heap.get(record.edges[CALLBACK]).is_some_and(|entry| {
			entry.kind == Kind::Operand && intrinsic::callable(entry)
		}) && is(record.edges[FRAME], Kind::JsonReviveFrame)
			&& record.edges[RESULT..].iter().all(|&id| id == Id::NONE);
	}
	let cursor = record.edges[CURSOR];
	let phase = record.data[0];
	let proxy = record.word(PROXY);
	optional(record.edges[PARENT], Kind::JsonReviveFrame)
		&& is(record.edges[HOLDER], Kind::Operand)
		&& is(record.edges[KEY], Kind::Text)
		&& match phase {
			READ => {
				record.edges[VALUE] == Id::NONE
					&& cursor == Id::NONE
					&& proxy == 0
			}
			INSPECT | LENGTH_READ | CALL | APPLY | PROXY_KEYS => {
				is(record.edges[VALUE], Kind::Operand)
					&& cursor == Id::NONE
					&& proxy == 0
			}
			IS_ARRAY => {
				is(record.edges[VALUE], Kind::Operand)
					&& cursor == Id::NONE
					&& proxy != 0
					&& heap
						.get(Id::new(proxy))
						.is_some_and(|backing| backing.kind == Kind::Proxy)
			}
			LENGTH_CONVERT => {
				is(record.edges[VALUE], Kind::Operand)
					&& is(cursor, Kind::Operand)
					&& proxy == 0
			}
			ARRAY => {
				is(record.edges[VALUE], Kind::Operand)
					&& cursor == Id::NONE
					&& proxy == 0
					&& record.number(INDEX) <= record.number(LENGTH)
			}
			ENUMERATE => {
				is(record.edges[VALUE], Kind::Operand)
					&& (is(cursor, Kind::PropertyKeys)
						|| is(cursor, Kind::NamespaceKeys))
					&& proxy == 0
			}
			OBJECT => {
				is(record.edges[VALUE], Kind::Operand)
					&& optional(cursor, Kind::ArrayItem)
					&& proxy == 0
			}
			_ => false,
		}
}
