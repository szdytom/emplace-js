use crate::heap::{Heap, Id, Kind, Record};
use crate::property_definition::{self, Step};
use crate::{MemoryError, Value, array, coercion, intrinsic, object, text};

pub(crate) const RECEIVER: usize = 0;
pub(crate) const VALUE: usize = 1;
const DEFINITION: usize = 2;
const DEFAULT: usize = 0;
pub(crate) const NEXT: usize = 8;
pub(crate) const MAX_LENGTH: u64 = 9_007_199_254_740_991;

pub(crate) fn initialize(
	heap: &mut Heap<'_>,
	id: Id,
	receiver: Id,
	ordinary: bool,
) {
	let mut output = heap.read(id);
	output.edges[RECEIVER] = receiver;
	output.data[DEFAULT] = u8::from(ordinary);
	heap.write(id, output);
}

pub(crate) enum Write {
	Pending,
	ConvertNumber { cursor: Id, value: Record },
	Done,
	TypeError,
}

pub(crate) fn write(
	heap: &mut Heap<'_>,
	output: &mut Record,
	index: u64,
) -> Result<Write, MemoryError> {
	let receiver = heap.read(output.edges[RECEIVER]);
	let value = heap.read(output.edges[VALUE]);
	if output.data[DEFAULT] != 0 && index < u64::from(u32::MAX) {
		array::insert_at_tail(heap, receiver.edges[1], index as u32, value)?;
	} else if output.edges[DEFINITION] == Id::NONE {
		if !object::stores_properties(receiver) {
			return Ok(Write::TypeError);
		}
		heap.require(4)?;
		let mut number = Record::new(Kind::Operand);
		Value::Number(index as f64).encode(&mut number);
		let key = text::primitive_text(heap, number)?.unwrap();
		output.edges[DEFINITION] = property_definition::start_data(
			heap,
			receiver.edges[1],
			key,
			value,
		)?;
		return Ok(Write::Pending);
	} else {
		match property_definition::step(heap, output.edges[DEFINITION])? {
			Step::Pending => return Ok(Write::Pending),
			Step::ConvertNumber { cursor, value } => {
				return Ok(Write::ConvertNumber { cursor, value });
			}
			Step::Done(true) => {}
			Step::Done(false) | Step::Invalid => return Ok(Write::TypeError),
			_ => unreachable!(),
		}
	}
	output.edges[VALUE] = Id::NONE;
	output.edges[DEFINITION] = Id::NONE;
	Ok(Write::Done)
}

pub(crate) fn valid(heap: &Heap<'_>, output: Record) -> bool {
	let receiver = heap.get(output.edges[RECEIVER]);
	output.data[DEFAULT] <= 1
		&& output.number(NEXT) <= MAX_LENGTH
		&& (output.edges[RECEIVER] == Id::NONE
			|| receiver.is_some_and(|entry| {
				entry.kind == Kind::Operand && !coercion::is_primitive(entry)
			}))
		&& (output.edges[VALUE] == Id::NONE
			|| heap
				.get(output.edges[VALUE])
				.is_some_and(|entry| entry.kind == Kind::Operand))
		&& (output.edges[DEFINITION] == Id::NONE
			|| output.edges[VALUE] != Id::NONE
				&& heap.get(output.edges[DEFINITION]).is_some_and(|entry| {
					entry.kind == Kind::PropertyDefinition
				}))
		&& (output.data[DEFAULT] == 0
			|| receiver.is_some_and(|entry| entry.data[0] == intrinsic::ARRAY))
		&& output.edges[3..].iter().all(|&edge| edge == Id::NONE)
}
