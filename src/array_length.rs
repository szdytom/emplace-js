use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, array, intrinsic, truncated_modulo};

const ARRAY: usize = 0;
const INPUT: usize = 1;
const ATTRIBUTES: usize = 1;
const LENGTH: usize = 4;

const TO_UINT32: u8 = 0;
const TO_NUMBER: u8 = 1;
const APPLY: u8 = 2;
const RANGE: u8 = 3;

const REQUEST_WRITABLE: u8 = 1;
const REQUEST_READONLY: u8 = 2;
const INVALID_ATTRIBUTES: u8 = 4;

pub(crate) enum Step {
	Number(Record),
	Pending,
	Done(bool),
	Range,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	array: Id,
	input: Id,
	writable: Option<bool>,
	invalid_attributes: bool,
) -> Result<Id, MemoryError> {
	let mut change = Record::new(Kind::ArrayLengthChange);
	change.edges[ARRAY] = array;
	change.edges[INPUT] = input;
	change.data[ATTRIBUTES] = match writable {
		Some(true) => REQUEST_WRITABLE,
		Some(false) => REQUEST_READONLY,
		None => 0,
	} | (INVALID_ATTRIBUTES
		* u8::from(invalid_attributes));
	if input == Id::NONE {
		change.data[0] = APPLY;
	} else {
		let value = heap.read(input);
		if value.data[0] == intrinsic::PRIMITIVE {
			if let Some(length) =
				array::array_length(Value::decode(&value).unwrap().numeric())
			{
				change.set_word(LENGTH, length);
				change.data[0] = APPLY;
			} else {
				change.data[0] = RANGE;
			}
		}
	}
	heap.allocate(change)
}

pub(crate) fn receive_number(heap: &mut Heap<'_>, id: Id, number: f64) {
	let mut change = heap.read(id);
	if change.data[0] == TO_UINT32 {
		change.set_word(LENGTH, truncated_modulo(number, 32));
		change.data[0] = TO_NUMBER;
	} else if f64::from(change.word(LENGTH)) == number {
		change.data[0] = APPLY;
	} else {
		change.data[0] = RANGE;
	}
	heap.write(id, change);
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Step {
	let change = heap.read(id);
	match change.data[0] {
		TO_UINT32 | TO_NUMBER => {
			return Step::Number(heap.read(change.edges[INPUT]));
		}
		RANGE => return Step::Range,
		_ => {}
	}
	let array = change.edges[ARRAY];
	let attrs = change.data[ATTRIBUTES];
	let current = array::length(heap, array);
	let length = if change.edges[INPUT] == Id::NONE {
		current
	} else {
		change.word(LENGTH)
	};
	if attrs & INVALID_ATTRIBUTES != 0
		|| !array::length_writable(heap.read(array))
			&& (length != current || attrs & REQUEST_WRITABLE != 0)
	{
		return Step::Done(false);
	}
	let resized = if length == current {
		array::Resize::Done
	} else {
		array::resize_step(heap, array, length)
	};
	if matches!(resized, array::Resize::Pending) {
		return Step::Pending;
	}
	if attrs & REQUEST_READONLY != 0 {
		array::make_length_readonly(heap, array);
	}
	Step::Done(matches!(resized, array::Resize::Done))
}

pub(crate) fn valid(heap: &Heap<'_>, change: Record) -> bool {
	let input = change.edges[INPUT];
	let attrs = change.data[ATTRIBUTES];
	change.data[0] <= RANGE
		&& attrs <= (INVALID_ATTRIBUTES | REQUEST_READONLY)
		&& attrs & (REQUEST_READONLY | REQUEST_WRITABLE)
			!= (REQUEST_READONLY | REQUEST_WRITABLE)
		&& heap
			.get(change.edges[ARRAY])
			.is_some_and(|array| array.kind == Kind::Array)
		&& (input == Id::NONE && change.data[0] == APPLY
			|| heap
				.get(input)
				.is_some_and(|operand| operand.kind == Kind::Operand))
		&& change.edges[2..].iter().all(|&edge| edge == Id::NONE)
}
