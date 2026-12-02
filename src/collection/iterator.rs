use super::{
	Flavor, HEAD, KEY, NEXT, NEXT_POSITION, POSITION, REVISION, VALUE,
};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, array, intrinsic, iterator_object, object, symbol, text,
};

const SOURCE: usize = 0;
const CANDIDATE: usize = 1;
const CALLBACK: usize = 2;
const FOR_EACH: u8 = 3;
const FLAVOR: usize = 0;
const PROJECTION: usize = 1;
const NEXT_INDEX: usize = 8;
const OBSERVED_REVISION: usize = 16;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Projection {
	Keys,
	Values,
	Entries,
}

impl Projection {
	fn decode(tag: u8) -> Option<Self> {
		Some(match tag {
			0 => Self::Keys,
			1 => Self::Values,
			2 => Self::Entries,
			_ => return None,
		})
	}
}

fn prototype(heap: &mut Heap<'_>, flavor: Flavor) -> Result<Id, MemoryError> {
	let constructor = super::constructor(heap, flavor)?;
	let mut record = heap.read(constructor);
	let existing = record.edges[object::INTERNAL];
	if existing != Id::NONE {
		return Ok(existing);
	}
	let base = iterator_object::base_prototype(heap)?;
	let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	heap.require(6)?;
	let prototype = object::with_prototype(heap, base)?;
	let mut next =
		intrinsic::callable_value(intrinsic::Builtin::CollectionNext);
	next.data[3] = flavor as u8;
	object::add_intrinsic_property(
		heap,
		prototype,
		"next",
		next,
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	let name = match flavor {
		Flavor::Map => "Map Iterator",
		Flavor::Set => "Set Iterator",
		_ => unreachable!(),
	};
	let label = text::operand(text::ascii(heap, name)?);
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(tag),
		label,
		object::CONFIGURABLE,
	)?;
	record.edges[object::INTERNAL] = prototype;
	heap.write(constructor, record);
	Ok(prototype)
}

pub(crate) fn create(
	heap: &mut Heap<'_>,
	receiver: Id,
	collection: Id,
	flavor: Flavor,
	projection: Projection,
) -> Result<Record, MemoryError> {
	let prototype = prototype(heap, flavor)?;
	heap.require(2)?;
	let cursor =
		new_cursor(heap, receiver, collection, flavor, projection as u8);
	let cursor = heap.allocate(cursor)?;
	let result = object::with_prototype(heap, prototype)?;
	let mut iterator = heap.read(result);
	iterator.edges[object::INTERNAL] = cursor;
	heap.write(result, iterator);
	Ok(object::ordinary(result))
}

fn new_cursor(
	heap: &Heap<'_>,
	receiver: Id,
	collection: Id,
	flavor: Flavor,
	projection: u8,
) -> Record {
	let backing = heap.read(collection);
	let mut cursor = Record::new(Kind::CollectionCursor);
	cursor.edges[SOURCE] = receiver;
	cursor.edges[CANDIDATE] = backing.edges[HEAD];
	cursor.data[FLAVOR] = flavor as u8;
	cursor.data[PROJECTION] = projection;
	cursor.set_number(OBSERVED_REVISION, backing.number(REVISION));
	cursor
}

pub(super) fn start_values(
	heap: &mut Heap<'_>,
	receiver: Id,
	backing: Id,
) -> Result<Id, MemoryError> {
	let state = new_cursor(
		heap,
		receiver,
		backing,
		Flavor::Set,
		Projection::Values as u8,
	);
	heap.allocate(state)
}

pub(super) fn set_values_cursor(state: Record, receiver: Id) -> bool {
	state.kind == Kind::CollectionCursor
		&& state.data[FLAVOR] == Flavor::Set as u8
		&& state.data[PROJECTION] == Projection::Values as u8
		&& state.edges[SOURCE] == receiver
}

pub(crate) fn start_for_each(
	heap: &mut Heap<'_>,
	receiver: Id,
	collection: Id,
	flavor: Flavor,
	callback: Id,
) -> Result<Id, MemoryError> {
	let mut state = new_cursor(heap, receiver, collection, flavor, FOR_EACH);
	state.edges[CALLBACK] = callback;
	heap.allocate(state)
}

pub(crate) fn cursor(
	heap: &Heap<'_>,
	receiver: Record,
	flavor: Flavor,
) -> Option<Id> {
	if receiver.data[0] != intrinsic::ORDINARY_OBJECT {
		return None;
	}
	let iterator = heap
		.get(receiver.edges[1])
		.filter(|entry| entry.kind == Kind::Object)?;
	let cursor = iterator.edges[object::INTERNAL];
	heap.get(cursor)
		.is_some_and(|entry| {
			entry.kind == Kind::CollectionCursor
				&& entry.data[FLAVOR] == flavor as u8
				&& Projection::decode(entry.data[PROJECTION]).is_some()
		})
		.then_some(cursor)
}

enum Scan {
	Pending,
	Entry(Record),
	Done,
}

fn scan(
	heap: &mut Heap<'_>,
	id: Id,
	state: &mut Record,
	flavor: Flavor,
) -> Scan {
	let Some(source) = heap.get(state.edges[SOURCE]) else {
		return Scan::Done;
	};
	let collection = heap.read(super::backing(heap, source, flavor).unwrap());
	let revision = collection.number(REVISION);
	if revision != state.number(OBSERVED_REVISION) {
		state.edges[CANDIDATE] = collection.edges[HEAD];
		state.set_number(OBSERVED_REVISION, revision);
	}
	let Some(entry) = heap.get(state.edges[CANDIDATE]) else {
		return Scan::Done;
	};
	if entry.number(POSITION) < state.number(NEXT_INDEX) {
		state.edges[CANDIDATE] = entry.edges[NEXT];
		heap.write(id, *state);
		Scan::Pending
	} else {
		Scan::Entry(entry)
	}
}

pub(crate) fn next(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut state = heap.read(id);
	let flavor = Flavor::decode(state.data[FLAVOR]).unwrap();
	Ok(match scan(heap, id, &mut state, flavor) {
		Scan::Pending => None,
		Scan::Done => {
			let result = iterator_object::result(
				heap,
				Record::new(Kind::Operand),
				true,
			)?;
			state.edges[SOURCE] = Id::NONE;
			state.edges[CANDIDATE] = Id::NONE;
			heap.write(id, state);
			Some(result)
		}
		Scan::Entry(entry) => {
			let projection =
				Projection::decode(state.data[PROJECTION]).unwrap();
			let (key, value) = stored_operands(heap, entry, flavor);
			let element = match projection {
				Projection::Keys => key,
				Projection::Values => value,
				Projection::Entries => {
					heap.require(8)?;
					let pair = array::allocate(heap, 0)?;
					array::append(heap, pair, Some(key))?;
					array::append(heap, pair, Some(value))?;
					object::from_id(heap, pair).unwrap()
				}
			};
			let result = iterator_object::result(heap, element, false)?;
			advance_cursor(&mut state, entry);
			heap.write(id, state);
			Some(result)
		}
	})
}

fn stored_operands(
	heap: &Heap<'_>,
	entry: Record,
	flavor: Flavor,
) -> (Record, Record) {
	let key = super::operand(heap, entry.edges[KEY]);
	let value = if flavor == Flavor::Map {
		super::operand(heap, entry.edges[VALUE])
	} else {
		key
	};
	(key, value)
}

fn advance_cursor(state: &mut Record, entry: Record) {
	state.edges[CANDIDATE] = entry.edges[NEXT];
	state.set_number(NEXT_INDEX, entry.number(POSITION) + 1);
}

pub(crate) enum ForEach {
	Pending,
	Done,
	Call { entry: Record, continuation: Record },
}

pub(crate) fn for_each(heap: &mut Heap<'_>, id: Id) -> ForEach {
	let mut state = heap.read(id);
	let flavor = Flavor::decode(state.data[FLAVOR]).unwrap();
	match scan(heap, id, &mut state, flavor) {
		Scan::Pending => ForEach::Pending,
		Scan::Done => ForEach::Done,
		Scan::Entry(entry) => {
			advance_cursor(&mut state, entry);
			ForEach::Call {
				entry,
				continuation: state,
			}
		}
	}
}

pub(crate) struct Callback {
	pub(crate) receiver: Record,
	pub(crate) function: Record,
	pub(crate) arguments: [Record; 3],
}

pub(crate) fn callback(
	heap: &Heap<'_>,
	state: Record,
	entry: Record,
) -> Callback {
	let function = heap.read(state.edges[CALLBACK]);
	let receiver = super::operand(heap, function.edges[0]);
	let source = heap.read(state.edges[SOURCE]);
	let flavor = Flavor::decode(state.data[FLAVOR]).unwrap();
	let (key, value) = stored_operands(heap, entry, flavor);
	Callback {
		receiver,
		function,
		arguments: [value, key, source],
	}
}

pub(crate) fn is_callback_cursor(state: Record) -> bool {
	state.kind == Kind::CollectionCursor && state.data[PROJECTION] == FOR_EACH
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(flavor) =
		Flavor::decode(state.data[FLAVOR]).filter(|flavor| !flavor.weak())
	else {
		return false;
	};
	let source = state.edges[SOURCE];
	let entry = state.edges[CANDIDATE];
	let valid_projection = if is_callback_cursor(state) {
		source != Id::NONE
			&& heap.get(state.edges[CALLBACK]).is_some_and(|value| {
				value.kind == Kind::Operand && intrinsic::callable(value)
			})
	} else {
		Projection::decode(state.data[PROJECTION]).is_some()
			&& state.edges[CALLBACK] == Id::NONE
	};
	valid_projection
		&& state.edges[3..].iter().all(|&edge| edge == Id::NONE)
		&& if source == Id::NONE {
			entry == Id::NONE
		} else {
			heap.get(source)
				.filter(|value| value.kind == Kind::Operand)
				.and_then(|value| super::backing(heap, value, flavor))
				.is_some_and(|collection| {
					state.number(NEXT_INDEX)
						<= heap.read(collection).number(NEXT_POSITION)
				})
				&& (entry == Id::NONE
					|| heap.get(entry).is_some_and(|entry| {
						entry.kind == Kind::CollectionEntry
					}))
		}
}
