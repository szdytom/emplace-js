use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, evaluation, export_resolution, intrinsic, lexical,
	linking, object, syntax, text,
};

const TARGET: usize = 0;
const KEY: usize = 1;
const OWNER: usize = 2;
const NEW_VALUE: usize = 3;
const CURSOR: usize = 4;
const PRESENT: usize = 1;
const ATTRIBUTES: usize = 2;
const HAS_VALUE: u8 = 8;
const HAS_GET: u8 = 16;
const HAS_SET: u8 = 32;
const ACCESSOR_FIELDS: u8 = HAS_GET | HAS_SET;
const DATA_FIELDS: u8 = HAS_VALUE | object::WRITABLE;

const READ: u8 = 0;
const LOOKUP: u8 = 1;
const COMPARE: u8 = 2;
const STRING_INDEX: u8 = 3;

pub(crate) enum Step {
	Pending,
	Done(bool),
	Invalid,
	Uninitialized,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	key: Id,
	source: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::PropertyDefinition);
	state.edges[TARGET] = target;
	state.edges[KEY] = key;
	state.edges[OWNER] = source;
	state.edges[CURSOR] = object::first_property(heap.read(source));
	heap.allocate(state)
}

pub(crate) fn target(heap: &Heap<'_>, id: Id) -> Record {
	object::from_id(heap, heap.read(id).edges[TARGET]).unwrap()
}

fn field(heap: &Heap<'_>, property: Record) -> u8 {
	let name = object::property_name(property);
	for (key, field) in [
		(b"enumerable".as_slice(), object::ENUMERABLE),
		(b"configurable", object::CONFIGURABLE),
		(b"writable", object::WRITABLE),
		(b"value", HAS_VALUE),
		(b"get", HAS_GET),
		(b"set", HAS_SET),
	] {
		if syntax::span_matches(
			heap,
			name.cursor,
			name.offset,
			name.length,
			key,
		) {
			return field;
		}
	}
	0
}

fn read_options(
	heap: &mut Heap<'_>,
	state: &mut Record,
	name: linking::Name,
	namespace: bool,
) -> Result<Step, MemoryError> {
	if let Some(property) = heap.get(state.edges[CURSOR]) {
		let field = field(heap, property);
		if field != 0 && state.data[PRESENT] & field == 0 {
			let present = state.data[PRESENT] | field;
			if present & ACCESSOR_FIELDS != 0 && present & DATA_FIELDS != 0 {
				return Ok(Step::Invalid);
			}
			let value = object::operand(property);
			match field {
				HAS_VALUE => state.edges[NEW_VALUE] = heap.allocate(value)?,
				HAS_GET | HAS_SET => {
					let undefined = value.data[0] == intrinsic::PRIMITIVE
						&& Value::decode(&value) == Some(Value::Undefined);
					if !undefined && !intrinsic::callable(value) {
						return Ok(Step::Invalid);
					}
					let id = state.edges[NEW_VALUE];
					heap.require(
						u32::from(!undefined) + u32::from(id == Id::NONE),
					)?;
					let mut pair = heap
						.get(id)
						.unwrap_or_else(|| Record::new(Kind::Accessor));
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
				_ => {
					state.data[ATTRIBUTES] |=
						field * u8::from(evaluation::truthy(heap, &value))
				}
			}
			state.data[PRESENT] |= field;
		}
		state.edges[CURSOR] = object::next_property(property);
		return Ok(Step::Pending);
	}
	let prototype =
		object::known_prototype(heap, heap.read(state.edges[OWNER]));
	if prototype != Id::NONE {
		state.edges[OWNER] = prototype;
		state.edges[CURSOR] = object::first_property(heap.read(prototype));
		return Ok(Step::Pending);
	}
	let target = state.edges[TARGET];
	if let Some(string) = object::boxed_string(heap, heap.read(target))
		&& let Some(property) = text::own_property(heap, string, name)
	{
		return check_string_property(heap, state, string, property);
	}
	state.edges[CURSOR] = if namespace {
		export_resolution::start(heap, target, name, Id::NONE)?
	} else {
		if heap.read(target).kind == Kind::Function
			&& syntax::span_matches(
				heap,
				name.cursor,
				name.offset,
				name.length,
				b"prototype",
			) {
			return Ok(Step::Invalid);
		}
		object::prepare_search(heap, target, false)?
	};
	state.edges[OWNER] = Id::NONE;
	state.data[0] = LOOKUP;
	Ok(Step::Pending)
}

fn check_string_property(
	heap: &mut Heap<'_>,
	state: &mut Record,
	string: Record,
	property: text::StringProperty,
) -> Result<Step, MemoryError> {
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
			state.edges[CURSOR] = text::start_access(heap, string, index)?;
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
	name: linking::Name,
	current: Id,
) -> Result<Step, MemoryError> {
	let old = heap.get(current);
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
		object::set_accessor_property(
			heap,
			state.edges[TARGET],
			current,
			name,
			accessor,
			attributes,
		)?;
		return Ok(Step::Done(true));
	}
	let value = heap
		.get(state.edges[NEW_VALUE])
		.or_else(|| old.map(object::operand))
		.unwrap_or_else(|| Record::new(Kind::Operand));
	object::set_data_property(
		heap,
		state.edges[TARGET],
		current,
		name,
		value,
		attributes,
	)?;
	Ok(Step::Done(true))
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
	if evaluation::same_value(&old, &new) {
		return Ok(Some(true));
	}
	if old.data[0] == intrinsic::TEXT && new.data[0] == intrinsic::TEXT {
		let left = heap.read(old.edges[1]);
		let right = heap.read(new.edges[1]);
		if left.word(4) == right.word(4) {
			state.edges[CURSOR] = text::compare_start(heap, left, right)?;
			state.edges[OWNER] = property;
			state.data[0] = COMPARE;
			return Ok(None);
		}
	}
	Ok(Some(false))
}

fn check_ordinary(
	heap: &mut Heap<'_>,
	state: &mut Record,
	name: linking::Name,
) -> Result<Step, MemoryError> {
	let cursor = state.edges[CURSOR];
	let property = match object::search(heap, cursor, name)? {
		object::Search::Pending => return Ok(Step::Pending),
		object::Search::Missing
			if !object::is_extensible(heap.read(state.edges[TARGET])) =>
		{
			return Ok(Step::Done(false));
		}
		object::Search::Missing => return write(heap, *state, name, Id::NONE),
		object::Search::Found(property) => property,
	};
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
	write(heap, *state, name, property)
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
	let name = linking::Name::from_text(heap, text::operand(state.edges[KEY]))
		.unwrap();
	let outcome = match state.data[0] {
		READ => read_options(heap, &mut state, name, namespace)?,
		LOOKUP if namespace => check_namespace(heap, &mut state)?,
		LOOKUP => check_ordinary(heap, &mut state, name)?,
		STRING_INDEX => {
			if let Some(unit) = text::access(heap, state.edges[CURSOR]) {
				let value = heap.read(state.edges[NEW_VALUE]);
				let text = heap.read(value.edges[1]);
				Step::Done(unit == text::read_unit(heap, text.edges[0], 0).0)
			} else {
				Step::Pending
			}
		}
		COMPARE => match text::compare_step(heap, state.edges[CURSOR]) {
			Some(core::cmp::Ordering::Equal) if namespace => Step::Done(true),
			Some(core::cmp::Ordering::Equal) => {
				write(heap, state, name, state.edges[OWNER])?
			}
			Some(_) => Step::Done(false),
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
	(namespace
		|| is(target, Kind::Object)
		|| is(target, Kind::Function)
		|| is(target, Kind::BoundFunction))
		&& is(record.edges[KEY], Kind::Text)
		&& fields & !(object::DATA_ATTRIBUTES | HAS_VALUE | HAS_GET | HAS_SET)
			== 0
		&& record.data[ATTRIBUTES] & !(object::DATA_ATTRIBUTES & fields) == 0
		&& if fields & ACCESSOR_FIELDS != 0 {
			fields & DATA_FIELDS == 0
				&& is(record.edges[NEW_VALUE], Kind::Accessor)
		} else if fields & HAS_VALUE != 0 {
			is(record.edges[NEW_VALUE], Kind::Operand)
		} else {
			record.edges[NEW_VALUE] == Id::NONE
		}
		&& match record.data[0] {
			READ => {
				heap.get(record.edges[OWNER]).is_some_and(|owner| {
					matches!(
						owner.kind,
						Kind::Object
							| Kind::Array
							| Kind::Function
							| Kind::BoundFunction
					)
				}) && optional(record.edges[CURSOR], Kind::Property)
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
			COMPARE => {
				is(record.edges[CURSOR], Kind::TextCompare)
					&& if namespace {
						record.edges[OWNER] == Id::NONE
					} else {
						is(record.edges[OWNER], Kind::Property)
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
