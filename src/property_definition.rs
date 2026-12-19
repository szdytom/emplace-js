use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, array_length, buffer, equality, evaluation,
	export_resolution, intrinsic, lexical,
	object::{self, PropertyKey},
	text,
};

const TARGET: usize = 0;
const KEY: usize = 1;
const OWNER: usize = 2;
const NEW_VALUE: usize = 3;
const CURSOR: usize = 4;
const PRESENT: usize = 1;
const ATTRIBUTES: usize = 2;
const FIELD: usize = 3;
const COLLECT_ONLY: usize = 4;
const NUMERIC_INDEX: usize = 8;
const NUMERIC_VALUE: usize = 16;
const HAS_VALUE: u8 = 8;
const HAS_GET: u8 = 16;
const HAS_SET: u8 = 32;
const ACCESSOR_FIELDS: u8 = HAS_GET | HAS_SET;
const DATA_FIELDS: u8 = HAS_VALUE | object::WRITABLE;
const DESCRIPTOR_FIELDS: [(&[u8], u8); 6] = [
	(b"enumerable", object::ENUMERABLE),
	(b"configurable", object::CONFIGURABLE),
	(b"value", HAS_VALUE),
	(b"writable", object::WRITABLE),
	(b"get", HAS_GET),
	(b"set", HAS_SET),
];

const READ: u8 = 0;
const LOOKUP: u8 = 1;
const COMPARE: u8 = 2;
const STRING_INDEX: u8 = 3;
const PREPARED: u8 = 4;
const ARRAY_LENGTH: u8 = 5;
const ARRAY_INDEX: u8 = 6;
const TYPED_CONVERSION: u8 = 7;
const TYPED_WRITE: u8 = 8;

pub(crate) enum Step {
	Pending,
	Prepared,
	ReadAccessor { getter: Record, receiver: Record },
	ReadProxyField(Id),
	ConvertNumber { cursor: Id, value: Record },
	Done(bool),
	Invalid,
	Range,
	Uninitialized,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	key: Id,
	source: Id,
) -> Result<Id, MemoryError> {
	start_definition(heap, target, key, source, false)
}

pub(crate) fn start_data(
	heap: &mut Heap<'_>,
	target: Id,
	key: Id,
	value: Record,
) -> Result<Id, MemoryError> {
	start_assignment(heap, target, key, value, true)
}

pub(crate) fn start_assignment(
	heap: &mut Heap<'_>,
	target: Id,
	key: Id,
	mut value: Record,
	create: bool,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	let mut state = Record::new(Kind::PropertyDefinition);
	state.edges[TARGET] = target;
	state.edges[KEY] = key;
	state.edges[NEW_VALUE] = heap.allocate(value)?;
	state.data[PRESENT] = HAS_VALUE;
	if create {
		state.data[PRESENT] |= object::DATA_ATTRIBUTES;
		state.data[ATTRIBUTES] =
			if definition_key(heap, key).unwrap().is_private(heap) {
				object::WRITABLE
			} else {
				object::DATA_ATTRIBUTES
			};
	}
	state.data[FIELD] = DESCRIPTOR_FIELDS.len() as u8;
	heap.allocate(state)
}

pub(crate) fn start_typed_assignment(
	heap: &mut Heap<'_>,
	target: Id,
	key: Id,
	value: Record,
) -> Result<Id, MemoryError> {
	let index = definition_key(heap, key)
		.unwrap()
		.name()
		.and_then(|name| text::index_name(heap, name));
	let id = start_assignment(heap, target, key, value, false)?;
	let mut state = heap.read(id);
	state.set_word(NUMERIC_INDEX, index.unwrap_or(u32::MAX));
	state.data[0] = TYPED_CONVERSION;
	heap.write(id, state);
	Ok(id)
}

fn definition_key(heap: &Heap<'_>, id: Id) -> Option<PropertyKey> {
	let key = heap.get(id)?;
	match key.kind {
		Kind::Symbol => Some(PropertyKey::Symbol(id)),
		Kind::Text => PropertyKey::from_operand(heap, text::operand(id)),
		_ => crate::class::field_key(heap, key),
	}
}

pub(crate) fn collect(
	heap: &mut Heap<'_>,
	target: Id,
	key: Id,
	source: Id,
) -> Result<Id, MemoryError> {
	start_definition(heap, target, key, source, true)
}

fn start_definition(
	heap: &mut Heap<'_>,
	target: Id,
	key: Id,
	source: Id,
	collect_only: bool,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::PropertyDefinition);
	state.edges[TARGET] = target;
	state.edges[KEY] = key;
	state.edges[OWNER] = source;
	state.data[COLLECT_ONLY] = u8::from(collect_only);
	heap.allocate(state)
}

pub(crate) fn link_prepared(heap: &mut Heap<'_>, id: Id, next: Id) -> Id {
	let mut state = heap.read(id);
	let old = state.edges[OWNER];
	state.edges[OWNER] = next;
	heap.write(id, state);
	old
}

pub(crate) fn apply_prepared(heap: &mut Heap<'_>, id: Id) -> Id {
	let mut state = heap.read(id);
	let next = state.edges[OWNER];
	state.edges[OWNER] = Id::NONE;
	state.data[0] = READ;
	state.data[COLLECT_ONLY] = 0;
	heap.write(id, state);
	next
}

pub(crate) fn valid_prepared_list(heap: &Heap<'_>, mut next: Id) -> bool {
	for _ in 0..heap.end() {
		let Some(entry) = heap.get(next) else {
			return next == Id::NONE;
		};
		if entry.kind != Kind::PropertyDefinition || entry.data[0] != PREPARED {
			return false;
		}
		next = entry.edges[OWNER];
	}
	false
}

pub(crate) fn target(heap: &Heap<'_>, id: Id) -> Record {
	object::from_id(heap, heap.read(id).edges[TARGET]).unwrap()
}

fn save_field(
	heap: &mut Heap<'_>,
	state: &mut Record,
	mut value: Record,
) -> Result<bool, MemoryError> {
	let Some(&(_, field)) =
		DESCRIPTOR_FIELDS.get(usize::from(state.data[FIELD]))
	else {
		return Ok(false);
	};
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	match field {
		HAS_VALUE => state.edges[NEW_VALUE] = heap.allocate(value)?,
		HAS_GET | HAS_SET => {
			let undefined = value.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&value) == Some(Value::Undefined);
			if !undefined && !intrinsic::callable(value) {
				return Ok(false);
			}
			if state.data[PRESENT] & DATA_FIELDS == 0 {
				let id = state.edges[NEW_VALUE];
				heap.require(
					u32::from(!undefined) + u32::from(id == Id::NONE),
				)?;
				let mut pair =
					heap.get(id).unwrap_or_else(|| Record::new(Kind::Accessor));
				if !undefined {
					pair.edges[usize::from(field == HAS_SET)] =
						heap.allocate(value)?;
				}
				if id == Id::NONE {
					state.edges[NEW_VALUE] = heap.allocate(pair)?;
				} else {
					heap.write(id, pair);
				}
			}
		}
		_ => {
			state.data[ATTRIBUTES] |=
				field * u8::from(evaluation::truthy(heap, &value))
		}
	}
	state.data[PRESENT] |= field;
	state.data[FIELD] += 1;
	state.edges[CURSOR] = Id::NONE;
	Ok(true)
}

pub(crate) fn receive_field(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
) -> Result<bool, MemoryError> {
	let mut state = heap.read(id);
	if state.data[0] != READ || state.edges[CURSOR] == Id::NONE {
		return Ok(false);
	}
	let accepted = save_field(heap, &mut state, value)?;
	heap.write(id, state);
	Ok(accepted)
}

pub(crate) fn pending_field(heap: &Heap<'_>, id: Id) -> (&'static str, Record) {
	let state = heap.read(id);
	let (name, _) = DESCRIPTOR_FIELDS[usize::from(state.data[FIELD])];
	(
		core::str::from_utf8(name).unwrap(),
		object::from_id(heap, state.edges[OWNER]).unwrap(),
	)
}

pub(crate) fn skip_field(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[FIELD] += 1;
	state.edges[CURSOR] = Id::NONE;
	heap.write(id, state);
}

fn read_options(
	heap: &mut Heap<'_>,
	state: &mut Record,
	key: PropertyKey,
	namespace: bool,
) -> Result<Step, MemoryError> {
	if let Some((field_name, _)) =
		DESCRIPTOR_FIELDS.get(usize::from(state.data[FIELD]))
	{
		let owner = state.edges[OWNER];
		let cursor = state.edges[CURSOR];
		if cursor == Id::NONE {
			state.edges[CURSOR] = object::prepare_search(heap, owner, true)?;
			return Ok(Step::Pending);
		}
		match object::search_known_name(heap, cursor, field_name)? {
			object::Search::Pending => {}
			object::Search::Proxy(proxy) => {
				return Ok(Step::ReadProxyField(proxy));
			}
			object::Search::Missing => {
				state.data[FIELD] += 1;
				state.edges[CURSOR] = Id::NONE;
			}
			object::Search::Found(property) => {
				let property = heap.read(property);
				if let Some(getter) = object::accessor(property)
					.and_then(|id| object::accessor_method(heap, id, false))
				{
					return Ok(Step::ReadAccessor {
						getter,
						receiver: object::from_id(heap, owner).unwrap(),
					});
				}
				if !save_field(heap, state, object::operand(property))? {
					return Ok(Step::Invalid);
				}
			}
			object::Search::ArrayLength(_)
			| object::Search::TypedElement(_, _)
			| object::Search::TypedInvalid(_) => unreachable!(),
		}
		return Ok(Step::Pending);
	}
	let fields = state.data[PRESENT];
	if fields & ACCESSOR_FIELDS != 0 && fields & DATA_FIELDS != 0 {
		return Ok(Step::Invalid);
	}
	if state.data[COLLECT_ONLY] != 0 {
		state.edges[OWNER] = Id::NONE;
		state.data[0] = PREPARED;
		return Ok(Step::Prepared);
	}
	let target = state.edges[TARGET];
	if let Some(string_id) = object::boxed_string_id(heap, heap.read(target))
		&& let Some(name) = key.name()
		&& let Some(property) =
			text::own_property(heap, heap.read(string_id), name)
	{
		return check_string_property(heap, state, string_id, property);
	}
	state.edges[CURSOR] = if namespace {
		let Some(name) = key.name() else {
			let matches_tag = key
				.is_well_known(heap, crate::symbol::TO_STRING_TAG)
				&& fields & ACCESSOR_FIELDS == 0
				&& state.data[ATTRIBUTES] == 0
				&& heap.get(state.edges[NEW_VALUE]).is_none_or(|value| {
					PropertyKey::from_operand(heap, value)
						.is_some_and(|key| key.matches(heap, b"Module"))
				});
			return Ok(Step::Done(matches_tag));
		};
		export_resolution::start(heap, target, name, Id::NONE)?
	} else {
		let kind = heap.read(target).kind;
		if kind == Kind::TypedArray
			&& key
				.name()
				.is_some_and(|name| text::canonical_numeric_name(heap, name))
		{
			return Ok(check_typed_index(heap, state, key));
		}
		if kind == Kind::Function
			&& lexical::has_own_prototype(heap.read(target))
			&& key.matches(heap, b"prototype")
		{
			return check_function_prototype(heap, state, target);
		}
		if kind == Kind::Array {
			if key.matches(heap, b"length") {
				let attributes = state.data[ATTRIBUTES];
				state.edges[CURSOR] = array_length::start(
					heap,
					target,
					if fields & HAS_VALUE != 0 {
						state.edges[NEW_VALUE]
					} else {
						Id::NONE
					},
					(fields & object::WRITABLE != 0)
						.then_some(attributes & object::WRITABLE != 0),
					fields & ACCESSOR_FIELDS != 0
						|| attributes
							& (object::ENUMERABLE | object::CONFIGURABLE)
							!= 0,
				)?;
				state.edges[OWNER] = Id::NONE;
				state.data[0] = ARRAY_LENGTH;
				return Ok(Step::Pending);
			}
			if let Some(index) =
				key.name().and_then(|name| text::index_name(heap, name))
			{
				state.edges[CURSOR] = array::start_search(heap, target, index)?;
				state.edges[OWNER] = Id::NONE;
				state.data[0] = ARRAY_INDEX;
				return Ok(Step::Pending);
			}
		}
		object::prepare_search(heap, target, false)?
	};
	state.edges[OWNER] = Id::NONE;
	state.data[0] = LOOKUP;
	Ok(Step::Pending)
}

fn check_typed_index(
	heap: &Heap<'_>,
	state: &mut Record,
	key: PropertyKey,
) -> Step {
	let target = heap.read(state.edges[TARGET]);
	let index = key.name().and_then(|name| text::index_name(heap, name));
	let Some(index) =
		index.filter(|&index| index < buffer::element_count(heap, target))
	else {
		return Step::Done(false);
	};
	let fields = state.data[PRESENT];
	if fields
		& (ACCESSOR_FIELDS
			| (!state.data[ATTRIBUTES] & object::DATA_ATTRIBUTES))
		!= 0
	{
		return Step::Done(false);
	}
	if fields & HAS_VALUE == 0 {
		return Step::Done(true);
	}
	state.edges[OWNER] = Id::NONE;
	state.set_word(NUMERIC_INDEX, index);
	state.data[0] = TYPED_CONVERSION;
	Step::Pending
}

pub(crate) fn element_type(heap: &Heap<'_>, id: Id) -> buffer::Element {
	buffer::element_type(heap.read(heap.read(id).edges[TARGET]))
}

pub(crate) fn receive_element(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut state = heap.read(id);
	state.set_number(NUMERIC_VALUE, buffer::converted_bits(heap, value));
	state.data[0] = TYPED_WRITE;
	heap.write(id, state);
}

fn write_typed_index(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<Step, MemoryError> {
	let cursor = state.edges[CURSOR];
	if cursor == Id::NONE {
		let index = state.word(NUMERIC_INDEX);
		if index == u32::MAX {
			return Ok(Step::Done(true));
		}
		let mut key = Record::new(Kind::Operand);
		Value::Number(f64::from(index)).encode(&mut key);
		let access = buffer::start_access(heap, state.edges[TARGET], key)?;
		state.edges[CURSOR] = access;
		return Ok(if access == Id::NONE {
			Step::Done(true)
		} else {
			Step::Pending
		});
	}
	let value = state.number(NUMERIC_VALUE);
	Ok(
		if buffer::access_element(heap, cursor, Some(value))?.is_some() {
			Step::Done(true)
		} else {
			Step::Pending
		},
	)
}

fn check_function_prototype(
	heap: &mut Heap<'_>,
	state: &mut Record,
	target: Id,
) -> Result<Step, MemoryError> {
	let writable = lexical::prototype_writable(heap.read(target));
	let fields = state.data[PRESENT];
	let attributes = state.data[ATTRIBUTES];
	if fields & ACCESSOR_FIELDS != 0
		|| fields & object::CONFIGURABLE != 0
			&& attributes & object::CONFIGURABLE != 0
		|| fields & object::ENUMERABLE != 0
			&& attributes & object::ENUMERABLE != 0
	{
		return Ok(Step::Done(false));
	}
	if fields & object::WRITABLE != 0
		&& (attributes & object::WRITABLE != 0) != writable
	{
		return Ok(Step::Done(false));
	}
	if fields & HAS_VALUE != 0 {
		let value = heap.read(state.edges[NEW_VALUE]);
		let current = object::function_prototype(heap, target)?;
		if writable {
			object::assign_function_prototype(heap, target, value)?;
		} else if !evaluation::same_value(&current, &value) {
			return Ok(Step::Done(false));
		}
	}
	Ok(Step::Done(true))
}

fn check_string_property(
	heap: &mut Heap<'_>,
	state: &mut Record,
	string_id: Id,
	property: text::StringProperty,
) -> Result<Step, MemoryError> {
	let string = heap.read(string_id);
	let attributes = match property {
		text::StringProperty::Length => 0,
		text::StringProperty::Index(_) => object::ENUMERABLE,
	};
	if state.data[PRESENT] & ACCESSOR_FIELDS != 0
		|| (attributes ^ state.data[ATTRIBUTES])
			& object::DATA_ATTRIBUTES
			& state.data[PRESENT]
			!= 0
	{
		return Ok(Step::Done(false));
	}
	let Some(value) = heap.get(state.edges[NEW_VALUE]) else {
		return Ok(Step::Done(true));
	};
	match property {
		text::StringProperty::Length => Ok(Step::Done(evaluation::same_value(
			&text::length_operand(string),
			&value,
		))),
		text::StringProperty::Index(index)
			if value.data[0] == intrinsic::TEXT
				&& heap.read(value.edges[1]).word(0) == 1 =>
		{
			state.edges[CURSOR] = text::start_access(heap, string_id, index)?;
			state.edges[OWNER] = Id::NONE;
			state.data[0] = STRING_INDEX;
			Ok(Step::Pending)
		}
		text::StringProperty::Index(_) => Ok(Step::Done(false)),
	}
}

fn write(
	heap: &mut Heap<'_>,
	state: Record,
	key: PropertyKey,
	current: Id,
) -> Result<Step, MemoryError> {
	let old = heap.get(current);
	let array_index = state.data[0] == ARRAY_INDEX
		|| old.is_some_and(|property| property.kind == Kind::ArrayItem);
	let fields = state.data[PRESENT];
	let attributes =
		(old.map_or(0, object::attributes) & !fields) | state.data[ATTRIBUTES];
	let existing = old.and_then(object::accessor);
	if fields & ACCESSOR_FIELDS != 0
		|| (fields & DATA_FIELDS == 0 && existing.is_some())
	{
		let accessor = if fields & ACCESSOR_FIELDS == 0 {
			existing.unwrap()
		} else {
			let mut pair = existing
				.map_or(Record::new(Kind::Accessor), |id| heap.read(id));
			let update = heap.read(state.edges[NEW_VALUE]);
			for (index, field) in [HAS_GET, HAS_SET].into_iter().enumerate() {
				if fields & field != 0 {
					pair.edges[index] = update.edges[index];
				}
			}
			heap.require(1 + u32::from(current == Id::NONE))?;
			heap.allocate(pair)?
		};
		if array_index {
			let item = write_array_item(
				heap,
				state,
				current,
				Record::new(Kind::Operand),
			)?;
			object::set_accessor_slot(heap, item, accessor, attributes);
		} else {
			object::set_accessor_property(
				heap,
				state.edges[TARGET],
				current,
				key,
				accessor,
				attributes,
			)?;
		}
		return Ok(Step::Done(true));
	}
	let value = heap
		.get(state.edges[NEW_VALUE])
		.or_else(|| old.map(object::operand))
		.unwrap_or_else(|| Record::new(Kind::Operand));
	if array_index {
		let item = write_array_item(heap, state, current, value)?;
		object::set_attributes(heap, item, attributes);
		return Ok(Step::Done(true));
	}
	object::set_data_property(
		heap,
		state.edges[TARGET],
		current,
		key,
		value,
		attributes,
	)?;
	Ok(Step::Done(true))
}

fn write_array_item(
	heap: &mut Heap<'_>,
	state: Record,
	current: Id,
	value: Record,
) -> Result<Id, MemoryError> {
	let cursor = state.edges[CURSOR];
	let result = if current == Id::NONE {
		array::search(heap, cursor)
	} else {
		array::Search::Found(current)
	};
	array::put(heap, state.edges[TARGET], cursor, result, value)
}

fn compare(
	heap: &mut Heap<'_>,
	state: &mut Record,
	old: Record,
	property: Id,
) -> Result<Option<bool>, MemoryError> {
	let Some(new) = heap.get(state.edges[NEW_VALUE]) else {
		return Ok(Some(true));
	};
	let mut cursor = Id::NONE;
	let result = equality::compare(
		heap,
		&mut cursor,
		old,
		new,
		equality::Mode::SameValue,
	)?;
	if result.is_none() {
		state.edges[CURSOR] = cursor;
		state.edges[OWNER] = property;
		state.data[0] = COMPARE;
	}
	Ok(result)
}

fn check_ordinary(
	heap: &mut Heap<'_>,
	state: &mut Record,
	key: PropertyKey,
) -> Result<Step, MemoryError> {
	let cursor = state.edges[CURSOR];
	let private = key.is_private(heap);
	let property = match object::search(heap, cursor, key)? {
		object::Search::Proxy(_)
		| object::Search::ArrayLength(_)
		| object::Search::TypedElement(_, _)
		| object::Search::TypedInvalid(_) => unreachable!(),
		object::Search::Pending => return Ok(Step::Pending),
		object::Search::Missing
			if !private
				&& !object::is_extensible(heap.read(state.edges[TARGET])) =>
		{
			return Ok(Step::Done(false));
		}
		object::Search::Missing => return write(heap, *state, key, Id::NONE),
		object::Search::Found(_) if private => return Ok(Step::Done(false)),
		object::Search::Found(property) => property,
	};
	check_current(heap, state, key, property)
}

fn check_array_index(
	heap: &mut Heap<'_>,
	state: &mut Record,
	key: PropertyKey,
) -> Result<Step, MemoryError> {
	let cursor = state.edges[CURSOR];
	let target = state.edges[TARGET];
	let found = array::search(heap, cursor);
	match found {
		array::Search::Pending => Ok(Step::Pending),
		array::Search::Found(property) => {
			check_current(heap, state, key, property)
		}
		array::Search::Missing { .. } => {
			let receiver = heap.read(target);
			if !object::is_extensible(receiver)
				|| !array::length_writable(receiver)
					&& heap.read(cursor).word(0) >= receiver.word(0)
			{
				return Ok(Step::Done(false));
			}
			write(heap, *state, key, Id::NONE)
		}
	}
}

fn check_current(
	heap: &mut Heap<'_>,
	state: &mut Record,
	key: PropertyKey,
	property: Id,
) -> Result<Step, MemoryError> {
	let old = heap.read(property);
	let attributes = object::attributes(old);
	if attributes & object::CONFIGURABLE == 0 {
		let immutable = object::CONFIGURABLE | object::ENUMERABLE;
		if (attributes ^ state.data[ATTRIBUTES])
			& immutable
			& state.data[PRESENT]
			!= 0
		{
			return Ok(Step::Done(false));
		}
		let fields = state.data[PRESENT];
		if let Some(accessor) = object::accessor(old) {
			if fields & DATA_FIELDS != 0 {
				return Ok(Step::Done(false));
			}
			let empty = Record::new(Kind::Operand);
			for (setter, field) in [(false, HAS_GET), (true, HAS_SET)] {
				if fields & field == 0 {
					continue;
				}
				let current = object::accessor_method(heap, accessor, setter)
					.unwrap_or(empty);
				let revision = object::accessor_method(
					heap,
					state.edges[NEW_VALUE],
					setter,
				)
				.unwrap_or(empty);
				if !evaluation::same_value(&current, &revision) {
					return Ok(Step::Done(false));
				}
			}
			return Ok(Step::Done(true));
		}
		if fields & ACCESSOR_FIELDS != 0 {
			return Ok(Step::Done(false));
		}
		if attributes & object::WRITABLE == 0 {
			if state.data[ATTRIBUTES] & object::WRITABLE != 0 {
				return Ok(Step::Done(false));
			}
			match compare(heap, state, object::operand(old), property)? {
				None => return Ok(Step::Pending),
				Some(false) => return Ok(Step::Done(false)),
				Some(true) => {}
			}
		}
	}
	write(heap, *state, key, property)
}

fn check_namespace(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<Step, MemoryError> {
	let cursor = state.edges[CURSOR];
	let binding = match export_resolution::step(heap, cursor)? {
		export_resolution::Step::Waiting | export_resolution::Step::Pending => {
			return Ok(Step::Pending);
		}
		export_resolution::Step::Missing
		| export_resolution::Step::Ambiguous => return Ok(Step::Done(false)),
		export_resolution::Step::Found(binding) => binding,
	};
	let value = match lexical::read_binding(heap, binding) {
		lexical::BindingRead::Uninitialized => return Ok(Step::Uninitialized),
		lexical::BindingRead::Indirect(binding) => {
			export_resolution::follow_binding(heap, cursor, binding);
			return Ok(Step::Pending);
		}
		lexical::BindingRead::Value(value) => value,
	};
	let attributes = object::WRITABLE | object::ENUMERABLE;
	if state.data[PRESENT] & ACCESSOR_FIELDS != 0
		|| (attributes ^ state.data[ATTRIBUTES])
			& object::DATA_ATTRIBUTES
			& state.data[PRESENT]
			!= 0
	{
		return Ok(Step::Done(false));
	}
	Ok(
		compare(heap, state, value, Id::NONE)?
			.map_or(Step::Pending, Step::Done),
	)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let namespace = heap.read(state.edges[TARGET]).kind == Kind::Evaluation;
	let key = definition_key(heap, state.edges[KEY]).unwrap();
	let outcome = match state.data[0] {
		READ => read_options(heap, &mut state, key, namespace)?,
		LOOKUP if namespace => check_namespace(heap, &mut state)?,
		LOOKUP => check_ordinary(heap, &mut state, key)?,
		ARRAY_INDEX => check_array_index(heap, &mut state, key)?,
		TYPED_CONVERSION => Step::ConvertNumber {
			cursor: id,
			value: heap.read(state.edges[NEW_VALUE]),
		},
		TYPED_WRITE => write_typed_index(heap, &mut state)?,
		ARRAY_LENGTH => {
			let cursor = state.edges[CURSOR];
			match array_length::step(heap, cursor) {
				array_length::Step::Pending => Step::Pending,
				array_length::Step::Number(value) => {
					Step::ConvertNumber { cursor, value }
				}
				array_length::Step::Done(ok) => Step::Done(ok),
				array_length::Step::Range => Step::Range,
			}
		}
		STRING_INDEX => {
			if let Some(unit) = text::access(heap, state.edges[CURSOR]) {
				let value = heap.read(state.edges[NEW_VALUE]);
				let text = heap.read(value.edges[1]);
				Step::Done(unit == text::read_unit(heap, text.edges[0], 0).0)
			} else {
				Step::Pending
			}
		}
		COMPARE => match equality::step(heap, state.edges[CURSOR]) {
			Some(true) if namespace => Step::Done(true),
			Some(true) => write(heap, state, key, state.edges[OWNER])?,
			Some(false) => Step::Done(false),
			None => Step::Pending,
		},
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(outcome)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let target = record.edges[TARGET];
	let namespace = is(target, Kind::Evaluation);
	let fields = record.data[PRESENT];
	let index = usize::from(record.data[FIELD]);
	(namespace || object::property_owner(heap, target))
		&& definition_key(heap, record.edges[KEY]).is_some()
		&& index <= DESCRIPTOR_FIELDS.len()
		&& record.data[COLLECT_ONLY] <= 1
		&& (record.data[COLLECT_ONLY] == 0
			|| matches!(record.data[0], READ | PREPARED))
		&& fields & !(object::DATA_ATTRIBUTES | HAS_VALUE | HAS_GET | HAS_SET)
			== 0
		&& record.data[ATTRIBUTES] & !(object::DATA_ATTRIBUTES & fields) == 0
		&& if fields & HAS_VALUE != 0 {
			is(record.edges[NEW_VALUE], Kind::Operand)
		} else if fields & ACCESSOR_FIELDS != 0 && fields & DATA_FIELDS == 0 {
			is(record.edges[NEW_VALUE], Kind::Accessor)
		} else {
			record.edges[NEW_VALUE] == Id::NONE
		}
		&& match record.data[0] {
			READ => {
				let complete = index == DESCRIPTOR_FIELDS.len();
				((complete && record.edges[OWNER] == Id::NONE)
					|| object::property_owner(heap, record.edges[OWNER]))
					&& if complete {
						record.edges[CURSOR] == Id::NONE
					} else {
						optional(record.edges[CURSOR], Kind::PropertySearch)
					}
			}
			PREPARED => {
				index == DESCRIPTOR_FIELDS.len()
					&& record.data[COLLECT_ONLY] == 1
					&& record.edges[CURSOR] == Id::NONE
					&& optional(record.edges[OWNER], Kind::PropertyDefinition)
			}
			LOOKUP => {
				record.edges[OWNER] == Id::NONE
					&& is(
						record.edges[CURSOR],
						if namespace {
							Kind::ExportResolution
						} else {
							Kind::PropertySearch
						},
					)
			}
			ARRAY_LENGTH => {
				is(target, Kind::Array)
					&& record.edges[OWNER] == Id::NONE
					&& is(record.edges[CURSOR], Kind::ArrayLengthChange)
			}
			ARRAY_INDEX => {
				is(target, Kind::Array)
					&& record.edges[OWNER] == Id::NONE
					&& is(record.edges[CURSOR], Kind::ArraySearch)
			}
			TYPED_CONVERSION | TYPED_WRITE => {
				is(target, Kind::TypedArray)
					&& fields & HAS_VALUE != 0
					&& record.edges[OWNER] == Id::NONE
					&& definition_key(heap, record.edges[KEY])
						.and_then(PropertyKey::name)
						.is_some_and(|name| {
							text::canonical_numeric_name(heap, name)
								&& text::index_name(heap, name)
									.unwrap_or(u32::MAX)
									== record.word(NUMERIC_INDEX)
						})
					&& (record.edges[CURSOR] == Id::NONE
						|| record.data[0] == TYPED_WRITE
							&& is(record.edges[CURSOR], Kind::ByteAccess))
			}
			COMPARE => {
				equality::valid_cursor(heap, record.edges[CURSOR])
					&& if namespace {
						record.edges[OWNER] == Id::NONE
					} else {
						is(record.edges[OWNER], Kind::Property)
							|| is(target, Kind::Array)
								&& is(record.edges[OWNER], Kind::ArrayItem)
					}
			}
			STRING_INDEX => {
				record.edges[OWNER] == Id::NONE
					&& is(record.edges[CURSOR], Kind::TextAccess)
					&& object::boxed_string(heap, heap.read(target)).is_some()
					&& heap.get(record.edges[NEW_VALUE]).is_some_and(|value| {
						value.data[0] == intrinsic::TEXT
							&& heap.get(value.edges[1]).is_some_and(|text| {
								text.kind == Kind::Text && text.word(0) == 1
							})
					})
			}
			_ => false,
		}
}
