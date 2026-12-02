use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, array, iteration, object, symbol, text};

const ITERATOR_MODE: usize = 3;
const RUNNING: usize = 4;
const CURSOR: usize = 3;
const ITERATOR_PROTOTYPE: usize = 0;
const ARRAY_PROTOTYPE: usize = 1;
const STRING_PROTOTYPE: usize = 2;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Mode {
	String = 1,
	Values,
	Keys,
	Entries,
}

impl Mode {
	fn decode(tag: u8) -> Option<Self> {
		Some(match tag {
			1 => Self::String,
			2 => Self::Values,
			3 => Self::Keys,
			4 => Self::Entries,
			_ => return None,
		})
	}

	fn string(self) -> bool {
		matches!(self, Self::String)
	}
}

pub(crate) enum Step {
	Pending,
	Done(Record),
	ReadGetter {
		getter: Record,
		receiver: Record,
		iterator: Id,
		index: u32,
	},
	ReadProxyValue {
		target: Record,
		key: Record,
		receiver: Record,
		iterator: Id,
		index: u32,
	},
	ReadLength {
		iterator: Id,
		receiver: Record,
	},
	Invalid,
}

pub(crate) enum LengthStep {
	Result(Record),
	Read { receiver: Record, index: u64 },
}

pub(crate) fn base_prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	Ok(prototypes(heap)?.edges[ITERATOR_PROTOTYPE])
}

pub(crate) fn prototypes(heap: &mut Heap<'_>) -> Result<Record, MemoryError> {
	if let Some(prototypes) = heap.get(symbol::iterator_prototypes(heap)) {
		return Ok(prototypes);
	}
	let parent = object::object_prototype(heap)?;
	let iterator = symbol::well_known(heap, symbol::ITERATOR)?;
	let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	heap.require(15 + crate::iterator_constructor::base_property_slots())?;
	let base = object::with_prototype(heap, parent)?;
	object::set_data_property(
		heap,
		base,
		Id::NONE,
		object::PropertyKey::Symbol(iterator),
		intrinsic::callable_value(Builtin::IteratorIdentity),
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	crate::iterator_constructor::install_base_properties(heap, base, tag)?;
	let mut prototypes = Record::new(Kind::IteratorPrototypes);
	prototypes.edges[ITERATOR_PROTOTYPE] = base;
	for (slot, builtin, name) in [
		(
			ARRAY_PROTOTYPE,
			Builtin::ArrayIteratorNext,
			"Array Iterator",
		),
		(
			STRING_PROTOTYPE,
			Builtin::StringIteratorNext,
			"String Iterator",
		),
	] {
		let prototype = object::with_prototype(heap, base)?;
		object::add_intrinsic_property(
			heap,
			prototype,
			"next",
			intrinsic::callable_value(builtin),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
		let name = text::operand(text::ascii(heap, name)?);
		object::set_data_property(
			heap,
			prototype,
			Id::NONE,
			object::PropertyKey::Symbol(tag),
			name,
			object::CONFIGURABLE,
		)?;
		prototypes.edges[slot] = prototype;
	}
	let id = heap.allocate(prototypes)?;
	symbol::set_iterator_prototypes(heap, id);
	Ok(prototypes)
}

pub(crate) fn create(
	heap: &mut Heap<'_>,
	input: Record,
	mode: Mode,
) -> Result<Option<Record>, MemoryError> {
	let mut value = object::boxed_value(heap, input).unwrap_or(input);
	if mode.string() && value.data[0] != intrinsic::TEXT
		|| !mode.string() && object::is_nullish(input)
	{
		return Ok(None);
	}
	let prototypes = prototypes(heap)?;
	let slot = if mode.string() {
		STRING_PROTOTYPE
	} else {
		ARRAY_PROTOTYPE
	};
	let builtin = mode.string()
		|| matches!(value.data[0], intrinsic::ARRAY | intrinsic::TYPED_ARRAY);
	let cursor = if builtin {
		heap.require(2)?;
		value.edges[0] = Id::NONE;
		iteration::start(heap, value)?.unwrap()
	} else {
		let slots = object::wrapper_slots(heap, input);
		heap.require(3 + slots)?;
		let receiver = if slots == 0 {
			input
		} else {
			object::wrap(heap, Some(input))?
		};
		iteration::start_array_like(heap, receiver)?
	};
	let object = object::with_prototype(heap, prototypes.edges[slot])?;
	let mut record = heap.read(object);
	record.data[ITERATOR_MODE] = mode as u8;
	record.edges[CURSOR] = cursor;
	heap.write(object, record);
	Ok(Some(object::ordinary(object)))
}

pub(crate) fn next(
	heap: &mut Heap<'_>,
	receiver: Record,
	string: bool,
) -> Result<Step, MemoryError> {
	if receiver.data[0] != intrinsic::ORDINARY_OBJECT {
		return Ok(Step::Invalid);
	}
	let object = receiver.edges[1];
	let mut record = heap.read(object);
	let Some(mode) = Mode::decode(record.data[ITERATOR_MODE]) else {
		return Ok(Step::Invalid);
	};
	if mode.string() != string || record.data[RUNNING] != 0 {
		return Ok(Step::Invalid);
	}
	let cursor = record.edges[CURSOR];
	if cursor == Id::NONE {
		return iterator_result(heap, None).map(Step::Done);
	}
	if iteration::typed_out_of_bounds(heap, cursor) {
		return Ok(Step::Invalid);
	}
	if let Some((receiver, _)) = iteration::array_like(heap, cursor) {
		heap.require(6)?;
		record.data[RUNNING] = 1;
		heap.write(object, record);
		return Ok(Step::ReadLength {
			iterator: object,
			receiver,
		});
	}
	if matches!(mode, Mode::Keys) {
		heap.require(5)?;
		let key = iteration::step_index(heap, cursor);
		if key.is_none() {
			record.edges[CURSOR] = Id::NONE;
			heap.write(object, record);
		}
		return iterator_result(heap, key).map(Step::Done);
	}
	let state = heap.read(cursor);
	let index = iteration::index(state);
	let reserve = if matches!(mode, Mode::Entries) { 11 } else { 8 };
	heap.require(reserve)?;
	let next = match iteration::step(heap, cursor, Id::NONE)? {
		iteration::Step::Pending => return Ok(Step::Pending),
		iteration::Step::Done => {
			record.edges[CURSOR] = Id::NONE;
			heap.write(object, record);
			None
		}
		iteration::Step::Value(slot) => Some(iterator_element(
			heap,
			mode,
			u64::from(index),
			heap.read(slot),
		)?),
		iteration::Step::ReadGetter { getter, receiver } => {
			record.data[RUNNING] = 1;
			heap.write(object, record);
			return Ok(Step::ReadGetter {
				getter,
				receiver,
				iterator: object,
				index,
			});
		}
		iteration::Step::ReadProxyValue {
			target,
			key,
			receiver,
		} => {
			record.data[RUNNING] = 1;
			heap.write(object, record);
			return Ok(Step::ReadProxyValue {
				target,
				key,
				receiver,
				iterator: object,
				index,
			});
		}
		iteration::Step::Uninitialized | iteration::Step::Proxy(_) => {
			unreachable!()
		}
	};
	iterator_result(heap, next).map(Step::Done)
}

fn iterator_element(
	heap: &mut Heap<'_>,
	mode: Mode,
	index: u64,
	value: Record,
) -> Result<Record, MemoryError> {
	if matches!(mode, Mode::Entries) {
		let mut key = Record::new(Kind::Operand);
		Value::Number(index as f64).encode(&mut key);
		let pair = array::allocate(heap, 0)?;
		array::append(heap, pair, Some(key))?;
		array::append(heap, pair, Some(value))?;
		Ok(object::from_id(heap, pair).unwrap())
	} else {
		Ok(value)
	}
}

pub(crate) fn finish_getter(
	heap: &mut Heap<'_>,
	iterator: Id,
	index: u64,
	value: Record,
) -> Result<Record, MemoryError> {
	let mut record = heap.read(iterator);
	let mode = Mode::decode(record.data[ITERATOR_MODE]).unwrap();
	heap.require(if matches!(mode, Mode::Entries) { 8 } else { 5 })?;
	let element = iterator_element(heap, mode, index, value)?;
	let result = iterator_result(heap, Some(element))?;
	let cursor = record.edges[CURSOR];
	if iteration::array_like(heap, cursor).is_some() {
		iteration::advance_array_like(heap, cursor);
	}
	record.data[RUNNING] = 0;
	heap.write(iterator, record);
	Ok(result)
}

pub(crate) fn receive_length(
	heap: &mut Heap<'_>,
	iterator: Id,
	number: f64,
) -> Result<LengthStep, MemoryError> {
	let record = heap.read(iterator);
	let (receiver, index) =
		iteration::array_like(heap, record.edges[CURSOR]).unwrap();
	if index >= crate::apply_arguments::to_length(number) {
		let result = iterator_result(heap, None)?;
		abort_getter(heap, iterator);
		Ok(LengthStep::Result(result))
	} else if record.data[ITERATOR_MODE] == Mode::Keys as u8 {
		let mut key = Record::new(Kind::Operand);
		Value::Number(index as f64).encode(&mut key);
		Ok(LengthStep::Result(finish_getter(
			heap, iterator, index, key,
		)?))
	} else {
		Ok(LengthStep::Read { receiver, index })
	}
}

pub(crate) fn abort_getter(heap: &mut Heap<'_>, iterator: Id) {
	let mut record = heap.read(iterator);
	record.data[RUNNING] = 0;
	record.edges[CURSOR] = Id::NONE;
	heap.write(iterator, record);
}

fn iterator_result(
	heap: &mut Heap<'_>,
	value: Option<Record>,
) -> Result<Record, MemoryError> {
	let done = value.is_none();
	result(
		heap,
		value.unwrap_or_else(|| Record::new(Kind::Operand)),
		done,
	)
}

pub(crate) fn result(
	heap: &mut Heap<'_>,
	value: Record,
	done: bool,
) -> Result<Record, MemoryError> {
	heap.require(5)?;
	let result = object::wrap(heap, None)?;
	let mut completion = Record::new(Kind::Operand);
	Value::Boolean(done).encode(&mut completion);
	for (key, value) in [("value", value), ("done", completion)] {
		object::add_intrinsic_property(
			heap,
			result.edges[1],
			key,
			value,
			object::DATA_ATTRIBUTES,
		)?;
	}
	Ok(result)
}

pub(crate) fn valid_prototypes(heap: &Heap<'_>, record: Record) -> bool {
	let is_object = |edge| {
		heap.get(edge)
			.is_some_and(|record| record.kind == Kind::Object)
	};
	record.edges[..3].iter().copied().all(is_object)
		&& if record.edges[3] == Id::NONE {
			record.edges[4] == Id::NONE
		} else {
			record.edges[3..].iter().copied().all(is_object)
		}
}

pub(crate) fn valid_object(heap: &Heap<'_>, record: Record) -> bool {
	let cursor = record.edges[CURSOR];
	if record.data[ITERATOR_MODE] == crate::generator::OBJECT_MODE {
		return record.data[RUNNING] == 0
			&& heap
				.get(cursor)
				.is_some_and(|entry| entry.kind == Kind::GeneratorContext);
	}
	if record.data[ITERATOR_MODE] == crate::generator::ASYNC_OBJECT_MODE {
		return record.data[RUNNING] == 0
			&& heap
				.get(cursor)
				.is_some_and(|entry| entry.kind == Kind::AsyncGenerator);
	}
	if record.data[ITERATOR_MODE] == 0 {
		return cursor == Id::NONE && record.data[RUNNING] == 0;
	}
	Mode::decode(record.data[ITERATOR_MODE]).is_some_and(|mode| {
		record.data[RUNNING] <= 1
			&& (record.data[RUNNING] == 0
				|| cursor != Id::NONE
					&& !mode.string()
					&& (!matches!(mode, Mode::Keys)
						|| iteration::array_like(heap, cursor).is_some()))
			&& (cursor == Id::NONE
				|| iteration::valid_object_cursor(heap, cursor, mode.string()))
	})
}
