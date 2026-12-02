use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, evaluation, intrinsic, object, text};

pub(crate) const PROPERTIES: usize = 0;
const PROTOTYPE: usize = 2;
const PROTOTYPE_OVERRIDE: usize = 16;

#[derive(Clone, Copy, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Class {
	Error = 1,
	Eval,
	Range,
	Reference,
	Syntax,
	Type,
	Uri,
	Aggregate,
}

impl Class {
	const ALL: [Self; 8] = [
		Self::Error,
		Self::Eval,
		Self::Range,
		Self::Reference,
		Self::Syntax,
		Self::Type,
		Self::Uri,
		Self::Aggregate,
	];

	pub(crate) fn decode(byte: u8) -> Option<Self> {
		Self::ALL.get(usize::from(byte.checked_sub(1)?)).copied()
	}

	pub(crate) fn lookup(name: &[u8]) -> Option<Self> {
		Self::ALL
			.into_iter()
			.find(|kind| kind.name().as_bytes() == name)
	}

	pub(crate) fn name(self) -> &'static str {
		match self {
			Self::Error => "Error",
			Self::Eval => "EvalError",
			Self::Range => "RangeError",
			Self::Reference => "ReferenceError",
			Self::Syntax => "SyntaxError",
			Self::Type => "TypeError",
			Self::Uri => "URIError",
			Self::Aggregate => "AggregateError",
		}
	}

	pub(crate) fn constructor(self) -> Record {
		let mut value =
			intrinsic::callable_value(intrinsic::Builtin::ErrorConstructor);
		value.data[3] = self as u8;
		value
	}
}

pub(crate) fn constructor(
	heap: &mut Heap<'_>,
	class: Class,
) -> Result<Id, MemoryError> {
	use intrinsic::Builtin;
	let existing =
		object::find_builtin(heap, Builtin::ErrorConstructor, class as u8);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let (parent, prototype_parent) = if class == Class::Error {
		(
			object::function_prototype_intrinsic(heap)?,
			object::object_prototype(heap)?,
		)
	} else {
		let base = constructor(heap, Class::Error)?;
		(base, object::builtin_instance_prototype(heap, base))
	};
	heap.require(
		object::builtin_slots(heap) + 19 + 2 * u32::from(class == Class::Error),
	)?;
	let prototype = object::with_prototype(heap, prototype_parent)?;
	let constructor = object::allocate_builtin(
		heap,
		Builtin::ErrorConstructor,
		class as u8,
		parent,
		prototype,
	)?;
	let arity = if class == Class::Aggregate { 2.0 } else { 1.0 };
	object::define_constructor_properties(
		heap,
		constructor,
		prototype,
		class.name(),
		arity,
	)?;
	let message = text::ascii(heap, "")?;
	let name = text::ascii(heap, class.name())?;
	for (key, value) in [("message", message), ("name", name)] {
		object::add_intrinsic_property(
			heap,
			prototype,
			key,
			text::operand(value),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	if class == Class::Error {
		object::add_intrinsic_property(
			heap,
			prototype,
			"toString",
			intrinsic::callable_value(Builtin::ErrorToString),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn prototype(
	heap: &mut Heap<'_>,
	class: Class,
) -> Result<Id, MemoryError> {
	let constructor = constructor(heap, class)?;
	Ok(object::builtin_instance_prototype(heap, constructor))
}

pub(crate) fn known_prototype(heap: &Heap<'_>, error: Record) -> Id {
	prototype_override(error).unwrap_or_else(|| {
		let existing = object::find_builtin(
			heap,
			intrinsic::Builtin::ErrorConstructor,
			class(error) as u8,
		);
		if existing == Id::NONE {
			Id::NONE
		} else {
			object::builtin_instance_prototype(heap, existing)
		}
	})
}

pub(crate) fn prototype_override(error: Record) -> Option<Id> {
	(error.data[PROTOTYPE_OVERRIDE] != 0).then_some(error.edges[PROTOTYPE])
}

pub(crate) fn set_prototype(error: &mut Record, prototype: Id) {
	error.data[PROTOTYPE_OVERRIDE] = 1;
	error.edges[PROTOTYPE] = prototype;
}

pub(crate) fn class(error: Record) -> Class {
	Class::decode(error.data[1])
		.unwrap_or_else(|| evaluation::error_class(error.data[0]))
}

pub(crate) fn allocate(
	heap: &mut Heap<'_>,
	class: Class,
	message: Record,
	errors: Id,
) -> Result<Id, MemoryError> {
	let missing = message.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&message) == Some(Value::Undefined);
	heap.require(
		2 * u32::from(!missing)
			+ 2 * u32::from(errors != Id::NONE)
			+ if missing || message.data[0] == intrinsic::TEXT {
				1
			} else {
				3
			},
	)?;
	let mut error = Record::new(Kind::ErrorObject);
	error.data[0] = evaluation::error_phase(class);
	error.data[1] = class as u8;
	let id = heap.allocate(error)?;
	if !missing {
		let message =
			if let Some(message) = text::primitive_text(heap, message)? {
				message
			} else {
				text::ascii(heap, "[object Object]")?
			};
		object::add_intrinsic_property(
			heap,
			id,
			"message",
			text::operand(message),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	if errors != Id::NONE {
		let value = object::from_id(heap, errors).unwrap();
		object::add_intrinsic_property(
			heap,
			id,
			"errors",
			value,
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	Ok(id)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	if record.data[PROTOTYPE_OVERRIDE] > 1
		|| record.data[object::NON_EXTENSIBLE] > 1
		|| (record.edges[PROTOTYPE] != Id::NONE
			&& (record.data[PROTOTYPE_OVERRIDE] == 0
				|| !object::property_owner(heap, record.edges[PROTOTYPE])))
		|| (record.edges[PROPERTIES] != Id::NONE
			&& !heap
				.get(record.edges[PROPERTIES])
				.is_some_and(|property| property.kind == Kind::Property))
		|| [record.edges[1], record.edges[3], record.edges[4]]
			.into_iter()
			.any(|edge| edge != Id::NONE)
	{
		return false;
	}
	match Class::decode(record.data[1]) {
		Some(class) => evaluation::error_phase(class) == record.data[0],
		None => {
			record.data[1] == 0
				&& record.data[0] != evaluation::THROW
				&& evaluation::catchable(record.data[0])
		}
	}
}
pub(crate) mod string;
