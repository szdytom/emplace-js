use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, iterator_object, lexical, object, symbol, text};

pub(crate) const OBJECT_MODE: u8 = 5;
pub(crate) const ASYNC_OBJECT_MODE: u8 = 6;
const MODE: usize = 3;
const CONTEXT: usize = 3;
const INSTANCE_PROTOTYPE: usize = 3;
const FUNCTION_PROTOTYPE: usize = 4;
pub(crate) const INSTRUCTION: usize = 0;
pub(crate) const STACK: usize = 1;
pub(crate) const SCOPE: usize = 2;
pub(crate) const RECEIVER: usize = 3;
pub(crate) const ARGUMENTS: usize = 4;

pub(crate) const START: u8 = 0;
pub(crate) const YIELDED: u8 = 1;
pub(crate) const RUNNING: u8 = 2;
pub(crate) const COMPLETE: u8 = 3;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Resume {
	Next,
	Return,
	Throw,
}

impl Resume {
	pub(crate) fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			0 => Self::Next,
			1 => Self::Return,
			2 => Self::Throw,
			_ => return None,
		})
	}
}

fn prototypes(heap: &mut Heap<'_>) -> Result<Record, MemoryError> {
	let mut prototypes = iterator_object::prototypes(heap)?;
	if prototypes.edges[INSTANCE_PROTOTYPE] != Id::NONE {
		return Ok(prototypes);
	}
	let (generator, function) =
		build_prototypes(heap, prototypes.edges[0], false)?;
	prototypes.edges[INSTANCE_PROTOTYPE] = generator;
	prototypes.edges[FUNCTION_PROTOTYPE] = function;
	heap.write(symbol::iterator_prototypes(heap), prototypes);
	Ok(prototypes)
}

pub(crate) fn build_prototypes(
	heap: &mut Heap<'_>,
	iterator_prototype: Id,
	asynchronous: bool,
) -> Result<(Id, Id), MemoryError> {
	let (constructor_builtin, methods, name, function_name) = if asynchronous {
		(
			Builtin::AsyncGeneratorFunction,
			[
				Builtin::AsyncGeneratorNext,
				Builtin::AsyncGeneratorReturn,
				Builtin::AsyncGeneratorThrow,
			],
			"AsyncGenerator",
			"AsyncGeneratorFunction",
		)
	} else {
		(
			Builtin::GeneratorFunction,
			[
				Builtin::GeneratorNext,
				Builtin::GeneratorReturn,
				Builtin::GeneratorThrow,
			],
			"Generator",
			"GeneratorFunction",
		)
	};
	let parent = object::function_prototype_intrinsic(heap)?;
	let parent_constructor = object::function_constructor(heap)?;
	let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	heap.require(29)?;
	let generator = object::with_prototype(heap, iterator_prototype)?;
	let function = object::with_prototype(heap, parent)?;
	let constructor = object::allocate_builtin(
		heap,
		constructor_builtin,
		0,
		parent_constructor,
		function,
	)?;
	object::define_constructor_metadata(
		heap,
		constructor,
		function,
		function_name,
		1.0,
	)?;
	object::add_intrinsic_property(
		heap,
		function,
		"constructor",
		object::from_id(heap, constructor).unwrap(),
		object::CONFIGURABLE,
	)?;
	for (name, builtin) in ["next", "return", "throw"].into_iter().zip(methods)
	{
		object::add_intrinsic_property(
			heap,
			generator,
			name,
			intrinsic::callable_value(builtin),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	for (id, label) in [(generator, name), (function, function_name)] {
		let value = text::operand(text::ascii(heap, label)?);
		object::set_data_property(
			heap,
			id,
			Id::NONE,
			object::PropertyKey::Symbol(tag),
			value,
			object::CONFIGURABLE,
		)?;
	}
	object::add_intrinsic_property(
		heap,
		generator,
		"constructor",
		object::ordinary(function),
		object::CONFIGURABLE,
	)?;
	object::add_intrinsic_property(
		heap,
		function,
		"prototype",
		object::ordinary(generator),
		object::CONFIGURABLE,
	)?;
	object::publish_builtin(heap, constructor)?;
	Ok((generator, function))
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	prototypes(heap)?;
	Ok(object::find_builtin(heap, Builtin::GeneratorFunction, 0))
}

pub(crate) fn function_prototype(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	Ok(prototypes(heap)?.edges[FUNCTION_PROTOTYPE])
}

pub(crate) fn known_function_prototype(heap: &Heap<'_>) -> Id {
	heap.get(symbol::iterator_prototypes(heap))
		.map_or(Id::NONE, |prototypes| prototypes.edges[FUNCTION_PROTOTYPE])
}

pub(crate) fn instance_prototype(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	Ok(prototypes(heap)?.edges[INSTANCE_PROTOTYPE])
}

pub(crate) fn create(
	heap: &mut Heap<'_>,
	function: Id,
	context: Record,
	code: Id,
) -> Result<Record, MemoryError> {
	let asynchronous = heap.read(function).data[0] != 0;
	let default = if asynchronous {
		crate::async_generator::instance_prototype(heap)?
	} else {
		instance_prototype(heap)?
	};
	let candidate = object::function_prototype(heap, function)?;
	let prototype = if object::stores_properties(candidate) {
		candidate.edges[1]
	} else if intrinsic::callable(candidate) {
		object::operand_prototype(heap, candidate, true)?.unwrap_or(default)
	} else {
		default
	};
	heap.require(if asynchronous { 5 } else { 2 })?;
	let context = heap.allocate(context)?;
	let context = if asynchronous {
		crate::async_generator::create(heap, context, code)?
	} else {
		context
	};
	let id = object::with_prototype(heap, prototype)?;
	let mut object = heap.read(id);
	object.data[MODE] = if asynchronous {
		ASYNC_OBJECT_MODE
	} else {
		OBJECT_MODE
	};
	object.edges[CONTEXT] = context;
	heap.write(id, object);
	Ok(object::ordinary(id))
}

pub(crate) fn context(heap: &Heap<'_>, receiver: Record) -> Option<Id> {
	state(heap, receiver, OBJECT_MODE)
}

pub(crate) fn state(heap: &Heap<'_>, receiver: Record, mode: u8) -> Option<Id> {
	if receiver.data[0] != intrinsic::ORDINARY_OBJECT {
		return None;
	}
	let object = heap.get(receiver.edges[1])?;
	(object.data[MODE] == mode).then_some(object.edges[CONTEXT])
}

pub(crate) fn end(heap: &mut Heap<'_>, id: Id) {
	let mut complete = Record::new(Kind::GeneratorContext);
	complete.data[0] = COMPLETE;
	heap.write(id, complete);
}

pub(crate) fn valid(heap: &Heap<'_>, context: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let stack = context.edges[STACK];
	let environment = context.edges[SCOPE];
	let instruction = context.edges[INSTRUCTION];
	match context.data[0] {
		COMPLETE => context.edges.iter().all(|&edge| edge == Id::NONE),
		START | YIELDED | RUNNING => {
			lexical::is_receiver(heap, context.edges[RECEIVER])
				&& optional(context.edges[ARGUMENTS], Kind::Operand)
				&& if context.data[0] == RUNNING {
					context.edges[..3].iter().all(|&edge| edge == Id::NONE)
				} else {
					is(instruction, Kind::Instruction)
						&& optional(environment, Kind::Environment)
						&& (stack == Id::NONE
							|| context.data[0] == YIELDED
								&& crate::evaluation::valid_stack_slot(
									heap, stack,
								))
				}
		}
		_ => false,
	}
}

pub(crate) fn valid_method(heap: &Heap<'_>, method: Record) -> bool {
	let prototype = method.edges[lexical::GENERATOR_METHOD_PROTOTYPE];
	let home = method.edges[lexical::GENERATOR_METHOD_HOME];
	(prototype == Id::NONE
		|| heap
			.get(prototype)
			.is_some_and(|record| record.kind == Kind::Operand))
		&& (home == Id::NONE || object::from_id(heap, home).is_some())
		&& method.edges[2..].iter().all(|&edge| edge == Id::NONE)
}
