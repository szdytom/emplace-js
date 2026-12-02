use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, class, coercion};

const TARGET: usize = 0;
const INPUT: usize = 1;
const PROTOTYPE: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Operation {
	Get,
	ObjectSet,
	ReflectSet,
}

impl Operation {
	pub(crate) fn name(self) -> &'static str {
		if self == Self::Get {
			"getPrototypeOf"
		} else {
			"setPrototypeOf"
		}
	}

	pub(crate) fn fallback(self) -> Builtin {
		if self == Self::Get {
			Builtin::ReflectGetPrototypeOf
		} else {
			Builtin::ReflectSetPrototypeOf
		}
	}

	fn decode(value: u8) -> Option<Self> {
		[Self::Get, Self::ObjectSet, Self::ReflectSet]
			.get(usize::from(value))
			.copied()
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	input: Id,
	prototype: Id,
	operation: Operation,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::ProxyPrototype);
	state.data[0] = operation as u8;
	state.edges[TARGET] = target;
	state.edges[INPUT] = input;
	state.edges[PROTOTYPE] = prototype;
	heap.allocate(state)
}

pub(crate) fn operation(heap: &Heap<'_>, id: Id) -> Operation {
	Operation::decode(heap.read(id).data[0]).unwrap()
}

pub(crate) fn target(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[TARGET])
}

pub(crate) fn parent(heap: &Heap<'_>, id: Id) -> Option<Record> {
	heap.get(heap.read(id).edges[PROTOTYPE])
}

pub(crate) fn save_prototype(heap: &mut Heap<'_>, id: Id, slot: Id) {
	let mut value = heap.read(slot);
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	let mut state = heap.read(id);
	state.edges[PROTOTYPE] = slot;
	heap.write(id, state);
}

pub(crate) fn result(heap: &Heap<'_>, id: Id, success: bool) -> Option<Record> {
	let state = heap.read(id);
	match Operation::decode(state.data[0]).unwrap() {
		Operation::Get => success.then(|| heap.read(state.edges[PROTOTYPE])),
		Operation::ObjectSet => success.then(|| heap.read(state.edges[INPUT])),
		Operation::ReflectSet => {
			let mut value = Record::new(Kind::Operand);
			Value::Boolean(success).encode(&mut value);
			Some(value)
		}
	}
}

pub(crate) fn valid_value(value: Record) -> bool {
	!coercion::is_primitive(value) || class::is_null(value)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(operation) = Operation::decode(state.data[0]) else {
		return false;
	};
	heap.get(state.edges[TARGET]).is_some_and(|value| {
		value.kind == Kind::Operand && !coercion::is_primitive(value)
	}) && heap.get(state.edges[INPUT]).is_some_and(|value| {
		value.kind == Kind::Operand && value.data[0] == intrinsic::PROXY
	}) && (operation == Operation::Get && state.edges[PROTOTYPE] == Id::NONE
		|| heap.get(state.edges[PROTOTYPE]).is_some_and(|value| {
			value.kind == Kind::Operand && valid_value(value)
		}))
		&& state.edges[3..].iter().all(|&edge| edge == Id::NONE)
}
