use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, array, intrinsic, object};

const TARGET: usize = 0;
const RECEIVER: usize = 1;
const ARGUMENTS: usize = 2;
const ARRAY: usize = 3;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	receiver: Id,
	arguments: Id,
	construct: bool,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::ProxyCall);
	state.data[0] = u8::from(construct);
	state.edges[TARGET] = target;
	state.edges[RECEIVER] = receiver;
	state.edges[ARGUMENTS] = arguments;
	heap.allocate(state)
}

pub(crate) fn begin_arguments(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<(), MemoryError> {
	let mut state = heap.read(id);
	state.edges[ARRAY] = array::allocate(heap, 0)?;
	heap.write(id, state);
	Ok(())
}

pub(crate) fn forward(heap: &Heap<'_>, id: Id) -> (Record, Id, Id) {
	let state = heap.read(id);
	(
		heap.read(state.edges[TARGET]),
		state.edges[RECEIVER],
		state.edges[ARGUMENTS],
	)
}

pub(crate) fn arguments_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<[Record; 3]>, MemoryError> {
	let mut state = heap.read(id);
	let list = state.edges[ARRAY];
	if let Some(argument) = heap.get(state.edges[ARGUMENTS]) {
		array::append(heap, list, Some(argument))?;
		state.edges[ARGUMENTS] = argument.edges[0];
		heap.write(id, state);
		Ok(None)
	} else {
		let target = heap.read(state.edges[TARGET]);
		let array = object::from_id(heap, list).unwrap();
		let receiver = state.edges[RECEIVER];
		let args = if state.data[0] != 0 {
			[
				target,
				array,
				object::constructor_reference(heap, receiver).unwrap(),
			]
		} else {
			[
				target,
				heap.get(receiver).unwrap_or(Record::new(Kind::Operand)),
				array,
			]
		};
		Ok(Some(args))
	}
}

pub(crate) fn valid_stage(
	heap: &Heap<'_>,
	id: Id,
	construct: u8,
	building: bool,
) -> bool {
	heap.get(id).is_some_and(|state| {
		state.kind == Kind::ProxyCall
			&& state.data[0] == construct
			&& (!building || state.edges[ARRAY] != Id::NONE)
	})
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|value| value.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let receiver = state.edges[RECEIVER];
	state.data[0] <= 1
		&& heap.get(state.edges[TARGET]).is_some_and(|target| {
			target.kind == Kind::Operand
				&& intrinsic::callable(target)
				&& (state.data[0] == 0
					|| intrinsic::constructable(heap, target))
		})
		&& if state.data[0] != 0 {
			object::valid_constructor_reference(heap, receiver)
		} else {
			optional(receiver, Kind::Operand)
		}
		&& optional(state.edges[ARGUMENTS], Kind::Operand)
		&& optional(state.edges[ARRAY], Kind::Array)
		&& state.edges[4] == Id::NONE
}
