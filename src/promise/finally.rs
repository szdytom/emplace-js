use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, object};

const CONSTRUCTOR: usize = 0;
const CALLBACK: usize = 1;

pub(crate) fn handlers(
	heap: &mut Heap<'_>,
	constructor: Id,
	mut callback: Record,
) -> Result<[Record; 2], MemoryError> {
	intrinsic::detach_receiver(&mut callback);
	callback.edges[0] = Id::NONE;
	if !intrinsic::callable(callback) {
		return Ok([callback; 2]);
	}
	let prototype = object::function_prototype_intrinsic(heap)?;
	heap.require(4)?;
	let mut context = Record::new(Kind::PromiseFinallyContext);
	context.edges[CONSTRUCTOR] = constructor;
	context.edges[CALLBACK] = heap.allocate(callback)?;
	let context = heap.allocate(context)?;
	Ok([
		object::allocate_builtin_closure(
			heap,
			Builtin::PromiseFinallyFulfilled,
			prototype,
			context,
		)?,
		object::allocate_builtin_closure(
			heap,
			Builtin::PromiseFinallyRejected,
			prototype,
			context,
		)?,
	])
}

pub(crate) fn constructor(heap: &Heap<'_>, context: Id) -> Record {
	heap.get(heap.read(context).edges[CONSTRUCTOR])
		.unwrap_or_else(intrinsic::promise_constructor)
}

pub(crate) fn callback(heap: &Heap<'_>, context: Id) -> Record {
	heap.read(heap.read(context).edges[CALLBACK])
}

pub(crate) fn thunk(
	heap: &mut Heap<'_>,
	value: Id,
	reject: bool,
) -> Result<Record, MemoryError> {
	let prototype = object::function_prototype_intrinsic(heap)?;
	heap.require(2)?;
	let mut value = heap
		.get(value)
		.unwrap_or_else(|| Record::new(Kind::Operand));
	intrinsic::detach_receiver(&mut value);
	value.edges[0] = Id::NONE;
	let value = heap.allocate(value)?;
	object::allocate_builtin_closure(
		heap,
		if reject {
			Builtin::PromiseFinallyThrow
		} else {
			Builtin::PromiseFinallyValue
		},
		prototype,
		value,
	)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [constructor, callback, a, b, c] = state.edges;
	(constructor == Id::NONE
		|| heap.get(constructor).is_some_and(|value| {
			value.kind == Kind::Operand
				&& intrinsic::valid_operand(heap, value)
				&& intrinsic::constructable(heap, value)
		}))
		&& heap.get(callback).is_some_and(|value| {
			value.kind == Kind::Operand && intrinsic::callable(value)
		})
		&& [a, b, c] == [Id::NONE; 3]
}
