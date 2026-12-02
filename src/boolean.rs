use crate::heap::{Heap, Id, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, object};

const PROPERTIES: u32 = 14;

pub(crate) fn slots(heap: &Heap<'_>) -> u32 {
	if object::find_builtin(heap, Builtin::Boolean, 0) != Id::NONE {
		0
	} else {
		object::function_prototype_slots(heap)
			+ object::builtin_slots(heap)
			+ PROPERTIES
	}
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = object::find_builtin(heap, Builtin::Boolean, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function = object::function_prototype_intrinsic(heap)?;
	let parent = object::object_prototype(heap)?;
	heap.require(object::builtin_slots(heap) + PROPERTIES)?;
	let prototype =
		object::boxed_scalar(heap, Value::Boolean(false), Some(parent))?.edges
			[1];
	let constructor = object::allocate_builtin(
		heap,
		Builtin::Boolean,
		0,
		function,
		prototype,
	)?;
	object::define_constructor_properties(
		heap,
		constructor,
		prototype,
		"Boolean",
		1.0,
	)?;
	object::add_packed_intrinsics(
		heap,
		prototype,
		[
			("toString", Builtin::BooleanToString),
			("valueOf", Builtin::BooleanValueOf),
		]
		.into_iter()
		.map(|(name, method)| (name, intrinsic::callable_value(method))),
	)?;
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let constructor = constructor(heap)?;
	Ok(object::builtin_instance_prototype(heap, constructor))
}

pub(crate) fn primitive(value: Record) -> Option<bool> {
	if value.data[0] == intrinsic::PRIMITIVE
		&& let Some(Value::Boolean(value)) = Value::decode(&value)
	{
		Some(value)
	} else {
		None
	}
}

pub(crate) fn value(heap: &Heap<'_>, receiver: Record) -> Option<bool> {
	primitive(object::boxed_value(heap, receiver).unwrap_or(receiver))
}
