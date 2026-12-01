use crate::heap::{Heap, Id, Kind, Record};
use crate::linking::{self, Name};
use crate::{
	MemoryError, Value, array, evaluation, export_resolution, lexical, module,
	object, property_keys::Mode, symbol, syntax, text,
};

const ROOT: usize = 0;
const ACTIVE: usize = 1;
const SEEN_OR_RESULT: usize = 2;
const KEYS: usize = 3;
const WORK: usize = 4;
const CHECK_BINDINGS: usize = 1;
const INCLUDE_TAG: usize = 2;
const SEALED: u8 = 2;
const FROZEN: u8 = 3;

const COLLECT: u8 = 0;
const RESOLVE: u8 = 1;
const BUILD: u8 = 2;

const PARENT: usize = 0;
const MODULE: usize = 1;
const CURSOR: usize = 2;
const PREVIOUS_VISIT: usize = 3;

const ENTER: u8 = 0;
const BINDINGS: u8 = 1;
const ALIASES: u8 = 2;
const STARS: u8 = 3;

const NEXT_KEY: usize = 0;
const SOURCE: usize = 1;
const BEFORE: usize = 2;
const AFTER: usize = 3;
const COMPARE: usize = 4;

pub(crate) enum Step {
	Pending,
	Done(Record),
	Uninitialized,
}

fn frame(
	heap: &mut Heap<'_>,
	module: Id,
	parent: Id,
	seen: Id,
) -> Result<Id, MemoryError> {
	let mut frame = Record::new(Kind::NamespaceKeyFrame);
	frame.edges[PARENT] = parent;
	frame.edges[MODULE] = module;
	frame.edges[CURSOR] = seen;
	heap.allocate(frame)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	module: Id,
	mode: Mode,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut state = Record::new(Kind::NamespaceKeys);
	state.data[CHECK_BINDINGS] = u8::from(matches!(mode, Mode::Enumerable));
	state.data[INCLUDE_TAG] =
		u8::from(matches!(mode, Mode::Symbols | Mode::All));
	state.edges[ROOT] = module;
	if matches!(mode, Mode::Symbols) {
		state.data[0] = RESOLVE;
		state.edges[SEEN_OR_RESULT] = array::allocate(heap, 0)?;
	} else {
		state.edges[ACTIVE] = frame(heap, module, Id::NONE, Id::NONE)?;
	}
	heap.allocate(state)
}

pub(crate) fn start_integrity(
	heap: &mut Heap<'_>,
	module: Id,
	frozen: bool,
) -> Result<Id, MemoryError> {
	let id = start(heap, module, Mode::Enumerable)?;
	let mut state = heap.read(id);
	state.data[CHECK_BINDINGS] = if frozen { FROZEN } else { SEALED };
	heap.write(id, state);
	Ok(id)
}

fn scope_head(heap: &Heap<'_>, module: Id, list: usize) -> Id {
	let job = heap.read(module);
	heap.get(evaluation::module_scope(heap, &job))
		.map_or(Id::NONE, |scope| scope.edges[list])
}

fn matches_default(heap: &Heap<'_>, name: Name) -> bool {
	syntax::span_matches(
		heap,
		name.cursor,
		name.offset,
		name.length,
		b"default",
	)
}

fn collect(heap: &mut Heap<'_>, state: &mut Record) -> Result<(), MemoryError> {
	let active = state.edges[ACTIVE];
	let Some(mut entry) = heap.get(active) else {
		state.edges[SEEN_OR_RESULT] = if state.data[CHECK_BINDINGS] >= SEALED {
			Id::NONE
		} else {
			array::allocate(heap, 0)?
		};
		state.edges[ACTIVE] = state.edges[KEYS];
		state.edges[KEYS] = Id::NONE;
		state.data[0] = RESOLVE;
		return Ok(());
	};
	let module = entry.edges[MODULE];
	let cursor = entry.edges[CURSOR];
	if state.edges[WORK] != Id::NONE {
		if insert(heap, state)? {
			entry.edges[CURSOR] = heap.read(cursor).edges[0];
		}
	} else {
		// Only `export *` edges contribute names from another module.
		match (entry.data[0], heap.get(cursor)) {
			(ENTER, Some(seen)) if seen.edges[MODULE] == module => {
				state.edges[ACTIVE] = entry.edges[PARENT];
			}
			(ENTER, Some(seen)) => {
				entry.edges[CURSOR] = seen.edges[PREVIOUS_VISIT];
			}
			(ENTER, None) => {
				entry.edges[PREVIOUS_VISIT] = state.edges[SEEN_OR_RESULT];
				state.edges[SEEN_OR_RESULT] = active;
				entry.edges[CURSOR] =
					scope_head(heap, module, lexical::BINDINGS);
				entry.data[0] = BINDINGS;
			}
			(phase @ (BINDINGS | ALIASES), Some(candidate)) => {
				let name = if phase == BINDINGS {
					linking::binding_export_name(heap, candidate)
				} else {
					Some(Name::from_token(heap.read(candidate.edges[2])))
				};
				if let Some(name) = name.filter(|name| {
					module == state.edges[ROOT] || !matches_default(heap, *name)
				}) {
					let mut key = Record::new(Kind::NamespaceKey);
					key.edges[SOURCE] = name.cursor;
					key.edges[AFTER] = state.edges[KEYS];
					key.data[0] = name.offset;
					key.set_word(4, name.length);
					state.edges[WORK] = heap.allocate(key)?;
				} else {
					entry.edges[CURSOR] = candidate.edges[0];
				}
			}
			(BINDINGS, None) => {
				entry.edges[CURSOR] =
					scope_head(heap, module, lexical::EXPORT_ALIASES);
				entry.data[0] = ALIASES;
			}
			(ALIASES, None) => {
				entry.edges[CURSOR] = heap
					.read(heap.read(module).edges[evaluation::CODE])
					.edges[module::FIRST_IMPORT];
				entry.data[0] = STARS;
			}
			(STARS, Some(import)) => {
				if import.data[module::EXPORT_STAR] != 0 {
					state.edges[ACTIVE] = frame(
						heap,
						import.edges[module::TARGET],
						active,
						state.edges[SEEN_OR_RESULT],
					)?;
				}
				entry.edges[CURSOR] = import.edges[module::NEXT_IMPORT];
			}
			(STARS, None) => state.edges[ACTIVE] = entry.edges[PARENT],
			_ => unreachable!(),
		}
	}
	heap.write(active, entry);
	Ok(())
}

fn name(key: Record) -> Name {
	Name {
		cursor: key.edges[SOURCE],
		offset: key.data[0],
		length: key.word(4),
	}
}

fn insert(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<bool, MemoryError> {
	let work = state.edges[WORK];
	let mut key = heap.read(work);
	let next = key.edges[AFTER];
	if let Some(other) = heap.get(next) {
		let comparison = key.edges[COMPARE];
		if comparison == Id::NONE {
			key.edges[COMPARE] =
				text::compare_names(heap, name(key), name(other))?;
			heap.write(work, key);
			return Ok(false);
		}
		let Some(order) = text::compare_step(heap, comparison) else {
			return Ok(false);
		};
		if order.is_eq() {
			state.edges[WORK] = Id::NONE;
			return Ok(true);
		}
		if order.is_gt() {
			key.edges[BEFORE] = next;
			key.edges[AFTER] = other.edges[NEXT_KEY];
			key.edges[COMPARE] = Id::NONE;
			heap.write(work, key);
			return Ok(false);
		}
	}
	if let Some(mut previous) = heap.get(key.edges[BEFORE]) {
		previous.edges[NEXT_KEY] = work;
		heap.write(key.edges[BEFORE], previous);
	} else {
		state.edges[KEYS] = work;
	}
	key.edges[NEXT_KEY] = next;
	key.edges[BEFORE] = Id::NONE;
	key.edges[AFTER] = Id::NONE;
	key.edges[COMPARE] = Id::NONE;
	heap.write(work, key);
	state.edges[WORK] = Id::NONE;
	Ok(true)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let integrity = state.data[CHECK_BINDINGS];
	if state.data[0] == COLLECT {
		collect(heap, &mut state)?;
	} else {
		let result = state.edges[SEEN_OR_RESULT];
		let Some(key) = heap.get(state.edges[ACTIVE]) else {
			if integrity >= SEALED {
				return Ok(integrity_result(false));
			}
			if state.data[INCLUDE_TAG] != 0 {
				let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
				array::append(heap, result, Some(symbol::operand(tag)))?;
			}
			return Ok(Step::Done(object::from_id(heap, result).unwrap()));
		};
		let work = state.edges[WORK];
		if state.data[0] == BUILD {
			if let text::Build::Done(text) = text::step(heap, work)? {
				array::append(heap, result, Some(text::operand(text)))?;
				state.edges[ACTIVE] = key.edges[NEXT_KEY];
				state.edges[WORK] = Id::NONE;
				state.data[0] = RESOLVE;
			}
		} else if work == Id::NONE {
			// Resolve from the root to filter ambiguous star exports.
			state.edges[WORK] = export_resolution::start(
				heap,
				state.edges[ROOT],
				name(key),
				Id::NONE,
			)?;
		} else {
			use export_resolution::Step::{
				Ambiguous, Found, Missing, Pending, Waiting,
			};
			match export_resolution::step(heap, work)? {
				Pending | Waiting => {}
				Missing | Ambiguous => {
					state.edges[ACTIVE] = key.edges[NEXT_KEY];
					state.edges[WORK] = Id::NONE;
				}
				Found(binding) => {
					if state.data[CHECK_BINDINGS] != 0 {
						match lexical::read_binding(heap, binding) {
							lexical::BindingRead::Uninitialized => {
								return Ok(Step::Uninitialized);
							}
							lexical::BindingRead::Indirect(binding) => {
								export_resolution::follow_binding(
									heap, work, binding,
								);
								return Ok(Step::Pending);
							}
							lexical::BindingRead::Value(_) => {}
						}
					}
					if integrity == FROZEN {
						return Ok(integrity_result(true));
					}
					if integrity == SEALED {
						state.edges[ACTIVE] = key.edges[NEXT_KEY];
						state.edges[WORK] = Id::NONE;
					} else {
						state.edges[WORK] = text::copy_name(heap, name(key))?;
						state.data[0] = BUILD;
					}
				}
			}
		}
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

fn integrity_result(has_export: bool) -> Step {
	let mut result = Record::new(Kind::Operand);
	Value::Boolean(has_export).encode(&mut result);
	Step::Done(result)
}

pub(crate) fn valid(heap: &Heap<'_>, entry: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|value| value.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match entry.kind {
		Kind::NamespaceKeys => {
			is(entry.edges[ROOT], Kind::Evaluation)
				&& entry.data[CHECK_BINDINGS] <= FROZEN
				&& entry.data[INCLUDE_TAG]
					<= u8::from(entry.data[CHECK_BINDINGS] == 0)
				&& match entry.data[0] {
					COLLECT => {
						optional(entry.edges[ACTIVE], Kind::NamespaceKeyFrame)
							&& optional(
								entry.edges[SEEN_OR_RESULT],
								Kind::NamespaceKeyFrame,
							)
							&& optional(entry.edges[KEYS], Kind::NamespaceKey)
							&& optional(entry.edges[WORK], Kind::NamespaceKey)
					}
					RESOLVE | BUILD => {
						optional(entry.edges[ACTIVE], Kind::NamespaceKey)
							&& if entry.data[CHECK_BINDINGS] >= SEALED {
								entry.edges[SEEN_OR_RESULT] == Id::NONE
									&& entry.data[0] == RESOLVE
							} else {
								is(entry.edges[SEEN_OR_RESULT], Kind::Array)
							}
							&& entry.edges[KEYS] == Id::NONE
							&& if entry.data[0] == BUILD {
								is(entry.edges[WORK], Kind::TextBuilder)
							} else {
								optional(
									entry.edges[WORK],
									Kind::ExportResolution,
								)
							}
					}
					_ => false,
				}
		}
		Kind::NamespaceKeyFrame => {
			is(entry.edges[MODULE], Kind::Evaluation)
				&& optional(entry.edges[PARENT], Kind::NamespaceKeyFrame)
				&& optional(
					entry.edges[PREVIOUS_VISIT],
					Kind::NamespaceKeyFrame,
				)
				&& entry.edges[4] == Id::NONE
				&& optional(
					entry.edges[CURSOR],
					match entry.data[0] {
						ENTER => Kind::NamespaceKeyFrame,
						BINDINGS => Kind::Binding,
						ALIASES => Kind::ExportAlias,
						STARS => Kind::Import,
						_ => return false,
					},
				)
		}
		Kind::NamespaceKey => {
			let name = name(entry);
			syntax::valid_cursor(heap, name.cursor, name.offset)
				&& syntax::has_span(heap, name.cursor, name.offset, name.length)
				&& optional(entry.edges[NEXT_KEY], Kind::NamespaceKey)
				&& optional(entry.edges[BEFORE], Kind::NamespaceKey)
				&& optional(entry.edges[AFTER], Kind::NamespaceKey)
				&& optional(entry.edges[COMPARE], Kind::TextCompare)
		}
		_ => unreachable!(),
	}
}
