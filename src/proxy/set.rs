use super::descriptor;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, intrinsic};

const TARGET: usize = 0;
const KEY: usize = 1;
const VALUE: usize = 2;
const RECEIVER: usize = 3;
const ASSIGNMENT: usize = 0;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Phase {
	Trap,
	Result,
	Forwarded,
	Descriptor,
	Compare,
	ReceiverDescriptor,
}

impl Phase {
	pub(crate) fn decode(value: u8) -> Option<Self> {
		[
			Self::Trap,
			Self::Result,
			Self::Forwarded,
			Self::Descriptor,
			Self::Compare,
			Self::ReceiverDescriptor,
		]
		.get(usize::from(value))
		.copied()
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	operands: [Record; 3],
	assignment: bool,
) -> Result<Id, MemoryError> {
	heap.require(4)?;
	let mut state = Record::new(Kind::ProxySet);
	state.data[ASSIGNMENT] = u8::from(assignment);
	state.edges[TARGET] = target;
	for (edge, mut operand) in [KEY, VALUE, RECEIVER].into_iter().zip(operands)
	{
		operand.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut operand);
		state.edges[edge] = heap.allocate(operand)?;
	}
	heap.allocate(state)
}

pub(crate) fn arguments(heap: &Heap<'_>, id: Id) -> [Record; 4] {
	let state = heap.read(id);
	[TARGET, KEY, VALUE, RECEIVER].map(|edge| heap.read(state.edges[edge]))
}

pub(crate) fn result(heap: &Heap<'_>, id: Id, success: bool) -> Option<Record> {
	let state = heap.read(id);
	if state.data[ASSIGNMENT] != 0 {
		success.then(|| heap.read(state.edges[VALUE]))
	} else {
		let mut value = Record::new(Kind::Operand);
		Value::Boolean(success).encode(&mut value);
		Some(value)
	}
}

pub(crate) enum Invariant {
	None,
	FixedData(Record),
	MissingSetter,
}

pub(crate) fn invariant(heap: &Heap<'_>, descriptor: Record) -> Invariant {
	if descriptor::undefined(descriptor)
		|| descriptor::descriptor_flag(heap, descriptor, b"configurable")
	{
		return Invariant::None;
	}
	if let Some(value) = descriptor::present_value(heap, descriptor, b"value") {
		if !descriptor::descriptor_flag(heap, descriptor, b"writable") {
			return Invariant::FixedData(value);
		}
	} else if descriptor::present_value(heap, descriptor, b"set")
		.is_some_and(descriptor::undefined)
	{
		return Invariant::MissingSetter;
	}
	Invariant::None
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let operand = |edge: usize| {
		heap.get(state.edges[edge])
			.filter(|entry| entry.kind == Kind::Operand)
	};
	state.data[ASSIGNMENT] <= 1
		&& operand(TARGET).is_some_and(|target| !coercion::is_primitive(target))
		&& operand(KEY).is_some_and(|key| {
			matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL)
		})
		&& operand(VALUE).is_some()
		&& operand(RECEIVER).is_some()
		&& state.edges[4] == Id::NONE
}
