use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, array, intrinsic, object, syntax};

pub(crate) const CONSTANT: u8 = 1;
pub(crate) const EXPORTED: u8 = 2;
pub(crate) const IMPORTED: u8 = 4;
pub(crate) const PARAMETER: u8 = 8;
pub(crate) const CATCH: u8 = 16;
pub(crate) const HOISTED_FUNCTION: u8 = 32;
pub(crate) const FUNCTION_VAR: u8 = 64;
pub(crate) const ASYNC_FUNCTION: u8 = 128;
pub(crate) const INITIALIZED: usize = 32;
pub(crate) const HIDDEN_EXPORT: usize = 3;
pub(crate) const VAR_DECLARATION: usize = 24;
pub(crate) const REST_PARAMETER: usize = 25;
const ARGUMENTS_BINDING: usize = 26;
pub(crate) const PATTERN_PARAMETER: usize = 27;
pub(crate) const PRIVATE_NAME: usize = 28;
pub(crate) const PRIVATE_ACCESSOR: usize = 29;
pub(crate) const PRIVATE_STATIC: u8 = 4;
pub(crate) const PRIVATE_ALIAS: u8 = 2;
const ARGUMENTS_CURSOR: usize = 2;
const ARGUMENTS_OBJECT: usize = 3;
const ARGUMENTS_COUNT: usize = 8;
const DECLARED_FUNCTION_NAME: usize = 3;

pub(crate) const PARENT_SCOPE: usize = 0;
pub(crate) const BINDINGS: usize = 1;
pub(crate) const EXPORT_ALIASES: usize = 2;
pub(crate) const DEFINITION: usize = 1;
pub(crate) const ACT_SCOPE: usize = 4;
pub(crate) const ARROW_CLOSURE: usize = 1;
pub(crate) const METHOD_CLOSURE: usize = 2;
pub(crate) const CLASS_CLOSURE: usize = 3;
pub(crate) const FUNCTION_INTRINSIC: usize = 4;
pub(crate) const PROTOTYPE_READONLY: usize = 5;
pub(crate) const GENERATOR_CLOSURE: usize = 6;
pub(crate) const CAPTURED_THIS: usize = 4;
pub(crate) const FUNCTION_PROTOTYPE: usize = CAPTURED_THIS;
const HOME_OBJECT: usize = 4;
pub(crate) const GENERATOR_METHOD_PROTOTYPE: usize = 0;
pub(crate) const GENERATOR_METHOD_HOME: usize = 1;

pub(crate) fn is_constructor(function: Record) -> bool {
	function.data[0] == 0
		&& function.data[ARROW_CLOSURE] == 0
		&& function.data[METHOD_CLOSURE] == 0
		&& function.data[GENERATOR_CLOSURE] == 0
}

pub(crate) fn has_own_prototype(function: Record) -> bool {
	is_constructor(function) || function.data[GENERATOR_CLOSURE] != 0
}

pub(crate) fn generator_entry(entry: Record) -> bool {
	entry.data[0] == crate::compiler::Op::OpenScope as u8
		&& entry.data[crate::compiler::GENERATOR_ENTRY] != 0
}

pub(crate) fn generator_method(function: Record) -> bool {
	function.data[GENERATOR_CLOSURE] != 0 && function.data[METHOD_CLOSURE] != 0
}

pub(crate) fn prototype_writable(function: Record) -> bool {
	function.data[CLASS_CLOSURE] == 0 && function.data[PROTOTYPE_READONLY] == 0
}

const NEXT: usize = 0;
const SCOPE: usize = 1;
const ARGUMENTS: usize = 2;
const ARGUMENT_CURSOR: usize = 3;
const REST_ARRAY: usize = 4;
const LOOKUP_PARAMETER: usize = 1;
const REMAINING_PARAMETERS: usize = 4;

const OPEN: u8 = 0;
const INITIALIZE: u8 = 1;
const CLONE: u8 = 2;

pub(crate) fn arguments_declaration(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	let mut declaration = Record::new(Kind::Declaration);
	declaration.data[0] = CONSTANT;
	declaration.data[ARGUMENTS_BINDING] = 1;
	declaration.edges[1] = syntax::store_source(heap, "arguments", 0)?;
	declaration.set_word(4, 9);
	heap.allocate(declaration)
}

pub(crate) fn closure(
	heap: &mut Heap<'_>,
	entry: Id,
	scope: Id,
	asynchronous: bool,
	lexical_this: Option<Id>,
	method: bool,
) -> Result<Record, MemoryError> {
	let mut function = Record::new(Kind::Function);
	function.data[0] = u8::from(asynchronous);
	function.data[METHOD_CLOSURE] = u8::from(method);
	function.data[GENERATOR_CLOSURE] =
		u8::from(generator_entry(heap.read(entry)));
	if generator_method(function) {
		heap.require(2)?;
		function.edges[HOME_OBJECT] =
			heap.allocate(Record::new(Kind::GeneratorMethod))?;
	}
	function.edges[0] = entry;
	function.edges[1] = scope;
	if let Some(receiver) = lexical_this {
		function.data[ARROW_CLOSURE] = 1;
		function.edges[CAPTURED_THIS] = receiver;
	}
	let mut operand = Record::new(Kind::Operand);
	operand.data[0] = intrinsic::SCRIPT_FUNCTION;
	operand.edges[1] = heap.allocate(function)?;
	set_function_length(heap, operand.edges[1], entry)?;
	Ok(operand)
}

pub(crate) fn set_function_length(
	heap: &mut Heap<'_>,
	function: Id,
	entry: Id,
) -> Result<(), MemoryError> {
	let arity = heap.read(entry).word(crate::compiler::FUNCTION_LENGTH);
	let mut length = Record::new(Kind::Operand);
	Value::Number(f64::from(arity)).encode(&mut length);
	object::add_intrinsic_property(
		heap,
		function,
		"length",
		length,
		object::CONFIGURABLE,
	)
}

pub(crate) fn named_closure(
	heap: &mut Heap<'_>,
	entry: Id,
	scope: Id,
	asynchronous: bool,
	declaration: Id,
	name: Id,
) -> Result<Record, MemoryError> {
	let mut environment = Record::new(Kind::Environment);
	environment.edges[PARENT_SCOPE] = scope;
	let environment_id = heap.allocate(environment)?;
	let value =
		closure(heap, entry, environment_id, asynchronous, None, false)?;
	let mut binding = Record::new(Kind::Binding);
	binding.edges[DEFINITION] = declaration;
	assign_value(&mut binding, value);
	environment.edges[BINDINGS] = heap.allocate(binding)?;
	heap.write(environment_id, environment);
	set_closure_name(heap, value.edges[1], name)?;
	Ok(value)
}

pub(crate) fn set_closure_name(
	heap: &mut Heap<'_>,
	function: Id,
	name: Id,
) -> Result<(), MemoryError> {
	let key = object::closure_name_key(heap)?;
	object::set_data_property(
		heap,
		function,
		Id::NONE,
		key,
		crate::text::operand(name),
		object::CONFIGURABLE,
	)
}

pub(crate) fn capture_receiver(
	heap: &mut Heap<'_>,
	receiver: Id,
	new_target: Id,
	home: Id,
	remaining_slots: u32,
) -> Result<Id, MemoryError> {
	if (new_target == Id::NONE && home == Id::NONE)
		|| heap
			.get(receiver)
			.is_some_and(|entry| entry.kind == Kind::LexicalReceiver)
	{
		heap.require(remaining_slots)?;
		return Ok(receiver);
	}
	heap.require(remaining_slots + 1)?;
	heap.allocate(lexical_receiver(receiver, new_target, Id::NONE, home))
}

pub(crate) fn lexical_receiver(
	receiver: Id,
	new_target: Id,
	derived_class: Id,
	home: Id,
) -> Record {
	let mut context = Record::new(Kind::LexicalReceiver);
	context.edges = [receiver, new_target, derived_class, home, Id::NONE];
	context
}

pub(crate) fn receiver_value(heap: &Heap<'_>, receiver: Id) -> Id {
	heap.get(receiver)
		.filter(|entry| entry.kind == Kind::LexicalReceiver)
		.map_or(receiver, |entry| entry.edges[0])
}

pub(crate) fn captured_new_target(heap: &Heap<'_>, receiver: Id) -> Id {
	heap.get(receiver)
		.filter(|entry| entry.kind == Kind::LexicalReceiver)
		.map_or(Id::NONE, |entry| entry.edges[1])
}

pub(crate) fn captured_home(heap: &Heap<'_>, receiver: Id) -> Id {
	heap.get(receiver)
		.filter(|entry| entry.kind == Kind::LexicalReceiver)
		.map_or(Id::NONE, |entry| entry.edges[3])
}

pub(crate) fn method_home(heap: &Heap<'_>, function: Record) -> Id {
	if function.data[CLASS_CLOSURE] != 0 {
		return heap.get(function.edges[FUNCTION_PROTOTYPE]).map_or(
			Id::NONE,
			|prototype| {
				if prototype.kind == Kind::ClassHeritage {
					crate::class::instance_prototype(heap, prototype).edges[1]
				} else {
					prototype.edges[1]
				}
			},
		);
	}
	if function.data[METHOD_CLOSURE] != 0 {
		if generator_method(function) {
			heap.read(function.edges[HOME_OBJECT]).edges[GENERATOR_METHOD_HOME]
		} else {
			function.edges[HOME_OBJECT]
		}
	} else {
		Id::NONE
	}
}

pub(crate) fn assign_method_home(
	heap: &mut Heap<'_>,
	method: Record,
	owner: Id,
) {
	if method.data[0] == intrinsic::SCRIPT_FUNCTION {
		let id = method.edges[1];
		let function = heap.read(id);
		if function.data[METHOD_CLOSURE] != 0 {
			let (storage, slot) = if generator_method(function) {
				(function.edges[HOME_OBJECT], GENERATOR_METHOD_HOME)
			} else {
				(id, HOME_OBJECT)
			};
			let mut record = heap.read(storage);
			if record.edges[slot] == Id::NONE {
				record.edges[slot] = owner;
				heap.write(storage, record);
			}
		}
	}
}

pub(crate) fn uninitialized_receiver(heap: &Heap<'_>, receiver: Id) -> bool {
	heap.get(receiver).is_some_and(|entry| {
		entry.kind == Kind::LexicalReceiver
			&& entry.edges[2] != Id::NONE
			&& entry.edges[0] == Id::NONE
	})
}

pub(crate) fn derived_class(heap: &Heap<'_>, receiver: Id) -> Id {
	heap.get(receiver)
		.filter(|entry| entry.kind == Kind::LexicalReceiver)
		.map_or(Id::NONE, |entry| entry.edges[2])
}

pub(crate) fn super_constructor(heap: &Heap<'_>, receiver: Id) -> Record {
	let function = heap.read(heap.read(receiver).edges[2]);
	let heritage = crate::class::heritage(heap, function).unwrap();
	crate::class::superclass(heap, heritage)
}

pub(crate) fn bind_super_receiver(
	heap: &mut Heap<'_>,
	receiver: Id,
	mut instance: Record,
) -> Result<bool, MemoryError> {
	let mut context = heap.read(receiver);
	if context.edges[0] != Id::NONE {
		return Ok(false);
	}
	instance.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut instance);
	context.edges[0] = heap.allocate(instance)?;
	heap.write(receiver, context);
	Ok(true)
}

pub(crate) fn is_receiver(heap: &Heap<'_>, receiver: Id) -> bool {
	receiver == Id::NONE
		|| heap.get(receiver).is_some_and(|entry| {
			matches!(entry.kind, Kind::Operand | Kind::LexicalReceiver)
		})
}

pub(crate) fn valid_receiver(heap: &Heap<'_>, record: Record) -> bool {
	(record.edges[0] == Id::NONE
		|| heap
			.get(record.edges[0])
			.is_some_and(|entry| entry.kind == Kind::Operand))
		&& (record.edges[1] == Id::NONE
			|| object::valid_constructor_reference(heap, record.edges[1]))
		&& (record.edges[2] == Id::NONE
			|| heap.get(record.edges[2]).is_some_and(|entry| {
				entry.kind == Kind::Function
					&& crate::class::heritage(heap, entry)
						.is_some_and(crate::class::uses_derived_body)
			}))
		&& (record.edges[3] == Id::NONE
			|| object::from_id(heap, record.edges[3]).is_some())
		&& record.edges[4] == Id::NONE
}

pub(crate) fn prepare_scope(
	heap: &mut Heap<'_>,
	declaration: Id,
	parent: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut env = Record::new(Kind::Environment);
	env.edges[PARENT_SCOPE] = parent;

	let mut setup = Record::new(Kind::ScopeSetup);
	setup.edges[SCOPE] = heap.allocate(env)?;
	setup.edges[NEXT] = declaration;
	setup.edges[ARGUMENTS] = arguments;
	heap.allocate(setup)
}

pub(crate) fn scope_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut setup = heap.read(id);
	let declaration = setup.edges[NEXT];
	let scope = setup.edges[SCOPE];
	if declaration == Id::NONE {
		return Ok(Some(scope));
	}
	let definition = heap.read(declaration);
	if definition.data[PRIVATE_NAME] == PRIVATE_ALIAS {
		setup.edges[NEXT] = definition.edges[NEXT];
		heap.write(id, setup);
		return Ok(None);
	}
	let mut env = heap.read(scope);
	let mut binding = Record::new(Kind::Binding);
	binding.edges[NEXT] = env.edges[BINDINGS];
	binding.edges[DEFINITION] = declaration;
	if definition.data[PRIVATE_NAME] != 0 {
		heap.require(2)?;
		assign_value(&mut binding, crate::symbol::create_private(heap)?);
	} else if definition.data[0] & HOISTED_FUNCTION != 0 {
		heap.require(6)?;
		let value = closure(
			heap,
			definition.edges[2],
			scope,
			definition.data[0] & ASYNC_FUNCTION != 0,
			None,
			false,
		)?;
		set_closure_name(
			heap,
			value.edges[1],
			definition.edges[DECLARED_FUNCTION_NAME],
		)?;
		assign_value(&mut binding, value);
	} else if definition.data[0] & PARAMETER != 0
		&& definition.data[PATTERN_PARAMETER] == 0
	{
		if setup.data[LOOKUP_PARAMETER] == 0 {
			setup.data[LOOKUP_PARAMETER] = 1;
			setup.edges[ARGUMENT_CURSOR] = setup.edges[ARGUMENTS];
			setup.set_word(REMAINING_PARAMETERS, definition.word(20));
			heap.write(id, setup);
			return Ok(None);
		}
		let argument = heap.get(setup.edges[ARGUMENT_CURSOR]);
		let remaining = setup.word(REMAINING_PARAMETERS);
		if remaining != 0
			&& let Some(argument) = argument
		{
			setup.edges[ARGUMENT_CURSOR] = argument.edges[0];
			setup.set_word(REMAINING_PARAMETERS, remaining - 1);
			heap.write(id, setup);
			return Ok(None);
		}
		if definition.data[REST_PARAMETER] != 0 {
			let array = setup.edges[REST_ARRAY];
			if array == Id::NONE {
				setup.edges[REST_ARRAY] = array::allocate(heap, 0)?;
				heap.write(id, setup);
				return Ok(None);
			}
			if let Some(argument) = argument {
				array::append(heap, array, Some(argument))?;
				setup.edges[ARGUMENT_CURSOR] = argument.edges[0];
				heap.write(id, setup);
				return Ok(None);
			}
			assign_value(&mut binding, object::from_id(heap, array).unwrap());
			setup.edges[REST_ARRAY] = Id::NONE;
		} else if let Some(argument) = argument {
			assign_value(&mut binding, argument);
		}
		binding.data[INITIALIZED] = 0;
		setup.data[LOOKUP_PARAMETER] = 0;
		setup.edges[ARGUMENT_CURSOR] = Id::NONE;
	} else if definition.data[ARGUMENTS_BINDING] != 0 {
		binding.edges[ARGUMENTS_CURSOR] = setup.edges[ARGUMENTS];
	} else if definition.data[VAR_DECLARATION] != 0 {
		if definition.edges[4] == Id::NONE {
			binding.data[INITIALIZED] = 1;
		} else {
			let parameter = if setup.edges[ARGUMENT_CURSOR] == Id::NONE {
				let formals = heap.read(env.edges[PARENT_SCOPE]);
				heap.read(formals.edges[BINDINGS])
			} else {
				heap.read(setup.edges[ARGUMENT_CURSOR])
			};
			if parameter.edges[DEFINITION] != definition.edges[4] {
				setup.edges[ARGUMENT_CURSOR] = parameter.edges[NEXT];
				heap.write(id, setup);
				return Ok(None);
			}
			assign_value(&mut binding, operand(parameter));
			setup.edges[ARGUMENT_CURSOR] = Id::NONE;
		}
	}
	env.edges[BINDINGS] = heap.allocate(binding)?;
	heap.write(scope, env);
	setup.edges[NEXT] = definition.edges[NEXT];
	heap.write(id, setup);
	Ok(None)
}

pub(crate) fn prepare_initialization(
	heap: &mut Heap<'_>,
	env: Id,
	declaration: Id,
) -> Result<Id, MemoryError> {
	let mut setup = Record::new(Kind::ScopeSetup);
	setup.data[0] = INITIALIZE;
	let environment = heap.read(env);
	setup.edges[NEXT] = environment.edges[BINDINGS];
	let definition = heap.read(declaration);
	if definition.data[VAR_DECLARATION] != 0
		|| definition.data[0] & (PARAMETER | FUNCTION_VAR) != 0
	{
		setup.edges[ARGUMENTS] = environment.edges[PARENT_SCOPE];
	}
	setup.edges[SCOPE] = declaration;
	heap.allocate(setup)
}

pub(crate) fn start_parameter_access(
	heap: &mut Heap<'_>,
	arguments: Id,
	index: u32,
	rest: bool,
) -> Result<Id, MemoryError> {
	heap.require(1 + u32::from(rest))?;
	let mut access = Record::new(Kind::ParameterAccess);
	access.edges[0] = arguments;
	if rest {
		access.edges[1] = array::allocate(heap, 0)?;
	}
	access.set_word(0, index);
	heap.allocate(access)
}

pub(crate) fn parameter_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut access = heap.read(id);
	let rest = access.edges[1];
	let Some(argument) = heap.get(access.edges[0]) else {
		return Ok(Some(
			object::from_id(heap, rest)
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		));
	};
	let remaining = access.word(0);
	if remaining == 0 {
		if rest == Id::NONE {
			return Ok(Some(argument));
		}
		array::append(heap, rest, Some(argument))?;
	} else {
		access.set_word(0, remaining - 1);
	}
	access.edges[0] = argument.edges[0];
	heap.write(id, access);
	Ok(None)
}

pub(crate) fn prepare_clone(
	heap: &mut Heap<'_>,
	scope: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let original = heap.read(scope);
	let mut environment = Record::new(Kind::Environment);
	environment.edges[PARENT_SCOPE] = original.edges[PARENT_SCOPE];
	let mut setup = Record::new(Kind::ScopeSetup);
	setup.data[0] = CLONE;
	setup.edges[NEXT] = original.edges[BINDINGS];
	setup.edges[SCOPE] = heap.allocate(environment)?;
	heap.allocate(setup)
}

pub(crate) fn clone_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut setup = heap.read(id);
	let scope = setup.edges[SCOPE];
	let Some(mut binding) = heap.get(setup.edges[NEXT]) else {
		return Ok(Some(scope));
	};
	let mut environment = heap.read(scope);
	setup.edges[NEXT] = binding.edges[NEXT];
	binding.edges[NEXT] = environment.edges[BINDINGS];
	environment.edges[BINDINGS] = heap.allocate(binding)?;
	heap.write(scope, environment);
	heap.write(id, setup);
	Ok(None)
}

pub(crate) fn initialize_step(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
) -> bool {
	if let Some((binding, cell)) = initialization_binding_step(heap, id) {
		store(heap, binding, cell, value);
		true
	} else {
		false
	}
}

pub(crate) fn bind_parameter_step(
	heap: &mut Heap<'_>,
	id: Id,
	with_default: bool,
) -> Option<bool> {
	let (binding, mut cell) = initialization_binding_step(heap, id)?;
	let supplied = cell.data[0] != intrinsic::PRIMITIVE
		|| Value::decode(&cell) != Some(Value::Undefined);
	let use_default = with_default && !supplied;
	if !use_default {
		cell.data[INITIALIZED] = 1;
		heap.write(binding, cell);
	}
	Some(use_default)
}

fn initialization_binding_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Option<(Id, Record)> {
	let mut setup = heap.read(id);
	let binding = setup.edges[NEXT];
	if binding == Id::NONE {
		let outer = heap.read(setup.edges[ARGUMENTS]);
		setup.edges[NEXT] = outer.edges[BINDINGS];
		setup.edges[ARGUMENTS] = outer.edges[PARENT_SCOPE];
		heap.write(id, setup);
		return None;
	}
	let cell = heap.read(binding);
	if cell.edges[DEFINITION] == setup.edges[SCOPE] {
		Some((binding, cell))
	} else {
		setup.edges[NEXT] = cell.edges[NEXT];
		heap.write(id, setup);
		None
	}
}

pub(crate) fn store(
	heap: &mut Heap<'_>,
	binding: Id,
	mut cell: Record,
	value: Record,
) {
	assign_value(&mut cell, value);
	heap.write(binding, cell);
}

pub(crate) fn materialize_arguments(
	heap: &mut Heap<'_>,
	binding: Id,
) -> Result<bool, MemoryError> {
	let mut cell = heap.read(binding);
	let definition = heap.read(cell.edges[DEFINITION]);
	if definition.data[ARGUMENTS_BINDING] == 0 || cell.data[INITIALIZED] != 0 {
		return Ok(true);
	}
	let object = cell.edges[ARGUMENTS_OBJECT];
	let count = cell.word(ARGUMENTS_COUNT);
	if object == Id::NONE {
		cell.edges[ARGUMENTS_OBJECT] = object::arguments_object(heap)?;
	} else if let Some(value) = heap.get(cell.edges[ARGUMENTS_CURSOR]) {
		heap.require(3)?;
		let mut index = Record::new(Kind::Operand);
		Value::Number(f64::from(count)).encode(&mut index);
		let key = crate::text::primitive_text(heap, index)?.unwrap();
		let name =
			crate::linking::Name::from_text(heap, crate::text::operand(key))
				.unwrap();
		object::set_property(heap, object, Id::NONE, name, value)?;
		cell.edges[ARGUMENTS_CURSOR] = value.edges[0];
		cell.set_word(ARGUMENTS_COUNT, count + 1);
	} else {
		object::finish_arguments(heap, object, count);
		store(heap, binding, cell, object::ordinary(object));
		return Ok(true);
	}
	heap.write(binding, cell);
	Ok(false)
}

fn assign_value(cell: &mut Record, value: Record) {
	cell.edges[2] = value.edges[1];
	cell.edges[3] = Id::NONE;
	cell.data[..INITIALIZED].copy_from_slice(&value.data[..INITIALIZED]);
	cell.data[2] = 0;
	cell.data[INITIALIZED] = 1;
}

pub(crate) fn operand(binding: Record) -> Record {
	let mut operand = Record::new(Kind::Operand);
	operand.edges[1] = binding.edges[2];
	operand.edges[2] = binding.edges[3];
	operand.data[..INITIALIZED].copy_from_slice(&binding.data[..INITIALIZED]);
	operand
}

pub(crate) enum BindingRead {
	Value(Record),
	Indirect(Id),
	Uninitialized,
}

pub(crate) fn read_binding(heap: &Heap<'_>, binding: Id) -> BindingRead {
	let cell = heap.read(binding);
	let definition = heap.read(cell.edges[DEFINITION]);
	if definition.data[0] & IMPORTED != 0 {
		if definition.edges[3] == Id::NONE {
			let import = heap.read(definition.edges[2]);
			let target = import.edges[crate::module::TARGET];
			if target != Id::NONE {
				return BindingRead::Value(crate::module::namespace(target));
			}
		} else if definition.edges[4] != Id::NONE {
			return BindingRead::Indirect(definition.edges[4]);
		}
		return BindingRead::Uninitialized;
	}
	if cell.data[INITIALIZED] != 0 {
		BindingRead::Value(operand(cell))
	} else {
		BindingRead::Uninitialized
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Declaration => {
			(record.data[0] & ASYNC_FUNCTION == 0
				|| record.data[0] & HOISTED_FUNCTION != 0)
				&& record.data[HIDDEN_EXPORT] <= 1
				&& record.data[VAR_DECLARATION] <= 1
				&& (record.data[PRIVATE_NAME] == 0
					&& record.data[PRIVATE_ACCESSOR] == 0
					|| matches!(record.data[PRIVATE_NAME], 1 | PRIVATE_ALIAS)
						&& record.data[PRIVATE_ACCESSOR] & !PRIVATE_STATIC <= 2
						&& (record.data[PRIVATE_NAME] != PRIVATE_ALIAS
							|| record.data[PRIVATE_ACCESSOR] & !PRIVATE_STATIC
								!= 0)
						&& record.data[0] == CONSTANT
						&& record.data[VAR_DECLARATION] == 0
						&& record.data[ARGUMENTS_BINDING] == 0
						&& record.word(4) > 1
						&& syntax::has_span(
							heap,
							record.edges[1],
							record.data[1],
							1,
						)
						&& syntax::span_matches(
							heap,
							record.edges[1],
							record.data[1],
							1,
							b"#",
						))
				&& record.data[REST_PARAMETER]
					<= u8::from(record.data[0] & PARAMETER != 0)
				&& record.data[PATTERN_PARAMETER]
					<= u8::from(
						record.data[0] & PARAMETER != 0
							&& record.data[REST_PARAMETER] == 0,
					)
				&& (record.data[VAR_DECLARATION] == 0
					|| record.data[0] & !EXPORTED == 0)
				&& (record.data[HIDDEN_EXPORT] == 0
					|| record.data[0] & IMPORTED != 0)
				&& (record.word(4) != 0 || record.data[HIDDEN_EXPORT] != 0)
				&& syntax::valid_cursor(heap, record.edges[1], record.data[1])
				&& syntax::has_span(
					heap,
					record.edges[1],
					record.data[1],
					record.word(4),
				)
				&& (record.data[ARGUMENTS_BINDING] == 0
					|| record.data[ARGUMENTS_BINDING] == 1
						&& record.data[0] == CONSTANT
						&& record.data[VAR_DECLARATION] == 0
						&& syntax::span_matches(
							heap,
							record.edges[1],
							record.data[1],
							record.word(4),
							b"arguments",
						))
				&& optional(record.edges[0], Kind::Declaration)
				&& if record.data[0] & IMPORTED != 0 {
					is(record.edges[2], Kind::Import)
						&& if record.edges[3] == Id::NONE {
							record.word(12) == 0 && record.edges[4] == Id::NONE
						} else {
							syntax::valid_cursor(
								heap,
								record.edges[3],
								record.data[2],
							) && syntax::has_span(
								heap,
								record.edges[3],
								record.data[2],
								record.word(12),
							) && optional(record.edges[4], Kind::Binding)
						}
				} else {
					(record.edges[4] == Id::NONE
						|| record.data[VAR_DECLARATION] != 0
							&& heap.get(record.edges[4]).is_some_and(
								|parameter| {
									parameter.kind == Kind::Declaration
										&& parameter.data[0] & PARAMETER != 0
								},
							))
						&& if record.data[0] & HOISTED_FUNCTION != 0 {
							optional(record.edges[2], Kind::Instruction)
								&& optional(
									record.edges[DECLARED_FUNCTION_NAME],
									Kind::Text,
								)
								&& (record.edges[2] == Id::NONE
									|| record.edges[DECLARED_FUNCTION_NAME]
										!= Id::NONE)
						} else {
							record.edges[2] == Id::NONE
								&& record.edges[DECLARED_FUNCTION_NAME]
									== Id::NONE
						}
				}
		}
		Kind::Environment => {
			optional(record.edges[PARENT_SCOPE], Kind::Environment)
				&& optional(record.edges[BINDINGS], Kind::Binding)
				&& crate::linking::valid_aliases(
					heap,
					record.edges[EXPORT_ALIASES],
				)
		}
		Kind::ParameterAccess => {
			optional(record.edges[0], Kind::Operand)
				&& optional(record.edges[1], Kind::Array)
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::Binding => {
			let value = operand(record);
			let deferred = record.data[INITIALIZED] == 0
				&& heap.get(record.edges[DEFINITION]).is_some_and(
					|definition| definition.data[ARGUMENTS_BINDING] != 0,
				);
			record.data[INITIALIZED] <= 1
				&& optional(record.edges[NEXT], Kind::Binding)
				&& is(record.edges[DEFINITION], Kind::Declaration)
				&& (heap.read(record.edges[DEFINITION]).data[PRIVATE_NAME] == 0
					|| heap.read(record.edges[DEFINITION]).data[PRIVATE_NAME]
						== 1
						&& record.data[INITIALIZED] == 1
						&& value.data[0] == intrinsic::SYMBOL
						&& crate::symbol::is_private(heap, value.edges[1]))
				&& if deferred {
					optional(record.edges[ARGUMENTS_CURSOR], Kind::Operand)
						&& (record.edges[ARGUMENTS_OBJECT] == Id::NONE
							&& record.word(ARGUMENTS_COUNT) == 0
							|| heap
								.get(record.edges[ARGUMENTS_OBJECT])
								.is_some_and(|builder| {
									object::is_arguments(builder)
										&& is(
											object::first_property(builder),
											Kind::Property,
										)
										&& record.word(ARGUMENTS_COUNT)
											< heap.end()
								}))
				} else {
					Value::decode(&value).is_some()
						&& intrinsic::valid_operand(heap, value)
				}
		}
		Kind::ScopeSetup => match record.data[0] {
			OPEN => {
				let copy_parameter =
					heap.get(record.edges[NEXT]).is_some_and(|definition| {
						definition.data[VAR_DECLARATION] != 0
							&& definition.edges[4] != Id::NONE
					});
				let cursor_kind = if copy_parameter {
					Kind::Binding
				} else {
					Kind::Operand
				};
				optional(record.edges[NEXT], Kind::Declaration)
					&& is(record.edges[SCOPE], Kind::Environment)
					&& optional(record.edges[ARGUMENTS], Kind::Operand)
					&& optional(record.edges[ARGUMENT_CURSOR], cursor_kind)
					&& (record.edges[REST_ARRAY] == Id::NONE
						|| record.data[LOOKUP_PARAMETER] == 1
							&& is(record.edges[REST_ARRAY], Kind::Array)
							&& heap.get(record.edges[NEXT]).is_some_and(
								|declaration| {
									declaration.data[REST_PARAMETER] != 0
								},
							))
					&& record.data[LOOKUP_PARAMETER]
						<= u8::from(!copy_parameter)
			}
			INITIALIZE => {
				optional(record.edges[NEXT], Kind::Binding)
					&& optional(record.edges[ARGUMENTS], Kind::Environment)
					&& (record.edges[NEXT] != Id::NONE
						|| record.edges[ARGUMENTS] != Id::NONE)
					&& is(record.edges[SCOPE], Kind::Declaration)
			}
			CLONE => {
				optional(record.edges[NEXT], Kind::Binding)
					&& is(record.edges[SCOPE], Kind::Environment)
			}
			_ => false,
		},
		_ => unreachable!(),
	}
}
