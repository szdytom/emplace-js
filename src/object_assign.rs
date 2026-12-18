use crate::evaluation::{PropertyPresence, has_property};
use crate::heap::{Heap, Id, Kind, Record};
use crate::proxy::descriptor as proxy_descriptor;
use crate::{
	MemoryError, Value, array, binding_object, coercion, intrinsic,
	namespace_keys, object, property_keys, symbol,
};

const TARGET: usize = 0;
const SOURCE: usize = 1;
const KEYS: usize = 2;
const LOOKUP: usize = 3;
const VALUE: usize = 4;
const COPY: usize = 1;
const NEXT_PHASE: usize = 2;

const START_SOURCE: u8 = 0;
const ENUMERATE: u8 = 1;
const READ: u8 = 2;
const WRITE: u8 = 3;
const EXCLUDE: u8 = 4;
const WAIT_KEYS: u8 = 5;
const WAIT_DESCRIPTOR: u8 = 6;
const READ_GET: u8 = 7;
const WAIT_GET: u8 = 8;

pub(crate) enum Step {
	Pending,
	ReadGetter {
		getter: Record,
		receiver: Record,
	},
	RequestKeys {
		proxy: Record,
	},
	RequestDescriptor {
		proxy: Record,
		key: Record,
	},
	RequestGet {
		proxy: Record,
		key: Record,
	},
	Set {
		target: Record,
		key: Record,
		value: Record,
		define: bool,
	},
	Done(Record),
	Uninitialized,
}

fn nullish(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& matches!(Value::decode(&value), Some(Value::Undefined | Value::Null))
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	input: Record,
) -> Result<Option<Id>, MemoryError> {
	if nullish(input) {
		return Ok(None);
	}
	let slots = match input.data[0] {
		intrinsic::TEXT => object::string_wrapper_slots(heap),
		intrinsic::SYMBOL => 1 + symbol::prototype_slots(heap),
		intrinsic::PRIMITIVE => 1,
		_ => 0,
	};
	heap.require(2 + slots)?;
	let mut target = if coercion::is_primitive(input) {
		object::wrap(heap, Some(input))?
	} else {
		input
	};
	intrinsic::detach_receiver(&mut target);
	target.edges[0] = Id::NONE;
	let target = heap.allocate(target)?;
	create_state(heap, target, input.edges[0], false).map(Some)
}

pub(crate) fn start_copy(
	heap: &mut Heap<'_>,
	target: Id,
	source: Id,
) -> Result<Id, MemoryError> {
	create_state(heap, target, source, true)
}

fn create_state(
	heap: &mut Heap<'_>,
	target: Id,
	source: Id,
	copy: bool,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::ObjectAssign);
	state.edges[TARGET] = target;
	state.edges[SOURCE] = source;
	state.data[COPY] = u8::from(copy);
	heap.allocate(state)
}

fn next_source(state: &mut Record, source: Record) {
	state.edges[SOURCE] = if state.data[COPY] == 0 {
		source.edges[0]
	} else {
		Id::NONE
	};
	state.data[0] = START_SOURCE;
}

fn read_property(
	heap: &mut Heap<'_>,
	state: &mut Record,
	source: Record,
	item: Record,
	next_phase: u8,
) -> Result<Step, MemoryError> {
	let (next, _, key) = array::indexed_item(item);
	match has_property(heap, source, key, &mut state.edges[LOOKUP], true, true)?
	{
		PropertyPresence::Pending => {}
		PropertyPresence::Uninitialized => return Ok(Step::Uninitialized),
		PropertyPresence::Present(mut value, flags)
			if flags & object::ENUMERABLE != 0 =>
		{
			if let Some(accessor) = object::accessor(value) {
				if let Some(getter) =
					object::accessor_method(heap, accessor, false)
				{
					return Ok(Step::ReadGetter {
						getter,
						receiver: source,
					});
				}
				value = Record::new(Kind::Operand);
			}
			intrinsic::detach_receiver(&mut value);
			value.edges[0] = Id::NONE;
			state.edges[VALUE] = heap.allocate(value)?;
			state.edges[LOOKUP] = Id::NONE;
			state.data[0] = WRITE;
		}
		_ => {
			state.edges[LOOKUP] = Id::NONE;
			state.edges[KEYS] = next;
			state.data[0] = next_phase;
		}
	}
	Ok(Step::Pending)
}

fn exclude_key(
	heap: &mut Heap<'_>,
	state: &mut Record,
	item: Record,
	exclusions: Id,
) -> Result<(), MemoryError> {
	let cursor = state.edges[LOOKUP];
	if cursor == Id::NONE {
		state.edges[LOOKUP] = object::prepare_search(heap, exclusions, false)?;
		return Ok(());
	}
	let (next, _, key) = array::indexed_item(item);
	let key = object::PropertyKey::from_operand(heap, key).unwrap();
	match object::search(heap, cursor, key)? {
		object::Search::Proxy(_) => unreachable!(),
		object::Search::Pending => {}
		object::Search::Found(_)
		| object::Search::ArrayLength(_)
		| object::Search::TypedElement(_, _) => {
			state.edges[KEYS] = next;
			state.edges[LOOKUP] = Id::NONE;
		}
		object::Search::Missing | object::Search::TypedInvalid(_) => {
			state.edges[LOOKUP] = Id::NONE;
			state.data[0] = READ;
		}
	}
	Ok(())
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let Some(input) = heap.get(state.edges[SOURCE]) else {
		return Ok(Step::Done(heap.read(state.edges[TARGET])));
	};
	let (source, exclusions, next_phase) = if input.kind == Kind::BindingObject
	{
		(
			binding_object::source(heap, input),
			binding_object::exclusions(input),
			EXCLUDE,
		)
	} else {
		(input, Id::NONE, READ)
	};
	let active = state.edges[KEYS];
	let step = match state.data[0] {
		START_SOURCE if nullish(source) => {
			next_source(&mut state, source);
			Step::Pending
		}
		START_SOURCE if source.data[0] == intrinsic::PROXY => {
			state.data[0] = WAIT_KEYS;
			state.data[NEXT_PHASE] = next_phase;
			Step::RequestKeys { proxy: source }
		}
		START_SOURCE => {
			state.edges[KEYS] = property_keys::start_any(
				heap,
				source,
				property_keys::Mode::All,
			)?;
			state.data[0] = ENUMERATE;
			Step::Pending
		}
		ENUMERATE => match property_keys::advance(heap, active)? {
			namespace_keys::Step::Pending => Step::Pending,
			namespace_keys::Step::Uninitialized => Step::Uninitialized,
			namespace_keys::Step::Done(keys) => {
				state.edges[KEYS] = array::first_item(heap.read(keys.edges[1]));
				state.data[0] = next_phase;
				Step::Pending
			}
		},
		READ | EXCLUDE => {
			if let Some(item) = heap.get(active) {
				if state.data[0] == EXCLUDE {
					exclude_key(heap, &mut state, item, exclusions)?;
					Step::Pending
				} else if source.data[0] == intrinsic::PROXY {
					let (_, _, key) = array::indexed_item(item);
					state.data[0] = WAIT_DESCRIPTOR;
					Step::RequestDescriptor { proxy: source, key }
				} else {
					read_property(heap, &mut state, source, item, next_phase)?
				}
			} else {
				next_source(&mut state, source);
				Step::Pending
			}
		}
		READ_GET => {
			let Some(item) = heap.get(active) else {
				state.data[0] = READ;
				heap.write(id, state);
				return Ok(Step::Pending);
			};
			let (_, _, key) = array::indexed_item(item);
			state.data[0] = WAIT_GET;
			Step::RequestGet { proxy: source, key }
		}
		WRITE => {
			let (_, _, key) = array::indexed_item(heap.read(active));
			Step::Set {
				target: heap.read(state.edges[TARGET]),
				key,
				value: heap.read(state.edges[VALUE]),
				define: state.data[COPY] != 0,
			}
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(step)
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	slot: Id,
	written: bool,
) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	match state.data[0] {
		WAIT_KEYS => {
			if let Some(keys) = heap
				.get(value.edges[1])
				.filter(|record| record.kind == Kind::Array)
			{
				state.edges[KEYS] = array::first_item(keys);
			}
			state.data[0] = state.data[NEXT_PHASE];
			heap.write(id, state);
			return rest;
		}
		WAIT_DESCRIPTOR => {
			let next_phase = state.data[NEXT_PHASE];
			let Some(item) = heap.get(state.edges[KEYS]) else {
				state.data[0] = if next_phase == 0 { READ } else { next_phase };
				heap.write(id, state);
				return rest;
			};
			let (next, _, _) = array::indexed_item(item);
			let present = !proxy_descriptor::undefined(value)
				&& proxy_descriptor::descriptor_flag(
					heap,
					value,
					b"enumerable",
				);
			if present {
				state.data[0] = READ_GET;
			} else {
				state.edges[KEYS] = next;
				state.edges[LOOKUP] = Id::NONE;
				state.data[0] = if next_phase == 0 { READ } else { next_phase };
			}
			heap.write(id, state);
			return rest;
		}
		_ => {}
	}
	if written {
		state.edges[KEYS] = array::indexed_item(heap.read(state.edges[KEYS])).0;
		state.edges[VALUE] = Id::NONE;
		state.data[0] =
			if heap.read(state.edges[SOURCE]).kind == Kind::BindingObject {
				EXCLUDE
			} else {
				READ
			};
	} else {
		intrinsic::detach_receiver(&mut value);
		value.edges[0] = Id::NONE;
		heap.write(slot, value);
		state.edges[VALUE] = slot;
		state.edges[LOOKUP] = Id::NONE;
		state.data[0] = WRITE;
	}
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|value| value.kind == kind);
	let source = state.edges[SOURCE];
	let key = state.edges[KEYS];
	let lookup = state.edges[LOOKUP];
	let value = state.edges[VALUE];
	let phase = state.data[0];
	let actual_source = heap.get(source).map(|value| {
		if value.kind == Kind::BindingObject {
			binding_object::source(heap, value)
		} else {
			value
		}
	});
	let proxy = actual_source.is_some_and(|value| {
		value.kind == Kind::Operand && value.data[0] == intrinsic::PROXY
	});
	state.data[COPY] <= 1
		&& heap.get(state.edges[TARGET]).is_some_and(|target| {
			target.kind == Kind::Operand && !coercion::is_primitive(target)
		})
		&& (source == Id::NONE && phase == START_SOURCE
			|| is(source, Kind::Operand)
			|| state.data[COPY] == 1 && is(source, Kind::BindingObject))
		&& match phase {
			START_SOURCE => {
				key == Id::NONE && lookup == Id::NONE && value == Id::NONE
			}
			ENUMERATE => {
				(is(key, Kind::PropertyKeys) || is(key, Kind::NamespaceKeys))
					&& lookup == Id::NONE
					&& value == Id::NONE
			}
			READ | READ_GET => {
				(key == Id::NONE && lookup == Id::NONE
					|| is(key, Kind::ArrayItem)
						&& (lookup == Id::NONE
							|| crate::evaluation::valid_property_cursor(
								heap, lookup,
							)
							|| is(lookup, Kind::TextAccess)))
					&& value == Id::NONE
					&& (phase == READ || proxy && is(key, Kind::ArrayItem))
			}
			WAIT_KEYS => {
				proxy
					&& key == Id::NONE
					&& lookup == Id::NONE
					&& value == Id::NONE
			}
			WAIT_DESCRIPTOR => {
				proxy
					&& is(key, Kind::ArrayItem)
					&& lookup == Id::NONE
					&& value == Id::NONE
			}
			WAIT_GET => {
				proxy
					&& is(key, Kind::ArrayItem)
					&& lookup == Id::NONE
					&& value == Id::NONE
			}
			WRITE => {
				is(key, Kind::ArrayItem)
					&& lookup == Id::NONE
					&& is(value, Kind::Operand)
			}
			EXCLUDE => {
				is(source, Kind::BindingObject)
					&& value == Id::NONE
					&& (key == Id::NONE && lookup == Id::NONE
						|| is(key, Kind::ArrayItem)
							&& (lookup == Id::NONE
								|| is(lookup, Kind::PropertySearch)))
			}
			_ => false,
		}
}
