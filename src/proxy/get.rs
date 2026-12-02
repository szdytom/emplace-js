use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, intrinsic, object};

const TARGET: usize = 0;
const KEY: usize = 1;
const RECEIVER: usize = 2;
const RESULT: usize = 3;
const ATTACH_RECEIVER: usize = 0;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	mut key: Record,
	mut receiver: Record,
	attach_receiver: bool,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut state = Record::new(Kind::ProxyGet);
	state.data[ATTACH_RECEIVER] = u8::from(attach_receiver);
	state.edges[TARGET] = target;
	key.edges[0] = Id::NONE;
	receiver.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut receiver);
	state.edges[KEY] = heap.allocate(key)?;
	state.edges[RECEIVER] = heap.allocate(receiver)?;
	heap.allocate(state)
}

pub(crate) fn arguments(heap: &Heap<'_>, id: Id) -> [Record; 3] {
	let state = heap.read(id);
	[TARGET, KEY, RECEIVER].map(|edge| heap.read(state.edges[edge]))
}

pub(crate) fn receiver(heap: &Heap<'_>, id: Id) -> Option<Record> {
	let state = heap.read(id);
	(state.data[ATTACH_RECEIVER] != 0).then(|| heap.read(state.edges[RECEIVER]))
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	state.edges[RESULT] = slot;
	heap.write(id, state);
}

pub(crate) fn result(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[RESULT])
}

pub(crate) enum Invariant {
	None,
	FixedData(Record),
	MissingGetter,
}

pub(crate) fn invariant(heap: &Heap<'_>, descriptor: Record) -> Invariant {
	let Some(owner) = object::operand_id(descriptor) else {
		return Invariant::None;
	};
	let mut cursor = object::first_property(heap.read(owner));
	let mut writable = true;
	let mut value = None;
	let mut missing_getter = false;
	for _ in 0..4 {
		let Some(property) = heap.get(cursor) else {
			break;
		};
		let key = object::property_key(property);
		let operand = object::operand(property);
		if key.matches(heap, b"configurable")
			&& Value::decode(&operand) == Some(Value::Boolean(true))
		{
			return Invariant::None;
		}
		if key.matches(heap, b"writable") {
			writable = Value::decode(&operand) == Some(Value::Boolean(true));
		} else if key.matches(heap, b"value") {
			value = Some(operand);
		} else if key.matches(heap, b"get") {
			missing_getter = operand.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&operand) == Some(Value::Undefined);
		}
		cursor = object::next_property(property);
	}
	if missing_getter {
		Invariant::MissingGetter
	} else if let Some(value) = value.filter(|_| !writable) {
		Invariant::FixedData(value)
	} else {
		Invariant::None
	}
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let operand = |index: usize| {
		heap.get(state.edges[index]).filter(|record| {
			record.kind == Kind::Operand
				&& intrinsic::valid_operand(heap, *record)
		})
	};
	operand(TARGET).is_some_and(|target| !coercion::is_primitive(target))
		&& operand(KEY).is_some_and(|key| {
			matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL)
		})
		&& operand(RECEIVER).is_some()
		&& (state.edges[RESULT] == Id::NONE || operand(RESULT).is_some())
		&& state.edges[4] == Id::NONE
		&& state.data[ATTACH_RECEIVER] <= 1
}
