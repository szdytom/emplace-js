use crate::heap::{Heap, Id, Kind, Record};
use crate::linking::Name;
use crate::{MemoryError, Value, intrinsic, lexical, syntax};

const PROPERTIES: usize = 0;
const NULL_PROTOTYPE: usize = 0;
const BOXED: usize = 1;
const ARGUMENTS: usize = 2;
const BOXED_TEXT: usize = 1;
const PROTOTYPE: usize = 2;
const BOXED_SCALAR: u8 = 1;
const BOXED_STRING: u8 = 2;
const BOXED_SYMBOL: u8 = 3;
const BOXED_BIGINT: u8 = 4;
const NEXT: usize = 0;
const KEY: usize = 1;
const VALUE: usize = 2;
const LAST_PROPERTY: usize = 3;
const LENGTH: usize = 24;
const OFFSET: usize = 28;
const DISABLED_ATTRIBUTES: usize = 29;
const ACCESSOR: usize = 30;
const SYMBOL_KEY: usize = 31;
const ARRAY_INDEX: usize = 32;

const CANDIDATE: usize = 0;
const LEFT: usize = 1;
const RIGHT: usize = 2;
const PROTOTYPE_OWNER: usize = 3;
const PREVIOUS_PROPERTY: usize = 4;
const COMPARING: u8 = 1;
const ARRAY_ELEMENTS: u8 = 2;
const GLOBAL_OBJECT: usize = 1;
const STRING_PROTOTYPE: usize = 2;
const FUNCTION_PROTOTYPE_INTRINSIC: usize = 3;
const REALM_EXTRAS: usize = 4;
const ARRAY_PROTOTYPE: usize = 0;
const PROMISE_PROTOTYPE: usize = 1;
const DATA_VIEW_PROTOTYPE: usize = 2;
const ARRAY_BUFFER_PROTOTYPE: usize = 3;
const BUILTIN_REGISTRY: usize = 4;
const BUILTIN_OBJECTS: usize = 0;
const CLOSURE_NAME_KEY: usize = 4;
const BUILTIN_NEXT: usize = 1;
const BUILTIN_INSTANCE: usize = 3;
const BUILTIN_CODE: usize = 4;
const BUILTIN_VARIANT: usize = 6;
const BUILTIN_LAZY_METADATA: usize = 7;
const OBJECT_PROTOTYPE_SLOTS: u32 = 16;
const STRING_METHODS: &[(&str, intrinsic::Builtin)] = &[
	("constructor", intrinsic::Builtin::String),
	("search", intrinsic::Builtin::StringSearchRegExp),
	("match", intrinsic::Builtin::StringMatchRegExp),
	("matchAll", intrinsic::Builtin::StringMatchAll),
	("toString", intrinsic::Builtin::StringToString),
	("valueOf", intrinsic::Builtin::StringValueOf),
	("at", intrinsic::Builtin::StringAt),
	("charAt", intrinsic::Builtin::StringCharAt),
	("charCodeAt", intrinsic::Builtin::StringCharCodeAt),
	("codePointAt", intrinsic::Builtin::StringCodePointAt),
	("slice", intrinsic::Builtin::StringSlice),
	("substring", intrinsic::Builtin::StringSubstring),
	("substr", intrinsic::Builtin::StringSubstr),
	("concat", intrinsic::Builtin::StringConcat),
	("repeat", intrinsic::Builtin::StringRepeat),
	("padStart", intrinsic::Builtin::StringPadStart),
	("padEnd", intrinsic::Builtin::StringPadEnd),
	("isWellFormed", intrinsic::Builtin::StringIsWellFormed),
	("toWellFormed", intrinsic::Builtin::StringToWellFormed),
	("toLowerCase", intrinsic::Builtin::StringToLowerCase),
	("toUpperCase", intrinsic::Builtin::StringToUpperCase),
	("replace", intrinsic::Builtin::StringReplace),
	("replaceAll", intrinsic::Builtin::StringReplaceAll),
	(
		"toLocaleLowerCase",
		intrinsic::Builtin::StringToLocaleLowerCase,
	),
	(
		"toLocaleUpperCase",
		intrinsic::Builtin::StringToLocaleUpperCase,
	),
	("split", intrinsic::Builtin::StringSplit),
	("trim", intrinsic::Builtin::StringTrim),
	("trimStart", intrinsic::Builtin::StringTrimStart),
	("trimEnd", intrinsic::Builtin::StringTrimEnd),
	("startsWith", intrinsic::Builtin::StringStartsWith),
	("endsWith", intrinsic::Builtin::StringEndsWith),
	("includes", intrinsic::Builtin::StringIncludes),
	("indexOf", intrinsic::Builtin::StringIndexOf),
	("lastIndexOf", intrinsic::Builtin::StringLastIndexOf),
	("normalize", intrinsic::Builtin::StringNormalize),
	("localeCompare", intrinsic::Builtin::StringLocaleCompare),
];
const STRING_NAME_BYTES: usize = {
	let mut index = 0;
	let mut length = 0;
	while index < STRING_METHODS.len() {
		length += STRING_METHODS[index].0.len();
		index += 1;
	}
	length
};
const STRING_NAMES_BYTES: [u8; STRING_NAME_BYTES] = {
	let mut names = [0; STRING_NAME_BYTES];
	let mut offset = 0;
	let mut index = 0;
	while index < STRING_METHODS.len() {
		let name = STRING_METHODS[index].0.as_bytes();
		let mut byte = 0;
		while byte < name.len() {
			names[offset] = name[byte];
			byte += 1;
			offset += 1;
		}
		index += 1;
	}
	names
};
const STRING_NAMES: &str = match core::str::from_utf8(&STRING_NAMES_BYTES) {
	Ok(names) => names,
	Err(_) => unreachable!(),
};
const STRING_PROTOTYPE_SLOTS: u32 = 3
	+ (STRING_METHODS.len() + STRING_NAME_BYTES.div_ceil(syntax::CHUNK_BYTES))
		as u32;
const FUNCTION_PROTOTYPE_SLOTS: u32 = 36;
const PROMISE_PROTOTYPE_SLOTS: u32 = 12;
const DATA_VIEW_PROTOTYPE_SLOTS: u32 =
	12 + 2 * crate::data_view::METHODS.len() as u32;
const ARRAY_BUFFER_PROTOTYPE_SLOTS: u32 =
	14 + 4 * crate::buffer::ACCESSORS.len() as u32;
pub(crate) const INTERNAL: usize = 4;
pub(crate) const NON_EXTENSIBLE: usize = 31;

pub(crate) const WRITABLE: u8 = 1;
pub(crate) const ENUMERABLE: u8 = 2;
pub(crate) const CONFIGURABLE: u8 = 4;
pub(crate) const DATA_ATTRIBUTES: u8 = WRITABLE | ENUMERABLE | CONFIGURABLE;

pub(crate) enum Search {
	Pending,
	Found(Id),
	Proxy(Id),
	Missing,
	ArrayLength(Id),
	TypedElement(Id, u32),
	TypedInvalid(Id),
}

#[derive(Clone, Copy)]
pub(crate) enum PropertyKey {
	Name(Name),
	Symbol(Id),
}

impl From<Name> for PropertyKey {
	fn from(name: Name) -> Self {
		Self::Name(name)
	}
}

impl PropertyKey {
	pub(crate) fn from_operand(heap: &Heap<'_>, value: Record) -> Option<Self> {
		if value.data[0] == intrinsic::SYMBOL {
			Some(Self::Symbol(value.edges[1]))
		} else {
			Name::from_text(heap, value).map(Self::Name)
		}
	}

	pub(crate) fn name(self) -> Option<Name> {
		match self {
			Self::Name(name) => Some(name),
			Self::Symbol(_) => None,
		}
	}

	pub(crate) fn is_well_known(self, heap: &Heap<'_>, index: usize) -> bool {
		matches!(self, Self::Symbol(id) if crate::symbol::has_well_known_index(heap.read(id), index))
	}

	pub(crate) fn is_private(self, heap: &Heap<'_>) -> bool {
		matches!(self, Self::Symbol(id) if crate::symbol::is_private(heap, id))
	}

	pub(crate) fn matches(self, heap: &Heap<'_>, value: &[u8]) -> bool {
		self.name().is_some_and(|name| {
			syntax::span_matches(
				heap,
				name.cursor,
				name.offset,
				name.length,
				value,
			)
		})
	}
}

pub(crate) fn create(heap: &mut Heap<'_>, rest: Id) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut operand = wrap(heap, None)?;
	operand.edges[0] = rest;
	heap.allocate(operand)
}

pub(crate) fn wrap(
	heap: &mut Heap<'_>,
	primitive: Option<Record>,
) -> Result<Record, MemoryError> {
	let mut object = Record::new(Kind::Object);
	if let Some(value) = primitive {
		if value.data[0] == intrinsic::TEXT {
			heap.require(string_wrapper_slots(heap))?;
			object.data[BOXED] = BOXED_STRING;
			object.edges[BOXED_TEXT] = value.edges[1];
			object.edges[PROTOTYPE] = string_prototype(heap)?;
		} else if value.data[0] == intrinsic::SYMBOL {
			object.data[BOXED] = BOXED_SYMBOL;
			object.edges[BOXED_TEXT] = value.edges[1];
			heap.require(1 + crate::symbol::prototype_slots(heap))?;
			object.edges[PROTOTYPE] = crate::symbol::prototype(heap)?;
		} else if value.data[0] == intrinsic::BIGINT {
			heap.require(1 + crate::bigint::slots(heap))?;
			object.data[BOXED] = BOXED_BIGINT;
			object.edges[BOXED_TEXT] = value.edges[1];
			object.edges[PROTOTYPE] = crate::bigint::prototype(heap)?;
		} else {
			let value = Value::decode(&value).unwrap();
			if matches!(value, Value::Number(_) | Value::Boolean(_)) {
				return boxed_scalar(heap, value, None);
			}
			object.data[BOXED] = BOXED_SCALAR;
			value.encode(&mut object);
		}
	}
	Ok(ordinary(heap.allocate(object)?))
}

pub(crate) fn boxed_scalar(
	heap: &mut Heap<'_>,
	value: Value,
	prototype: Option<Id>,
) -> Result<Record, MemoryError> {
	let parent = match prototype {
		Some(parent) => parent,
		None if matches!(value, Value::Boolean(_)) => {
			crate::boolean::prototype(heap)?
		}
		None => crate::number::prototype(heap)?,
	};
	let id = with_prototype(heap, parent)?;
	let mut wrapper = heap.read(id);
	wrapper.data[BOXED] = BOXED_SCALAR;
	value.encode(&mut wrapper);
	heap.write(id, wrapper);
	Ok(ordinary(id))
}

pub(crate) fn wrapper_slots(heap: &Heap<'_>, input: Record) -> u32 {
	match input.data[0] {
		intrinsic::PRIMITIVE => {
			1 + match Value::decode(&input).unwrap() {
				Value::Number(_) => crate::number::slots(heap),
				Value::Boolean(_) => crate::boolean::slots(heap),
				_ => 0,
			}
		}
		intrinsic::TEXT => string_wrapper_slots(heap),
		intrinsic::SYMBOL => 1 + crate::symbol::prototype_slots(heap),
		intrinsic::BIGINT => 1 + crate::bigint::slots(heap),
		_ => 0,
	}
}

pub(crate) fn is_nullish(input: Record) -> bool {
	input.data[0] == intrinsic::PRIMITIVE
		&& matches!(Value::decode(&input), Some(Value::Null | Value::Undefined))
}

pub(crate) fn arguments_object(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let iterator_slots =
		crate::symbol::well_known_slots(heap, crate::symbol::ITERATOR);
	heap.require(7 + iterator_slots)?;
	let iterator = crate::symbol::well_known(heap, crate::symbol::ITERATOR)?;
	let mut object = Record::new(Kind::Object);
	object.data[ARGUMENTS] = 1;
	let id = heap.allocate(object)?;
	let keys = syntax::store_source(heap, "lengthcallee", 0)?;
	let mut length = Record::new(Kind::Operand);
	Value::Number(0.0).encode(&mut length);
	set_data_property(
		heap,
		id,
		Id::NONE,
		Name {
			cursor: keys,
			offset: 0,
			length: 6,
		},
		length,
		WRITABLE | CONFIGURABLE,
	)?;
	let thrower = heap.allocate(intrinsic::callable_value(
		intrinsic::Builtin::ThrowTypeError,
	))?;
	let mut pair = Record::new(Kind::Accessor);
	pair.edges[0] = thrower;
	pair.edges[1] = thrower;
	let pair = heap.allocate(pair)?;
	set_accessor_property(
		heap,
		id,
		Id::NONE,
		Name {
			cursor: keys,
			offset: 6,
			length: 6,
		},
		pair,
		0,
	)?;
	set_data_property(
		heap,
		id,
		Id::NONE,
		PropertyKey::Symbol(iterator),
		intrinsic::callable_value(intrinsic::Builtin::ArrayValues),
		WRITABLE | CONFIGURABLE,
	)?;
	Ok(id)
}

pub(crate) fn finish_arguments(heap: &mut Heap<'_>, object: Id, count: u32) {
	let first = first_property(heap.read(object));
	let mut length = heap.read(first);
	Value::Number(f64::from(count)).encode(&mut length);
	heap.write(first, length);
}

pub(crate) fn is_arguments(object: Record) -> bool {
	object.kind == Kind::Object && object.data[ARGUMENTS] == 1
}

pub(crate) fn boxed_value(heap: &Heap<'_>, operand: Record) -> Option<Record> {
	if operand.data[0] != intrinsic::ORDINARY_OBJECT {
		return None;
	}
	let object = heap.read(operand.edges[1]);
	match object.data[BOXED] {
		BOXED_SCALAR => {
			let mut primitive = Record::new(Kind::Operand);
			Value::decode(&object).unwrap().encode(&mut primitive);
			Some(primitive)
		}
		BOXED_STRING => Some(crate::text::operand(object.edges[BOXED_TEXT])),
		BOXED_SYMBOL => Some(crate::symbol::operand(object.edges[BOXED_TEXT])),
		BOXED_BIGINT => Some(crate::bigint::operand(object.edges[BOXED_TEXT])),
		_ => None,
	}
}

pub(crate) fn unbox_boolean(heap: &Heap<'_>, operand: Record) -> Record {
	boxed_value(heap, operand)
		.filter(|primitive| {
			matches!(Value::decode(primitive), Some(Value::Boolean(_)))
		})
		.unwrap_or(operand)
}

pub(crate) fn boxed_string_id(heap: &Heap<'_>, object: Record) -> Option<Id> {
	(object.kind == Kind::Object && object.data[BOXED] == BOXED_STRING)
		.then_some(object.edges[BOXED_TEXT])
		.filter(|&id| heap.get(id).is_some_and(|text| text.kind == Kind::Text))
}

pub(crate) fn boxed_string(heap: &Heap<'_>, object: Record) -> Option<Record> {
	boxed_string_id(heap, object).map(|id| heap.read(id))
}

pub(crate) fn ordinary(object: Id) -> Record {
	let mut operand = Record::new(Kind::Operand);
	operand.edges[1] = object;
	operand.data[0] = intrinsic::ORDINARY_OBJECT;
	operand
}

pub(crate) fn with_prototype(
	heap: &mut Heap<'_>,
	prototype: Id,
) -> Result<Id, MemoryError> {
	let mut object = Record::new(Kind::Object);
	object.data[NULL_PROTOTYPE] = u8::from(prototype == Id::NONE);
	object.edges[PROTOTYPE] = prototype;
	heap.allocate(object)
}

pub(crate) fn object_prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	if let Some(realm) = heap.get(heap.realm()) {
		return Ok(realm.edges[0]);
	}
	heap.require(OBJECT_PROTOTYPE_SLOTS)?;
	let prototype = with_prototype(heap, Id::NONE)?;
	add_intrinsic_property(
		heap,
		prototype,
		"constructor",
		intrinsic::callable_value(intrinsic::Builtin::Object),
		WRITABLE | CONFIGURABLE,
	)?;
	for (name, builtin) in [
		("hasOwnProperty", intrinsic::Builtin::HasOwnProperty),
		("isPrototypeOf", intrinsic::Builtin::ObjectIsPrototypeOf),
		(
			"propertyIsEnumerable",
			intrinsic::Builtin::PropertyIsEnumerable,
		),
		("toString", intrinsic::Builtin::ObjectToString),
		("toLocaleString", intrinsic::Builtin::ObjectToLocaleString),
		("valueOf", intrinsic::Builtin::ObjectValueOf),
	] {
		add_intrinsic_property(
			heap,
			prototype,
			name,
			intrinsic::callable_value(builtin),
			WRITABLE | CONFIGURABLE,
		)?;
	}
	let mut realm = Record::new(Kind::Realm);
	realm.edges[0] = prototype;
	let id = heap.allocate(realm)?;
	heap.attach_realm(id);
	Ok(prototype)
}

pub(crate) fn object_constructor(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	let existing = find_builtin(heap, intrinsic::Builtin::Object, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function = function_prototype_intrinsic(heap)?;
	let prototype = object_prototype(heap)?;
	heap.require(builtin_slots(heap) + 64)?;
	let constructor = allocate_builtin(
		heap,
		intrinsic::Builtin::Object,
		0,
		function,
		prototype,
	)?;
	define_constructor_metadata(heap, constructor, prototype, "Object", 1.0)?;
	for (name, builtin) in [
		("is", intrinsic::Builtin::ObjectIs),
		("create", intrinsic::Builtin::ObjectCreate),
		("assign", intrinsic::Builtin::ObjectAssign),
		("groupBy", intrinsic::Builtin::ObjectGroupBy),
		("fromEntries", intrinsic::Builtin::ObjectFromEntries),
		("getPrototypeOf", intrinsic::Builtin::ObjectGetPrototypeOf),
		("setPrototypeOf", intrinsic::Builtin::ObjectSetPrototypeOf),
		("hasOwn", intrinsic::Builtin::ObjectHasOwn),
		("keys", intrinsic::Builtin::ObjectKeys),
		("values", intrinsic::Builtin::ObjectValues),
		("entries", intrinsic::Builtin::ObjectEntries),
		(
			"getOwnPropertyNames",
			intrinsic::Builtin::ObjectGetOwnPropertyNames,
		),
		(
			"getOwnPropertySymbols",
			intrinsic::Builtin::ObjectGetOwnPropertySymbols,
		),
		("defineProperty", intrinsic::Builtin::ObjectDefineProperty),
		(
			"defineProperties",
			intrinsic::Builtin::ObjectDefineProperties,
		),
		(
			"preventExtensions",
			intrinsic::Builtin::ObjectPreventExtensions,
		),
		("isExtensible", intrinsic::Builtin::ObjectIsExtensible),
		("seal", intrinsic::Builtin::ObjectSeal),
		("freeze", intrinsic::Builtin::ObjectFreeze),
		("isSealed", intrinsic::Builtin::ObjectIsSealed),
		("isFrozen", intrinsic::Builtin::ObjectIsFrozen),
		(
			"getOwnPropertyDescriptor",
			intrinsic::Builtin::ObjectGetOwnPropertyDescriptor,
		),
		(
			"getOwnPropertyDescriptors",
			intrinsic::Builtin::ObjectGetOwnPropertyDescriptors,
		),
	] {
		add_intrinsic_property(
			heap,
			constructor,
			name,
			intrinsic::callable_value(builtin),
			WRITABLE | CONFIGURABLE,
		)?;
	}
	publish_builtin(heap, constructor)?;
	Ok(constructor)
}

fn string_prototype_slots(heap: &Heap<'_>) -> u32 {
	let iterator_slots =
		crate::symbol::well_known_slots(heap, crate::symbol::ITERATOR);
	match heap.get(heap.realm()) {
		None => {
			OBJECT_PROTOTYPE_SLOTS + STRING_PROTOTYPE_SLOTS + iterator_slots
		}
		Some(realm) if realm.edges[STRING_PROTOTYPE] == Id::NONE => {
			STRING_PROTOTYPE_SLOTS + iterator_slots
		}
		Some(_) => 0,
	}
}

pub(crate) fn string_wrapper_slots(heap: &Heap<'_>) -> u32 {
	1 + string_prototype_slots(heap)
}

pub(crate) fn string_prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let slots = string_prototype_slots(heap);
	if slots == 0 {
		return Ok(heap.read(heap.realm()).edges[STRING_PROTOTYPE]);
	}
	heap.require(slots)?;
	let parent = object_prototype(heap)?;
	let mut prototype = Record::new(Kind::Object);
	prototype.data[BOXED] = BOXED_STRING;
	prototype.edges[PROTOTYPE] = parent;
	prototype.edges[BOXED_TEXT] = crate::text::ascii(heap, "")?;
	let prototype = heap.allocate(prototype)?;
	let mut cursor = syntax::store_source(heap, STRING_NAMES, 0)?;
	let mut offset = 0;
	for &(name, builtin) in STRING_METHODS {
		let key = Name {
			cursor,
			offset,
			length: name.len() as u32,
		};
		set_data_property(
			heap,
			prototype,
			Id::NONE,
			key,
			intrinsic::callable_value(builtin),
			WRITABLE | CONFIGURABLE,
		)?;
		for _ in 0..name.len() {
			(_, cursor, offset) = syntax::read_source(heap, cursor, offset);
		}
	}
	let key = crate::symbol::well_known(heap, crate::symbol::ITERATOR)?;
	set_data_property(
		heap,
		prototype,
		Id::NONE,
		PropertyKey::Symbol(key),
		intrinsic::callable_value(intrinsic::Builtin::StringIterator),
		WRITABLE | CONFIGURABLE,
	)?;
	let realm_id = heap.realm();
	let mut realm = heap.read(realm_id);
	realm.edges[STRING_PROTOTYPE] = prototype;
	heap.write(realm_id, realm);
	Ok(prototype)
}

pub(crate) fn string_constructor(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	let existing = find_builtin(heap, intrinsic::Builtin::String, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function = function_prototype_intrinsic(heap)?;
	let prototype = string_prototype(heap)?;
	heap.require(builtin_slots(heap) + 32)?;
	let constructor = allocate_builtin(
		heap,
		intrinsic::Builtin::String,
		0,
		function,
		prototype,
	)?;
	define_constructor_metadata(heap, constructor, prototype, "String", 1.0)?;
	for (name, builtin) in [
		("raw", intrinsic::Builtin::StringRaw),
		("fromCharCode", intrinsic::Builtin::StringFromCharCode),
		("fromCodePoint", intrinsic::Builtin::StringFromCodePoint),
	] {
		add_intrinsic_property(
			heap,
			constructor,
			name,
			intrinsic::callable_value(builtin),
			WRITABLE | CONFIGURABLE,
		)?;
	}
	publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn function_prototype_slots(heap: &Heap<'_>) -> u32 {
	if heap.get(heap.realm()).is_some_and(|realm| {
		realm.edges[FUNCTION_PROTOTYPE_INTRINSIC] != Id::NONE
	}) {
		0
	} else {
		FUNCTION_PROTOTYPE_SLOTS
			+ crate::symbol::well_known_slots(heap, crate::symbol::HAS_INSTANCE)
			+ OBJECT_PROTOTYPE_SLOTS * u32::from(heap.realm() == Id::NONE)
			+ builtin_slots(heap)
	}
}

pub(crate) fn function_prototype_intrinsic(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	if let Some(realm) = heap.get(heap.realm())
		&& realm.edges[FUNCTION_PROTOTYPE_INTRINSIC] != Id::NONE
	{
		return Ok(realm.edges[FUNCTION_PROTOTYPE_INTRINSIC]);
	}
	heap.require(function_prototype_slots(heap))?;
	object_prototype(heap)?;
	let mut entry = Record::new(Kind::Instruction);
	entry.data[0] = crate::compiler::Op::ReturnUndefined as u8;
	let entry = heap.allocate(entry)?;
	let prototype =
		lexical::closure(heap, entry, Id::NONE, false, None, true)?.edges[1];
	let mut function = heap.read(prototype);
	function.data[lexical::FUNCTION_INTRINSIC] = 1;
	heap.write(prototype, function);
	let name = crate::text::operand(crate::text::ascii(heap, "")?);
	add_intrinsic_property(heap, prototype, "name", name, CONFIGURABLE)?;
	let constructor = allocate_builtin(
		heap,
		intrinsic::Builtin::Function,
		0,
		prototype,
		prototype,
	)?;
	define_constructor_properties(
		heap,
		constructor,
		prototype,
		"Function",
		1.0,
	)?;
	publish_builtin(heap, constructor)?;
	add_packed_intrinsics(
		heap,
		prototype,
		[
			("call", intrinsic::Builtin::FunctionCall),
			("apply", intrinsic::Builtin::FunctionApply),
			("bind", intrinsic::Builtin::FunctionBind),
			("toString", intrinsic::Builtin::FunctionToString),
		]
		.into_iter()
		.map(|(name, builtin)| (name, intrinsic::callable_value(builtin))),
	)?;
	let has_instance =
		crate::symbol::well_known(heap, crate::symbol::HAS_INSTANCE)?;
	set_data_property(
		heap,
		prototype,
		Id::NONE,
		PropertyKey::Symbol(has_instance),
		intrinsic::callable_value(intrinsic::Builtin::FunctionHasInstance),
		0,
	)?;
	let thrower = heap.allocate(intrinsic::callable_value(
		intrinsic::Builtin::ThrowTypeError,
	))?;
	let mut pair = Record::new(Kind::Accessor);
	pair.edges[0] = thrower;
	pair.edges[1] = thrower;
	let pair = heap.allocate(pair)?;
	for name in ["caller", "arguments"] {
		let key = Name {
			cursor: syntax::store_source(heap, name, 0)?,
			offset: 0,
			length: name.len() as u32,
		};
		set_accessor_property(
			heap,
			prototype,
			Id::NONE,
			key,
			pair,
			CONFIGURABLE,
		)?;
	}
	let realm_id = heap.realm();
	let mut realm = heap.read(realm_id);
	realm.edges[FUNCTION_PROTOTYPE_INTRINSIC] = prototype;
	heap.write(realm_id, realm);
	Ok(prototype)
}

pub(crate) fn function_constructor(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	function_prototype_intrinsic(heap)?;
	Ok(find_builtin(heap, intrinsic::Builtin::Function, 0))
}

pub(crate) fn async_function_constructor(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	use crate::intrinsic::Builtin;
	let cached = find_builtin(heap, Builtin::AsyncFunction, 0);
	if cached != Id::NONE {
		return Ok(cached);
	}
	let parent = function_prototype_intrinsic(heap)?;
	let function = function_constructor(heap)?;
	let tag = crate::symbol::well_known(heap, crate::symbol::TO_STRING_TAG)?;
	heap.require(15)?;
	let prototype = with_prototype(heap, parent)?;
	let constructor =
		allocate_builtin(heap, Builtin::AsyncFunction, 0, function, prototype)?;
	define_constructor_metadata(
		heap,
		constructor,
		prototype,
		"AsyncFunction",
		1.0,
	)?;
	add_intrinsic_property(
		heap,
		prototype,
		"constructor",
		from_id(heap, constructor).unwrap(),
		CONFIGURABLE,
	)?;
	let value =
		crate::text::operand(crate::text::ascii(heap, "AsyncFunction")?);
	set_data_property(
		heap,
		prototype,
		Id::NONE,
		PropertyKey::Symbol(tag),
		value,
		CONFIGURABLE,
	)?;
	publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn array_prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	use crate::intrinsic::Builtin;

	const METHODS: &[(&str, Builtin)] = &[
		("constructor", Builtin::Array),
		("reverse", Builtin::ArrayReverse),
		("toReversed", Builtin::ArrayToReversed),
		("with", Builtin::ArrayWith),
		("toSpliced", Builtin::ArrayToSpliced),
		("splice", Builtin::ArraySplice),
		("shift", Builtin::ArrayShift),
		("unshift", Builtin::ArrayUnshift),
		("sort", Builtin::ArraySort),
		("toSorted", Builtin::ArrayToSorted),
		("flat", Builtin::ArrayFlat),
		("flatMap", Builtin::ArrayFlatMap),
		("join", Builtin::ArrayJoin),
		("toString", Builtin::ArrayToString),
		("toLocaleString", Builtin::ArrayToLocaleString),
		("pop", Builtin::ArrayPop),
		("push", Builtin::ArrayPush),
		("entries", Builtin::ArrayEntries),
		("keys", Builtin::ArrayKeys),
		("values", Builtin::ArrayValues),
		("every", Builtin::ArrayEvery),
		("some", Builtin::ArraySome),
		("forEach", Builtin::ArrayForEach),
		("reduce", Builtin::ArrayReduce),
		("reduceRight", Builtin::ArrayReduceRight),
		("includes", Builtin::ArrayIncludes),
		("indexOf", Builtin::ArrayIndexOf),
		("lastIndexOf", Builtin::ArrayLastIndexOf),
		("find", Builtin::ArrayFind),
		("findIndex", Builtin::ArrayFindIndex),
		("findLast", Builtin::ArrayFindLast),
		("findLastIndex", Builtin::ArrayFindLastIndex),
		("at", Builtin::ArrayAt),
		("concat", Builtin::ArrayConcat),
		("slice", Builtin::ArraySlice),
		("map", Builtin::ArrayMap),
		("filter", Builtin::ArrayFilter),
		("fill", Builtin::ArrayFill),
		("copyWithin", Builtin::ArrayCopyWithin),
	];
	let existing = extra_intrinsic(heap, ARRAY_PROTOTYPE);
	if existing != Id::NONE {
		return Ok(existing);
	}
	heap.require(
		2 + packed_intrinsic_slots(METHODS.iter().map(|&(name, _)| name))
			+ crate::symbol::well_known_slots(heap, crate::symbol::ITERATOR)
			+ OBJECT_PROTOTYPE_SLOTS * u32::from(heap.realm() == Id::NONE)
			+ u32::from(realm_extras(heap) == Id::NONE),
	)?;
	object_prototype(heap)?;
	let prototype = crate::array::allocate(heap, 0)?;
	let mut array = heap.read(prototype);
	array.data[crate::array::ARRAY_INTRINSIC] = 1;
	heap.write(prototype, array);
	add_packed_intrinsics(
		heap,
		prototype,
		METHODS
			.iter()
			.map(|&(name, builtin)| (name, intrinsic::callable_value(builtin))),
	)?;
	let key = crate::symbol::well_known(heap, crate::symbol::ITERATOR)?;
	set_data_property(
		heap,
		prototype,
		Id::NONE,
		PropertyKey::Symbol(key),
		intrinsic::callable_value(intrinsic::Builtin::ArrayValues),
		WRITABLE | CONFIGURABLE,
	)?;
	set_extra_intrinsic(heap, ARRAY_PROTOTYPE, prototype)?;
	Ok(prototype)
}

pub(crate) fn ensure_array_unscopables(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<(), MemoryError> {
	let Some(record) = heap.get(id) else {
		return Ok(());
	};
	if record.kind != Kind::Array
		|| record.data[crate::array::ARRAY_INTRINSIC] == 0
		|| crate::array::unscopables_ready(record)
		|| extra_intrinsic(heap, ARRAY_PROTOTYPE) != id
	{
		return Ok(());
	}
	let symbol = crate::symbol::well_known(heap, crate::symbol::UNSCOPABLES)?;
	heap.require(32)?;
	let unscopables = array_unscopables(heap)?;
	set_data_property(
		heap,
		id,
		Id::NONE,
		PropertyKey::Symbol(symbol),
		unscopables,
		CONFIGURABLE,
	)?;
	crate::array::mark_unscopables_ready(heap, id);
	Ok(())
}

fn array_unscopables(heap: &mut Heap<'_>) -> Result<Record, MemoryError> {
	const NAMES: &[&str] = &[
		"copyWithin",
		"entries",
		"fill",
		"find",
		"findIndex",
		"findLast",
		"findLastIndex",
		"flat",
		"flatMap",
		"includes",
		"keys",
		"values",
		"toReversed",
		"toSorted",
		"toSpliced",
	];
	let object = with_prototype(heap, Id::NONE)?;
	let mut value = Record::new(Kind::Operand);
	Value::Boolean(true).encode(&mut value);
	add_packed_intrinsics_with_flags(
		heap,
		object,
		NAMES.iter().map(|&name| (name, value)),
		DATA_ATTRIBUTES,
	)?;
	Ok(ordinary(object))
}

pub(crate) fn array_constructor(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	let existing = find_builtin(heap, intrinsic::Builtin::Array, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function = function_prototype_intrinsic(heap)?;
	let prototype = array_prototype(heap)?;
	heap.require(builtin_slots(heap) + 32)?;
	let constructor = allocate_builtin(
		heap,
		intrinsic::Builtin::Array,
		0,
		function,
		prototype,
	)?;
	define_constructor_metadata(heap, constructor, prototype, "Array", 1.0)?;
	for (name, builtin) in [
		("isArray", intrinsic::Builtin::IsArray),
		("from", intrinsic::Builtin::ArrayFrom),
		("of", intrinsic::Builtin::ArrayOf),
	] {
		add_intrinsic_property(
			heap,
			constructor,
			name,
			intrinsic::callable_value(builtin),
			WRITABLE | CONFIGURABLE,
		)?;
	}
	add_species_getter(heap, constructor)?;
	publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn promise_prototype(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	let existing = extra_intrinsic(heap, PROMISE_PROTOTYPE);
	if existing != Id::NONE {
		return Ok(existing);
	}
	heap.require(
		PROMISE_PROTOTYPE_SLOTS
			+ crate::symbol::well_known_slots(
				heap,
				crate::symbol::TO_STRING_TAG,
			)
			+ OBJECT_PROTOTYPE_SLOTS * u32::from(heap.realm() == Id::NONE)
			+ u32::from(realm_extras(heap) == Id::NONE),
	)?;
	let parent = object_prototype(heap)?;
	let prototype = with_prototype(heap, parent)?;
	for (name, value) in [
		("constructor", intrinsic::promise_constructor()),
		(
			"then",
			intrinsic::callable_value(intrinsic::Builtin::PromiseThen),
		),
		(
			"catch",
			intrinsic::callable_value(intrinsic::Builtin::PromiseCatch),
		),
		(
			"finally",
			intrinsic::callable_value(intrinsic::Builtin::PromiseFinally),
		),
	] {
		add_intrinsic_property(
			heap,
			prototype,
			name,
			value,
			WRITABLE | CONFIGURABLE,
		)?;
	}
	let symbol = crate::symbol::well_known(heap, crate::symbol::TO_STRING_TAG)?;
	let tag = crate::text::operand(crate::text::ascii(heap, "Promise")?);
	set_data_property(
		heap,
		prototype,
		Id::NONE,
		PropertyKey::Symbol(symbol),
		tag,
		CONFIGURABLE,
	)?;
	set_extra_intrinsic(heap, PROMISE_PROTOTYPE, prototype)?;
	Ok(prototype)
}

pub(crate) fn promise_constructor(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	use crate::intrinsic::Builtin;
	let existing = find_builtin(heap, Builtin::PromiseConstructor, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	const METHODS: &[(&str, Builtin)] = &[
		("all", Builtin::PromiseAll),
		("allSettled", Builtin::PromiseAllSettled),
		("any", Builtin::PromiseAny),
		("race", Builtin::PromiseRace),
		("reject", Builtin::PromiseReject),
		("resolve", Builtin::PromiseResolve),
		("try", Builtin::PromiseTry),
		("withResolvers", Builtin::PromiseWithResolvers),
	];
	let parent = function_prototype_intrinsic(heap)?;
	let prototype = promise_prototype(heap)?;
	heap.require(
		builtin_slots(heap)
			+ 10
			+ packed_intrinsic_slots(METHODS.iter().map(|&(name, _)| name))
			+ crate::symbol::well_known_slots(heap, crate::symbol::SPECIES),
	)?;
	let constructor = allocate_builtin(
		heap,
		Builtin::PromiseConstructor,
		0,
		parent,
		prototype,
	)?;
	define_constructor_metadata(heap, constructor, prototype, "Promise", 1.0)?;
	add_packed_intrinsics(
		heap,
		constructor,
		METHODS
			.iter()
			.map(|&(name, method)| (name, intrinsic::callable_value(method))),
	)?;
	add_species_getter(heap, constructor)?;
	publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn promise_uses_default_species(
	heap: &Heap<'_>,
	promise: Record,
) -> bool {
	use crate::intrinsic::Builtin;
	if first_property(promise) != Id::NONE
		|| crate::promise::prototype_override(promise).is_some()
	{
		return false;
	}
	let prototype = extra_intrinsic(heap, PROMISE_PROTOTYPE);
	if let Some(prototype) = heap.get(prototype)
		&& !heap.get(first_property(prototype)).is_some_and(|property| {
			property_key(property).matches(heap, b"constructor")
				&& accessor(property).is_none()
				&& intrinsic::is_promise_constructor(operand(property))
		}) {
		return false;
	}
	let constructor = find_builtin(heap, Builtin::PromiseConstructor, 0);
	let Some(constructor) = heap.get(constructor) else {
		return true;
	};
	let Some(head) = heap.get(first_property(constructor)) else {
		return false;
	};
	let species = heap.get(head.edges[LAST_PROPERTY]).unwrap_or(head);
	property_key(species).is_well_known(heap, crate::symbol::SPECIES)
		&& accessor(species)
			.and_then(|pair| accessor_method(heap, pair, false))
			.and_then(Builtin::from_operand)
			== Some(Builtin::Species)
}

fn realm_extras(heap: &Heap<'_>) -> Id {
	heap.get(heap.realm())
		.map_or(Id::NONE, |realm| realm.edges[REALM_EXTRAS])
}

pub(crate) fn data_view_prototype(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	use crate::data_view::{METHODS, Operation, method_operand};
	let existing = extra_intrinsic(heap, DATA_VIEW_PROTOTYPE);
	if existing != Id::NONE {
		return Ok(existing);
	}
	heap.require(
		DATA_VIEW_PROTOTYPE_SLOTS
			+ crate::symbol::well_known_slots(
				heap,
				crate::symbol::TO_STRING_TAG,
			)
			+ OBJECT_PROTOTYPE_SLOTS * u32::from(heap.realm() == Id::NONE)
			+ u32::from(realm_extras(heap) == Id::NONE),
	)?;
	let parent = object_prototype(heap)?;
	let prototype = with_prototype(heap, parent)?;
	add_intrinsic_property(
		heap,
		prototype,
		"constructor",
		intrinsic::callable_value(intrinsic::Builtin::DataView),
		WRITABLE | CONFIGURABLE,
	)?;
	for (method, &(name, operation)) in METHODS.iter().enumerate() {
		let value = method_operand(method as u8);
		if matches!(
			operation,
			Operation::Get(_)
				| Operation::Set(_)
				| Operation::GetBigInt(_)
				| Operation::SetBigInt
		) {
			add_intrinsic_property(
				heap,
				prototype,
				name,
				value,
				WRITABLE | CONFIGURABLE,
			)?;
		} else {
			add_intrinsic_getter(heap, prototype, name, value)?;
		}
	}
	let tag = crate::symbol::well_known(heap, crate::symbol::TO_STRING_TAG)?;
	let value = crate::text::operand(crate::text::ascii(heap, "DataView")?);
	set_data_property(
		heap,
		prototype,
		Id::NONE,
		PropertyKey::Symbol(tag),
		value,
		CONFIGURABLE,
	)?;
	set_extra_intrinsic(heap, DATA_VIEW_PROTOTYPE, prototype)?;
	Ok(prototype)
}

pub(crate) fn data_view_constructor(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	let existing = find_builtin(heap, intrinsic::Builtin::DataView, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function = function_prototype_intrinsic(heap)?;
	let prototype = data_view_prototype(heap)?;
	heap.require(builtin_slots(heap) + 24)?;
	let constructor = allocate_builtin(
		heap,
		intrinsic::Builtin::DataView,
		0,
		function,
		prototype,
	)?;
	define_constructor_metadata(heap, constructor, prototype, "DataView", 1.0)?;
	publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn array_buffer_prototype(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	let existing = extra_intrinsic(heap, ARRAY_BUFFER_PROTOTYPE);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let constructor = array_buffer_constructor(heap)?;
	Ok(builtin_instance_prototype(heap, constructor))
}

pub(crate) fn array_buffer_constructor(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	use intrinsic::Builtin;
	let existing = find_builtin(heap, Builtin::ArrayBuffer, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function_parent = function_prototype_intrinsic(heap)?;
	heap.require(
		ARRAY_BUFFER_PROTOTYPE_SLOTS
			+ 13
			+ builtin_slots(heap)
			+ crate::symbol::well_known_slots(
				heap,
				crate::symbol::TO_STRING_TAG,
			)
			+ crate::symbol::well_known_slots(heap, crate::symbol::SPECIES),
	)?;
	let parent = object_prototype(heap)?;
	let prototype = with_prototype(heap, parent)?;
	let constructor = allocate_builtin(
		heap,
		Builtin::ArrayBuffer,
		0,
		function_parent,
		prototype,
	)?;
	define_constructor_properties(
		heap,
		constructor,
		prototype,
		"ArrayBuffer",
		1.0,
	)?;
	add_intrinsic_property(
		heap,
		constructor,
		"isView",
		intrinsic::callable_value(Builtin::ArrayBufferIsView),
		WRITABLE | CONFIGURABLE,
	)?;
	add_species_getter(heap, constructor)?;
	for (accessor, &(name, _)) in crate::buffer::ACCESSORS.iter().enumerate() {
		let mut getter =
			intrinsic::callable_value(intrinsic::Builtin::ArrayBufferGetter);
		getter.data[3] = accessor as u8;
		add_intrinsic_getter(heap, prototype, name, getter)?;
	}
	for (name, builtin) in [
		("resize", intrinsic::Builtin::ArrayBufferResize),
		("slice", intrinsic::Builtin::ArrayBufferSlice),
		("transfer", intrinsic::Builtin::ArrayBufferTransfer),
		(
			"transferToFixedLength",
			intrinsic::Builtin::ArrayBufferTransferToFixed,
		),
	] {
		add_intrinsic_property(
			heap,
			prototype,
			name,
			intrinsic::callable_value(builtin),
			WRITABLE | CONFIGURABLE,
		)?;
	}
	let tag = crate::symbol::well_known(heap, crate::symbol::TO_STRING_TAG)?;
	let value = crate::text::operand(crate::text::ascii(heap, "ArrayBuffer")?);
	set_data_property(
		heap,
		prototype,
		Id::NONE,
		PropertyKey::Symbol(tag),
		value,
		CONFIGURABLE,
	)?;
	publish_builtin(heap, constructor)?;
	set_extra_intrinsic(heap, ARRAY_BUFFER_PROTOTYPE, prototype)?;
	Ok(constructor)
}

pub(crate) fn add_intrinsic_getter(
	heap: &mut Heap<'_>,
	owner: Id,
	name: &str,
	getter: Record,
) -> Result<(), MemoryError> {
	let key = Name {
		cursor: syntax::store_source(heap, name, 0)?,
		offset: 0,
		length: name.len() as u32,
	};
	add_intrinsic_accessor(heap, owner, key.into(), getter)
}

pub(crate) fn add_intrinsic_accessor(
	heap: &mut Heap<'_>,
	owner: Id,
	key: PropertyKey,
	getter: Record,
) -> Result<(), MemoryError> {
	define_accessor_method(
		heap,
		owner,
		Id::NONE,
		key,
		getter,
		false,
		CONFIGURABLE,
	)
}

fn extra_intrinsic(heap: &Heap<'_>, index: usize) -> Id {
	heap.get(realm_extras(heap))
		.map_or(Id::NONE, |extras| extras.edges[index])
}

fn set_extra_intrinsic(
	heap: &mut Heap<'_>,
	index: usize,
	prototype: Id,
) -> Result<(), MemoryError> {
	let extras = realm_extras(heap);
	if extras == Id::NONE {
		let mut record = Record::new(Kind::RealmExtras);
		record.edges[index] = prototype;
		let id = heap.allocate(record)?;
		let mut realm = heap.read(heap.realm());
		realm.edges[REALM_EXTRAS] = id;
		heap.write(heap.realm(), realm);
	} else {
		let mut record = heap.read(extras);
		record.edges[index] = prototype;
		heap.write(extras, record);
	}
	Ok(())
}

pub(crate) fn add_intrinsic_property(
	heap: &mut Heap<'_>,
	owner: Id,
	name: &str,
	value: Record,
	attributes: u8,
) -> Result<(), MemoryError> {
	let key = Name {
		cursor: syntax::store_source(heap, name, 0)?,
		offset: 0,
		length: name.len() as u32,
	};
	set_data_property(heap, owner, Id::NONE, key, value, attributes)
}

pub(crate) fn packed_intrinsic_slots(
	names: impl Iterator<Item = &'static str>,
) -> u32 {
	let (count, bytes) = names.fold((0, 0), |(count, bytes), name| {
		(count + 1, bytes + name.len())
	});
	count + bytes.div_ceil(syntax::CHUNK_BYTES) as u32
}

pub(crate) fn add_packed_intrinsics(
	heap: &mut Heap<'_>,
	owner: Id,
	methods: impl Iterator<Item = (&'static str, Record)> + Clone,
) -> Result<(), MemoryError> {
	add_packed_intrinsics_with_flags(
		heap,
		owner,
		methods,
		WRITABLE | CONFIGURABLE,
	)
}

pub(crate) fn add_packed_intrinsics_with_flags(
	heap: &mut Heap<'_>,
	owner: Id,
	methods: impl Iterator<Item = (&'static str, Record)> + Clone,
	flags: u8,
) -> Result<(), MemoryError> {
	let mut names = [0; 512];
	let mut length = 0;
	for (name, _) in methods.clone() {
		let end = length + name.len();
		names[length..end].copy_from_slice(name.as_bytes());
		length = end;
	}
	let names = core::str::from_utf8(&names[..length]).unwrap();
	let mut cursor = syntax::store_source(heap, names, 0)?;
	let mut offset = 0;
	for (name, value) in methods {
		let key = Name {
			cursor,
			offset,
			length: name.len() as u32,
		};
		set_data_property(heap, owner, Id::NONE, key, value, flags)?;
		for _ in 0..name.len() {
			(_, cursor, offset) = syntax::read_source(heap, cursor, offset);
		}
	}
	Ok(())
}

pub(crate) fn define_constructor_properties(
	heap: &mut Heap<'_>,
	constructor: Id,
	prototype: Id,
	name: &str,
	length: f64,
) -> Result<(), MemoryError> {
	define_constructor_metadata(heap, constructor, prototype, name, length)?;
	add_intrinsic_property(
		heap,
		prototype,
		"constructor",
		from_id(heap, constructor).unwrap(),
		WRITABLE | CONFIGURABLE,
	)
}

pub(crate) fn define_constructor_metadata(
	heap: &mut Heap<'_>,
	constructor: Id,
	prototype: Id,
	name: &str,
	length: f64,
) -> Result<(), MemoryError> {
	let mut arity = Record::new(Kind::Operand);
	Value::Number(length).encode(&mut arity);
	add_intrinsic_property(heap, constructor, "length", arity, CONFIGURABLE)?;
	let name = crate::text::operand(crate::text::ascii(heap, name)?);
	add_intrinsic_property(heap, constructor, "name", name, CONFIGURABLE)?;
	let value = from_id(heap, prototype).unwrap();
	add_intrinsic_property(heap, constructor, "prototype", value, 0)
}

pub(crate) fn add_species_getter(
	heap: &mut Heap<'_>,
	constructor: Id,
) -> Result<(), MemoryError> {
	let species = crate::symbol::well_known(heap, crate::symbol::SPECIES)?;
	let mut getter = intrinsic::callable_value(intrinsic::Builtin::Species);
	getter.data[3] = heap.read(constructor).data[BUILTIN_CODE];
	add_intrinsic_accessor(
		heap,
		constructor,
		PropertyKey::Symbol(species),
		getter,
	)
}

pub(crate) fn backed_builtin(value: Record) -> bool {
	value.edges[1] != Id::NONE
		&& intrinsic::Builtin::from_operand(value)
			.is_some_and(|builtin| builtin != intrinsic::Builtin::BoundFunction)
}

fn builtin_code(record: Record) -> Option<intrinsic::Builtin> {
	intrinsic::Builtin::decode(u16::from_le_bytes(
		record.data[BUILTIN_CODE..BUILTIN_CODE + 2]
			.try_into()
			.unwrap(),
	))
}

pub(crate) fn find_builtin(
	heap: &Heap<'_>,
	builtin: intrinsic::Builtin,
	variant: u8,
) -> Id {
	let mut next = builtin_registry_entry(heap, BUILTIN_OBJECTS);
	while let Some(record) = heap.get(next) {
		if builtin_code(record) == Some(builtin)
			&& record.data[BUILTIN_VARIANT] == variant
		{
			return next;
		}
		next = record.edges[BUILTIN_NEXT];
	}
	Id::NONE
}

pub(crate) fn builtin_slots(heap: &Heap<'_>) -> u32 {
	1 + u32::from(realm_extras(heap) == Id::NONE)
		+ u32::from(extra_intrinsic(heap, BUILTIN_REGISTRY) == Id::NONE)
}

pub(crate) fn builtin_registry_entry(heap: &Heap<'_>, index: usize) -> Id {
	heap.get(extra_intrinsic(heap, BUILTIN_REGISTRY))
		.map_or(Id::NONE, |registry| registry.edges[index])
}

pub(crate) fn closure_name_key(
	heap: &mut Heap<'_>,
) -> Result<Name, MemoryError> {
	let id = extra_intrinsic(heap, BUILTIN_REGISTRY);
	let registry = heap.get(id);
	let cursor = match registry {
		Some(record) if record.edges[CLOSURE_NAME_KEY] != Id::NONE => {
			record.edges[CLOSURE_NAME_KEY]
		}
		_ => {
			let cursor = syntax::store_source(heap, "name", 1)?;
			if let Some(mut record) = registry {
				record.edges[CLOSURE_NAME_KEY] = cursor;
				heap.write(id, record);
			}
			cursor
		}
	};
	Ok(Name {
		cursor,
		offset: 0,
		length: 4,
	})
}

pub(crate) fn set_builtin_registry_entry(
	heap: &mut Heap<'_>,
	index: usize,
	value: Id,
) -> Result<(), MemoryError> {
	let id = extra_intrinsic(heap, BUILTIN_REGISTRY);
	if let Some(mut record) = heap.get(id) {
		record.edges[index] = value;
		heap.write(id, record);
		return Ok(());
	}
	heap.require(1 + u32::from(realm_extras(heap) == Id::NONE))?;
	let mut record = Record::new(Kind::BuiltinRegistry);
	record.edges[index] = value;
	let id = heap.allocate(record)?;
	set_extra_intrinsic(heap, BUILTIN_REGISTRY, id)
}

pub(crate) fn allocate_builtin(
	heap: &mut Heap<'_>,
	builtin: intrinsic::Builtin,
	variant: u8,
	prototype: Id,
	instance_prototype: Id,
) -> Result<Id, MemoryError> {
	let mut record = Record::new(Kind::BuiltinObject);
	record.data[BUILTIN_CODE..BUILTIN_CODE + 2]
		.copy_from_slice(&(builtin as u16).to_le_bytes());
	record.data[BUILTIN_VARIANT] = variant;
	record.edges[PROTOTYPE] = prototype;
	record.edges[BUILTIN_INSTANCE] = instance_prototype;
	heap.allocate(record)
}

pub(crate) fn allocate_builtin_closure(
	heap: &mut Heap<'_>,
	builtin: intrinsic::Builtin,
	prototype: Id,
	context: Id,
) -> Result<Record, MemoryError> {
	let id = allocate_builtin(heap, builtin, 0, prototype, Id::NONE)?;
	let mut record = heap.read(id);
	record.edges[INTERNAL] = context;
	record.data[BUILTIN_LAZY_METADATA] = 1;
	heap.write(id, record);
	Ok(from_id(heap, id).unwrap())
}

pub(crate) fn materialize_builtin_closure(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<(), MemoryError> {
	let record = heap.read(id);
	if record.data[BUILTIN_LAZY_METADATA] == 0 {
		return Ok(());
	}
	let (name, length) = builtin_code(record).unwrap().signature(0).unwrap();
	heap.require(5)?;
	let mut arity = Record::new(Kind::Operand);
	Value::Number(length).encode(&mut arity);
	add_intrinsic_property(heap, id, "length", arity, CONFIGURABLE)?;
	let name = crate::text::operand(crate::text::ascii(heap, name)?);
	add_intrinsic_property(heap, id, "name", name, CONFIGURABLE)?;
	let mut record = heap.read(id);
	record.data[BUILTIN_LAZY_METADATA] = 0;
	heap.write(id, record);
	Ok(())
}

pub(crate) fn publish_builtin(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<(), MemoryError> {
	let mut record = heap.read(id);
	record.edges[BUILTIN_NEXT] = builtin_registry_entry(heap, BUILTIN_OBJECTS);
	heap.write(id, record);
	set_builtin_registry_entry(heap, BUILTIN_OBJECTS, id)
}

pub(crate) fn builtin_method(
	heap: &mut Heap<'_>,
	builtin: intrinsic::Builtin,
	variant: u8,
	name: &str,
	length: f64,
) -> Result<Id, MemoryError> {
	let existing = find_builtin(heap, builtin, variant);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let prototype = function_prototype_intrinsic(heap)?;
	let name_chunks = name.len().div_ceil(syntax::CHUNK_BYTES) as u32;
	heap.require(5 + name_chunks + builtin_slots(heap))?;
	let method = allocate_builtin(heap, builtin, variant, prototype, Id::NONE)?;
	let mut arity = Record::new(Kind::Operand);
	Value::Number(length).encode(&mut arity);
	add_intrinsic_property(heap, method, "length", arity, CONFIGURABLE)?;
	let name = crate::text::operand(crate::text::ascii(heap, name)?);
	add_intrinsic_property(heap, method, "name", name, CONFIGURABLE)?;
	publish_builtin(heap, method)?;
	Ok(method)
}

pub(crate) fn builtin_instance_prototype(
	heap: &Heap<'_>,
	constructor: Id,
) -> Id {
	heap.read(constructor).edges[BUILTIN_INSTANCE]
}

pub(crate) fn existing_global(heap: &Heap<'_>) -> Id {
	heap.get(heap.realm())
		.map_or(Id::NONE, |realm| realm.edges[GLOBAL_OBJECT])
}

const GLOBAL_NAMES: &[(&str, u8)] = &[
	("Math", WRITABLE | CONFIGURABLE),
	("Date", WRITABLE | CONFIGURABLE),
	("Iterator", WRITABLE | CONFIGURABLE),
	("Promise", WRITABLE | CONFIGURABLE),
	("Proxy", WRITABLE | CONFIGURABLE),
	("JSON", WRITABLE | CONFIGURABLE),
	("Reflect", WRITABLE | CONFIGURABLE),
	("eval", WRITABLE | CONFIGURABLE),
	("Function", WRITABLE | CONFIGURABLE),
	("WeakRef", WRITABLE | CONFIGURABLE),
	("FinalizationRegistry", WRITABLE | CONFIGURABLE),
	("Array", WRITABLE | CONFIGURABLE),
	("Object", WRITABLE | CONFIGURABLE),
	("Number", WRITABLE | CONFIGURABLE),
	("String", WRITABLE | CONFIGURABLE),
	("Boolean", WRITABLE | CONFIGURABLE),
	("BigInt", WRITABLE | CONFIGURABLE),
	("RegExp", WRITABLE | CONFIGURABLE),
	("Map", WRITABLE | CONFIGURABLE),
	("Set", WRITABLE | CONFIGURABLE),
	("WeakMap", WRITABLE | CONFIGURABLE),
	("WeakSet", WRITABLE | CONFIGURABLE),
	("DataView", WRITABLE | CONFIGURABLE),
	("Symbol", WRITABLE | CONFIGURABLE),
	("parseFloat", WRITABLE | CONFIGURABLE),
	("parseInt", WRITABLE | CONFIGURABLE),
	("isFinite", WRITABLE | CONFIGURABLE),
	("isNaN", WRITABLE | CONFIGURABLE),
	("encodeURI", WRITABLE | CONFIGURABLE),
	("encodeURIComponent", WRITABLE | CONFIGURABLE),
	("decodeURI", WRITABLE | CONFIGURABLE),
	("decodeURIComponent", WRITABLE | CONFIGURABLE),
	("undefined", 0),
	("Infinity", 0),
	("NaN", 0),
	("ArrayBuffer", WRITABLE | CONFIGURABLE),
	("Error", WRITABLE | CONFIGURABLE),
	("EvalError", WRITABLE | CONFIGURABLE),
	("RangeError", WRITABLE | CONFIGURABLE),
	("ReferenceError", WRITABLE | CONFIGURABLE),
	("SyntaxError", WRITABLE | CONFIGURABLE),
	("TypeError", WRITABLE | CONFIGURABLE),
	("URIError", WRITABLE | CONFIGURABLE),
	("AggregateError", WRITABLE | CONFIGURABLE),
	("Uint8Array", WRITABLE | CONFIGURABLE),
	("Uint8ClampedArray", WRITABLE | CONFIGURABLE),
	("Int8Array", WRITABLE | CONFIGURABLE),
	("Uint16Array", WRITABLE | CONFIGURABLE),
	("Int16Array", WRITABLE | CONFIGURABLE),
	("Uint32Array", WRITABLE | CONFIGURABLE),
	("Int32Array", WRITABLE | CONFIGURABLE),
	("Float32Array", WRITABLE | CONFIGURABLE),
	("Float64Array", WRITABLE | CONFIGURABLE),
	("Float16Array", WRITABLE | CONFIGURABLE),
	("BigInt64Array", WRITABLE | CONFIGURABLE),
	("BigUint64Array", WRITABLE | CONFIGURABLE),
];
const GLOBAL_NAME_BYTES: usize = {
	let mut index = 0;
	let mut length = 0;
	while index < GLOBAL_NAMES.len() {
		length += GLOBAL_NAMES[index].0.len();
		index += 1;
	}
	length
};
const GLOBAL_NAMES_BYTES: [u8; GLOBAL_NAME_BYTES] = {
	let mut names = [0; GLOBAL_NAME_BYTES];
	let mut offset = 0;
	let mut index = 0;
	while index < GLOBAL_NAMES.len() {
		let name = GLOBAL_NAMES[index].0.as_bytes();
		let mut byte = 0;
		while byte < name.len() {
			names[offset] = name[byte];
			byte += 1;
			offset += 1;
		}
		index += 1;
	}
	names
};
const GLOBAL_NAMES_TEXT: &str = match core::str::from_utf8(&GLOBAL_NAMES_BYTES)
{
	Ok(names) => names,
	Err(_) => unreachable!(),
};
const GLOBAL_NAME_CHUNKS: u32 =
	GLOBAL_NAME_BYTES.div_ceil(syntax::CHUNK_BYTES) as u32;

pub(crate) fn global_object(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let global = existing_global(heap);
	if global != Id::NONE {
		return Ok(global);
	}
	heap.require(
		(if heap.realm() == Id::NONE {
			OBJECT_PROTOTYPE_SLOTS
		} else {
			0
		}) + 3
			+ GLOBAL_NAME_CHUNKS
			+ GLOBAL_NAMES.len() as u32,
	)?;
	object_prototype(heap)?;
	let global = wrap(heap, None)?;
	let id = global.edges[1];
	add_intrinsic_property(
		heap,
		id,
		"globalThis",
		global,
		WRITABLE | CONFIGURABLE,
	)?;
	let mut cursor = syntax::store_source(heap, GLOBAL_NAMES_TEXT, 0)?;
	let mut offset = 0;
	for &(name, flags) in GLOBAL_NAMES {
		let value = intrinsic::global_name(name.as_bytes()).unwrap();
		let key = Name {
			cursor,
			offset,
			length: name.len() as u32,
		};
		set_data_property(heap, id, Id::NONE, key, value, flags)?;
		for _ in 0..name.len() {
			(_, cursor, offset) = syntax::read_source(heap, cursor, offset);
		}
	}
	let realm_id = heap.realm();
	let mut realm = heap.read(realm_id);
	realm.edges[GLOBAL_OBJECT] = id;
	heap.write(realm_id, realm);
	Ok(id)
}

pub(crate) fn constructor_reference(heap: &Heap<'_>, id: Id) -> Option<Record> {
	let value = heap.get(id)?;
	match value.kind {
		Kind::Function => from_id(heap, id),
		Kind::Operand => Some(value),
		_ => None,
	}
}

pub(crate) fn valid_constructor_reference(heap: &Heap<'_>, id: Id) -> bool {
	constructor_reference(heap, id)
		.is_some_and(|value| intrinsic::constructable(heap, value))
}

pub(crate) fn constructor_prototype(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Record, MemoryError> {
	use intrinsic::Builtin;
	let target = heap.read(id);
	if target.kind == Kind::Function {
		return function_prototype(heap, id);
	}
	let prototype = if backed_builtin(target) {
		builtin_instance_prototype(heap, target.edges[1])
	} else if intrinsic::is_promise_constructor(target) {
		promise_prototype(heap)?
	} else {
		match Builtin::from_operand(target) {
			Some(Builtin::Object) => object_prototype(heap)?,
			Some(Builtin::Array) => array_prototype(heap)?,
			Some(Builtin::String) => string_prototype(heap)?,
			Some(Builtin::Symbol) => crate::symbol::prototype(heap)?,
			Some(Builtin::DataView) => data_view_prototype(heap)?,
			Some(Builtin::ErrorConstructor) => crate::error::prototype(
				heap,
				crate::error::Class::decode(target.data[3]).unwrap(),
			)?,
			_ => Id::NONE,
		}
	};
	Ok(from_id(heap, prototype).unwrap_or_else(|| Record::new(Kind::Operand)))
}

pub(crate) fn function_prototype(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Record, MemoryError> {
	let function = heap.read(id);
	let (storage, slot) = function_prototype_storage(id, function);
	let mut record = heap.read(storage);
	if let Some(prototype) = heap.get(record.edges[slot]) {
		if prototype.kind == Kind::ClassHeritage {
			return Ok(crate::class::instance_prototype(heap, prototype));
		}
		return Ok(prototype);
	}
	if function.data[lexical::GENERATOR_CLOSURE] != 0 {
		let parent = if function.data[0] == 0 {
			crate::generator::instance_prototype(heap)?
		} else {
			crate::async_generator::instance_prototype(heap)?
		};
		heap.require(2)?;
		let prototype = ordinary(with_prototype(heap, parent)?);
		record.edges[slot] = heap.allocate(prototype)?;
		heap.write(storage, record);
		return Ok(prototype);
	}
	heap.require(4)?;
	let prototype = wrap(heap, None)?;
	add_intrinsic_property(
		heap,
		prototype.edges[1],
		"constructor",
		from_id(heap, id).unwrap(),
		WRITABLE | CONFIGURABLE,
	)?;
	record.edges[slot] = heap.allocate(prototype)?;
	heap.write(storage, record);
	Ok(prototype)
}

pub(crate) fn assign_function_prototype(
	heap: &mut Heap<'_>,
	id: Id,
	mut value: Record,
) -> Result<(), MemoryError> {
	let (storage, slot) = function_prototype_storage(id, heap.read(id));
	let mut record = heap.read(storage);
	let prototype = record.edges[slot];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	if prototype == Id::NONE {
		record.edges[slot] = heap.allocate(value)?;
		heap.write(storage, record);
	} else {
		heap.write(prototype, value);
	}
	Ok(())
}

fn function_prototype_storage(id: Id, function: Record) -> (Id, usize) {
	if lexical::generator_method(function) {
		(
			function.edges[lexical::FUNCTION_PROTOTYPE],
			lexical::GENERATOR_METHOD_PROTOTYPE,
		)
	} else {
		(id, lexical::FUNCTION_PROTOTYPE)
	}
}

pub(crate) fn prototype(
	heap: &mut Heap<'_>,
	object: Record,
) -> Result<Id, MemoryError> {
	if object.kind == Kind::ErrorObject {
		return if let Some(parent) = crate::error::prototype_override(object) {
			Ok(parent)
		} else {
			crate::error::prototype(heap, crate::error::class(object))
		};
	}
	if object.kind == Kind::Function
		&& let Some(parent) = class_parent(heap, object)
	{
		return Ok(parent);
	}
	if object.kind == Kind::Promise {
		return if let Some(prototype) =
			crate::promise::prototype_override(object)
		{
			Ok(prototype)
		} else {
			promise_prototype(heap)
		};
	}
	if object.kind == Kind::ArrayBuffer {
		return if let Some(prototype) =
			crate::buffer::prototype_override(object)
		{
			Ok(prototype)
		} else {
			array_buffer_prototype(heap)
		};
	}
	if object.kind == Kind::TypedArray {
		return Ok(crate::buffer::view_prototype(object));
	}
	if object.kind == Kind::Array {
		if let Some(prototype) = crate::array::prototype_override(object) {
			return Ok(prototype);
		}
		return if object.data[crate::array::ARRAY_INTRINSIC] == 0 {
			array_prototype(heap)
		} else {
			object_prototype(heap)
		};
	}
	if object.kind == Kind::Function
		&& object.data[lexical::GENERATOR_CLOSURE] != 0
	{
		return if object.data[0] == 0 {
			crate::generator::function_prototype(heap)
		} else {
			let constructor = crate::async_generator::constructor(heap)?;
			Ok(builtin_instance_prototype(heap, constructor))
		};
	}
	if object.kind == Kind::Function && object.data[0] != 0 {
		let constructor = async_function_constructor(heap)?;
		return Ok(builtin_instance_prototype(heap, constructor));
	}
	if object.kind == Kind::BoundFunction
		|| object.kind == Kind::Function
			&& object.data[lexical::FUNCTION_INTRINSIC] == 0
	{
		return function_prototype_intrinsic(heap);
	}
	let prototype = known_prototype(heap, object);
	if prototype == Id::NONE && object.data[NULL_PROTOTYPE] == 0 {
		return object_prototype(heap);
	}
	Ok(prototype)
}

pub(crate) fn operand_prototype(
	heap: &mut Heap<'_>,
	value: Record,
	box_strings: bool,
) -> Result<Option<Id>, MemoryError> {
	let value = intrinsic::materialize(heap, value)?;
	let parent = if stores_properties(value) {
		prototype(heap, heap.read(value.edges[1]))?
	} else if intrinsic::callable(value) {
		function_prototype_intrinsic(heap)?
	} else {
		match value.data[0] {
			intrinsic::MODULE_NAMESPACE => Id::NONE,
			intrinsic::NAMESPACE => object_prototype(heap)?,
			intrinsic::TEXT if box_strings => string_prototype(heap)?,
			intrinsic::PRIMITIVE
				if box_strings && crate::number::primitive(value).is_some() =>
			{
				crate::number::prototype(heap)?
			}
			intrinsic::PRIMITIVE
				if box_strings
					&& crate::boolean::primitive(value).is_some() =>
			{
				crate::boolean::prototype(heap)?
			}
			intrinsic::SYMBOL if box_strings => crate::symbol::prototype(heap)?,
			intrinsic::BIGINT if box_strings => crate::bigint::prototype(heap)?,
			_ => return Ok(None),
		}
	};
	Ok(Some(parent))
}

pub(crate) fn known_prototype(heap: &Heap<'_>, object: Record) -> Id {
	if object.kind == Kind::ErrorObject {
		return crate::error::known_prototype(heap, object);
	}
	if object.kind == Kind::Function
		&& let Some(parent) = class_parent(heap, object)
	{
		return parent;
	}
	if object.kind == Kind::Array {
		if let Some(prototype) = crate::array::prototype_override(object) {
			return prototype;
		}
		return if object.data[crate::array::ARRAY_INTRINSIC] == 0 {
			extra_intrinsic(heap, ARRAY_PROTOTYPE)
		} else {
			heap.get(heap.realm())
				.map_or(Id::NONE, |realm| realm.edges[0])
		};
	}
	if object.kind == Kind::Promise {
		return crate::promise::prototype_override(object)
			.unwrap_or_else(|| extra_intrinsic(heap, PROMISE_PROTOTYPE));
	}
	if object.kind == Kind::ArrayBuffer {
		return crate::buffer::prototype_override(object)
			.unwrap_or_else(|| extra_intrinsic(heap, ARRAY_BUFFER_PROTOTYPE));
	}
	if object.kind == Kind::TypedArray {
		return crate::buffer::view_prototype(object);
	}
	if matches!(object.kind, Kind::Function | Kind::BoundFunction) {
		if object.kind == Kind::Function
			&& object.data[lexical::GENERATOR_CLOSURE] != 0
		{
			return if object.data[0] == 0 {
				crate::generator::known_function_prototype(heap)
			} else {
				let constructor = find_builtin(
					heap,
					intrinsic::Builtin::AsyncGeneratorFunction,
					0,
				);
				heap.get(constructor)
					.map_or(Id::NONE, |entry| entry.edges[BUILTIN_INSTANCE])
			};
		}
		if object.kind == Kind::Function && object.data[0] != 0 {
			return heap
				.get(find_builtin(heap, intrinsic::Builtin::AsyncFunction, 0))
				.map_or(Id::NONE, |constructor| {
					constructor.edges[BUILTIN_INSTANCE]
				});
		}
		return heap.get(heap.realm()).map_or(Id::NONE, |realm| {
			if object.data[lexical::FUNCTION_INTRINSIC] == 0 {
				realm.edges[FUNCTION_PROTOTYPE_INTRINSIC]
			} else {
				realm.edges[0]
			}
		});
	}
	if matches!(object.kind, Kind::Weak | Kind::Registry) {
		if object.data[NULL_PROTOTYPE] != 0 {
			return Id::NONE;
		}
		let prototype = if object.kind == Kind::Weak {
			object.edges[crate::weak::PROTOTYPE]
		} else {
			object.edges[crate::finalizer::REGISTRY_PROTOTYPE]
		};
		if prototype != Id::NONE {
			return prototype;
		}
		return heap
			.get(heap.realm())
			.map_or(Id::NONE, |realm| realm.edges[0]);
	}
	if !matches!(object.kind, Kind::Object | Kind::BuiltinObject)
		|| object.data[NULL_PROTOTYPE] != 0
	{
		return Id::NONE;
	}
	if object.edges[PROTOTYPE] != Id::NONE {
		return object.edges[PROTOTYPE];
	}
	heap.get(heap.realm())
		.map_or(Id::NONE, |realm| realm.edges[0])
}

fn class_parent(heap: &Heap<'_>, function: Record) -> Option<Id> {
	let heritage = crate::class::heritage(heap, function)?;
	let superclass = crate::class::superclass(heap, heritage);
	can_be_prototype(superclass).then_some(superclass.edges[1])
}

pub(crate) fn array_index_prototype(heap: &Heap<'_>, owner: Record) -> Id {
	if let Some(prototype) = crate::array::prototype_override(owner) {
		return prototype;
	}
	let prototype = known_prototype(heap, owner);
	if prototype == Id::NONE && owner.data[crate::array::ARRAY_INTRINSIC] == 0 {
		// An unmaterialized Array prototype has no indexed properties.
		heap.get(heap.realm())
			.map_or(Id::NONE, |realm| realm.edges[0])
	} else {
		prototype
	}
}

const PROTOTYPE_INDEX_SCAN: usize = 64;

fn prototype_parent(heap: &Heap<'_>, record: Record) -> Id {
	let next = known_prototype(heap, record);
	if record.kind == Kind::Array {
		if crate::array::prototype_override(record).is_none()
			&& record.data[crate::array::ARRAY_INTRINSIC] == 0
			&& next == Id::NONE
		{
			return heap
				.get(heap.realm())
				.map_or(Id::NONE, |realm| realm.edges[0]);
		}
		return next;
	}
	if next == Id::NONE && record.data[NULL_PROTOTYPE] == 0 {
		return heap
			.get(heap.realm())
			.map_or(Id::NONE, |realm| realm.edges[0]);
	}
	next
}

pub(crate) fn array_index_prototype_clear(
	heap: &Heap<'_>,
	owner: Record,
) -> bool {
	let mut current = array_index_prototype(heap, owner);
	let mut remaining = PROTOTYPE_INDEX_SCAN;
	while current != Id::NONE {
		if remaining == 0 {
			return false;
		}
		remaining -= 1;
		let Some(record) = heap.get(current) else {
			return true;
		};
		if record.kind == Kind::Array {
			if crate::array::length(heap, current) != 0 {
				return false;
			}
		} else if matches!(record.kind, Kind::Object | Kind::BuiltinObject) {
			let mut property = first_property(record);
			while property != Id::NONE {
				if remaining == 0 {
					return false;
				}
				remaining -= 1;
				let entry = heap.read(property);
				if entry.word(ARRAY_INDEX) != u32::MAX {
					return false;
				}
				property = entry.edges[NEXT];
			}
		} else {
			return false;
		}
		current = prototype_parent(heap, record);
	}
	true
}

pub(crate) fn is_object_prototype(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(heap.realm())
		.is_some_and(|realm| realm.edges[0] == id)
}

pub(crate) fn set_prototype(heap: &mut Heap<'_>, id: Id, parent: Id) {
	let mut owner = heap.read(id);
	if owner.kind == Kind::Array {
		crate::array::set_prototype(&mut owner, parent);
	} else if owner.kind == Kind::Promise {
		crate::promise::set_prototype(&mut owner, parent);
	} else if owner.kind == Kind::ArrayBuffer {
		crate::buffer::set_prototype(&mut owner, parent);
	} else if owner.kind == Kind::TypedArray {
		crate::buffer::set_view_prototype(&mut owner, parent);
	} else if owner.kind == Kind::ErrorObject {
		crate::error::set_prototype(&mut owner, parent);
	} else if owner.kind == Kind::Weak {
		owner.data[NULL_PROTOTYPE] = u8::from(parent == Id::NONE);
		owner.edges[crate::weak::PROTOTYPE] = parent;
	} else if owner.kind == Kind::Registry {
		owner.data[NULL_PROTOTYPE] = u8::from(parent == Id::NONE);
		owner.edges[crate::finalizer::REGISTRY_PROTOTYPE] = parent;
	} else {
		owner.data[NULL_PROTOTYPE] = u8::from(parent == Id::NONE);
		owner.edges[PROTOTYPE] = parent;
	}
	heap.write(id, owner);
}

pub(crate) fn has_prototype(
	heap: &Heap<'_>,
	object: Record,
	parent: Id,
) -> bool {
	if object.kind == Kind::Array && parent == Id::NONE {
		return crate::array::prototype_override(object) == Some(Id::NONE);
	}
	if object.kind == Kind::Promise && parent == Id::NONE {
		return crate::promise::prototype_override(object) == Some(Id::NONE);
	}
	if object.kind == Kind::ArrayBuffer && parent == Id::NONE {
		return crate::buffer::prototype_override(object) == Some(Id::NONE);
	}
	if object.kind == Kind::TypedArray {
		return crate::buffer::view_prototype(object) == parent;
	}
	if object.kind == Kind::ErrorObject && parent == Id::NONE {
		return crate::error::prototype_override(object) == Some(Id::NONE);
	}
	if parent == Id::NONE {
		object.data[NULL_PROTOTYPE] != 0
	} else {
		known_prototype(heap, object) == parent
	}
}

pub(crate) fn is_extensible(object: Record) -> bool {
	object.kind != Kind::Evaluation
		&& (property_slot(&object).is_none()
			|| object.data[NON_EXTENSIBLE] == 0)
}

pub(crate) fn prevent_extensions(heap: &mut Heap<'_>, id: Id) -> bool {
	if ensure_array_unscopables(heap, id).is_err() {
		return false;
	}
	let mut object = heap.read(id);
	if property_slot(&object).is_some() {
		object.data[NON_EXTENSIBLE] = 1;
		heap.write(id, object);
		true
	} else {
		object.kind == Kind::Evaluation
	}
}

pub(crate) fn valid_realm(heap: &Heap<'_>, realm: Record) -> bool {
	let global = realm.edges[GLOBAL_OBJECT];
	let string = realm.edges[STRING_PROTOTYPE];
	let function = realm.edges[FUNCTION_PROTOTYPE_INTRINSIC];
	let extras = realm.edges[REALM_EXTRAS];
	(global == Id::NONE
		|| global != realm.edges[0]
			&& heap
				.get(global)
				.is_some_and(|value| value.kind == Kind::Object))
		&& (string == Id::NONE
			|| heap
				.get(string)
				.and_then(|object| boxed_string(heap, object))
				.is_some_and(|text| {
					text.kind == Kind::Text && text.word(0) == 0
				}))
		&& (function == Id::NONE
			|| heap.get(function).is_some_and(|value| {
				value.kind == Kind::Function
					&& value.data[lexical::FUNCTION_INTRINSIC] == 1
			}))
		&& (extras == Id::NONE
			|| heap
				.get(extras)
				.is_some_and(|record| record.kind == Kind::RealmExtras))
		&& heap.get(realm.edges[0]).is_some_and(|prototype| {
			prototype.kind == Kind::Object
				&& prototype.data[NULL_PROTOTYPE] == 1
				&& prototype.edges[PROTOTYPE] == Id::NONE
		})
}

pub(crate) fn valid_realm_extras(heap: &Heap<'_>, extras: Record) -> bool {
	let array = extras.edges[ARRAY_PROTOTYPE];
	let others = &extras.edges[PROMISE_PROTOTYPE..=ARRAY_BUFFER_PROTOTYPE];
	(array == Id::NONE
		|| heap.get(array).is_some_and(|value| {
			value.kind == Kind::Array
				&& value.data[crate::array::ARRAY_INTRINSIC] == 1
		}))
		&& others.iter().all(|&id| {
			id == Id::NONE
				|| heap.get(id).is_some_and(|value| value.kind == Kind::Object)
		})
		&& extras.edges.iter().any(|&id| id != Id::NONE)
		&& (extras.edges[BUILTIN_REGISTRY] == Id::NONE
			|| heap
				.get(extras.edges[BUILTIN_REGISTRY])
				.is_some_and(|entry| entry.kind == Kind::BuiltinRegistry))
}

pub(crate) fn valid_builtin_registry(
	heap: &Heap<'_>,
	registry: Record,
) -> bool {
	registry.edges.iter().any(|&id| id != Id::NONE)
		&& (registry.edges[CLOSURE_NAME_KEY] == Id::NONE
			|| syntax::has_span(heap, registry.edges[CLOSURE_NAME_KEY], 0, 4)
				&& syntax::span_matches(
					heap,
					registry.edges[CLOSURE_NAME_KEY],
					0,
					4,
					b"name",
				))
		&& registry.edges[1..4].iter().all(|&id| {
			id == Id::NONE
				|| heap.get(id).is_some_and(|entry| entry.kind == Kind::Object)
		})
		&& valid_builtin_list(heap, registry.edges[BUILTIN_OBJECTS])
}

fn valid_constructor_variant(record: Record) -> bool {
	use crate::intrinsic::Builtin;
	let variant = record.data[BUILTIN_VARIANT];
	match builtin_code(record) {
		Some(Builtin::ErrorConstructor) => {
			crate::error::Class::decode(variant).is_some()
		}
		Some(Builtin::TypedArray) => {
			crate::buffer::Element::decode(variant).is_some()
		}
		Some(
			Builtin::TypedArrayIntrinsic
			| Builtin::ArrayBuffer
			| Builtin::Function
			| Builtin::GeneratorFunction
			| Builtin::AsyncFunction
			| Builtin::AsyncGeneratorFunction
			| Builtin::Map
			| Builtin::Set
			| Builtin::WeakMap
			| Builtin::WeakSet
			| Builtin::WeakRef
			| Builtin::FinalizationRegistry
			| Builtin::Date
			| Builtin::Number
			| Builtin::Iterator
			| Builtin::BigInt
			| Builtin::RegExp
			| Builtin::PromiseConstructor
			| Builtin::Proxy
			| Builtin::Boolean
			| Builtin::Array
			| Builtin::Object
			| Builtin::String
			| Builtin::Symbol
			| Builtin::DataView,
		) => variant == 0,
		_ => false,
	}
}

fn valid_builtin_list(heap: &Heap<'_>, head: Id) -> bool {
	let mut next = head;
	let mut limit = heap.end();
	while next != Id::NONE {
		let Some(record) = heap
			.get(next)
			.filter(|record| record.kind == Kind::BuiltinObject)
		else {
			return false;
		};
		let Some(code) = builtin_code(record) else {
			return false;
		};
		if limit == 0 || code.closure_context().is_some() {
			return false;
		}
		limit -= 1;
		let mut prior = head;
		while prior != next {
			let previous = heap.read(prior);
			if builtin_code(previous) == Some(code)
				&& previous.data[BUILTIN_VARIANT]
					== record.data[BUILTIN_VARIANT]
			{
				return false;
			}
			prior = previous.edges[BUILTIN_NEXT];
		}
		next = record.edges[BUILTIN_NEXT];
	}
	true
}

pub(crate) fn valid_builtin(heap: &Heap<'_>, record: Record) -> bool {
	let kind =
		|id, expected| heap.get(id).is_some_and(|value| value.kind == expected);
	let parent = record.edges[PROTOTYPE];
	let constructor = valid_constructor_variant(record);
	let closure =
		builtin_code(record).and_then(intrinsic::Builtin::closure_context);
	let lazy = record.data[BUILTIN_LAZY_METADATA];
	(constructor
		|| closure.is_some()
		|| builtin_code(record).is_some_and(|code| {
			intrinsic::method_metadata(heap, code, record.data[BUILTIN_VARIANT])
				.is_some()
		}))
		&& (record.edges[PROPERTIES] == Id::NONE
			|| kind(record.edges[PROPERTIES], Kind::Property))
		&& (record.edges[BUILTIN_NEXT] == Id::NONE
			|| kind(record.edges[BUILTIN_NEXT], Kind::BuiltinObject))
		&& if record.data[NULL_PROTOTYPE] == 0 {
			valid_prototype(heap, parent)
		} else {
			record.data[NULL_PROTOTYPE] == 1 && parent == Id::NONE
		}
		&& if builtin_code(record) == Some(intrinsic::Builtin::Function) {
			heap.get(record.edges[BUILTIN_INSTANCE])
				.is_some_and(|instance| {
					instance.kind == Kind::Function
						&& instance.data[lexical::FUNCTION_INTRINSIC] == 1
				})
		} else if builtin_code(record) == Some(intrinsic::Builtin::Proxy) {
			record.edges[BUILTIN_INSTANCE] == Id::NONE
		} else if builtin_code(record) == Some(intrinsic::Builtin::Array) {
			heap.get(record.edges[BUILTIN_INSTANCE])
				.is_some_and(|instance| {
					instance.kind == Kind::Array
						&& instance.data[crate::array::ARRAY_INTRINSIC] == 1
				})
		} else if constructor {
			kind(record.edges[BUILTIN_INSTANCE], Kind::Object)
		} else {
			record.edges[BUILTIN_INSTANCE] == Id::NONE
		}
		&& match builtin_code(record) {
			Some(_) if let Some(context) = closure => {
				kind(record.edges[INTERNAL], context)
					&& record.edges[BUILTIN_NEXT] == Id::NONE
					&& record.data[BUILTIN_VARIANT] == 0
			}
			Some(intrinsic::Builtin::Iterator) => {
				kind(record.edges[INTERNAL], Kind::IteratorHelperPrototypes)
			}
			Some(
				intrinsic::Builtin::Map
				| intrinsic::Builtin::Set
				| intrinsic::Builtin::RegExp,
			) => {
				record.edges[INTERNAL] == Id::NONE
					|| kind(record.edges[INTERNAL], Kind::Object)
			}
			_ => record.edges[INTERNAL] == Id::NONE,
		}
		&& (lazy == 0
			|| lazy == 1
				&& closure.is_some()
				&& record.edges[PROPERTIES] == Id::NONE
				&& record.data[NON_EXTENSIBLE] == 0)
		&& record.data[NON_EXTENSIBLE] <= 1
}

pub(crate) fn valid_builtin_operand(heap: &Heap<'_>, operand: Record) -> bool {
	heap.get(operand.edges[1]).is_some_and(|record| {
		record.kind == Kind::BuiltinObject
			&& builtin_code(record) == intrinsic::Builtin::from_operand(operand)
			&& record.data[BUILTIN_VARIANT] == operand.data[3]
	})
}

pub(crate) fn from_id(heap: &Heap<'_>, object: Id) -> Option<Record> {
	let backing = heap.get(object)?;
	let tag = match backing.kind {
		Kind::Proxy => {
			return Some(crate::proxy::operand(object, backing.data[0]));
		}
		Kind::BoundFunction => return Some(crate::bound::operand(object)),
		Kind::BuiltinObject => {
			let mut operand = intrinsic::callable_value(builtin_code(backing)?);
			operand.data[3] = backing.data[BUILTIN_VARIANT];
			operand.edges[1] = object;
			return Some(operand);
		}
		Kind::Object => intrinsic::ORDINARY_OBJECT,
		Kind::Function => intrinsic::SCRIPT_FUNCTION,
		Kind::Promise => intrinsic::PROMISE,
		Kind::Evaluation => intrinsic::MODULE_NAMESPACE,
		Kind::Weak => intrinsic::WEAK_REFERENCE,
		Kind::Registry => intrinsic::REGISTRY,
		Kind::ArrayBuffer => intrinsic::ARRAY_BUFFER,
		Kind::TypedArray => intrinsic::TYPED_ARRAY,
		Kind::Array => intrinsic::ARRAY,
		Kind::ErrorObject => intrinsic::ERROR_OBJECT,
		_ => return None,
	};
	let mut operand = Record::new(Kind::Operand);
	operand.edges[1] = object;
	operand.data[0] = tag;
	Some(operand)
}

pub(crate) fn operand_id(operand: Record) -> Option<Id> {
	match operand.data[0] {
		intrinsic::BUILTIN_FUNCTION
			if intrinsic::is_bound(operand) || backed_builtin(operand) =>
		{
			Some(operand.edges[1])
		}
		intrinsic::ORDINARY_OBJECT
		| intrinsic::SCRIPT_FUNCTION
		| intrinsic::PROXY
		| intrinsic::PROMISE
		| intrinsic::MODULE_NAMESPACE
		| intrinsic::WEAK_REFERENCE
		| intrinsic::REGISTRY
		| intrinsic::ARRAY_BUFFER
		| intrinsic::TYPED_ARRAY
		| intrinsic::ARRAY
		| intrinsic::ERROR_OBJECT => Some(operand.edges[1]),
		_ => None,
	}
}

pub(crate) const FUNCTION_PROPERTIES: usize = 3;

pub(crate) fn stores_properties(value: Record) -> bool {
	matches!(
		value.data[0],
		intrinsic::ORDINARY_OBJECT
			| intrinsic::ARRAY
			| intrinsic::SCRIPT_FUNCTION
			| intrinsic::PROMISE
			| intrinsic::WEAK_REFERENCE
			| intrinsic::REGISTRY
			| intrinsic::ARRAY_BUFFER
			| intrinsic::TYPED_ARRAY
			| intrinsic::ERROR_OBJECT
	) || intrinsic::is_bound(value)
		|| backed_builtin(value)
}

fn property_slot(record: &Record) -> Option<usize> {
	match record.kind {
		Kind::Object | Kind::BuiltinObject => Some(PROPERTIES),
		Kind::Array => Some(crate::array::PROPERTIES),
		Kind::Function => Some(FUNCTION_PROPERTIES),
		Kind::BoundFunction => Some(crate::bound::PROPERTIES),
		Kind::Promise => Some(crate::promise::PROPERTIES),
		Kind::ArrayBuffer => Some(crate::buffer::PROPERTIES),
		Kind::TypedArray => Some(crate::buffer::VIEW_PROPERTIES),
		Kind::ErrorObject => Some(crate::error::PROPERTIES),
		Kind::Weak => Some(crate::weak::PROPERTIES),
		Kind::Registry => Some(crate::finalizer::REGISTRY_PROPERTIES),
		_ => None,
	}
}

pub(crate) fn property_owner(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id)
		.is_some_and(|entry| property_slot(&entry).is_some())
}

pub(crate) fn can_be_prototype(value: Record) -> bool {
	value.data[0] == intrinsic::PROXY || stores_properties(value)
}

pub(crate) fn valid_prototype(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(|entry| {
		entry.kind == Kind::Proxy || property_slot(&entry).is_some()
	})
}

pub(crate) fn first_property(object: Record) -> Id {
	property_slot(&object).map_or(Id::NONE, |slot| object.edges[slot])
}

pub(crate) fn property_key(property: Record) -> PropertyKey {
	if property.data[SYMBOL_KEY] == 0 {
		PropertyKey::Name(Name {
			cursor: property.edges[KEY],
			offset: property.data[OFFSET],
			length: property.word(LENGTH),
		})
	} else {
		PropertyKey::Symbol(property.edges[KEY])
	}
}

pub(crate) fn next_property(property: Record) -> Id {
	property.edges[NEXT]
}

pub(crate) fn enumerable(property: Record) -> bool {
	attributes(property) & ENUMERABLE != 0
}

pub(crate) fn attributes(property: Record) -> u8 {
	DATA_ATTRIBUTES ^ property.data[DISABLED_ATTRIBUTES]
}

pub(crate) fn set_attributes(heap: &mut Heap<'_>, id: Id, flags: u8) {
	let mut entry = heap.read(id);
	entry.data[DISABLED_ATTRIBUTES] = DATA_ATTRIBUTES ^ flags;
	heap.write(id, entry);
}

pub(crate) fn accessor(property: Record) -> Option<Id> {
	(matches!(property.kind, Kind::Property | Kind::ArrayItem)
		&& property.data[ACCESSOR] != 0)
		.then_some(property.edges[VALUE])
}

pub(crate) fn accessor_method(
	heap: &Heap<'_>,
	descriptor: Id,
	setter: bool,
) -> Option<Record> {
	heap.get(heap.read(descriptor).edges[usize::from(setter)])
}

pub(crate) fn search_owner(heap: &Heap<'_>, search: Id) -> Id {
	heap.read(search).edges[PROTOTYPE_OWNER]
}

pub(crate) fn remove_property(
	heap: &mut Heap<'_>,
	owner: Id,
	property: Id,
	lookup: Id,
) {
	let mut object = heap.read(owner);
	let slot = property_slot(&object).unwrap();
	let head = object.edges[slot];
	let previous = heap.read(lookup).edges[PREVIOUS_PROPERTY];
	let removed = heap.read(property);
	let next = removed.edges[NEXT];
	if previous == Id::NONE {
		object.edges[slot] = next;
		heap.write(owner, object);
		if let Some(mut entry) = heap.get(next) {
			let tail = removed.edges[LAST_PROPERTY];
			entry.edges[LAST_PROPERTY] =
				if tail == next { Id::NONE } else { tail };
			heap.write(next, entry);
		}
	} else {
		let mut entry = heap.read(previous);
		entry.edges[NEXT] = next;
		heap.write(previous, entry);
		if next == Id::NONE {
			let mut first = heap.read(head);
			first.edges[LAST_PROPERTY] =
				if previous == head { Id::NONE } else { previous };
			heap.write(head, first);
		}
	}
}

pub(crate) fn property_index(property: Record) -> u32 {
	property.word(ARRAY_INDEX)
}

pub(crate) fn prepare_search(
	heap: &mut Heap<'_>,
	object: Id,
	inherit: bool,
) -> Result<Id, MemoryError> {
	ensure_array_unscopables(heap, object)?;
	crate::builtin_namespace::populate(heap, object)?;
	let mut search = Record::new(Kind::PropertySearch);
	let record = heap.read(object);
	search.edges[CANDIDATE] = first_property(record);
	if inherit
		&& (record.kind == Kind::Proxy || property_slot(&record).is_some())
	{
		search_at_owner(&mut search, object, record);
	}
	heap.allocate(search)
}

pub(crate) fn search(
	heap: &mut Heap<'_>,
	id: Id,
	key: impl Into<PropertyKey>,
) -> Result<Search, MemoryError> {
	let mut search = heap.read(id);
	let key = key.into();
	let owner = search.edges[PROTOTYPE_OWNER];
	if let Some(record) = heap.get(owner)
		&& let Some(name) = key.name()
	{
		if record.kind == Kind::Array && key.matches(heap, b"length") {
			return Ok(Search::ArrayLength(owner));
		}
		if record.kind == Kind::TypedArray
			&& crate::text::canonical_numeric_name(heap, name)
		{
			let index = crate::text::index_name(heap, name).filter(|&index| {
				index < crate::buffer::element_count(heap, record)
			});
			return Ok(match index {
				Some(index) => Search::TypedElement(owner, index),
				None => Search::TypedInvalid(owner),
			});
		}
	}
	if search.data[0] == ARRAY_ELEMENTS {
		if let Some(index) = key
			.name()
			.and_then(|name| crate::text::index_name(heap, name))
		{
			let candidate = search.edges[CANDIDATE];
			if let Some(item) = heap.get(candidate) {
				let (next, current, _) = crate::array::indexed_item(item);
				if current == index {
					return Ok(Search::Found(candidate));
				}
				if current < index {
					search.edges[CANDIDATE] = next;
					heap.write(id, search);
					return Ok(Search::Pending);
				}
			}
			return search_prototype(heap, id, search);
		}
		search_named_properties(heap, &mut search);
	}
	let Some(property) = heap.get(search.edges[CANDIDATE]) else {
		return search_prototype(heap, id, search);
	};
	if search.data[0] != COMPARING {
		if let (PropertyKey::Symbol(query), PropertyKey::Symbol(candidate)) =
			(key, property_key(property))
			&& query == candidate
		{
			return Ok(Search::Found(search.edges[CANDIDATE]));
		}
		if let Some(name) = key.name()
			&& property.data[SYMBOL_KEY] == 0
			&& property.word(LENGTH) == name.length
		{
			if name.length == 0 {
				return Ok(Search::Found(search.edges[CANDIDATE]));
			}
			search.data[0] = COMPARING;
			search.edges[LEFT] = name.cursor;
			search.edges[RIGHT] = property.edges[KEY];
			search.data[1] = name.offset;
			search.data[2] = property.data[OFFSET];
			search.set_word(4, name.length);
		} else {
			search.edges[PREVIOUS_PROPERTY] = search.edges[CANDIDATE];
			search.edges[CANDIDATE] = property.edges[NEXT];
		}
	} else {
		let (left, next_left, left_offset) =
			syntax::read_source(heap, search.edges[LEFT], search.data[1]);
		let (right, next_right, right_offset) =
			syntax::read_source(heap, search.edges[RIGHT], search.data[2]);
		if left != right {
			search.data[0] = 0;
			search.edges[PREVIOUS_PROPERTY] = search.edges[CANDIDATE];
			search.edges[CANDIDATE] = property.edges[NEXT];
			search.edges[LEFT] = Id::NONE;
			search.edges[RIGHT] = Id::NONE;
		} else if search.word(4) == 1 {
			return Ok(Search::Found(search.edges[CANDIDATE]));
		} else {
			search.edges[LEFT] = next_left;
			search.edges[RIGHT] = next_right;
			search.data[1] = left_offset;
			search.data[2] = right_offset;
			search.set_word(4, search.word(4) - 1);
		}
	}
	heap.write(id, search);
	Ok(Search::Pending)
}

pub(crate) fn search_known_name(
	heap: &mut Heap<'_>,
	id: Id,
	name: &[u8],
) -> Result<Search, MemoryError> {
	let mut search = heap.read(id);
	if search.data[0] == ARRAY_ELEMENTS {
		search_named_properties(heap, &mut search);
	}
	let current = search.edges[CANDIDATE];
	let Some(property) = heap.get(current) else {
		return search_prototype(heap, id, search);
	};
	if property_key(property).matches(heap, name) {
		return Ok(Search::Found(current));
	}
	search.edges[PREVIOUS_PROPERTY] = current;
	search.edges[CANDIDATE] = property.edges[NEXT];
	heap.write(id, search);
	Ok(Search::Pending)
}

fn search_prototype(
	heap: &mut Heap<'_>,
	id: Id,
	mut search: Record,
) -> Result<Search, MemoryError> {
	let Some(owner) = heap.get(search.edges[PROTOTYPE_OWNER]) else {
		return Ok(Search::Missing);
	};
	if owner.kind == Kind::Proxy {
		return Ok(Search::Proxy(search.edges[PROTOTYPE_OWNER]));
	}
	let parent = prototype(heap, owner)?;
	let Some(record) = heap.get(parent) else {
		return Ok(Search::Missing);
	};
	if record.kind == Kind::Proxy {
		return Ok(Search::Proxy(parent));
	}
	crate::builtin_namespace::populate(heap, parent)?;
	let record = heap.read(parent);
	search_at_owner(&mut search, parent, record);
	heap.write(id, search);
	Ok(Search::Pending)
}

fn search_at_owner(search: &mut Record, owner: Id, record: Record) {
	search.edges[PROTOTYPE_OWNER] = owner;
	search.edges[PREVIOUS_PROPERTY] = Id::NONE;
	if record.kind == Kind::Array {
		search.data[0] = ARRAY_ELEMENTS;
		search.edges[CANDIDATE] = crate::array::first_item(record);
	} else {
		search.data[0] = 0;
		search.edges[CANDIDATE] = first_property(record);
	}
}

fn search_named_properties(heap: &Heap<'_>, search: &mut Record) {
	search.data[0] = 0;
	search.edges[CANDIDATE] =
		first_property(heap.read(search.edges[PROTOTYPE_OWNER]));
}

pub(crate) fn operand(property: Record) -> Record {
	let mut value = Record::new(Kind::Operand);
	if accessor(property).is_none() {
		value.edges[1] = property.edges[VALUE];
		value.data[..LENGTH].copy_from_slice(&property.data[..LENGTH]);
	}
	value
}

pub(crate) fn record_value(property: &mut Record, value: Record) {
	property.edges[VALUE] = value.edges[1];
	property.data[..LENGTH].copy_from_slice(&value.data[..LENGTH]);
	property.data[2] = 0;
	property.data[ACCESSOR] = 0;
}

pub(crate) fn set_property(
	heap: &mut Heap<'_>,
	object: Id,
	id: Id,
	key: impl Into<PropertyKey>,
	value: Record,
) -> Result<(), MemoryError> {
	if id == Id::NONE {
		let mut owner = heap.read(object);
		let mut property = Record::new(Kind::Property);
		let head = property_slot(&owner).unwrap();
		let index = match key.into() {
			PropertyKey::Name(name) => {
				property.edges[KEY] = name.cursor;
				property.data[OFFSET] = name.offset;
				property.set_word(LENGTH, name.length);
				crate::text::index_name(heap, name).unwrap_or(u32::MAX)
			}
			PropertyKey::Symbol(symbol) => {
				property.edges[KEY] = symbol;
				property.data[SYMBOL_KEY] = 1;
				u32::MAX
			}
		};
		property.set_word(ARRAY_INDEX, index);
		record_value(&mut property, value);
		let property = heap.allocate(property)?;
		let first = owner.edges[head];
		if let Some(mut current) = heap.get(first) {
			let last = current.edges[LAST_PROPERTY];
			if let Some(mut tail) = heap.get(last) {
				tail.edges[NEXT] = property;
				heap.write(last, tail);
			} else {
				current.edges[NEXT] = property;
			}
			current.edges[LAST_PROPERTY] = property;
			heap.write(first, current);
		} else {
			owner.edges[head] = property;
			heap.write(object, owner);
		}
	} else {
		let mut property = heap.read(id);
		record_value(&mut property, value);
		heap.write(id, property);
	}
	Ok(())
}

pub(crate) fn set_data_property(
	heap: &mut Heap<'_>,
	owner: Id,
	property: Id,
	key: impl Into<PropertyKey>,
	value: Record,
	flags: u8,
) -> Result<(), MemoryError> {
	set_property(heap, owner, property, key, value)?;
	let id = property_or_tail(heap, owner, property);
	set_attributes(heap, id, flags);
	Ok(())
}

pub(crate) fn set_accessor_property(
	heap: &mut Heap<'_>,
	owner: Id,
	property: Id,
	key: impl Into<PropertyKey>,
	accessor: Id,
	flags: u8,
) -> Result<(), MemoryError> {
	set_property(heap, owner, property, key, Record::new(Kind::Operand))?;
	let id = property_or_tail(heap, owner, property);
	set_accessor_slot(heap, id, accessor, flags);
	Ok(())
}

pub(crate) fn set_accessor_slot(
	heap: &mut Heap<'_>,
	id: Id,
	accessor: Id,
	flags: u8,
) {
	let mut entry = heap.read(id);
	entry.edges[VALUE] = accessor;
	entry.data[ACCESSOR] = 1;
	entry.data[DISABLED_ATTRIBUTES] = DATA_ATTRIBUTES ^ (flags & !WRITABLE);
	heap.write(id, entry);
}

pub(crate) fn define_accessor_method(
	heap: &mut Heap<'_>,
	owner: Id,
	property: Id,
	key: impl Into<PropertyKey>,
	mut method: Record,
	setter: bool,
	flags: u8,
) -> Result<(), MemoryError> {
	heap.require(2 + u32::from(property == Id::NONE))?;
	let mut pair = heap
		.get(property)
		.and_then(accessor)
		.map_or_else(|| Record::new(Kind::Accessor), |id| heap.read(id));
	method.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut method);
	pair.edges[usize::from(setter)] = heap.allocate(method)?;
	let id = heap.allocate(pair)?;
	set_accessor_property(heap, owner, property, key, id, flags)
}

fn property_or_tail(heap: &Heap<'_>, owner: Id, property: Id) -> Id {
	if property == Id::NONE {
		let first = first_property(heap.read(owner));
		let tail = heap.read(first).edges[LAST_PROPERTY];
		if tail == Id::NONE { first } else { tail }
	} else {
		property
	}
}

pub(crate) fn descriptor_object(
	heap: &mut Heap<'_>,
	value: Record,
	flags: u8,
) -> Result<Record, MemoryError> {
	let empty = Record::new(Kind::Operand);
	let fields = if let Some(id) = accessor(value) {
		let getter = accessor_method(heap, id, false).unwrap_or(empty);
		let setter = accessor_method(heap, id, true).unwrap_or(empty);
		[("get", getter), ("set", setter)]
	} else {
		let mut writable = empty;
		Value::Boolean(flags & WRITABLE != 0).encode(&mut writable);
		[("value", value), ("writable", writable)]
	};
	let [(first_name, first), (second_name, second)] = fields;
	let first = intrinsic::materialize(heap, first)?;
	let second = intrinsic::materialize(heap, second)?;
	descriptor(heap, [(first_name, first), (second_name, second)], flags)
}

pub(crate) fn descriptor(
	heap: &mut Heap<'_>,
	fields: [(&str, Record); 2],
	flags: u8,
) -> Result<Record, MemoryError> {
	heap.require(9)?;
	let descriptor = wrap(heap, None)?;
	let id = descriptor.edges[1];
	let attribute = |flag| {
		let mut operand = Record::new(Kind::Operand);
		Value::Boolean(flags & flag != 0).encode(&mut operand);
		operand
	};
	for (key, item) in fields.into_iter().chain([
		("enumerable", attribute(ENUMERABLE)),
		("configurable", attribute(CONFIGURABLE)),
	]) {
		let name = Name {
			cursor: syntax::store_source(heap, key, 0)?,
			offset: 0,
			length: key.len() as u32,
		};
		set_property(heap, id, Id::NONE, name, item)?;
	}
	Ok(descriptor)
}

pub(crate) fn valid_property_value(heap: &Heap<'_>, property: Record) -> bool {
	let value = operand(property);
	property.data[DISABLED_ATTRIBUTES] & !DATA_ATTRIBUTES == 0
		&& property.data[ACCESSOR] <= 1
		&& Value::decode(&value).is_some()
		&& intrinsic::valid_operand(heap, value)
		&& accessor(property).is_none_or(|id| {
			heap.get(id).is_some_and(|pair| pair.kind == Kind::Accessor)
				&& attributes(property) & WRITABLE == 0
		})
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|state| state.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Object => {
			record.data[NULL_PROTOTYPE] <= 1
				&& crate::builtin_namespace::valid(record)
				&& crate::iterator_object::valid_object(heap, record)
				&& (record.data[ARGUMENTS] == 0
					|| is_arguments(record) && record.data[BOXED] == 0)
				&& record.data[NON_EXTENSIBLE] <= 1
				&& (record.edges[INTERNAL] == Id::NONE
					|| record.data[BOXED] == 0
						&& record.data[ARGUMENTS] == 0
						&& record.edges[3] == Id::NONE
						&& (heap.get(record.edges[INTERNAL]).is_some_and(
							|data| {
								data.kind == Kind::IteratorProtocol
									&& crate::iterator_protocol::ready(data)
							},
						) || is(
							record.edges[INTERNAL],
							Kind::IteratorHelper,
						) || is(record.edges[INTERNAL], Kind::DateObject)
							|| is(record.edges[INTERNAL], Kind::DataView)
							|| is(
								record.edges[INTERNAL],
								Kind::RegExpInstance,
							)
							|| is(
								record.edges[INTERNAL],
								Kind::RegExpIterator,
							)
							|| is(record.edges[INTERNAL], Kind::Collection)
							|| is(
								record.edges[INTERNAL],
								Kind::CollectionCursor,
							)))
				&& optional(record.edges[PROPERTIES], Kind::Property)
				&& (record.edges[PROTOTYPE] == Id::NONE
					|| valid_prototype(heap, record.edges[PROTOTYPE]))
				&& (record.data[NULL_PROTOTYPE] == 0
					|| record.edges[PROTOTYPE] == Id::NONE)
				&& match record.data[BOXED] {
					0 => record.edges[BOXED_TEXT] == Id::NONE,
					BOXED_SCALAR => {
						record.edges[BOXED_TEXT] == Id::NONE
							&& matches!(
								Value::decode(&record),
								Some(Value::Boolean(_) | Value::Number(_))
							)
					}
					BOXED_STRING => is(record.edges[BOXED_TEXT], Kind::Text),
					BOXED_SYMBOL => is(record.edges[BOXED_TEXT], Kind::Symbol),
					BOXED_BIGINT => heap
						.get(record.edges[BOXED_TEXT])
						.is_some_and(crate::bigint::ready),
					_ => false,
				}
		}
		Kind::Property => {
			optional(record.edges[NEXT], Kind::Property)
				&& optional(record.edges[LAST_PROPERTY], Kind::Property)
				&& valid_property_value(heap, record)
				&& match property_key(record) {
					PropertyKey::Name(name) => {
						(name.length != 0 || name.cursor == Id::NONE)
							&& syntax::has_span(
								heap,
								name.cursor,
								name.offset,
								name.length,
							)
							&& crate::text::index_name(heap, name)
								.unwrap_or(u32::MAX)
								== record.word(ARRAY_INDEX)
					}
					PropertyKey::Symbol(symbol) => {
						record.data[SYMBOL_KEY] == 1
							&& is(symbol, Kind::Symbol)
							&& record.data[OFFSET] == 0
							&& record.word(LENGTH) == 0
							&& record.word(ARRAY_INDEX) == u32::MAX
					}
				}
		}
		Kind::Accessor => {
			record.edges[..2].iter().all(|&id| {
				id == Id::NONE
					|| heap.get(id).is_some_and(|value| {
						value.kind == Kind::Operand
							&& intrinsic::callable(value)
					})
			}) && record.edges[2..].iter().all(|&id| id == Id::NONE)
		}
		Kind::PropertySearch => {
			optional(
				record.edges[CANDIDATE],
				if record.data[0] == ARRAY_ELEMENTS {
					Kind::ArrayItem
				} else {
					Kind::Property
				},
			) && optional(record.edges[PREVIOUS_PROPERTY], Kind::Property)
				&& (record.edges[PROTOTYPE_OWNER] == Id::NONE
					|| valid_prototype(heap, record.edges[PROTOTYPE_OWNER]))
				&& match record.data[0] {
					0 => {
						record.edges[LEFT] == Id::NONE
							&& record.edges[RIGHT] == Id::NONE
					}
					COMPARING => {
						is(record.edges[CANDIDATE], Kind::Property)
							&& record.word(4) != 0
							&& syntax::has_span(
								heap,
								record.edges[LEFT],
								record.data[1],
								record.word(4),
							)
							&& syntax::has_span(
								heap,
								record.edges[RIGHT],
								record.data[2],
								record.word(4),
							)
					}
					ARRAY_ELEMENTS => {
						is(record.edges[PROTOTYPE_OWNER], Kind::Array)
							&& record.edges[PREVIOUS_PROPERTY] == Id::NONE
							&& record.edges[LEFT] == Id::NONE
							&& record.edges[RIGHT] == Id::NONE
					}
					_ => false,
				}
		}
		_ => unreachable!(),
	}
}
