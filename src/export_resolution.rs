use crate::heap::{Heap, Id, Kind, Record};
use crate::linking::{self, Name, SearchStep};
use crate::{MemoryError, evaluation, lexical, module, syntax, text};

const ACTIVE: usize = 0;
const VISITS: usize = 1;
const RESULT: usize = 2;
const WAITING_IMPORT: usize = 3;
const IMPORT_NAME: usize = 4;

const SEARCHING: u8 = 0;
const MISSING: u8 = 1;
const FOUND: u8 = 2;
const AMBIGUOUS: u8 = 3;

const PARENT: usize = 0;
const MODULE: usize = 1;
const SEARCH: usize = 2;
const CURSOR: usize = 3;
const SAVED: usize = 4;

const ENTER: u8 = 0;
const EXPLICIT: u8 = 1;
const INDIRECT: u8 = 2;
const STARS: u8 = 3;

pub(crate) enum Step {
	Pending,
	Waiting,
	Missing,
	Found(Id),
	Ambiguous,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	module: Id,
	name: Name,
	import_name: Id,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut resolution = Record::new(Kind::ExportResolution);
	resolution.edges[ACTIVE] = frame(heap, module, name, Id::NONE, Id::NONE)?;
	resolution.edges[IMPORT_NAME] = import_name;
	heap.allocate(resolution)
}

fn frame(
	heap: &mut Heap<'_>,
	module: Id,
	name: Name,
	parent: Id,
	visits: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let job = heap.read(module);
	let environment = evaluation::module_scope(heap, &job);
	let mut frame = Record::new(Kind::ExportFrame);
	frame.edges[PARENT] = parent;
	frame.edges[MODULE] = module;
	frame.edges[SEARCH] = linking::prepare_property(heap, environment, name)?;
	frame.edges[CURSOR] = visits;
	heap.allocate(frame)
}

pub(crate) fn import_name(heap: &Heap<'_>, resolution: Id) -> Id {
	heap.read(resolution).edges[IMPORT_NAME]
}

pub(crate) fn follow_binding(heap: &mut Heap<'_>, resolution: Id, binding: Id) {
	let mut state = heap.read(resolution);
	state.edges[RESULT] = binding;
	heap.write(resolution, state);
}

pub(crate) fn blocked(heap: &Heap<'_>, resolution: Record) -> bool {
	let Some(import) = heap.get(resolution.edges[WAITING_IMPORT]) else {
		return false;
	};
	match module::state(&import) {
		module::LOADED => {
			evaluation::discovering(heap.read(import.edges[module::TARGET]))
		}
		module::FAILED => false,
		_ => true,
	}
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut resolution = heap.read(id);
	if blocked(heap, resolution) {
		return Ok(Step::Waiting);
	}
	resolution.edges[WAITING_IMPORT] = Id::NONE;
	let active = resolution.edges[ACTIVE];
	let Some(mut current) = heap.get(active) else {
		return Ok(match resolution.data[0] {
			MISSING => Step::Missing,
			FOUND => Step::Found(resolution.edges[RESULT]),
			AMBIGUOUS => Step::Ambiguous,
			_ => unreachable!(),
		});
	};
	if resolution.data[0] != SEARCHING {
		deliver(heap, active, current, &mut resolution);
	} else {
		let name = linking::search_name(heap.read(current.edges[SEARCH]));
		match current.data[0] {
			ENTER => enter(heap, active, current, name, &mut resolution)?,
			EXPLICIT => {
				let job = heap.read(current.edges[MODULE]);
				let environment = evaluation::module_scope(heap, &job);
				match linking::search_step(
					heap,
					current.edges[SEARCH],
					environment,
				) {
					SearchStep::Pending => {}
					SearchStep::Missing => {
						if syntax::span_matches(
							heap,
							name.cursor,
							name.offset,
							name.length,
							b"default",
						) {
							finish(&mut resolution, current, MISSING, Id::NONE);
						} else {
							current.data[0] = STARS;
							current.edges[CURSOR] = heap
								.read(job.edges[evaluation::CODE])
								.edges[module::FIRST_IMPORT];
							heap.write(active, current);
						}
					}
					SearchStep::Found(binding) => {
						let declaration = definition(heap, binding);
						if declaration.data[0] & lexical::IMPORTED != 0
							&& declaration.edges[3] != Id::NONE
						{
							if descend(
								heap,
								active,
								declaration.edges[2],
								Name::imported(declaration),
								&mut resolution,
							)? {
								current.data[0] = INDIRECT;
								heap.write(active, current);
							}
						} else {
							finish(&mut resolution, current, FOUND, binding);
						}
					}
				}
			}
			STARS => {
				let import_id = current.edges[CURSOR];
				if let Some(import) = heap.get(import_id) {
					if import.data[module::EXPORT_STAR] == 0
						|| descend(
							heap,
							active,
							import_id,
							name,
							&mut resolution,
						)? {
						current.edges[CURSOR] =
							import.edges[module::NEXT_IMPORT];
						heap.write(active, current);
					}
				} else {
					let winner = current.edges[SAVED];
					finish(
						&mut resolution,
						current,
						if winner == Id::NONE { MISSING } else { FOUND },
						winner,
					);
				}
			}
			_ => unreachable!(),
		}
	}
	heap.write(id, resolution);
	Ok(Step::Pending)
}

fn enter(
	heap: &mut Heap<'_>,
	active: Id,
	mut current: Record,
	name: Name,
	resolution: &mut Record,
) -> Result<(), MemoryError> {
	if let Some(visit) = heap.get(current.edges[CURSOR]) {
		let previous = heap.read(visit.edges[1]);
		if previous.edges[MODULE] == current.edges[MODULE] {
			let other = linking::search_name(heap.read(previous.edges[SEARCH]));
			if name.length == other.length {
				if name.cursor == other.cursor && name.offset == other.offset {
					finish(resolution, current, MISSING, Id::NONE);
					return Ok(());
				}
				if current.edges[SAVED] == Id::NONE {
					current.edges[SAVED] =
						text::compare_names(heap, name, other)?;
					heap.write(active, current);
					return Ok(());
				}
				match text::compare_step(heap, current.edges[SAVED]) {
					None => return Ok(()),
					Some(order) if order.is_eq() => {
						finish(resolution, current, MISSING, Id::NONE);
						return Ok(());
					}
					Some(_) => {}
				}
			}
		}
		current.edges[CURSOR] = visit.edges[0];
		current.edges[SAVED] = Id::NONE;
	} else {
		let mut visit = Record::new(Kind::ExportVisit);
		visit.edges[0] = resolution.edges[VISITS];
		visit.edges[1] = active;
		resolution.edges[VISITS] = heap.allocate(visit)?;
		current.data[0] = EXPLICIT;
	}
	heap.write(active, current);
	Ok(())
}

fn descend(
	heap: &mut Heap<'_>,
	active: Id,
	import_id: Id,
	name: Name,
	resolution: &mut Record,
) -> Result<bool, MemoryError> {
	let import = heap.read(import_id);
	let target = import.edges[module::TARGET];
	if module::state(&import) == module::FAILED {
		resolution.data[0] = MISSING;
		resolution.edges[RESULT] = Id::NONE;
		return Ok(true);
	}
	if module::state(&import) != module::LOADED
		|| evaluation::discovering(heap.read(target))
	{
		resolution.edges[WAITING_IMPORT] = import_id;
		return Ok(false);
	}
	resolution.edges[ACTIVE] =
		frame(heap, target, name, active, resolution.edges[VISITS])?;
	Ok(true)
}

fn finish(resolution: &mut Record, current: Record, outcome: u8, result: Id) {
	resolution.edges[ACTIVE] = current.edges[PARENT];
	resolution.edges[RESULT] = result;
	resolution.data[0] = outcome;
}

fn deliver(
	heap: &mut Heap<'_>,
	active: Id,
	mut parent: Record,
	resolution: &mut Record,
) {
	let outcome = resolution.data[0];
	let result = resolution.edges[RESULT];
	if parent.data[0] == INDIRECT || outcome == AMBIGUOUS {
		finish(resolution, parent, outcome, result);
		return;
	}
	let previous = parent.edges[SAVED];
	if outcome == FOUND {
		if previous != Id::NONE && !same_binding(heap, previous, result) {
			finish(resolution, parent, AMBIGUOUS, Id::NONE);
			return;
		}
		parent.edges[SAVED] = result;
		heap.write(active, parent);
	}
	resolution.data[0] = SEARCHING;
	resolution.edges[RESULT] = Id::NONE;
}

fn definition(heap: &Heap<'_>, binding: Id) -> Record {
	heap.read(heap.read(binding).edges[lexical::DEFINITION])
}

fn same_binding(heap: &Heap<'_>, left: Id, right: Id) -> bool {
	if left == right {
		return true;
	}
	let namespace_target = |binding| {
		let declaration = definition(heap, binding);
		(declaration.data[lexical::HIDDEN_EXPORT] != 0
			&& declaration.edges[3] == Id::NONE)
			.then(|| heap.read(declaration.edges[2]).edges[module::TARGET])
			.filter(|&target| target != Id::NONE)
	};
	namespace_target(left)
		.is_some_and(|target| namespace_target(right) == Some(target))
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::ExportResolution => {
			record.data[0] <= AMBIGUOUS
				&& (record.data[0] != SEARCHING
					|| record.edges[ACTIVE] != Id::NONE)
				&& optional(record.edges[ACTIVE], Kind::ExportFrame)
				&& optional(record.edges[VISITS], Kind::ExportVisit)
				&& if record.data[0] == FOUND {
					is(record.edges[RESULT], Kind::Binding)
				} else {
					record.edges[RESULT] == Id::NONE
				}
				&& optional(record.edges[WAITING_IMPORT], Kind::Import)
				&& optional(record.edges[IMPORT_NAME], Kind::ImportName)
		}
		Kind::ExportFrame => {
			optional(record.edges[PARENT], Kind::ExportFrame)
				&& is(record.edges[MODULE], Kind::Evaluation)
				&& is(record.edges[SEARCH], Kind::ExportSearch)
				&& match record.data[0] {
					ENTER => {
						optional(record.edges[CURSOR], Kind::ExportVisit)
							&& optional(record.edges[SAVED], Kind::TextCompare)
					}
					EXPLICIT | INDIRECT => {
						record.edges[CURSOR] == Id::NONE
							&& record.edges[SAVED] == Id::NONE
					}
					STARS => {
						optional(record.edges[CURSOR], Kind::Import)
							&& optional(record.edges[SAVED], Kind::Binding)
					}
					_ => false,
				}
		}
		Kind::ExportVisit => {
			optional(record.edges[0], Kind::ExportVisit)
				&& is(record.edges[1], Kind::ExportFrame)
		}
		_ => unreachable!(),
	}
}
