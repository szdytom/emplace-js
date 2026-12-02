mod species;
pub(crate) mod split;

use crate::apply_arguments::Request;
use crate::compiler::Op;
use crate::heap::{Heap, Kind, Record};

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

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	match state.kind {
		Kind::RegExpSpecies => species::valid(heap, state),
		_ => split::valid(heap, state),
	}
}
