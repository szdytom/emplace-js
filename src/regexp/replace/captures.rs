use super::Step;
use crate::apply_arguments::{Request, to_length};
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, intrinsic, text};

const MATCHED: usize = 0;
const HEAD: usize = 1;
const TAIL: usize = 2;
const GROUPS: usize = 3;
const PENDING: usize = 4;
const PHASE: usize = 0;
const CAPTURE_COUNT: usize = 8;
const NEXT_CAPTURE: usize = 16;
const POSITION: usize = 24;

const READ_LENGTH: u8 = 0;
const CONVERT_LENGTH: u8 = 1;
const READ_MATCH: u8 = 2;
const CONVERT_MATCH: u8 = 3;
const READ_INDEX: u8 = 4;
const CONVERT_INDEX: u8 = 5;
const READ_CAPTURE: u8 = 6;
const CONVERT_CAPTURE: u8 = 7;
const READ_GROUPS: u8 = 8;
const DONE: u8 = 9;

pub(super) fn start(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	heap.allocate(Record::new(Kind::RegExpReplaceMatch))
}

pub(super) fn step(heap: &Heap<'_>, id: Id, result: Record) -> Option<Step> {
	let state = heap.read(id);
	let current = state.number(NEXT_CAPTURE);
	let request = match state.data[PHASE] {
		READ_LENGTH => Request::Length(result),
		READ_MATCH => Request::Element {
			receiver: result,
			index: 0,
		},
		READ_INDEX => Request::Named {
			receiver: result,
			name: "index",
		},
		READ_CAPTURE => Request::Element {
			receiver: result,
			index: current,
		},
		READ_GROUPS => Request::Named {
			receiver: result,
			name: "groups",
		},
		CONVERT_MATCH | CONVERT_CAPTURE => {
			return Some(Step::Convert(
				Op::ToString,
				heap.read(state.edges[PENDING]),
			));
		}
		CONVERT_LENGTH | CONVERT_INDEX => {
			return Some(Step::Convert(
				Op::Positive,
				heap.read(state.edges[PENDING]),
			));
		}
		DONE => return None,
		_ => unreachable!(),
	};
	Some(Step::Request(request))
}

pub(super) fn matched(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[MATCHED]
}

pub(super) fn position(heap: &Heap<'_>, id: Id) -> u32 {
	heap.read(id).word(POSITION)
}

pub(super) fn count(heap: &Heap<'_>, id: Id) -> u64 {
	heap.read(id).number(CAPTURE_COUNT)
}

pub(super) fn groups(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[GROUPS]
}

pub(super) fn capture_text(heap: &Heap<'_>, id: Id, capture: u8) -> Id {
	let mut item = heap.read(id).edges[HEAD];
	for _ in 0..capture {
		item = heap.read(item).edges[0];
	}
	heap.read(item).edges[1]
}

fn append(heap: &mut Heap<'_>, state: &mut Record, slot: Id) {
	let mut value = heap.read(slot);
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	if let Some(mut tail) = heap.get(state.edges[TAIL]) {
		tail.edges[0] = slot;
		heap.write(state.edges[TAIL], tail);
	} else {
		state.edges[HEAD] = slot;
	}
	state.edges[TAIL] = slot;
}

pub(super) fn callback_arguments(
	heap: &mut Heap<'_>,
	id: Id,
	source: Id,
) -> Result<Id, MemoryError> {
	let mut state = heap.read(id);
	heap.require(2)?;
	let mut index = Record::new(Kind::Operand);
	Value::Number(f64::from(state.word(POSITION))).encode(&mut index);
	let index = heap.allocate(index)?;
	let text = heap.allocate(text::operand(source))?;
	append(heap, &mut state, index);
	append(heap, &mut state, text);
	let groups = state.edges[GROUPS];
	if groups != Id::NONE {
		append(heap, &mut state, groups);
	}
	heap.write(id, state);
	Ok(state.edges[HEAD])
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

fn next_capture(state: &mut Record) -> u8 {
	let next = state.number(NEXT_CAPTURE) + 1;
	state.set_number(NEXT_CAPTURE, next);
	if next > state.number(CAPTURE_COUNT) {
		READ_GROUPS
	} else {
		READ_CAPTURE
	}
}

pub(super) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id, source_len: u32) {
	let mut state = heap.read(id);
	let phase = state.data[PHASE];
	let value = heap.read(slot);
	state.data[PHASE] = match phase {
		READ_LENGTH | READ_MATCH | READ_INDEX => {
			state.edges[PENDING] = slot;
			phase + 1
		}
		CONVERT_LENGTH => {
			let length = to_length(Value::decode(&value).unwrap().numeric());
			state.set_number(CAPTURE_COUNT, length.saturating_sub(1));
			state.edges[PENDING] = Id::NONE;
			READ_MATCH
		}
		CONVERT_MATCH => {
			state.edges[MATCHED] = value.edges[1];
			state.edges[PENDING] = Id::NONE;
			append(heap, &mut state, slot);
			READ_INDEX
		}
		CONVERT_INDEX => {
			let position = coercion::integer_or_infinity(
				Value::decode(&value).unwrap().numeric(),
			);
			state.set_word(
				POSITION,
				position.clamp(0.0, f64::from(source_len)) as u32,
			);
			state.edges[PENDING] = Id::NONE;
			next_capture(&mut state)
		}
		READ_CAPTURE if !undefined(value) => {
			state.edges[PENDING] = slot;
			CONVERT_CAPTURE
		}
		READ_CAPTURE | CONVERT_CAPTURE => {
			append(heap, &mut state, slot);
			state.edges[PENDING] = Id::NONE;
			next_capture(&mut state)
		}
		READ_GROUPS => {
			if !undefined(value) {
				state.edges[GROUPS] = slot;
			}
			DONE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let [matched, head, tail, groups, pending] = state.edges;
	let phase = state.data[PHASE];
	let count = state.number(CAPTURE_COUNT);
	let current = state.number(NEXT_CAPTURE);
	phase <= DONE
		&& count < crate::array_output::MAX_LENGTH
		&& current <= count + 1
		&& (phase < READ_CAPTURE || current > 0)
		&& (!matches!(phase, READ_CAPTURE | CONVERT_CAPTURE)
			|| current <= count)
		&& if phase >= READ_INDEX {
			is(matched, Kind::Text)
				&& is(head, Kind::Operand)
				&& is(tail, Kind::Operand)
		} else {
			matched == Id::NONE && head == Id::NONE && tail == Id::NONE
		}
		&& (groups == Id::NONE || phase == DONE && is(groups, Kind::Operand))
		&& if matches!(
			phase,
			CONVERT_LENGTH | CONVERT_MATCH | CONVERT_INDEX | CONVERT_CAPTURE
		) {
			is(pending, Kind::Operand)
		} else {
			pending == Id::NONE
		}
}
