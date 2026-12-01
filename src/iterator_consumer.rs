use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, evaluation, intrinsic, iterator_protocol,
};

const PROTOCOL: usize = 0;
const CALLBACK: usize = 1;
const ELEMENT: usize = 2;
const OUTPUT: usize = 3;
const METHOD: usize = 0;
const PHASE: usize = 1;
const INDEX: usize = 8;

const ITERATE: u8 = 0;
const CALL: u8 = 1;
const CLOSE: u8 = 2;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Method {
	ToArray,
	ForEach,
	Some,
	Every,
	Find,
	Reduce,
}

pub(crate) const METHODS: &[(&str, Method)] = &[
	("toArray", Method::ToArray),
	("forEach", Method::ForEach),
	("some", Method::Some),
	("every", Method::Every),
	("find", Method::Find),
	("reduce", Method::Reduce),
];

impl Method {
	pub(crate) fn decode(tag: u8) -> Option<Self> {
		METHODS.get(tag as usize).map(|&(_, method)| method)
	}

	pub(crate) fn callback(self) -> bool {
		!matches!(self, Self::ToArray)
	}
}

pub(crate) fn signature(tag: u8) -> Option<(&'static str, f64)> {
	METHODS
		.get(tag as usize)
		.map(|&(name, method)| (name, f64::from(method.callback())))
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Method,
	receiver: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	heap.require(2 + u32::from(matches!(method, Method::ToArray)))?;
	let mut state = Record::new(Kind::IteratorConsumer);
	state.data[METHOD] = method as u8;
	state.edges[PROTOCOL] = iterator_protocol::start_direct(heap, receiver)?;
	if method.callback() {
		state.edges[CALLBACK] = arguments;
		if matches!(method, Method::Reduce) {
			state.edges[OUTPUT] = heap.read(arguments).edges[0];
		}
	} else {
		state.edges[OUTPUT] = array::allocate(heap, 0)?;
	}
	heap.allocate(state)
}

pub(crate) fn protocol(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[PROTOCOL]
}

pub(crate) fn call(
	heap: &Heap<'_>,
	id: Id,
) -> Option<(Record, [Record; 3], usize)> {
	let state = heap.read(id);
	if state.data[PHASE] != CALL {
		return None;
	}
	let callback = heap.read(state.edges[CALLBACK]);
	let value = heap.read(state.edges[ELEMENT]);
	let mut index = Record::new(Kind::Operand);
	Value::Number(state.number(INDEX) as f64).encode(&mut index);
	let method = Method::decode(state.data[METHOD]).unwrap();
	let (arguments, count) = if matches!(method, Method::Reduce) {
		([heap.read(state.edges[OUTPUT]), value, index], 3)
	} else {
		([value, index, Record::new(Kind::Operand)], 2)
	};
	Some((callback, arguments, count))
}

pub(crate) fn yielded(heap: &mut Heap<'_>, id: Id) -> Result<(), MemoryError> {
	let mut state = heap.read(id);
	let method = Method::decode(state.data[METHOD]).unwrap();
	let protocol = state.edges[PROTOCOL];
	if matches!(method, Method::ToArray) {
		let value = iterator_protocol::value(heap, protocol);
		array::append(heap, state.edges[OUTPUT], Some(value))?;
		iterator_protocol::take_element(heap, protocol, false);
		return Ok(());
	}
	let element = iterator_protocol::take_element(heap, protocol, false);
	if matches!(method, Method::Reduce) && state.edges[OUTPUT] == Id::NONE {
		state.edges[OUTPUT] = element;
		state.set_number(INDEX, 1);
	} else {
		state.edges[ELEMENT] = element;
		state.data[PHASE] = CALL;
	}
	heap.write(id, state);
	Ok(())
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let handler = heap.read(value.edges[0]);
	let iteration = heap.read(handler.edges[0]);
	let method = Method::decode(state.data[METHOD]).unwrap();
	let close = match method {
		Method::Find | Method::Some => evaluation::truthy(heap, &value),
		Method::Every => !evaluation::truthy(heap, &value),
		_ => false,
	};
	if matches!(method, Method::Reduce) {
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut value);
		heap.write(slot, value);
		state.edges[OUTPUT] = slot;
	}
	if close {
		state.data[PHASE] = CLOSE;
		iterator_protocol::begin_close(heap, state.edges[PROTOCOL]);
	} else {
		state.data[PHASE] = ITERATE;
		state.edges[ELEMENT] = Id::NONE;
		iterator_protocol::leave_body(heap, state.edges[PROTOCOL]);
	}
	state.set_number(INDEX, state.number(INDEX).saturating_add(1));
	heap.write(id, state);
	iteration.edges[0]
}

pub(crate) fn result(heap: &Heap<'_>, id: Id) -> Option<Record> {
	let state = heap.read(id);
	let closed = state.data[PHASE] == CLOSE;
	let mut result = Record::new(Kind::Operand);
	match Method::decode(state.data[METHOD]).unwrap() {
		Method::Reduce => return heap.get(state.edges[OUTPUT]),
		Method::ToArray => {
			return crate::object::from_id(heap, state.edges[OUTPUT]);
		}
		Method::Find if closed => return heap.get(state.edges[ELEMENT]),
		Method::Some => Value::Boolean(closed).encode(&mut result),
		Method::Every => Value::Boolean(!closed).encode(&mut result),
		_ => {}
	}
	Some(result)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let Some(method) = Method::decode(record.data[METHOD]) else {
		return false;
	};
	let phase = record.data[PHASE];
	is(record.edges[PROTOCOL], Kind::IteratorProtocol)
		&& record.edges[4] == Id::NONE
		&& phase <= CLOSE
		&& if phase == ITERATE {
			record.edges[ELEMENT] == Id::NONE
		} else {
			is(record.edges[ELEMENT], Kind::Operand)
		}
		&& (!matches!(phase, CLOSE)
			|| matches!(method, Method::Some | Method::Every | Method::Find))
		&& match method {
			Method::ToArray => {
				phase == ITERATE
					&& record.edges[CALLBACK] == Id::NONE
					&& is(record.edges[OUTPUT], Kind::Array)
			}
			_ => {
				heap.get(record.edges[CALLBACK]).is_some_and(|entry| {
					entry.kind == Kind::Operand && intrinsic::callable(entry)
				}) && (record.edges[OUTPUT] == Id::NONE
					|| matches!(method, Method::Reduce)
						&& is(record.edges[OUTPUT], Kind::Operand))
			}
		}
}
