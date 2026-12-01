use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, lexical, object};

const PROTOTYPE: usize = 0;
const SUPERCLASS: usize = 1;
const EXPLICIT_CONSTRUCTOR: usize = 0;

pub(crate) fn heritage(heap: &Heap<'_>, function: Record) -> Option<Record> {
	heap.get(function.edges[lexical::FUNCTION_PROTOTYPE])
		.filter(|record| record.kind == Kind::ClassHeritage)
}

pub(crate) fn instance_prototype(heap: &Heap<'_>, heritage: Record) -> Record {
	heap.read(heritage.edges[PROTOTYPE])
}

pub(crate) fn superclass(heap: &Heap<'_>, heritage: Record) -> Record {
	heap.read(heritage.edges[SUPERCLASS])
}

pub(crate) fn has_explicit_constructor(heritage: Record) -> bool {
	heritage.data[EXPLICIT_CONSTRUCTOR] != 0
}

pub(crate) fn set_explicit_constructor(heap: &mut Heap<'_>, function: Record) {
	if let Some(mut heritage) = heritage(heap, function) {
		heritage.data[EXPLICIT_CONSTRUCTOR] = 1;
		heap.write(function.edges[lexical::FUNCTION_PROTOTYPE], heritage);
	}
}

pub(crate) fn is_null(operand: Record) -> bool {
	operand.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&operand) == Some(Value::Null)
}

pub(crate) fn attach(
	heap: &mut Heap<'_>,
	function: Id,
	mut super_constructor: Record,
	prototype: Record,
) -> Result<bool, MemoryError> {
	let parent = if is_null(prototype) {
		Id::NONE
	} else if object::stores_properties(prototype) {
		prototype.edges[1]
	} else {
		return Ok(false);
	};
	heap.require(6)?;
	let instance = object::with_prototype(heap, parent)?;
	object::add_intrinsic_property(
		heap,
		instance,
		"constructor",
		object::from_id(heap, function).unwrap(),
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	super_constructor.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut super_constructor);
	let mut heritage = Record::new(Kind::ClassHeritage);
	heritage.edges[PROTOTYPE] = heap.allocate(object::ordinary(instance))?;
	heritage.edges[SUPERCLASS] = heap.allocate(super_constructor)?;
	let heritage = heap.allocate(heritage)?;
	let mut class = heap.read(function);
	class.edges[lexical::FUNCTION_PROTOTYPE] = heritage;
	heap.write(function, class);
	Ok(true)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	record.data[EXPLICIT_CONSTRUCTOR] <= 1
		&& heap.get(record.edges[PROTOTYPE]).is_some_and(|operand| {
			operand.kind == Kind::Operand
				&& operand.data[0] == intrinsic::ORDINARY_OBJECT
		})
		&& heap.get(record.edges[SUPERCLASS]).is_some_and(|operand| {
			operand.kind == Kind::Operand
				&& (is_null(operand) || intrinsic::constructable(heap, operand))
		})
		&& record.edges[2..].iter().all(|&id| id == Id::NONE)
}
