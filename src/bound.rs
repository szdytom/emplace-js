use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, object, text};

const TARGET: usize = 0;
const RECEIVER: usize = 1;
const PREFIX: usize = 2;
pub(crate) const PROPERTIES: usize = 3;

const FUNCTION: usize = 0;
const NEXT: usize = 1;
const HEAD: usize = 2;
const TAIL: usize = 3;

pub(crate) fn operand(id: Id) -> Record {
	let mut operand = intrinsic::callable_value(Builtin::BoundFunction);
	operand.edges[1] = id;
	operand
}

pub(crate) fn create(
	heap: &mut Heap<'_>,
	target: Id,
	receiver: Id,
) -> Result<Record, MemoryError> {
	let mut bound = Record::new(Kind::BoundFunction);
	bound.edges[TARGET] = target;
	bound.edges[RECEIVER] = receiver;
	bound.edges[PREFIX] =
		heap.get(receiver).map_or(Id::NONE, |value| value.edges[0]);
	bound.data[0] = u8::from(intrinsic::constructable(heap, heap.read(target)));
	Ok(operand(heap.allocate(bound)?))
}

pub(crate) fn target(function: Record) -> Id {
	function.edges[TARGET]
}

pub(crate) fn constructable(function: Record) -> bool {
	function.data[0] != 0
}

pub(crate) fn length(value: Record, arg_count: f64) -> f64 {
	let Some(Value::Number(number)) = (value.data[0] == intrinsic::PRIMITIVE)
		.then(|| Value::decode(&value))
		.flatten()
	else {
		return 0.0;
	};
	if number.is_nan() || number <= 0.0 {
		0.0
	} else if number == f64::INFINITY {
		f64::INFINITY
	} else {
		(libm::trunc(number) - arg_count).max(0.0)
	}
}

pub(crate) fn finish(
	heap: &mut Heap<'_>,
	target: Id,
	receiver: Id,
	length: f64,
	name: Id,
) -> Result<Record, MemoryError> {
	heap.require(8)?;
	let function = create(heap, target, receiver)?;
	let id = function.edges[1];
	object::add_intrinsic_property(
		heap,
		id,
		"length",
		intrinsic::number_operand(length),
		object::CONFIGURABLE,
	)?;
	object::add_intrinsic_property(
		heap,
		id,
		"name",
		text::operand(name),
		object::CONFIGURABLE,
	)?;
	Ok(function)
}

pub(crate) fn start_call(
	heap: &mut Heap<'_>,
	function: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::BoundCall);
	state.edges[FUNCTION] = function;
	state.edges[NEXT] = heap.read(function).edges[PREFIX];
	heap.allocate(state)
}

pub(crate) fn call_step(
	heap: &mut Heap<'_>,
	id: Id,
	arguments: Id,
	construct: bool,
) -> Result<Option<(Record, Id)>, MemoryError> {
	let mut state = heap.read(id);
	if let Some(mut operand) = heap.get(state.edges[NEXT]) {
		state.edges[NEXT] = operand.edges[0];
		operand.edges[0] = Id::NONE;
		let next = heap.allocate(operand)?;
		let tail = state.edges[TAIL];
		if let Some(mut previous) = heap.get(tail) {
			previous.edges[0] = next;
			heap.write(tail, previous);
		} else {
			state.edges[HEAD] = next;
		}
		state.edges[TAIL] = next;
		heap.write(id, state);
		return Ok(None);
	}
	let function = heap.read(state.edges[FUNCTION]);
	let mut target = heap.read(target(function));
	if !construct {
		intrinsic::bind_explicit_receiver(
			heap,
			&mut target,
			function.edges[RECEIVER],
		);
	}
	let tail = state.edges[TAIL];
	let arguments = if let Some(mut last) = heap.get(tail) {
		heap.require(1)?;
		last.edges[0] = arguments;
		heap.write(tail, last);
		state.edges[HEAD]
	} else {
		arguments
	};
	Ok(Some((target, arguments)))
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|value| value.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::BoundFunction => {
			record.data[0] <= 1
				&& record.data[crate::object::NON_EXTENSIBLE] <= 1
				&& heap.get(target(record)).is_some_and(|target| {
					target.kind == Kind::Operand && intrinsic::callable(target)
				})
				&& optional(record.edges[RECEIVER], Kind::Operand)
				&& optional(record.edges[PREFIX], Kind::Operand)
				&& optional(record.edges[PROPERTIES], Kind::Property)
				&& record.edges[4] == Id::NONE
		}
		Kind::BoundCall => {
			is(record.edges[FUNCTION], Kind::BoundFunction)
				&& optional(record.edges[NEXT], Kind::Operand)
				&& optional(record.edges[HEAD], Kind::Operand)
				&& optional(record.edges[TAIL], Kind::Operand)
				&& (record.edges[HEAD] == Id::NONE)
					== (record.edges[TAIL] == Id::NONE)
				&& record.edges[4] == Id::NONE
		}
		_ => unreachable!(),
	}
}
