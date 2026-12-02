use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, compiler::Op, intrinsic, lexical, linking, object,
};

const PROTOTYPE: usize = 0;
const SUPERCLASS: usize = 1;
const STATIC_ELEMENTS: usize = 2;
const INSTANCE_ELEMENTS: usize = 3;
const INSTANCE_PRIVATE_METHODS: usize = 4;
const FIELD_NEXT: usize = 0;
const FIELD_KEY: usize = 1;
const FIELD_INITIALIZER: usize = 2;
const FIELD_TAIL: usize = 3;
const EXPLICIT_CONSTRUCTOR: usize = 0;

fn metadata(heap: &Heap<'_>, function: Record) -> Option<Record> {
	heap.get(function.edges[lexical::FUNCTION_PROTOTYPE])
		.filter(|record| record.kind == Kind::ClassHeritage)
}

pub(crate) fn heritage(heap: &Heap<'_>, function: Record) -> Option<Record> {
	metadata(heap, function)
		.filter(|record| record.edges[SUPERCLASS] != Id::NONE)
}

fn ensure_metadata(heap: &mut Heap<'_>, id: Id) -> Result<Id, MemoryError> {
	let function = heap.read(id);
	if metadata(heap, function).is_some() {
		return Ok(function.edges[lexical::FUNCTION_PROTOTYPE]);
	}
	object::function_prototype(heap, id)?;
	let mut function = heap.read(id);
	let mut record = Record::new(Kind::ClassHeritage);
	record.edges[PROTOTYPE] = function.edges[lexical::FUNCTION_PROTOTYPE];
	let metadata = heap.allocate(record)?;
	function.edges[lexical::FUNCTION_PROTOTYPE] = metadata;
	heap.write(id, function);
	Ok(metadata)
}

pub(crate) fn add_element(
	heap: &mut Heap<'_>,
	class: Id,
	key: Id,
	initializer: Id,
	static_element: bool,
) -> Result<(), MemoryError> {
	let metadata = ensure_metadata(heap, class)?;
	let key = if let Some(mut record) =
		heap.get(key).filter(|entry| entry.kind == Kind::Operand)
	{
		heap.require(2)?;
		record.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut record);
		heap.allocate(record)?
	} else {
		key
	};
	let mut field = Record::new(Kind::ClassElement);
	field.edges[FIELD_KEY] = key;
	field.edges[FIELD_INITIALIZER] = initializer;
	let field = heap.allocate(field)?;
	let mut record = heap.read(metadata);
	let list = if static_element {
		STATIC_ELEMENTS
	} else {
		INSTANCE_ELEMENTS
	};
	if let Some(mut first) = heap.get(record.edges[list]) {
		let head = record.edges[list];
		let tail = first.edges[FIELD_TAIL];
		if let Some(mut last) = heap.get(tail) {
			last.edges[FIELD_NEXT] = field;
			heap.write(tail, last);
		} else {
			first.edges[FIELD_NEXT] = field;
		}
		first.edges[FIELD_TAIL] = field;
		heap.write(head, first);
	} else {
		record.edges[list] = field;
		heap.write(metadata, record);
	}
	Ok(())
}

pub(crate) fn instance_elements(heap: &Heap<'_>, function: Record) -> (Id, Id) {
	metadata(heap, function).map_or((Id::NONE, Id::NONE), |record| {
		let methods = heap
			.get(record.edges[INSTANCE_PRIVATE_METHODS])
			.map_or(Id::NONE, object::first_property);
		(record.edges[INSTANCE_ELEMENTS], methods)
	})
}

pub(crate) fn instance_private_methods(
	heap: &mut Heap<'_>,
	class: Id,
) -> Result<Id, MemoryError> {
	let metadata = ensure_metadata(heap, class)?;
	let mut record = heap.read(metadata);
	let target = record.edges[INSTANCE_PRIVATE_METHODS];
	if target != Id::NONE {
		return Ok(target);
	}
	let target = object::with_prototype(heap, Id::NONE)?;
	record.edges[INSTANCE_PRIVATE_METHODS] = target;
	heap.write(metadata, record);
	Ok(target)
}

pub(crate) fn static_elements(heap: &Heap<'_>, class: Id) -> Id {
	metadata(heap, heap.read(class))
		.map_or(Id::NONE, |record| record.edges[STATIC_ELEMENTS])
}

pub(crate) fn clear_static_elements(heap: &mut Heap<'_>, class: Id) {
	let metadata = heap.read(class).edges[lexical::FUNCTION_PROTOTYPE];
	let mut record = heap.read(metadata);
	record.edges[STATIC_ELEMENTS] = Id::NONE;
	heap.write(metadata, record);
}

pub(crate) fn element_parts(field: Record) -> (Id, Id, Id) {
	(
		field.edges[FIELD_NEXT],
		field.edges[FIELD_KEY],
		field.edges[FIELD_INITIALIZER],
	)
}

pub(crate) fn field_key(
	heap: &Heap<'_>,
	key: Record,
) -> Option<object::PropertyKey> {
	match key.kind {
		Kind::Instruction if key.data[0] == Op::AddClassField as u8 => {
			Some(linking::Name::from_instruction(key).into())
		}
		Kind::Operand
			if heap.get(key.edges[1]).is_some_and(|value| {
				matches!(
					(key.data[0], value.kind),
					(intrinsic::TEXT, Kind::Text)
						| (intrinsic::SYMBOL, Kind::Symbol)
				)
			}) =>
		{
			object::PropertyKey::from_operand(heap, key)
		}
		_ => None,
	}
}

pub(crate) fn instance_prototype(heap: &Heap<'_>, heritage: Record) -> Record {
	heap.read(heritage.edges[PROTOTYPE])
}

pub(crate) fn superclass(heap: &Heap<'_>, heritage: Record) -> Record {
	heap.read(heritage.edges[SUPERCLASS])
}

pub(crate) fn uses_derived_body(heritage: Record) -> bool {
	heritage.data[EXPLICIT_CONSTRUCTOR] != 0
		|| heritage.edges[INSTANCE_ELEMENTS] != Id::NONE
		|| heritage.edges[INSTANCE_PRIVATE_METHODS] != Id::NONE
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
	let optional = |id, kind| {
		id == Id::NONE || heap.get(id).is_some_and(|entry| entry.kind == kind)
	};
	if record.kind == Kind::ClassElement {
		return optional(record.edges[FIELD_NEXT], Kind::ClassElement)
			&& optional(record.edges[FIELD_INITIALIZER], Kind::Function)
			&& optional(record.edges[FIELD_TAIL], Kind::ClassElement)
			&& (record.edges[FIELD_KEY] == Id::NONE
				&& record.edges[FIELD_INITIALIZER] != Id::NONE
				|| heap
					.get(record.edges[FIELD_KEY])
					.is_some_and(|key| field_key(heap, key).is_some()))
			&& record.edges[4] == Id::NONE;
	}
	record.data[EXPLICIT_CONSTRUCTOR] <= 1
		&& heap.get(record.edges[PROTOTYPE]).is_some_and(|operand| {
			operand.kind == Kind::Operand
				&& operand.data[0] == intrinsic::ORDINARY_OBJECT
		})
		&& (record.edges[SUPERCLASS] == Id::NONE
			|| heap.get(record.edges[SUPERCLASS]).is_some_and(|operand| {
				operand.kind == Kind::Operand
					&& (is_null(operand)
						|| intrinsic::constructable(heap, operand))
			}))
		&& optional(record.edges[STATIC_ELEMENTS], Kind::ClassElement)
		&& optional(record.edges[INSTANCE_ELEMENTS], Kind::ClassElement)
		&& optional(record.edges[INSTANCE_PRIVATE_METHODS], Kind::Object)
}
