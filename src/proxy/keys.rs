use crate::heap::{Heap, Id, Kind, Record};
use crate::property_keys::Mode;
use crate::{MemoryError, array, intrinsic, object};

const INPUT: usize = 0;
const TARGET: usize = 1;
const TRAP_KEYS: usize = 2;
const OTHER_KEYS: usize = 3;
const CURSOR: usize = 4;
const MODE: usize = 0;
const EXTENSIBLE: usize = 1;

const ITEM: usize = 0;
const SCAN: usize = 1;
const REQUIRED: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Phase {
	Trap,
	TrapResult,
	List,
	Duplicate,
	DuplicateResult,
	Extensible,
	TargetKeys,
	TargetDescriptors,
	TargetDescriptor,
	MatchKeys,
	MatchKey,
	Forwarded,
	Filter,
	FilterDescriptor,
}

impl Phase {
	pub(crate) fn decode(value: u8) -> Option<Self> {
		[
			Self::Trap,
			Self::TrapResult,
			Self::List,
			Self::Duplicate,
			Self::DuplicateResult,
			Self::Extensible,
			Self::TargetKeys,
			Self::TargetDescriptors,
			Self::TargetDescriptor,
			Self::MatchKeys,
			Self::MatchKey,
			Self::Forwarded,
			Self::Filter,
			Self::FilterDescriptor,
		]
		.get(usize::from(value))
		.copied()
	}
}

fn decode_mode(value: u8) -> Option<Mode> {
	[Mode::Enumerable, Mode::Names, Mode::Symbols, Mode::All]
		.get(usize::from(value))
		.copied()
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut input: Record,
	target: Id,
	mode: Mode,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	input.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut input);
	let mut state = Record::new(Kind::ProxyKeys);
	state.data[MODE] = mode as u8;
	state.edges[INPUT] = heap.allocate(input)?;
	state.edges[TARGET] = target;
	state.edges[CURSOR] = heap.allocate(Record::new(Kind::ProxyKeysCursor))?;
	heap.allocate(state)
}

pub(crate) fn mode(heap: &Heap<'_>, id: Id) -> Mode {
	decode_mode(heap.read(id).data[MODE]).unwrap()
}

pub(crate) fn input(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[INPUT])
}

pub(crate) fn target(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[TARGET])
}

pub(crate) fn begin_list(heap: &mut Heap<'_>, id: Id, list: Id) {
	let mut state = heap.read(id);
	state.edges[TRAP_KEYS] = list;
	let mut cursor = heap.read(state.edges[CURSOR]);
	let item = array::first_item(heap.read(list));
	cursor.edges[ITEM] = item;
	cursor.edges[SCAN] = item;
	heap.write(state.edges[CURSOR], cursor);
	heap.write(id, state);
}

fn cursor(heap: &Heap<'_>, id: Id) -> (Record, Id, Record) {
	let state = heap.read(id);
	let cursor_id = state.edges[CURSOR];
	(state, cursor_id, heap.read(cursor_id))
}

pub(crate) fn comparison(
	heap: &Heap<'_>,
	id: Id,
) -> Option<(Record, Option<Record>)> {
	let (_, _, cursor) = cursor(heap, id);
	let actual = heap.get(cursor.edges[ITEM]).map(array::operand)?;
	let compare = if cursor.edges[ITEM] == cursor.edges[SCAN] {
		None
	} else {
		heap.get(cursor.edges[SCAN]).map(array::operand)
	};
	Some((actual, compare))
}

pub(crate) fn move_item(heap: &mut Heap<'_>, id: Id) {
	let (state, cursor_id, mut cursor) = cursor(heap, id);
	cursor.edges[ITEM] = array::indexed_item(heap.read(cursor.edges[ITEM])).0;
	cursor.edges[SCAN] = array::first_item(heap.read(state.edges[TRAP_KEYS]));
	heap.write(cursor_id, cursor);
}

pub(crate) fn move_scan(heap: &mut Heap<'_>, id: Id) {
	let (_, cursor_id, mut cursor) = cursor(heap, id);
	cursor.edges[SCAN] = array::indexed_item(heap.read(cursor.edges[SCAN])).0;
	heap.write(cursor_id, cursor);
}

pub(crate) fn current_key(heap: &Heap<'_>, id: Id) -> Option<Record> {
	let (_, _, cursor) = cursor(heap, id);
	heap.get(cursor.edges[ITEM]).map(array::operand)
}

pub(crate) fn set_extensible(heap: &mut Heap<'_>, id: Id, extensible: bool) {
	let mut state = heap.read(id);
	state.data[EXTENSIBLE] = u8::from(extensible);
	heap.write(id, state);
}

pub(crate) fn begin_target_keys(
	heap: &mut Heap<'_>,
	id: Id,
	target_keys: Id,
) -> Result<(), MemoryError> {
	let (mut state, cursor_id, mut cursor) = cursor(heap, id);
	cursor.edges[REQUIRED] = array::allocate(heap, 0)?;
	cursor.edges[ITEM] = array::first_item(heap.read(target_keys));
	state.edges[OTHER_KEYS] = target_keys;
	heap.write(cursor_id, cursor);
	heap.write(id, state);
	Ok(())
}

pub(crate) fn record_required(
	heap: &mut Heap<'_>,
	id: Id,
	nonconfigurable: bool,
) -> Result<(), MemoryError> {
	let (state, cursor_id, mut cursor) = cursor(heap, id);
	let (next, _, key) = array::indexed_item(heap.read(cursor.edges[ITEM]));
	if nonconfigurable || state.data[EXTENSIBLE] == 0 {
		array::append(heap, cursor.edges[REQUIRED], Some(key))?;
	}
	cursor.edges[ITEM] = next;
	heap.write(cursor_id, cursor);
	Ok(())
}

pub(crate) fn prepare_matches(heap: &mut Heap<'_>, id: Id) -> bool {
	let (state, cursor_id, mut cursor) = cursor(heap, id);
	if state.data[EXTENSIBLE] == 0
		&& array::length(heap, state.edges[TRAP_KEYS])
			!= array::length(heap, state.edges[OTHER_KEYS])
	{
		return false;
	}
	cursor.edges[ITEM] = array::first_item(heap.read(cursor.edges[REQUIRED]));
	cursor.edges[SCAN] = array::first_item(heap.read(state.edges[TRAP_KEYS]));
	heap.write(cursor_id, cursor);
	true
}

pub(crate) fn begin_filter(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<(), MemoryError> {
	let (mut state, cursor_id, mut cursor) = cursor(heap, id);
	state.edges[OTHER_KEYS] = array::allocate(heap, 0)?;
	cursor.edges[ITEM] = array::first_item(heap.read(state.edges[TRAP_KEYS]));
	cursor.edges[SCAN] = Id::NONE;
	cursor.edges[REQUIRED] = Id::NONE;
	heap.write(cursor_id, cursor);
	heap.write(id, state);
	Ok(())
}

pub(crate) fn filter_key(
	heap: &mut Heap<'_>,
	id: Id,
	keep: bool,
) -> Result<(), MemoryError> {
	let (state, cursor_id, mut cursor) = cursor(heap, id);
	let (next, _, key) = array::indexed_item(heap.read(cursor.edges[ITEM]));
	if keep {
		array::append(heap, state.edges[OTHER_KEYS], Some(key))?;
	}
	cursor.edges[ITEM] = next;
	heap.write(cursor_id, cursor);
	Ok(())
}

pub(crate) fn result(heap: &Heap<'_>, id: Id) -> Record {
	let state = heap.read(id);
	let edge = if matches!(mode(heap, id), Mode::All) {
		TRAP_KEYS
	} else {
		OTHER_KEYS
	};
	object::from_id(heap, state.edges[edge]).unwrap()
}

pub(crate) fn valid_resume(heap: &Heap<'_>, instruction: Record) -> bool {
	let Some(state) = heap
		.get(instruction.edges[2])
		.filter(|record| record.kind == Kind::ProxyKeys)
	else {
		return false;
	};
	match Phase::decode(instruction.data[1]) {
		Some(
			Phase::Trap | Phase::TrapResult | Phase::List | Phase::Forwarded,
		) => true,
		Some(
			Phase::Duplicate
			| Phase::DuplicateResult
			| Phase::Extensible
			| Phase::TargetKeys,
		) => state.edges[TRAP_KEYS] != Id::NONE,
		Some(_) => {
			state.edges[TRAP_KEYS] != Id::NONE
				&& state.edges[OTHER_KEYS] != Id::NONE
		}
		None => false,
	}
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let optional = |id, kind| {
		id == Id::NONE || heap.get(id).is_some_and(|record| record.kind == kind)
	};
	match state.kind {
		Kind::ProxyKeys => {
			let operand = |edge| {
				heap.get(state.edges[edge])
					.filter(|record| record.kind == Kind::Operand)
			};
			decode_mode(state.data[MODE]).is_some()
				&& state.data[EXTENSIBLE] <= 1
				&& operand(INPUT)
					.is_some_and(|input| input.data[0] == intrinsic::PROXY)
				&& operand(TARGET).is_some_and(|target| {
					!crate::coercion::is_primitive(target)
				})
				&& optional(state.edges[TRAP_KEYS], Kind::Array)
				&& optional(state.edges[OTHER_KEYS], Kind::Array)
				&& heap
					.get(state.edges[CURSOR])
					.is_some_and(|cursor| cursor.kind == Kind::ProxyKeysCursor)
		}
		Kind::ProxyKeysCursor => {
			optional(state.edges[ITEM], Kind::ArrayItem)
				&& optional(state.edges[SCAN], Kind::ArrayItem)
				&& optional(state.edges[REQUIRED], Kind::Array)
				&& state.edges[3..].iter().all(|&edge| edge == Id::NONE)
		}
		_ => unreachable!(),
	}
}
