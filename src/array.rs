use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, iterator_protocol, linking, object, text};

const HEAD: usize = 0;
const TAIL: usize = 1;
pub(crate) const CURSOR: usize = 4;
pub(crate) const PROPERTIES: usize = 2;
const PROTOTYPE: usize = 3;
pub(crate) const ARRAY_INTRINSIC: usize = 4;
const LENGTH_READONLY: usize = 5;
const JOINING: usize = 6;
const CUSTOM_PROTOTYPE: usize = 7;
const UNSCOPABLES_READY: usize = 16;
const NEXT: usize = 0;
const PREVIOUS: usize = 1;
const INDEX: usize = 24;
const REVISION: usize = 8;
const SPREAD_PROTOCOL: usize = 0;
const SPREAD_TARGET: usize = 1;
const SPREAD_ITERATING: usize = 0;
const INHERITED_SEARCH: usize = 2;
const INHERITED_KEY: usize = 3;

pub(crate) fn allocate(
	heap: &mut Heap<'_>,
	length: u32,
) -> Result<Id, MemoryError> {
	let mut array = Record::new(Kind::Array);
	array.set_word(0, length);
	heap.allocate(array)
}

pub(crate) fn length(heap: &Heap<'_>, id: Id) -> u32 {
	heap.read(id).word(0)
}

pub(crate) fn length_writable(array: Record) -> bool {
	array.data[LENGTH_READONLY] == 0
}

pub(crate) fn make_length_readonly(heap: &mut Heap<'_>, id: Id) {
	let mut array = heap.read(id);
	array.data[LENGTH_READONLY] = 1;
	heap.write(id, array);
}

pub(crate) fn is_joining(heap: &Heap<'_>, id: Id) -> bool {
	heap.read(id).data[JOINING] != 0
}

pub(crate) fn set_joining(heap: &mut Heap<'_>, id: Id, joining: bool) {
	let mut array = heap.read(id);
	array.data[JOINING] = u8::from(joining);
	heap.write(id, array);
}

pub(crate) fn revision(array: Record) -> u64 {
	array.number(REVISION)
}

pub(crate) fn unscopables_ready(array: Record) -> bool {
	array.data[UNSCOPABLES_READY] != 0
}

pub(crate) fn mark_unscopables_ready(heap: &mut Heap<'_>, id: Id) {
	let mut array = heap.read(id);
	array.data[UNSCOPABLES_READY] = 1;
	heap.write(id, array);
}

pub(crate) fn prototype_override(array: Record) -> Option<Id> {
	(array.data[CUSTOM_PROTOTYPE] != 0).then_some(array.edges[PROTOTYPE])
}

pub(crate) fn set_prototype(array: &mut Record, prototype: Id) {
	array.data[CUSTOM_PROTOTYPE] = 1;
	array.edges[PROTOTYPE] = prototype;
}

pub(crate) fn array_length(value: f64) -> Option<u32> {
	let integer = value as u32;
	(value == f64::from(integer)).then_some(integer)
}

pub(crate) fn operand(item: Record) -> Record {
	object::operand(item)
}

pub(crate) fn first_item(array: Record) -> Id {
	array.edges[HEAD]
}

pub(crate) fn indexed_item(item: Record) -> (Id, u32, Record) {
	(item.edges[NEXT], item.word(INDEX), operand(item))
}

pub(crate) fn last_item(array: Record) -> Id {
	array.edges[TAIL]
}

pub(crate) fn item_at(
	heap: &Heap<'_>,
	cursor: Id,
	index: u32,
) -> Option<Record> {
	heap.get(cursor).filter(|item| item.word(INDEX) == index)
}

pub(crate) fn previous_item(item: Record) -> Id {
	item.edges[PREVIOUS]
}

pub(crate) fn start_spread(
	heap: &mut Heap<'_>,
	input: Id,
	target: Id,
) -> Result<Id, MemoryError> {
	heap.require(2 + u32::from(target == Id::NONE))?;
	let protocol = iterator_protocol::start(heap, input)?;
	create_spread(heap, protocol, target, false)
}

pub(crate) fn start_rest(
	heap: &mut Heap<'_>,
	protocol: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	create_spread(heap, protocol, Id::NONE, true)
}

pub(crate) fn start_spread_with_method(
	heap: &mut Heap<'_>,
	input: Id,
	method: Id,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let protocol = iterator_protocol::start_with_method(heap, input, method)?;
	create_spread(heap, protocol, Id::NONE, false)
}

fn create_spread(
	heap: &mut Heap<'_>,
	protocol: Id,
	target: Id,
	acquired: bool,
) -> Result<Id, MemoryError> {
	let mut spread = Record::new(Kind::ArraySpread);
	spread.edges[SPREAD_PROTOCOL] = protocol;
	spread.data[SPREAD_ITERATING] = u8::from(acquired);
	spread.edges[SPREAD_TARGET] = if target == Id::NONE {
		allocate(heap, 0)?
	} else {
		target
	};
	heap.allocate(spread)
}

pub(crate) fn spread_state(record: Record) -> (Id, Id, bool) {
	(
		record.edges[SPREAD_PROTOCOL],
		record.edges[SPREAD_TARGET],
		record.data[SPREAD_ITERATING] == 0,
	)
}

pub(crate) fn spread_begin(heap: &mut Heap<'_>, frame: Id) {
	let mut spread = heap.read(frame);
	spread.data[SPREAD_ITERATING] = 1;
	heap.write(frame, spread);
}

pub(crate) fn replace_item(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut item = heap.read(id);
	object::record_value(&mut item, value);
	heap.write(id, item);
}

fn insert(
	heap: &mut Heap<'_>,
	id: Id,
	before: Id,
	after: Id,
	index: u32,
	value: Record,
) -> Result<Id, MemoryError> {
	let mut array = heap.read(id);
	let mut item = Record::new(Kind::ArrayItem);
	item.edges[PREVIOUS] = before;
	item.edges[NEXT] = after;
	item.set_word(INDEX, index);
	object::record_value(&mut item, value);
	let item = heap.allocate(item)?;
	if let Some(mut predecessor) = heap.get(before) {
		predecessor.edges[NEXT] = item;
		heap.write(before, predecessor);
	} else {
		array.edges[HEAD] = item;
	}
	if let Some(mut successor) = heap.get(after) {
		successor.edges[PREVIOUS] = item;
		heap.write(after, successor);
	} else {
		array.edges[TAIL] = item;
	}
	array.set_word(0, array.word(0).max(index + 1));
	array.set_number(REVISION, revision(array).wrapping_add(1));
	heap.write(id, array);
	Ok(item)
}

pub(crate) fn append(
	heap: &mut Heap<'_>,
	id: Id,
	value: Option<Record>,
) -> Result<(), MemoryError> {
	let mut array = heap.read(id);
	let length = array.word(0);
	if let Some(value) = value {
		insert(heap, id, array.edges[TAIL], Id::NONE, length, value)?;
	} else {
		array.set_word(0, length + 1);
		heap.write(id, array);
	}
	Ok(())
}

pub(crate) fn insert_at_tail(
	heap: &mut Heap<'_>,
	id: Id,
	index: u32,
	value: Record,
) -> Result<(), MemoryError> {
	let tail = last_item(heap.read(id));
	insert(heap, id, tail, Id::NONE, index, value)?;
	Ok(())
}

fn unlink(heap: &mut Heap<'_>, array: &mut Record, item: Record) {
	array.edges[CURSOR] = Id::NONE;
	array.set_number(REVISION, revision(*array).wrapping_add(1));
	let previous = item.edges[PREVIOUS];
	let next = item.edges[NEXT];
	if let Some(mut predecessor) = heap.get(previous) {
		predecessor.edges[NEXT] = next;
		heap.write(previous, predecessor);
	} else {
		array.edges[HEAD] = next;
	}
	if let Some(mut successor) = heap.get(next) {
		successor.edges[PREVIOUS] = previous;
		heap.write(next, successor);
	} else {
		array.edges[TAIL] = previous;
	}
}

pub(crate) fn remove_item(heap: &mut Heap<'_>, owner: Id, item: Id) {
	let mut array = heap.read(owner);
	let item = heap.read(item);
	unlink(heap, &mut array, item);
	heap.write(owner, array);
}

pub(crate) enum Resize {
	Pending,
	Done,
	Blocked,
}

pub(crate) fn resize_step(heap: &mut Heap<'_>, id: Id, length: u32) -> Resize {
	let mut array = heap.read(id);
	if let Some(tail) = heap
		.get(array.edges[TAIL])
		.filter(|tail| tail.word(INDEX) >= length)
	{
		if object::attributes(tail) & object::CONFIGURABLE == 0 {
			array.set_word(0, tail.word(INDEX) + 1);
			heap.write(id, array);
			return Resize::Blocked;
		}
		unlink(heap, &mut array, tail);
		heap.write(id, array);
		Resize::Pending
	} else {
		array.set_word(0, length);
		heap.write(id, array);
		Resize::Done
	}
}

pub(crate) fn length_operand(heap: &Heap<'_>, id: Id) -> Record {
	let mut value = Record::new(Kind::Operand);
	Value::Number(f64::from(length(heap, id))).encode(&mut value);
	value
}

pub(crate) fn start_search(
	heap: &mut Heap<'_>,
	id: Id,
	index: u32,
) -> Result<Id, MemoryError> {
	let mut search = Record::new(Kind::ArraySearch);
	let mut array = heap.read(id);
	let tail = array.edges[TAIL];
	let cursor = array.edges[CURSOR];
	let mut start = array.edges[HEAD];
	if heap.get(tail).is_some_and(|item| item.word(INDEX) <= index) {
		start = tail;
	} else if let Some(item) = heap.get(cursor) {
		// Start at or before the requested index, including for holes.
		let neighbor = match item.word(INDEX).cmp(&index) {
			core::cmp::Ordering::Less => item.edges[NEXT],
			core::cmp::Ordering::Greater => item.edges[PREVIOUS],
			core::cmp::Ordering::Equal => cursor,
		};
		if heap
			.get(neighbor)
			.is_some_and(|item| item.word(INDEX) <= index)
		{
			start = neighbor;
		} else if item.word(INDEX) < index {
			start = cursor;
		}
	}
	if start != cursor {
		array.edges[CURSOR] = start;
		heap.write(id, array);
	}
	search.edges[0] = start;
	search.set_word(0, index);
	heap.allocate(search)
}

pub(crate) enum Search {
	Pending,
	Found(Id),
	Missing { before: Id, after: Id },
}

// Only skip the pure linked-list traversal. The matching item and any
// prototype lookup still go through `search` and the regular evaluator.
pub(crate) fn skip_before(heap: &mut Heap<'_>, cursor: Id, budget: u64) -> u64 {
	let Some(mut scan) =
		heap.get(cursor).filter(|r| r.kind == Kind::ArraySearch)
	else {
		return 0;
	};
	let index = scan.word(0);
	let mut work = 0;
	while work < budget
		&& let Some(item) = heap.get(scan.edges[0])
		&& item.word(INDEX) < index
	{
		scan.edges[1] = scan.edges[0];
		scan.edges[0] = item.edges[NEXT];
		work += 1;
	}
	if work != 0 {
		heap.write(cursor, scan);
	}
	work
}

pub(crate) fn search(heap: &mut Heap<'_>, cursor: Id) -> Search {
	let mut scan = heap.read(cursor);
	let next = scan.edges[0];
	let before = scan.edges[1];
	let Some(item) = heap.get(next) else {
		return Search::Missing {
			before,
			after: Id::NONE,
		};
	};
	let index = scan.word(0);
	match item.word(INDEX).cmp(&index) {
		core::cmp::Ordering::Equal => Search::Found(next),
		core::cmp::Ordering::Greater => Search::Missing {
			before,
			after: next,
		},
		core::cmp::Ordering::Less => {
			scan.edges[0] = item.edges[NEXT];
			scan.edges[1] = next;
			heap.write(cursor, scan);
			Search::Pending
		}
	}
}

pub(crate) fn search_inherited(
	heap: &mut Heap<'_>,
	cursor: Id,
	receiver: Record,
) -> Result<object::Search, MemoryError> {
	let mut search = heap.read(cursor);
	let inherited = search.edges[INHERITED_SEARCH];
	if inherited == Id::NONE {
		let parent = object::array_index_prototype(heap, receiver);
		if parent == Id::NONE {
			return Ok(object::Search::Missing);
		}
		heap.require(3)?;
		let mut value = Record::new(Kind::Operand);
		Value::Number(f64::from(search.word(0))).encode(&mut value);
		search.edges[INHERITED_KEY] =
			text::primitive_text(heap, value)?.unwrap();
		search.edges[INHERITED_SEARCH] =
			object::prepare_search(heap, parent, true)?;
		heap.write(cursor, search);
		Ok(object::Search::Pending)
	} else {
		let key = text::operand(search.edges[INHERITED_KEY]);
		let name = linking::Name::from_text(heap, key).unwrap();
		object::search(heap, inherited, name)
	}
}

pub(crate) fn inherited_key(heap: &Heap<'_>, cursor: Id) -> Record {
	text::operand(heap.read(cursor).edges[INHERITED_KEY])
}

pub(crate) fn put(
	heap: &mut Heap<'_>,
	array: Id,
	frame: Id,
	result: Search,
	value: Record,
) -> Result<Id, MemoryError> {
	match result {
		Search::Found(id) => {
			replace_item(heap, id, value);
			Ok(id)
		}
		Search::Missing { before, after } => {
			let index = heap.read(frame).word(0);
			insert(heap, array, before, after, index, value)
		}
		Search::Pending => unreachable!(),
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let optional = |id, kind| {
		id == Id::NONE || heap.get(id).is_some_and(|record| record.kind == kind)
	};
	match record.kind {
		Kind::Array => {
			let mut next = record.edges[HEAD];
			let mut previous = Id::NONE;
			let mut minimum = 0;
			for _ in 0..heap.end() {
				if next == Id::NONE {
					break;
				}
				let Some(item) = heap
					.get(next)
					.filter(|entry| entry.kind == Kind::ArrayItem)
				else {
					return false;
				};
				let index = item.word(INDEX);
				if item.edges[PREVIOUS] != previous
					|| index < minimum
					|| index >= record.word(0)
				{
					return false;
				}
				minimum = index + 1;
				previous = next;
				next = item.edges[NEXT];
			}
			next == Id::NONE
				&& record.edges[CURSOR] == Id::NONE
				&& record.data[ARRAY_INTRINSIC] <= 1
				&& record.data[LENGTH_READONLY] <= 1
				&& record.data[JOINING] <= 1
				&& record.data[CUSTOM_PROTOTYPE] <= 1
				&& record.data[UNSCOPABLES_READY] <= 1
				&& (record.edges[PROTOTYPE] == Id::NONE
					|| record.data[CUSTOM_PROTOTYPE] == 1
						&& object::valid_prototype(
							heap,
							record.edges[PROTOTYPE],
						))
				&& record.data[crate::object::NON_EXTENSIBLE] <= 1
				&& previous == record.edges[TAIL]
				&& optional(record.edges[PROPERTIES], Kind::Property)
		}
		Kind::ArrayItem => {
			optional(record.edges[NEXT], Kind::ArrayItem)
				&& optional(record.edges[PREVIOUS], Kind::ArrayItem)
				&& object::valid_property_value(heap, record)
		}
		Kind::ArraySearch => {
			optional(record.edges[0], Kind::ArrayItem)
				&& optional(record.edges[1], Kind::ArrayItem)
				&& record.word(0) != u32::MAX
				&& optional(
					record.edges[INHERITED_SEARCH],
					Kind::PropertySearch,
				)
				&& optional(record.edges[INHERITED_KEY], Kind::Text)
				&& (record.edges[INHERITED_SEARCH] == Id::NONE)
					== (record.edges[INHERITED_KEY] == Id::NONE)
				&& record.edges[4] == Id::NONE
		}
		Kind::ArraySpread => {
			heap.get(record.edges[SPREAD_PROTOCOL])
				.is_some_and(|state| state.kind == Kind::IteratorProtocol)
				&& heap
					.get(record.edges[SPREAD_TARGET])
					.is_some_and(|target| target.kind == Kind::Array)
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
				&& record.data[SPREAD_ITERATING] <= 1
		}
		_ => unreachable!(),
	}
}
