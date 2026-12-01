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
	let keys = state.edges[KEYS];
	if state.data[PHASE] == COLLECT {
		let namespace = owner.data[0] == intrinsic::MODULE_NAMESPACE;
		if keys == Id::NONE {
			state.edges[KEYS] = if namespace {
				namespace_keys::start(heap, owner.edges[1], true)?
			} else {
				property_keys::start(heap, owner, true)?
			};
		} else {
			let keys = if namespace {
				match namespace_keys::step(heap, keys)? {
					namespace_keys::Step::Pending => return Ok(Step::Pending),
					namespace_keys::Step::Uninitialized => {
						return Ok(Step::Uninitialized);
					}
					namespace_keys::Step::Done(keys) => keys,
				}
			} else if let Some(keys) = property_keys::step(heap, keys)? {
				keys
			} else {
				return Ok(Step::Pending);
			};
			state.edges[KEYS] = array::first_item(heap.read(keys.edges[1]));
			state.data[PHASE] = SKIP_VISITED;
		}
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	let Some(item) = heap.get(keys) else {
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
				object::Search::Pending => return Ok(Step::Pending),
				object::Search::Found(_) => state.edges[KEYS] = next,
				object::Search::Missing => state.data[PHASE] = VISIT,
			}
			state.edges[LOOKUP] = Id::NONE;
		}
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	let enumerable =
		match has_property(heap, owner, key, &mut cursor, true, false)? {
			PropertyPresence::Pending => {
				state.edges[LOOKUP] = cursor;
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			PropertyPresence::Uninitialized => return Ok(Step::Uninitialized),
			PropertyPresence::Absent => false,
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
								))
					}
					_ => false,
				}
		}
}
