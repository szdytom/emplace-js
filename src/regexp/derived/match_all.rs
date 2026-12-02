use super::{Step, iterator, species};
use crate::apply_arguments::{Request, to_length};
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::regexp::{is, operation::scalar};
use crate::{MemoryError, Value};

const SPECIES: usize = 0;
const PENDING: usize = 1;
const PHASE: usize = 0;
const INDEX: usize = 4;
const PREPARE: u8 = 0;
const READ_INDEX: u8 = 1;
const CONVERT_INDEX: u8 = 2;
const SET_INDEX: u8 = 3;
const CREATE: u8 = 4;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	source: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::RegExpMatchAll);
	state.edges[SPECIES] = species::start(heap, receiver, source, false)?;
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let preparation = state.edges[SPECIES];
	let step = match state.data[PHASE] {
		PREPARE => {
			if let Some(step) = species::step(heap, preparation)? {
				return Ok(step);
			}
			state.data[PHASE] = READ_INDEX;
			heap.write(id, state);
			Step::Pending
		}
		READ_INDEX => Step::Request(Request::Named {
			receiver: species::receiver(heap, preparation),
			name: "lastIndex",
		}),
		CONVERT_INDEX => {
			Step::Convert(Op::Positive, heap.read(state.edges[PENDING]))
		}
		SET_INDEX => Step::Request(Request::SetNamed {
			receiver: species::matcher(heap, preparation),
			name: "lastIndex",
			value: scalar(Value::Number(state.number(INDEX) as f64)),
		}),
		CREATE => {
			let matcher = species::matcher_id(heap, preparation);
			let source = species::source(heap, preparation);
			let flags = species::flags(heap, preparation);
			Step::Done(iterator::create(heap, matcher, source, flags)?)
		}
		_ => unreachable!(),
	};
	Ok(step)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	state.data[PHASE] = match state.data[PHASE] {
		PREPARE => {
			species::receive(heap, state.edges[SPECIES], slot);
			return value.edges[0];
		}
		READ_INDEX => {
			state.edges[PENDING] = slot;
			CONVERT_INDEX
		}
		CONVERT_INDEX => {
			state.set_number(
				INDEX,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
			state.edges[PENDING] = Id::NONE;
			SET_INDEX
		}
		SET_INDEX => CREATE,
		_ => unreachable!(),
	};
	heap.write(id, state);
	value.edges[0]
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [preparation, pending, ..] = state.edges;
	let phase = state.data[PHASE];
	phase <= CREATE
		&& is(heap, preparation, Kind::RegExpSpecies)
		&& (phase == PREPARE || species::ready(heap, preparation))
		&& state.edges[2..].iter().all(|&edge| edge == Id::NONE)
		&& state.number(INDEX) <= crate::array_output::MAX_LENGTH
		&& if phase == CONVERT_INDEX {
			is(heap, pending, Kind::Operand)
		} else {
			pending == Id::NONE
		}
}
