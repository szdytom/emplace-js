use crate::evaluation::{PropertyPresence, has_property};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, object, symbol, text};

const INPUT: usize = 0;
const SEARCH: usize = 1;
const VALUE: usize = 2;
const HOOK: usize = 3;
const HINT: usize = 1;
const METHOD_INDEX: usize = 2;
const ORDINARY_ONLY: usize = 3;

const FIND_METHOD: u8 = 0;
const READ_METHOD: u8 = 1;
const PRIMITIVE: u8 = 2;

const EXOTIC: u8 = 0;
const FIRST_ORDINARY: u8 = 1;
const EXHAUSTED: u8 = 3;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Hint {
	Default,
	String,
	Number,
}

impl Hint {
	pub(crate) fn name(self) -> &'static str {
		match self {
			Self::Default => "default",
			Self::String => "string",
			Self::Number => "number",
		}
	}
}

pub(crate) enum Step {
	Pending,
	ReadProxy {
		target: Record,
		key: Record,
		receiver: Record,
	},
	Call {
		callable: Record,
		receiver: Record,
		getter: bool,
		argument: Option<Hint>,
	},
	Done(Record),
	Invalid,
	Uninitialized,
}

pub(crate) fn is_primitive(value: Record) -> bool {
	matches!(
		value.data[0],
		intrinsic::PRIMITIVE
			| intrinsic::TEXT
			| intrinsic::SYMBOL
			| intrinsic::BIGINT
	)
}

pub(crate) fn supports_object(value: Record) -> bool {
	object::stores_properties(value)
		|| matches!(
			value.data[0],
			intrinsic::MODULE_NAMESPACE | intrinsic::PROXY
		)
		|| intrinsic::callable(value)
}

pub(crate) fn integer_or_infinity(number: f64) -> f64 {
	if number.is_nan() {
		0.0
	} else {
		libm::trunc(number)
	}
}

pub(crate) fn relative_index(number: f64, length: u32) -> u32 {
	relative_index_wide(number, u64::from(length)) as u32
}

pub(crate) fn relative_index_wide(number: f64, length: u64) -> u64 {
	let index = integer_or_infinity(number);
	let length = length as f64;
	let adjusted = if index < 0.0 { length + index } else { index };
	adjusted.clamp(0.0, length) as u64
}

pub(crate) fn to_index(number: f64) -> Option<u64> {
	let integer = integer_or_infinity(number);
	(0.0..=9_007_199_254_740_991.0)
		.contains(&integer)
		.then_some(integer as u64)
}

pub(crate) fn receiver(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[INPUT])
}

pub(crate) fn result(heap: &Heap<'_>, state: Record) -> Option<Record> {
	(state.data[0] == PRIMITIVE).then(|| heap.read(state.edges[VALUE]))
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	value: Record,
	hint: Hint,
) -> Result<Id, MemoryError> {
	let hook = if value.data[0] == intrinsic::MODULE_NAMESPACE {
		Id::NONE
	} else {
		symbol::existing_well_known(heap, symbol::TO_PRIMITIVE)
	};
	start_conversion(heap, value, hint, hook, false)
}

pub(crate) fn start_ordinary(
	heap: &mut Heap<'_>,
	value: Record,
	hint: Hint,
) -> Result<Id, MemoryError> {
	start_conversion(heap, value, hint, Id::NONE, true)
}

fn start_conversion(
	heap: &mut Heap<'_>,
	mut value: Record,
	hint: Hint,
	hook: Id,
	ordinary_only: bool,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	let mut conversion = Record::new(Kind::Coercion);
	conversion.edges[INPUT] = heap.allocate(value)?;
	conversion.edges[HOOK] = hook;
	conversion.data[HINT] = hint as u8;
	conversion.data[ORDINARY_ONLY] = u8::from(ordinary_only);
	conversion.data[METHOD_INDEX] = if hook == Id::NONE {
		FIRST_ORDINARY
	} else {
		EXOTIC
	};
	heap.allocate(conversion)
}

fn hint(state: Record) -> Hint {
	match state.data[HINT] {
		0 => Hint::Default,
		1 => Hint::String,
		2 => Hint::Number,
		_ => unreachable!(),
	}
}

fn next_method(state: &mut Record) {
	state.data[0] = FIND_METHOD;
	state.data[METHOD_INDEX] += 1;
	state.edges[SEARCH] = Id::NONE;
	state.edges[VALUE] = Id::NONE;
}

fn use_method(state: &mut Record, receiver: Record, callable: Record) -> Step {
	let exotic = state.data[METHOD_INDEX] == EXOTIC;
	if intrinsic::callable(callable) {
		Step::Call {
			callable,
			receiver,
			getter: false,
			argument: exotic.then(|| hint(*state)),
		}
	} else if exotic
		&& !(callable.data[0] == intrinsic::PRIMITIVE
			&& matches!(
				Value::decode(&callable),
				Some(Value::Null | Value::Undefined)
			)) {
		Step::Invalid
	} else {
		next_method(state);
		Step::Pending
	}
}

fn read_method(
	heap: &Heap<'_>,
	state: &mut Record,
	receiver: Record,
	value: Record,
) -> Step {
	if let Some(getter) = object::accessor(value)
		.and_then(|pair| object::accessor_method(heap, pair, false))
	{
		return Step::Call {
			callable: getter,
			receiver,
			getter: true,
			argument: None,
		};
	}
	let callable = if value.kind == Kind::Property {
		object::operand(value)
	} else {
		value
	};
	use_method(state, receiver, callable)
}

fn find_method(
	heap: &mut Heap<'_>,
	state: &mut Record,
	receiver: Record,
) -> Result<Step, MemoryError> {
	let index = state.data[METHOD_INDEX];
	if index == EXHAUSTED {
		return Ok(Step::Invalid);
	}
	let string_first = matches!(hint(*state), Hint::String);
	let method = if (index == FIRST_ORDINARY) == string_first {
		"toString"
	} else {
		"valueOf"
	};
	if !object::stores_properties(receiver) {
		let key = if index == EXOTIC {
			symbol::operand(state.edges[HOOK])
		} else {
			if state.edges[VALUE] == Id::NONE {
				state.edges[VALUE] = text::ascii(heap, method)?;
				return Ok(Step::Pending);
			}
			text::operand(state.edges[VALUE])
		};
		return Ok(
			match has_property(
				heap,
				receiver,
				key,
				&mut state.edges[SEARCH],
				receiver.data[0] == intrinsic::MODULE_NAMESPACE,
				true,
			)? {
				PropertyPresence::Pending => Step::Pending,
				PropertyPresence::Proxy(proxy) => Step::ReadProxy {
					target: object::from_id(heap, proxy).unwrap(),
					key,
					receiver,
				},
				PropertyPresence::Present(value, _) => {
					read_method(heap, state, receiver, value)
				}
				PropertyPresence::Uninitialized => Step::Uninitialized,
				PropertyPresence::Absent
				| PropertyPresence::TypedInvalid(_) => {
					next_method(state);
					Step::Pending
				}
			},
		);
	}
	if index == FIRST_ORDINARY && state.data[ORDINARY_ONLY] == 0 {
		let value = object::unbox_boolean(heap, receiver);
		if is_primitive(value) {
			state.edges[VALUE] = heap.allocate(value)?;
			state.data[0] = PRIMITIVE;
			return Ok(Step::Done(value));
		}
	}
	let cursor = state.edges[SEARCH];
	if cursor == Id::NONE {
		state.edges[SEARCH] =
			object::prepare_search(heap, receiver.edges[1], true)?;
		return Ok(Step::Pending);
	}
	let search = if index == EXOTIC {
		object::search(
			heap,
			cursor,
			object::PropertyKey::Symbol(state.edges[HOOK]),
		)?
	} else {
		object::search_known_name(heap, cursor, method.as_bytes())?
	};
	Ok(match search {
		object::Search::Pending => Step::Pending,
		object::Search::Proxy(proxy) => Step::ReadProxy {
			target: object::from_id(heap, proxy).unwrap(),
			key: if index == EXOTIC {
				symbol::operand(state.edges[HOOK])
			} else {
				text::operand(text::ascii(heap, method)?)
			},
			receiver,
		},
		object::Search::Found(id) => {
			read_method(heap, state, receiver, heap.read(id))
		}
		object::Search::Missing
		| object::Search::ArrayLength(_)
		| object::Search::TypedElement(_, _)
		| object::Search::TypedInvalid(_) => {
			next_method(state);
			Step::Pending
		}
	})
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let receiver = heap.read(state.edges[INPUT]);
	let result = match state.data[0] {
		PRIMITIVE => Step::Done(heap.read(state.edges[VALUE])),
		READ_METHOD => {
			let callable = heap.read(state.edges[VALUE]);
			use_method(&mut state, receiver, callable)
		}
		FIND_METHOD => find_method(heap, &mut state, receiver)?,
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(result)
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	slot: Id,
	getter: bool,
) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	if getter || is_primitive(value) {
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut value);
		heap.write(slot, value);
		state.edges[SEARCH] = Id::NONE;
		state.edges[VALUE] = slot;
		state.data[0] = if getter { READ_METHOD } else { PRIMITIVE };
	} else {
		let exotic = state.data[METHOD_INDEX] == EXOTIC;
		next_method(&mut state);
		if exotic {
			state.data[METHOD_INDEX] = EXHAUSTED;
		}
	}
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let index = state.data[METHOD_INDEX];
	let cursor = state.edges[SEARCH];
	let hook = state.edges[HOOK];
	let Some(input) = heap.get(state.edges[INPUT]) else {
		return false;
	};
	let namespace = input.data[0] == intrinsic::MODULE_NAMESPACE;
	input.kind == Kind::Operand
		&& supports_object(input)
		&& state.data[HINT] <= Hint::Number as u8
		&& index <= EXHAUSTED
		&& state.data[ORDINARY_ONLY] <= 1
		&& (state.data[ORDINARY_ONLY] == 0 && !namespace || hook == Id::NONE)
		&& if hook == Id::NONE {
			index != EXOTIC
		} else {
			heap.get(hook).is_some_and(|record| {
				symbol::has_well_known_index(record, symbol::TO_PRIMITIVE)
			})
		}
		&& match state.data[0] {
			FIND_METHOD if !object::stores_properties(input) => {
				let key = state.edges[VALUE];
				key == Id::NONE && cursor == Id::NONE
					|| index < EXHAUSTED
						&& (index == EXOTIC && key == Id::NONE
							|| is(key, Kind::Text))
						&& (cursor == Id::NONE
							|| is(
								cursor,
								if namespace {
									Kind::ExportResolution
								} else {
									Kind::PropertySearch
								},
							))
			}
			FIND_METHOD => {
				state.edges[VALUE] == Id::NONE
					&& (cursor == Id::NONE
						|| index < EXHAUSTED
							&& is(cursor, Kind::PropertySearch))
			}
			READ_METHOD => {
				index < EXHAUSTED
					&& cursor == Id::NONE
					&& is(state.edges[VALUE], Kind::Operand)
			}
			PRIMITIVE => {
				index < EXHAUSTED
					&& cursor == Id::NONE
					&& heap.get(state.edges[VALUE]).is_some_and(|value| {
						value.kind == Kind::Operand && is_primitive(value)
					})
			}
			_ => false,
		}
}
