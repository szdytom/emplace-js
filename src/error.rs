use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, evaluation, intrinsic, text};

pub(crate) const ERRORS: usize = 1;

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
		let mut value = Record::new(Kind::Operand);
		value.data[0] = intrinsic::BUILTIN_FUNCTION;
		value.data[1] = intrinsic::Builtin::ErrorConstructor as u8;
		value.data[3] = self as u8;
		value
	}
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
	heap.require(if missing || message.data[0] == intrinsic::TEXT {
		1
	} else {
		3
	})?;
	let mut error = Record::new(Kind::ErrorObject);
	error.data[0] = evaluation::error_phase(class);
	error.data[1] = class as u8;
	error.edges[ERRORS] = errors;
	if !missing {
		error.edges[0] =
			if let Some(message) = text::primitive_text(heap, message)? {
				message
			} else {
				text::ascii(heap, "[object Object]")?
			};
	}
	heap.allocate(error)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	if record.edges[0] != Id::NONE
		&& heap
			.get(record.edges[0])
			.is_none_or(|message| message.kind != Kind::Text)
	{
		return false;
	}
	let class = Class::decode(record.data[1]);
	if class == Some(Class::Aggregate) {
		if heap
			.get(record.edges[ERRORS])
			.is_none_or(|entry| entry.kind != Kind::Array)
		{
			return false;
		}
	} else if record.edges[ERRORS] != Id::NONE {
		return false;
	}
	match class {
		Some(class) => evaluation::error_phase(class) == record.data[0],
		None => {
			record.data[1] == 0
				&& record.data[0] != evaluation::THROW
				&& evaluation::catchable(record.data[0])
				&& record.edges[0] == Id::NONE
		}
	}
}
