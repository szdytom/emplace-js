use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, coercion, evaluation, intrinsic, iterator_protocol,
};

use super::{Flavor, Search, iterator};

const SOURCE: usize = 0;
const SET_LIKE: usize = 1;
const WALK: usize = 2;
const LOOKUP: usize = 3;
const METHOD: usize = 0;
const PHASE: usize = 1;

const OTHER: usize = 0;
const HAS: usize = 1;
const KEYS: usize = 2;
const SIZE: usize = 8;

const GET_SIZE: u8 = 0;
const GET_HAS: u8 = 1;
const GET_KEYS: u8 = 2;
const CHOOSE: u8 = 3;
const SCAN: u8 = 4;
const ITERATE: u8 = 5;
const CHECK: u8 = 6;
const CLOSE: u8 = 7;
const FALSE: u8 = 8;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Method {
	Disjoint,
	Subset,
	Superset,
}

pub(super) const METHODS: &[(&str, Method)] = &[
	("isDisjointFrom", Method::Disjoint),
	("isSubsetOf", Method::Subset),
	("isSupersetOf", Method::Superset),
];

impl Method {
	pub(crate) fn decode(tag: u8) -> Option<Self> {
		METHODS.get(tag as usize).map(|&(_, method)| method)
	}
}

pub(crate) fn signature(tag: u8) -> Option<(&'static str, f64)> {
	METHODS.get(tag as usize).map(|&(name, _)| (name, 1.0))
}

pub(crate) enum Step {
	Get { other: Id, name: &'static str },
	CallHas { other: Id, function: Id, key: Id },
	Iterate { protocol: Id, closing: bool },
	Done(bool),
	Pending,
}

pub(crate) enum Error {
	Type,
	Range,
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
			let disjoint = matches!(
				Method::decode(state.data[METHOD]),
				Some(Method::Disjoint)
			);
			if evaluation::truthy(heap, &value) == disjoint {
				FALSE
			} else {
				SCAN
			}
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(rest)
}

fn backing(heap: &Heap<'_>, state: Record) -> Id {
	super::backing(heap, heap.read(state.edges[SOURCE]), Flavor::Set).unwrap()
}

fn choose(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	set_like: Record,
	method: Method,
) -> Result<Step, MemoryError> {
	let source = backing(heap, state);
	let own_size = f64::from(super::size(heap, source));
	let other_size = f64::from_bits(set_like.number(SIZE));
	let scan_own = match method {
		Method::Subset if own_size > other_size => {
			return Ok(Step::Done(false));
		}
		Method::Superset if own_size < other_size => {
			return Ok(Step::Done(false));
		}
		Method::Subset => true,
		Method::Superset => false,
		Method::Disjoint => own_size <= other_size,
	};
	if scan_own {
		state.edges[WALK] =
			iterator::start_values(heap, state.edges[SOURCE], source)?;
		state.data[PHASE] = SCAN;
	} else {
		state.edges[WALK] = iterator_protocol::start_with_method(
			heap,
			set_like.edges[OTHER],
			set_like.edges[KEYS],
		)?;
		state.data[PHASE] = ITERATE;
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn yielded(heap: &mut Heap<'_>, id: Id) -> Result<(), MemoryError> {
	heap.require(1)?;
	let mut state = heap.read(id);
	let source = backing(heap, state);
	let key = iterator_protocol::take_element(heap, state.edges[WALK], false);
	state.edges[LOOKUP] = super::start(
		heap,
		super::Method::SetHas,
		state.edges[SOURCE],
		source,
		key,
	)?;
	state.data[PHASE] = CHECK;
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
	let key = heap.read(lookup.edges[super::ARGUMENTS]);
	let found = match super::search(heap, &mut lookup, key)? {
		Search::Pending => {
			heap.write(cursor, lookup);
			return Ok(Step::Pending);
		}
		Search::Found(_) => true,
		Search::Missing => false,
	};
	state.edges[LOOKUP] = Id::NONE;
	state.data[PHASE] = if found == matches!(method, Method::Disjoint) {
		iterator_protocol::begin_close(heap, state.edges[WALK]);
		CLOSE
	} else {
		ITERATE
	};
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let state = heap.read(id);
	let set_like = heap.read(state.edges[SET_LIKE]);
	let other = set_like.edges[OTHER];
	let method = Method::decode(state.data[METHOD]).unwrap();
	Ok(match state.data[PHASE] {
		phase @ (GET_SIZE | GET_HAS | GET_KEYS) => Step::Get {
			other,
			name: ["size", "has", "keys"][phase as usize],
		},
		CHOOSE => return choose(heap, id, state, set_like, method),
		SCAN => match iterator::for_each(heap, state.edges[WALK]) {
			iterator::ForEach::Pending => Step::Pending,
			iterator::ForEach::Done => Step::Done(true),
			iterator::ForEach::Call {
				entry,
				continuation,
			} => {
				heap.require(5)?;
				heap.write(state.edges[WALK], continuation);
				Step::CallHas {
					other,
					function: set_like.edges[HAS],
					key: entry.edges[super::KEY],
				}
			}
		},
		phase @ (ITERATE | CLOSE) => Step::Iterate {
			protocol: state.edges[WALK],
			closing: phase == CLOSE,
		},
		CHECK => return check(heap, id, state, method),
		FALSE => Step::Done(false),
		_ => unreachable!(),
	})
}

pub(crate) fn valid_like(heap: &Heap<'_>, record: Record) -> bool {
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
		&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
		&& size >= 0.0
		&& coercion::integer_or_infinity(size) == size
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let phase = record.data[PHASE];
	let receiver = record.edges[SOURCE];
	let walk = record.edges[WALK];
	let Some(set_like) = heap
		.get(record.edges[SET_LIKE])
		.filter(|entry| entry.kind == Kind::SetLike)
	else {
		return false;
	};
	Method::decode(record.data[METHOD]).is_some()
		&& heap.get(receiver).is_some_and(|value| {
			value.kind == Kind::Operand
				&& super::backing(heap, value, Flavor::Set).is_some()
		})
		&& (set_like.edges[HAS] != Id::NONE) == (phase >= GET_KEYS)
		&& (set_like.edges[KEYS] != Id::NONE) == (phase >= CHOOSE)
		&& record.edges[4] == Id::NONE
		&& if phase == CHECK {
			heap.get(record.edges[LOOKUP]).is_some_and(|lookup| {
				lookup.kind == Kind::CollectionOperation
					&& lookup.data[0] == super::Method::SetHas as u8
					&& lookup.edges[super::RECEIVER] == receiver
					&& is(lookup.edges[super::ARGUMENTS], Kind::Operand)
			})
		} else {
			record.edges[LOOKUP] == Id::NONE
		}
		&& match phase {
			GET_SIZE..=CHOOSE => walk == Id::NONE,
			SCAN | FALSE => heap.get(walk).is_some_and(|state| {
				iterator::set_values_cursor(state, receiver)
			}),
			ITERATE | CHECK | CLOSE => is(walk, Kind::IteratorProtocol),
			_ => false,
		}
}
