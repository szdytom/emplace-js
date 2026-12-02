use super::Step;
use crate::apply_arguments::Request;
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::regexp::operation::{operand, undefined};
use crate::regexp::{
	GLOBAL, Position, STICKY, UNICODE, UNICODE_MODE, UNICODE_SETS, is, optional,
};
use crate::{MemoryError, coercion, intrinsic, object, symbol, text};

const RECEIVER: usize = 0;
const SOURCE: usize = 1;
const CONSTRUCTOR: usize = 2;
const FLAGS: usize = 3;
const TEMP: usize = 4;
const PHASE: usize = 0;
const STICKY_REQUIRED: usize = 1;
const FLAG_BITS: usize = 2;
const OFFSET: usize = 3;

const CONVERT_SOURCE: u8 = 0;
const READ_CONSTRUCTOR: u8 = 1;
const READ_SPECIES: u8 = 2;
const READ_FLAGS: u8 = 3;
const CONVERT_FLAGS: u8 = 4;
const SCAN_FLAGS: u8 = 5;
const COPY_FLAGS: u8 = 6;
const ADD_STICKY: u8 = 7;
const CONSTRUCT: u8 = 8;
const READY: u8 = 9;
const INVALID: u8 = 10;

pub(super) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	source: Id,
	sticky: bool,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::RegExpSpecies);
	state.edges[RECEIVER] = receiver;
	state.edges[SOURCE] = source;
	state.data[STICKY_REQUIRED] = u8::from(sticky);
	heap.allocate(state)
}

pub(super) fn source(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[SOURCE]
}

pub(super) fn receiver(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[RECEIVER])
}

pub(super) fn matcher_id(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[TEMP]
}

pub(super) fn matcher(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(matcher_id(heap, id))
}

pub(super) fn flags(heap: &Heap<'_>, id: Id) -> u8 {
	heap.read(id).data[FLAG_BITS]
}

pub(super) fn ready(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(|state| {
		state.kind == Kind::RegExpSpecies && state.data[PHASE] == READY
	})
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Step>, MemoryError> {
	let mut state = heap.read(id);
	let source = state.edges[SOURCE];
	let receiver = heap.read(state.edges[RECEIVER]);
	let phase = state.data[PHASE];
	let next = match phase {
		CONVERT_SOURCE => Step::Convert(Op::ToString, operand(heap, source)),
		READ_CONSTRUCTOR => Step::Request(Request::Named {
			receiver,
			name: "constructor",
		}),
		READ_SPECIES => Step::Request(Request::Symbol {
			receiver: heap.read(state.edges[CONSTRUCTOR]),
			index: symbol::SPECIES,
		}),
		READ_FLAGS => Step::Request(Request::Named {
			receiver,
			name: "flags",
		}),
		CONVERT_FLAGS => {
			Step::Convert(Op::ToString, heap.read(state.edges[TEMP]))
		}
		SCAN_FLAGS => {
			let position = Position {
				chunk: state.edges[TEMP],
				offset: state.data[OFFSET],
			};
			if let Some((unit, next)) = position.read(heap, false) {
				state.data[FLAG_BITS] |= match unit {
					0x67 => GLOBAL,
					0x75 => UNICODE,
					0x76 => UNICODE_SETS,
					0x79 => STICKY,
					_ => 0,
				};
				state.edges[TEMP] = next.chunk;
				state.data[OFFSET] = next.offset;
			} else if state.data[STICKY_REQUIRED] != 0
				&& state.data[FLAG_BITS] & STICKY == 0
			{
				let writer = text::start_output(heap)?;
				text::append_text(heap, writer, state.edges[FLAGS]);
				state.edges[TEMP] = writer;
				state.data[PHASE] = COPY_FLAGS;
			} else {
				state.data[PHASE] = CONSTRUCT;
			}
			Step::Pending
		}
		COPY_FLAGS => {
			match text::step(heap, state.edges[TEMP]) {
				Ok(text::Build::Running) => {}
				Ok(text::Build::Done(_)) => state.data[PHASE] = ADD_STICKY,
				Err(MemoryError::UnsupportedCapacity) => {
					return Ok(Some(Step::Range));
				}
				Err(error) => return Err(error),
				Ok(text::Build::Invalid) => unreachable!(),
			}
			Step::Pending
		}
		ADD_STICKY => {
			let writer = state.edges[TEMP];
			match text::write_ascii(heap, writer, b"y") {
				Ok(()) => {}
				Err(MemoryError::UnsupportedCapacity) => {
					return Ok(Some(Step::Range));
				}
				Err(error) => return Err(error),
			}
			state.edges[FLAGS] = text::output(heap, writer).edges[1];
			state.edges[TEMP] = Id::NONE;
			state.data[PHASE] = CONSTRUCT;
			Step::Pending
		}
		CONSTRUCT => Step::Construct {
			function: heap.get(state.edges[CONSTRUCTOR]).unwrap_or_else(|| {
				intrinsic::callable_value(intrinsic::Builtin::RegExp)
			}),
			arguments: [receiver, text::operand(state.edges[FLAGS])],
		},
		READY => return Ok(None),
		INVALID => Step::Type,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(Some(next))
}

pub(super) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	state.data[PHASE] = match state.data[PHASE] {
		CONVERT_SOURCE => {
			state.edges[SOURCE] = value.edges[1];
			READ_CONSTRUCTOR
		}
		READ_CONSTRUCTOR if undefined(value) => READ_FLAGS,
		READ_CONSTRUCTOR if coercion::is_primitive(value) => INVALID,
		READ_CONSTRUCTOR => {
			state.edges[CONSTRUCTOR] = slot;
			READ_SPECIES
		}
		READ_SPECIES => {
			state.edges[CONSTRUCTOR] = Id::NONE;
			if object::is_nullish(value) {
				READ_FLAGS
			} else if intrinsic::constructable(heap, value) {
				state.edges[CONSTRUCTOR] = slot;
				READ_FLAGS
			} else {
				INVALID
			}
		}
		READ_FLAGS => {
			state.edges[TEMP] = slot;
			CONVERT_FLAGS
		}
		CONVERT_FLAGS => {
			state.edges[FLAGS] = value.edges[1];
			state.edges[TEMP] = heap.read(value.edges[1]).edges[0];
			SCAN_FLAGS
		}
		CONSTRUCT => {
			state.edges[TEMP] = slot;
			state.edges[FLAGS] = Id::NONE;
			state.edges[CONSTRUCTOR] = Id::NONE;
			READY
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [receiver, source, constructor, flags, temp] = state.edges;
	let phase = state.data[PHASE];
	is(heap, receiver, Kind::Operand)
		&& (if phase == CONVERT_SOURCE {
			optional(heap, source, Kind::Operand)
		} else {
			is(heap, source, Kind::Text)
		})
		&& (if phase == READ_SPECIES {
			is(heap, constructor, Kind::Operand)
		} else {
			optional(heap, constructor, Kind::Operand)
		})
		&& (if (SCAN_FLAGS..=CONSTRUCT).contains(&phase) {
			is(heap, flags, Kind::Text)
		} else {
			flags == Id::NONE
		})
		&& state.data[STICKY_REQUIRED] <= 1
		&& state.data[FLAG_BITS] & !(GLOBAL | STICKY | UNICODE_MODE) == 0
		&& match phase {
			SCAN_FLAGS => (Position {
				chunk: temp,
				offset: state.data[OFFSET],
			})
			.valid(heap),
			CONVERT_FLAGS | READY => is(heap, temp, Kind::Operand),
			COPY_FLAGS | ADD_STICKY => is(heap, temp, Kind::TextBuilder),
			CONVERT_SOURCE..=READ_FLAGS | CONSTRUCT | INVALID => {
				temp == Id::NONE
			}
			_ => false,
		}
}
