use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{
	MemoryError, iterator_object, iterator_protocol, linking, object, syntax,
};

#[derive(Clone, Copy)]
pub(crate) enum Property {
	Constructor,
	Tag,
}

pub(crate) fn install_base_properties(
	heap: &mut Heap<'_>,
	base: Id,
	tag: Id,
) -> Result<(), MemoryError> {
	let name = linking::Name {
		cursor: syntax::store_source(heap, "constructor", 0)?,
		offset: 0,
		length: 11,
	};
	for (key, getter, setter) in [
		(
			name.into(),
			Builtin::IteratorConstructorGetter,
			Builtin::IteratorConstructorSetter,
		),
		(
			object::PropertyKey::Symbol(tag),
			Builtin::IteratorTagGetter,
			Builtin::IteratorTagSetter,
		),
	] {
		let mut accessor = Record::new(Kind::Accessor);
		accessor.edges[0] = heap.allocate(intrinsic::callable_value(getter))?;
		accessor.edges[1] = heap.allocate(intrinsic::callable_value(setter))?;
		let accessor = heap.allocate(accessor)?;
		object::set_accessor_property(
			heap,
			base,
			Id::NONE,
			key,
			accessor,
			object::CONFIGURABLE,
		)?;
	}
	for &(name, method) in crate::iterator_consumer::METHODS {
		let mut value = intrinsic::callable_value(Builtin::IteratorConsumer);
		value.data[3] = method as u8;
		object::add_intrinsic_property(
			heap,
			base,
			name,
			value,
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	Ok(())
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = object::find_builtin(heap, Builtin::Iterator, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function = object::function_prototype_intrinsic(heap)?;
	let base = iterator_object::base_prototype(heap)?;
	heap.require(object::builtin_slots(heap) + 15)?;
	let constructor =
		object::allocate_builtin(heap, Builtin::Iterator, 0, function, base)?;
	object::define_constructor_metadata(
		heap,
		constructor,
		base,
		"Iterator",
		0.0,
	)?;
	object::add_intrinsic_property(
		heap,
		constructor,
		"from",
		intrinsic::callable_value(Builtin::IteratorFrom),
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	let wrapper = object::with_prototype(heap, base)?;
	for (name, method) in [
		("next", Builtin::IteratorWrapNext),
		("return", Builtin::IteratorWrapReturn),
	] {
		object::add_intrinsic_property(
			heap,
			wrapper,
			name,
			intrinsic::callable_value(method),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	let mut backing = heap.read(constructor);
	backing.edges[object::INTERNAL] = wrapper;
	heap.write(constructor, backing);
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn wrap(
	heap: &mut Heap<'_>,
	iterator: Id,
) -> Result<Record, MemoryError> {
	let constructor = constructor(heap)?;
	let prototype = heap.read(constructor).edges[object::INTERNAL];
	let wrapper = object::with_prototype(heap, prototype)?;
	let mut backing = heap.read(wrapper);
	backing.edges[object::INTERNAL] = iterator;
	heap.write(wrapper, backing);
	Ok(object::ordinary(wrapper))
}

pub(crate) fn backing(heap: &Heap<'_>, receiver: Record) -> Option<Id> {
	if receiver.data[0] != intrinsic::ORDINARY_OBJECT {
		return None;
	}
	let record = heap.read(receiver.edges[1]);
	let state = record.edges[object::INTERNAL];
	heap.get(state)
		.is_some_and(|record| record.kind == Kind::IteratorProtocol)
		.then_some(state)
}

const PROTOCOL: usize = 0;
const PROTOTYPE: usize = 1;
const CHECKING: usize = 0;

pub(crate) fn start(heap: &mut Heap<'_>, input: Id) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::IteratorFrom);
	state.edges[PROTOCOL] = iterator_protocol::start_flattenable(heap, input)?;
	heap.allocate(state)
}

pub(crate) fn protocol(heap: &Heap<'_>, state: Id) -> Option<Id> {
	let record = heap.read(state);
	(record.data[CHECKING] == 0).then_some(record.edges[PROTOCOL])
}

pub(crate) fn finish(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut state = heap.read(id);
	let iterator = state.edges[PROTOCOL];
	let (value, _) = iterator_protocol::acquired(heap, iterator);
	let current = if state.data[CHECKING] == 0 {
		value
	} else {
		object::from_id(heap, state.edges[PROTOTYPE]).unwrap()
	};
	let base = iterator_object::base_prototype(heap)?;
	let parent =
		object::operand_prototype(heap, current, false)?.unwrap_or(Id::NONE);
	if parent == base {
		return Ok(Some(value));
	}
	if parent == Id::NONE {
		return wrap(heap, iterator).map(Some);
	}
	state.edges[PROTOTYPE] = parent;
	state.data[CHECKING] = 1;
	heap.write(id, state);
	Ok(None)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	heap.get(record.edges[PROTOCOL]).is_some_and(|protocol| {
		protocol.kind == Kind::IteratorProtocol
			&& match record.data[CHECKING] {
				0 => record.edges[PROTOTYPE] == Id::NONE,
				1 => {
					iterator_protocol::ready(protocol)
						&& object::property_owner(heap, record.edges[PROTOTYPE])
				}
				_ => false,
			}
	}) && record.edges[2..].iter().all(|&id| id == Id::NONE)
}
