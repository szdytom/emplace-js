use crate::heap::{Heap, Id, Kind, Record};
use crate::proxy::descriptor as proxy_descriptor;
use crate::{
	MemoryError, array, evaluation, intrinsic, namespace_keys, object,
	property_definition, property_keys,
};

const TARGET: usize = 0;
const SOURCE: usize = 1;
const KEYS: usize = 2;
const DEFINITIONS: usize = 3;
const WORK: usize = 4;

const ENUMERATE: u8 = 0;
const FIND: u8 = 1;
const COLLECT: u8 = 2;
const REVERSE: u8 = 3;
const APPLY: u8 = 4;
const WAIT_KEYS: u8 = 5;
const WAIT_DESCRIPTOR: u8 = 6;
const READ_GET: u8 = 7;
const WAIT_GET: u8 = 8;

pub(crate) enum Step {
	Pending,
	ReadDescriptor {
		getter: Record,
		receiver: Record,
	},
	ReadField {
		definition: Id,
		getter: Record,
		receiver: Record,
	},
	ReadProxyField {
		definition: Id,
		proxy: Id,
	},
	ConvertNumber {
		cursor: Id,
		value: Record,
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
	Done(Record),
	Invalid,
	Range,
	Uninitialized,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	mut source: Record,
) -> Result<Id, MemoryError> {
	heap.require(4)?;
	let mut state = Record::new(Kind::BulkDefinitions);
	state.edges[TARGET] = target;
	if source.data[0] == intrinsic::PROXY {
		state.data[0] = WAIT_KEYS;
	} else {
		state.edges[KEYS] =
			property_keys::start_any(heap, source, property_keys::Mode::All)?;
	}
	source.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut source);
	state.edges[SOURCE] = heap.allocate(source)?;
	heap.allocate(state)
}

fn collect_descriptor(
	heap: &mut Heap<'_>,
	state: &mut Record,
	key: Record,
	descriptor: Record,
) -> Result<bool, MemoryError> {
	if !object::stores_properties(descriptor) {
		return Ok(false);
	}
	state.edges[WORK] = property_definition::collect(
		heap,
		state.edges[TARGET],
		key.edges[1],
		descriptor.edges[1],
	)?;
	state.data[0] = COLLECT;
	Ok(true)
}

fn skip_key(state: &mut Record, next: Id) {
	state.edges[KEYS] = next;
	state.edges[WORK] = Id::NONE;
	state.data[0] = FIND;
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
) -> Result<bool, MemoryError> {
	let mut state = heap.read(id);
	let phase = state.data[0];
	if phase == WAIT_KEYS {
		let Some(keys) = heap
			.get(value.edges[1])
			.filter(|record| record.kind == Kind::Array)
		else {
			return Ok(false);
		};
		state.edges[KEYS] = array::first_item(keys);
		state.data[0] = FIND;
		heap.write(id, state);
		return Ok(true);
	}
	let Some(item) = heap.get(state.edges[KEYS]) else {
		return Ok(false);
	};
	let (next, _, key) = array::indexed_item(item);
	if phase == WAIT_DESCRIPTOR {
		let enumerable = !proxy_descriptor::undefined(value)
			&& proxy_descriptor::descriptor_flag(heap, value, b"enumerable");
		if enumerable {
			state.data[0] = READ_GET;
		} else {
			skip_key(&mut state, next);
		}
		heap.write(id, state);
		return Ok(true);
	}
	let valid = collect_descriptor(heap, &mut state, key, value)?;
	heap.write(id, state);
	Ok(valid)
}

fn find_descriptor(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<Step, MemoryError> {
	let Some(item) = heap.get(state.edges[KEYS]) else {
		state.data[0] = REVERSE;
		return Ok(Step::Pending);
	};
	let (next, _, key) = array::indexed_item(item);
	let receiver = heap.read(state.edges[SOURCE]);
	use evaluation::PropertyPresence;
	let presence = evaluation::has_property(
		heap,
		receiver,
		key,
		&mut state.edges[WORK],
		true,
		true,
	)?;
	match presence {
		PropertyPresence::Pending => {}
		PropertyPresence::Uninitialized => return Ok(Step::Uninitialized),
		PropertyPresence::Present(value, flags)
			if flags & object::ENUMERABLE != 0 =>
		{
			if let Some(pair) = object::accessor(value) {
				return Ok(object::accessor_method(heap, pair, false).map_or(
					Step::Invalid,
					|getter| Step::ReadDescriptor { getter, receiver },
				));
			}
			if !collect_descriptor(heap, state, key, value)? {
				return Ok(Step::Invalid);
			}
		}
		_ => {
			state.edges[KEYS] = next;
			state.edges[WORK] = Id::NONE;
		}
	}
	Ok(Step::Pending)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let mut result = Step::Pending;
	match state.data[0] {
		WAIT_KEYS => {
			result = Step::RequestKeys {
				proxy: heap.read(state.edges[SOURCE]),
			};
		}
		ENUMERATE => match property_keys::advance(heap, state.edges[KEYS])? {
			namespace_keys::Step::Pending => {}
			namespace_keys::Step::Uninitialized => result = Step::Uninitialized,
			namespace_keys::Step::Done(keys) => {
				state.edges[KEYS] = array::first_item(heap.read(keys.edges[1]));
				state.data[0] = FIND;
			}
		},
		FIND => {
			let source = heap.read(state.edges[SOURCE]);
			if source.data[0] == intrinsic::PROXY {
				if let Some(item) = heap.get(state.edges[KEYS]) {
					let (_, _, key) = array::indexed_item(item);
					state.data[0] = WAIT_DESCRIPTOR;
					result = Step::RequestDescriptor { proxy: source, key };
				} else {
					state.data[0] = REVERSE;
				}
			} else {
				result = find_descriptor(heap, &mut state)?;
			}
		}
		READ_GET => {
			let source = heap.read(state.edges[SOURCE]);
			let Some(item) = heap.get(state.edges[KEYS]) else {
				state.data[0] = FIND;
				heap.write(id, state);
				return Ok(Step::Pending);
			};
			let (_, _, key) = array::indexed_item(item);
			state.data[0] = WAIT_GET;
			result = Step::RequestGet { proxy: source, key };
		}
		COLLECT => {
			let definition = state.edges[WORK];
			match property_definition::step(heap, definition)? {
				property_definition::Step::Pending => {}
				property_definition::Step::ReadAccessor {
					getter,
					receiver,
				} => {
					result = Step::ReadField {
						definition,
						getter,
						receiver,
					};
				}
				property_definition::Step::ReadProxyField(proxy) => {
					result = Step::ReadProxyField { definition, proxy };
				}
				property_definition::Step::Prepared => {
					property_definition::link_prepared(
						heap,
						definition,
						state.edges[DEFINITIONS],
					);
					state.edges[DEFINITIONS] = definition;
					state.edges[KEYS] =
						array::indexed_item(heap.read(state.edges[KEYS])).0;
					state.edges[WORK] = Id::NONE;
					state.data[0] = FIND;
				}
				property_definition::Step::Invalid => result = Step::Invalid,
				_ => unreachable!(),
			}
		}
		REVERSE => {
			let definition = state.edges[DEFINITIONS];
			if definition == Id::NONE {
				state.edges[SOURCE] = Id::NONE;
				state.data[0] = APPLY;
			} else {
				state.edges[DEFINITIONS] = property_definition::link_prepared(
					heap,
					definition,
					state.edges[KEYS],
				);
				state.edges[KEYS] = definition;
			}
		}
		APPLY if state.edges[WORK] == Id::NONE => {
			let definition = state.edges[KEYS];
			if definition == Id::NONE {
				result = Step::Done(
					object::from_id(heap, state.edges[TARGET]).unwrap(),
				);
			} else {
				state.edges[KEYS] =
					property_definition::apply_prepared(heap, definition);
				state.edges[WORK] = definition;
			}
		}
		APPLY => match property_definition::step(heap, state.edges[WORK])? {
			property_definition::Step::Pending => {}
			property_definition::Step::ConvertNumber { cursor, value } => {
				result = Step::ConvertNumber { cursor, value };
			}
			property_definition::Step::Range => result = Step::Range,
			property_definition::Step::Done(true) => {
				state.edges[WORK] = Id::NONE
			}
			property_definition::Step::Done(false)
			| property_definition::Step::Invalid => result = Step::Invalid,
			property_definition::Step::Uninitialized => {
				result = Step::Uninitialized
			}
			_ => unreachable!(),
		},
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(result)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let keys = state.edges[KEYS];
	let work = state.edges[WORK];
	let phase = state.data[0];
	(object::property_owner(heap, state.edges[TARGET])
		|| is(state.edges[TARGET], Kind::Evaluation))
		&& if phase == APPLY {
			state.edges[SOURCE] == Id::NONE
		} else {
			is(state.edges[SOURCE], Kind::Operand)
		}
		&& property_definition::valid_prepared_list(
			heap,
			state.edges[DEFINITIONS],
		)
		&& match phase {
			WAIT_KEYS => {
				keys == Id::NONE
					&& work == Id::NONE
					&& state.edges[DEFINITIONS] == Id::NONE
					&& heap.read(state.edges[SOURCE]).data[0]
						== intrinsic::PROXY
			}
			WAIT_DESCRIPTOR | READ_GET | WAIT_GET => {
				is(keys, Kind::ArrayItem) && work == Id::NONE
			}
			ENUMERATE => {
				work == Id::NONE
					&& state.edges[DEFINITIONS] == Id::NONE
					&& (is(keys, Kind::PropertyKeys)
						|| is(keys, Kind::NamespaceKeys))
			}
			FIND => {
				optional(keys, Kind::ArrayItem)
					&& (work == Id::NONE
						|| keys != Id::NONE
							&& (evaluation::valid_property_cursor(heap, work)
								|| is(work, Kind::TextAccess)))
			}
			COLLECT => {
				is(keys, Kind::ArrayItem) && is(work, Kind::PropertyDefinition)
			}
			REVERSE => {
				work == Id::NONE
					&& property_definition::valid_prepared_list(heap, keys)
			}
			APPLY => {
				state.edges[DEFINITIONS] == Id::NONE
					&& optional(work, Kind::PropertyDefinition)
					&& property_definition::valid_prepared_list(heap, keys)
			}
			_ => false,
		}
}
