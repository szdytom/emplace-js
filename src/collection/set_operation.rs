use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, coercion, evaluation, intrinsic, iterator_protocol,
};

use super::{Flavor, Search, iterator};

const SOURCE: usize = 0;
const SET_LIKE: usize = 1;
const WALK: usize = 2;
const LOOKUP: usize = 3;
const RESULT: usize = 4;
const METHOD: usize = 0;
const PHASE: usize = 1;
const SCAN_OWN: usize = 2;
const REMOVE: usize = 3;

const OTHER: usize = 0;
const HAS: usize = 1;
const KEYS: usize = 2;
const CURRENT: usize = 3;
const COPY_CURSOR: usize = 4;
const SIZE: usize = 8;

const GET_SIZE: u8 = 0;
const GET_HAS: u8 = 1;
const GET_KEYS: u8 = 2;
const CHOOSE: u8 = 3;
const SCAN: u8 = 4;
const ITERATE: u8 = 5;
const CHECK_SOURCE: u8 = 6;
const CLOSE: u8 = 7;
const FALSE: u8 = 8;
const ACQUIRE: u8 = 9;
const COPY: u8 = 10;
const APPLY_HAS: u8 = 11;
const CHECK_RESULT: u8 = 12;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Method {
	Disjoint,
	Subset,
	Superset,
	Union,
	Intersection,
	Difference,
	SymmetricDifference,
}

pub(super) const METHODS: &[(&str, Method)] = &[
	("isDisjointFrom", Method::Disjoint),
	("isSubsetOf", Method::Subset),
	("isSupersetOf", Method::Superset),
	("union", Method::Union),
	("intersection", Method::Intersection),
	("difference", Method::Difference),
	("symmetricDifference", Method::SymmetricDifference),
];

impl Method {
	pub(crate) fn decode(tag: u8) -> Option<Self> {
		METHODS.get(tag as usize).map(|&(_, method)| method)
	}

	fn produces_set(self) -> bool {
		matches!(
			self,
			Self::Union
				| Self::Intersection
				| Self::Difference
				| Self::SymmetricDifference
		)
	}
}

pub(crate) fn signature(tag: u8) -> Option<(&'static str, f64)> {
	METHODS.get(tag as usize).map(|&(name, _)| (name, 1.0))
}

pub(crate) enum Step {
	Get { other: Id, name: &'static str },
	CallHas { other: Id, function: Id, key: Id },
	Acquire(Id),
	Iterate { protocol: Id, closing: bool },
	Done(Record),
	Pending,
}

pub(crate) enum Error {
	Type,
	Range,
}

pub(crate) fn boolean(value: bool) -> Record {
	super::scalar(Value::Boolean(value))
}

pub(crate) fn completed(heap: &Heap<'_>, id: Id) -> Record {
	heap.get(heap.read(id).edges[RESULT])
		.unwrap_or_else(|| boolean(true))
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	method: Method,
	source: Id,
	other: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut set_like = Record::new(Kind::SetLike);
	set_like.edges[OTHER] = other;
	let mut state = Record::new(Kind::SetOperation);
	state.data[METHOD] = method as u8;
	state.edges[SOURCE] = source;
	state.edges[SET_LIKE] = heap.allocate(set_like)?;
	heap.allocate(state)
}

pub(crate) fn reading_size(heap: &Heap<'_>, id: Id) -> bool {
	heap.read(id).data[PHASE] == GET_SIZE
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	slot: Id,
) -> Result<Id, Error> {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	let set_like = state.edges[SET_LIKE];
	let mut record = heap.read(set_like);
	state.data[PHASE] = match state.data[PHASE] {
		GET_SIZE => {
			let size = Value::decode(&value).unwrap().numeric();
			if size.is_nan() {
				return Err(Error::Type);
			}
			let size = coercion::integer_or_infinity(size);
			if size < 0.0 {
				return Err(Error::Range);
			}
			record.set_number(SIZE, size.to_bits());
			heap.write(set_like, record);
			GET_HAS
		}
		phase @ (GET_HAS | GET_KEYS) => {
			if !intrinsic::callable(value) {
				return Err(Error::Type);
			}
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			record.edges[if phase == GET_HAS { HAS } else { KEYS }] = slot;
			heap.write(set_like, record);
			phase + 1
		}
		SCAN => {
			let method = Method::decode(state.data[METHOD]).unwrap();
			let found = evaluation::truthy(heap, &value);
			match method {
				Method::Intersection | Method::Difference if found => APPLY_HAS,
				Method::Intersection | Method::Difference => {
					record.edges[CURRENT] = Id::NONE;
					heap.write(set_like, record);
					SCAN
				}
				Method::Disjoint if found => FALSE,
				Method::Subset if !found => FALSE,
				_ => SCAN,
			}
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(rest)
}

fn backing(heap: &Heap<'_>, set: Id) -> Id {
	super::backing(heap, heap.read(set), Flavor::Set).unwrap()
}

fn scan_set(
	heap: &mut Heap<'_>,
	state: &mut Record,
	set: Id,
) -> Result<(), MemoryError> {
	state.edges[WALK] = iterator::start_values(heap, set, backing(heap, set))?;
	state.data[PHASE] = SCAN;
	Ok(())
}

fn acquire_keys(
	heap: &mut Heap<'_>,
	state: &mut Record,
	set_like: Record,
) -> Result<(), MemoryError> {
	state.edges[WALK] = iterator_protocol::start_with_method(
		heap,
		set_like.edges[OTHER],
		set_like.edges[KEYS],
	)?;
	state.data[PHASE] = ACQUIRE;
	Ok(())
}

fn begin_copy(heap: &mut Heap<'_>, state: &mut Record) {
	let detail = state.edges[SET_LIKE];
	let mut set_like = heap.read(detail);
	set_like.edges[COPY_CURSOR] =
		heap.read(backing(heap, state.edges[SOURCE])).edges[super::HEAD];
	heap.write(detail, set_like);
	state.data[PHASE] = COPY;
}

pub(crate) fn keys_ready(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	match Method::decode(state.data[METHOD]).unwrap() {
		Method::Union | Method::SymmetricDifference => {
			begin_copy(heap, &mut state)
		}
		_ => state.data[PHASE] = ITERATE,
	}
	heap.write(id, state);
}

fn choose(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	set_like: Record,
	method: Method,
) -> Result<Step, MemoryError> {
	let receiver = state.edges[SOURCE];
	let source = backing(heap, receiver);
	let own_size = f64::from(super::size(heap, source));
	let other_size = f64::from_bits(set_like.number(SIZE));
	let scan_own = match method {
		Method::Subset if own_size > other_size => {
			return Ok(Step::Done(boolean(false)));
		}
		Method::Superset if own_size < other_size => {
			return Ok(Step::Done(boolean(false)));
		}
		Method::Subset => true,
		Method::Superset | Method::Union | Method::SymmetricDifference => false,
		Method::Disjoint | Method::Intersection | Method::Difference => {
			own_size <= other_size
		}
	};
	state.data[SCAN_OWN] = u8::from(scan_own);
	if method.produces_set() {
		let output = super::create(heap, Flavor::Set, None, 2)?;
		state.edges[RESULT] = super::slot(heap, output)?;
	}
	if matches!(method, Method::Difference) {
		begin_copy(heap, &mut state);
	} else if scan_own {
		scan_set(heap, &mut state, receiver)?;
	} else {
		acquire_keys(heap, &mut state, set_like)?;
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

fn copy_step(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
) -> Result<Step, MemoryError> {
	let detail = state.edges[SET_LIKE];
	let mut set_like = heap.read(detail);
	let result = state.edges[RESULT];
	if let Some(entry) = heap.get(set_like.edges[COPY_CURSOR]) {
		super::append(
			heap,
			backing(heap, result),
			heap.read(entry.edges[super::KEY]),
			None,
		)?;
		set_like.edges[COPY_CURSOR] = entry.edges[super::NEXT];
		heap.write(detail, set_like);
		return Ok(Step::Pending);
	}
	if state.edges[WALK] != Id::NONE {
		state.data[PHASE] = ITERATE;
	} else if state.data[SCAN_OWN] != 0 {
		scan_set(heap, &mut state, result)?;
	} else {
		acquire_keys(heap, &mut state, set_like)?;
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

fn start_lookup(
	heap: &mut Heap<'_>,
	state: &mut Record,
	receiver: Id,
	key: Id,
	phase: u8,
) -> Result<(), MemoryError> {
	state.edges[LOOKUP] = super::start(
		heap,
		super::Method::SetHas,
		receiver,
		backing(heap, receiver),
		key,
	)?;
	state.data[PHASE] = phase;
	Ok(())
}

fn lookup_result(
	heap: &mut Heap<'_>,
	state: &mut Record,
	key: Id,
	remove: bool,
) -> Result<(), MemoryError> {
	let result = state.edges[RESULT];
	start_lookup(heap, state, result, key, CHECK_RESULT)?;
	state.data[REMOVE] = u8::from(remove);
	Ok(())
}

pub(crate) fn yielded(heap: &mut Heap<'_>, id: Id) -> Result<(), MemoryError> {
	heap.require(1)?;
	let mut state = heap.read(id);
	let key = iterator_protocol::take_element(heap, state.edges[WALK], false);
	let source = state.edges[SOURCE];
	match Method::decode(state.data[METHOD]).unwrap() {
		Method::Union => lookup_result(heap, &mut state, key, false)?,
		Method::Difference => lookup_result(heap, &mut state, key, true)?,
		_ => start_lookup(heap, &mut state, source, key, CHECK_SOURCE)?,
	}
	heap.write(id, state);
	Ok(())
}

fn check(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	method: Method,
) -> Result<Step, MemoryError> {
	let cursor = state.edges[LOOKUP];
	let mut lookup = heap.read(cursor);
	let key = lookup.edges[super::ARGUMENTS];
	let value = heap.read(key);
	let found = match super::search(heap, &mut lookup, value)? {
		Search::Pending => {
			heap.write(cursor, lookup);
			return Ok(Step::Pending);
		}
		Search::Found(_) => true,
		Search::Missing => false,
	};
	state.edges[LOOKUP] = Id::NONE;
	if state.data[PHASE] == CHECK_RESULT {
		let result = lookup.edges[super::COLLECTION];
		if state.data[REMOVE] != 0 {
			if found {
				super::remove(heap, result, lookup.edges[super::CANDIDATE]);
			}
		} else if !found {
			super::append(heap, result, value, None)?;
		}
		state.data[REMOVE] = 0;
		state.data[PHASE] = if state.data[SCAN_OWN] != 0 {
			SCAN
		} else {
			ITERATE
		};
	} else {
		state.data[PHASE] = ITERATE;
		match method {
			Method::SymmetricDifference => {
				lookup_result(heap, &mut state, key, found)?
			}
			Method::Intersection if found => {
				lookup_result(heap, &mut state, key, false)?
			}
			Method::Disjoint | Method::Superset
				if found == matches!(method, Method::Disjoint) =>
			{
				iterator_protocol::begin_close(heap, state.edges[WALK]);
				state.data[PHASE] = CLOSE;
			}
			_ => {}
		}
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

fn apply_has(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	method: Method,
) -> Result<Step, MemoryError> {
	let detail = state.edges[SET_LIKE];
	let mut set_like = heap.read(detail);
	lookup_result(
		heap,
		&mut state,
		set_like.edges[CURRENT],
		matches!(method, Method::Difference),
	)?;
	set_like.edges[CURRENT] = Id::NONE;
	heap.write(detail, set_like);
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let state = heap.read(id);
	let detail = state.edges[SET_LIKE];
	let mut set_like = heap.read(detail);
	let other = set_like.edges[OTHER];
	let method = Method::decode(state.data[METHOD]).unwrap();
	Ok(match state.data[PHASE] {
		phase @ (GET_SIZE | GET_HAS | GET_KEYS) => Step::Get {
			other,
			name: ["size", "has", "keys"][phase as usize],
		},
		CHOOSE => return choose(heap, id, state, set_like, method),
		COPY => return copy_step(heap, id, state),
		ACQUIRE => Step::Acquire(state.edges[WALK]),
		SCAN => match iterator::for_each(heap, state.edges[WALK]) {
			iterator::ForEach::Pending => Step::Pending,
			iterator::ForEach::Done => Step::Done(completed(heap, id)),
			iterator::ForEach::Call {
				entry,
				continuation,
			} => {
				heap.require(5)?;
				heap.write(state.edges[WALK], continuation);
				let key = entry.edges[super::KEY];
				if method.produces_set() {
					set_like.edges[CURRENT] = key;
					heap.write(detail, set_like);
				}
				Step::CallHas {
					other,
					function: set_like.edges[HAS],
					key,
				}
			}
		},
		phase @ (ITERATE | CLOSE) => Step::Iterate {
			protocol: state.edges[WALK],
			closing: phase == CLOSE,
		},
		CHECK_SOURCE | CHECK_RESULT => return check(heap, id, state, method),
		APPLY_HAS => return apply_has(heap, id, state, method),
		FALSE => Step::Done(boolean(false)),
		_ => unreachable!(),
	})
}

pub(crate) fn valid_like(heap: &Heap<'_>, record: Record) -> bool {
	let operand = |id| {
		heap.get(id)
			.is_some_and(|value| value.kind == Kind::Operand)
	};
	let callable = |id| {
		heap.get(id).is_some_and(|value| {
			value.kind == Kind::Operand && intrinsic::callable(value)
		})
	};
	let size = f64::from_bits(record.number(SIZE));
	heap.get(record.edges[OTHER]).is_some_and(|value| {
		value.kind == Kind::Operand && !coercion::is_primitive(value)
	}) && (record.edges[HAS] == Id::NONE || callable(record.edges[HAS]))
		&& (record.edges[KEYS] == Id::NONE || callable(record.edges[KEYS]))
		&& (record.edges[CURRENT] == Id::NONE || operand(record.edges[CURRENT]))
		&& (record.edges[COPY_CURSOR] == Id::NONE
			|| heap.get(record.edges[COPY_CURSOR]).is_some_and(|entry| {
				entry.kind == Kind::CollectionEntry
					&& operand(entry.edges[super::KEY])
			}))
		&& size >= 0.0
		&& coercion::integer_or_infinity(size) == size
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let phase = record.data[PHASE];
	let receiver = record.edges[SOURCE];
	let result = record.edges[RESULT];
	let walk = record.edges[WALK];
	let Some(set_like) = heap
		.get(record.edges[SET_LIKE])
		.filter(|entry| entry.kind == Kind::SetLike)
	else {
		return false;
	};
	let Some(method) = Method::decode(record.data[METHOD]) else {
		return false;
	};
	let set = |id| {
		heap.get(id).is_some_and(|value| {
			value.kind == Kind::Operand
				&& super::backing(heap, value, Flavor::Set).is_some()
		})
	};
	let own_scan = record.data[SCAN_OWN] != 0;
	let scanned = if matches!(method, Method::Difference) {
		result
	} else {
		receiver
	};
	let current = set_like.edges[CURRENT];
	let expects_result = method.produces_set() && phase > CHOOSE;
	set(receiver)
		&& if expects_result {
			set(result)
		} else {
			result == Id::NONE
		}
		&& (set_like.edges[HAS] != Id::NONE) == (phase >= GET_KEYS)
		&& (set_like.edges[KEYS] != Id::NONE) == (phase >= CHOOSE)
		&& record.data[SCAN_OWN] <= 1
		&& record.data[REMOVE] <= 1
		&& (phase == CHECK_RESULT || record.data[REMOVE] == 0)
		&& (phase == COPY || set_like.edges[COPY_CURSOR] == Id::NONE)
		&& match phase {
			SCAN if expects_result => true,
			APPLY_HAS => expects_result && current != Id::NONE,
			_ => current == Id::NONE,
		}
		&& if matches!(phase, CHECK_SOURCE | CHECK_RESULT) {
			let lookup_target = if phase == CHECK_SOURCE {
				receiver
			} else {
				result
			};
			heap.get(record.edges[LOOKUP]).is_some_and(|lookup| {
				lookup.kind == Kind::CollectionOperation
					&& lookup.data[0] == super::Method::SetHas as u8
					&& lookup.edges[super::RECEIVER] == lookup_target
					&& is(lookup.edges[super::ARGUMENTS], Kind::Operand)
			})
		} else {
			record.edges[LOOKUP] == Id::NONE
		}
		&& match phase {
			GET_SIZE..=CHOOSE => walk == Id::NONE,
			SCAN | APPLY_HAS | FALSE | CHECK_RESULT if own_scan => {
				heap.get(walk).is_some_and(|state| {
					iterator::set_values_cursor(state, scanned)
				})
			}
			COPY if matches!(method, Method::Difference) => walk == Id::NONE,
			COPY => {
				matches!(method, Method::Union | Method::SymmetricDifference)
					&& is(walk, Kind::IteratorProtocol)
			}
			CHECK_RESULT => expects_result && is(walk, Kind::IteratorProtocol),
			ACQUIRE | ITERATE | CHECK_SOURCE | CLOSE => {
				!own_scan && is(walk, Kind::IteratorProtocol)
			}
			_ => false,
		}
}
