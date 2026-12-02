mod captures;
mod render;
mod template;

use super::operation::{INTERNAL_CALL, operand};
use super::*;
use crate::apply_arguments::Request;
use crate::compiler::Op;

const RECEIVER: usize = 0;
const SOURCE: usize = 1;
const REPLACEMENT: usize = 2;
const RESULTS: usize = 3;
const RENDERER: usize = 4;
const PHASE: usize = 0;

const CONVERT_SOURCE: u8 = 0;
const CHOOSE_REPLACEMENT: u8 = 1;
const CONVERT_REPLACEMENT: u8 = 2;
const COLLECT: u8 = 3;
const PREPARE_RENDER: u8 = 4;
const RENDER: u8 = 5;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Convert(Op, Record),
	Collect {
		method: Record,
		receiver: Record,
		input: Record,
	},
	Call {
		function: Record,
		arguments: Id,
	},
	Done(Record),
	Type,
	Range,
}

fn append_unit(
	heap: &mut Heap<'_>,
	writer: Id,
	unit: u16,
) -> Result<bool, MemoryError> {
	match text::write_point(heap, writer, u32::from(unit)) {
		Ok(()) => Ok(true),
		Err(MemoryError::UnsupportedCapacity) => Ok(false),
		Err(error) => Err(error),
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::RegExpReplace);
	state.edges[RECEIVER] = receiver;
	state.edges[SOURCE] = arguments;
	state.edges[REPLACEMENT] = operand(heap, arguments).edges[0];
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let source = state.edges[SOURCE];
	let replacement = state.edges[REPLACEMENT];
	let step = match state.data[PHASE] {
		CONVERT_SOURCE => Step::Convert(Op::ToString, operand(heap, source)),
		CHOOSE_REPLACEMENT => {
			state.data[PHASE] =
				if intrinsic::callable(operand(heap, replacement)) {
					COLLECT
				} else {
					CONVERT_REPLACEMENT
				};
			Step::Pending
		}
		CONVERT_REPLACEMENT => {
			Step::Convert(Op::ToString, operand(heap, replacement))
		}
		COLLECT => {
			let mut method = intrinsic::callable_value(Builtin::RegExpMatch);
			method.data[3] = INTERNAL_CALL;
			Step::Collect {
				method,
				receiver: heap.read(state.edges[RECEIVER]),
				input: text::operand(source),
			}
		}
		PREPARE_RENDER => {
			let results =
				crate::array::first_item(heap.read(state.edges[RESULTS]));
			if results == Id::NONE {
				return Ok(Step::Done(text::operand(source)));
			}
			state.edges[RENDERER] = render::start(heap, source, results)?;
			state.edges[RESULTS] = Id::NONE;
			state.data[PHASE] = RENDER;
			Step::Pending
		}
		RENDER => {
			return render::step(
				heap,
				state.edges[RENDERER],
				source,
				replacement,
			);
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(step)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	state.data[PHASE] = match state.data[PHASE] {
		CONVERT_SOURCE => {
			state.edges[SOURCE] = value.edges[1];
			CHOOSE_REPLACEMENT
		}
		CONVERT_REPLACEMENT => {
			state.edges[REPLACEMENT] = value.edges[1];
			COLLECT
		}
		COLLECT => {
			state.edges[RESULTS] = value.edges[1];
			PREPARE_RENDER
		}
		RENDER => {
			render::receive(
				heap,
				state.edges[RENDERER],
				slot,
				state.edges[SOURCE],
			);
			return value.edges[0];
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	value.edges[0]
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	match state.kind {
		Kind::RegExpReplaceRender => return render::valid(heap, state),
		Kind::RegExpReplaceMatch => return captures::valid(heap, state),
		Kind::RegExpReplaceTemplate => return template::valid(heap, state),
		_ => {}
	}
	let [receiver, source, replacement, results, renderer] = state.edges;
	let phase = state.data[PHASE];
	is(heap, receiver, Kind::Operand)
		&& (if phase == CONVERT_SOURCE {
			optional(heap, source, Kind::Operand)
		} else {
			is(heap, source, Kind::Text)
		})
		&& match phase {
			CONVERT_SOURCE..=CONVERT_REPLACEMENT => {
				optional(heap, replacement, Kind::Operand)
			}
			COLLECT..=RENDER => {
				is(heap, replacement, Kind::Text)
					|| is(heap, replacement, Kind::Operand)
						&& heap
							.get(replacement)
							.is_some_and(intrinsic::callable)
			}
			_ => false,
		}
		&& (if phase == PREPARE_RENDER {
			is(heap, results, Kind::Array)
		} else {
			results == Id::NONE
		})
		&& (if phase == RENDER {
			is(heap, renderer, Kind::RegExpReplaceRender)
				&& render::valid_with_source(heap, renderer, source)
		} else {
			renderer == Id::NONE
		})
}
