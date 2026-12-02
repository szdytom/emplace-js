use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, evaluation, intrinsic, object};

const TARGET: usize = 0;
const KEY: usize = 1;
const REPORTED: usize = 2;
const CURRENT: usize = 3;
const BUILDER: usize = 4;
const QUERY: usize = 0;
const EXTENSIBLE: usize = 1;

const FIELD_VALUE: usize = 1;
const FIELD_GET: usize = 2;
const FIELD_SET: usize = 3;
const POSITION: usize = 0;
const FLAGS: usize = 1;
const PRESENT: usize = 2;
const HAS_VALUE: u8 = 8;
const HAS_GET: u8 = 16;
const HAS_SET: u8 = 32;
const ACCESSOR: u8 = HAS_GET | HAS_SET;
const DATA: u8 = HAS_VALUE | object::WRITABLE;
const FIELDS: [(&str, u8); 6] = [
	("enumerable", object::ENUMERABLE),
	("configurable", object::CONFIGURABLE),
	("value", HAS_VALUE),
	("writable", object::WRITABLE),
	("get", HAS_GET),
	("set", HAS_SET),
];

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Query {
	Descriptor,
	Own,
	Enumerable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Phase {
	Trap,
	Reported,
	Current,
	Extensible,
	NextField,
	FieldPresence,
	FieldValue,
	Compare,
	Forwarded,
}

impl Query {
	fn decode(value: u8) -> Option<Self> {
		[Self::Descriptor, Self::Own, Self::Enumerable]
			.get(usize::from(value))
			.copied()
	}
}

impl Phase {
	pub(crate) fn decode(value: u8) -> Option<Self> {
		[
			Self::Trap,
			Self::Reported,
			Self::Current,
			Self::Extensible,
			Self::NextField,
			Self::FieldPresence,
			Self::FieldValue,
			Self::Compare,
			Self::Forwarded,
		]
		.get(usize::from(value))
		.copied()
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	mut key: Record,
	query: Query,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	key.edges[0] = Id::NONE;
	let mut state = Record::new(Kind::ProxyDescriptor);
	state.data[QUERY] = query as u8;
	state.edges[TARGET] = target;
	state.edges[KEY] = heap.allocate(key)?;
	heap.allocate(state)
}

pub(crate) fn target_key(heap: &Heap<'_>, id: Id) -> [Record; 2] {
	let state = heap.read(id);
	[TARGET, KEY].map(|edge| heap.read(state.edges[edge]))
}

pub(crate) fn save(heap: &mut Heap<'_>, id: Id, slot: Id, reported: bool) {
	let mut value = heap.read(slot);
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	let mut state = heap.read(id);
	state.edges[if reported { REPORTED } else { CURRENT }] = slot;
	heap.write(id, state);
}

pub(crate) fn reported(heap: &Heap<'_>, id: Id) -> Record {
	heap.read(heap.read(id).edges[REPORTED])
}

pub(crate) fn build(
	heap: &mut Heap<'_>,
	id: Id,
	extensible: bool,
) -> Result<(), MemoryError> {
	let mut state = heap.read(id);
	state.data[EXTENSIBLE] = u8::from(extensible);
	state.edges[BUILDER] = start_fields(heap, state.edges[REPORTED])?;
	heap.write(id, state);
	Ok(())
}

pub(crate) fn start_fields(
	heap: &mut Heap<'_>,
	source: Id,
) -> Result<Id, MemoryError> {
	let mut fields = Record::new(Kind::ProxyDescriptorFields);
	fields.edges[0] = source;
	heap.allocate(fields)
}

pub(crate) fn fields(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[BUILDER]
}

pub(crate) fn field(heap: &Heap<'_>, id: Id) -> Option<(&'static str, Record)> {
	let fields = heap.read(id);
	FIELDS
		.get(usize::from(fields.data[POSITION]))
		.map(|&(name, _)| (name, heap.read(fields.edges[0])))
}

pub(crate) fn advance_field(
	heap: &mut Heap<'_>,
	id: Id,
	slot: Option<Id>,
) -> bool {
	let fields = id;
	let mut state = heap.read(fields);
	if let Some(slot) = slot {
		let mut value = heap.read(slot);
		let (_, flag) = FIELDS[usize::from(state.data[POSITION])];
		if flag & ACCESSOR != 0
			&& !undefined(value)
			&& !intrinsic::callable(value)
		{
			return false;
		}
		state.data[PRESENT] |= flag;
		let edge = match flag {
			HAS_VALUE => FIELD_VALUE,
			HAS_GET => FIELD_GET,
			HAS_SET => FIELD_SET,
			_ => {
				state.data[FLAGS] |=
					flag * u8::from(evaluation::truthy(heap, &value));
				state.data[POSITION] += 1;
				heap.write(fields, state);
				return true;
			}
		};
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut value);
		heap.write(slot, value);
		state.edges[edge] = slot;
	}
	state.data[POSITION] += 1;
	heap.write(fields, state);
	true
}

pub(crate) fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

pub(crate) fn present_value(
	heap: &Heap<'_>,
	descriptor: Record,
	name: &[u8],
) -> Option<Record> {
	let id = object::operand_id(descriptor)?;
	let mut property = object::first_property(heap.read(id));
	for _ in 0..4 {
		let field = heap.get(property)?;
		if object::property_key(field).matches(heap, name) {
			return Some(object::operand(field));
		}
		property = object::next_property(field);
	}
	None
}

pub(crate) fn descriptor_flag(
	heap: &Heap<'_>,
	descriptor: Record,
	name: &[u8],
) -> bool {
	present_value(heap, descriptor, name).is_some_and(|value| {
		Value::decode(&value) == Some(Value::Boolean(true))
	})
}

pub(crate) enum Compatibility {
	Valid,
	Invalid,
	Compare(Record, Record),
}

pub(crate) fn compatibility(heap: &Heap<'_>, id: Id) -> Compatibility {
	let state = heap.read(id);
	check_compatibility(
		heap,
		heap.read(state.edges[BUILDER]),
		heap.read(state.edges[CURRENT]),
		state.data[EXTENSIBLE] != 0,
		true,
	)
}

pub(crate) fn partial_slots(heap: &Heap<'_>, id: Id) -> u32 {
	1 + 2 * heap.read(id).data[PRESENT].count_ones()
}

pub(crate) fn partial(
	heap: &mut Heap<'_>,
	id: Id,
	null_prototype: bool,
) -> Result<Record, MemoryError> {
	let fields = heap.read(id);
	let present = fields.data[PRESENT];
	heap.require(partial_slots(heap, id))?;
	let target = if null_prototype {
		object::with_prototype(heap, Id::NONE)?
	} else {
		heap.allocate(Record::new(Kind::Object))?
	};
	for (name, flag, edge) in [
		("value", HAS_VALUE, FIELD_VALUE),
		("writable", object::WRITABLE, 0),
		("get", HAS_GET, FIELD_GET),
		("set", HAS_SET, FIELD_SET),
		("enumerable", object::ENUMERABLE, 0),
		("configurable", object::CONFIGURABLE, 0),
	] {
		if present & flag != 0 {
			let value = if edge == 0 {
				boolean(fields.data[FLAGS] & flag != 0)
			} else {
				read_value(heap, fields, edge)
			};
			object::add_intrinsic_property(
				heap,
				target,
				name,
				value,
				object::DATA_ATTRIBUTES,
			)?;
		}
	}
	Ok(object::ordinary(target))
}

pub(crate) fn well_formed(heap: &Heap<'_>, id: Id) -> bool {
	let present = heap.read(id).data[PRESENT];
	present & DATA == 0 || present & ACCESSOR == 0
}

pub(crate) fn assignment_slots(create: bool) -> u32 {
	3 + 6 * u32::from(create)
}

pub(crate) fn assignment(
	heap: &mut Heap<'_>,
	value: Record,
	create: bool,
) -> Result<Record, MemoryError> {
	heap.require(assignment_slots(create))?;
	let descriptor = object::with_prototype(heap, Id::NONE)?;
	object::add_intrinsic_property(
		heap,
		descriptor,
		"value",
		value,
		object::DATA_ATTRIBUTES,
	)?;
	if create {
		for name in ["writable", "enumerable", "configurable"] {
			object::add_intrinsic_property(
				heap,
				descriptor,
				name,
				boolean(true),
				object::DATA_ATTRIBUTES,
			)?;
		}
	}
	Ok(object::ordinary(descriptor))
}

pub(crate) fn partial_compatibility(
	heap: &Heap<'_>,
	id: Id,
	current: Record,
	extensible: bool,
) -> Compatibility {
	check_compatibility(heap, heap.read(id), current, extensible, false)
}

fn check_compatibility(
	heap: &Heap<'_>,
	fields: Record,
	current: Record,
	extensible: bool,
	complete: bool,
) -> Compatibility {
	use Compatibility::{Compare, Invalid, Valid};
	let attributes = fields.data[FLAGS];
	let mut present = fields.data[PRESENT];
	let accessor = present & ACCESSOR != 0;
	if accessor && present & DATA != 0 {
		return Invalid;
	}
	if complete {
		present |= object::CONFIGURABLE
			| object::ENUMERABLE
			| if accessor { ACCESSOR } else { DATA };
	}
	let configurable = attributes & object::CONFIGURABLE != 0;
	let setting_config_false =
		present & object::CONFIGURABLE != 0 && !configurable;
	if undefined(current) {
		return if extensible && !setting_config_false {
			Valid
		} else {
			Invalid
		};
	}
	if descriptor_flag(heap, current, b"configurable") {
		return if !setting_config_false {
			Valid
		} else {
			Invalid
		};
	}
	if configurable
		|| present & object::ENUMERABLE != 0
			&& (attributes & object::ENUMERABLE != 0)
				!= descriptor_flag(heap, current, b"enumerable")
	{
		return Invalid;
	}
	if present & (DATA | ACCESSOR) == 0 {
		return Valid;
	}
	let old_value = present_value(heap, current, b"value");
	if accessor == old_value.is_some() {
		return Invalid;
	}
	if let Some(old) = old_value {
		let writable = attributes & object::WRITABLE != 0;
		let old_writable = descriptor_flag(heap, current, b"writable");
		if present & object::WRITABLE != 0 && writable != old_writable {
			return Invalid;
		}
		if old_writable || present & HAS_VALUE == 0 {
			return Valid;
		}
		return Compare(old, read_value(heap, fields, FIELD_VALUE));
	}
	for (edge, name, flag) in
		[(FIELD_GET, b"get", HAS_GET), (FIELD_SET, b"set", HAS_SET)]
	{
		if present & flag != 0 {
			let current = present_value(heap, current, name).unwrap();
			if !evaluation::same_value(
				&current,
				&read_value(heap, fields, edge),
			) {
				return Invalid;
			}
		}
	}
	Valid
}

fn read_value(heap: &Heap<'_>, fields: Record, edge: usize) -> Record {
	heap.get(fields.edges[edge])
		.unwrap_or(Record::new(Kind::Operand))
}

pub(crate) fn complete(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Record, MemoryError> {
	let state = heap.read(id);
	let fields = heap.read(state.edges[BUILDER]);
	let flags = fields.data[FLAGS];
	match Query::decode(state.data[QUERY]).unwrap() {
		Query::Descriptor => {
			let values = if fields.data[PRESENT] & ACCESSOR != 0 {
				[
					("get", read_value(heap, fields, FIELD_GET)),
					("set", read_value(heap, fields, FIELD_SET)),
				]
			} else {
				let mut writable = Record::new(Kind::Operand);
				Value::Boolean(flags & object::WRITABLE != 0)
					.encode(&mut writable);
				[
					("value", read_value(heap, fields, FIELD_VALUE)),
					("writable", writable),
				]
			};
			object::descriptor(heap, values, flags)
		}
		Query::Own => Ok(boolean(true)),
		Query::Enumerable => Ok(boolean(flags & object::ENUMERABLE != 0)),
	}
}

pub(crate) fn result(heap: &Heap<'_>, id: Id, descriptor: Record) -> Record {
	match Query::decode(heap.read(id).data[QUERY]).unwrap() {
		Query::Descriptor => descriptor,
		Query::Own => boolean(!undefined(descriptor)),
		Query::Enumerable => {
			boolean(descriptor_flag(heap, descriptor, b"enumerable"))
		}
	}
}

fn boolean(value: bool) -> Record {
	let mut result = Record::new(Kind::Operand);
	Value::Boolean(value).encode(&mut result);
	result
}

pub(crate) fn valid_resume(heap: &Heap<'_>, instruction: Record) -> bool {
	let Some(state) = heap
		.get(instruction.edges[2])
		.filter(|state| state.kind == Kind::ProxyDescriptor)
	else {
		return false;
	};
	match Phase::decode(instruction.data[1]) {
		Some(Phase::Trap | Phase::Forwarded | Phase::Reported) => true,
		Some(Phase::Current) => state.edges[REPORTED] != Id::NONE,
		Some(Phase::Extensible) => {
			state.edges[REPORTED] != Id::NONE
				&& state.edges[CURRENT] != Id::NONE
		}
		Some(
			Phase::NextField
			| Phase::FieldPresence
			| Phase::FieldValue
			| Phase::Compare,
		) => {
			state.edges[BUILDER] != Id::NONE && state.edges[CURRENT] != Id::NONE
		}
		None => false,
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let operand =
		|id: Id| heap.get(id).filter(|value| value.kind == Kind::Operand);
	let optional_operand = |id: Id| id == Id::NONE || operand(id).is_some();
	match record.kind {
		Kind::ProxyDescriptor => {
			Query::decode(record.data[QUERY]).is_some()
				&& record.data[EXTENSIBLE] <= 1
				&& operand(record.edges[TARGET])
					.is_some_and(|value| !coercion::is_primitive(value))
				&& operand(record.edges[KEY]).is_some_and(|value| {
					matches!(value.data[0], intrinsic::TEXT | intrinsic::SYMBOL)
				})
				&& optional_operand(record.edges[REPORTED])
				&& optional_operand(record.edges[CURRENT])
				&& (record.edges[BUILDER] == Id::NONE
					|| heap.get(record.edges[BUILDER]).is_some_and(|value| {
						value.kind == Kind::ProxyDescriptorFields
					}))
		}
		Kind::ProxyDescriptorFields => {
			usize::from(record.data[POSITION]) <= FIELDS.len()
				&& record.data[PRESENT]
					& !(object::DATA_ATTRIBUTES | ACCESSOR | HAS_VALUE)
					== 0
				&& record.data[FLAGS]
					& !(object::DATA_ATTRIBUTES & record.data[PRESENT])
					== 0
				&& operand(record.edges[0])
					.is_some_and(|value| !coercion::is_primitive(value))
				&& optional_operand(record.edges[FIELD_VALUE])
				&& [FIELD_GET, FIELD_SET].into_iter().all(|slot| {
					record.edges[slot] == Id::NONE
						|| operand(record.edges[slot]).is_some_and(|value| {
							undefined(value) || intrinsic::callable(value)
						})
				})
				&& record.edges[4] == Id::NONE
		}
		_ => unreachable!(),
	}
}
