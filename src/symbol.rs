use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::linking::Name;
use crate::{MemoryError, object, syntax, text};

const DESCRIPTION: usize = 0;
const NEXT_SYMBOL: usize = 1;
const REGISTERED: usize = 0;
const WELL_KNOWN: usize = 1;
const PRIVATE: usize = 2;
const REGISTRY_HEAD: usize = 0;
const PROTOTYPE: usize = 1;
const WELL_KNOWN_HEAD: usize = 2;
const ITERATOR_PROTOTYPES: usize = 3;

const KEY: usize = 0;
const CANDIDATE: usize = 1;
const COMPARE: usize = 2;
const START_HEAD: usize = 3;

const WRITER: usize = 0;
const CHUNK: usize = 1;
const OFFSET: usize = 0;
const REMAINING: usize = 4;

pub(crate) const WELL_KNOWN_DESCRIPTIONS: [&str; 13] = [
	"Symbol.asyncIterator",
	"Symbol.hasInstance",
	"Symbol.isConcatSpreadable",
	"Symbol.iterator",
	"Symbol.match",
	"Symbol.matchAll",
	"Symbol.replace",
	"Symbol.search",
	"Symbol.species",
	"Symbol.split",
	"Symbol.toPrimitive",
	"Symbol.toStringTag",
	"Symbol.unscopables",
];

pub(crate) const HAS_INSTANCE: usize = 1;
pub(crate) const TO_PRIMITIVE: usize = 10;
pub(crate) const SPECIES: usize = 8;
pub(crate) const TO_STRING_TAG: usize = 11;
pub(crate) const ITERATOR: usize = 3;
pub(crate) const ASYNC_ITERATOR: usize = 0;
pub(crate) const IS_CONCAT_SPREADABLE: usize = 2;
pub(crate) const MATCH: usize = 4;
pub(crate) const MATCH_ALL: usize = 5;
pub(crate) const REPLACE: usize = 6;
pub(crate) const SEARCH: usize = 7;
pub(crate) const SPLIT: usize = 9;
pub(crate) const UNSCOPABLES: usize = 12;

pub(crate) fn well_known_index(name: &[u8]) -> Option<usize> {
	WELL_KNOWN_DESCRIPTIONS
		.iter()
		.position(|description| &description.as_bytes()[7..] == name)
}

pub(crate) fn is_well_known(symbol: Record) -> bool {
	symbol.kind == Kind::Symbol && symbol.data[WELL_KNOWN] != 0
}

pub(crate) fn can_be_held_weakly(symbol: Record) -> bool {
	symbol.kind == Kind::Symbol
		&& symbol.data[REGISTERED] == 0
		&& symbol.data[PRIVATE] == 0
}

pub(crate) fn has_well_known_index(symbol: Record, index: usize) -> bool {
	symbol.kind == Kind::Symbol && symbol.data[WELL_KNOWN] == index as u8 + 1
}

pub(crate) fn existing_well_known(heap: &Heap<'_>, index: usize) -> Id {
	let tag = index as u8 + 1;
	let mut next = heap
		.get(heap.symbol_registry())
		.map_or(Id::NONE, |registry| registry.edges[WELL_KNOWN_HEAD]);
	while let Some(symbol) = heap.get(next) {
		if symbol.data[WELL_KNOWN] == tag {
			return next;
		}
		next = symbol.edges[NEXT_SYMBOL];
	}
	Id::NONE
}

pub(crate) fn well_known_slots(heap: &Heap<'_>, index: usize) -> u32 {
	if existing_well_known(heap, index) == Id::NONE {
		3 + u32::from(heap.symbol_registry() == Id::NONE)
	} else {
		0
	}
}

pub(crate) fn iterator_prototypes(heap: &Heap<'_>) -> Id {
	heap.get(heap.symbol_registry())
		.map_or(Id::NONE, |registry| registry.edges[ITERATOR_PROTOTYPES])
}

pub(crate) fn set_iterator_prototypes(heap: &mut Heap<'_>, id: Id) {
	let root = heap.symbol_registry();
	let mut registry = heap.read(root);
	registry.edges[ITERATOR_PROTOTYPES] = id;
	heap.write(root, registry);
}

pub(crate) fn async_generator_prototype(heap: &Heap<'_>) -> Id {
	heap.get(heap.symbol_registry())
		.map_or(Id::NONE, |registry| registry.edges[4])
}

pub(crate) fn set_async_generator_prototype(heap: &mut Heap<'_>, id: Id) {
	let root = heap.symbol_registry();
	let mut registry = heap.read(root);
	registry.edges[4] = id;
	heap.write(root, registry);
}

pub(crate) fn well_known(
	heap: &mut Heap<'_>,
	index: usize,
) -> Result<Id, MemoryError> {
	let existing = existing_well_known(heap, index);
	if existing != Id::NONE {
		return Ok(existing);
	}
	heap.require(3 + u32::from(heap.symbol_registry() == Id::NONE))?;
	let root = registry(heap)?;
	let mut registry = heap.read(root);
	let mut symbol = Record::new(Kind::Symbol);
	symbol.data[WELL_KNOWN] = index as u8 + 1;
	symbol.edges[DESCRIPTION] =
		text::ascii(heap, WELL_KNOWN_DESCRIPTIONS[index])?;
	symbol.edges[NEXT_SYMBOL] = registry.edges[WELL_KNOWN_HEAD];
	let id = heap.allocate(symbol)?;
	registry.edges[WELL_KNOWN_HEAD] = id;
	heap.write(root, registry);
	Ok(id)
}

pub(crate) fn operand(id: Id) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.data[0] = intrinsic::SYMBOL;
	value.edges[1] = id;
	value
}

pub(crate) fn create(
	heap: &mut Heap<'_>,
	description: Id,
) -> Result<Record, MemoryError> {
	let mut symbol = Record::new(Kind::Symbol);
	symbol.edges[DESCRIPTION] = description;
	Ok(operand(heap.allocate(symbol)?))
}

pub(crate) fn create_private(
	heap: &mut Heap<'_>,
) -> Result<Record, MemoryError> {
	let mut symbol = Record::new(Kind::Symbol);
	symbol.data[PRIVATE] = 1;
	Ok(operand(heap.allocate(symbol)?))
}

pub(crate) fn is_private(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(|entry| {
		entry.kind == Kind::Symbol && entry.data[PRIVATE] != 0
	})
}

pub(crate) fn description(heap: &Heap<'_>, symbol: Id) -> Record {
	let description = heap.read(symbol).edges[DESCRIPTION];
	if description == Id::NONE {
		Record::new(Kind::Operand)
	} else {
		text::operand(description)
	}
}

pub(crate) fn registry_key(heap: &Heap<'_>, symbol: Id) -> Record {
	if heap.read(symbol).data[REGISTERED] == 0 {
		Record::new(Kind::Operand)
	} else {
		description(heap, symbol)
	}
}

fn registry(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let id = heap.symbol_registry();
	if id != Id::NONE {
		return Ok(id);
	}
	let id = heap.allocate(Record::new(Kind::SymbolRegistry))?;
	assert!(heap.attach_symbol_registry(id));
	Ok(id)
}

pub(crate) fn prototype_slots(heap: &Heap<'_>) -> u32 {
	let registry = heap.get(heap.symbol_registry());
	if registry.is_some_and(|registry| registry.edges[PROTOTYPE] != Id::NONE) {
		return 0;
	}
	15 + 3 * u32::from(existing_well_known(heap, TO_PRIMITIVE) == Id::NONE)
		+ 3 * u32::from(existing_well_known(heap, TO_STRING_TAG) == Id::NONE)
		+ u32::from(registry.is_none())
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = object::find_builtin(heap, Builtin::Symbol, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function = object::function_prototype_intrinsic(heap)?;
	let prototype = prototype(heap)?;
	let well_known_slots: u32 = (0..WELL_KNOWN_DESCRIPTIONS.len())
		.map(|index| well_known_slots(heap, index) + 4)
		.sum();
	heap.require(object::builtin_slots(heap) + 24 + well_known_slots)?;
	let constructor = object::allocate_builtin(
		heap,
		Builtin::Symbol,
		0,
		function,
		prototype,
	)?;
	object::define_constructor_metadata(
		heap,
		constructor,
		prototype,
		"Symbol",
		0.0,
	)?;
	for (name, builtin) in [
		("for", Builtin::SymbolFor),
		("keyFor", Builtin::SymbolKeyFor),
	] {
		object::add_intrinsic_property(
			heap,
			constructor,
			name,
			intrinsic::callable_value(builtin),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	for (index, description) in WELL_KNOWN_DESCRIPTIONS.iter().enumerate() {
		let name = description.strip_prefix("Symbol.").unwrap();
		let id = well_known(heap, index)?;
		object::add_intrinsic_property(
			heap,
			constructor,
			name,
			operand(id),
			0,
		)?;
	}
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = heap
		.get(heap.symbol_registry())
		.map_or(Id::NONE, |realm| realm.edges[PROTOTYPE]);
	if existing != Id::NONE {
		return Ok(existing);
	}
	heap.require(prototype_slots(heap))?;
	let registry = registry(heap)?;
	let prototype = object::wrap(heap, None)?.edges[1];
	for (name, builtin) in [
		("constructor", Builtin::Symbol),
		("toString", Builtin::SymbolToString),
		("valueOf", Builtin::SymbolValueOf),
	] {
		object::add_intrinsic_property(
			heap,
			prototype,
			name,
			intrinsic::callable_value(builtin),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	let key = Name {
		cursor: syntax::store_source(heap, "description", 0)?,
		offset: 0,
		length: 11,
	};
	object::define_accessor_method(
		heap,
		prototype,
		Id::NONE,
		key,
		intrinsic::callable_value(Builtin::SymbolDescription),
		false,
		object::CONFIGURABLE,
	)?;
	let tag = well_known(heap, TO_STRING_TAG)?;
	let value = text::ascii(heap, "Symbol")?;
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(tag),
		text::operand(value),
		object::CONFIGURABLE,
	)?;
	let hook = well_known(heap, TO_PRIMITIVE)?;
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(hook),
		intrinsic::callable_value(Builtin::SymbolToPrimitive),
		object::CONFIGURABLE,
	)?;
	let mut root = heap.read(registry);
	root.edges[PROTOTYPE] = prototype;
	heap.write(registry, root);
	Ok(prototype)
}

pub(crate) fn start_intern(
	heap: &mut Heap<'_>,
	key: Id,
) -> Result<Id, MemoryError> {
	heap.require(1 + u32::from(heap.symbol_registry() == Id::NONE))?;
	let root = registry(heap)?;
	let mut search = Record::new(Kind::SymbolIntern);
	search.edges[KEY] = key;
	search.edges[CANDIDATE] = heap.read(root).edges[REGISTRY_HEAD];
	search.edges[START_HEAD] = search.edges[CANDIDATE];
	heap.allocate(search)
}

pub(crate) fn intern(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut search = heap.read(id);
	let candidate = search.edges[CANDIDATE];
	let key = search.edges[KEY];
	let Some(symbol) = heap.get(candidate) else {
		let root = heap.symbol_registry();
		let mut registry = heap.read(root);
		let head = registry.edges[REGISTRY_HEAD];
		if head != search.edges[START_HEAD] {
			search.edges[START_HEAD] = head;
			search.edges[CANDIDATE] = head;
			heap.write(id, search);
			return Ok(None);
		}
		let mut symbol = Record::new(Kind::Symbol);
		symbol.data[REGISTERED] = 1;
		symbol.edges[DESCRIPTION] = key;
		symbol.edges[NEXT_SYMBOL] = head;
		let id = heap.allocate(symbol)?;
		registry.edges[REGISTRY_HEAD] = id;
		heap.write(root, registry);
		return Ok(Some(operand(id)));
	};
	let compare = search.edges[COMPARE];
	let description = symbol.edges[DESCRIPTION];
	if key == description {
		return Ok(Some(operand(candidate)));
	}
	if compare != Id::NONE {
		match text::compare_step(heap, compare) {
			None => return Ok(None),
			Some(core::cmp::Ordering::Equal) => {
				return Ok(Some(operand(candidate)));
			}
			Some(_) => {}
		}
	} else {
		let left = heap.read(key);
		let right = heap.read(description);
		if left.word(4) == right.word(4) {
			if left.word(4) == 0 {
				return Ok(Some(operand(candidate)));
			}
			search.edges[COMPARE] = text::compare_start(heap, left, right)?;
			heap.write(id, search);
			return Ok(None);
		}
	}
	search.edges[CANDIDATE] = symbol.edges[NEXT_SYMBOL];
	search.edges[COMPARE] = Id::NONE;
	heap.write(id, search);
	Ok(None)
}

pub(crate) fn start_string(
	heap: &mut Heap<'_>,
	symbol: Id,
) -> Result<Id, MemoryError> {
	heap.require(4)?;
	let writer = text::start_output(heap)?;
	text::write_ascii(heap, writer, b"Symbol(")?;
	let mut state = Record::new(Kind::SymbolString);
	state.edges[WRITER] = writer;
	if let Some(description) = heap.get(heap.read(symbol).edges[DESCRIPTION]) {
		state.edges[CHUNK] = description.edges[0];
		state.set_word(REMAINING, description.word(0));
	}
	heap.allocate(state)
}

pub(crate) fn stringify(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Record>, MemoryError> {
	let mut state = heap.read(id);
	let writer = state.edges[WRITER];
	let remaining = state.word(REMAINING);
	if remaining == 0 {
		text::write_ascii(heap, writer, b")")?;
		return Ok(Some(text::output(heap, writer)));
	}
	let (unit, next, offset) =
		text::read_unit(heap, state.edges[CHUNK], state.data[OFFSET]);
	text::write_point(heap, writer, u32::from(unit))?;
	state.edges[CHUNK] = next;
	state.data[OFFSET] = offset;
	state.set_word(REMAINING, remaining - 1);
	heap.write(id, state);
	Ok(None)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let registered = |id| {
		heap.get(id).is_some_and(|symbol| {
			symbol.kind == Kind::Symbol && symbol.data[REGISTERED] == 1
		})
	};
	let well_known = |id| heap.get(id).is_some_and(is_well_known);
	match record.kind {
		Kind::Symbol if record.data[PRIVATE] != 0 => {
			record.data[PRIVATE] == 1
				&& record.data[REGISTERED] == 0
				&& record.data[WELL_KNOWN] == 0
				&& record.edges.iter().all(|&edge| edge == Id::NONE)
		}
		Kind::Symbol if record.data[WELL_KNOWN] != 0 => {
			let index = usize::from(record.data[WELL_KNOWN] - 1);
			record.data[REGISTERED] == 0
				&& WELL_KNOWN_DESCRIPTIONS.get(index).is_some_and(|name| {
					heap.get(record.edges[DESCRIPTION]).is_some_and(|text| {
						text.kind == Kind::Text
							&& syntax::has_span(
								heap,
								text.edges[0],
								0,
								name.len() as u32,
							)
							&& syntax::span_matches(
								heap,
								text.edges[0],
								0,
								text.word(4),
								name.as_bytes(),
							)
					})
				})
				&& (record.edges[NEXT_SYMBOL] == Id::NONE
					|| well_known(record.edges[NEXT_SYMBOL]))
		}
		Kind::Symbol if record.data[REGISTERED] == 0 => {
			optional(record.edges[DESCRIPTION], Kind::Text)
				&& record.edges[NEXT_SYMBOL] == Id::NONE
		}
		Kind::Symbol => {
			record.data[REGISTERED] == 1
				&& is(record.edges[DESCRIPTION], Kind::Text)
				&& (record.edges[NEXT_SYMBOL] == Id::NONE
					|| registered(record.edges[NEXT_SYMBOL]))
		}
		Kind::SymbolRegistry => {
			(record.edges[REGISTRY_HEAD] == Id::NONE
				|| registered(record.edges[REGISTRY_HEAD]))
				&& optional(record.edges[PROTOTYPE], Kind::Object)
				&& (record.edges[WELL_KNOWN_HEAD] == Id::NONE
					|| well_known(record.edges[WELL_KNOWN_HEAD]))
				&& optional(
					record.edges[ITERATOR_PROTOTYPES],
					Kind::IteratorPrototypes,
				)
				&& optional(record.edges[4], Kind::Object)
		}
		Kind::SymbolIntern => {
			is(record.edges[KEY], Kind::Text)
				&& (record.edges[CANDIDATE] == Id::NONE
					|| registered(record.edges[CANDIDATE]))
				&& (record.edges[START_HEAD] == Id::NONE
					|| registered(record.edges[START_HEAD]))
				&& (record.edges[COMPARE] == Id::NONE
					|| record.edges[CANDIDATE] != Id::NONE
						&& is(record.edges[COMPARE], Kind::TextCompare))
		}
		Kind::SymbolString => {
			is(record.edges[WRITER], Kind::TextBuilder)
				&& (record.word(REMAINING) == 0)
					== (record.edges[CHUNK] == Id::NONE)
				&& syntax::valid_cursor(
					heap,
					record.edges[CHUNK],
					record.data[OFFSET],
				)
		}
		_ => unreachable!(),
	}
}

pub(crate) fn valid_registry(heap: &Heap<'_>, known_count: u32) -> bool {
	let Some(registry) = heap.get(heap.symbol_registry()) else {
		return known_count == 0;
	};
	let mut known = registry.edges[WELL_KNOWN_HEAD];
	let mut seen = 0u16;
	while let Some(symbol) = heap.get(known) {
		let Some(tag) = symbol.data[WELL_KNOWN].checked_sub(1) else {
			return false;
		};
		let Some(bit) = 1u16.checked_shl(u32::from(tag)) else {
			return false;
		};
		if seen & bit != 0 {
			return false;
		}
		seen |= bit;
		known = symbol.edges[NEXT_SYMBOL];
	}
	if seen.count_ones() != known_count {
		return false;
	}
	let mut next = registry.edges[REGISTRY_HEAD];
	for _ in 0..heap.end() {
		let Some(symbol) = heap.get(next) else {
			return next == Id::NONE;
		};
		next = symbol.edges[NEXT_SYMBOL];
	}
	false
}
