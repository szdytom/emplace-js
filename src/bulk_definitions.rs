use crate::heap::{Heap, Id, Kind, Record};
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
	state.edges[KEYS] =
		property_keys::start_any(heap, source, property_keys::Mode::All)?;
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

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	descriptor: Record,
) -> Result<bool, MemoryError> {
	let mut state = heap.read(id);
	let (_, _, key) = array::indexed_item(heap.read(state.edges[KEYS]));
	let valid = collect_descriptor(heap, &mut state, key, descriptor)?;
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
		ENUMERATE => match property_keys::advance(heap, state.edges[KEYS])? {
			namespace_keys::Step::Pending => {}
			namespace_keys::Step::Uninitialized => result = Step::Uninitialized,
			namespace_keys::Step::Done(keys) => {
				state.edges[KEYS] = array::first_item(heap.read(keys.edges[1]));
				state.data[0] = FIND;
			}
		},
		FIND => result = find_descriptor(heap, &mut state)?,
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
