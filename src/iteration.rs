use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, buffer, intrinsic, object, syntax, text,
};

const REST: usize = 0;
const SOURCE: usize = 1;
const CURSOR: usize = 2;
const LOOKUP: usize = 3;
const OFFSET: usize = 0;
const INDEX: usize = 4;
const REVISION: usize = 8;
const PROTOCOL: u8 = 2;
const ARRAY_LIKE: u8 = 3;

pub(crate) fn attach_protocol(
	heap: &mut Heap<'_>,
	state: Id,
	rest: Id,
) -> Result<Id, MemoryError> {
	let mut entry = Record::new(Kind::Iteration);
	entry.edges[REST] = rest;
	entry.edges[SOURCE] = state;
	entry.data[crate::for_in::MODE] = PROTOCOL;
	heap.allocate(entry)
}

pub(crate) fn protocol(entry: Record) -> Option<Id> {
	(entry.kind == Kind::Iteration
		&& entry.data[crate::for_in::MODE] == PROTOCOL)
		.then_some(entry.edges[SOURCE])
}

pub(crate) fn index(entry: Record) -> u32 {
	entry.word(INDEX)
}

pub(crate) fn typed_out_of_bounds(heap: &Heap<'_>, iterator: Id) -> bool {
	let source = heap.read(iterator).edges[SOURCE];
	heap.get(source).is_some_and(|source| {
		source.kind == Kind::TypedArray && !buffer::view_in_bounds(heap, source)
	})
}

pub(crate) fn step_index(heap: &mut Heap<'_>, cursor: Id) -> Option<Record> {
	let mut entry = heap.read(cursor);
	let source = heap.read(entry.edges[SOURCE]);
	let length = if source.kind == Kind::TypedArray {
		buffer::element_count(heap, source)
	} else {
		source.word(0)
	};
	let index = entry.word(INDEX);
	if index >= length {
		return None;
	}
	entry.set_word(INDEX, index + 1);
	heap.write(cursor, entry);
	let mut key = Record::new(Kind::Operand);
	Value::Number(f64::from(index)).encode(&mut key);
	Some(key)
}

pub(crate) fn valid_object_cursor(
	heap: &Heap<'_>,
	id: Id,
	string: bool,
) -> bool {
	heap.get(id).is_some_and(|entry| {
		entry.kind == Kind::Iteration
			&& entry.edges[REST] == Id::NONE
			&& if entry.data[crate::for_in::MODE] == ARRAY_LIKE {
				!string
			} else {
				entry.data[crate::for_in::MODE] == 0
					&& heap.get(entry.edges[SOURCE]).is_some_and(|input| {
						if string {
							input.kind == Kind::Text
						} else {
							matches!(input.kind, Kind::Array | Kind::TypedArray)
						}
					})
			}
	})
}

pub(crate) fn start_array_like(
	heap: &mut Heap<'_>,
	mut receiver: Record,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	receiver.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut receiver);
	let mut iteration = Record::new(Kind::Iteration);
	iteration.data[crate::for_in::MODE] = ARRAY_LIKE;
	iteration.edges[SOURCE] = heap.allocate(receiver)?;
	heap.allocate(iteration)
}

pub(crate) fn array_like(heap: &Heap<'_>, id: Id) -> Option<(Record, u64)> {
	let entry = heap.get(id)?;
	if entry.kind != Kind::Iteration
		|| entry.data[crate::for_in::MODE] != ARRAY_LIKE
	{
		return None;
	}
	Some((heap.get(entry.edges[SOURCE])?, entry.number(REVISION)))
}

pub(crate) fn advance_array_like(heap: &mut Heap<'_>, id: Id) {
	let mut entry = heap.read(id);
	entry.set_number(REVISION, entry.number(REVISION) + 1);
	heap.write(id, entry);
}

pub(crate) enum Step {
	Pending,
	Done,
	Value(Id),
	ReadGetter {
		getter: Record,
		receiver: Record,
	},
	ReadProxyValue {
		target: Record,
		key: Record,
		receiver: Record,
	},
	Proxy(crate::for_in::Request),
	Uninitialized,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	source: Record,
) -> Result<Option<Id>, MemoryError> {
	let value = object::boxed_value(heap, source).unwrap_or(source);
	if !matches!(
		value.data[0],
		intrinsic::ARRAY | intrinsic::TYPED_ARRAY | intrinsic::TEXT
	) {
		return Ok(None);
	}
	let owner = value.edges[1];
	let mut iteration = Record::new(Kind::Iteration);
	iteration.edges[REST] = source.edges[0];
	iteration.edges[SOURCE] = owner;
	let source = heap.read(owner);
	match source.kind {
		Kind::Array => {
			iteration.edges[CURSOR] = array::first_item(source);
			iteration.set_number(REVISION, array::revision(source));
		}
		Kind::Text => iteration.edges[CURSOR] = source.edges[0],
		_ => {}
	}
	heap.allocate(iteration).map(Some)
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	rest: Id,
) -> Result<Step, MemoryError> {
	let mut entry = heap.read(id);
	if entry.data[crate::for_in::MODE] != 0 {
		return crate::for_in::step(heap, id, rest);
	}
	let source_id = entry.edges[SOURCE];
	let source = heap.read(source_id);
	let index = entry.word(INDEX);
	let length = if source.kind == Kind::TypedArray {
		buffer::element_count(heap, source)
	} else {
		source.word(0)
	};
	if index >= length {
		return Ok(Step::Done);
	}
	let lookup = entry.edges[LOOKUP];
	let (width, mut value) = match source.kind {
		Kind::Array => {
			let revision = array::revision(source);
			let (next, item) = if entry.number(REVISION) == revision {
				let cursor = entry.edges[CURSOR];
				let item = array::item_at(heap, cursor, index);
				(
					item.map_or(cursor, |item| array::indexed_item(item).0),
					item,
				)
			} else if lookup == Id::NONE {
				entry.edges[LOOKUP] =
					array::start_search(heap, source_id, index)?;
				heap.write(id, entry);
				return Ok(Step::Pending);
			} else {
				match array::search(heap, lookup) {
					array::Search::Pending => return Ok(Step::Pending),
					array::Search::Found(item) => {
						let item = heap.read(item);
						(array::indexed_item(item).0, Some(item))
					}
					array::Search::Missing { after, .. } => (after, None),
				}
			};
			entry.edges[CURSOR] = next;
			entry.set_number(REVISION, revision);
			let item = if item.is_some() {
				item
			} else if lookup != Id::NONE {
				match array::search_inherited(heap, lookup, source)? {
					object::Search::Pending => return Ok(Step::Pending),
					object::Search::Proxy(proxy) => {
						entry.set_word(INDEX, index + 1);
						entry.edges[LOOKUP] = Id::NONE;
						heap.write(id, entry);
						return Ok(Step::ReadProxyValue {
							target: object::from_id(heap, proxy).unwrap(),
							key: array::inherited_key(heap, lookup),
							receiver: object::from_id(heap, source_id).unwrap(),
						});
					}
					object::Search::Found(property) => {
						Some(heap.read(property))
					}
					object::Search::Missing
					| object::Search::ArrayLength(_)
					| object::Search::TypedElement(_, _)
					| object::Search::TypedInvalid(_) => None,
				}
			} else if object::array_index_prototype(heap, source) != Id::NONE {
				entry.edges[LOOKUP] =
					array::start_search(heap, source_id, index)?;
				heap.write(id, entry);
				return Ok(Step::Pending);
			} else {
				None
			};
			if let Some(getter) =
				item.and_then(object::accessor).and_then(|accessor| {
					object::accessor_method(heap, accessor, false)
				}) {
				entry.set_word(INDEX, index + 1);
				entry.edges[LOOKUP] = Id::NONE;
				heap.write(id, entry);
				return Ok(Step::ReadGetter {
					getter,
					receiver: object::from_id(heap, source_id).unwrap(),
				});
			}
			let value =
				item.map_or_else(|| Record::new(Kind::Operand), array::operand);
			(1, value)
		}
		Kind::TypedArray => {
			if lookup == Id::NONE {
				let mut key = Record::new(Kind::Operand);
				Value::Number(f64::from(index)).encode(&mut key);
				entry.edges[LOOKUP] =
					buffer::start_access(heap, source_id, key)?;
				heap.write(id, entry);
				return Ok(Step::Pending);
			}
			let Some(value) = buffer::access_element(heap, lookup, None)?
			else {
				return Ok(Step::Pending);
			};
			(1, value)
		}
		Kind::Text => {
			heap.require(3)?;
			let (next, offset, width, value) = text::take_code_point(
				heap,
				entry.edges[CURSOR],
				entry.data[OFFSET],
				length - index,
			)?;
			entry.edges[CURSOR] = next;
			entry.data[OFFSET] = offset;
			(width, value)
		}
		_ => unreachable!(),
	};
	value.edges[0] = rest;
	let value = heap.allocate(value)?;
	entry.set_word(INDEX, index + width);
	entry.edges[LOOKUP] = Id::NONE;
	heap.write(id, entry);
	Ok(Step::Value(value))
}

pub(crate) fn valid(heap: &Heap<'_>, entry: Record) -> bool {
	let optional = |id, kind| {
		id == Id::NONE || heap.get(id).is_some_and(|value| value.kind == kind)
	};
	let cursor = entry.edges[CURSOR];
	let lookup = entry.edges[LOOKUP];
	crate::evaluation::valid_stack_slot(heap, entry.edges[REST])
		&& match entry.data[crate::for_in::MODE] {
			1 => crate::for_in::valid(heap, entry),
			PROTOCOL => {
				heap.get(entry.edges[SOURCE])
					.is_some_and(|state| state.kind == Kind::IteratorProtocol)
					&& entry.edges[2..].iter().all(|&edge| edge == Id::NONE)
			}
			ARRAY_LIKE => {
				entry.edges[REST] == Id::NONE
					&& entry.edges[2..].iter().all(|&edge| edge == Id::NONE)
					&& entry.number(REVISION) <= 9_007_199_254_740_991
					&& heap.get(entry.edges[SOURCE]).is_some_and(|source| {
						source.kind == Kind::Operand
							&& !crate::coercion::is_primitive(source)
					})
			}
			0 => {
				entry.edges[4] == Id::NONE
					&& heap.get(entry.edges[SOURCE]).is_some_and(|source| {
						match source.kind {
							Kind::Array => {
								optional(cursor, Kind::ArrayItem)
									&& optional(lookup, Kind::ArraySearch)
							}
							Kind::TypedArray => {
								cursor == Id::NONE
									&& entry.word(INDEX)
										<= buffer::max_element_count(
											heap, source,
										)
									&& optional(lookup, Kind::ByteAccess)
							}
							Kind::Text => {
								lookup == Id::NONE
									&& entry.word(INDEX) <= source.word(0)
									&& (entry.word(INDEX) == source.word(0))
										== (cursor == Id::NONE)
									&& syntax::valid_cursor(
										heap,
										cursor,
										entry.data[OFFSET],
									)
							}
							_ => false,
						}
					})
			}
			_ => false,
		}
}
