use crate::buffer::{self, Element};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::object::{self, CONFIGURABLE, PropertyKey, WRITABLE};
use crate::{MemoryError, Value, symbol};

const INSTANCE_FLAGS: u8 = WRITABLE | CONFIGURABLE;
pub(crate) const ACCESSORS: &[(&str, &str)] = &[
	("buffer", "get buffer"),
	("byteLength", "get byteLength"),
	("byteOffset", "get byteOffset"),
	("length", "get length"),
];
pub(crate) const TAG: u8 = ACCESSORS.len() as u8;
const TRAVERSALS: &[(&str, Builtin)] = &[
	("at", Builtin::ArrayAt),
	("every", Builtin::ArrayEvery),
	("filter", Builtin::ArrayFilter),
	("find", Builtin::ArrayFind),
	("findIndex", Builtin::ArrayFindIndex),
	("findLast", Builtin::ArrayFindLast),
	("findLastIndex", Builtin::ArrayFindLastIndex),
	("forEach", Builtin::ArrayForEach),
	("includes", Builtin::ArrayIncludes),
	("indexOf", Builtin::ArrayIndexOf),
	("lastIndexOf", Builtin::ArrayLastIndexOf),
	("map", Builtin::ArrayMap),
	("reduce", Builtin::ArrayReduce),
	("reduceRight", Builtin::ArrayReduceRight),
	("some", Builtin::ArraySome),
];
const REORDERS: &[(&str, Builtin)] = &[
	("reverse", Builtin::ArrayReverse),
	("toReversed", Builtin::ArrayToReversed),
	("with", Builtin::ArrayWith),
];

pub(crate) fn traversal(method: u8) -> Option<Builtin> {
	TRAVERSALS
		.iter()
		.find_map(|&(_, builtin)| (builtin as u8 == method).then_some(builtin))
}

pub(crate) fn reorder(method: u8) -> Option<Builtin> {
	REORDERS.get(method as usize).map(|&(_, method)| method)
}

pub(crate) fn in_bounds_receiver(heap: &Heap<'_>, value: Record) -> bool {
	value.data[0] == intrinsic::TYPED_ARRAY
		&& buffer::view_in_bounds(heap, heap.read(value.edges[1]))
}

pub(crate) fn same_content_type(source: Record, target: Record) -> bool {
	buffer::element_type(source).uses_bigint()
		== buffer::element_type(target).uses_bigint()
}

pub(crate) fn constructor(
	heap: &mut Heap<'_>,
	element: Option<Element>,
) -> Result<Id, MemoryError> {
	let (code, variant, name, length) = if let Some(element) = element {
		(Builtin::TypedArray, element as u8, element.name(), 3.0)
	} else {
		(Builtin::TypedArrayIntrinsic, 0, "TypedArray", 0.0)
	};
	let existing = object::find_builtin(heap, code, variant);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let (parent, instance_parent) = if element.is_some() {
		let parent = constructor(heap, None)?;
		(parent, object::builtin_instance_prototype(heap, parent))
	} else {
		(
			object::function_prototype_intrinsic(heap)?,
			object::object_prototype(heap)?,
		)
	};
	let extra_slots = if element.is_some() {
		4
	} else {
		33 + 4
			+ 4 * ACCESSORS.len() as u32
			+ 2 * (TRAVERSALS.len() + REORDERS.len()) as u32
			+ [symbol::SPECIES, symbol::TO_STRING_TAG, symbol::ITERATOR]
				.into_iter()
				.map(|index| symbol::well_known_slots(heap, index))
				.sum::<u32>()
	};
	heap.require(11 + object::builtin_slots(heap) + extra_slots)?;
	let prototype = object::with_prototype(heap, instance_parent)?;
	let id = object::allocate_builtin(heap, code, variant, parent, prototype)?;
	object::define_constructor_properties(heap, id, prototype, name, length)?;
	if let Some(element) = element {
		let width = number(f64::from(element.bytes()));
		for owner in [id, prototype] {
			object::add_intrinsic_property(
				heap,
				owner,
				"BYTES_PER_ELEMENT",
				width,
				0,
			)?;
		}
	} else {
		initialize_prototype(heap, id, prototype)?;
	}
	object::publish_builtin(heap, id)?;
	Ok(id)
}

fn initialize_prototype(
	heap: &mut Heap<'_>,
	constructor: Id,
	prototype: Id,
) -> Result<(), MemoryError> {
	object::add_species_getter(heap, constructor)?;
	object::add_intrinsic_property(
		heap,
		constructor,
		"of",
		intrinsic::callable_value(Builtin::TypedArrayOf),
		WRITABLE | CONFIGURABLE,
	)?;
	object::add_intrinsic_property(
		heap,
		constructor,
		"from",
		intrinsic::callable_value(Builtin::TypedArrayFrom),
		WRITABLE | CONFIGURABLE,
	)?;
	for (index, &(name, _)) in ACCESSORS.iter().enumerate() {
		object::add_intrinsic_getter(
			heap,
			prototype,
			name,
			getter(index as u8),
		)?;
	}
	let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	object::add_intrinsic_accessor(
		heap,
		prototype,
		PropertyKey::Symbol(tag),
		getter(TAG),
	)?;
	let values = intrinsic::callable_value(Builtin::TypedArrayValues);
	object::add_intrinsic_property(
		heap,
		prototype,
		"values",
		values,
		INSTANCE_FLAGS,
	)?;
	let iterator = symbol::well_known(heap, symbol::ITERATOR)?;
	for (name, builtin) in [
		("join", Builtin::TypedArrayJoin),
		("toLocaleString", Builtin::TypedArrayToLocaleString),
		("toString", Builtin::ArrayToString),
		("keys", Builtin::TypedArrayKeys),
		("entries", Builtin::TypedArrayEntries),
		("set", Builtin::TypedArraySet),
		("fill", Builtin::TypedArrayFill),
		("subarray", Builtin::TypedArraySubarray),
		("slice", Builtin::TypedArraySlice),
		("copyWithin", Builtin::TypedArrayCopyWithin),
		("sort", Builtin::TypedArraySort),
		("toSorted", Builtin::TypedArrayToSorted),
	] {
		object::add_intrinsic_property(
			heap,
			prototype,
			name,
			intrinsic::callable_value(builtin),
			INSTANCE_FLAGS,
		)?;
	}
	for &(name, method) in TRAVERSALS {
		let mut operand =
			intrinsic::callable_value(Builtin::TypedArrayTraversal);
		operand.data[3] = method as u8;
		object::add_intrinsic_property(
			heap,
			prototype,
			name,
			operand,
			INSTANCE_FLAGS,
		)?;
	}
	for (variant, &(name, _)) in REORDERS.iter().enumerate() {
		let mut operand = intrinsic::callable_value(Builtin::TypedArrayReorder);
		operand.data[3] = variant as u8;
		object::add_intrinsic_property(
			heap,
			prototype,
			name,
			operand,
			INSTANCE_FLAGS,
		)?;
	}
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		PropertyKey::Symbol(iterator),
		values,
		INSTANCE_FLAGS,
	)
}

fn getter(index: u8) -> Record {
	let mut getter = intrinsic::callable_value(Builtin::TypedArrayGetter);
	getter.data[3] = index;
	getter
}

pub(crate) fn getter_name(index: u8) -> Option<&'static str> {
	if index == TAG {
		Some("get [Symbol.toStringTag]")
	} else {
		ACCESSORS.get(usize::from(index)).map(|&(_, name)| name)
	}
}

fn number(value: f64) -> Record {
	let mut operand = Record::new(Kind::Operand);
	Value::Number(value).encode(&mut operand);
	operand
}

pub(crate) fn access(heap: &Heap<'_>, view: Record, index: u8) -> Record {
	match index {
		0 => buffer::operand(intrinsic::ARRAY_BUFFER, view.edges[0]),
		1 => number(f64::from(
			buffer::element_count(heap, view)
				* buffer::element_type(view).bytes(),
		)),
		2 => number(f64::from(buffer::view_offset(heap, view))),
		3 => number(f64::from(buffer::element_count(heap, view))),
		_ => unreachable!(),
	}
}
