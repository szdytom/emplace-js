use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::proxy::descriptor;
use crate::{MemoryError, Value, array, object};

const PROXY: usize = 0;
const KEYS: usize = 1;
const CURRENT: usize = 2;

const PHASE: usize = 0;
const OPERATION: usize = 1;

const START: u8 = 0;
const WAIT_EXTENSIBLE: u8 = 1;
const WAIT_PREVENT: u8 = 2;
const REQUEST_KEYS: u8 = 3;
const WAIT_KEYS: u8 = 4;
const INSPECT_KEY: u8 = 5;
const WAIT_DESCRIPTOR: u8 = 6;
const INSPECT_DESCRIPTOR: u8 = 7;
const WAIT_DEFINE: u8 = 8;
const DONE_SUCCESS: u8 = 9;
const DONE_FALSE: u8 = 10;
const FAILED: u8 = 11;

#[derive(Clone, Copy)]
#[repr(u8)]
enum Operation {
	Seal,
	Freeze,
	IsSealed,
	IsFrozen,
}

impl Operation {
	fn decode(value: u8) -> Option<Self> {
		[Self::Seal, Self::Freeze, Self::IsSealed, Self::IsFrozen]
			.get(usize::from(value))
			.copied()
	}

	fn from_builtin(builtin: Builtin) -> Option<Self> {
		Some(match builtin {
			Builtin::ObjectSeal => Self::Seal,
			Builtin::ObjectFreeze => Self::Freeze,
			Builtin::ObjectIsSealed => Self::IsSealed,
			Builtin::ObjectIsFrozen => Self::IsFrozen,
			_ => return None,
		})
	}

	fn checking(self) -> bool {
		matches!(self, Self::IsSealed | Self::IsFrozen)
	}

	fn frozen(self) -> bool {
		matches!(self, Self::Freeze | Self::IsFrozen)
	}
}

pub(crate) enum Step {
	Pending,
	RequestPreventExtensions {
		proxy: Record,
	},
	RequestIsExtensible {
		proxy: Record,
	},
	RequestOwnKeys {
		proxy: Record,
	},
	RequestDescriptor {
		proxy: Record,
		key: Record,
	},
	RequestDefine {
		proxy: Record,
		key: Record,
		descriptor: Record,
	},
	Done(Record),
	TypeError,
}

fn boolean(value: bool) -> Record {
	let mut record = Record::new(Kind::Operand);
	Value::Boolean(value).encode(&mut record);
	record
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut input: Record,
	operation: Builtin,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	input.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut input);
	let mut state = Record::new(Kind::ProxyIntegrity);
	state.edges[PROXY] = heap.allocate(input)?;
	state.data[OPERATION] = Operation::from_builtin(operation).unwrap() as u8;
	heap.allocate(state)
}

fn advance(state: &mut Record, item: Record) {
	let (next, _, _) = array::indexed_item(item);
	state.edges[KEYS] = next;
	state.edges[CURRENT] = Id::NONE;
	state.data[PHASE] = INSPECT_KEY;
}

fn partial_descriptor(
	heap: &mut Heap<'_>,
	frozen: bool,
	accessor: bool,
) -> Result<Record, MemoryError> {
	heap.require(3)?;
	let id = object::with_prototype(heap, Id::NONE)?;
	object::add_intrinsic_property(
		heap,
		id,
		"configurable",
		boolean(false),
		object::DATA_ATTRIBUTES,
	)?;
	if frozen && !accessor {
		object::add_intrinsic_property(
			heap,
			id,
			"writable",
			boolean(false),
			object::DATA_ATTRIBUTES,
		)?;
	}
	Ok(object::ordinary(id))
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let operation = Operation::decode(state.data[OPERATION]).unwrap();
	let proxy = heap.read(state.edges[PROXY]);
	match state.data[PHASE] {
		START => {
			state.data[PHASE] = if operation.checking() {
				WAIT_EXTENSIBLE
			} else {
				WAIT_PREVENT
			};
			heap.write(id, state);
			Ok(if operation.checking() {
				Step::RequestIsExtensible { proxy }
			} else {
				Step::RequestPreventExtensions { proxy }
			})
		}
		REQUEST_KEYS => {
			state.data[PHASE] = WAIT_KEYS;
			heap.write(id, state);
			Ok(Step::RequestOwnKeys { proxy })
		}
		INSPECT_KEY => {
			let Some(item) = heap.get(state.edges[KEYS]) else {
				state.data[PHASE] = DONE_SUCCESS;
				heap.write(id, state);
				return Ok(Step::Pending);
			};
			let (_, _, key) = array::indexed_item(item);
			state.data[PHASE] = WAIT_DESCRIPTOR;
			heap.write(id, state);
			Ok(Step::RequestDescriptor { proxy, key })
		}
		INSPECT_DESCRIPTOR => {
			let Some(item) = heap.get(state.edges[KEYS]) else {
				return Ok(Step::Pending);
			};
			let (_, _, key) = array::indexed_item(item);
			let current = heap.read(state.edges[CURRENT]);
			if descriptor::undefined(current) {
				advance(&mut state, item);
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			let accessor = descriptor::present_value(heap, current, b"get")
				.is_some()
				|| descriptor::present_value(heap, current, b"set").is_some();
			if operation.checking() {
				let configurable =
					descriptor::descriptor_flag(heap, current, b"configurable");
				let writable = !accessor
					&& descriptor::descriptor_flag(heap, current, b"writable");
				if configurable || operation.frozen() && writable {
					state.data[PHASE] = DONE_FALSE;
					heap.write(id, state);
				} else {
					advance(&mut state, item);
					heap.write(id, state);
				}
				Ok(Step::Pending)
			} else {
				let partial =
					partial_descriptor(heap, operation.frozen(), accessor)?;
				state.data[PHASE] = WAIT_DEFINE;
				heap.write(id, state);
				Ok(Step::RequestDefine {
					proxy,
					key,
					descriptor: partial,
				})
			}
		}
		DONE_SUCCESS => {
			let result = if operation.checking() {
				boolean(true)
			} else {
				proxy
			};
			Ok(Step::Done(result))
		}
		DONE_FALSE => Ok(Step::Done(boolean(false))),
		FAILED => Ok(Step::TypeError),
		_ => Ok(Step::Pending),
	}
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	match state.data[PHASE] {
		WAIT_EXTENSIBLE => {
			if crate::evaluation::truthy(heap, &value) {
				state.data[PHASE] = DONE_FALSE;
			} else {
				state.data[PHASE] = REQUEST_KEYS;
			}
		}
		WAIT_PREVENT => {
			if crate::evaluation::truthy(heap, &value) {
				state.data[PHASE] = REQUEST_KEYS;
			} else {
				state.data[PHASE] = FAILED;
			}
		}
		WAIT_KEYS => {
			if let Some(keys) = heap
				.get(value.edges[1])
				.filter(|record| record.kind == Kind::Array)
			{
				state.edges[KEYS] = array::first_item(keys);
			} else {
				state.edges[KEYS] = Id::NONE;
			}
			state.data[PHASE] = INSPECT_KEY;
		}
		WAIT_DESCRIPTOR => {
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			state.edges[CURRENT] = slot;
			state.data[PHASE] = INSPECT_DESCRIPTOR;
		}
		WAIT_DEFINE => {
			if crate::evaluation::truthy(heap, &value) {
				if let Some(item) = heap.get(state.edges[KEYS]) {
					advance(&mut state, item);
				} else {
					state.data[PHASE] = DONE_SUCCESS;
				}
			} else {
				state.data[PHASE] = FAILED;
			}
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	Operation::decode(state.data[OPERATION]).is_some()
		&& state.data[PHASE] <= FAILED
		&& heap.get(state.edges[PROXY]).is_some_and(|record| {
			record.kind == Kind::Operand && record.data[0] == intrinsic::PROXY
		})
		&& (state.edges[KEYS] == Id::NONE
			|| heap
				.get(state.edges[KEYS])
				.is_some_and(|record| record.kind == Kind::ArrayItem))
		&& (state.edges[CURRENT] == Id::NONE
			|| heap
				.get(state.edges[CURRENT])
				.is_some_and(|record| record.kind == Kind::Operand))
		&& state.edges[3..].iter().all(|&edge| edge == Id::NONE)
}
