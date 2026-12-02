use super::descriptor;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, intrinsic};

const OWNER: usize = 0;
const KEY: usize = 1;
const FIELDS: usize = 2;
const TARGET: usize = 3;
const CURRENT: usize = 4;
const REFLECT: usize = 0;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Phase {
	NextField,
	FieldPresence,
	FieldValue,
	Trap,
	TrapResult,
	Current,
	Extensible,
	Compare,
	Forwarded,
}

impl Phase {
	pub(crate) fn decode(value: u8) -> Option<Self> {
		[
			Self::NextField,
			Self::FieldPresence,
			Self::FieldValue,
			Self::Trap,
			Self::TrapResult,
			Self::Current,
			Self::Extensible,
			Self::Compare,
			Self::Forwarded,
		]
		.get(usize::from(value))
		.copied()
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut owner: Record,
	mut key: Record,
	mut source: Record,
	reflect: bool,
) -> Result<Id, MemoryError> {
	heap.require(5)?;
	for value in [&mut owner, &mut key, &mut source] {
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(value);
	}
	let mut state = Record::new(Kind::ProxyDefine);
	state.data[REFLECT] = u8::from(reflect);
	state.edges[OWNER] = heap.allocate(owner)?;
	state.edges[KEY] = heap.allocate(key)?;
	let source = heap.allocate(source)?;
	state.edges[FIELDS] = descriptor::start_fields(heap, source)?;
	heap.allocate(state)
}

pub(crate) fn fields(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[FIELDS]
}

pub(crate) fn owner_and_key(heap: &Heap<'_>, id: Id) -> [Record; 2] {
	let state = heap.read(id);
	[OWNER, KEY].map(|edge| heap.read(state.edges[edge]))
}

pub(crate) fn target_and_key(heap: &Heap<'_>, id: Id) -> [Record; 2] {
	let state = heap.read(id);
	[TARGET, KEY].map(|edge| heap.read(state.edges[edge]))
}

pub(crate) fn capture_target(heap: &mut Heap<'_>, id: Id, target: Id) {
	let mut state = heap.read(id);
	state.edges[TARGET] = target;
	heap.write(id, state);
}

pub(crate) fn save_current(heap: &mut Heap<'_>, id: Id, slot: Id) {
	let mut value = heap.read(slot);
	value.edges[0] = Id::NONE;
	heap.write(slot, value);
	let mut state = heap.read(id);
	state.edges[CURRENT] = slot;
	heap.write(id, state);
}

pub(crate) fn current(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[CURRENT])
}

pub(crate) fn result(heap: &Heap<'_>, id: Id, success: bool) -> Option<Record> {
	let state = heap.read(id);
	if state.data[REFLECT] == 0 {
		success.then(|| heap.read(state.edges[OWNER]))
	} else {
		let mut result = Record::new(Kind::Operand);
		Value::Boolean(success).encode(&mut result);
		Some(result)
	}
}

pub(crate) fn valid_resume(heap: &Heap<'_>, instruction: Record) -> bool {
	let Some(state) = heap
		.get(instruction.edges[2])
		.filter(|entry| entry.kind == Kind::ProxyDefine)
	else {
		return false;
	};
	match Phase::decode(instruction.data[1]) {
		Some(
			Phase::NextField
			| Phase::FieldPresence
			| Phase::FieldValue
			| Phase::Forwarded,
		) => true,
		Some(Phase::Trap | Phase::TrapResult | Phase::Current) => {
			state.edges[TARGET] != Id::NONE
		}
		Some(Phase::Extensible | Phase::Compare) => {
			state.edges[TARGET] != Id::NONE && state.edges[CURRENT] != Id::NONE
		}
		None => false,
	}
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let operand = |edge| {
		heap.get(state.edges[edge])
			.filter(|record| record.kind == Kind::Operand)
	};
	state.data[REFLECT] <= 1
		&& operand(OWNER).is_some_and(|value| !coercion::is_primitive(value))
		&& operand(KEY).is_some_and(|value| {
			matches!(value.data[0], intrinsic::TEXT | intrinsic::SYMBOL)
		})
		&& heap
			.get(state.edges[FIELDS])
			.is_some_and(|value| value.kind == Kind::ProxyDescriptorFields)
		&& (state.edges[TARGET] == Id::NONE
			|| operand(TARGET)
				.is_some_and(|value| !coercion::is_primitive(value)))
		&& (state.edges[CURRENT] == Id::NONE || operand(CURRENT).is_some())
}
