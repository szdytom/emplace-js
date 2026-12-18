use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, array, buffer, intrinsic, lexical, namespace_keys,
	object, text,
};

const OWNER: usize = 0;
const RESULT: usize = 1;
const CURSOR: usize = 2;
const LOWEST: usize = 3;
const BUILDER: usize = 4;
const INDEX: usize = 4;
const DENSE_LENGTH: usize = 8;
const MODE: usize = 1;
const VIRTUAL_KEY: usize = 2;

const VIRTUAL_LENGTH: u8 = 1;
const VIRTUAL_PROTOTYPE: u8 = 2;

const ARRAY_INDICES: u8 = 0;
const DENSE_INDICES: u8 = 1;
const OBJECT_INDICES: u8 = 2;
const OTHER_KEYS: u8 = 3;
const VIRTUAL: u8 = 4;
const SYMBOL_KEYS: u8 = 5;
const SYMBOL_CONSTRUCTOR_NAMES: u8 = 6;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Mode {
	Enumerable,
	Names,
	Symbols,
	All,
}

impl Mode {
	fn include_symbols(self) -> bool {
		matches!(self, Self::Symbols | Self::All)
	}
}

fn mode(state: Record) -> Mode {
	match state.data[MODE] {
		0 => Mode::Enumerable,
		1 => Mode::Names,
		2 => Mode::Symbols,
		3 => Mode::All,
		_ => unreachable!(),
	}
}

pub(crate) fn start_any(
	heap: &mut Heap<'_>,
	input: Record,
	mode: Mode,
) -> Result<Id, MemoryError> {
	if input.data[0] == intrinsic::MODULE_NAMESPACE {
		namespace_keys::start(heap, input.edges[1], mode)
	} else {
		start(heap, input, mode)
	}
}

pub(crate) fn advance(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<namespace_keys::Step, MemoryError> {
	if heap.read(id).kind == Kind::NamespaceKeys {
		namespace_keys::step(heap, id)
	} else {
		Ok(step(heap, id)?
			.map_or(namespace_keys::Step::Pending, namespace_keys::Step::Done))
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	input: Record,
	mode: Mode,
) -> Result<Id, MemoryError> {
	let mut input = intrinsic::materialize_method_owner(heap, input)?;
	if intrinsic::Builtin::from_operand(input)
		== Some(intrinsic::Builtin::Object)
		&& input.edges[1] == Id::NONE
	{
		let id = object::object_constructor(heap)?;
		input = object::from_id(heap, id).unwrap();
	}
	if let Some(id) = object::operand_id(input) {
		object::ensure_array_unscopables(heap, id)?;
	}
	heap.require(2)?;
	let mut state = Record::new(Kind::PropertyKeys);
	state.edges[RESULT] = array::allocate(heap, 0)?;
	state.edges[OWNER] = object::operand_id(input).unwrap_or(Id::NONE);
	state.data[MODE] = mode as u8;
	if matches!(mode, Mode::Symbols) {
		state.data[0] = SYMBOL_KEYS;
		state.edges[CURSOR] = first_property(heap, state);
		return heap.allocate(state);
	}
	if intrinsic::is_symbol_constructor(input)
		&& !matches!(mode, Mode::Enumerable)
	{
		state.data[0] = SYMBOL_CONSTRUCTOR_NAMES;
		return heap.allocate(state);
	}
	let primitive = object::boxed_value(heap, input).unwrap_or(input);
	if input.data[0] == intrinsic::ARRAY {
		state.data[0] = ARRAY_INDICES;
		state.edges[CURSOR] = array::first_item(heap.read(input.edges[1]));
	} else if input.data[0] == intrinsic::TYPED_ARRAY {
		state.data[0] = DENSE_INDICES;
		state.set_word(
			DENSE_LENGTH,
			buffer::element_count(heap, heap.read(input.edges[1])),
		);
	} else if primitive.data[0] == intrinsic::TEXT {
		state.data[0] = DENSE_INDICES;
		state.set_word(DENSE_LENGTH, heap.read(primitive.edges[1]).word(0));
	} else {
		state.data[0] = OBJECT_INDICES;
		state.edges[CURSOR] = first_property(heap, state);
	}
	if !matches!(mode, Mode::Enumerable) {
		state.data[VIRTUAL_KEY] = match input.data[0] {
			intrinsic::ARRAY => VIRTUAL_LENGTH,
			_ if primitive.data[0] == intrinsic::TEXT => VIRTUAL_LENGTH,
			intrinsic::SCRIPT_FUNCTION
				if lexical::has_own_prototype(heap.read(input.edges[1])) =>
			{
				VIRTUAL_PROTOTYPE
			}
			_ => 0,
		};
	}
	heap.allocate(state)
}

fn first_property(heap: &Heap<'_>, state: Record) -> Id {
	heap.get(state.edges[OWNER])
		.map_or(Id::NONE, object::first_property)
}

fn finish_indices(heap: &Heap<'_>, state: &mut Record) {
	state.data[0] = if state.data[VIRTUAL_KEY] == 0 {
		OTHER_KEYS
	} else {
		VIRTUAL
	};
	state.edges[CURSOR] = first_property(heap, *state);
}

fn append_index(
	heap: &mut Heap<'_>,
	result: Id,
	index: u32,
) -> Result<(), MemoryError> {
	heap.require(3)?;
	let mut key = Record::new(Kind::Operand);
	Value::Number(f64::from(index)).encode(&mut key);
	let key = text::primitive_text(heap, key)?.unwrap();
	array::append(heap, result, Some(text::operand(key)))
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut state = heap.read(id);
	let result = state.edges[RESULT];
	let current = state.edges[CURSOR];
	match state.data[0] {
		ARRAY_INDICES => {
			if let Some(item) = heap.get(current) {
				let (next, index, _) = array::indexed_item(item);
				if !matches!(mode(state), Mode::Enumerable)
					|| object::enumerable(item)
				{
					append_index(heap, result, index)?;
				}
				state.edges[CURSOR] = next;
			} else {
				finish_indices(heap, &mut state);
			}
		}
		DENSE_INDICES => {
			let index = state.word(INDEX);
			if index < state.word(DENSE_LENGTH) {
				append_index(heap, result, index)?;
				state.set_word(INDEX, index + 1);
			} else {
				state.data[0] = OBJECT_INDICES;
				state.edges[CURSOR] = first_property(heap, state);
			}
		}
		OBJECT_INDICES => {
			if let Some(property) = heap.get(current) {
				let index = object::property_index(property);
				let lowest = heap
					.get(state.edges[LOWEST])
					.map_or(u32::MAX, object::property_index);
				if (!matches!(mode(state), Mode::Enumerable)
					|| object::enumerable(property))
					&& state.word(INDEX) <= index
					&& index < lowest
				{
					state.edges[LOWEST] = current;
				}
				state.edges[CURSOR] = object::next_property(property);
			} else if let Some(lowest) = heap.get(state.edges[LOWEST]) {
				let index = object::property_index(lowest);
				append_index(heap, result, index)?;
				state.edges[LOWEST] = Id::NONE;
				state.edges[CURSOR] = first_property(heap, state);
				state.set_word(INDEX, index + 1);
			} else {
				finish_indices(heap, &mut state);
			}
		}
		VIRTUAL => {
			let name = match state.data[VIRTUAL_KEY] {
				VIRTUAL_LENGTH => "length",
				VIRTUAL_PROTOTYPE => "prototype",
				_ => unreachable!(),
			};
			heap.require(3)?;
			let key = text::ascii(heap, name)?;
			array::append(heap, result, Some(text::operand(key)))?;
			state.data[0] = OTHER_KEYS;
		}
		OTHER_KEYS if current == Id::NONE => {
			if !mode(state).include_symbols() {
				return Ok(Some(object::from_id(heap, result).unwrap()));
			}
			state.data[0] = SYMBOL_KEYS;
			state.edges[CURSOR] = first_property(heap, state);
		}
		OTHER_KEYS => {
			let property = heap.read(current);
			let Some(name) = object::property_key(property).name() else {
				state.edges[CURSOR] = object::next_property(property);
				heap.write(id, state);
				return Ok(None);
			};
			let builder = state.edges[BUILDER];
			if (matches!(mode(state), Mode::Enumerable)
				&& !object::enumerable(property))
				|| object::property_index(property) != u32::MAX
			{
				state.edges[CURSOR] = object::next_property(property);
			} else if builder == Id::NONE {
				state.edges[BUILDER] = text::copy_name(heap, name)?;
			} else if let text::Build::Done(key) = text::step(heap, builder)? {
				array::append(heap, result, Some(text::operand(key)))?;
				state.edges[BUILDER] = Id::NONE;
				state.edges[CURSOR] = object::next_property(property);
			}
		}
		SYMBOL_KEYS => {
			let Some(property) = heap.get(current) else {
				return Ok(Some(object::from_id(heap, result).unwrap()));
			};
			if let object::PropertyKey::Symbol(symbol) =
				object::property_key(property)
				&& !crate::symbol::is_private(heap, symbol)
			{
				array::append(
					heap,
					result,
					Some(crate::symbol::operand(symbol)),
				)?;
			}
			state.edges[CURSOR] = object::next_property(property);
		}
		SYMBOL_CONSTRUCTOR_NAMES => {
			let index = state.word(INDEX) as usize;
			let own = ["length", "name", "prototype", "for", "keyFor"];
			let name = if index < own.len() {
				own.get(index).copied()
			} else {
				crate::symbol::WELL_KNOWN_DESCRIPTIONS
					.get(index - own.len())
					.map(|description| &description[7..])
			};
			let Some(name) = name else {
				return Ok(Some(object::from_id(heap, result).unwrap()));
			};
			heap.require(3)?;
			let name = text::ascii(heap, name)?;
			array::append(heap, result, Some(text::operand(name)))?;
			state.set_word(INDEX, index as u32 + 1);
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(None)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	is(state.edges[RESULT], Kind::Array)
		&& state.data[MODE] <= Mode::All as u8
		&& (!matches!(mode(state), Mode::Symbols)
			|| state.data[0] == SYMBOL_KEYS)
		&& (state.data[VIRTUAL_KEY] == 0
			|| matches!(mode(state), Mode::Names | Mode::All)
				&& matches!(
					state.data[VIRTUAL_KEY],
					VIRTUAL_LENGTH | VIRTUAL_PROTOTYPE
				))
		&& (state.edges[OWNER] == Id::NONE
			|| object::from_id(heap, state.edges[OWNER]).is_some())
		&& match state.data[0] {
			ARRAY_INDICES => {
				is(state.edges[OWNER], Kind::Array)
					&& optional(state.edges[CURSOR], Kind::ArrayItem)
			}
			DENSE_INDICES => {
				state.edges[CURSOR] == Id::NONE
					&& state.word(INDEX) <= state.word(DENSE_LENGTH)
			}
			OBJECT_INDICES | OTHER_KEYS => {
				optional(state.edges[CURSOR], Kind::Property)
			}
			SYMBOL_KEYS => {
				mode(state).include_symbols()
					&& optional(state.edges[CURSOR], Kind::Property)
			}
			SYMBOL_CONSTRUCTOR_NAMES => {
				matches!(mode(state), Mode::Names | Mode::All)
					&& state.edges[OWNER] == Id::NONE
					&& state.edges[CURSOR] == Id::NONE
					&& state.word(INDEX)
						<= 5 + crate::symbol::WELL_KNOWN_DESCRIPTIONS.len()
							as u32
			}
			VIRTUAL => {
				state.data[VIRTUAL_KEY] != 0
					&& optional(state.edges[CURSOR], Kind::Property)
			}
			_ => false,
		}
		&& (state.edges[LOWEST] == Id::NONE
			|| state.data[0] == OBJECT_INDICES
				&& is(state.edges[LOWEST], Kind::Property)
				&& object::property_index(heap.read(state.edges[LOWEST]))
					!= u32::MAX)
		&& (state.edges[BUILDER] == Id::NONE
			|| state.data[0] == OTHER_KEYS
				&& is(state.edges[CURSOR], Kind::Property)
				&& is(state.edges[BUILDER], Kind::TextBuilder))
}
