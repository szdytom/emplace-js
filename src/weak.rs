use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, module, object, symbol, text};

pub(crate) const TARGET: usize = 0;
pub(crate) const PROTOTYPE: usize = 1;
pub(crate) const PROPERTIES: usize = 2;

pub(crate) fn can_be_held_weakly(heap: &Heap<'_>, value: Record) -> Option<Id> {
	if value.data[0] == intrinsic::SYMBOL {
		let id = value.edges[1];
		return heap
			.get(id)
			.is_some_and(symbol::can_be_held_weakly)
			.then_some(id);
	}
	object::operand_id(value)
}

pub(crate) fn valid_target(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(|record| {
		if record.kind == Kind::Symbol {
			symbol::can_be_held_weakly(record)
		} else {
			object::from_id(heap, id).is_some()
		}
	})
}

pub(crate) fn identity(value: Record) -> Option<Id> {
	if value.data[0] == intrinsic::SYMBOL {
		Some(value.edges[1])
	} else {
		object::operand_id(value)
	}
}

pub(crate) fn operand(heap: &Heap<'_>, id: Id) -> Option<Record> {
	if heap
		.get(id)
		.is_some_and(|record| record.kind == Kind::Symbol)
	{
		Some(symbol::operand(id))
	} else {
		object::from_id(heap, id)
	}
}

pub(crate) fn allocate(
	heap: &mut Heap<'_>,
	target: Id,
	prototype: Id,
) -> Result<Id, MemoryError> {
	let mut reference = Record::new(Kind::Weak);
	reference.edges[TARGET] = target;
	reference.edges[PROTOTYPE] = prototype;
	reference.data[0] = u8::from(prototype == Id::NONE);
	heap.allocate(reference)
}

pub(crate) fn complete(
	heap: &mut Heap<'_>,
	task: &mut Record,
	target: Id,
	keep: bool,
	construct: bool,
	prototype: Option<Id>,
) -> Result<Record, MemoryError> {
	let prototype = if construct {
		match prototype {
			Some(prototype) => Some(prototype),
			None => Some(crate::weak::prototype(heap)?),
		}
	} else {
		None
	};
	heap.require(u32::from(keep) + u32::from(construct))?;
	if keep {
		let mut entry = Record::new(Kind::KeepAlive);
		entry.edges[0] = task.edges[module::KEPT_OBJECTS];
		entry.edges[1] = target;
		task.edges[module::KEPT_OBJECTS] = heap.allocate(entry)?;
	}
	if let Some(prototype) = prototype {
		let id = allocate(heap, target, prototype)?;
		Ok(object::from_id(heap, id).unwrap())
	} else {
		Ok(operand(heap, target).unwrap())
	}
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = object::find_builtin(heap, Builtin::WeakRef, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function_parent = object::function_prototype_intrinsic(heap)?;
	let parent = object::object_prototype(heap)?;
	heap.require(
		object::builtin_slots(heap)
			+ 32
			+ symbol::well_known_slots(heap, symbol::TO_STRING_TAG),
	)?;
	let prototype = object::with_prototype(heap, parent)?;
	let constructor = object::allocate_builtin(
		heap,
		Builtin::WeakRef,
		0,
		function_parent,
		prototype,
	)?;
	object::define_constructor_properties(
		heap,
		constructor,
		prototype,
		"WeakRef",
		1.0,
	)?;
	object::add_intrinsic_property(
		heap,
		prototype,
		"deref",
		intrinsic::callable_value(Builtin::WeakDeref),
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	let value = text::operand(text::ascii(heap, "WeakRef")?);
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(tag),
		value,
		object::CONFIGURABLE,
	)?;
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let constructor = constructor(heap)?;
	Ok(object::builtin_instance_prototype(heap, constructor))
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
		Kind::Weak => {
			let is =
				|id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
			let optional = |id, kind| id == Id::NONE || is(id, kind);
			record.data[0] <= 1
				&& record.data[31] <= 1
				&& record.data[1..31].iter().all(|&byte| byte == 0)
				&& record.data[32..].iter().all(|&byte| byte == 0)
				&& (record.edges[TARGET] == Id::NONE
					|| valid_target(heap, record.edges[TARGET]))
				&& (record.edges[PROTOTYPE] == Id::NONE
					|| object::valid_prototype(heap, record.edges[PROTOTYPE]))
				&& (record.data[0] == 0 || record.edges[PROTOTYPE] == Id::NONE)
				&& optional(record.edges[PROPERTIES], Kind::Property)
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::KeepAlive => {
			(record.edges[0] == Id::NONE
				|| heap
					.get(record.edges[0])
					.is_some_and(|entry| entry.kind == Kind::KeepAlive))
				&& valid_target(heap, record.edges[1])
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
				&& record.data.iter().all(|&byte| byte == 0)
		}
		_ => unreachable!(),
	}
}
