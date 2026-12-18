use crate::heap::{Heap, Id, Kind, Record};
use crate::property_definition::{self, Step};
use crate::{MemoryError, Value, array, coercion, intrinsic, object, text};

pub(crate) const RECEIVER: usize = 0;
pub(crate) const VALUE: usize = 1;
const DEFINITION: usize = 2;
pub(crate) const KEPT_HEAD: usize = 3;
const KEPT_TAIL: usize = 4;
const DEFAULT: usize = 0;
pub(crate) const NEXT: usize = 8;
pub(crate) const KEPT_COUNT: usize = 16;
pub(crate) const START: usize = 24;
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
	Proxy(Id),
	Done,
	TypeError,
}

pub(crate) fn take_proxy_result(
	heap: &mut Heap<'_>,
	output_id: Id,
	slot: Id,
) -> Option<Id> {
	let output = heap.read(output_id);
	let definition = output.edges[DEFINITION];
	if definition == Id::NONE || heap.read(definition).kind != Kind::ProxyDefine
	{
		return None;
	}
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	let mut output = heap.read(output_id);
	output.edges[VALUE] = Id::NONE;
	output.edges[DEFINITION] = Id::NONE;
	heap.write(output_id, output);
	Some(rest)
}

pub(crate) fn keep(heap: &mut Heap<'_>, id: Id, element: Id) {
	let mut output = heap.read(id);
	if let Some(mut previous) = heap.get(output.edges[KEPT_TAIL]) {
		previous.edges[0] = element;
		heap.write(output.edges[KEPT_TAIL], previous);
	} else {
		output.edges[KEPT_HEAD] = element;
	}
	output.edges[KEPT_TAIL] = element;
	output.set_number(KEPT_COUNT, output.number(KEPT_COUNT) + 1);
	heap.write(id, output);
}

pub(crate) fn finish_kept_element(heap: &mut Heap<'_>, id: Id) {
	let mut output = heap.read(id);
	let next = heap.read(output.edges[KEPT_HEAD]).edges[0];
	output.edges[KEPT_HEAD] = next;
	if next == Id::NONE {
		output.edges[KEPT_TAIL] = Id::NONE;
	}
	output.set_number(NEXT, output.number(NEXT) + 1);
	heap.write(id, output);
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
		if receiver.data[0] == intrinsic::PROXY {
			heap.require(4)?;
			let mut number = Record::new(Kind::Operand);
			Value::Number(index as f64).encode(&mut number);
			let key = text::primitive_text(heap, number)?.unwrap();
			let source =
				crate::proxy::descriptor::assignment(heap, value, true)?;
			let definition = crate::proxy::define::start(
				heap,
				receiver,
				text::operand(key),
				source,
				false,
			)?;
			output.edges[DEFINITION] = definition;
			return Ok(Write::Proxy(definition));
		}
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
	} else if heap.read(output.edges[DEFINITION]).kind == Kind::ProxyDefine {
		return Ok(Write::Proxy(output.edges[DEFINITION]));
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
	let kept = output.number(KEPT_COUNT);
	output.data[DEFAULT] <= 1
		&& output.number(NEXT) <= MAX_LENGTH
		&& output.number(START) <= MAX_LENGTH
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
					matches!(
						entry.kind,
						Kind::PropertyDefinition | Kind::ProxyDefine
					)
				}))
		&& (output.data[DEFAULT] == 0
			|| receiver.is_some_and(|entry| entry.data[0] == intrinsic::ARRAY))
		&& kept <= MAX_LENGTH
		&& valid_kept(heap, output)
}

fn valid_kept(heap: &Heap<'_>, output: Record) -> bool {
	let kept = output.number(KEPT_COUNT);
	let remaining = if kept == 0 {
		0
	} else if let Some(remaining) = kept.checked_sub(output.number(NEXT)) {
		remaining
	} else {
		return false;
	};
	if remaining > u64::from(heap.end()) {
		return false;
	}
	let mut next = output.edges[KEPT_HEAD];
	let mut last = Id::NONE;
	for _ in 0..remaining {
		let Some(entry) =
			heap.get(next).filter(|entry| entry.kind == Kind::Operand)
		else {
			return false;
		};
		last = next;
		next = entry.edges[0];
	}
	next == Id::NONE && last == output.edges[KEPT_TAIL]
}
