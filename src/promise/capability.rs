use super::{operand, resolver, resolving_function};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, object, text};

const CONSTRUCTOR: usize = 0;
const PROMISE: usize = 1;
const RESOLVE: usize = 2;
const REJECT: usize = 3;
const EXECUTOR: usize = 4;

pub(crate) enum Step {
	Pending,
	Construct {
		constructor: Record,
		executor: Record,
	},
	Ready,
	Type,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	constructor: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::PromiseCapability);
	state.edges[CONSTRUCTOR] = constructor;
	heap.allocate(state)
}

fn default(heap: &mut Heap<'_>, state: &mut Record) -> Result<(), MemoryError> {
	heap.require(5)?;
	let promise = heap.allocate(Record::new(Kind::Promise))?;
	let cell = resolver(heap, promise)?;
	state.edges[PROMISE] = heap.allocate(operand(promise))?;
	state.edges[RESOLVE] = heap
		.allocate(resolving_function(cell, Builtin::PromiseResolveFunction))?;
	state.edges[REJECT] = heap
		.allocate(resolving_function(cell, Builtin::PromiseRejectFunction))?;
	Ok(())
}

pub(crate) fn builtin_function(
	heap: &mut Heap<'_>,
	builtin: Builtin,
	prototype: Id,
	internal: Id,
	length: f64,
) -> Result<Record, MemoryError> {
	heap.require(6)?;
	let id = object::allocate_builtin(heap, builtin, 0, prototype, Id::NONE)?;
	let mut function = heap.read(id);
	function.edges[object::INTERNAL] = internal;
	heap.write(id, function);
	let mut arity = Record::new(Kind::Operand);
	Value::Number(length).encode(&mut arity);
	object::add_intrinsic_property(
		heap,
		id,
		"length",
		arity,
		object::CONFIGURABLE,
	)?;
	let name = text::operand(text::ascii(heap, "")?);
	object::add_intrinsic_property(
		heap,
		id,
		"name",
		name,
		object::CONFIGURABLE,
	)?;
	Ok(object::from_id(heap, id).unwrap())
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	if state.edges[PROMISE] != Id::NONE {
		return Ok(
			if [RESOLVE, REJECT].into_iter().all(|field| {
				heap.get(state.edges[field])
					.is_some_and(intrinsic::callable)
			}) {
				Step::Ready
			} else {
				Step::Type
			},
		);
	}
	let constructor = heap.read(state.edges[CONSTRUCTOR]);
	if !intrinsic::constructable(heap, constructor) {
		return Ok(Step::Type);
	}
	if intrinsic::is_promise_constructor(constructor) {
		default(heap, &mut state)?;
		heap.write(id, state);
		return Ok(Step::Ready);
	}
	if let Some(executor) = object::from_id(heap, state.edges[EXECUTOR]) {
		return Ok(Step::Construct {
			constructor,
			executor,
		});
	}
	let prototype = object::function_prototype_intrinsic(heap)?;
	state.edges[EXECUTOR] = builtin_function(
		heap,
		Builtin::PromiseCapabilityExecutor,
		prototype,
		id,
		2.0,
	)?
	.edges[1];
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, promise: Id) {
	let mut state = heap.read(id);
	state.edges[PROMISE] = promise;
	state.edges[EXECUTOR] = Id::NONE;
	heap.write(id, state);
}

fn undefined(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_none_or(|value| {
		value.data[0] == intrinsic::PRIMITIVE
			&& Value::decode(&value) == Some(Value::Undefined)
	})
}

pub(crate) fn assign(heap: &mut Heap<'_>, id: Id, arguments: Id) -> bool {
	let mut state = heap.read(id);
	if !undefined(heap, state.edges[RESOLVE])
		|| !undefined(heap, state.edges[REJECT])
	{
		return false;
	}
	state.edges[RESOLVE] = arguments;
	state.edges[REJECT] =
		heap.get(arguments).map_or(Id::NONE, |value| value.edges[0]);
	heap.write(id, state);
	true
}

pub(crate) fn promise(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[PROMISE])
}

pub(crate) fn constructor(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[CONSTRUCTOR])
}

pub(crate) fn settlement(heap: &Heap<'_>, id: Id, reject: bool) -> Record {
	heap.read(heap.read(id).edges[if reject { REJECT } else { RESOLVE }])
}

pub(crate) fn with_resolvers(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Record, MemoryError> {
	heap.require(7)?;
	let result = object::wrap(heap, None)?;
	for (key, value) in [
		("promise", promise(heap, id)),
		("resolve", settlement(heap, id, false)),
		("reject", settlement(heap, id, true)),
	] {
		object::add_intrinsic_property(
			heap,
			result.edges[1],
			key,
			value,
			object::DATA_ATTRIBUTES,
		)?;
	}
	Ok(result)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [constructor, promise, resolve, reject, executor] = state.edges;
	let operand = |id| {
		heap.get(id)
			.is_some_and(|record| record.kind == Kind::Operand)
	};
	operand(constructor)
		&& (promise == Id::NONE || executor == Id::NONE && operand(promise))
		&& (resolve == Id::NONE || operand(resolve))
		&& (reject == Id::NONE || operand(reject))
		&& (executor == Id::NONE
			|| heap
				.get(executor)
				.is_some_and(|entry| entry.kind == Kind::BuiltinObject))
}
