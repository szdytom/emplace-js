use crate::evaluation::{PropertyPresence, has_property};
use crate::heap::{Heap, Id, Kind, Record};
use crate::proxy::descriptor;
use crate::{
	MemoryError, array, intrinsic, namespace_keys, object, property_keys,
};

const OWNER: usize = 0;
const KEYS: usize = 1;
const OUTPUT: usize = 2;
const LOOKUP: usize = 3;
const MODE: usize = 0;
const PHASE: usize = 1;
const COLLECT: u8 = 0;
const COLLECTED: u8 = 1;
const PROXY_DESCRIPTOR: u8 = 2;
const PROXY_GET: u8 = 3;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Mode {
	Values,
	Entries,
	Descriptors,
}

pub(crate) enum Step {
	Pending,
	Done(Record),
	ReadGetter {
		getter: Record,
		receiver: Record,
	},
	ProxyKeys {
		proxy: Record,
		mode: property_keys::Mode,
	},
	ProxyDescriptor {
		proxy: Record,
		key: Record,
	},
	ProxyGet {
		proxy: Record,
		key: Record,
	},
	Uninitialized,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut input: Record,
	mode: Mode,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	input.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut input);
	let mut state = Record::new(Kind::OwnValues);
	state.data[MODE] = mode as u8;
	state.edges[OWNER] = heap.allocate(input)?;
	state.edges[OUTPUT] = if matches!(mode, Mode::Descriptors) {
		object::wrap(heap, None)?.edges[1]
	} else {
		array::allocate(heap, 0)?
	};
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let input = heap.read(state.edges[OWNER]);
	let active = state.edges[KEYS];
	let descriptors = state.data[MODE] == Mode::Descriptors as u8;
	let proxy = input.data[0] == intrinsic::PROXY;
	match state.data[PHASE] {
		COLLECT => {
			if proxy {
				return Ok(Step::ProxyKeys {
					proxy: input,
					mode: if descriptors {
						property_keys::Mode::All
					} else {
						property_keys::Mode::Names
					},
				});
			}
			if active == Id::NONE {
				state.edges[KEYS] = property_keys::start_any(
					heap,
					input,
					if descriptors {
						property_keys::Mode::All
					} else {
						property_keys::Mode::Names
					},
				)?;
			} else {
				match property_keys::advance(heap, active)? {
					namespace_keys::Step::Pending => {
						return Ok(Step::Pending);
					}
					namespace_keys::Step::Uninitialized => {
						return Ok(Step::Uninitialized);
					}
					namespace_keys::Step::Done(result) => {
						state.edges[KEYS] =
							array::first_item(heap.read(result.edges[1]));
						state.data[PHASE] = COLLECTED;
					}
				}
			}
			heap.write(id, state);
			Ok(Step::Pending)
		}
		COLLECTED => {
			let Some(item) = heap.get(active) else {
				return Ok(Step::Done(
					object::from_id(heap, state.edges[OUTPUT]).unwrap(),
				));
			};
			let (next, _, key) = array::indexed_item(item);
			if proxy {
				return Ok(Step::ProxyDescriptor { proxy: input, key });
			}
			match has_property(
				heap,
				input,
				key,
				&mut state.edges[LOOKUP],
				true,
				true,
			)? {
				PropertyPresence::Pending => {
					heap.write(id, state);
					return Ok(Step::Pending);
				}
				PropertyPresence::Uninitialized => {
					return Ok(Step::Uninitialized);
				}
				PropertyPresence::Present(value, flags) if descriptors => {
					heap.require(10)?;
					let descriptor =
						object::descriptor_object(heap, value, flags)?;
					let key =
						object::PropertyKey::from_operand(heap, key).unwrap();
					object::set_property(
						heap,
						state.edges[OUTPUT],
						Id::NONE,
						key,
						descriptor,
					)?;
				}
				PropertyPresence::Present(value, flags)
					if flags & object::ENUMERABLE != 0 =>
				{
					let value = if let Some(accessor) = object::accessor(value)
					{
						if let Some(getter) =
							object::accessor_method(heap, accessor, false)
						{
							return Ok(Step::ReadGetter {
								getter,
								receiver: input,
							});
						}
						Record::new(Kind::Operand)
					} else {
						value
					};
					append(heap, state, key, value)?;
				}
				_ => {}
			}
			state.edges[KEYS] = next;
			state.edges[LOOKUP] = Id::NONE;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		PROXY_DESCRIPTOR => Ok(Step::Pending),
		PROXY_GET if proxy => {
			let Some(item) = heap.get(active) else {
				return Ok(Step::Pending);
			};
			let (_, _, key) = array::indexed_item(item);
			Ok(Step::ProxyGet { proxy: input, key })
		}
		_ => Ok(Step::Pending),
	}
}

pub(crate) fn expect_proxy_descriptor(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[PHASE] = PROXY_DESCRIPTOR;
	heap.write(id, state);
}

fn append(
	heap: &mut Heap<'_>,
	state: Record,
	key: Record,
	value: Record,
) -> Result<(), MemoryError> {
	let item = if state.data[MODE] == Mode::Values as u8 {
		value
	} else {
		heap.require(4)?;
		let pair = array::allocate(heap, 0)?;
		array::append(heap, pair, Some(key))?;
		array::append(heap, pair, Some(value))?;
		object::from_id(heap, pair).unwrap()
	};
	array::append(heap, state.edges[OUTPUT], Some(item))
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
) -> Result<bool, MemoryError> {
	let mut state = heap.read(id);
	let input = heap.read(state.edges[OWNER]);
	let descriptors = state.data[MODE] == Mode::Descriptors as u8;
	if input.data[0] == intrinsic::PROXY {
		match state.data[PHASE] {
			COLLECT => {
				let keys = value.edges[1];
				state.edges[KEYS] = array::first_item(heap.read(keys));
				state.data[PHASE] = COLLECTED;
				heap.write(id, state);
				return Ok(true);
			}
			PROXY_DESCRIPTOR => {
				if descriptor::undefined(value) {
					let Some(item) = heap.get(state.edges[KEYS]) else {
						return Ok(false);
					};
					let (next, _, _) = array::indexed_item(item);
					state.edges[KEYS] = next;
					state.edges[LOOKUP] = Id::NONE;
					state.data[PHASE] = COLLECTED;
					heap.write(id, state);
					return Ok(true);
				}
				if descriptors {
					let Some(item) = heap.get(state.edges[KEYS]) else {
						return Ok(false);
					};
					let (next, _, key) = array::indexed_item(item);
					heap.require(4)?;
					let mut descriptor_value = value;
					descriptor_value.edges[0] = Id::NONE;
					intrinsic::detach_receiver(&mut descriptor_value);
					let key =
						object::PropertyKey::from_operand(heap, key).unwrap();
					object::set_property(
						heap,
						state.edges[OUTPUT],
						Id::NONE,
						key,
						descriptor_value,
					)?;
					state.edges[KEYS] = next;
					state.edges[LOOKUP] = Id::NONE;
					state.data[PHASE] = COLLECTED;
					heap.write(id, state);
					return Ok(true);
				}
				if descriptor::descriptor_flag(heap, value, b"enumerable") {
					state.data[PHASE] = PROXY_GET;
					heap.write(id, state);
					return Ok(true);
				}
				let Some(item) = heap.get(state.edges[KEYS]) else {
					return Ok(false);
				};
				let (next, _, _) = array::indexed_item(item);
				state.edges[KEYS] = next;
				state.edges[LOOKUP] = Id::NONE;
				state.data[PHASE] = COLLECTED;
				heap.write(id, state);
				return Ok(true);
			}
			PROXY_GET => {
				let Some(item) = heap.get(state.edges[KEYS]) else {
					return Ok(false);
				};
				let (next, _, key) = array::indexed_item(item);
				append(heap, state, key, value)?;
				state.edges[KEYS] = next;
				state.edges[LOOKUP] = Id::NONE;
				state.data[PHASE] = COLLECTED;
				heap.write(id, state);
				return Ok(true);
			}
			_ => return Ok(false),
		}
	}
	if descriptors {
		return Ok(false);
	}
	let Some(item) = heap
		.get(state.edges[KEYS])
		.filter(|item| item.kind == Kind::ArrayItem)
	else {
		return Ok(false);
	};
	let (next, _, key) = array::indexed_item(item);
	append(heap, state, key, value)?;
	state.edges[KEYS] = next;
	state.edges[LOOKUP] = Id::NONE;
	state.data[PHASE] = COLLECTED;
	heap.write(id, state);
	Ok(true)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let keys = state.edges[KEYS];
	let lookup = state.edges[LOOKUP];
	let descriptors = state.data[MODE] == Mode::Descriptors as u8;
	let proxy = heap.get(state.edges[OWNER]).is_some_and(|owner| {
		owner.kind == Kind::Operand && owner.data[0] == intrinsic::PROXY
	});
	let key_valid = heap.get(keys).is_some_and(|item| {
		item.kind == Kind::ArrayItem
			&& (array::operand(item).data[0] == intrinsic::TEXT
				|| (descriptors
					&& array::operand(item).data[0] == intrinsic::SYMBOL))
	});
	state.data[MODE] <= Mode::Descriptors as u8
		&& is(state.edges[OWNER], Kind::Operand)
		&& is(
			state.edges[OUTPUT],
			if descriptors {
				Kind::Object
			} else {
				Kind::Array
			},
		)
		&& match state.data[PHASE] {
			COLLECT if proxy => keys == Id::NONE && lookup == Id::NONE,
			COLLECT => {
				lookup == Id::NONE
					&& (keys == Id::NONE
						|| is(keys, Kind::PropertyKeys)
						|| is(keys, Kind::NamespaceKeys))
			}
			COLLECTED => {
				keys == Id::NONE && lookup == Id::NONE
					|| key_valid
						&& (if proxy {
							lookup == Id::NONE
						} else {
							lookup == Id::NONE
								|| crate::evaluation::valid_property_cursor(
									heap, lookup,
								)
								|| is(lookup, Kind::TextAccess)
						})
			}
			PROXY_DESCRIPTOR => proxy && lookup == Id::NONE && key_valid,
			PROXY_GET => {
				proxy && !descriptors && lookup == Id::NONE && key_valid
			}
			_ => false,
		}
}
