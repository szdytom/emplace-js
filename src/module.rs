use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	HostValue, Interpreter, MemoryError, ObjectError, SnapshotError,
	StartError, StepStatus, Value, evaluation, export_resolution, intrinsic,
	lexical, object, promise, syntax, text, thenable,
};

pub(crate) const GRAPH: usize = 3;
pub(crate) const ACTIVE_TASK: usize = 0;
const PARKED_HEAD: usize = 1;
const PARKED_TAIL: usize = 4;

pub(crate) const CURRENT: usize = 0;
pub(crate) const PARENTS: usize = 1;
pub(crate) const TASK_IMPORT: usize = 2;
const NEXT_TASK: usize = 3;
pub(crate) const KEPT_OBJECTS: usize = 4;
pub(crate) const EVALUATION_TASK: u8 = 0;
const CLEANUP_TASK: u8 = 1;
pub(crate) const REACTION_TASK: u8 = 2;
pub(crate) const ASYNC_TASK: u8 = 3;
pub(crate) const DETACHED_EVALUATION: u8 = 4;

const PARKED_COUNT: usize = 8;
const CHECKED: usize = 12;
pub(crate) const RECOVERY: usize = 16;
pub(crate) const EVALUATION_REVISION: usize = 24;
pub(crate) const CACHE: usize = 2;
const QUEUES: usize = 3;
const PENDING: usize = 0;
const READY: usize = 2;
pub(crate) const SUBSCRIBERS: usize = 2;
pub(crate) const FIRST_IMPORT: usize = 3;
const LAST_IMPORT: usize = 4;
pub(crate) const IMPORT_META: usize = 4;
const ATTRIBUTE_SPECIFIER: usize = 0;
pub(crate) const FIRST_ATTRIBUTE: usize = 1;
const LAST_ATTRIBUTE: usize = 2;
pub(crate) const NEXT_ATTRIBUTE: usize = 0;
pub(crate) const ATTRIBUTE_KEY: usize = 1;
pub(crate) const ATTRIBUTE_VALUE: usize = 2;

pub(crate) const NEXT_IMPORT: usize = 0;
const THENABLE_LOOKUP: usize = 0;
const SPECIFIER: usize = 1;
pub(crate) const TARGET: usize = 2;
const REFERRER: usize = 3;
const PROMISE: usize = 4;
pub(crate) const IMPORT_NAMES: usize = 4;
const DYNAMIC: usize = 24;
pub(crate) const EVALUATION_BACK_EDGE: usize = 25;
pub(crate) const EXPORT_STAR: usize = 26;

const IMPORT_STATE: usize = 0;
const UNSUPPORTED_ATTRIBUTES: usize = 1;
const LOAD_MODE: usize = 2;
const DISPATCHED: usize = 3;
const SOURCE_POSITION: usize = 8;
const REQUEST_ID: usize = 16;

pub(crate) const NEW: u8 = 0;
pub(crate) const WAITING: u8 = 1;
pub(crate) const LOADED: u8 = 2;
pub(crate) const FAILED: u8 = 3;
const PREPARING: u8 = 4;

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

/// A borrowed string key and value from an import request.
pub struct ModuleAttribute<'view, 'mem> {
	heap: &'view Heap<'mem>,
	record: Record,
}

impl ModuleAttribute<'_, '_> {
	/// Iterates the exact UTF-16 code units of this attribute's key.
	pub fn key_utf16(&self) -> impl Iterator<Item = u16> + '_ {
		text::units(self.heap, self.heap.read(self.record.edges[ATTRIBUTE_KEY]))
	}

	/// Iterates the exact UTF-16 code units of this attribute's value.
	pub fn value_utf16(&self) -> impl Iterator<Item = u16> + '_ {
		text::units(
			self.heap,
			self.heap.read(self.record.edges[ATTRIBUTE_VALUE]),
		)
	}
}

impl ModuleRequest<'_, '_> {
	/// Iterates the decoded specifier as UTF-8, replacing lone surrogates.
	pub fn specifier_bytes(&self) -> impl Iterator<Item = u8> + '_ {
		core::char::decode_utf16(self.specifier_utf16()).flat_map(|character| {
			let mut bytes = [0; 4];
			let width = character
				.unwrap_or(core::char::REPLACEMENT_CHARACTER)
				.encode_utf8(&mut bytes)
				.len();
			bytes.into_iter().take(width)
		})
	}

	/// Iterates the exact ECMAScript UTF-16 code units of the specifier.
	pub fn specifier_utf16(&self) -> impl Iterator<Item = u16> + '_ {
		let payload = self.heap.read(self.record.edges[SPECIFIER]);
		let specifier = if payload.kind == Kind::ImportAttributes {
			self.heap.read(payload.edges[ATTRIBUTE_SPECIFIER])
		} else {
			payload
		};
		text::units(self.heap, specifier)
	}

	/// Iterates the decoded import attributes.
	///
	/// Static attributes use source order. Dynamic attributes use UTF-16 key order.
	pub fn attributes(&self) -> impl Iterator<Item = ModuleAttribute<'_, '_>> {
		let payload = self.heap.read(self.record.edges[SPECIFIER]);
		let mut next = if payload.kind == Kind::ImportAttributes {
			payload.edges[FIRST_ATTRIBUTE]
		} else {
			Id::NONE
		};
		core::iter::from_fn(move || {
			let record = self.heap.get(next)?;
			next = record.edges[NEXT_ATTRIBUTE];
			Some(ModuleAttribute {
				heap: self.heap,
				record,
			})
		})
	}
}

/// Result of submitting a module-loading request to the host.
pub enum ModuleLoad<'source> {
	Ready {
		id: ModuleId,
		source: &'source str,
	},
	/// Supplies JSON text as a module whose only export is `default`.
	ReadyJson {
		id: ModuleId,
		source: &'source str,
	},
	Pending,
	Failed,
}

/// Host adapter for resolving modules and retrieving source.
pub trait ModuleLoader {
	/// Reports whether the host supports this UTF-16 import attribute key.
	///
	/// Keep the supported keys consistent across requests and after restoration.
	fn supports_import_attribute(
		&self,
		_key: &mut dyn Iterator<Item = u16>,
	) -> bool {
		false
	}

	fn load(&mut self, request: ModuleRequest<'_, '_>) -> ModuleLoad<'_>;
}

/// Failure to deliver a module load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModuleLoadError {
	UnknownRequest,
	Memory(MemoryError),
}

/// Failure to access a stored module export from Rust.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportError {
	Uninitialized,
	UnsupportedValue,
	Object(ObjectError),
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
		evaluation::start(self, Some(id), source, Id::NONE)
	}

	/// Iterates outstanding module load requests in the order they were issued.
	pub fn pending_module_loads(
		&self,
	) -> impl Iterator<Item = ModuleRequest<'_, '_>> {
		self.pending_nodes()
			.map(|(_, _, import)| module_request(&self.heap, import))
	}

	/// Returns the oldest outstanding module load request, if any.
	pub fn pending_module_load(&self) -> Option<ModuleRequest<'_, '_>> {
		self.pending_module_loads().next()
	}

	/// Reads an export and retains it if it is a JavaScript object.
	///
	/// An absent module identity or export returns `Ok(None)`. Release a
	/// returned object handle when the host has finished using it.
	pub fn module_export(
		&mut self,
		module: ModuleId,
		name: &str,
	) -> Result<Option<HostValue>, ExportError> {
		let graph_id = self.heap.read(self.root).edges[GRAPH];
		let Some(job_id) = self
			.heap
			.get(graph_id)
			.and_then(|graph| cached(&self.heap, graph, module))
		else {
			return Ok(None);
		};
		let job = self.heap.read(job_id);
		let scope = evaluation::module_scope(&self.heap, &job);
		if name.chars().any(|character| character.len_utf16() == 2) {
			return self.read_resolved_export(job_id, name);
		}
		if let Some(binding) = explicit_export(&self.heap, scope, name) {
			return self.read_export(binding);
		}
		let code = self.heap.read(job.edges[evaluation::CODE]);
		let mut next = code.edges[FIRST_IMPORT];
		while let Some(import) = self.heap.get(next) {
			if import.data[EXPORT_STAR] != 0 && name != "default" {
				return self.read_resolved_export(job_id, name);
			}
			next = import.edges[NEXT_IMPORT];
		}
		Ok(None)
	}

	fn read_resolved_export(
		&mut self,
		job: Id,
		name: &str,
	) -> Result<Option<HostValue>, ExportError> {
		let cursor = syntax::store_source(&mut self.heap, name, 3)
			.map_err(ExportError::Memory)?;
		let mut span = crate::linking::Name {
			cursor,
			offset: 0,
			length: name.len() as u32,
		};
		if name.chars().any(|character| character.len_utf16() == 2) {
			let builder = text::copy_name(&mut self.heap, span)
				.map_err(ExportError::Memory)?;
			loop {
				if let text::Build::Done(text_id) =
					text::step(&mut self.heap, builder)
						.map_err(ExportError::Memory)?
				{
					span = crate::linking::Name::from_text(
						&self.heap,
						text::operand(text_id),
					)
					.unwrap();
					break;
				}
			}
		}
		let resolution =
			export_resolution::start(&mut self.heap, job, span, Id::NONE)
				.map_err(ExportError::Memory)?;
		loop {
			match export_resolution::step(&mut self.heap, resolution)
				.map_err(ExportError::Memory)?
			{
				export_resolution::Step::Found(binding) => {
					return self.read_export(binding);
				}
				export_resolution::Step::Missing
				| export_resolution::Step::Ambiguous => return Ok(None),
				export_resolution::Step::Waiting => {
					return Err(ExportError::Uninitialized);
				}
				export_resolution::Step::Pending => {}
			}
		}
	}

	fn read_export(
		&mut self,
		mut binding: Id,
	) -> Result<Option<HostValue>, ExportError> {
		for _ in 0..self.heap.end() {
			if binding == Id::NONE {
				break;
			}
			match lexical::read_binding(&self.heap, binding) {
				lexical::BindingRead::Indirect(target) => binding = target,
				lexical::BindingRead::Uninitialized => break,
				lexical::BindingRead::Value(operand) => {
					let operand = crate::intrinsic::materialize_method_owner(
						&mut self.heap,
						operand,
					)
					.map_err(ExportError::Memory)?;
					if let Some(object) = object::operand_id(operand) {
						return self
							.retain(object)
							.map(HostValue::Object)
							.map(Some)
							.map_err(ExportError::Object);
					}
					return if operand.data[0] == intrinsic::PRIMITIVE {
						Ok(Value::decode(&operand).map(HostValue::Primitive))
					} else {
						Err(ExportError::UnsupportedValue)
					};
				}
			}
		}
		Err(ExportError::Uninitialized)
	}

	fn pending_nodes(&self) -> impl Iterator<Item = (Id, Id, Record)> {
		let root = self.heap.read(self.root);
		let mut cursor = self
			.heap
			.get(root.edges[GRAPH])
			.and_then(|graph| self.heap.get(graph.edges[QUEUES]))
			.map_or(Id::NONE, |queue| queue.edges[PENDING]);
		core::iter::from_fn(move || {
			let id = cursor;
			let node = self.heap.get(id)?;
			cursor = node.edges[0];
			let import = node.edges[1];
			Some((id, import, self.heap.read(import)))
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
		let Some((_, slot, mut record)) = self
			.pending_nodes()
			.find(|(_, _, import)| import.data[DISPATCHED] == 0)
		else {
			return Ok(false);
		};
		let id = request_id(&record);
		let request = module_request(&self.heap, record);
		let unsupported = request.attributes().any(|attribute| {
			!adapter.supports_import_attribute(&mut attribute.key_utf16())
		});
		if unsupported {
			self.reject_module_attributes(id)?;
			return Ok(true);
		}
		let result = adapter.load(request);
		record.data[DISPATCHED] = 1;
		self.heap.write(slot, record);
		match result {
			ModuleLoad::Ready { id: module, source } => {
				self.provide_module(id, module, source)?
			}
			ModuleLoad::ReadyJson { id: module, source } => {
				self.provide_json_module(id, module, source)?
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
		self.provide_module_source(request, module, source, false)
	}

	/// Delivers JSON text as the source of a module with one default export.
	pub fn provide_json_module(
		&mut self,
		request: ModuleRequestId,
		module: ModuleId,
		source: &str,
	) -> Result<(), ModuleLoadError> {
		self.provide_module_source(request, module, source, true)
	}

	fn provide_module_source(
		&mut self,
		request: ModuleRequestId,
		module: ModuleId,
		source: &str,
		json: bool,
	) -> Result<(), ModuleLoadError> {
		let (node, _, mut import) = self
			.pending_nodes()
			.find(|(_, _, import)| request_id(import) == request)
			.ok_or(ModuleLoadError::UnknownRequest)?;
		let graph_id = self.heap.read(self.root).edges[GRAPH];
		let mut graph = self.heap.read(graph_id);
		let job = if let Some(job) = cached(&self.heap, graph, module) {
			job
		} else {
			let source = syntax::store_source(&mut self.heap, source, 4)?;
			let job = evaluation::allocate_job(
				&mut self.heap,
				source,
				Some(module),
				json,
			)?;
			cache(&mut self.heap, &mut graph, module, job)?;
			job
		};
		import.edges[TARGET] = job;
		import.data[IMPORT_STATE] = LOADED;
		reset_scan(&mut graph);
		self.heap.write(graph_id, graph);
		accept_response(&mut self.heap, graph, node, import);
		Ok(())
	}

	/// Delivers a load error for the corresponding waiting import.
	pub fn reject_module(
		&mut self,
		request: ModuleRequestId,
	) -> Result<(), ModuleLoadError> {
		self.reject_module_with_reason(request, false)
	}

	/// Rejects a request because one of its import attribute keys is unsupported.
	pub fn reject_module_attributes(
		&mut self,
		request: ModuleRequestId,
	) -> Result<(), ModuleLoadError> {
		self.reject_module_with_reason(request, true)
	}

	fn reject_module_with_reason(
		&mut self,
		request: ModuleRequestId,
		unsupported_attributes: bool,
	) -> Result<(), ModuleLoadError> {
		let (node, _, mut import) = self
			.pending_nodes()
			.find(|(_, _, import)| request_id(import) == request)
			.ok_or(ModuleLoadError::UnknownRequest)?;
		let graph_id = self.heap.read(self.root).edges[GRAPH];
		let mut graph = self.heap.read(graph_id);
		reset_scan(&mut graph);
		self.heap.write(graph_id, graph);
		import.data[IMPORT_STATE] = FAILED;
		import.data[UNSUPPORTED_ATTRIBUTES] = u8::from(unsupported_attributes);
		accept_response(&mut self.heap, graph, node, import);
		Ok(())
	}

	/// Restores an interpreter and reissues its outstanding module request.
	pub fn restore_with_loader(
		memory: &'mem mut [u8],
		snapshot: &[u8],
		adapter: &mut impl ModuleLoader,
	) -> Result<Self, SnapshotError> {
		let mut interpreter = Self::restore(memory, snapshot)?;
		loop {
			match interpreter.dispatch_module_load(adapter) {
				Ok(false) => break,
				Ok(true)
				| Err(ModuleLoadError::Memory(MemoryError::Exhausted)) => {}
				Err(ModuleLoadError::Memory(error)) => {
					return Err(SnapshotError::Memory(error));
				}
				Err(ModuleLoadError::UnknownRequest) => unreachable!(),
			}
		}
		Ok(interpreter)
	}
}

fn explicit_export(heap: &Heap<'_>, scope: Id, name: &str) -> Option<Id> {
	let environment = heap.get(scope)?;
	let mut next = environment.edges[lexical::BINDINGS];
	while let Some(binding) = heap.get(next) {
		let definition = heap.read(binding.edges[lexical::DEFINITION]);
		if definition.data[0] & lexical::EXPORTED != 0
			&& syntax::span_matches(
				heap,
				definition.edges[1],
				definition.data[1],
				definition.word(4),
				name.as_bytes(),
			) {
			return Some(next);
		}
		next = binding.edges[0];
	}
	let mut next = environment.edges[lexical::EXPORT_ALIASES];
	while let Some(alias) = heap.get(next) {
		let token = heap.read(alias.edges[2]);
		if syntax::matches_text(heap, token, name.as_bytes()) {
			return Some(alias.edges[3]);
		}
		next = alias.edges[0];
	}
	None
}

fn module_request<'view, 'mem>(
	heap: &'view Heap<'mem>,
	record: Record,
) -> ModuleRequest<'view, 'mem> {
	let code = heap.read(record.edges[REFERRER]);
	ModuleRequest {
		heap,
		record,
		id: request_id(&record),
		referrer: (code.data[0] != 0).then(|| ModuleId(code.number(8))),
		mode: if record.data[LOAD_MODE] == 0 {
			ModuleLoadMode::Normal
		} else {
			ModuleLoadMode::Restore
		},
	}
}

fn enqueue(heap: &mut Heap<'_>, queues: &mut Record, head: usize, id: Id) {
	let mut node = heap.read(id);
	node.edges[0] = Id::NONE;
	heap.write(id, node);
	if let Some(mut tail) = heap.get(queues.edges[head + 1]) {
		tail.edges[0] = id;
		heap.write(queues.edges[head + 1], tail);
	} else {
		queues.edges[head] = id;
	}
	queues.edges[head + 1] = id;
}

fn accept_response(heap: &mut Heap<'_>, graph: Record, id: Id, import: Record) {
	let queue_id = graph.edges[QUEUES];
	let mut queues = heap.read(queue_id);
	let node = heap.read(id);
	heap.write(node.edges[1], import);

	if queues.edges[PENDING] == id {
		queues.edges[PENDING] = node.edges[0];
		if node.edges[0] == Id::NONE {
			queues.edges[PENDING + 1] = Id::NONE;
		}
	} else {
		let mut predecessor = queues.edges[PENDING];
		loop {
			let mut previous = heap.read(predecessor);
			if previous.edges[0] == id {
				previous.edges[0] = node.edges[0];
				heap.write(predecessor, previous);
				if node.edges[0] == Id::NONE {
					queues.edges[PENDING + 1] = predecessor;
				}
				break;
			}
			predecessor = previous.edges[0];
		}
	}
	if import.data[DYNAMIC] != 0 {
		enqueue(heap, &mut queues, READY, id);
	}
	heap.write(queue_id, queues);
}

fn import_record(owner: Id, specifier: Id, position: u32) -> Record {
	let mut import = Record::new(Kind::Import);
	import.edges[SPECIFIER] = specifier;
	import.edges[REFERRER] = owner;
	import.set_word(SOURCE_POSITION, position);
	import
}

pub(crate) fn import_meta(
	heap: &mut Heap<'_>,
	owner: Id,
	rest: Id,
) -> Result<Id, MemoryError> {
	let entry = heap.read(owner).edges[1];
	let mut root = heap.read(entry);
	let mut meta = root.edges[IMPORT_META];
	if meta == Id::NONE {
		heap.require(2)?;
		meta = object::with_prototype(heap, Id::NONE)?;
		root.edges[IMPORT_META] = meta;
		heap.write(entry, root);
	}
	let mut operand = object::ordinary(meta);
	operand.edges[0] = rest;
	heap.allocate(operand)
}

pub(crate) fn dynamic_import(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	instruction: Record,
	slot: Id,
) -> Result<(), MemoryError> {
	let input = heap.read(slot);
	if input.data[0] == intrinsic::PRIMITIVE {
		heap.require(4 + issue_slots(graph))?;
	}
	let payload = text::primitive_text(heap, input)?.unwrap_or(Id::NONE);
	finish_dynamic_import(heap, graph, instruction, slot, payload)
}

pub(crate) fn finish_dynamic_import(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	instruction: Record,
	slot: Id,
	payload: Id,
) -> Result<(), MemoryError> {
	let reserve = if payload == Id::NONE {
		1
	} else {
		2 + issue_slots(graph)
	};
	heap.require(reserve)?;
	let promise = heap.allocate(Record::new(Kind::Promise))?;
	if payload != Id::NONE {
		let mut import =
			import_record(instruction.edges[2], payload, instruction.word(24));
		import.edges[PROMISE] = promise;
		import.data[DYNAMIC] = 1;
		let request = heap.allocate(import)?;
		issue(heap, graph, request, import)?;
	} else {
		promise::reject_phase(
			heap,
			promise,
			evaluation::TYPE,
			Record::new(Kind::Evaluation),
		);
	}
	let mut result = promise::operand(promise);
	result.edges[0] = heap.read(slot).edges[0];
	heap.write(slot, result);
	Ok(())
}

pub(crate) fn prepare_import(
	heap: &mut Heap<'_>,
	owner: Id,
) -> Result<Id, MemoryError> {
	let mut import = Record::new(Kind::Import);
	import.data[IMPORT_STATE] = PREPARING;
	import.edges[REFERRER] = owner;
	heap.allocate(import)
}

pub(crate) fn add_binding(
	heap: &mut Heap<'_>,
	id: Id,
	declaration: Id,
) -> Result<(), MemoryError> {
	let mut import = heap.read(id);
	let mut name = Record::new(Kind::ImportName);
	name.edges[0] = import.edges[IMPORT_NAMES];
	name.edges[1] = declaration;
	import.edges[IMPORT_NAMES] = heap.allocate(name)?;
	heap.write(id, import);
	Ok(())
}

pub(crate) fn prepare_attributes(
	heap: &mut Heap<'_>,
	specifier: Id,
) -> Result<Id, MemoryError> {
	let mut attributes = Record::new(Kind::ImportAttributes);
	attributes.edges[ATTRIBUTE_SPECIFIER] = specifier;
	heap.allocate(attributes)
}

pub(crate) fn append_attribute(heap: &mut Heap<'_>, list: Id, attribute: Id) {
	let last = heap.read(list).edges[LAST_ATTRIBUTE];
	insert_attribute_after(heap, list, last, attribute);
}

pub(crate) fn insert_attribute_after(
	heap: &mut Heap<'_>,
	list: Id,
	previous: Id,
	attribute: Id,
) {
	let mut attributes = heap.read(list);
	let mut record = heap.read(attribute);
	if let Some(mut before) = heap.get(previous) {
		record.edges[NEXT_ATTRIBUTE] = before.edges[NEXT_ATTRIBUTE];
		before.edges[NEXT_ATTRIBUTE] = attribute;
		heap.write(previous, before);
	} else {
		record.edges[NEXT_ATTRIBUTE] = attributes.edges[FIRST_ATTRIBUTE];
		attributes.edges[FIRST_ATTRIBUTE] = attribute;
	}
	if record.edges[NEXT_ATTRIBUTE] == Id::NONE {
		attributes.edges[LAST_ATTRIBUTE] = attribute;
	}
	heap.write(attribute, record);
	heap.write(list, attributes);
}

pub(crate) fn finish_import(
	heap: &mut Heap<'_>,
	id: Id,
	specifier: Id,
	position: u32,
) {
	let pending = heap.read(id);
	let owner = pending.edges[REFERRER];
	let mut code = heap.read(owner);
	let mut import = import_record(owner, specifier, position);
	import.edges[IMPORT_NAMES] = pending.edges[IMPORT_NAMES];
	import.data[EXPORT_STAR] = pending.data[EXPORT_STAR];
	heap.write(id, import);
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

pub(crate) fn activate(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	job: Id,
	request: Id,
) -> Result<(), MemoryError> {
	let mut task = Record::new(Kind::ModuleTask);
	task.edges[CURRENT] = job;
	task.edges[TASK_IMPORT] = request;
	graph.edges[ACTIVE_TASK] = heap.allocate(task)?;
	reset_scan(graph);
	Ok(())
}

pub(crate) fn activate_cleanup(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	job: Id,
) -> Result<(), MemoryError> {
	activate(heap, graph, job, Id::NONE)?;
	let id = graph.edges[ACTIVE_TASK];
	let mut task = heap.read(id);
	task.data[0] = CLEANUP_TASK;
	heap.write(id, task);
	Ok(())
}

pub(crate) fn activate_reaction(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	job: Id,
	reaction: Id,
) -> Result<(), MemoryError> {
	activate(heap, graph, job, reaction)?;
	let id = graph.edges[ACTIVE_TASK];
	let mut task = heap.read(id);
	task.data[0] = REACTION_TASK;
	heap.write(id, task);
	Ok(())
}

pub(crate) fn activate_async(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	job: Id,
	settlement: Id,
) -> Result<(), MemoryError> {
	let caller = graph.edges[ACTIVE_TASK];
	let mut task = Record::new(Kind::ModuleTask);
	task.data[0] = ASYNC_TASK;
	task.edges[CURRENT] = job;
	task.edges[PARENTS] = caller;
	task.edges[TASK_IMPORT] = settlement;
	task.edges[KEPT_OBJECTS] = heap.read(caller).edges[KEPT_OBJECTS];
	graph.edges[ACTIVE_TASK] = heap.allocate(task)?;
	Ok(())
}

pub(crate) fn resume_async_caller(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	task: Record,
) {
	let caller = task.edges[PARENTS];
	if let Some(mut parent) = heap.get(caller) {
		parent.edges[KEPT_OBJECTS] = task.edges[KEPT_OBJECTS];
		heap.write(caller, parent);
	}
	graph.edges[ACTIVE_TASK] = caller;
}

pub(crate) fn push(
	heap: &mut Heap<'_>,
	task: &mut Record,
	child: Id,
) -> Result<(), MemoryError> {
	let mut frame = Record::new(Kind::ModuleParent);
	frame.edges[0] = task.edges[PARENTS];
	frame.edges[1] = task.edges[CURRENT];
	task.edges[PARENTS] = heap.allocate(frame)?;
	task.edges[CURRENT] = child;
	Ok(())
}

pub(crate) fn pop(heap: &Heap<'_>, task: &mut Record) -> Option<Id> {
	let frame = heap.get(task.edges[PARENTS])?;
	task.edges[PARENTS] = frame.edges[0];
	task.edges[CURRENT] = frame.edges[1];
	Some(frame.edges[1])
}

fn enqueue_task(heap: &mut Heap<'_>, graph: &mut Record, id: Id) {
	let tail = graph.edges[PARKED_TAIL];
	let mut task = heap.read(id);
	task.edges[NEXT_TASK] = Id::NONE;
	heap.write(id, task);
	if tail == Id::NONE {
		graph.edges[PARKED_HEAD] = id;
	} else {
		let mut previous = heap.read(tail);
		previous.edges[NEXT_TASK] = id;
		heap.write(tail, previous);
	}
	graph.edges[PARKED_TAIL] = id;
}

pub(crate) fn detach_evaluation(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	task: &mut Record,
) -> Result<Id, MemoryError> {
	let mut child = Record::new(Kind::ModuleTask);
	child.data[0] = DETACHED_EVALUATION;
	child.edges[CURRENT] = task.edges[CURRENT];
	let id = heap.allocate(child)?;
	pop(heap, task).unwrap();
	enqueue_parked(heap, graph, id);
	Ok(id)
}

fn enqueue_parked(heap: &mut Heap<'_>, graph: &mut Record, id: Id) {
	enqueue_task(heap, graph, id);
	graph.set_word(PARKED_COUNT, graph.word(PARKED_COUNT) + 1);
	reset_scan(graph);
}

pub(crate) fn park(heap: &mut Heap<'_>, graph: &mut Record) {
	let id = graph.edges[ACTIVE_TASK];
	let mut task = heap.read(id);
	if task.data[0] == ASYNC_TASK {
		resume_async_caller(heap, graph, task);
		task.edges[PARENTS] = Id::NONE;
		task.edges[KEPT_OBJECTS] = Id::NONE;
		heap.write(id, task);
	} else {
		graph.edges[ACTIVE_TASK] = Id::NONE;
	}
	enqueue_parked(heap, graph, id);
}

pub(crate) fn reset_scan(graph: &mut Record) {
	graph.set_word(CHECKED, 0);
}

pub(crate) fn has_parked(graph: &Record) -> bool {
	graph.word(PARKED_COUNT) != 0
}

pub(crate) fn scan_needed(graph: &Record) -> bool {
	graph.word(CHECKED) < graph.word(PARKED_COUNT)
}

pub(crate) fn scan_task(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	priority: Id,
) -> bool {
	let id = graph.edges[PARKED_HEAD];
	let mut task = heap.read(id);
	graph.edges[PARKED_HEAD] = task.edges[NEXT_TASK];
	if task.edges[NEXT_TASK] == Id::NONE {
		graph.edges[PARKED_TAIL] = Id::NONE;
	}
	let job = heap.read(task.edges[CURRENT]);
	let ready = if priority == Id::NONE {
		!evaluation::blocked(heap, job, graph)
	} else {
		id == priority
	};
	if !ready {
		enqueue_task(heap, graph, id);
		graph.set_word(CHECKED, graph.word(CHECKED) + 1);
	} else {
		task.edges[NEXT_TASK] = Id::NONE;
		heap.write(id, task);
		graph.edges[ACTIVE_TASK] = id;
		graph.set_word(PARKED_COUNT, graph.word(PARKED_COUNT) - 1);
		reset_scan(graph);
	}
	ready
}

fn issue_slots(graph: &Record) -> u32 {
	1 + u32::from(graph.edges[QUEUES] == Id::NONE)
}

pub(crate) fn issue(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	id: Id,
	mut import: Record,
) -> Result<(), MemoryError> {
	heap.require(issue_slots(graph))?;
	let mut queue_id = graph.edges[QUEUES];
	if queue_id == Id::NONE {
		queue_id = heap.allocate(Record::new(Kind::LoadQueue))?;
		graph.edges[QUEUES] = queue_id;
	}
	let serial = graph.number(0).wrapping_add(1);
	graph.set_number(0, serial);
	import.set_number(REQUEST_ID, serial);
	import.data[IMPORT_STATE] = WAITING;
	heap.write(id, import);
	let mut node = Record::new(Kind::LoadNode);
	node.edges[1] = id;
	let node = heap.allocate(node)?;
	let mut queues = heap.read(queue_id);
	enqueue(heap, &mut queues, PENDING, node);
	heap.write(queue_id, queues);
	Ok(())
}

pub(crate) fn ready(heap: &Heap<'_>, graph: Record) -> bool {
	heap.get(graph.edges[QUEUES])
		.is_some_and(|queues| queues.edges[READY] != Id::NONE)
}

pub(crate) fn oldest_pending(
	heap: &Heap<'_>,
	graph: Record,
) -> Option<StepStatus> {
	let queues = heap.get(graph.edges[QUEUES])?;
	let node = heap.get(queues.edges[PENDING])?;
	waiting(&heap.read(node.edges[1]))
}

pub(crate) fn run_ready(
	heap: &mut Heap<'_>,
	graph: &mut Record,
) -> Result<(), MemoryError> {
	let queues_id = graph.edges[QUEUES];
	let mut queues = heap.read(queues_id);
	let node_id = queues.edges[READY];
	let mut node = heap.read(node_id);
	let next = node.edges[0];
	let request = node.edges[1];
	let import = heap.read(request);
	if state(&import) == FAILED {
		let phase = if import.data[UNSUPPORTED_ATTRIBUTES] != 0 {
			evaluation::TYPE
		} else {
			evaluation::LOAD_FAILED
		};
		reject_import(heap, import, phase, None);
	} else {
		let target = import.edges[TARGET];
		let job = heap.read(target);
		if evaluation::terminal(job) {
			if !settle_import(heap, request, job)? {
				return Ok(());
			}
		} else {
			if !evaluation::is_active(job) {
				activate(heap, graph, target, request)?;
			}
			let code_id = job.edges[evaluation::CODE];
			let mut code = heap.read(code_id);
			let tail = code.edges[SUBSCRIBERS];
			node.edges[0] = if let Some(mut last) = heap.get(tail) {
				let first = last.edges[0];
				last.edges[0] = node_id;
				heap.write(tail, last);
				first
			} else {
				node_id
			};
			heap.write(node_id, node);
			code.edges[SUBSCRIBERS] = node_id;
			heap.write(code_id, code);
		}
	}
	queues.edges[READY] = next;
	if next == Id::NONE {
		queues.edges[READY + 1] = Id::NONE;
	}
	heap.write(queues_id, queues);
	Ok(())
}

fn settle_import(
	heap: &mut Heap<'_>,
	id: Id,
	job: Record,
) -> Result<bool, MemoryError> {
	let mut import = heap.read(id);
	if !evaluation::completed(job) {
		reject_import(heap, import, job.data[0], Some(job));
		return Ok(true);
	}
	let progress = thenable::resolve(
		heap,
		import.edges[PROMISE],
		namespace(import.edges[TARGET]),
		&mut import.edges[THENABLE_LOOKUP],
	)?;
	let finished = match progress {
		thenable::Step::Pending => false,
		thenable::Step::Done(_) => true,
		thenable::Step::Read(_) => unreachable!(),
	};
	if finished {
		import.edges[THENABLE_LOOKUP] = Id::NONE;
	}
	heap.write(id, import);
	Ok(finished)
}

pub(crate) fn namespace(target: Id) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.data[0] = intrinsic::MODULE_NAMESPACE;
	value.edges[1] = target;
	value
}

fn reject_import(
	heap: &mut Heap<'_>,
	import: Record,
	error: u8,
	job: Option<Record>,
) {
	if let Some(job) = job {
		evaluation::reject_job_result(heap, import.edges[PROMISE], job);
	} else {
		let mut result = Record::new(Kind::Evaluation);
		result.set_word(4, failure_offset(&import));
		promise::reject_phase(heap, import.edges[PROMISE], error, result);
	}
}

pub(crate) fn settle_one_subscriber(
	heap: &mut Heap<'_>,
	job: Record,
) -> Result<bool, MemoryError> {
	let code_id = job.edges[evaluation::CODE];
	let mut code = heap.read(code_id);
	let tail = code.edges[SUBSCRIBERS];
	let Some(mut last) = heap.get(tail) else {
		return Ok(false);
	};
	let head = last.edges[0];
	let first = heap.read(head);
	if settle_import(heap, first.edges[1], job)? {
		if head == tail {
			code.edges[SUBSCRIBERS] = Id::NONE;
			heap.write(code_id, code);
		} else {
			last.edges[0] = first.edges[0];
			heap.write(tail, last);
		}
	}
	Ok(true)
}

pub(crate) fn valid_subscribers(heap: &Heap<'_>, tail: Id) -> bool {
	if tail == Id::NONE {
		return true;
	}
	let mut cursor = tail;
	let mut target = None;
	for _ in 0..heap.end() {
		let Some(node) =
			heap.get(cursor).filter(|node| node.kind == Kind::LoadNode)
		else {
			return false;
		};
		let Some(import) = heap.get(node.edges[1]).filter(|import| {
			import.kind == Kind::Import
				&& import.data[DYNAMIC] == 1
				&& state(import) == LOADED
		}) else {
			return false;
		};
		let expected = target.get_or_insert(import.edges[TARGET]);
		if import.edges[TARGET] != *expected {
			return false;
		}
		cursor = node.edges[0];
		if cursor == tail {
			return true;
		}
	}
	false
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

pub(crate) fn unsupported_attributes(import: &Record) -> bool {
	import.data[UNSUPPORTED_ATTRIBUTES] != 0
}

pub(crate) fn reissue(heap: &mut Heap<'_>, id: Id, mut import: Record) {
	if state(&import) == WAITING {
		import.data[LOAD_MODE] = 1;
		import.data[DISPATCHED] = 0;
		heap.write(id, import);
	}
}

pub(crate) fn valid_graph(
	heap: &Heap<'_>,
	graph: Record,
	entry: Id,
	priority: Id,
) -> bool {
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

	let active = graph.edges[ACTIVE_TASK];
	let mut lineage = active;
	let mut found_entry = false;
	for _ in 0..heap.end() {
		let Some(task) = heap.get(lineage) else {
			break;
		};
		if task.kind != Kind::ModuleTask || task.edges[NEXT_TASK] != Id::NONE {
			return false;
		}
		if task.data[0] == ASYNC_TASK {
			lineage = task.edges[PARENTS];
			continue;
		}
		found_entry = task_root(heap, task) == Some(entry)
			&& task.edges[TASK_IMPORT] == Id::NONE
			&& task.data[0] == EVALUATION_TASK;
		lineage = Id::NONE;
		break;
	}
	if lineage != Id::NONE {
		return false;
	}
	let mut parked = graph.edges[PARKED_HEAD];
	let mut last = Id::NONE;
	let mut found_priority = priority == Id::NONE;
	let count = graph.word(PARKED_COUNT);
	if count > heap.end() || graph.word(CHECKED) > count {
		return false;
	}
	for _ in 0..count {
		let Some(task) = heap.get(parked) else {
			return false;
		};
		if task.kind != Kind::ModuleTask
			|| parked == active
			|| (task.data[0] == ASYNC_TASK && task.edges[PARENTS] != Id::NONE)
		{
			return false;
		}
		if parked == priority {
			found_priority = true;
		}
		if task.edges[TASK_IMPORT] == Id::NONE
			&& task.data[0] == EVALUATION_TASK
		{
			if found_entry || task_root(heap, task) != Some(entry) {
				return false;
			}
			found_entry = true;
		}
		last = parked;
		parked = task.edges[NEXT_TASK];
	}
	parked == Id::NONE
		&& last == graph.edges[PARKED_TAIL]
		&& found_priority
		&& (found_entry || heap.get(entry).is_some_and(evaluation::terminal))
}

fn task_root(heap: &Heap<'_>, task: Record) -> Option<Id> {
	if task.data[0] == ASYNC_TASK {
		return Some(task.edges[CURRENT]);
	}
	let mut next = task.edges[PARENTS];
	let mut job = task.edges[CURRENT];
	for _ in 0..heap.end() {
		if next == Id::NONE {
			return Some(job);
		}
		let parent = heap.read(next);
		if parent.kind != Kind::ModuleParent {
			return None;
		}
		next = parent.edges[0];
		job = parent.edges[1];
	}
	None
}

fn valid_attributes(heap: &Heap<'_>, list: Record) -> bool {
	let mut next = list.edges[FIRST_ATTRIBUTE];
	let mut last = Id::NONE;
	for _ in 0..=heap.end() {
		if next == Id::NONE {
			return last == list.edges[LAST_ATTRIBUTE];
		}
		let Some(attribute) = heap
			.get(next)
			.filter(|entry| entry.kind == Kind::ImportAttribute)
		else {
			return false;
		};
		last = next;
		next = attribute.edges[NEXT_ATTRIBUTE];
	}
	false
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|slot| slot.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::ModuleGraph => {
			optional(record.edges[ACTIVE_TASK], Kind::ModuleTask)
				&& optional(record.edges[PARKED_HEAD], Kind::ModuleTask)
				&& optional(record.edges[PARKED_TAIL], Kind::ModuleTask)
				&& optional(record.edges[CACHE], Kind::Module)
				&& optional(record.edges[QUEUES], Kind::LoadQueue)
				&& record.data[RECOVERY] <= 3
		}
		Kind::ModuleTask => {
			record.data[0] <= DETACHED_EVALUATION
				&& is(record.edges[CURRENT], Kind::Evaluation)
				&& (record.data[0] != DETACHED_EVALUATION
					|| record.edges[PARENTS] == Id::NONE
						&& record.edges[TASK_IMPORT] == Id::NONE)
				&& optional(
					record.edges[PARENTS],
					if record.data[0] == ASYNC_TASK {
						Kind::ModuleTask
					} else {
						Kind::ModuleParent
					},
				)
				&& match record.data[0] {
					REACTION_TASK => {
						is(record.edges[TASK_IMPORT], Kind::Reaction)
					}
					ASYNC_TASK => {
						is(record.edges[TASK_IMPORT], Kind::Promise)
							|| is(
								record.edges[TASK_IMPORT],
								Kind::AsyncGenerator,
							)
					}
					EVALUATION_TASK => {
						optional(record.edges[TASK_IMPORT], Kind::Import)
					}
					_ => record.edges[TASK_IMPORT] == Id::NONE,
				}
				&& optional(record.edges[NEXT_TASK], Kind::ModuleTask)
				&& optional(record.edges[KEPT_OBJECTS], Kind::KeepAlive)
				&& task_root(heap, record).is_some()
		}
		Kind::Module => {
			optional(record.edges[0], Kind::Module)
				&& is(record.edges[1], Kind::Evaluation)
		}
		Kind::ModuleParent => {
			optional(record.edges[0], Kind::ModuleParent)
				&& is(record.edges[1], Kind::Evaluation)
		}
		Kind::ImportName => {
			optional(record.edges[0], Kind::ImportName)
				&& is(record.edges[1], Kind::Declaration)
		}
		Kind::ImportAttributes => {
			is(record.edges[ATTRIBUTE_SPECIFIER], Kind::Text)
				&& valid_attributes(heap, record)
		}
		Kind::ImportAttribute => {
			optional(record.edges[NEXT_ATTRIBUTE], Kind::ImportAttribute)
				&& is(record.edges[ATTRIBUTE_KEY], Kind::Text)
				&& is(record.edges[ATTRIBUTE_VALUE], Kind::Text)
		}
		Kind::Import if state(&record) == PREPARING => {
			is(record.edges[REFERRER], Kind::Code)
				&& optional(record.edges[IMPORT_NAMES], Kind::ImportName)
				&& record.edges[SPECIFIER] == Id::NONE
				&& record.data[EXPORT_STAR] <= 1
		}
		Kind::Import => {
			state(&record) <= FAILED
				&& record.data[EVALUATION_BACK_EDGE] <= 1
				&& record.data[EXPORT_STAR] <= 1
				&& (record.data[EXPORT_STAR] == 0 || record.data[DYNAMIC] == 0)
				&& record.data[UNSUPPORTED_ATTRIBUTES]
					<= u8::from(state(&record) == FAILED)
				&& record.data[LOAD_MODE] <= 1
				&& record.data[DISPATCHED] <= 1
				&& is(record.edges[REFERRER], Kind::Code)
				&& match record.data[DYNAMIC] {
					0 => {
						optional(record.edges[IMPORT_NAMES], Kind::ImportName)
							&& optional(record.edges[NEXT_IMPORT], Kind::Import)
					}
					1 => {
						is(record.edges[PROMISE], Kind::Promise)
							&& (record.edges[THENABLE_LOOKUP] == Id::NONE
								|| state(&record) == LOADED
									&& is(
										record.edges[THENABLE_LOOKUP],
										Kind::ThenableLookup,
									))
					}
					_ => false,
				}
				&& (is(record.edges[SPECIFIER], Kind::Text)
					|| is(record.edges[SPECIFIER], Kind::ImportAttributes))
				&& if state(&record) == LOADED {
					is(record.edges[TARGET], Kind::Evaluation)
				} else {
					record.edges[TARGET] == Id::NONE
				}
		}
		Kind::LoadQueue => [PENDING, READY].into_iter().all(|head| {
			let mut node = record.edges[head];
			let tail = record.edges[head + 1];
			let mut last = Id::NONE;
			for _ in 0..heap.end() {
				if node == Id::NONE {
					break;
				}
				let entry = heap.read(node);
				if entry.kind != Kind::LoadNode
					|| !is(entry.edges[1], Kind::Import)
				{
					return false;
				}
				let import = heap.read(entry.edges[1]);
				let correct_phase = if head == PENDING {
					state(&import) == WAITING
				} else {
					matches!(state(&import), LOADED | FAILED)
						&& is(import.edges[PROMISE], Kind::Promise)
				};
				if !correct_phase {
					return false;
				}
				last = node;
				node = entry.edges[0];
			}
			node == Id::NONE && last == tail
		}),
		Kind::LoadNode => {
			optional(record.edges[0], Kind::LoadNode)
				&& is(record.edges[1], Kind::Import)
		}
		_ => unreachable!(),
	}
}
