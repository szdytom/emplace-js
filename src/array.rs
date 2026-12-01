use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, syntax, text};

const HEAD: usize = 0;
const TAIL: usize = 1;
pub(crate) const PROPERTIES: usize = 2;
const NEXT: usize = 0;
const PREVIOUS: usize = 1;
const VALUE: usize = 2;
const INDEX: usize = 24;
const REVISION: usize = 8;
const SPREAD_CURSOR: usize = 0;
const SPREAD_TARGET: usize = 1;
const SPREAD_INDEX: usize = 0;
const SPREAD_LENGTH: usize = 4;
const SPREAD_TEXT: usize = 8;
const SPREAD_OFFSET: usize = 9;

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

pub(crate) fn revision(array: Record) -> u64 {
	array.number(REVISION)
}

pub(crate) fn array_length(value: f64) -> Option<u32> {
	let integer = value as u32;
	(value == f64::from(integer)).then_some(integer)
}

pub(crate) fn operand(item: Record) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.edges[1] = item.edges[VALUE];
	value.data[..INDEX].copy_from_slice(&item.data[..INDEX]);
	value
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

pub(crate) fn take_at(heap: &Heap<'_>, cursor: Id, index: u32) -> (Id, Record) {
	if let Some(item) =
		heap.get(cursor).filter(|item| item.word(INDEX) == index)
	{
		(item.edges[NEXT], operand(item))
	} else {
		(cursor, Record::new(Kind::Operand))
	}
}

pub(crate) fn previous_item(item: Record) -> Id {
	item.edges[PREVIOUS]
}

pub(crate) fn start_spread(
	heap: &mut Heap<'_>,
	source: Record,
	target: Id,
) -> Result<Id, MemoryError> {
	heap.require(1 + u32::from(target == Id::NONE))?;
	let mut spread = Record::new(Kind::ArraySpread);
	let from_text = source.kind == Kind::Text;
	spread.data[SPREAD_TEXT] = u8::from(from_text);
	spread.edges[SPREAD_CURSOR] = if from_text {
		source.edges[0]
	} else {
		first_item(source)
	};
	spread.edges[SPREAD_TARGET] = if target == Id::NONE {
		allocate(heap, 0)?
	} else {
		target
	};
	spread.set_word(SPREAD_LENGTH, source.word(0));
	heap.allocate(spread)
}

pub(crate) fn spread_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut spread = heap.read(id);
	let index = spread.word(SPREAD_INDEX);
	let target = spread.edges[SPREAD_TARGET];
	if index == spread.word(SPREAD_LENGTH) {
		return Ok(Some(target));
	}
	let cursor = spread.edges[SPREAD_CURSOR];
	let (next, offset, width, value) = if spread.data[SPREAD_TEXT] != 0 {
		heap.require(3)?;
		text::take_code_point(
			heap,
			cursor,
			spread.data[SPREAD_OFFSET],
			spread.word(SPREAD_LENGTH) - index,
		)?
	} else {
		let (next, value) = take_at(heap, cursor, index);
		(next, 0, 1, value)
	};
	append(heap, target, Some(value))?;
	spread.edges[SPREAD_CURSOR] = next;
	spread.data[SPREAD_OFFSET] = offset;
	spread.set_word(SPREAD_INDEX, index + width);
	heap.write(id, spread);
	Ok(None)
}

pub(crate) fn replace_item(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut item = heap.read(id);
	set_value(&mut item, value);
	heap.write(id, item);
}

fn set_value(item: &mut Record, value: Record) {
	item.edges[VALUE] = value.edges[1];
	item.data[..INDEX].copy_from_slice(&value.data[..INDEX]);
	item.data[2] = 0;
}

fn insert(
	heap: &mut Heap<'_>,
	id: Id,
	before: Id,
	after: Id,
	index: u32,
	value: Record,
) -> Result<(), MemoryError> {
	let mut array = heap.read(id);
	let mut item = Record::new(Kind::ArrayItem);
	item.edges[PREVIOUS] = before;
	item.edges[NEXT] = after;
	item.set_word(INDEX, index);
	set_value(&mut item, value);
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
	Ok(())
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

fn unlink(heap: &mut Heap<'_>, array: &mut Record, item: Record) {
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

pub(crate) fn pop(heap: &mut Heap<'_>, id: Id) -> Record {
	let mut array = heap.read(id);
	let length = array.word(0);
	let mut value = Record::new(Kind::Operand);
	if length == 0 {
		return value;
	}
	if let Some(tail) = heap
		.get(array.edges[TAIL])
		.filter(|tail| tail.word(INDEX) == length - 1)
	{
		value = operand(tail);
		unlink(heap, &mut array, tail);
	}
	array.set_word(0, length - 1);
	heap.write(id, array);
	value
}

pub(crate) fn resize_step(heap: &mut Heap<'_>, id: Id, length: u32) -> bool {
	let mut array = heap.read(id);
	if let Some(tail) = heap
		.get(array.edges[TAIL])
		.filter(|tail| tail.word(INDEX) >= length)
	{
		unlink(heap, &mut array, tail);
		heap.write(id, array);
		false
	} else {
		array.set_word(0, length);
		heap.write(id, array);
		true
	}
}

pub(crate) fn property_name(name: &[u8]) -> bool {
	matches!(name, b"length" | b"push" | b"pop")
}

pub(crate) fn property(heap: &Heap<'_>, id: Id, name: &[u8]) -> Record {
	let mut value = Record::new(Kind::Operand);
	let method = match name {
		b"push" => intrinsic::Builtin::ArrayPush,
		b"pop" => intrinsic::Builtin::ArrayPop,
		b"length" => {
			Value::Number(f64::from(length(heap, id))).encode(&mut value);
			return value;
		}
		_ => unreachable!(),
	};
	value.data[0] = intrinsic::BUILTIN_FUNCTION;
	value.data[1] = method as u8;
	value.edges[2] = id;
	value
}

pub(crate) fn start_search(
	heap: &mut Heap<'_>,
	id: Id,
	index: u32,
) -> Result<Id, MemoryError> {
	let mut search = Record::new(Kind::ArraySearch);
	search.edges[0] = heap.read(id).edges[HEAD];
	search.set_word(0, index);
	heap.allocate(search)
}

pub(crate) enum Search {
	Pending,
	Found(Id),
	Missing { before: Id, after: Id },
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

pub(crate) fn put(
	heap: &mut Heap<'_>,
	array: Id,
	frame: Id,
	result: Search,
	value: Record,
) -> Result<(), MemoryError> {
	match result {
		Search::Found(id) => {
			replace_item(heap, id, value);
			Ok(())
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
				&& record.data[crate::object::NON_EXTENSIBLE] <= 1
				&& previous == record.edges[TAIL]
				&& optional(record.edges[PROPERTIES], Kind::Property)
		}
		Kind::ArrayItem => {
			let value = operand(record);
			optional(record.edges[NEXT], Kind::ArrayItem)
				&& optional(record.edges[PREVIOUS], Kind::ArrayItem)
				&& Value::decode(&value).is_some()
				&& intrinsic::valid_operand(heap, value)
		}
		Kind::ArraySearch => {
			optional(record.edges[0], Kind::ArrayItem)
				&& optional(record.edges[1], Kind::ArrayItem)
				&& record.word(0) != u32::MAX
		}
		Kind::ArraySpread => {
			let cursor = record.edges[SPREAD_CURSOR];
			let valid_cursor = match record.data[SPREAD_TEXT] {
				0 => {
					optional(cursor, Kind::ArrayItem)
						&& record.data[SPREAD_OFFSET] == 0
				}
				1 => {
					syntax::valid_cursor(
						heap,
						cursor,
						record.data[SPREAD_OFFSET],
					) && (record.word(SPREAD_INDEX)
						== record.word(SPREAD_LENGTH))
						== (cursor == Id::NONE)
				}
				_ => false,
			};
			valid_cursor
				&& heap.get(record.edges[SPREAD_TARGET]).is_some_and(|target| {
					target.kind == Kind::Array
						&& record
							.word(SPREAD_LENGTH)
							.checked_sub(record.word(SPREAD_INDEX))
							.is_some_and(|remaining| {
								target.word(0).checked_add(remaining).is_some()
							})
				})
		}
		_ => unreachable!(),
	}
}
