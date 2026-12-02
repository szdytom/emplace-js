use super::*;
use crate::array;

const ARRAY: usize = 0;
const INDICES_ARRAY: usize = 1;
const EVENT: usize = 2;
const WRITER: usize = 3;
const CHUNK: usize = 4;
const MODE: usize = 0;
const OFFSET: usize = 1;
const GROUP: usize = 4;
const START: usize = 8;
const END: usize = 12;
const INDEX: usize = 16;
const FIND_END: u8 = 0;
const FIND_START: u8 = 1;
const COPY: u8 = 2;

pub(super) fn start(
	heap: &mut Heap<'_>,
	input: Id,
	flags: u8,
	start: u32,
	end: u32,
) -> Result<Id, MemoryError> {
	let indices = flags & INDICES != 0;
	heap.require(if indices { 13 } else { 8 })?;
	let output = array::allocate(heap, 0)?;
	let undefined = Record::new(Kind::Operand);
	let mut index = undefined;
	Value::Number(f64::from(start)).encode(&mut index);
	for (key, value) in [
		("index", index),
		("input", text::operand(input)),
		("groups", undefined),
	] {
		object::add_intrinsic_property(
			heap,
			output,
			key,
			value,
			object::DATA_ATTRIBUTES,
		)?;
	}
	let mut state = Record::new(Kind::RegExpResult);
	state.edges[ARRAY] = output;
	if indices {
		let indices = array::allocate(heap, 0)?;
		object::add_intrinsic_property(
			heap,
			indices,
			"groups",
			undefined,
			object::DATA_ATTRIBUTES,
		)?;
		object::add_intrinsic_property(
			heap,
			output,
			"indices",
			object::from_id(heap, indices).unwrap(),
			object::DATA_ATTRIBUTES,
		)?;
		state.edges[INDICES_ARRAY] = indices;
	}
	prepare_copy(heap, &mut state, input, start, end);
	heap.allocate(state)
}

fn prepare_copy(
	heap: &Heap<'_>,
	state: &mut Record,
	input: Id,
	start: u32,
	end: u32,
) {
	state.edges[CHUNK] = heap.read(input).edges[0];
	state.data[OFFSET] = 0;
	state.data[MODE] = COPY;
	state.set_word(START, start);
	state.set_word(END, end);
	state.set_word(INDEX, 0);
}

fn append(
	heap: &mut Heap<'_>,
	state: &mut Record,
	captures: Id,
	value: Record,
	matched: bool,
) -> Result<(), MemoryError> {
	let indices = state.edges[INDICES_ARRAY];
	heap.require(
		1 + u32::from(indices != Id::NONE) * if matched { 4 } else { 1 },
	)?;
	array::append(heap, state.edges[ARRAY], Some(value))?;
	if indices != Id::NONE {
		let mut pair = Record::new(Kind::Operand);
		if matched {
			let array = array::allocate(heap, 0)?;
			for offset in [START, END] {
				let mut index = Record::new(Kind::Operand);
				Value::Number(f64::from(state.word(offset))).encode(&mut index);
				array::append(heap, array, Some(index))?;
			}
			pair = object::from_id(heap, array).unwrap();
		}
		array::append(heap, indices, Some(pair))?;
	}
	state.edges[EVENT] = captures;
	state.edges[WRITER] = Id::NONE;
	state.edges[CHUNK] = Id::NONE;
	state.data[OFFSET] = 0;
	state.data[MODE] = FIND_END;
	state.set_word(GROUP, state.word(GROUP) + 1);
	Ok(())
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	input: Id,
	captures: Id,
	count: u32,
) -> Result<Option<Record>, MemoryError> {
	let mut state = heap.read(id);
	let group = state.word(GROUP);
	if group > count {
		return Ok(object::from_id(heap, state.edges[ARRAY]));
	}
	if state.data[MODE] == COPY {
		let writer = state.edges[WRITER];
		let position = state.word(INDEX);
		if writer == Id::NONE {
			state.edges[WRITER] = text::start_output(heap)?;
		} else if position < state.word(END) {
			let (unit, chunk, offset) =
				text::read_unit(heap, state.edges[CHUNK], state.data[OFFSET]);
			if position >= state.word(START) {
				text::write_short_units(heap, writer, &[unit])?;
			}
			state.edges[CHUNK] = chunk;
			state.data[OFFSET] = offset;
			state.set_word(INDEX, position + 1);
		} else {
			append(
				heap,
				&mut state,
				captures,
				text::output(heap, writer),
				true,
			)?;
		}
	} else {
		use matching::CapturePart;
		let (part, next) = matching::capture(heap, state.edges[EVENT], group);
		state.edges[EVENT] = next;
		match part {
			CapturePart::End(end) if state.data[MODE] == FIND_END => {
				state.set_word(END, end);
				state.data[MODE] = FIND_START;
			}
			CapturePart::Start(start, _) if state.data[MODE] == FIND_START => {
				let end = state.word(END);
				prepare_copy(heap, &mut state, input, start, end);
			}
			CapturePart::Missing => {
				append(
					heap,
					&mut state,
					captures,
					Record::new(Kind::Operand),
					false,
				)?;
			}
			_ => {}
		}
	}
	heap.write(id, state);
	Ok(None)
}

pub(super) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let position = Position {
		chunk: record.edges[CHUNK],
		offset: record.data[OFFSET],
	};
	is(heap, record.edges[ARRAY], Kind::Array)
		&& optional(heap, record.edges[INDICES_ARRAY], Kind::Array)
		&& optional(heap, record.edges[EVENT], Kind::RegExpCapture)
		&& match record.data[MODE] {
			COPY => {
				position.valid(heap)
					&& optional(heap, record.edges[WRITER], Kind::TextBuilder)
					&& record.word(INDEX) <= record.word(END)
					&& record.word(START) <= record.word(END)
					&& (record.word(INDEX) == record.word(END)
						|| position.chunk != Id::NONE)
			}
			FIND_START | FIND_END => {
				record.edges[WRITER] == Id::NONE
					&& record.edges[CHUNK] == Id::NONE
					&& record.data[OFFSET] == 0
			}
			_ => false,
		}
}
