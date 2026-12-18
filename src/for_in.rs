use crate::evaluation::{PropertyPresence, has_property};
use crate::heap::{Heap, Id, Kind, Record};
use crate::iteration::Step;
use crate::linking::Name;
use crate::{
	MemoryError, Value, array, intrinsic, namespace_keys, object, property_keys,
};

const OWNER: usize = 1;
const KEYS: usize = 2;
const VISITED: usize = 3;
const LOOKUP: usize = 4;
pub(crate) const MODE: usize = 1;
const PHASE: usize = 2;

const COLLECT: u8 = 0;
const SKIP_VISITED: u8 = 1;
const VISIT: u8 = 2;

pub(crate) enum Request {
	Keys(Record),
	Descriptor(Record, Record),
	Prototype(Record),
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Read {
	Keys,
	Descriptor,
	Prototype,
}

impl Read {
	pub(crate) fn decode(value: u8) -> Option<Self> {
		[Self::Keys, Self::Descriptor, Self::Prototype]
			.get(usize::from(value))
			.copied()
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id, read: Read) {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	match read {
		Read::Keys => {
			state.edges[KEYS] = array::first_item(heap.read(value.edges[1]));
			state.data[PHASE] = SKIP_VISITED;
		}
		Read::Descriptor => {
			value.edges[0] = Id::NONE;
			heap.write(slot, value);
			state.edges[LOOKUP] = slot;
		}
		Read::Prototype => {
			state.data[PHASE] = COLLECT;
			if object::is_nullish(value) {
				state.edges[OWNER..].fill(Id::NONE);
			} else {
				value.edges[0] = Id::NONE;
				intrinsic::detach_receiver(&mut value);
				heap.write(slot, value);
				state.edges[OWNER] = slot;
			}
		}
	}
	heap.write(id, state);
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	source: Id,
) -> Result<Id, MemoryError> {
	let input = heap.read(source);
	let empty = input.data[0] == intrinsic::PRIMITIVE
		&& matches!(
			Value::decode(&input),
			Some(Value::Undefined | Value::Null)
		);
	let mut state = Record::new(Kind::Iteration);
	state.data[MODE] = 1;
	state.edges[0] = input.edges[0];
	if !empty {
		heap.require(2)?;
		state.edges[OWNER] = source;
		state.edges[VISITED] = object::wrap(heap, None)?.edges[1];
	}
	heap.allocate(state)
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	rest: Id,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let Some(owner) = heap.get(state.edges[OWNER]) else {
		return Ok(Step::Done);
	};
	let proxy = owner.data[0] == intrinsic::PROXY;
	let keys = state.edges[KEYS];
	if state.data[PHASE] == COLLECT {
		if proxy {
			return Ok(Step::Proxy(Request::Keys(owner)));
		}
		if keys == Id::NONE {
			state.edges[KEYS] = property_keys::start_any(
				heap,
				owner,
				property_keys::Mode::Names,
			)?;
		} else {
			let keys = match property_keys::advance(heap, keys)? {
				namespace_keys::Step::Pending => return Ok(Step::Pending),
				namespace_keys::Step::Uninitialized => {
					return Ok(Step::Uninitialized);
				}
				namespace_keys::Step::Done(keys) => keys,
			};
			state.edges[KEYS] = array::first_item(heap.read(keys.edges[1]));
			state.data[PHASE] = SKIP_VISITED;
		}
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	let Some(item) = heap.get(keys) else {
		if proxy {
			return Ok(Step::Proxy(Request::Prototype(owner)));
		}
		let parent = match object::operand_prototype(heap, owner, true)? {
			Some(parent) => parent,
			None => object::object_prototype(heap)?,
		};
		if parent == Id::NONE {
			return Ok(Step::Done);
		}
		state.edges[OWNER] =
			heap.allocate(object::from_id(heap, parent).unwrap())?;
		state.data[PHASE] = COLLECT;
		heap.write(id, state);
		return Ok(Step::Pending);
	};
	let (next, _, mut key) = array::indexed_item(item);
	let name = Name::from_text(heap, key).unwrap();
	let visited = state.edges[VISITED];
	let mut cursor = state.edges[LOOKUP];
	if state.data[PHASE] == SKIP_VISITED {
		if cursor == Id::NONE {
			state.edges[LOOKUP] = object::prepare_search(heap, visited, false)?;
		} else {
			match object::search(heap, cursor, name)? {
				object::Search::Proxy(_) => unreachable!(),
				object::Search::Pending => return Ok(Step::Pending),
				object::Search::Found(_)
				| object::Search::ArrayLength(_)
				| object::Search::TypedElement(_, _) => {
					state.edges[KEYS] = next;
				}
				object::Search::Missing | object::Search::TypedInvalid(_) => {
					state.data[PHASE] = VISIT;
				}
			}
			state.edges[LOOKUP] = Id::NONE;
		}
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	let presence = if proxy {
		let Some(descriptor) = heap.get(cursor) else {
			return Ok(Step::Proxy(Request::Descriptor(owner, key)));
		};
		use crate::proxy::descriptor as property;
		if property::undefined(descriptor) {
			PropertyPresence::Absent
		} else {
			PropertyPresence::Present(
				descriptor,
				object::ENUMERABLE
					* u8::from(property::descriptor_flag(
						heap,
						descriptor,
						b"enumerable",
					)),
			)
		}
	} else {
		has_property(heap, owner, key, &mut cursor, true, false)?
	};
	let enumerable = match presence {
		PropertyPresence::Proxy(_) => unreachable!(),
		PropertyPresence::Pending => {
			state.edges[LOOKUP] = cursor;
			heap.write(id, state);
			return Ok(Step::Pending);
		}
		PropertyPresence::Uninitialized => return Ok(Step::Uninitialized),
		PropertyPresence::Absent | PropertyPresence::TypedInvalid(_) => false,
		PropertyPresence::Present(_, flags) => {
			let enumerable = flags & object::ENUMERABLE != 0;
			heap.require(1 + u32::from(enumerable))?;
			object::set_property(
				heap,
				visited,
				Id::NONE,
				name,
				Record::new(Kind::Operand),
			)?;
			enumerable
		}
	};
	state.edges[KEYS] = next;
	state.edges[LOOKUP] = Id::NONE;
	state.data[PHASE] = SKIP_VISITED;
	heap.write(id, state);
	if enumerable {
		key.edges[0] = rest;
		Ok(Step::Value(heap.allocate(key)?))
	} else {
		Ok(Step::Pending)
	}
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let owner = state.edges[OWNER];
	let keys = state.edges[KEYS];
	let lookup = state.edges[LOOKUP];
	let key_item = |id| {
		heap.get(id).is_some_and(|item| {
			item.kind == Kind::ArrayItem
				&& array::operand(item).data[0] == intrinsic::TEXT
		})
	};
	state.data[MODE] == 1
		&& if owner == Id::NONE {
			state.edges[KEYS..].iter().all(|&edge| edge == Id::NONE)
				&& state.data[PHASE] == COLLECT
		} else {
			is(owner, Kind::Operand)
				&& is(state.edges[VISITED], Kind::Object)
				&& match state.data[PHASE] {
					COLLECT => {
						lookup == Id::NONE
							&& (optional(keys, Kind::PropertyKeys)
								|| is(keys, Kind::NamespaceKeys))
					}
					SKIP_VISITED => {
						(keys == Id::NONE || key_item(keys))
							&& optional(lookup, Kind::PropertySearch)
					}
					VISIT => {
						key_item(keys)
							&& (lookup == Id::NONE
								|| crate::evaluation::valid_property_cursor(
									heap, lookup,
								)
								|| heap.read(owner).data[0] == intrinsic::PROXY
									&& is(lookup, Kind::Operand))
					}
					_ => false,
				}
		}
}
