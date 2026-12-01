use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, buffer, intrinsic, linking, object, syntax, text,
};

const SOURCE: usize = 0;
const HEAD: usize = 1;
const TAIL: usize = 2;
const CURSOR: usize = 3;
const KEY: usize = 4;
const OFFSET: usize = 1;
const STREAMING: usize = 2;
const INDEX: usize = 8;
const LENGTH: usize = 16;

const ARRAY: u8 = 0;
const TEXT: u8 = 1;
const TYPED: u8 = 2;
const FIND_LENGTH: u8 = 3;
const CONVERT_LENGTH: u8 = 4;
const FIND_INDEX: u8 = 5;
const EMPTY: u8 = 6;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	source: Record,
) -> Result<Id, MemoryError> {
	start_sequence(heap, source, false)
}

pub(crate) fn start_sequence(
	heap: &mut Heap<'_>,
	source: Record,
	streaming: bool,
) -> Result<Id, MemoryError> {
	let mut list = Record::new(Kind::ApplyArguments);
	list.data[STREAMING] = u8::from(streaming);
	let id = source.edges[1];
	let primitive = object::boxed_value(heap, source).unwrap_or(source);
	match source.data[0] {
		intrinsic::ARRAY => {
			let array = heap.read(id);
			list.data[0] = ARRAY;
			list.edges[SOURCE] = id;
			list.edges[CURSOR] = array::first_item(array);
			list.set_number(LENGTH, u64::from(array.word(0)));
		}
		intrinsic::TYPED_ARRAY => {
			list.data[0] = TYPED;
			list.edges[SOURCE] = id;
			list.set_number(
				LENGTH,
				u64::from(buffer::element_count(heap.read(id))),
			);
		}
		_ if primitive.data[0] == intrinsic::TEXT => {
			let id = primitive.edges[1];
			let text = heap.read(id);
			list.data[0] = TEXT;
			list.edges[SOURCE] = id;
			list.edges[CURSOR] = text.edges[0];
			list.set_number(LENGTH, u64::from(text.word(0)));
		}
		_ if object::stores_properties(source) => {
			list.data[0] = FIND_LENGTH;
			list.edges[SOURCE] = id;
		}
		_ => list.data[0] = EMPTY,
	}
	heap.allocate(list)
}

pub(crate) fn to_length(number: f64) -> u64 {
	number.clamp(0.0, 9_007_199_254_740_991.0) as u64
}

fn begin_lookup(
	heap: &mut Heap<'_>,
	list: &mut Record,
	index: Option<u64>,
) -> Result<(), MemoryError> {
	heap.require(3)?;
	let key = if let Some(index) = index {
		let mut number = Record::new(Kind::Operand);
		Value::Number(index as f64).encode(&mut number);
		text::primitive_text(heap, number)?.unwrap()
	} else {
		text::ascii(heap, "length")?
	};
	list.edges[KEY] = key;
	list.edges[CURSOR] =
		object::prepare_search(heap, list.edges[SOURCE], true)?;
	Ok(())
}

fn lookup_value(
	heap: &mut Heap<'_>,
	list: Record,
) -> Result<Option<Record>, MemoryError> {
	let key = text::operand(list.edges[KEY]);
	let name = linking::Name::from_text(heap, key).unwrap();
	Ok(match object::search(heap, list.edges[CURSOR], name)? {
		object::Search::Pending => None,
		object::Search::Missing => Some(Record::new(Kind::Operand)),
		object::Search::Found(id) => Some(object::operand(heap.read(id))),
	})
}

fn append(heap: &mut Heap<'_>, list: &mut Record, id: Id) {
	let tail = list.edges[TAIL];
	if let Some(mut previous) = heap.get(tail) {
		previous.edges[0] = id;
		heap.write(tail, previous);
	} else {
		list.edges[HEAD] = id;
	}
	list.edges[TAIL] = id;
}

pub(crate) enum Sequence {
	Pending,
	Element(Id),
	Done,
}

pub(crate) fn advance(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Sequence, MemoryError> {
	let mut list = heap.read(id);
	let outcome = match read(heap, &mut list)? {
		Read::Pending => Sequence::Pending,
		Read::Done => Sequence::Done,
		Read::Element(mut operand) => {
			intrinsic::detach_receiver(&mut operand);
			let operand = heap.allocate(operand)?;
			if list.data[STREAMING] == 0 {
				append(heap, &mut list, operand);
			}
			list.set_number(INDEX, list.number(INDEX) + 1);
			Sequence::Element(operand)
		}
	};
	heap.write(id, list);
	Ok(outcome)
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Id>, MemoryError> {
	Ok(match advance(heap, id)? {
		Sequence::Done => Some(heap.read(id).edges[HEAD]),
		_ => None,
	})
}

enum Read {
	Pending,
	Element(Record),
	Done,
}

fn read(heap: &mut Heap<'_>, list: &mut Record) -> Result<Read, MemoryError> {
	let index = list.number(INDEX);
	let cursor = list.edges[CURSOR];
	if list.data[0] == FIND_LENGTH {
		if cursor == Id::NONE {
			begin_lookup(heap, list, None)?;
		} else if let Some(length) = lookup_value(heap, *list)? {
			let value = object::boxed_value(heap, length).unwrap_or(length);
			list.edges[KEY] = Id::NONE;
			if value.data[0] == intrinsic::TEXT {
				list.edges[CURSOR] =
					syntax::start_numeric(heap, value.edges[1])?;
				list.data[0] = CONVERT_LENGTH;
			} else {
				list.set_number(
					LENGTH,
					Value::decode(&value)
						.map_or(0, |value| to_length(value.numeric())),
				);
				list.edges[CURSOR] = Id::NONE;
				list.data[0] = FIND_INDEX;
			}
		}
	} else if list.data[0] == CONVERT_LENGTH {
		let number = match syntax::step_numeric(heap, cursor) {
			syntax::NumericStep::Running => return Ok(Read::Pending),
			syntax::NumericStep::Invalid => 0.0,
			syntax::NumericStep::Done(number) => number,
		};
		list.set_number(LENGTH, to_length(number));
		list.edges[CURSOR] = Id::NONE;
		list.data[0] = FIND_INDEX;
	} else if index == list.number(LENGTH) {
		return Ok(Read::Done);
	} else {
		match list.data[0] {
			ARRAY => {
				let (next, value) = array::take_at(heap, cursor, index as u32);
				list.edges[CURSOR] = next;
				return Ok(Read::Element(value));
			}
			TEXT => {
				heap.require(3)?;
				let (unit, next, offset) =
					text::read_unit(heap, cursor, list.data[OFFSET]);
				let value = text::operand(text::single_unit(heap, unit)?);
				list.edges[CURSOR] = next;
				list.data[OFFSET] = offset;
				return Ok(Read::Element(value));
			}
			TYPED => {
				if cursor == Id::NONE {
					let mut key = Record::new(Kind::Operand);
					Value::Number(index as f64).encode(&mut key);
					list.edges[CURSOR] =
						buffer::start_access(heap, list.edges[SOURCE], key)?;
				} else if let Some(number) = buffer::access(heap, cursor, None)
				{
					let mut value = Record::new(Kind::Operand);
					number.encode(&mut value);
					list.edges[CURSOR] = Id::NONE;
					return Ok(Read::Element(value));
				}
			}
			FIND_INDEX => {
				if cursor == Id::NONE {
					begin_lookup(heap, list, Some(index))?;
				} else if let Some(value) = lookup_value(heap, *list)? {
					list.edges[CURSOR] = Id::NONE;
					list.edges[KEY] = Id::NONE;
					return Ok(Read::Element(value));
				}
			}
			_ => unreachable!(),
		}
	}
	Ok(Read::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, list: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let source = list.edges[SOURCE];
	let cursor = list.edges[CURSOR];
	let key = list.edges[KEY];
	list.number(INDEX) <= list.number(LENGTH)
		&& optional(list.edges[HEAD], Kind::Operand)
		&& optional(list.edges[TAIL], Kind::Operand)
		&& match list.data[STREAMING] {
			0 => (list.number(INDEX) == 0) == (list.edges[HEAD] == Id::NONE),
			1 => list.edges[HEAD] == Id::NONE,
			_ => false,
		}
		&& (list.edges[HEAD] == Id::NONE) == (list.edges[TAIL] == Id::NONE)
		&& match list.data[0] {
			ARRAY => {
				is(source, Kind::Array)
					&& list.number(LENGTH) <= u64::from(u32::MAX)
					&& optional(cursor, Kind::ArrayItem)
					&& key == Id::NONE
			}
			TEXT => {
				is(source, Kind::Text)
					&& list.number(LENGTH)
						== u64::from(heap.read(source).word(0))
					&& (list.number(INDEX) == list.number(LENGTH))
						== (cursor == Id::NONE)
					&& syntax::valid_cursor(heap, cursor, list.data[OFFSET])
					&& key == Id::NONE
			}
			TYPED => {
				is(source, Kind::TypedArray)
					&& list.number(LENGTH)
						== u64::from(buffer::element_count(heap.read(source)))
					&& optional(cursor, Kind::ByteAccess)
					&& key == Id::NONE
			}
			FIND_LENGTH | CONVERT_LENGTH | FIND_INDEX => {
				(is(source, Kind::Object)
					|| is(source, Kind::Function)
					|| is(source, Kind::BoundFunction))
					&& if list.data[0] == CONVERT_LENGTH {
						is(cursor, Kind::NumericString) && key == Id::NONE
					} else {
						optional(cursor, Kind::PropertySearch)
							&& if cursor == Id::NONE {
								key == Id::NONE
							} else {
								is(key, Kind::Text)
							}
					}
			}
			EMPTY => {
				source == Id::NONE
					&& cursor == Id::NONE
					&& key == Id::NONE
					&& list.number(LENGTH) == 0
			}
			_ => false,
		}
}
