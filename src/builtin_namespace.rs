use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, math, object, symbol, text};

const UNINITIALIZED: usize = 30;

const MATH_METHODS: &[(&str, Builtin)] = &[
	("random", Builtin::Random),
	("max", Builtin::Max),
	("min", Builtin::Min),
	("hypot", Builtin::Hypot),
];

const JSON_METHODS: &[(&str, Builtin)] = &[
	("parse", Builtin::JsonParse),
	("stringify", Builtin::JsonStringify),
];

const REFLECT_METHODS: &[(&str, Builtin)] = &[
	("apply", Builtin::ReflectApply),
	("construct", Builtin::ReflectConstruct),
	("defineProperty", Builtin::ReflectDefineProperty),
	("deleteProperty", Builtin::ReflectDeleteProperty),
	("get", Builtin::ReflectGet),
	(
		"getOwnPropertyDescriptor",
		Builtin::ReflectGetOwnPropertyDescriptor,
	),
	("getPrototypeOf", Builtin::ReflectGetPrototypeOf),
	("has", Builtin::ReflectHas),
	("isExtensible", Builtin::ReflectIsExtensible),
	("ownKeys", Builtin::ReflectOwnKeys),
	("preventExtensions", Builtin::ReflectPreventExtensions),
	("set", Builtin::ReflectSet),
	("setPrototypeOf", Builtin::ReflectSetPrototypeOf),
];

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Namespace {
	Math = 1,
	Json = 2,
	Reflect = 3,
}

impl Namespace {
	pub(crate) fn decode(code: u8) -> Option<Self> {
		Some(match code {
			1 => Self::Math,
			2 => Self::Json,
			3 => Self::Reflect,
			_ => return None,
		})
	}

	fn name(self) -> &'static str {
		match self {
			Self::Math => "Math",
			Self::Json => "JSON",
			Self::Reflect => "Reflect",
		}
	}

	fn methods(self) -> impl Iterator<Item = (&'static str, Record)> + Clone {
		let simple = match self {
			Self::Math => MATH_METHODS,
			Self::Json => JSON_METHODS,
			Self::Reflect => REFLECT_METHODS,
		};
		simple
			.iter()
			.map(|&(name, builtin)| (name, intrinsic::callable_value(builtin)))
			.chain(
				math::METHODS
					.iter()
					.enumerate()
					.filter(move |_| self == Self::Math)
					.map(|(variant, &(name, _))| {
						let mut method =
							intrinsic::callable_value(Builtin::MathNumeric);
						method.data[3] = variant as u8;
						(name, method)
					}),
			)
	}

	pub(crate) fn materialize(
		self,
		heap: &mut Heap<'_>,
	) -> Result<Record, MemoryError> {
		let index = self as usize;
		let existing = object::builtin_registry_entry(heap, index);
		if existing != Id::NONE {
			return Ok(object::ordinary(existing));
		}
		let parent = object::object_prototype(heap)?;
		heap.require(object::builtin_slots(heap))?;
		let id = object::with_prototype(heap, parent)?;
		let mut record = heap.read(id);
		record.data[UNINITIALIZED] = self as u8;
		heap.write(id, record);
		object::set_builtin_registry_entry(heap, index, id)?;
		Ok(object::ordinary(id))
	}

	fn constants(self) -> &'static [(&'static str, f64)] {
		if self == Self::Math {
			math::CONSTANTS
		} else {
			&[]
		}
	}
}

fn pending(record: Record) -> Option<Namespace> {
	if record.kind == Kind::Object {
		Namespace::decode(record.data[UNINITIALIZED])
	} else {
		None
	}
}

pub(crate) fn read_initial_property(
	heap: &Heap<'_>,
	id: Id,
	key: object::PropertyKey,
) -> Option<Record> {
	let namespace = pending(heap.get(id)?)?;
	if let Some((_, value)) = namespace
		.methods()
		.find(|(name, _)| key.matches(heap, name.as_bytes()))
	{
		return Some(value);
	}
	namespace.constants().iter().find_map(|&(name, value)| {
		key.matches(heap, name.as_bytes()).then(|| number(value))
	})
}

fn number(value: f64) -> Record {
	let mut record = Record::new(Kind::Operand);
	Value::Number(value).encode(&mut record);
	record
}

pub(crate) fn populate(heap: &mut Heap<'_>, id: Id) -> Result<(), MemoryError> {
	let Some(namespace) = heap.get(id).and_then(pending) else {
		return Ok(());
	};
	let methods = namespace.methods();
	let constants = namespace.constants();
	heap.require(
		object::packed_intrinsic_slots(methods.clone().map(|(name, _)| name))
			+ 2 * constants.len() as u32
			+ 3
			+ symbol::well_known_slots(heap, symbol::TO_STRING_TAG),
	)?;
	object::add_packed_intrinsics(heap, id, methods)?;
	for &(name, value) in constants {
		object::add_intrinsic_property(heap, id, name, number(value), 0)?;
	}
	let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	let name = text::operand(text::ascii(heap, namespace.name())?);
	object::set_data_property(
		heap,
		id,
		Id::NONE,
		object::PropertyKey::Symbol(tag),
		name,
		object::CONFIGURABLE,
	)?;
	let mut record = heap.read(id);
	record.data[UNINITIALIZED] = 0;
	heap.write(id, record);
	Ok(())
}

pub(crate) fn valid(record: Record) -> bool {
	record.data[UNINITIALIZED] == 0
		|| pending(record).is_some()
			&& object::first_property(record) == Id::NONE
			&& record.data[object::NON_EXTENSIBLE] == 0
}
