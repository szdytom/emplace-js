pub(crate) mod iterator;
pub(crate) mod match_all;
mod species;
pub(crate) mod split;
pub(crate) mod string_match_all;

use crate::MemoryError;
use crate::apply_arguments::Request;
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};

pub(crate) enum Step {
	Pending,
	Request(Request),
	Convert(Op, Record),
	Construct {
		function: Record,
		arguments: [Record; 2],
	},
	Exec {
		receiver: Record,
		input: Record,
	},
	Call {
		method: Record,
		receiver: Record,
		argument: Record,
	},
	CreateGlobal {
		pattern: Record,
		flags: Record,
	},
	Done(Record),
	Type,
	Range,
}

pub(crate) fn exec_method() -> Record {
	let mut method =
		crate::intrinsic::callable_value(crate::intrinsic::Builtin::RegExpExec);
	method.data[3] = super::operation::INTERNAL_CALL;
	method
}

pub(crate) fn create_method() -> Record {
	let mut method =
		crate::intrinsic::callable_value(crate::intrinsic::Builtin::RegExp);
	method.data[3] = super::operation::INTERNAL_CALL;
	method
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	kind: Kind,
) -> Result<Step, MemoryError> {
	match kind {
		Kind::RegExpSplit => split::step(heap, id),
		Kind::RegExpMatchAll => match_all::step(heap, id),
		Kind::RegExpIterator => iterator::step(heap, id),
		Kind::StringMatchAll => string_match_all::step(heap, id),
		_ => unreachable!(),
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	match heap.read(id).kind {
		Kind::RegExpSplit => split::receive(heap, id, slot),
		Kind::RegExpMatchAll => match_all::receive(heap, id, slot),
		Kind::RegExpIterator => iterator::receive(heap, id, slot),
		Kind::StringMatchAll => string_match_all::receive(heap, id, slot),
		_ => unreachable!(),
	}
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	match state.kind {
		Kind::RegExpSpecies => species::valid(heap, state),
		Kind::RegExpMatchAll => match_all::valid(heap, state),
		Kind::RegExpIterator => iterator::valid(heap, state),
		Kind::StringMatchAll => string_match_all::valid(heap, state),
		_ => split::valid(heap, state),
	}
}
