pub(crate) mod group_by;
pub(crate) mod iterator;
pub(crate) mod set_operation;
pub(crate) mod weak_keys;

use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, equality, object, symbol, text};

const HEAD: usize = 0;
const TAIL: usize = 1;
const FLAVOR: usize = 0;
const SIZE: usize = 4;
const REVISION: usize = 8;
const NEXT_POSITION: usize = 16;

const NEXT: usize = 0;
const PREVIOUS: usize = 1;
const KEY: usize = 2;
const VALUE: usize = 3;
const POSITION: usize = 0;

const RECEIVER: usize = 0;
const COLLECTION: usize = 1;
const CANDIDATE: usize = 2;
const ARGUMENTS: usize = 3;
const COMPARISON: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Flavor {
	Map,
	Set,
	WeakMap = 3,
	WeakSet = 4,
}

impl Flavor {
	pub(crate) fn from_builtin(builtin: Builtin) -> Option<Self> {
		Some(match builtin {
			Builtin::Map => Self::Map,
			Builtin::Set => Self::Set,
			Builtin::WeakMap => Self::WeakMap,
			Builtin::WeakSet => Self::WeakSet,
			_ => return None,
		})
	}

	pub(crate) fn decode(value: u8) -> Option<Self> {
		Some(match value {
			0 => Self::Map,
			1 => Self::Set,
			3 => Self::WeakMap,
			4 => Self::WeakSet,
			_ => return None,
		})
	}

	pub(crate) fn builtin(self) -> Builtin {
		match self {
			Self::Map => Builtin::Map,
			Self::Set => Builtin::Set,
			Self::WeakMap => Builtin::WeakMap,
			Self::WeakSet => Builtin::WeakSet,
		}
	}

	fn name(self) -> &'static str {
		match self {
			Self::Map => "Map",
			Self::Set => "Set",
			Self::WeakMap => "WeakMap",
			Self::WeakSet => "WeakSet",
		}
	}

	pub(crate) fn map(self) -> bool {
		matches!(self, Self::Map | Self::WeakMap)
	}

	pub(crate) fn weak(self) -> bool {
		matches!(self, Self::WeakMap | Self::WeakSet)
	}
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Method {
	MapGet,
	MapSet,
	MapHas,
	MapDelete,
	MapClear,
	MapSize,
	SetAdd,
	SetHas,
	SetDelete,
	SetClear,
	SetSize,
	MapEntries,
	MapKeys,
	MapValues,
	SetEntries,
	SetValues,
	MapForEach,
	SetForEach,
	WeakMapGet,
	WeakMapSet,
	WeakMapHas,
	WeakMapDelete,
	WeakSetAdd,
	WeakSetHas,
	WeakSetDelete,
}

impl Method {
	const ALL: [Self; 25] = [
		Self::MapGet,
		Self::MapSet,
		Self::MapHas,
		Self::MapDelete,
		Self::MapClear,
		Self::MapSize,
		Self::SetAdd,
		Self::SetHas,
		Self::SetDelete,
		Self::SetClear,
		Self::SetSize,
		Self::MapEntries,
		Self::MapKeys,
		Self::MapValues,
		Self::SetEntries,
		Self::SetValues,
		Self::MapForEach,
		Self::SetForEach,
		Self::WeakMapGet,
		Self::WeakMapSet,
		Self::WeakMapHas,
		Self::WeakMapDelete,
		Self::WeakSetAdd,
		Self::WeakSetHas,
		Self::WeakSetDelete,
	];

	pub(crate) fn decode(tag: u8) -> Option<Self> {
		Self::ALL.get(tag as usize).copied()
	}

	pub(crate) fn flavor(self) -> Flavor {
		match self {
			Self::MapGet
			| Self::MapSet
			| Self::MapHas
			| Self::MapDelete
			| Self::MapClear
			| Self::MapSize
			| Self::MapEntries
			| Self::MapKeys
			| Self::MapValues
			| Self::MapForEach => Flavor::Map,
			Self::WeakMapGet
			| Self::WeakMapSet
			| Self::WeakMapHas
			| Self::WeakMapDelete => Flavor::WeakMap,
			Self::WeakSetAdd | Self::WeakSetHas | Self::WeakSetDelete => {
				Flavor::WeakSet
			}
			_ => Flavor::Set,
		}
	}

	pub(crate) fn signature(self) -> (&'static str, f64) {
		match self {
			Self::MapGet | Self::WeakMapGet => ("get", 1.0),
			Self::MapSet | Self::WeakMapSet => ("set", 2.0),
			Self::SetAdd | Self::WeakSetAdd => ("add", 1.0),
			Self::MapHas
			| Self::SetHas
			| Self::WeakMapHas
			| Self::WeakSetHas => ("has", 1.0),
			Self::MapDelete
			| Self::SetDelete
			| Self::WeakMapDelete
			| Self::WeakSetDelete => ("delete", 1.0),
			Self::MapClear | Self::SetClear => ("clear", 0.0),
			Self::MapSize | Self::SetSize => ("get size", 0.0),
			Self::MapEntries | Self::SetEntries => ("entries", 0.0),
			Self::MapKeys => ("keys", 0.0),
			Self::MapValues | Self::SetValues => ("values", 0.0),
			Self::MapForEach | Self::SetForEach => ("forEach", 1.0),
		}
	}

	pub(crate) fn for_each(self) -> bool {
		matches!(self, Self::MapForEach | Self::SetForEach)
	}

	pub(crate) fn projection(self) -> Option<iterator::Projection> {
		Some(match self {
			Self::MapEntries | Self::SetEntries => {
				iterator::Projection::Entries
			}
			Self::MapKeys => iterator::Projection::Keys,
			Self::MapValues | Self::SetValues => iterator::Projection::Values,
			_ => return None,
		})
	}

	fn operand(self) -> Record {
		let mut value = intrinsic::callable_value(Builtin::CollectionMethod);
		value.data[3] = self as u8;
		value
	}

	pub(crate) fn size(self) -> bool {
		matches!(self, Self::MapSize | Self::SetSize)
	}
}

pub(crate) fn constructor(
	heap: &mut Heap<'_>,
	flavor: Flavor,
) -> Result<Id, MemoryError> {
	let builtin = flavor.builtin();
	let old = object::find_builtin(heap, builtin, 0);
	if old != Id::NONE {
		return Ok(old);
	}
	let function_prototype = object::function_prototype_intrinsic(heap)?;
	let parent = object::object_prototype(heap)?;
	let tag = symbol::well_known_slots(heap, symbol::TO_STRING_TAG);
	let methods = Method::ALL
		.into_iter()
		.filter(|method| method.flavor() == flavor);
	let iterable = !flavor.weak();
	let slots =
		object::builtin_slots(heap) + 20 + 2 * methods.clone().count() as u32;
	let iterable_slots = if iterable {
		symbol::well_known_slots(heap, symbol::SPECIES)
			+ symbol::well_known_slots(heap, symbol::ITERATOR)
			+ 2
			+ 2 * set_operation::METHODS.len() as u32
				* u32::from(flavor == Flavor::Set)
	} else {
		0
	};
	heap.require(slots + tag + iterable_slots)?;
	let prototype = object::with_prototype(heap, parent)?;
	let constructor = object::allocate_builtin(
		heap,
		builtin,
		0,
		function_prototype,
		prototype,
	)?;
	object::define_constructor_properties(
		heap,
		constructor,
		prototype,
		flavor.name(),
		0.0,
	)?;
	if iterable {
		object::add_species_getter(heap, constructor)?;
	}
	for method in methods {
		let value = method.operand();
		if method.size() {
			object::add_intrinsic_getter(heap, prototype, "size", value)?;
		} else {
			object::add_intrinsic_property(
				heap,
				prototype,
				method.signature().0,
				value,
				object::WRITABLE | object::CONFIGURABLE,
			)?;
		}
	}
	if iterable {
		add_iteration_properties(heap, flavor, prototype, constructor)?;
	}
	let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	let name = text::operand(text::ascii(heap, flavor.name())?);
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(tag),
		name,
		object::CONFIGURABLE,
	)?;
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

fn add_iteration_properties(
	heap: &mut Heap<'_>,
	flavor: Flavor,
	prototype: Id,
	constructor: Id,
) -> Result<(), MemoryError> {
	let iterating = if flavor.map() {
		Method::MapEntries
	} else {
		Method::SetValues
	}
	.operand();
	let iterator = symbol::well_known(heap, symbol::ITERATOR)?;
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(iterator),
		iterating,
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	if flavor == Flavor::Set {
		object::add_intrinsic_property(
			heap,
			prototype,
			"keys",
			iterating,
			object::WRITABLE | object::CONFIGURABLE,
		)?;
		for &(name, method) in set_operation::METHODS {
			let mut value = intrinsic::callable_value(Builtin::SetOperation);
			value.data[3] = method as u8;
			object::add_intrinsic_property(
				heap,
				prototype,
				name,
				value,
				object::WRITABLE | object::CONFIGURABLE,
			)?;
		}
	} else {
		object::add_intrinsic_property(
			heap,
			constructor,
			"groupBy",
			intrinsic::callable_value(Builtin::MapGroupBy),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	Ok(())
}

pub(crate) fn create(
	heap: &mut Heap<'_>,
	flavor: Flavor,
	prototype: Option<Id>,
	reserve: u32,
) -> Result<Record, MemoryError> {
	let prototype = match prototype {
		Some(prototype) => prototype,
		None => {
			let constructor = constructor(heap, flavor)?;
			object::builtin_instance_prototype(heap, constructor)
		}
	};
	heap.require(2 + reserve)?;
	let mut state = Record::new(Kind::Collection);
	state.data[FLAVOR] = flavor as u8;
	let state = heap.allocate(state)?;
	let result = object::with_prototype(heap, prototype)?;
	let mut instance = heap.read(result);
	instance.edges[object::INTERNAL] = state;
	heap.write(result, instance);
	Ok(object::ordinary(result))
}

pub(crate) fn backing(
	heap: &Heap<'_>,
	input: Record,
	flavor: Flavor,
) -> Option<Id> {
	if input.data[0] != intrinsic::ORDINARY_OBJECT {
		return None;
	}
	let owner = heap
		.get(input.edges[1])
		.filter(|entry| entry.kind == Kind::Object)?;
	let state = owner.edges[object::INTERNAL];
	heap.get(state)
		.is_some_and(|record| {
			record.kind == Kind::Collection
				&& record.data[FLAVOR] == flavor as u8
		})
		.then_some(state)
}

pub(crate) fn size(heap: &Heap<'_>, collection: Id) -> u32 {
	heap.read(collection).word(SIZE)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Method,
	receiver: Id,
	collection: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::CollectionOperation);
	state.data[0] = method as u8;
	state.edges[RECEIVER] = receiver;
	state.edges[COLLECTION] = collection;
	if !matches!(method, Method::MapClear | Method::SetClear) {
		state.edges[ARGUMENTS] = arguments;
		state.edges[CANDIDATE] = heap.read(collection).edges[HEAD];
	}
	heap.allocate(state)
}

fn operand(heap: &Heap<'_>, id: Id) -> Record {
	heap.get(id).unwrap_or_else(|| Record::new(Kind::Operand))
}

fn scalar(value: Value) -> Record {
	let mut record = Record::new(Kind::Operand);
	value.encode(&mut record);
	record
}

fn slot(heap: &mut Heap<'_>, mut value: Record) -> Result<Id, MemoryError> {
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.allocate(value)
}

fn value_for_set(heap: &Heap<'_>, arguments: Id) -> Record {
	operand(heap, operand(heap, arguments).edges[0])
}

enum Search {
	Pending,
	Found(Record),
	Missing,
}

fn search(
	heap: &mut Heap<'_>,
	operation: &mut Record,
	wanted: Record,
) -> Result<Search, MemoryError> {
	let Some(entry) = heap.get(operation.edges[CANDIDATE]) else {
		return Ok(Search::Missing);
	};
	let found = if let Some(stored) = heap.get(entry.edges[KEY]) {
		let Some(equal) = equality::compare(
			heap,
			&mut operation.edges[COMPARISON],
			wanted,
			stored,
			equality::Mode::SameValueZero,
		)?
		else {
			return Ok(Search::Pending);
		};
		equal
	} else {
		false
	};
	if found {
		return Ok(Search::Found(entry));
	}
	operation.edges[CANDIDATE] = entry.edges[NEXT];
	operation.edges[COMPARISON] = Id::NONE;
	Ok(Search::Pending)
}

pub(crate) enum MethodStep {
	Pending,
	Done(Record),
	Type,
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<MethodStep, MemoryError> {
	let operation = heap.read(id);
	let method = Method::decode(operation.data[0]).unwrap();
	if method.flavor().weak() {
		return weak_keys::step(heap, id, operation, method);
	}
	Ok(step_strong(heap, id, operation, method)?
		.map_or(MethodStep::Pending, MethodStep::Done))
}

fn step_strong(
	heap: &mut Heap<'_>,
	id: Id,
	mut operation: Record,
	method: Method,
) -> Result<Option<Record>, MemoryError> {
	let collection = operation.edges[COLLECTION];
	if matches!(method, Method::MapClear | Method::SetClear) {
		let head = heap.read(collection).edges[HEAD];
		if head == Id::NONE {
			return Ok(Some(scalar(Value::Undefined)));
		}
		remove(heap, collection, head);
		return Ok(None);
	}
	let wanted = operand(heap, operation.edges[ARGUMENTS]);
	match search(heap, &mut operation, wanted)? {
		Search::Pending => {
			heap.write(id, operation);
			Ok(None)
		}
		Search::Found(entry) => {
			matched(heap, operation, entry, method).map(Some)
		}
		Search::Missing => match method {
			Method::MapGet => Ok(Some(scalar(Value::Undefined))),
			Method::MapSet | Method::SetAdd => {
				let value = if matches!(method, Method::MapSet) {
					Some(value_for_set(heap, operation.edges[ARGUMENTS]))
				} else {
					None
				};
				append(heap, collection, wanted, value)?;
				Ok(Some(heap.read(operation.edges[RECEIVER])))
			}
			_ => Ok(Some(scalar(Value::Boolean(false)))),
		},
	}
}

fn matched(
	heap: &mut Heap<'_>,
	operation: Record,
	mut entry: Record,
	method: Method,
) -> Result<Record, MemoryError> {
	let current = operation.edges[CANDIDATE];
	Ok(match method {
		Method::MapGet => operand(heap, entry.edges[VALUE]),
		Method::MapSet => {
			let value = value_for_set(heap, operation.edges[ARGUMENTS]);
			entry.edges[VALUE] = slot(heap, value)?;
			heap.write(current, entry);
			heap.read(operation.edges[RECEIVER])
		}
		Method::SetAdd => heap.read(operation.edges[RECEIVER]),
		Method::MapDelete | Method::SetDelete => {
			remove(heap, operation.edges[COLLECTION], current);
			scalar(Value::Boolean(true))
		}
		Method::MapHas | Method::SetHas => scalar(Value::Boolean(true)),
		_ => unreachable!(),
	})
}

fn changed(collection: &mut Record, size: u32) {
	let revision = collection.number(REVISION).wrapping_add(1);
	collection.set_word(SIZE, size);
	collection.set_number(REVISION, revision);
}

fn append(
	heap: &mut Heap<'_>,
	id: Id,
	mut key: Record,
	value: Option<Record>,
) -> Result<(), MemoryError> {
	let mut collection = heap.read(id);
	let mut entry = Record::new(Kind::CollectionEntry);
	let previous = collection.edges[TAIL];
	let position = collection.number(NEXT_POSITION);
	heap.require(2 + u32::from(value.is_some()))?;
	if key.data[0] == intrinsic::PRIMITIVE
		&& matches!(Value::decode(&key), Some(Value::Number(number)) if number == 0.0)
	{
		Value::Number(0.0).encode(&mut key);
	}
	entry.edges[KEY] = slot(heap, key)?;
	if let Some(value) = value {
		entry.edges[VALUE] = slot(heap, value)?;
	}
	entry.edges[PREVIOUS] = previous;
	entry.set_number(POSITION, position);
	let entry = heap.allocate(entry)?;
	if let Some(mut tail) = heap.get(previous) {
		tail.edges[NEXT] = entry;
		heap.write(previous, tail);
	} else {
		collection.edges[HEAD] = entry;
	}
	collection.edges[TAIL] = entry;
	collection.set_number(NEXT_POSITION, position.wrapping_add(1));
	let size = collection.word(SIZE) + 1;
	changed(&mut collection, size);
	heap.write(id, collection);
	Ok(())
}

fn remove(heap: &mut Heap<'_>, id: Id, entry: Id) {
	let mut collection = heap.read(id);
	let mut record = heap.read(entry);
	let next = record.edges[NEXT];
	let previous = record.edges[PREVIOUS];
	if let Some(mut after) = heap.get(next) {
		after.edges[PREVIOUS] = previous;
		heap.write(next, after);
	} else {
		collection.edges[TAIL] = previous;
	}
	if let Some(mut before) = heap.get(previous) {
		before.edges[NEXT] = next;
		heap.write(previous, before);
	} else {
		collection.edges[HEAD] = next;
	}
	record.edges.fill(Id::NONE);
	heap.write(entry, record);
	let size = collection.word(SIZE) - 1;
	changed(&mut collection, size);
	heap.write(id, collection);
}

pub(crate) fn valid(heap: &Heap<'_>, id: Id, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Collection => {
			let Some(flavor) = Flavor::decode(record.data[FLAVOR]) else {
				return false;
			};
			if flavor.weak() {
				return weak_keys::valid_collection(heap, id, record);
			}
			let count = record.word(SIZE);
			if count > heap.end()
				|| record.edges[2..].iter().any(|&edge| edge != Id::NONE)
			{
				return false;
			}
			let mut previous = Id::NONE;
			let mut next = record.edges[HEAD];
			let mut minimum = 0;
			for _ in 0..count {
				let Some(entry) = heap
					.get(next)
					.filter(|entry| entry.kind == Kind::CollectionEntry)
				else {
					return false;
				};
				let position = entry.number(POSITION);
				if entry.edges[PREVIOUS] != previous
					|| !is(entry.edges[KEY], Kind::Operand)
					|| (entry.edges[VALUE] != Id::NONE)
						!= (flavor == Flavor::Map)
					|| position < minimum
					|| position >= record.number(NEXT_POSITION)
				{
					return false;
				}
				previous = next;
				next = entry.edges[NEXT];
				minimum = position + 1;
			}
			next == Id::NONE && previous == record.edges[TAIL]
		}
		Kind::CollectionEntry => {
			record.edges[4] == Id::NONE
				&& if record.edges[KEY] == Id::NONE {
					record.edges.iter().all(|&edge| edge == Id::NONE)
				} else {
					is(record.edges[KEY], Kind::Operand)
						&& optional(record.edges[VALUE], Kind::Operand)
						&& optional(record.edges[NEXT], Kind::CollectionEntry)
						&& optional(
							record.edges[PREVIOUS],
							Kind::CollectionEntry,
						)
				}
		}
		Kind::CollectionOperation => {
			let Some(method) =
				Method::decode(record.data[0]).filter(|method| {
					!method.size()
						&& method.projection().is_none()
						&& !method.for_each()
				})
			else {
				return false;
			};
			heap.get(record.edges[RECEIVER]).is_some_and(|receiver| {
				receiver.kind == Kind::Operand
					&& backing(heap, receiver, method.flavor())
						== Some(record.edges[COLLECTION])
			}) && optional(record.edges[ARGUMENTS], Kind::Operand)
				&& if method.flavor().weak() {
					weak_keys::valid_operation(heap, record, method)
				} else {
					optional(record.edges[CANDIDATE], Kind::CollectionEntry)
						&& (record.edges[COMPARISON] == Id::NONE
							|| record.edges[CANDIDATE] != Id::NONE
								&& equality::valid_cursor(
									heap,
									record.edges[COMPARISON],
								))
				}
		}
		_ => unreachable!(),
	}
}
