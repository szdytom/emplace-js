use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, array, intrinsic, module, object, text};

const REQUEST: usize = 0;
const PROPERTY: usize = 1;
const ITEM: usize = 2;
const KEY: usize = 3;

const WITH: u8 = 0;
const ENTRIES: u8 = 1;

pub(crate) enum Step {
	Pending,
	Ready(Id),
	Invalid,
}

fn is_object(operand: Record) -> bool {
	!matches!(operand.data[0], intrinsic::PRIMITIVE | intrinsic::TEXT)
}

fn is_undefined(operand: Record) -> bool {
	operand.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&operand) == Some(Value::Undefined)
}

fn own_properties(heap: &Heap<'_>, operand: Record) -> Id {
	object::operand_id(operand)
		.map_or(Id::NONE, |id| object::first_property(heap.read(id)))
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	options: Record,
	specifier: Record,
	frame: &mut Id,
) -> Result<Step, MemoryError> {
	if !(is_object(options) || is_undefined(options))
		|| !matches!(specifier.data[0], intrinsic::PRIMITIVE | intrinsic::TEXT)
	{
		return Ok(Step::Invalid);
	}
	heap.require(1 + 2 * u32::from(specifier.data[0] == intrinsic::PRIMITIVE))?;
	let mut state = Record::new(Kind::ImportOptions);
	state.edges[REQUEST] = text::primitive_text(heap, specifier)?.unwrap();
	state.edges[PROPERTY] = own_properties(heap, options);
	*frame = heap.allocate(state)?;
	Ok(Step::Pending)
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	frame: Id,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(frame);
	let request = state.edges[REQUEST];
	let property = heap.get(state.edges[PROPERTY]);
	if state.data[0] == WITH {
		let Some(property) = property else {
			return Ok(Step::Ready(request));
		};
		if object::property_key(property).matches(heap, b"with") {
			let value = object::operand(property);
			if is_undefined(value) {
				return Ok(Step::Ready(request));
			}
			if !is_object(value)
				|| value.data[0] == intrinsic::TYPED_ARRAY
					&& heap.read(value.edges[1]).word(0) != 0
			{
				return Ok(Step::Invalid);
			}
			state.edges[REQUEST] = module::prepare_attributes(heap, request)?;
			state.edges[PROPERTY] = own_properties(heap, value);
			if value.data[0] == intrinsic::ARRAY {
				state.edges[ITEM] =
					array::first_item(heap.read(value.edges[1]));
			}
			state.data[0] = ENTRIES;
		} else {
			state.edges[PROPERTY] = object::next_property(property);
		}
	} else if let Some(item) = heap.get(state.edges[ITEM]) {
		let (next, index, value) = array::indexed_item(item);
		if value.data[0] != intrinsic::TEXT {
			return Ok(Step::Invalid);
		}
		heap.require(3)?;
		let mut index_value = Record::new(Kind::Operand);
		Value::Number(f64::from(index)).encode(&mut index_value);
		let key = text::primitive_text(heap, index_value)?.unwrap();
		append(heap, request, key, value.edges[1])?;
		state.edges[ITEM] = next;
	} else if let Some(property) = property {
		let Some(name) = object::property_key(property).name() else {
			state.edges[PROPERTY] = object::next_property(property);
			heap.write(frame, state);
			return Ok(Step::Pending);
		};
		let value = object::operand(property);
		if value.data[0] != intrinsic::TEXT {
			return Ok(Step::Invalid);
		}
		if state.edges[KEY] == Id::NONE {
			state.edges[KEY] = text::copy_name(heap, name)?;
		} else {
			match text::step(heap, state.edges[KEY])? {
				text::Build::Running => return Ok(Step::Pending),
				text::Build::Done(key) => {
					append(heap, request, key, value.edges[1])?;
					state.edges[KEY] = Id::NONE;
					state.edges[PROPERTY] = object::next_property(property);
				}
				text::Build::Invalid => unreachable!(),
			}
		}
	} else {
		return Ok(Step::Ready(request));
	}
	heap.write(frame, state);
	Ok(Step::Pending)
}

fn append(
	heap: &mut Heap<'_>,
	request: Id,
	key: Id,
	value: Id,
) -> Result<(), MemoryError> {
	let mut attribute = Record::new(Kind::ImportAttribute);
	attribute.edges[module::ATTRIBUTE_KEY] = key;
	attribute.edges[module::ATTRIBUTE_VALUE] = value;
	let attribute = heap.allocate(attribute)?;
	module::append_attribute(heap, request, attribute);
	Ok(())
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	optional(state.edges[PROPERTY], Kind::Property)
		&& match state.data[0] {
			WITH => {
				is(state.edges[REQUEST], Kind::Text)
					&& state.edges[ITEM] == Id::NONE
					&& state.edges[KEY] == Id::NONE
			}
			ENTRIES => {
				is(state.edges[REQUEST], Kind::ImportAttributes)
					&& optional(state.edges[ITEM], Kind::ArrayItem)
					&& optional(state.edges[KEY], Kind::TextBuilder)
					&& (state.edges[KEY] == Id::NONE
						|| is(state.edges[PROPERTY], Kind::Property))
			}
			_ => false,
		}
}
