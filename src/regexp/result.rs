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
const NAMED: u8 = 3;
const UPDATE_NAMED: u8 = 4;
const FIND_OTHER: u8 = 5;
const UPDATE_NAME: usize = 0;
const PROPERTY: usize = 1;
const INDEX_PROPERTY: usize = 2;
const REMAINING: usize = 4;

pub(super) fn start(
	heap: &mut Heap<'_>,
	input: Id,
	program: Record,
	start: u32,
	end: u32,
) -> Result<Id, MemoryError> {
	let indices = program.data[PROGRAM_FLAGS] & INDICES != 0;
	let named = program.edges[NAMES] != Id::NONE;
	heap.require(
		(if indices { 13 } else { 8 })
			+ u32::from(named) * (1 + u32::from(indices)),
	)?;
	let output = array::allocate(heap, 0)?;
	let mut index = Record::new(Kind::Operand);
	Value::Number(f64::from(start)).encode(&mut index);
	let groups = groups_value(heap, named)?;
	for (key, value) in [
		("index", index),
		("input", text::operand(input)),
		("groups", groups),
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
		let groups = groups_value(heap, named)?;
		object::add_intrinsic_property(
			heap,
			indices,
			"groups",
			groups,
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

fn groups_value(
	heap: &mut Heap<'_>,
	named: bool,
) -> Result<Record, MemoryError> {
	Ok(if named {
		object::ordinary(object::with_prototype(heap, Id::NONE)?)
	} else {
		Record::new(Kind::Operand)
	})
}

fn groups_object(heap: &Heap<'_>, array: Id) -> Option<Id> {
	let mut property = object::first_property(heap.read(array));
	for _ in 0..4 {
		let slot = heap.get(property)?;
		if object::property_key(slot).matches(heap, b"groups") {
			let value = object::operand(slot);
			return (value.data[0] == intrinsic::ORDINARY_OBJECT)
				.then_some(value.edges[1]);
		}
		property = object::next_property(slot);
	}
	None
}

fn named_step(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<(), MemoryError> {
	let entry = heap.read(state.edges[EVENT]);
	let (next, index, capture) =
		array::indexed_item(heap.read(state.edges[WRITER]));
	let found = index == entry.word(names::NUMBER);
	let indices = heap.get(state.edges[CHUNK]).map(array::indexed_item);
	if found {
		let primary = entry.edges[names::PRIMARY] == Id::NONE;
		if primary {
			let key = crate::linking::Name::from_text(
				heap,
				text::operand(entry.edges[names::NAME_TEXT]),
			)
			.unwrap();
			heap.require(1 + u32::from(indices.is_some()))?;
			for (array, value) in [
				(ARRAY, Some(capture)),
				(INDICES_ARRAY, indices.map(|(_, _, pair)| pair)),
			] {
				if let Some(value) = value {
					let groups =
						groups_object(heap, state.edges[array]).unwrap();
					object::set_data_property(
						heap,
						groups,
						Id::NONE,
						key,
						value,
						object::DATA_ATTRIBUTES,
					)?;
				}
			}
		} else if capture.data[0] == intrinsic::TEXT {
			let mut update = Record::new(Kind::RegExpNameUpdate);
			update.edges[UPDATE_NAME] = state.edges[EVENT];
			for (array, property) in
				[(ARRAY, PROPERTY), (INDICES_ARRAY, INDEX_PROPERTY)]
			{
				if state.edges[array] != Id::NONE {
					let groups =
						groups_object(heap, state.edges[array]).unwrap();
					update.edges[property] =
						object::first_property(heap.read(groups));
				}
			}
			update.set_word(REMAINING, entry.word(names::ORDINAL));
			state.edges[EVENT] = heap.allocate(update)?;
			state.data[MODE] = UPDATE_NAMED;
			return Ok(());
		}
		state.edges[EVENT] = entry.edges[names::NEXT_NAME];
	}
	state.edges[WRITER] = next;
	state.edges[CHUNK] = indices.map_or(Id::NONE, |(next, _, _)| next);
	Ok(())
}

fn update_named(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<(), MemoryError> {
	let id = state.edges[EVENT];
	let mut update = heap.read(id);
	let remaining = update.word(REMAINING);
	if remaining != 0 {
		update.edges[PROPERTY] =
			object::next_property(heap.read(update.edges[PROPERTY]));
		update.edges[INDEX_PROPERTY] = heap
			.get(update.edges[INDEX_PROPERTY])
			.map_or(Id::NONE, object::next_property);
		update.set_word(REMAINING, remaining - 1);
		heap.write(id, update);
		return Ok(());
	}
	for (array, item, property) in [
		(ARRAY, WRITER, PROPERTY),
		(INDICES_ARRAY, CHUNK, INDEX_PROPERTY),
	] {
		if let Some(item_record) = heap.get(state.edges[item]) {
			let groups = groups_object(heap, state.edges[array]).unwrap();
			let target = update.edges[property];
			let key = object::property_key(heap.read(target));
			let (next, _, value) = array::indexed_item(item_record);
			object::set_data_property(
				heap,
				groups,
				target,
				key,
				value,
				object::DATA_ATTRIBUTES,
			)?;
			state.edges[item] = next;
		}
	}
	state.edges[EVENT] =
		heap.read(update.edges[UPDATE_NAME]).edges[names::NEXT_NAME];
	state.data[MODE] = NAMED;
	Ok(())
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
	program: Record,
) -> Result<Option<Record>, MemoryError> {
	let mut state = heap.read(id);
	let group = state.word(GROUP);
	if state.data[MODE] == UPDATE_NAMED {
		update_named(heap, &mut state)?;
	} else if state.data[MODE] == NAMED {
		if state.edges[EVENT] == Id::NONE {
			return Ok(object::from_id(heap, state.edges[ARRAY]));
		}
		named_step(heap, &mut state)?;
	} else if group > program.word(CAPTURE_COUNT) {
		let names = program.edges[NAMES];
		if names == Id::NONE {
			return Ok(object::from_id(heap, state.edges[ARRAY]));
		}
		state.data[MODE] = NAMED;
		state.edges[EVENT] = names;
		state.edges[WRITER] = array::first_item(heap.read(state.edges[ARRAY]));
		state.edges[CHUNK] = heap
			.get(state.edges[INDICES_ARRAY])
			.map_or(Id::NONE, array::first_item);
	} else if state.data[MODE] == COPY {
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
		match (state.data[MODE], part) {
			(FIND_END, CapturePart::End(end, _)) => {
				state.set_word(END, end);
				state.data[MODE] = FIND_START;
			}
			(FIND_END, CapturePart::Start(start, _)) => {
				state.set_word(START, start);
				state.data[MODE] = FIND_OTHER;
			}
			(FIND_START, CapturePart::Start(start, _)) => {
				let end = state.word(END);
				prepare_copy(heap, &mut state, input, start, end);
			}
			(FIND_OTHER, CapturePart::End(end, _)) => {
				let start = state.word(START);
				prepare_copy(heap, &mut state, input, start, end);
			}
			(_, CapturePart::Missing) => {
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
		&& (matches!(record.data[MODE], NAMED | UPDATE_NAMED)
			|| optional(heap, record.edges[EVENT], Kind::RegExpCapture))
		&& match record.data[MODE] {
			COPY => {
				position.valid(heap)
					&& optional(heap, record.edges[WRITER], Kind::TextBuilder)
					&& record.word(INDEX) <= record.word(END)
					&& record.word(START) <= record.word(END)
					&& (record.word(INDEX) == record.word(END)
						|| position.chunk != Id::NONE)
			}
			FIND_START | FIND_END | FIND_OTHER => {
				record.edges[WRITER] == Id::NONE
					&& record.edges[CHUNK] == Id::NONE
					&& record.data[OFFSET] == 0
			}
			NAMED | UPDATE_NAMED => {
				let output = groups_object(heap, record.edges[ARRAY]);
				let indices = record.edges[INDICES_ARRAY];
				let item = heap.get(record.edges[WRITER]);
				(if record.data[MODE] == UPDATE_NAMED {
					heap.get(record.edges[EVENT]).is_some_and(|update| {
						update.kind == Kind::RegExpNameUpdate
							&& (update.edges[INDEX_PROPERTY] != Id::NONE)
								== (indices != Id::NONE)
					})
				} else {
					optional(heap, record.edges[EVENT], Kind::RegExpName)
				}) && output.is_some_and(|id| is(heap, id, Kind::Object))
					&& (indices == Id::NONE
						|| groups_object(heap, indices)
							.is_some_and(|id| is(heap, id, Kind::Object)))
					&& optional(heap, record.edges[WRITER], Kind::ArrayItem)
					&& optional(heap, record.edges[CHUNK], Kind::ArrayItem)
					&& (record.edges[EVENT] == Id::NONE || item.is_some())
					&& (record.edges[CHUNK] != Id::NONE)
						== (indices != Id::NONE && item.is_some())
			}
			_ => false,
		}
}

pub(super) fn valid_update(heap: &Heap<'_>, record: Record) -> bool {
	heap.get(record.edges[UPDATE_NAME]).is_some_and(|name| {
		name.kind == Kind::RegExpName
			&& name.edges[names::PRIMARY] != Id::NONE
			&& record.word(REMAINING) <= name.word(names::ORDINAL)
	}) && is(heap, record.edges[PROPERTY], Kind::Property)
		&& optional(heap, record.edges[INDEX_PROPERTY], Kind::Property)
		&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
}
