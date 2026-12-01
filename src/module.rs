use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	Interpreter, MemoryError, SnapshotError, StartError, StepStatus,
	evaluation, syntax,
};

pub(crate) const GRAPH: usize = 3;
pub(crate) const CURRENT: usize = 0;
pub(crate) const PARENTS: usize = 1;
pub(crate) const CACHE: usize = 2;
pub(crate) const FIRST_IMPORT: usize = 3;
const LAST_IMPORT: usize = 4;

pub(crate) const NEXT_IMPORT: usize = 0;
const SPECIFIER: usize = 1;
pub(crate) const TARGET: usize = 2;

const IMPORT_STATE: usize = 0;
const SPEC_OFFSET: usize = 1;
const LOAD_MODE: usize = 2;
const DISPATCHED: usize = 3;
const SPEC_LENGTH: usize = 4;
const SOURCE_POSITION: usize = 8;
const REQUEST_ID: usize = 16;

pub(crate) const NEW: u8 = 0;
pub(crate) const WAITING: u8 = 1;
pub(crate) const LOADED: u8 = 2;
pub(crate) const FAILED: u8 = 3;

/// An identity selected by the module loader after resolving a specifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModuleId(pub u64);

/// An outstanding request for module source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModuleRequestId(pub u64);

/// Indicates why the interpreter is requesting a module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModuleLoadMode {
	Normal,
	Restore,
}

/// A borrowed request to resolve a specifier and retrieve its module.
pub struct ModuleRequest<'view, 'mem> {
	heap: &'view Heap<'mem>,
	record: Record,
	pub id: ModuleRequestId,
	pub referrer: Option<ModuleId>,
	pub mode: ModuleLoadMode,
}

impl ModuleRequest<'_, '_> {
	/// Iterates the UTF-8 contents of the quoted source span.
	pub fn specifier_bytes(&self) -> impl Iterator<Item = u8> + '_ {
		let mut cursor = self.record.edges[SPECIFIER];
		let mut offset = self.record.data[SPEC_OFFSET];
		let mut left = self.record.word(SPEC_LENGTH);
		core::iter::from_fn(move || {
			if left == 0 {
				return None;
			}
			let (byte, next, next_offset) =
				syntax::read_source(self.heap, cursor, offset);
			cursor = next;
			offset = next_offset;
			left -= 1;
			Some(byte)
		})
	}
}

/// Result of submitting a module-loading request to the host.
pub enum ModuleLoad<'source> {
	Ready { id: ModuleId, source: &'source str },
	Pending,
	Failed,
}

/// Host adapter for resolving modules and retrieving source.
pub trait ModuleLoader {
	fn load(&mut self, request: ModuleRequest<'_, '_>) -> ModuleLoad<'_>;
}

/// Failure to deliver a module load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModuleLoadError {
	UnknownRequest,
	Memory(MemoryError),
}

impl From<MemoryError> for ModuleLoadError {
	fn from(error: MemoryError) -> Self {
		Self::Memory(error)
	}
}

impl<'mem> Interpreter<'mem> {
	/// Schedules an identified entry module for loading and evaluation.
	///
	/// An identity that already exists in the module cache keeps its original
	/// source and module state.
	pub fn start_named_module(
		&mut self,
		id: ModuleId,
		source: &str,
	) -> Result<(), StartError> {
		evaluation::start(self, Some(id), source)
	}

	fn pending_import(&self) -> Option<(Id, Record, Record)> {
		let root = self.heap.read(self.root);
		let graph = self.heap.get(root.edges[GRAPH])?;
		let job = self.heap.get(graph.edges[CURRENT])?;
		let id = evaluation::waiting_import(job)?;
		let import = self.heap.get(id)?;
		(state(&import) == WAITING)
			.then(|| (id, import, self.heap.read(job.edges[evaluation::CODE])))
	}

	/// Returns the request that is blocking progress, if any.
	pub fn pending_module_load(&self) -> Option<ModuleRequest<'_, '_>> {
		let (_, record, code) = self.pending_import()?;
		Some(ModuleRequest {
			heap: &self.heap,
			record,
			id: request_id(&record),
			referrer: (code.data[0] != 0).then(|| ModuleId(code.number(8))),
			mode: if record.data[LOAD_MODE] == 0 {
				ModuleLoadMode::Normal
			} else {
				ModuleLoadMode::Restore
			},
		})
	}

	/// Calls the adapter for an undispatched request.
	///
	/// A synchronous result is lodged immediately. If the destination region
	/// is too small, the request stays pending and the host can submit the
	/// result directly after replacing interpreter memory.
	pub fn dispatch_module_load(
		&mut self,
		adapter: &mut impl ModuleLoader,
	) -> Result<bool, ModuleLoadError> {
		let Some((slot, mut record, _)) = self.pending_import() else {
			return Ok(false);
		};
		if record.data[DISPATCHED] != 0 {
			return Ok(false);
		}
		let id = request_id(&record);
		let result = adapter.load(self.pending_module_load().unwrap());
		record.data[DISPATCHED] = 1;
		self.heap.write(slot, record);
		match result {
			ModuleLoad::Ready { id: module, source } => {
				self.provide_module(id, module, source)?
			}
			ModuleLoad::Pending => {}
			ModuleLoad::Failed => self.reject_module(id)?,
		}
		Ok(true)
	}

	/// Delivers a successful result to the import that requested it.
	///
	/// If the identity has already been loaded, the cached module is reused.
	pub fn provide_module(
		&mut self,
		request: ModuleRequestId,
		module: ModuleId,
		source: &str,
	) -> Result<(), ModuleLoadError> {
		let (slot, mut import, _) = self
			.pending_import()
			.filter(|(_, import, _)| request_id(import) == request)
			.ok_or(ModuleLoadError::UnknownRequest)?;
		let graph_id = self.heap.read(self.root).edges[GRAPH];
		let mut graph = self.heap.read(graph_id);
		let job = if let Some(job) = cached(&self.heap, graph, module) {
			job
		} else {
			let source = syntax::store_source(&mut self.heap, source, 4)?;
			let job =
				evaluation::allocate_job(&mut self.heap, source, Some(module))?;
			cache(&mut self.heap, &mut graph, module, job)?;
			self.heap.write(graph_id, graph);
			job
		};
		import.edges[TARGET] = job;
		import.data[IMPORT_STATE] = LOADED;
		self.heap.write(slot, import);
		Ok(())
	}

	/// Delivers a load error for the corresponding waiting import.
	pub fn reject_module(
		&mut self,
		request: ModuleRequestId,
	) -> Result<(), ModuleLoadError> {
		let (slot, mut import, _) = self
			.pending_import()
			.filter(|(_, import, _)| request_id(import) == request)
			.ok_or(ModuleLoadError::UnknownRequest)?;
		import.data[IMPORT_STATE] = FAILED;
		self.heap.write(slot, import);
		Ok(())
	}

	/// Restores an interpreter and reissues its outstanding module request.
	pub fn restore_with_loader(
		memory: &'mem mut [u8],
		snapshot: &[u8],
		adapter: &mut impl ModuleLoader,
	) -> Result<Self, SnapshotError> {
		let mut interpreter = Self::restore(memory, snapshot)?;
		match interpreter.dispatch_module_load(adapter) {
			Ok(_) | Err(ModuleLoadError::Memory(MemoryError::Exhausted)) => {}
			Err(ModuleLoadError::Memory(error)) => {
				return Err(SnapshotError::Memory(error));
			}
			Err(ModuleLoadError::UnknownRequest) => unreachable!(),
		}
		Ok(interpreter)
	}
}

pub(crate) fn add_import(
	heap: &mut Heap<'_>,
	owner: Id,
	token: Record,
) -> Result<(), MemoryError> {
	let mut code = heap.read(owner);
	let mut import = Record::new(Kind::Import);
	let (_, cursor, offset) =
		syntax::read_source(heap, token.edges[1], token.data[2]);
	import.edges[SPECIFIER] = cursor;
	import.data[SPEC_OFFSET] = offset;
	import.set_word(SPEC_LENGTH, token.word(8) - 2);
	import.set_word(SOURCE_POSITION, token.word(4));
	let id = heap.allocate(import)?;
	if code.edges[LAST_IMPORT] == Id::NONE {
		code.edges[FIRST_IMPORT] = id;
	} else {
		let previous = code.edges[LAST_IMPORT];
		let mut record = heap.read(previous);
		record.edges[NEXT_IMPORT] = id;
		heap.write(previous, record);
	}
	code.edges[LAST_IMPORT] = id;
	heap.write(owner, code);
	Ok(())
}

pub(crate) fn cached(
	heap: &Heap<'_>,
	graph: Record,
	id: ModuleId,
) -> Option<Id> {
	let mut next = graph.edges[CACHE];
	while let Some(module) = heap.get(next) {
		if module.number(0) == id.0 {
			return Some(module.edges[1]);
		}
		next = module.edges[0];
	}
	None
}

pub(crate) fn cache(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	id: ModuleId,
	job: Id,
) -> Result<(), MemoryError> {
	let mut module = Record::new(Kind::Module);
	module.edges[0] = graph.edges[CACHE];
	module.edges[1] = job;
	module.set_number(0, id.0);
	graph.edges[CACHE] = heap.allocate(module)?;
	Ok(())
}

pub(crate) fn push(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	child: Id,
) -> Result<(), MemoryError> {
	let mut frame = Record::new(Kind::ModuleParent);
	frame.edges[0] = graph.edges[PARENTS];
	frame.edges[1] = graph.edges[CURRENT];
	graph.edges[PARENTS] = heap.allocate(frame)?;
	graph.edges[CURRENT] = child;
	Ok(())
}

pub(crate) fn pop(heap: &Heap<'_>, graph: &mut Record) -> Option<Id> {
	let frame = heap.get(graph.edges[PARENTS])?;
	graph.edges[PARENTS] = frame.edges[0];
	graph.edges[CURRENT] = frame.edges[1];
	Some(frame.edges[1])
}

pub(crate) fn issue(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	id: Id,
	mut import: Record,
) {
	let serial = graph.number(0) + 1;
	graph.set_number(0, serial);
	import.set_number(REQUEST_ID, serial);
	import.data[IMPORT_STATE] = WAITING;
	heap.write(id, import);
}

pub(crate) fn state(import: &Record) -> u8 {
	import.data[IMPORT_STATE]
}

fn request_id(import: &Record) -> ModuleRequestId {
	ModuleRequestId(import.number(REQUEST_ID))
}

pub(crate) fn waiting(import: &Record) -> Option<StepStatus> {
	(state(import) == WAITING)
		.then(|| StepStatus::WaitingForModule(request_id(import)))
}

pub(crate) fn failure_offset(import: &Record) -> u32 {
	import.word(SOURCE_POSITION)
}

pub(crate) fn reissue(heap: &mut Heap<'_>, id: Id, mut import: Record) {
	if state(&import) == WAITING {
		import.data[LOAD_MODE] = 1;
		import.data[DISPATCHED] = 0;
		heap.write(id, import);
	}
}

pub(crate) fn valid_graph(heap: &Heap<'_>, graph: Record, entry: Id) -> bool {
	let mut next = graph.edges[CACHE];
	for _ in 0..heap.end() {
		if next == Id::NONE {
			break;
		}
		let module = heap.read(next);
		if module.kind != Kind::Module {
			return false;
		}
		next = module.edges[0];
	}
	if next != Id::NONE {
		return false;
	}

	let mut job = graph.edges[CURRENT];
	next = graph.edges[PARENTS];
	for _ in 0..heap.end() {
		if next == Id::NONE {
			return job == entry;
		}
		let parent = heap.read(next);
		if parent.kind != Kind::ModuleParent {
			return false;
		}
		next = parent.edges[0];
		job = parent.edges[1];
	}
	false
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|slot| slot.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::ModuleGraph => {
			is(record.edges[CURRENT], Kind::Evaluation)
				&& optional(record.edges[PARENTS], Kind::ModuleParent)
				&& optional(record.edges[CACHE], Kind::Module)
		}
		Kind::Module => {
			optional(record.edges[0], Kind::Module)
				&& is(record.edges[1], Kind::Evaluation)
		}
		Kind::ModuleParent => {
			optional(record.edges[0], Kind::ModuleParent)
				&& is(record.edges[1], Kind::Evaluation)
		}
		Kind::Import => {
			state(&record) <= FAILED
				&& record.data[LOAD_MODE] <= 1
				&& record.data[DISPATCHED] <= 1
				&& optional(record.edges[NEXT_IMPORT], Kind::Import)
				&& record.edges[SPECIFIER] != Id::NONE
				&& syntax::valid_cursor(
					heap,
					record.edges[SPECIFIER],
					record.data[SPEC_OFFSET],
				)
				&& syntax::has_span(
					heap,
					record.edges[SPECIFIER],
					record.data[SPEC_OFFSET],
					record.word(SPEC_LENGTH),
				)
				&& if state(&record) == LOADED {
					is(record.edges[TARGET], Kind::Evaluation)
				} else {
					record.edges[TARGET] == Id::NONE
				}
		}
		_ => unreachable!(),
	}
}
