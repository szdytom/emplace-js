use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, buffer, intrinsic, object, syntax, text,
};

const SOURCE: usize = 0;
const HEAD: usize = 1;
const TAIL: usize = 2;
const CURSOR: usize = 3;
const RESULT: usize = 4;
const OFFSET: usize = 1;
const STREAMING: usize = 2;
const INDEX: usize = 8;
const LENGTH: usize = 16;
const REVISION: usize = 24;

const ARRAY: u8 = 0;
const TEXT: u8 = 1;
const TYPED: u8 = 2;
const FIND_LENGTH: u8 = 3;
const FIND_INDEX: u8 = 4;
const EMPTY: u8 = 5;

#[derive(Clone, Copy)]
pub(crate) enum Mode {
	Arguments,
	Join,
	TypedJoin,
	Json,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	source: Record,
) -> Result<Id, MemoryError> {
	start_sequence(heap, source, Mode::Arguments)
}

pub(crate) fn start_sequence(
	heap: &mut Heap<'_>,
	source: Record,
	mode: Mode,
) -> Result<Id, MemoryError> {
	let mut list = Record::new(Kind::ApplyArguments);
	list.data[STREAMING] = u8::from(!matches!(mode, Mode::Arguments));
	let id = source.edges[1];
	let primitive = object::boxed_value(heap, source).unwrap_or(source);
	match source.data[0] {
		intrinsic::ARRAY => {
			let array = heap.read(id);
			list.data[0] = ARRAY;
			list.edges[SOURCE] = id;
			list.edges[CURSOR] = array::first_item(array);
			list.set_number(LENGTH, u64::from(array.word(0)));
			list.set_number(REVISION, array::revision(array));
		}
		intrinsic::TYPED_ARRAY if matches!(mode, Mode::TypedJoin) => {
			list.data[0] = TYPED;
			list.edges[SOURCE] = id;
			list.set_number(
				LENGTH,
				u64::from(buffer::element_count(heap, heap.read(id))),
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
		_ if source.data[0] == intrinsic::PROXY
			&& !matches!(mode, Mode::Arguments) =>
		{
			list.data[0] = FIND_LENGTH;
			list.edges[SOURCE] = id;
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
	Request(Request),
	Done,
}

pub(crate) enum Request {
	Length(Record),
	SetLength {
		receiver: Record,
		length: u64,
	},
	Named {
		receiver: Record,
		name: &'static str,
	},
	SetNamed {
		receiver: Record,
		name: &'static str,
		value: Record,
	},
	Key {
		receiver: Record,
		key: Record,
	},
	Symbol {
		receiver: Record,
		index: usize,
	},
	Element {
		receiver: Record,
		index: u64,
	},
	SetElement {
		receiver: Record,
		index: u64,
		value: Record,
	},
	DeleteElement {
		receiver: Record,
		index: u64,
	},
	Present {
		receiver: Record,
		index: u64,
	},
	PresentNamed {
		receiver: Record,
		name: &'static str,
	},
	Number(Record),
	BigInt(Record),
}

pub(crate) fn advance(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Sequence, MemoryError> {
	let mut list = heap.read(id);
	let outcome = match read(heap, &mut list)? {
		Read::Pending => Sequence::Pending,
		Read::Done => Sequence::Done,
		Read::Request(request) => {
			heap.require(4)?;
			Sequence::Request(request)
		}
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

pub(crate) fn arguments(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[HEAD]
}

pub(crate) fn length_ready(heap: &Heap<'_>, id: Id) -> bool {
	heap.read(id).data[0] != FIND_LENGTH
}

pub(crate) fn source_array(heap: &Heap<'_>, id: Id) -> Id {
	let input = heap.read(id);
	if input.data[0] == ARRAY {
		input.edges[SOURCE]
	} else {
		Id::NONE
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) {
	let mut value = heap.read(slot);
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	let mut list = heap.read(id);
	list.edges[RESULT] = slot;
	heap.write(id, list);
}

enum Read {
	Pending,
	Element(Record),
	Request(Request),
	Done,
}

fn read_array(
	heap: &mut Heap<'_>,
	list: &mut Record,
	index: u32,
) -> Result<Read, MemoryError> {
	let owner = list.edges[SOURCE];
	let source = heap.read(owner);
	let revision = array::revision(source);
	let cursor = list.edges[CURSOR];
	let (next, item) = if heap
		.get(cursor)
		.is_some_and(|cursor| cursor.kind == Kind::ArraySearch)
	{
		match array::search(heap, cursor) {
			array::Search::Pending => return Ok(Read::Pending),
			array::Search::Found(item) => {
				let item = heap.read(item);
				(array::indexed_item(item).0, Some(item))
			}
			array::Search::Missing { after, .. } => (after, None),
		}
	} else if revision == list.number(REVISION) {
		let item = array::item_at(heap, cursor, index);
		(
			item.map_or(cursor, |item| array::indexed_item(item).0),
			item,
		)
	} else {
		list.edges[CURSOR] = array::start_search(heap, owner, index)?;
		return Ok(Read::Pending);
	};
	list.edges[CURSOR] = next;
	list.set_number(REVISION, revision);
	if item.is_some_and(|item| object::accessor(item).is_some())
		|| item.is_none()
			&& object::array_index_prototype(heap, source) != Id::NONE
	{
		Ok(Read::Request(Request::Element {
			receiver: object::from_id(heap, owner).unwrap(),
			index: u64::from(index),
		}))
	} else {
		Ok(Read::Element(item.map_or_else(
			|| Record::new(Kind::Operand),
			array::operand,
		)))
	}
}

fn read(heap: &mut Heap<'_>, list: &mut Record) -> Result<Read, MemoryError> {
	let index = list.number(INDEX);
	let cursor = list.edges[CURSOR];
	let result = list.edges[RESULT];
	if list.data[0] == FIND_LENGTH {
		let Some(value) = heap.get(result) else {
			let receiver = object::from_id(heap, list.edges[SOURCE]).unwrap();
			return Ok(Read::Request(Request::Length(receiver)));
		};
		list.edges[RESULT] = Id::NONE;
		if value.data[0] != intrinsic::PRIMITIVE {
			return Ok(Read::Request(Request::Number(value)));
		}
		list.set_number(
			LENGTH,
			to_length(Value::decode(&value).unwrap().numeric()),
		);
		list.data[0] = FIND_INDEX;
	} else if index == list.number(LENGTH) {
		return Ok(Read::Done);
	} else {
		if let Some(value) = heap.get(result) {
			list.edges[RESULT] = Id::NONE;
			return Ok(Read::Element(value));
		}
		match list.data[0] {
			ARRAY => {
				return read_array(heap, list, index as u32);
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
					let access =
						buffer::start_access(heap, list.edges[SOURCE], key)?;
					if access == Id::NONE {
						return Ok(Read::Element(Record::new(Kind::Operand)));
					}
					list.edges[CURSOR] = access;
				} else if let Some(value) =
					buffer::access_element(heap, cursor, None)?
				{
					list.edges[CURSOR] = Id::NONE;
					return Ok(Read::Element(value));
				}
			}
			FIND_INDEX => {
				let receiver =
					object::from_id(heap, list.edges[SOURCE]).unwrap();
				return Ok(Read::Request(Request::Element { receiver, index }));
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
	let result = list.edges[RESULT];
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
					&& (optional(cursor, Kind::ArrayItem)
						|| is(cursor, Kind::ArraySearch))
					&& optional(result, Kind::Operand)
			}
			TEXT => {
				is(source, Kind::Text)
					&& list.number(LENGTH)
						== u64::from(heap.read(source).word(0))
					&& (list.number(INDEX) == list.number(LENGTH))
						== (cursor == Id::NONE)
					&& syntax::valid_cursor(heap, cursor, list.data[OFFSET])
					&& result == Id::NONE
			}
			TYPED => {
				is(source, Kind::TypedArray)
					&& list.number(LENGTH)
						<= u64::from(buffer::max_element_count(
							heap,
							heap.read(source),
						))
					&& optional(cursor, Kind::ByteAccess)
					&& result == Id::NONE
			}
			FIND_LENGTH | FIND_INDEX => {
				(is(source, Kind::Object)
					|| is(source, Kind::Function)
					|| is(source, Kind::Promise)
					|| is(source, Kind::ArrayBuffer)
					|| is(source, Kind::TypedArray)
					|| is(source, Kind::BuiltinObject)
					|| is(source, Kind::BoundFunction)
					|| is(source, Kind::Proxy))
					&& cursor == Id::NONE
					&& optional(result, Kind::Operand)
			}
			EMPTY => {
				source == Id::NONE
					&& cursor == Id::NONE
					&& result == Id::NONE
					&& list.number(LENGTH) == 0
			}
			_ => false,
		}
}
