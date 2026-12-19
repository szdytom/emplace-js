use crate::coercion::Hint;
use crate::compiler::{self, CompileStep, Op};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic;
use crate::lexical;
use crate::linking::{self, LinkStep};
use crate::module::{self, ModuleId};
use crate::native::{self, HostTick, NativeBinding, Outcome};
use crate::object::{self, PropertyKey};
#[cfg(feature = "std")]
use crate::syntax::Token;
use crate::syntax::{self, LexStep};
use crate::{
	Interpreter, MemoryError, ObjectError, ObjectHandle, ScriptError,
	StartError, StepStatus, Value, error,
};
use crate::{
	array, array_length, buffer, date, export_resolution, finalizer, generated,
	import_options,
};
use crate::{async_generator, generator, promise, reaction};
use crate::{text, thenable, truncated_modulo, weak};
use core::cmp::Ordering;

mod local;

pub(crate) const JOB: usize = 1;
pub(crate) const CODE: usize = 0;
const JSON_SOURCE: usize = 1;
const ACTIVE: usize = 1;
const STACK: usize = 2;
const ACTIVATION: usize = 3;
const NATIVE: usize = 4;

const LEX: u8 = 0;
const COMPILE: u8 = 1;
const RUN: u8 = 2;
const COMPLETE: u8 = 3;
const SYNTAX: u8 = 4;
pub(crate) const THROW: u8 = 5;
pub(crate) const REFERENCE: u8 = 6;
const INCOMPATIBLE: u8 = 7;
const WORK_LIMIT: u8 = 8;
pub(crate) const TYPE: u8 = 9;
const LINK: u8 = 10;
const LINKED: u8 = 11;
const DEPENDENCIES: u8 = 12;
pub(crate) const LOAD_FAILED: u8 = 13;
const AWAIT: u8 = 14;
const LINK_PREPARE: u8 = 15;
const LINK_FAILED: u8 = 16;
const NATIVE_OBJECT: u8 = 17;
const RANGE: u8 = 18;
const UNWIND: u8 = 19;
const RETURN_COMPLETION: u8 = 20;
const BREAK_COMPLETION: u8 = 21;
const CONTINUE_COMPLETION: u8 = 22;
const EXPORT_PREPARE: u8 = 23;
const DEPENDENCY_CHECK: u8 = 24;
const DEPENDENCY_WAIT: u8 = 25;
const LOAD: u8 = 26;
const LOADED_GRAPH: u8 = 27;
const EXCEPTION: usize = 3;
const ASYNC_JOB: usize = 2;
const DEPENDENCY_TASK: usize = 16;
const HAS_PENDING_DEPENDENCY: usize = 20;
const COMPLETION_NOTIFIED: usize = 21;
const DEPENDENCY_REVISION: usize = 24;

const CATCH_HANDLER: u8 = 0;
const FINALLY_HANDLER: u8 = 1;
const FINALLY_COMPLETION: u8 = 2;
const LOOP_HANDLER: u8 = 3;
const ITERATOR_CLOSE_HANDLER: u8 = 4;
const BINDING_ITERATOR_HANDLER: u8 = 5;
const ARRAY_ITERATOR_HANDLER: u8 = 6;
const ARRAY_JOIN_HANDLER: u8 = 7;
const ASYNC_FROM_SYNC_HANDLER: u8 = 8;
const THENABLE_GETTER_HANDLER: u8 = 9;
const SWITCH_HANDLER: u8 = 10;
const ITERATOR_HELPER_HANDLER: u8 = 11;
const REGEXP_ITERATOR_HANDLER: u8 = 12;
const PROMISE_REJECTION_HANDLER: u8 = 13;
const IMPORT_REJECTION_HANDLER: u8 = 14;
const LABEL_HANDLER: u8 = 15;
const REACTION_REJECTION_HANDLER: u8 = 16;
const BINDING_COMPLETE: u8 = 0;
const HANDLER_RESULT: usize = 1;
const SWITCH_MATCHED: usize = 1;
const SWITCH_SELECTOR: usize = 3;
const SWITCH_DEFAULT_BODY: usize = 4;
const DELAY_CLOSE_REJECTION: usize = 2;
const COMPLETION_EMPTY: u8 = 255;
const SCRIPT_ACTIVATION: u8 = 1;
const PROMISE_ACTIVATION: u8 = 2;
const ASYNC_ACTIVATION: u8 = 3;
const GENERATOR_ACTIVATION: u8 = 4;
const ASYNC_GENERATOR_ACTIVATION: u8 = 5;

const NORMAL: u8 = 0;
const FINISH_COLLECTION: u8 = 1;
const COLLECT: u8 = 2;
const RETRY: u8 = 3;

impl Interpreter<'_> {
	/// Schedules a UTF-8 source as a strict JavaScript module.
	///
	/// This copies the caller's source into interpreter memory. Lexer and
	/// compiler work begins when the host calls [`Self::step`].
	pub fn start_module(&mut self, source: &str) -> Result<(), StartError> {
		start(self, None, source, Id::NONE)
	}

	/// Runs a new module with the last completed entry's scope as its parent.
	/// After a failed entry, restore a checkpoint to continue the session.
	pub fn start_repl(&mut self, source: &str) -> Result<(), StartError> {
		let heap = &self.heap;
		let scope = heap
			.get(heap.read(self.root).edges[JOB])
			.filter(|job| job.data[0] == COMPLETE)
			.map_or(Id::NONE, |job| module_scope(heap, &job));
		start(self, None, source, scope)
	}

	/// Checks top-level declarations against earlier submissions before linking.
	/// While pending, advance with `step(1)` to stop at the end of compilation.
	#[cfg(feature = "std")]
	pub fn repl_declaration_conflict(&self) -> std::task::Poll<Option<String>> {
		use std::task::Poll;
		let heap = &self.heap;
		let Some(job) = heap.get(heap.read(self.root).edges[JOB]) else {
			return Poll::Ready(None);
		};
		if matches!(job.data[0], LEX | COMPILE) {
			return Poll::Pending;
		}
		if job.data[0] != LINK_PREPARE {
			return Poll::Ready(None);
		}
		let repeatable = |d: Record| {
			d.data[lexical::VAR_DECLARATION] != 0
				|| d.data[0] & lexical::HOISTED_FUNCTION != 0
		};
		let mut next = heap.read(job.edges[ACTIVE]).edges[1];
		while let Some(decl) = heap.get(next) {
			next = decl.edges[0];
			let mut cursor = decl.edges[1];
			let mut offset = decl.data[1];
			let name: Vec<_> = (0..decl.word(4))
				.map(|_| {
					let byte;
					(byte, cursor, offset) =
						syntax::read_source(heap, cursor, offset);
					byte
				})
				.collect();
			let mut parent = current_scope(heap, &job);
			while let Some(scope) = heap.get(parent) {
				parent = scope.edges[lexical::PARENT_SCOPE];
				let mut binding = scope.edges[lexical::BINDINGS];
				while let Some(cell) = heap.get(binding) {
					binding = cell.edges[0];
					let old = heap.read(cell.edges[lexical::DEFINITION]);
					if !(repeatable(decl) && repeatable(old))
						&& syntax::span_matches(
							heap,
							old.edges[1],
							old.data[1],
							old.word(4),
							&name,
						) {
						return Poll::Ready(Some(
							String::from_utf8(name).unwrap(),
						));
					}
				}
			}
		}
		Poll::Ready(None)
	}

	/// Copies the failed entry's source for host diagnostics, following
	/// errors propagated through static imports.
	#[cfg(feature = "std")]
	pub fn failed_source(&self) -> Option<(Option<ModuleId>, String)> {
		let heap = &self.heap;
		let mut job = heap.get(heap.read(self.root).edges[JOB])?;
		if !is_error(job.data[0]) {
			return None;
		}
		let mut seen = std::collections::HashSet::new();
		let code = 'origin: loop {
			seen.insert(job.edges[CODE].get());
			let code = heap.read(job.edges[CODE]);
			let mut next = code.edges[module::FIRST_IMPORT];
			while let Some(import) = heap.get(next) {
				next = import.edges[module::NEXT_IMPORT];
				if let Some(child) = heap.get(import.edges[module::TARGET])
					&& child.data[0] == job.data[0]
					&& child.data[4..16] == job.data[4..16]
					&& !seen.contains(&child.edges[CODE].get())
				{
					job = child;
					continue 'origin;
				}
			}
			break code;
		};
		let module = (code.data[0] != 0).then(|| ModuleId(code.number(8)));
		let mut source = Vec::new();
		let mut next = code.edges[0];
		while let Some(chunk) = heap.get(next) {
			source
				.extend_from_slice(&chunk.data[1..1 + chunk.data[0] as usize]);
			next = chunk.edges[0];
		}
		Some((module, String::from_utf8(source).ok()?))
	}

	/// Describes a parse failure recorded by the current job, when reliable.
	#[cfg(feature = "std")]
	pub fn failed_syntax_message(&self) -> Option<String> {
		let (offset, reason, detail) = self.heap.syntax_failure()?;
		let job = self.heap.get(self.heap.read(self.root).edges[JOB])?;
		if job.data[0] != SYNTAX || job.word(4) != offset {
			return None;
		}
		let (_, source) = self.failed_source()?;
		let character = source
			.get(offset as usize..)
			.and_then(|rest| rest.chars().next());
		let token = Token::decode(detail);
		let spelling = token
			.map(Token::spelling)
			.filter(|spelling| !spelling.is_empty());
		Some(match reason {
			syntax::MISSING_EXPRESSION => "missing expression".into(),
			syntax::CONST_INITIALIZER => {
				"missing initializer in const declaration".into()
			}
			syntax::MISSING_BINDING => "expected a binding name".into(),
			syntax::UNEXPECTED_CLOSING => format!(
				"unexpected closing delimiter '{}'",
				character.unwrap_or('?')
			),
			syntax::INVALID_TOKEN => match character {
				Some(character) => format!("invalid character '{character}'"),
				None => "invalid token".into(),
			},
			syntax::EXPECTED => {
				let spelling = spelling?;
				if offset as usize >= source.len() {
					format!("unexpected end of input, expected '{spelling}'")
				} else {
					format!("expected '{spelling}'")
				}
			}
			syntax::UNTERMINATED_STRING => "unterminated string literal".into(),
			syntax::UNTERMINATED_TEMPLATE => {
				"unterminated template literal".into()
			}
			syntax::UNTERMINATED_COMMENT => "unterminated block comment".into(),
			syntax::UNEXPECTED_END => "unexpected end of input".into(),
			syntax::INVALID_NUMBER => "invalid numeric literal".into(),
			syntax::INVALID_IDENTIFIER => {
				"invalid identifier or escape sequence".into()
			}
			syntax::INVALID_REGEXP => "invalid regular expression".into(),
			syntax::UNTERMINATED_REGEXP => {
				"unterminated regular expression".into()
			}
			syntax::INVALID_STRING => "invalid string literal".into(),
			syntax::UNEXPECTED_TOKEN => {
				format!("unexpected token '{}'", spelling?)
			}
			_ => return None,
		})
	}

	/// Reads a thrown string or an error's own string `message` without
	/// invoking accessors or running JavaScript.
	pub fn thrown_message_utf16(
		&self,
	) -> Option<impl Iterator<Item = u16> + '_> {
		let heap = &self.heap;
		let job = heap.get(heap.read(self.root).edges[JOB])?;
		if !catchable(job.data[0]) {
			return None;
		}
		let mut value = heap.get(job.edges[NATIVE])?;
		if value.data[0] == intrinsic::ERROR_OBJECT {
			let mut next = object::first_property(heap.read(value.edges[1]));
			loop {
				let property = heap.get(next)?;
				if object::property_key(property).matches(heap, b"message") {
					value = object::operand(property);
					break;
				}
				next = object::next_property(property);
			}
		}
		(value.data[0] == intrinsic::TEXT)
			.then(|| text::units(heap, heap.read(value.edges[1])))
	}

	/// Retains the object thrown by the current module, if any.
	///
	/// An unfinished evaluation, a primitive throw, or a failure without a
	/// JavaScript object returns `Ok(None)`. Release a returned handle when the
	/// host has finished using it.
	pub fn thrown_object(
		&mut self,
	) -> Result<Option<ObjectHandle>, ObjectError> {
		let job = self.heap.read(self.root).edges[JOB];
		let Some(value) = self
			.heap
			.get(job)
			.filter(|job| catchable(job.data[0]))
			.and_then(|job| self.heap.get(job.edges[NATIVE]))
			.filter(|value| value.kind == Kind::Operand)
		else {
			return Ok(None);
		};
		let value = intrinsic::materialize_method_owner(&mut self.heap, value)?;
		object::operand_id(value)
			.map(|id| self.retain(id))
			.transpose()
	}

	/// Drives the current evaluation with at most the supplied logical work.
	pub fn step(&mut self, budget: u64) -> StepStatus {
		self.step_with(budget, &mut (), &[])
	}

	/// Drives evaluation with a context and a registry borrowed for this tick.
	///
	/// Supply bindings sorted by ascending stable ID. The interpreter keeps
	/// only the ID and saved continuation between evaluation ticks.
	pub fn step_with<C>(
		&mut self,
		budget: u64,
		context: &mut C,
		bindings: &[NativeBinding<C>],
	) -> StepStatus {
		self.step_with_clock(budget, context, bindings, &mut || 0)
	}

	/// Drives evaluation and lends a clock returning Unix epoch milliseconds.
	pub fn step_with_clock<C>(
		&mut self,
		mut budget: u64,
		context: &mut C,
		bindings: &[NativeBinding<C>],
		clock: &mut dyn FnMut() -> i64,
	) -> StepStatus {
		let mut host = HostTick {
			root: self.root,
			instance: self.instance,
			context,
			bindings,
			clock,
		};
		let root = self.heap.read(self.root);
		let graph_id = root.edges[module::GRAPH];
		if graph_id == Id::NONE {
			return StepStatus::Idle;
		}
		loop {
			let mut graph = self.heap.read(graph_id);
			let task_id = graph.edges[module::ACTIVE_TASK];
			if task_id == Id::NONE {
				let ready = module::ready(&self.heap, graph);
				let priority = reaction::priority(&self.heap);
				let microtask = reaction::ready(&self.heap);
				let cleanup = finalizer::ready(&self.heap);
				let scan = module::scan_needed(&graph);
				if !ready
					&& !cleanup
					&& !scan
					&& !microtask
					&& priority == Id::NONE
				{
					return module::oldest_pending(&self.heap, graph)
						.unwrap_or_else(|| {
							if module::has_parked(&graph)
								|| promise::has_pending(&self.heap, self.root)
							{
								StepStatus::WaitingForHost
							} else {
								status(&self.heap.read(root.edges[JOB]))
									.unwrap()
							}
						});
				}
				if budget == 0 {
					return StepStatus::BudgetExhausted;
				}
				let phase = graph.data[module::RECOVERY];
				let result =
					with_recovery(&mut self.heap, budget, phase, |heap| {
						if priority != Id::NONE {
							if module::scan_task(heap, &mut graph, priority) {
								reaction::clear_priority(heap);
							}
						} else if microtask {
							let code = heap.read(root.edges[JOB]).edges[CODE];
							reaction::run_ready(heap, &mut graph, code)?;
							module::reset_scan(&mut graph);
						} else if cleanup {
							finalizer::run_ready(heap, &mut graph)?;
						} else if ready {
							module::run_ready(heap, &mut graph)?;
							module::reset_scan(&mut graph);
						} else {
							module::scan_task(heap, &mut graph, Id::NONE);
						}
						Ok(1)
					});
				let (phase, work) = match result {
					Ok(progress) => progress,
					Err(status) => return status,
				};
				graph.data[module::RECOVERY] = phase;
				self.heap.write(graph_id, graph);
				budget = budget.saturating_sub(work);
				continue;
			}

			if budget == 0 {
				return StepStatus::BudgetExhausted;
			}
			let mut task = self.heap.read(task_id);
			let id = task.edges[module::CURRENT];
			let mut job = self.heap.read(id);
			if job.data[0] == RUN
				&& job.data[1] == NORMAL
				&& job.edges[NATIVE] == Id::NONE
			{
				let spent =
					local::run(&mut self.heap, &mut job, &mut task, budget);
				if spent != 0 {
					self.heap.write(id, job);
					budget -= spent;
					continue;
				}
			}
			let result =
				with_recovery(&mut self.heap, budget, job.data[1], |heap| {
					if blocked(heap, job, &graph) {
						if job.data[0] == DEPENDENCY_WAIT
							&& has_evaluation_parent(&task)
						{
							module::detach_evaluation(
								heap, &mut graph, &mut task,
							)?;
						} else {
							module::park(heap, &mut graph);
						}
						return Ok(1);
					}
					if terminal(job)
						|| matches!(job.data[0], LOADED_GRAPH | LINKED)
					{
						let module_task = matches!(
							task.data[0],
							module::EVALUATION_TASK
								| module::DETACHED_EVALUATION
						);
						if module_task
							&& terminal(job)
							&& job.data[COMPLETION_NOTIFIED] == 0
						{
							job.data[COMPLETION_NOTIFIED] = 1;
							let revision =
								graph.number(module::EVALUATION_REVISION);
							graph.set_number(
								module::EVALUATION_REVISION,
								revision.wrapping_add(1),
							);
						}
						if task.data[0] != module::ASYNC_TASK
							|| task.edges[module::PARENTS] == Id::NONE
						{
							task.edges[module::KEPT_OBJECTS] = Id::NONE;
						}
						if !terminal(job)
							|| !module_task
							|| !module::settle_one_subscriber(heap, job)?
						{
							return_to_parent(
								heap, &mut graph, &mut task, &mut job, task_id,
							)?;
						}
						module::reset_scan(&mut graph);
						return Ok(1);
					}
					loop {
						let source = matches!(job.data[0], LEX | COMPILE);
						let cost = advance(
							heap, &mut job, &mut task, &mut graph, task_id,
							&mut host, budget,
						)?;
						if budget <= cost || job.data[1] != NORMAL {
							return Ok(cost);
						}
						match job.data[0] {
							LEX | COMPILE if source => {}
							// A native continuation may inspect its caller through
							// the heap. Publish progress before resuming it.
							RUN if job.edges[NATIVE] != Id::NONE
								&& graph.edges[module::ACTIVE_TASK]
									== task_id
								&& task.edges[module::CURRENT] == id
								&& !blocked(heap, job, &graph) =>
							{
								heap.write(id, job);
								heap.write(task_id, task);
								heap.write(graph_id, graph);
							}
							_ => return Ok(cost),
						}
						budget -= cost;
					}
				});
			let (phase, work) = match result {
				Ok(progress) => progress,
				Err(status) => return status,
			};
			job.data[1] = phase;
			self.heap.write(id, job);
			// `park` enqueues the task and owns its next-link update.
			if graph.edges[module::ACTIVE_TASK] == task_id {
				self.heap.write(task_id, task);
			}
			self.heap.write(graph_id, graph);
			budget = budget.saturating_sub(work);
		}
	}
}

fn recovery_phase(heap: &Heap<'_>) -> u8 {
	if heap.is_collecting() {
		FINISH_COLLECTION
	} else {
		COLLECT
	}
}

fn with_recovery(
	heap: &mut Heap<'_>,
	budget: u64,
	phase: u8,
	step: impl FnOnce(&mut Heap<'_>) -> Result<u64, MemoryError>,
) -> Result<(u8, u64), StepStatus> {
	match phase {
		FINISH_COLLECTION | COLLECT => {
			// Collection cannot switch the active job. Stop at the phase
			// boundary and charge every collector step.
			for work in 1..=budget {
				if heap.collect_step() {
					return Ok((phase + 1, work));
				}
			}
			Ok((phase, budget))
		}
		_ => match step(heap) {
			Ok(work) => Ok((NORMAL, work)),
			Err(_) if phase == RETRY => Err(StepStatus::MemoryExhausted),
			Err(_) => Ok((recovery_phase(heap), 1)),
		},
	}
}

pub(crate) fn start(
	interpreter: &mut Interpreter<'_>,
	identity: Option<ModuleId>,
	source: &str,
	parent: Id,
) -> Result<(), StartError> {
	let heap = &mut interpreter.heap;
	let root_id = interpreter.root;
	let mut root = heap.read(root_id);
	if let Some(job) = heap.get(root.edges[JOB])
		&& status(&job).is_none()
	{
		return Err(StartError::Busy);
	}

	heap.clear_syntax_failure();
	let graph_id = root.edges[module::GRAPH];
	let mut graph = heap
		.get(graph_id)
		.unwrap_or_else(|| Record::new(Kind::ModuleGraph));
	if graph.edges[module::ACTIVE_TASK] != Id::NONE
		|| module::has_parked(&graph)
		|| reaction::ready(heap)
	{
		return Err(StartError::Busy);
	}
	let job = if let Some(existing) =
		identity.and_then(|id| module::cached(heap, graph, id))
	{
		existing
	} else {
		let reserved = 3
			+ u32::from(parent != Id::NONE)
			+ u32::from(identity.is_some())
			+ u32::from(graph_id == Id::NONE);
		let source = syntax::store_source(heap, source, reserved)?;
		let job = allocate_job(heap, source, identity, false)?;
		if parent != Id::NONE {
			let mut activation = Record::new(Kind::Activation);
			activation.edges[lexical::ACT_SCOPE] = parent;
			let mut entry = heap.read(job);
			entry.edges[ACTIVATION] = heap.allocate(activation)?;
			heap.write(job, entry);
		}
		if let Some(identity) = identity {
			module::cache(heap, &mut graph, identity, job)?;
		}
		job
	};
	module::activate(heap, &mut graph, job, Id::NONE)?;
	if graph_id == Id::NONE {
		root.edges[module::GRAPH] = heap.allocate(graph)?;
	} else {
		heap.write(graph_id, graph);
	}
	root.edges[JOB] = job;
	heap.write(root_id, root);
	Ok(())
}

pub(crate) fn allocate_job(
	heap: &mut Heap<'_>,
	source: Id,
	identity: Option<ModuleId>,
	json: bool,
) -> Result<Id, MemoryError> {
	let mut code = Record::new(Kind::Code);
	code.edges[0] = source;
	code.data[JSON_SOURCE] = u8::from(json);
	if let Some(identity) = identity {
		code.data[0] = 1;
		code.set_number(8, identity.0);
	}
	let mut job = Record::new(Kind::Evaluation);
	job.edges[CODE] = heap.allocate(code)?;
	let lexer = if json {
		syntax::start_json(source)
	} else {
		syntax::start(source, true)
	};
	job.edges[ACTIVE] = heap.allocate(lexer)?;
	heap.allocate(job)
}

pub(crate) fn allocate_cleanup_job(
	heap: &mut Heap<'_>,
	code: Id,
	callback: Record,
	held: Record,
) -> Result<Id, MemoryError> {
	allocate_callback_job(heap, code, callback, held, Id::NONE, Id::NONE)
}

pub(crate) fn allocate_reaction_job(
	heap: &mut Heap<'_>,
	code: Id,
	callback: Record,
	input: Record,
	capability: Option<Id>,
) -> Result<Id, MemoryError> {
	let mut completion = Record::new(Kind::Instruction);
	completion.data[0] = Op::ReactionResult as u8;
	let end = heap.allocate(completion)?;
	let guard = if let Some(capability) = capability {
		let mut guard = Record::new(Kind::Handler);
		guard.data[0] = REACTION_REJECTION_HANDLER;
		guard.edges[1] = end;
		guard.edges[2] = capability;
		heap.allocate(guard)?
	} else {
		Id::NONE
	};
	allocate_callback_job(heap, code, callback, input, end, guard)
}

pub(crate) fn allocate_settlement_job(
	heap: &mut Heap<'_>,
	code: Id,
	mut callback: Record,
	argument: Record,
) -> Result<Id, MemoryError> {
	intrinsic::detach_receiver(&mut callback);
	allocate_callback_job(heap, code, callback, argument, Id::NONE, Id::NONE)
}

fn allocate_callback_job(
	heap: &mut Heap<'_>,
	code: Id,
	mut callback: Record,
	mut held: Record,
	next: Id,
	rest: Id,
) -> Result<Id, MemoryError> {
	let mut instruction = Record::new(Kind::Instruction);
	instruction.edges[0] = next;
	instruction.data[0] = Op::Call as u8;
	instruction.set_word(20, 1);

	let mut job = Record::new(Kind::Evaluation);
	job.data[0] = RUN;
	job.edges[CODE] = code;
	job.edges[ACTIVE] = heap.allocate(instruction)?;
	callback.edges[0] = rest;
	held.edges[0] = heap.allocate(callback)?;
	job.edges[STACK] = heap.allocate(held)?;
	heap.allocate(job)
}

pub(crate) fn allocate_thenable_job(
	heap: &mut Heap<'_>,
	code: Id,
	mut callback: Record,
	receiver: Record,
	resolver: Id,
	prototype: Id,
) -> Result<Id, MemoryError> {
	let [mut resolve, reject] =
		promise::resolving_functions(heap, resolver, prototype)?;
	resolve.edges[0] = heap.allocate(reject)?;
	let arguments = heap.allocate(resolve)?;
	attach_receiver(heap, &mut callback, receiver)?;
	callback.edges[0] = Id::NONE;
	let mut end = Record::new(Kind::Instruction);
	end.data[0] = Op::Drop as u8;
	let mut call = Record::new(Kind::Instruction);
	call.data[0] = Op::Call as u8;
	call.edges[0] = heap.allocate(end)?;
	let mut job = Record::new(Kind::Evaluation);
	job.data[0] = RUN;
	job.edges[CODE] = code;
	job.edges[ACTIVE] = heap.allocate(call)?;
	job.edges[STACK] = heap.allocate(callback)?;
	job.edges[NATIVE] = native::start_with_arguments(heap, arguments)?;
	heap.allocate(job)
}

pub(crate) fn blocked(heap: &Heap<'_>, job: Record, graph: &Record) -> bool {
	if let Some(resolution) = heap.get(job.edges[NATIVE])
		&& resolution.kind == Kind::ExportResolution
		&& export_resolution::blocked(heap, resolution)
	{
		return true;
	}
	match job.data[0] {
		LOAD => heap
			.get(job.edges[ACTIVE])
			.is_some_and(|import| module::state(&import) == module::WAITING),
		LINK => heap.get(job.edges[ACTIVE]).is_some_and(|import| {
			let target = heap.read(import.edges[module::TARGET]);
			discovering(target)
		}),
		DEPENDENCY_WAIT => {
			job.number(DEPENDENCY_REVISION)
				== graph.number(module::EVALUATION_REVISION)
		}
		AWAIT => job.data[EXCEPTION] == 0,
		_ => false,
	}
}

pub(crate) fn discovering(job: Record) -> bool {
	matches!(
		job.data[0],
		LEX | COMPILE | LINK_PREPARE | EXPORT_PREPARE | LOAD
	)
}

fn has_evaluation_parent(task: &Record) -> bool {
	task.data[0] == module::EVALUATION_TASK
		&& task.edges[module::PARENTS] != Id::NONE
}

fn return_to_parent(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	task: &mut Record,
	job: &mut Record,
	task_id: Id,
) -> Result<(), MemoryError> {
	if task.data[0] == module::ASYNC_TASK {
		let promise = task.edges[module::TASK_IMPORT];
		if heap.read(promise).kind == Kind::AsyncGenerator {
			return complete_async_generator(heap, job, promise);
		}
		if completed(*job) {
			let value = heap
				.get(job.edges[NATIVE])
				.unwrap_or_else(|| Record::new(Kind::Operand));
			match thenable::resolve(
				heap,
				promise,
				value,
				&mut job.edges[STACK],
			)? {
				thenable::Step::Pending => return Ok(()),
				thenable::Step::Done(_) => job.edges[STACK] = Id::NONE,
				thenable::Step::Read(read) => {
					heap.require(1 + read.call_slots())?;
					let lookup = job.edges[STACK];
					let mut finish = Record::new(Kind::Instruction);
					finish.data[0] = Op::FinishAsyncThenable as u8;
					finish.edges[2] = lookup;
					job.edges[ACTIVE] = heap.allocate(finish)?;
					job.edges[STACK] = Id::NONE;
					job.edges[NATIVE] = Id::NONE;
					job.data[0] = RUN;
					read_thenable_method(heap, job, Id::NONE, lookup, read)?;
					return Ok(());
				}
			}
		} else {
			reject_job_result(heap, promise, *job);
		}
		module::resume_async_caller(heap, graph, *task);
	} else if let Some(parent) = module::pop(heap, task) {
		if !matches!(job.data[0], LOADED_GRAPH | LINKED | COMPLETE) {
			let mut parent_state = heap.read(parent);
			stop(&mut parent_state, job.data[0]);
			parent_state.data[4..16].copy_from_slice(&job.data[4..16]);
			parent_state.edges[NATIVE] = job.edges[NATIVE];
			heap.write(parent, parent_state);
		}
	} else if job.data[0] == LOADED_GRAPH {
		begin_import_phase(heap, job, LINK);
	} else if job.data[0] == LINKED {
		start_dependencies(heap, job, task_id);
	} else {
		if task.data[0] == module::REACTION_TASK && job.data[0] != COMPLETE {
			reaction::fail(heap, task.edges[module::TASK_IMPORT], *job);
		}
		graph.edges[module::ACTIVE_TASK] = Id::NONE;
	}
	Ok(())
}

pub(crate) fn terminal(job: Record) -> bool {
	status(&job).is_some()
}

pub(crate) fn completed(job: Record) -> bool {
	job.data[0] == COMPLETE
}

pub(crate) fn is_active(job: Record) -> bool {
	matches!(
		job.data[0],
		LINK_PREPARE
			| EXPORT_PREPARE
			| LOAD
			| LINK
			| DEPENDENCIES
			| DEPENDENCY_CHECK
			| DEPENDENCY_WAIT
			| RUN
			| AWAIT
			| UNWIND
	)
}

pub(crate) fn is_error(phase: u8) -> bool {
	matches!(
		phase,
		SYNTAX
			| THROW
			| REFERENCE
			| INCOMPATIBLE
			| WORK_LIMIT
			| TYPE
			| LOAD_FAILED
			| LINK_FAILED
			| NATIVE_OBJECT
			| RANGE
	)
}

fn start_dependencies(heap: &Heap<'_>, job: &mut Record, task_id: Id) {
	job.data[0] = DEPENDENCIES;
	job.set_word(DEPENDENCY_TASK, task_id.get());
	job.edges[ACTIVE] = heap.read(job.edges[CODE]).edges[module::FIRST_IMPORT];
}

fn load_module_step(
	heap: &mut Heap<'_>,
	job: &mut Record,
	task: &mut Record,
	graph: &mut Record,
) -> Result<(), MemoryError> {
	let id = job.edges[ACTIVE];
	let Some(import) = heap.get(id) else {
		job.data[0] = LOADED_GRAPH;
		return Ok(());
	};
	match module::state(&import) {
		module::NEW => module::issue(heap, graph, id, import)?,
		module::LOADED => {
			let target = import.edges[module::TARGET];
			let dependency = heap.read(target);
			match dependency.data[0] {
				LEX | COMPILE | LINK_PREPARE | EXPORT_PREPARE => {
					module::push(heap, task, target)?
				}
				error if is_error(error) => {
					stop(job, error);
					job.data[4..16].copy_from_slice(&dependency.data[4..16]);
					job.edges[NATIVE] = dependency.edges[NATIVE];
				}
				_ => job.edges[ACTIVE] = import.edges[module::NEXT_IMPORT],
			}
		}
		module::FAILED => {
			let phase = if module::unsupported_attributes(&import) {
				LINK_FAILED
			} else {
				LOAD_FAILED
			};
			stop(job, phase);
			job.set_word(4, module::failure_offset(&import));
		}
		_ => unreachable!(),
	}
	Ok(())
}

fn link_step(
	heap: &mut Heap<'_>,
	job: &mut Record,
	task: &mut Record,
) -> Result<(), MemoryError> {
	let Some(import) = heap.get(job.edges[ACTIVE]) else {
		job.data[0] = LINKED;
		return Ok(());
	};
	let target = import.edges[module::TARGET];
	let mut dependency = heap.read(target);
	if dependency.data[0] == LOADED_GRAPH {
		module::push(heap, task, target)?;
		begin_import_phase(heap, &mut dependency, LINK);
		heap.write(target, dependency);
	} else if is_error(dependency.data[0]) {
		stop(job, dependency.data[0]);
		job.data[4..16].copy_from_slice(&dependency.data[4..16]);
		job.edges[NATIVE] = dependency.edges[NATIVE];
	} else {
		match linking::link_step(
			heap,
			target,
			import.edges[module::IMPORT_NAMES],
			&mut job.edges[NATIVE],
		)? {
			LinkStep::Pending => {}
			LinkStep::Done => {
				job.edges[ACTIVE] = import.edges[module::NEXT_IMPORT]
			}
			LinkStep::Missing(offset) => {
				stop(job, LINK_FAILED);
				job.set_word(4, offset);
			}
		}
	}
	Ok(())
}

fn evaluate_dependencies(
	heap: &mut Heap<'_>,
	job: &mut Record,
	task: &mut Record,
	task_id: Id,
	graph: &Record,
) -> Result<(), MemoryError> {
	if job.data[0] == DEPENDENCY_WAIT {
		job.data[0] = DEPENDENCY_CHECK;
		job.data[HAS_PENDING_DEPENDENCY] = 0;
		job.edges[ACTIVE] =
			heap.read(job.edges[CODE]).edges[module::FIRST_IMPORT];
		return Ok(());
	}
	let import_id = job.edges[ACTIVE];
	let Some(mut import) = heap.get(import_id) else {
		if job.data[HAS_PENDING_DEPENDENCY] != 0 {
			job.data[0] = DEPENDENCY_WAIT;
			job.set_number(
				DEPENDENCY_REVISION,
				graph.number(module::EVALUATION_REVISION),
			);
		} else {
			job.data[0] = RUN;
			let scope = heap.read(job.edges[CODE]).edges[1];
			job.edges[ACTIVE] = heap.read(scope).edges[0];
		}
		return Ok(());
	};
	let target = import.edges[module::TARGET];
	let mut dependency = heap.read(target);
	match dependency.data[0] {
		LINKED if job.data[0] == DEPENDENCIES => {
			module::push(heap, task, target)?;
			start_dependencies(heap, &mut dependency, task_id);
			heap.write(target, dependency);
			return Ok(());
		}
		DEPENDENCIES
			if job.word(DEPENDENCY_TASK)
				== dependency.word(DEPENDENCY_TASK)
				&& job.data[0] == DEPENDENCIES =>
		{
			import.data[module::EVALUATION_BACK_EDGE] = 1;
			heap.write(import_id, import);
		}
		_ if import.data[module::EVALUATION_BACK_EDGE] != 0 => {}
		COMPLETE => {}
		error if is_error(error) => {
			stop(job, error);
			job.data[4..16].copy_from_slice(&dependency.data[4..16]);
			job.edges[NATIVE] = dependency.edges[NATIVE];
			return Ok(());
		}
		_ => {
			job.data[HAS_PENDING_DEPENDENCY] = 1;
		}
	}
	job.edges[ACTIVE] = import.edges[module::NEXT_IMPORT];
	Ok(())
}

fn status(job: &Record) -> Option<StepStatus> {
	Some(match job.data[0] {
		COMPLETE => StepStatus::Complete,
		SYNTAX => StepStatus::Failed(ScriptError::Syntax {
			offset: job.word(4),
		}),
		THROW => {
			StepStatus::Failed(ScriptError::Thrown(Value::decode(job).unwrap()))
		}
		REFERENCE => StepStatus::Failed(ScriptError::Reference {
			offset: job.word(4),
		}),
		INCOMPATIBLE => StepStatus::Failed(ScriptError::NativeContinuation(
			native::BindingId(job.number(8)),
		)),
		WORK_LIMIT => StepStatus::Failed(ScriptError::NativeWorkLimit(
			native::BindingId(job.number(8)),
		)),
		TYPE => StepStatus::Failed(ScriptError::Type),
		RANGE => StepStatus::Failed(ScriptError::Range),
		LOAD_FAILED => StepStatus::Failed(ScriptError::ModuleLoad {
			offset: job.word(4),
		}),
		LINK_FAILED => StepStatus::Failed(ScriptError::ModuleLink {
			offset: job.word(4),
		}),
		NATIVE_OBJECT => StepStatus::Failed(ScriptError::NativeObject(
			native::BindingId(job.number(8)),
		)),
		_ => return None,
	})
}

pub(crate) fn catchable(phase: u8) -> bool {
	matches!(
		phase,
		THROW | TYPE | REFERENCE | RANGE | SYNTAX | LOAD_FAILED | LINK_FAILED
	)
}

pub(crate) fn error_operand(
	heap: &Heap<'_>,
	operand: Record,
) -> Option<ScriptError> {
	if operand.data[0] != intrinsic::ERROR_OBJECT {
		return None;
	}
	match status(&heap.read(operand.edges[1])) {
		Some(StepStatus::Failed(error)) => Some(error),
		_ => None,
	}
}

pub(crate) fn error_class(phase: u8) -> error::Class {
	match phase {
		REFERENCE => error::Class::Reference,
		SYNTAX | LINK_FAILED => error::Class::Syntax,
		TYPE | LOAD_FAILED => error::Class::Type,
		RANGE => error::Class::Range,
		_ => unreachable!(),
	}
}

pub(crate) fn error_phase(class: error::Class) -> u8 {
	match class {
		error::Class::Reference => REFERENCE,
		error::Class::Syntax => SYNTAX,
		error::Class::Type => TYPE,
		error::Class::Range => RANGE,
		_ => THROW,
	}
}

fn called(heap: &Heap<'_>, job: &Record) -> bool {
	heap.get(job.edges[ACTIVATION]).is_some_and(|frame| {
		matches!(
			frame.data[0],
			SCRIPT_ACTIVATION | PROMISE_ACTIVATION | GENERATOR_ACTIVATION
		)
	})
}

fn raise_runtime(heap: &Heap<'_>, job: &mut Record, phase: u8) {
	if job.edges[STACK] == Id::NONE && !called(heap, job) {
		stop(job, phase);
	} else {
		job.data[0] = UNWIND;
		job.data[EXCEPTION] = phase;
		job.edges[NATIVE] = Id::NONE;
	}
}

fn finish_throw(heap: &Heap<'_>, job: &mut Record, operand_id: Id) {
	let operand = heap.read(operand_id);
	if operand.data[0] == intrinsic::ERROR_OBJECT {
		let error = heap.read(operand.edges[1]);
		stop(job, error.data[0]);
		job.data[4..16].copy_from_slice(&error.data[4..16]);
	} else {
		stop(job, THROW);
		Value::decode(&operand).unwrap().encode(job);
	}
	job.edges[NATIVE] = operand_id;
}

fn raise_operand(heap: &Heap<'_>, job: &mut Record, operand: Id, rest: Id) {
	job.edges[STACK] = rest;
	if rest == Id::NONE && !called(heap, job) {
		finish_throw(heap, job, operand);
	} else {
		job.data[0] = UNWIND;
		job.data[EXCEPTION] = THROW;
		job.edges[NATIVE] = operand;
	}
}

fn begin_return(
	heap: &mut Heap<'_>,
	job: &mut Record,
	operand: Id,
	rest: Id,
) -> Result<(), MemoryError> {
	if rest == Id::NONE {
		if let Some(context) = running_generator(heap, job) {
			let value = heap
				.get(operand)
				.unwrap_or_else(|| Record::new(Kind::Operand));
			let result = crate::iterator_object::result(heap, value, true)?;
			generator::end(heap, context);
			return_from_call(heap, job, Ok(result));
			return Ok(());
		}
		if job.data[ASYNC_JOB] != 0 && !called(heap, job) {
			stop(job, COMPLETE);
			job.edges[NATIVE] = operand;
		} else {
			let value = heap
				.get(operand)
				.unwrap_or_else(|| Record::new(Kind::Operand));
			return_from_call(heap, job, Ok(value));
		}
	} else {
		job.edges[STACK] = rest;
		job.data[0] = UNWIND;
		job.data[EXCEPTION] = RETURN_COMPLETION;
		job.edges[NATIVE] = operand;
	}
	Ok(())
}

fn materialize_error(
	heap: &mut Heap<'_>,
	job: &Record,
) -> Result<Id, MemoryError> {
	if job.edges[NATIVE] != Id::NONE {
		return Ok(job.edges[NATIVE]);
	}
	heap.require(2)?;
	let value = error_argument(heap, job.data[EXCEPTION], *job)?;
	heap.allocate(value)
}

pub(crate) fn error_argument(
	heap: &mut Heap<'_>,
	phase: u8,
	source: Record,
) -> Result<Record, MemoryError> {
	let mut error = Record::new(Kind::ErrorObject);
	error.data[0] = if catchable(phase) { phase } else { TYPE };
	error.data[4..16].copy_from_slice(&source.data[4..16]);
	let error = heap.allocate(error)?;
	Ok(object::from_id(heap, error).unwrap())
}

pub(crate) fn reject_job_result(heap: &mut Heap<'_>, promise: Id, job: Record) {
	if let Some(value) = heap.get(job.edges[NATIVE]) {
		promise::settle_value(heap, promise, value, true);
	} else {
		promise::reject_phase(heap, promise, job.data[0], job);
	}
}

fn unwind(heap: &mut Heap<'_>, job: &mut Record) -> Result<(), MemoryError> {
	let completion = job.data[EXCEPTION];
	let stack = job.edges[STACK];
	if let Some(entry) = heap.get(stack) {
		if entry.kind != Kind::Handler
			|| entry.data[0] == FINALLY_COMPLETION
			|| (!catchable(completion) && entry.data[0] == CATCH_HANDLER)
		{
			if entry.kind == Kind::Handler
				&& entry.data[0] == FINALLY_COMPLETION
				&& matches!(completion, BREAK_COMPLETION | CONTINUE_COMPLETION)
			{
				normalize_branch_undefined(heap, job.edges[NATIVE]);
			}
			job.edges[STACK] = entry.edges[0];
			return Ok(());
		}
		if entry.data[0] == ITERATOR_CLOSE_HANDLER {
			if catchable(entry.data[HANDLER_RESULT]) {
				resume_iterator_close(heap, job, entry)?;
			} else {
				job.edges[STACK] = entry.edges[0];
			}
			return Ok(());
		}
		if entry.data[0] == ASYNC_FROM_SYNC_HANDLER {
			if catchable(completion) {
				await_rejected_completion(heap, job, entry.edges[0])?;
			} else {
				job.edges[STACK] = entry.edges[0];
			}
			return Ok(());
		}
		if entry.data[0] == THENABLE_GETTER_HANDLER {
			job.edges[STACK] = entry.edges[0];
			if catchable(completion) {
				let reason = heap.get(job.edges[NATIVE]);
				thenable::reject(
					heap,
					entry.edges[3],
					reason,
					completion,
					*job,
				);
				job.edges[ACTIVE] = entry.edges[1];
				job.edges[NATIVE] = entry.edges[2];
				job.data[0] = RUN;
				job.data[EXCEPTION] = 0;
			}
			return Ok(());
		}
		if entry.data[0] == ARRAY_ITERATOR_HANDLER {
			crate::iterator_object::abort_getter(heap, entry.edges[1]);
			job.edges[STACK] = entry.edges[0];
			return Ok(());
		}
		if entry.data[0] == ITERATOR_HELPER_HANDLER {
			crate::iterator_helper::finish(heap, entry.edges[1], true);
			job.edges[STACK] = entry.edges[0];
			return Ok(());
		}
		if entry.data[0] == REGEXP_ITERATOR_HANDLER {
			crate::regexp::derived::iterator::finish(heap, entry.edges[1]);
			job.edges[STACK] = entry.edges[0];
			return Ok(());
		}
		if entry.data[0] == PROMISE_REJECTION_HANDLER {
			if catchable(completion) {
				let reason = materialize_error(heap, job)?;
				let state = entry.edges[2];
				if heap.read(state).kind == Kind::PromiseStatic {
					promise::statics::reject_callback(heap, state, reason);
				} else {
					crate::combinator::reject(heap, state, reason);
				}
				job.edges[ACTIVE] = entry.edges[1];
				job.edges[NATIVE] = entry.edges[3];
				job.data[0] = RUN;
				job.data[EXCEPTION] = 0;
			}
			job.edges[STACK] = entry.edges[0];
			return Ok(());
		}
		if entry.data[0] == IMPORT_REJECTION_HANDLER {
			if catchable(completion) {
				let target = heap.allocate(Record::new(Kind::Promise))?;
				if let Some(reason) = heap.get(job.edges[NATIVE]) {
					promise::settle_value(heap, target, reason, true);
				} else {
					promise::reject_phase(heap, target, completion, *job);
				}
				let slot = entry.edges[2];
				let mut value = promise::operand(target);
				value.edges[0] = heap.read(slot).edges[0];
				heap.write(slot, value);
				job.edges[STACK] = slot;
				job.edges[ACTIVE] = heap.read(entry.edges[1]).edges[0];
				job.edges[NATIVE] = Id::NONE;
				job.data[0] = RUN;
				job.data[EXCEPTION] = 0;
			} else {
				job.edges[STACK] = entry.edges[0];
			}
			return Ok(());
		}
		if entry.data[0] == REACTION_REJECTION_HANDLER {
			if catchable(completion) {
				heap.require(5)?;
				let reason = materialize_error(heap, job)?;
				invoke_reaction_settlement(
					heap,
					job,
					entry.edges[2],
					heap.read(reason),
					true,
				)?;
			} else {
				job.edges[STACK] = entry.edges[0];
			}
			return Ok(());
		}
		if entry.data[0] == ARRAY_JOIN_HANDLER {
			array::set_joining(heap, entry.edges[1], false);
			job.edges[STACK] = entry.edges[0];
			return Ok(());
		}
		if entry.data[0] == SWITCH_HANDLER {
			job.edges[STACK] = entry.edges[0];
			if matches!(completion, BREAK_COMPLETION | CONTINUE_COMPLETION) {
				let target = branch_target_id(heap, job.edges[NATIVE]);
				if completion == BREAK_COMPLETION && target == Id::NONE {
					if let Some(slot) = nearest_completion(heap, entry.edges[0])
					{
						let branch = heap.read(job.edges[NATIVE]);
						if branch.data[0] != COMPLETION_EMPTY {
							write_branch_to_completion(heap, slot, branch);
						}
					}
					enter_handler(heap, job, entry);
				} else {
					normalize_branch_undefined(heap, job.edges[NATIVE]);
				}
			}
			return Ok(());
		}
		if entry.data[0] == LABEL_HANDLER {
			job.edges[STACK] = entry.edges[0];
			if completion == BREAK_COMPLETION {
				let target = branch_target_id(heap, job.edges[NATIVE]);
				if target == entry.edges[4] {
					if let Some(slot) = nearest_completion(heap, entry.edges[0])
					{
						let branch = heap.read(job.edges[NATIVE]);
						write_branch_to_completion(heap, slot, branch);
					}
					enter_handler(heap, job, entry);
				}
			}
			return Ok(());
		}
		if matches!(entry.data[0], LOOP_HANDLER | BINDING_ITERATOR_HANDLER) {
			let target =
				if matches!(completion, BREAK_COMPLETION | CONTINUE_COMPLETION)
				{
					branch_target_id(heap, job.edges[NATIVE])
				} else {
					Id::NONE
				};
			let matching_loop = entry.data[0] == LOOP_HANDLER
				&& matches!(completion, BREAK_COMPLETION | CONTINUE_COMPLETION)
				&& (target == Id::NONE || target == entry.edges[4]);
			if !(completion == CONTINUE_COMPLETION && matching_loop)
				&& let Some(state) =
					heap.get(entry.edges[0]).and_then(|entry| {
						crate::iteration::protocol(entry).or_else(|| {
							crate::generator_delegation::close_protocol(entry)
						})
					})
				&& crate::iterator_protocol::closeable(heap, state)
			{
				begin_iterator_close(
					heap, job, stack, entry, state, completion,
				)?;
				return Ok(());
			}
			let loop_slot = if entry.data[0] == LOOP_HANDLER {
				nearest_completion(heap, entry.edges[0])
			} else {
				None
			};
			if !matching_loop {
				if let Some(slot) = loop_slot
					&& matches!(
						completion,
						BREAK_COMPLETION | CONTINUE_COMPLETION
					) {
					fill_branch_from_slot(heap, job.edges[NATIVE], slot);
				}
				job.edges[STACK] = entry.edges[0];
				if matches!(completion, BREAK_COMPLETION | CONTINUE_COMPLETION)
				{
					normalize_branch_undefined(heap, job.edges[NATIVE]);
				}
				return Ok(());
			}
			let mut entry = entry;
			match completion {
				BREAK_COMPLETION => {
					if let Some(slot) = loop_slot {
						let branch = heap.read(job.edges[NATIVE]);
						if branch.data[0] != COMPLETION_EMPTY {
							write_branch_to_completion(heap, slot, branch);
						} else if heap.read(slot).data[0] == COMPLETION_EMPTY {
							write_completion_undefined(heap, slot);
						}
					}
					job.edges[STACK] = entry.edges[0];
					enter_handler(heap, job, entry);
				}
				CONTINUE_COMPLETION => {
					if let Some(slot) = loop_slot {
						let branch = heap.read(job.edges[NATIVE]);
						if branch.data[0] != COMPLETION_EMPTY {
							write_branch_to_completion(heap, slot, branch);
						}
					}
					entry.edges[1] = entry.edges[3];
					enter_handler(heap, job, entry);
				}
				_ => job.edges[STACK] = entry.edges[0],
			}
			return Ok(());
		}
		if entry.data[0] == FINALLY_HANDLER {
			let mut pending = entry;
			pending.data[0] = FINALLY_COMPLETION;
			pending.data[HANDLER_RESULT] = completion;
			pending.data[4..16].copy_from_slice(&job.data[4..16]);
			pending.edges[3] = job.edges[NATIVE];
			heap.write(stack, pending);
			enter_handler(heap, job, entry);
			return Ok(());
		}
		let operand = materialize_error(heap, job)?;
		let mut value = heap.read(operand);
		value.edges[0] = entry.edges[0];
		heap.write(operand, value);
		job.edges[STACK] = operand;
		enter_handler(heap, job, entry);
		return Ok(());
	}
	if completion == RETURN_COMPLETION {
		begin_return(heap, job, job.edges[NATIVE], Id::NONE)?;
	} else if called(heap, job) {
		let operand = materialize_error(heap, job)?;
		if let Some(context) = running_generator(heap, job) {
			generator::end(heap, context);
		}
		return_from_call(heap, job, Err(heap.read(operand)));
	} else if job.data[EXCEPTION] == THROW {
		finish_throw(heap, job, job.edges[NATIVE]);
	} else {
		stop(job, job.data[EXCEPTION]);
	}
	Ok(())
}

fn begin_iterator_close(
	heap: &mut Heap<'_>,
	job: &mut Record,
	stack: Id,
	previous: Record,
	state: Id,
	completion: u8,
) -> Result<(), MemoryError> {
	heap.require(2)?;
	let mut instruction = Record::new(Kind::Instruction);
	instruction.data[0] = Op::CloseIteration as u8;
	instruction.edges[2] = state;
	let mut handler = Record::new(Kind::Handler);
	handler.data[0] = ITERATOR_CLOSE_HANDLER;
	handler.data[HANDLER_RESULT] = completion;
	handler.data[DELAY_CLOSE_REJECTION] = u8::from(
		crate::iterator_protocol::closes_on_rejection(heap.read(state)),
	);
	handler.data[4..16].copy_from_slice(&job.data[4..16]);
	handler.edges[0] = stack;
	handler.edges[1] = heap.allocate(instruction)?;
	handler.edges[2] = previous.edges[2];
	handler.edges[3] = job.edges[NATIVE];
	job.edges[STACK] = heap.allocate(handler)?;
	crate::iterator_protocol::begin_close(heap, state);
	enter_handler(heap, job, handler);
	Ok(())
}

fn restore_completion(job: &mut Record, handler: Record) {
	job.edges[STACK] = handler.edges[0];
	job.data[0] = UNWIND;
	job.data[EXCEPTION] = handler.data[HANDLER_RESULT];
	job.data[4..16].copy_from_slice(&handler.data[4..16]);
	job.edges[NATIVE] = handler.edges[3];
}

fn resume_iterator_close(
	heap: &mut Heap<'_>,
	job: &mut Record,
	handler: Record,
) -> Result<(), MemoryError> {
	if handler.data[DELAY_CLOSE_REJECTION] == 0 {
		restore_completion(job, handler);
	} else {
		let mut continuation = *job;
		restore_completion(&mut continuation, handler);
		await_rejected_completion(heap, &mut continuation, handler.edges[0])?;
		*job = continuation;
	}
	Ok(())
}

fn await_rejected_completion(
	heap: &mut Heap<'_>,
	job: &mut Record,
	stack: Id,
) -> Result<(), MemoryError> {
	heap.require(3)?;
	let promise = heap.allocate(Record::new(Kind::Promise))?;
	if let Some(value) = heap.get(job.edges[NATIVE]) {
		promise::settle_value(heap, promise, value, true);
	} else {
		promise::reject_phase(heap, promise, job.data[EXCEPTION], *job);
	}
	let mut wait = Record::new(Kind::Instruction);
	wait.data[0] = Op::Await as u8;
	wait.edges[0] = job.edges[ACTIVE];
	let mut value = promise::operand(promise);
	value.edges[0] = stack;
	job.edges[STACK] = heap.allocate(value)?;
	job.edges[ACTIVE] = heap.allocate(wait)?;
	job.edges[NATIVE] = Id::NONE;
	job.data[0] = RUN;
	job.data[EXCEPTION] = 0;
	Ok(())
}

fn enter_handler(heap: &mut Heap<'_>, job: &mut Record, handler: Record) {
	if let Some(mut activation) = heap.get(job.edges[ACTIVATION]) {
		activation.edges[lexical::ACT_SCOPE] = handler.edges[2];
		heap.write(job.edges[ACTIVATION], activation);
	}
	job.edges[ACTIVE] = handler.edges[1];
	job.edges[NATIVE] = Id::NONE;
	job.data[0] = RUN;
}

fn advance<C>(
	heap: &mut Heap<'_>,
	job: &mut Record,
	task: &mut Record,
	graph: &mut Record,
	task_id: Id,
	host: &mut HostTick<'_, C>,
	budget: u64,
) -> Result<u64, MemoryError> {
	match job.data[0] {
		LEX => match syntax::step(heap, job.edges[ACTIVE])? {
			LexStep::Running => {}
			LexStep::Finished(tokens) => {
				let owner = job.edges[CODE];
				job.edges[ACTIVE] = if heap.read(owner).data[JSON_SOURCE] != 0 {
					compiler::start_mode(
						heap,
						tokens,
						owner,
						compiler::Mode::Json,
					)?
				} else {
					compiler::start(heap, tokens, owner)?
				};
				job.data[0] = COMPILE;
			}
			LexStep::Syntax(offset) => {
				let failure = syntax::lex_failure(
					heap,
					job.edges[ACTIVE],
					heap.read(job.edges[CODE]).data[JSON_SOURCE] != 0,
				);
				heap.set_syntax_failure(offset, failure.reason, failure.detail);
				syntax_error(job, offset);
			}
		},
		COMPILE => match compiler::step(heap, job.edges[ACTIVE])? {
			CompileStep::Running => {}
			CompileStep::Finished(code) => {
				let id = job.edges[CODE];
				let mut owner = heap.read(id);
				owner.edges[1] = code;
				heap.write(id, owner);
				job.edges[ACTIVE] = code;
				job.data[0] = LINK_PREPARE;
			}
			CompileStep::Syntax(offset, failure) => {
				heap.set_syntax_failure(offset, failure.reason, failure.detail);
				syntax_error(job, offset);
			}
		},
		LINK_PREPARE => {
			let pc = job.edges[ACTIVE];
			scope_step(heap, job, heap.read(pc), Op::OpenScope)?;
			if job.edges[ACTIVE] != pc {
				let mut root = heap.read(pc);
				let scope = current_scope(heap, job);
				root.edges[3] = scope;
				heap.write(pc, root);
				let aliases = root.edges[2];
				if aliases == Id::NONE {
					begin_import_phase(heap, job, LOAD);
				} else {
					let mut environment = heap.read(scope);
					environment.edges[lexical::EXPORT_ALIASES] = aliases;
					heap.write(scope, environment);
					job.edges[ACTIVE] = aliases;
					job.data[0] = EXPORT_PREPARE;
				}
			}
		}
		EXPORT_PREPARE => {
			let alias = job.edges[ACTIVE];
			if alias == Id::NONE {
				begin_import_phase(heap, job, LOAD);
			} else {
				let scope = module_scope(heap, job);
				match linking::validate_alias(
					heap,
					scope,
					alias,
					&mut job.edges[NATIVE],
				)? {
					linking::Validation::Pending => {}
					linking::Validation::Ready => {
						job.edges[NATIVE] = Id::NONE;
						job.edges[ACTIVE] = heap.read(alias).edges[0];
					}
					linking::Validation::Syntax(offset) => {
						stop(job, SYNTAX);
						job.set_word(4, offset);
					}
				}
			}
		}
		LOAD => load_module_step(heap, job, task, graph)?,
		LINK => link_step(heap, job, task)?,
		DEPENDENCIES | DEPENDENCY_CHECK | DEPENDENCY_WAIT => {
			evaluate_dependencies(heap, job, task, task_id, graph)?;
		}
		AWAIT => resume_await(heap, job),
		UNWIND => unwind(heap, job)?,
		RUN => {
			if job.edges[ACTIVE] == Id::NONE {
				job.data[0] = COMPLETE;
				return Ok(1);
			}
			let instruction = heap.read(job.edges[ACTIVE]);
			let op = Op::decode(instruction.data[0]).unwrap();
			if matches!(
				op,
				Op::Call | Op::Construct | Op::ResolveName | Op::SetName
			) {
				return invoke(heap, job, task, graph, host, instruction, op);
			}
			if matches!(
				op,
				Op::OpenScope
					| Op::CloseScope
					| Op::Initialize
					| Op::BindParameter
					| Op::CloneLoopScope
			) {
				scope_step(heap, job, instruction, op)?;
				return Ok(1);
			}
			if op == Op::DynamicImport {
				execute_dynamic_import(heap, job, graph, instruction)?;
				return Ok(1);
			}
			if op == Op::ImportMeta {
				job.edges[STACK] = module::import_meta(
					heap,
					instruction.edges[2],
					job.edges[STACK],
				)?;
				job.edges[ACTIVE] = instruction.edges[0];
				return Ok(1);
			}
			if op == Op::AsyncGeneratorContinue {
				continue_async_generator(heap, graph, job, *task)?;
				return Ok(1);
			}
			if op == Op::AsyncGeneratorResolve {
				resolve_async_generator(
					heap,
					job,
					task.edges[module::TASK_IMPORT],
				)?;
				return Ok(1);
			}
			if op == Op::Await {
				let slot = job.edges[STACK];
				let mut awaited = heap.read(slot);
				if prepare_awaitable(heap, job, slot, awaited)? {
					return Ok(1);
				}
				let continuation = if has_evaluation_parent(task) {
					reaction::reserve_queue(heap, 2)?;
					module::detach_evaluation(heap, graph, task)?
				} else {
					task_id
				};
				reaction::wait(heap, continuation, awaited)?;
				intrinsic::detach_receiver(&mut awaited);
				heap.write(slot, awaited);
				if task.data[0] != module::ASYNC_TASK
					|| task.edges[module::PARENTS] == Id::NONE
				{
					task.edges[module::KEPT_OBJECTS] = Id::NONE;
				}
				job.data[0] = AWAIT;
				job.data[EXCEPTION] = 0;
				return Ok(1);
			}
			if op == Op::ReactionResult {
				let id = job.edges[STACK];
				let value = heap.read(id);
				if let Some(capability) =
					reaction::capability(heap, task.edges[module::TASK_IMPORT])
				{
					invoke_reaction_settlement(
						heap, job, capability, value, false,
					)?;
					return Ok(1);
				}
				let progress = reaction::complete(
					heap,
					task.edges[module::TASK_IMPORT],
					value,
					&mut job.edges[NATIVE],
				)?;
				let lookup = job.edges[NATIVE];
				if drive_thenable(heap, job, lookup, lookup, progress)?
					.is_none()
				{
					return Ok(1);
				}
				job.edges[STACK] = value.edges[0];
				job.edges[ACTIVE] = instruction.edges[0];
				job.edges[NATIVE] = Id::NONE;
				return Ok(1);
			}
			if matches!(op, Op::GetIndex | Op::SetIndex | Op::DefineIndex) {
				index_property(heap, job, instruction, op)?;
				return Ok(1 + array::skip_before(
					heap,
					job.edges[NATIVE],
					budget - 1,
				));
			}
			if op == Op::UpdateValue {
				prepare_update(heap, job, instruction)?;
				return Ok(1);
			}
			if op == Op::InstanceOf {
				instance_of(heap, job, instruction)?;
				return Ok(1);
			}
			if op == Op::InstanceOfValue {
				instance_value(heap, job, instruction)?;
				return Ok(1);
			}
			if op == Op::HasProperty {
				property_membership(heap, job, instruction)?;
				return Ok(1);
			}
			if matches!(op, Op::DefineClassMethod | Op::DefineClassIndex) {
				define_class_method(heap, job, instruction)?;
				return Ok(1);
			}
			if matches!(op, Op::DeleteProperty | Op::DeleteIndex) {
				delete_property_operation(heap, job, instruction, op)?;
				return Ok(1);
			}
			if matches!(
				op,
				Op::CreateArray | Op::ArrayInsert | Op::ArrayElision
			) {
				array_literal(heap, job, instruction, op)?;
				return Ok(1);
			}
			if matches!(op, Op::SpreadArray | Op::SpreadArgument) {
				spread_array(heap, job, instruction, op)?;
				return Ok(1);
			}
			if op == Op::CreateObject {
				job.edges[STACK] = object::create(heap, job.edges[STACK])?;
				job.edges[ACTIVE] = instruction.edges[0];
				return Ok(1);
			}
			if op == Op::SetPrototype {
				let value = heap.read(job.edges[STACK]);
				let target_slot = value.edges[0];
				let target = heap.read(target_slot);
				let target_id = object::operand_id(target).unwrap();
				let value = intrinsic::materialize_object(heap, value)?;
				if value.data[0] == intrinsic::PRIMITIVE {
					if matches!(Value::decode(&value), Some(Value::Null)) {
						object::set_prototype(heap, target_id, Id::NONE);
					}
				} else if let Some(parent) = object::operand_id(value) {
					object::set_prototype(heap, target_id, parent);
				}
				job.edges[STACK] = target_slot;
				job.edges[ACTIVE] = instruction.edges[0];
				return Ok(1);
			}
			if matches!(op, Op::DefineProperty | Op::SetProperty) {
				let rhs = heap.read(job.edges[STACK]);
				let target = property_owner_operand(heap, rhs.edges[0], None)?;
				if target.kind == Kind::SuperReference {
					set_super_property(
						heap,
						job,
						instruction,
						rhs.edges[0],
						linking::Name::from_instruction(instruction).into(),
					)?;
				} else if target.data[0] == intrinsic::ARRAY
					&& named(heap, instruction, b"length")
				{
					assign_array_length(heap, job, instruction, target, rhs)?;
				} else if object::stores_properties(target)
					|| matches!(op, Op::DefineProperty | Op::SetProperty)
						&& target.data[0] == intrinsic::BUILTIN_FUNCTION
						&& intrinsic::Builtin::from_operand(target)
							== Some(intrinsic::Builtin::Object)
						&& target.edges[1] == Id::NONE
					|| op == Op::SetProperty
						&& (matches!(
							target.data[0],
							intrinsic::TEXT
								| intrinsic::SYMBOL
								| intrinsic::BIGINT
								| intrinsic::PROXY
						) || crate::number::primitive(target).is_some()
							|| crate::boolean::primitive(target).is_some())
				{
					object_property(
						heap,
						job,
						rhs.edges[0],
						instruction,
						op,
						linking::Name::from_instruction(instruction),
					)?;
				} else {
					raise_runtime(heap, job, TYPE);
				}
				return Ok(1);
			}
			if op == Op::GetProperty {
				let target = property_owner_operand(
					heap,
					job.edges[STACK],
					Some(instruction),
				)?;
				match target.data[0] {
					intrinsic::MODULE_NAMESPACE => {
						namespace_property(
							heap,
							job,
							target,
							instruction,
							linking::Name::from_instruction(instruction),
						)?;
						return Ok(1);
					}
					tag if matches!(
						tag,
						intrinsic::TEXT
							| intrinsic::SYMBOL
							| intrinsic::BIGINT
							| intrinsic::PROXY
					) || object::stores_properties(target)
						|| crate::number::primitive(target).is_some()
						|| crate::boolean::primitive(target).is_some()
						|| target.kind == Kind::SuperReference =>
					{
						object_property(
							heap,
							job,
							job.edges[STACK],
							instruction,
							op,
							linking::Name::from_instruction(instruction),
						)?;
						return Ok(1);
					}
					_ => {}
				}
			}
			if coerce_operator_operands(heap, job, op)? {
				return Ok(1);
			}
			if bigint_operator(heap, job, instruction, op)? {
				return Ok(1);
			}
			if op == Op::Add || is_equality(op) || is_relational(op) {
				let right = heap.read(job.edges[STACK]);
				let left = heap.read(right.edges[0]);
				let left_tag = left.data[0];
				let right_tag = right.data[0];
				if op == Op::Add {
					if (left_tag == intrinsic::TEXT
						&& matches!(
							right_tag,
							intrinsic::TEXT | intrinsic::PRIMITIVE
						))
						|| (right_tag == intrinsic::TEXT
							&& left_tag == intrinsic::PRIMITIVE)
					{
						concat_text(heap, job, instruction, left, right)?;
						return Ok(1);
					}
				} else if left_tag == intrinsic::TEXT
					&& right_tag == intrinsic::TEXT
				{
					compare_text(heap, job, instruction, op, left, right)?;
					return Ok(1);
				}
			}
			if coerce_numeric_text(heap, job, op)? {
				return Ok(1);
			}
			execute(heap, job, task, instruction, op)?;
		}
		_ => unreachable!(),
	}
	Ok(1)
}

fn invoke_reaction_settlement(
	heap: &mut Heap<'_>,
	job: &mut Record,
	capability: Id,
	mut argument: Record,
	rejected: bool,
) -> Result<(), MemoryError> {
	heap.require(3)?;
	let mut callback =
		promise::capability::settlement(heap, capability, rejected);
	intrinsic::detach_receiver(&mut callback);
	intrinsic::detach_receiver(&mut argument);
	callback.edges[0] = Id::NONE;
	argument.edges[0] = heap.allocate(callback)?;
	let stack = heap.allocate(argument)?;
	install_call(heap, job, stack, Id::NONE, 1, Op::Call)?;
	job.data[0] = RUN;
	job.data[EXCEPTION] = 0;
	Ok(())
}

fn numeric_operator(op: Op) -> Option<bool> {
	match op {
		Op::Positive | Op::Negative | Op::BitNot | Op::UpdateValue => {
			Some(true)
		}
		Op::Subtract
		| Op::Multiply
		| Op::Divide
		| Op::Remainder
		| Op::Exponent
		| Op::BitAnd
		| Op::BitOr
		| Op::BitXor
		| Op::LeftShift
		| Op::RightShift
		| Op::UnsignedRightShift => Some(false),
		op if is_relational(op) || is_loose_equality(op) => Some(false),
		_ => None,
	}
}

fn coerce_operator_operands(
	heap: &mut Heap<'_>,
	job: &mut Record,
	op: Op,
) -> Result<bool, MemoryError> {
	let unary = match numeric_operator(op) {
		Some(unary) => unary,
		None if op == Op::Add => false,
		_ => return Ok(false),
	};
	let top = job.edges[STACK];
	let right = heap.read(top);
	let primitive_peer = |operand: Record| {
		matches!(
			operand.data[0],
			intrinsic::TEXT | intrinsic::SYMBOL | intrinsic::BIGINT
		) || operand.data[0] == intrinsic::PRIMITIVE
			&& matches!(
				Value::decode(&operand),
				Some(Value::Number(_) | Value::Boolean(_))
			)
	};
	let loose_equality = is_loose_equality(op);
	let hint = if loose_equality || op == Op::Add {
		Hint::Default
	} else {
		Hint::Number
	};
	let left = (!unary).then(|| heap.read(right.edges[0]));
	if let Some(left) = left {
		if (!loose_equality || primitive_peer(right))
			&& coerce_object_operand(heap, job, right.edges[0], left, hint)?
		{
			return Ok(true);
		}
		if left.data[0] == intrinsic::SYMBOL
			&& !loose_equality
			&& op != Op::Add
			&& !is_relational(op)
		{
			raise_runtime(heap, job, TYPE);
			return Ok(true);
		}
		if loose_equality && !primitive_peer(left) {
			return Ok(false);
		}
	}
	if coerce_object_operand(heap, job, top, right, hint)? {
		return Ok(true);
	}
	if !loose_equality
		&& (right.data[0] == intrinsic::SYMBOL
			|| left.is_some_and(|value| value.data[0] == intrinsic::SYMBOL))
	{
		raise_runtime(heap, job, TYPE);
		return Ok(true);
	}
	Ok(false)
}

fn coerce_object_operand(
	heap: &mut Heap<'_>,
	job: &mut Record,
	slot: Id,
	operand: Record,
	hint: Hint,
) -> Result<bool, MemoryError> {
	if !crate::coercion::supports_object(operand) {
		return Ok(false);
	}
	let cursor = job.edges[NATIVE];
	if cursor == Id::NONE {
		job.edges[NATIVE] = crate::coercion::start(heap, operand, hint)?;
		return Ok(true);
	}
	let Some(mut primitive) = continue_coercion(heap, job, cursor, cursor)?
	else {
		return Ok(true);
	};
	job.edges[NATIVE] = Id::NONE;
	primitive.edges[0] = operand.edges[0];
	heap.write(slot, primitive);
	Ok(true)
}

fn format_integer_slot(
	heap: &mut Heap<'_>,
	job: &mut Record,
	slot: Id,
	value: Record,
) -> Result<bool, MemoryError> {
	if value.data[0] != intrinsic::BIGINT {
		return Ok(false);
	}
	let cursor = job.edges[NATIVE];
	if cursor == Id::NONE {
		job.edges[NATIVE] =
			crate::bigint::format::start(heap, heap.read(value.edges[1]), 10)?;
	} else if let Some(text) = crate::bigint::format::step(heap, cursor)? {
		let mut operand = text::operand(text);
		operand.edges[0] = value.edges[0];
		heap.write(slot, operand);
		job.edges[NATIVE] = Id::NONE;
	}
	Ok(true)
}

fn coerce_property_operand(
	heap: &mut Heap<'_>,
	job: &mut Record,
	slot: Id,
	value: Record,
) -> Result<bool, MemoryError> {
	Ok(coerce_object_operand(heap, job, slot, value, Hint::String)?
		|| format_integer_slot(heap, job, slot, value)?)
}

fn drive_own_values_step(
	heap: &mut Heap<'_>,
	job: &mut Record,
	outer: Id,
	state: Id,
	step: crate::own_values::Step,
) -> Result<Option<Record>, MemoryError> {
	use crate::own_values::Step;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::OwnValueResult as u8;
	resume.edges[0] = job.edges[ACTIVE];
	resume.edges[1] = outer;
	resume.edges[2] = state;
	match step {
		Step::Pending => Ok(None),
		Step::Done(result) => Ok(Some(result)),
		Step::Uninitialized => {
			raise_runtime(heap, job, REFERENCE);
			Ok(None)
		}
		Step::ReadGetter { getter, receiver } => {
			call_and_resume(heap, job, resume, getter, receiver, None)?;
			Ok(None)
		}
		Step::ProxyKeys { proxy, mode } => {
			heap.require(1)?;
			let next = heap.allocate(resume)?;
			start_proxy_keys(heap, job, next, proxy, mode)?;
			Ok(None)
		}
		Step::ProxyDescriptor { proxy, key } => {
			heap.require(1)?;
			let next = heap.allocate(resume)?;
			start_proxy_descriptor(
				heap,
				job,
				next,
				proxy,
				key,
				crate::proxy::descriptor::Query::Descriptor,
			)?;
			if job.data[0] == RUN {
				crate::own_values::expect_proxy_descriptor(heap, state);
			}
			Ok(None)
		}
		Step::ProxyGet { proxy, key } => {
			heap.require(1)?;
			let next = heap.allocate(resume)?;
			start_proxy_get(heap, job, next, proxy, key, proxy, false)?;
			Ok(None)
		}
	}
}

fn execute_dynamic_import(
	heap: &mut Heap<'_>,
	job: &mut Record,
	graph: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	let top = job.edges[STACK];
	let state = job.edges[NATIVE];
	if state != Id::NONE {
		let slot = heap.read(top).edges[2];
		let payload = match import_options::step(heap, state)? {
			import_options::Step::Pending => return Ok(()),
			import_options::Step::OwnValue { cursor, step } => {
				drive_own_values_step(heap, job, state, cursor, step)?;
				return Ok(());
			}
			import_options::Step::Uninitialized => {
				raise_runtime(heap, job, REFERENCE);
				return Ok(());
			}
			import_options::Step::Invalid => Id::NONE,
			import_options::Step::Ready(payload) => payload,
		};
		module::finish_dynamic_import(heap, graph, instruction, slot, payload)?;
		job.edges[STACK] = slot;
		job.edges[ACTIVE] = instruction.edges[0];
		job.edges[NATIVE] = Id::NONE;
		return Ok(());
	}
	let has_options = instruction.data[compiler::IMPORT_OPTIONS] != 0;
	let slot = if has_options {
		heap.read(top).edges[0]
	} else {
		top
	};
	let specifier = heap.read(slot);
	if !matches!(specifier.data[0], intrinsic::PRIMITIVE | intrinsic::TEXT) {
		heap.require(4)?;
		guard_import_rejection(heap, job, slot)?;
		let mut resume = Record::new(Kind::Instruction);
		resume.data[0] = Op::ImportSpecifierValue as u8;
		return request_conversion(heap, job, resume, Op::ToString, specifier);
	}
	let options = heap.read(top);
	if !has_options || import_options::is_undefined(options) {
		module::dynamic_import(heap, graph, instruction, slot)?;
	} else if crate::coercion::is_primitive(options) {
		module::finish_dynamic_import(
			heap,
			graph,
			instruction,
			slot,
			Id::NONE,
		)?;
	} else {
		heap.require(
			6 + 3 * u32::from(specifier.data[0] == intrinsic::PRIMITIVE),
		)?;
		let state = import_options::start(heap, specifier)?;
		guard_import_rejection(heap, job, slot)?;
		let mut resume = Record::new(Kind::Instruction);
		resume.data[0] = Op::ImportWithValue as u8;
		resume.edges[0] = job.edges[ACTIVE];
		resume.edges[2] = state;
		let resume = heap.allocate(resume)?;
		return schedule_named_read(heap, job, resume, options, "with");
	}
	job.edges[STACK] = slot;
	job.edges[ACTIVE] = instruction.edges[0];
	Ok(())
}

fn guard_import_rejection(
	heap: &mut Heap<'_>,
	job: &mut Record,
	slot: Id,
) -> Result<(), MemoryError> {
	let mut guard = Record::new(Kind::Handler);
	guard.data[0] = IMPORT_REJECTION_HANDLER;
	guard.edges[0] = job.edges[STACK];
	guard.edges[1] = job.edges[ACTIVE];
	guard.edges[2] = slot;
	job.edges[STACK] = heap.allocate(guard)?;
	Ok(())
}

fn prepare_awaitable(
	heap: &mut Heap<'_>,
	job: &mut Record,
	slot: Id,
	value: Record,
) -> Result<bool, MemoryError> {
	let lookup = job.edges[NATIVE];
	if lookup != Id::NONE {
		let progress = thenable::step(heap, lookup)?;
		if let Some(target) =
			drive_thenable(heap, job, lookup, lookup, progress)?
		{
			let mut awaited = promise::operand(target);
			awaited.edges[0] = value.edges[0];
			heap.write(slot, awaited);
			job.edges[NATIVE] = Id::NONE;
		}
		return Ok(true);
	}
	if value.data[0] == intrinsic::PROMISE {
		return Ok(false);
	}
	if let Some((receiver, property)) = thenable::probe(heap, value) {
		job.edges[NATIVE] = thenable::wrap(heap, receiver, property)?;
		return Ok(true);
	}
	Ok(false)
}

fn drive_thenable(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	lookup: Id,
	step: thenable::Step,
) -> Result<Option<Id>, MemoryError> {
	match step {
		thenable::Step::Pending => Ok(None),
		thenable::Step::Done(target) => Ok(Some(target)),
		thenable::Step::Read(read) => {
			read_thenable_method(heap, job, frame, lookup, read)?;
			Ok(None)
		}
	}
}

fn read_thenable_method(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	lookup: Id,
	read: thenable::Read,
) -> Result<(), MemoryError> {
	heap.require(read.call_slots())?;
	let mut handler = Record::new(Kind::Handler);
	handler.data[0] = THENABLE_GETTER_HANDLER;
	handler.edges[0] = job.edges[STACK];
	handler.edges[1] = job.edges[ACTIVE];
	handler.edges[2] = frame;
	handler.edges[3] = lookup;
	let rest = heap.allocate(handler)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ThenableGetterResult as u8;
	resume.edges[0] = job.edges[ACTIVE];
	match read {
		thenable::Read::Getter { getter, receiver } => {
			job.edges[STACK] = rest;
			call_and_resume(heap, job, resume, getter, receiver, None)
		}
		thenable::Read::Proxy { target, receiver } => {
			let key = text::operand(text::ascii(heap, "then")?);
			request_proxy_builtin(
				heap,
				job,
				resume,
				rest,
				intrinsic::Builtin::ReflectGet,
				&[target, key, receiver],
			)
		}
	}
}

fn coerce_numeric_text(
	heap: &mut Heap<'_>,
	job: &mut Record,
	op: Op,
) -> Result<bool, MemoryError> {
	let Some(unary) = numeric_operator(op) else {
		return Ok(false);
	};
	let top = job.edges[STACK];
	let right = heap.read(top);
	let left = (!unary).then(|| heap.read(right.edges[0]));
	let (id, operand, other) = if let Some(left) = left
		&& left.data[0] == intrinsic::TEXT
	{
		(right.edges[0], left, Some(right))
	} else if right.data[0] == intrinsic::TEXT {
		(top, right, left)
	} else {
		return Ok(false);
	};
	if is_loose_equality(op)
		&& !other.is_some_and(|value| {
			value.data[0] == intrinsic::PRIMITIVE
				&& matches!(
					Value::decode(&value),
					Some(Value::Number(_) | Value::Boolean(_))
				)
		}) {
		return Ok(false);
	}
	if job.edges[NATIVE] == Id::NONE {
		job.edges[NATIVE] = syntax::start_numeric(heap, operand.edges[1])?;
	} else {
		let value = match syntax::step_numeric(heap, job.edges[NATIVE]) {
			syntax::NumericStep::Running => return Ok(true),
			syntax::NumericStep::Done(value) => value,
			syntax::NumericStep::Invalid => f64::NAN,
		};
		write_scalar(heap, id, operand.edges[0], Value::Number(value));
		job.edges[NATIVE] = Id::NONE;
	}
	Ok(true)
}

fn prepare_update(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	if coerce_operator_operands(heap, job, Op::UpdateValue)?
		|| coerce_numeric_text(heap, job, Op::UpdateValue)?
	{
		return Ok(());
	}
	let top = job.edges[STACK];
	let input = heap.read(top);
	let bigint = input.data[0] == intrinsic::BIGINT;
	let postfix = instruction.data[compiler::UPDATE_POSTFIX] != 0;
	heap.require(u32::from(postfix) + 3 * u32::from(bigint))?;
	let mut old = if bigint {
		crate::bigint::operand(input.edges[1])
	} else {
		let mut value = Record::new(Kind::Operand);
		Value::Number(Value::decode(&input).unwrap().numeric())
			.encode(&mut value);
		value
	};
	old.edges[0] = input.edges[0];
	heap.write(top, old);
	if postfix {
		let mut bottom = top;
		for _ in 0..instruction.data[compiler::UPDATE_REFERENCE_SLOTS] {
			bottom = heap.read(bottom).edges[0];
		}
		let mut reference = heap.read(bottom);
		old.edges[0] = reference.edges[0];
		reference.edges[0] = heap.allocate(old)?;
		heap.write(bottom, reference);
	}
	let arithmetic = instruction.edges[0];
	if bigint {
		let mut unit =
			crate::bigint::operand(crate::bigint::from_bits(heap, 1, false)?);
		unit.edges[0] = top;
		job.edges[STACK] = heap.allocate(unit)?;
		job.edges[ACTIVE] = arithmetic;
	} else {
		let arithmetic = heap.read(arithmetic);
		let old = Value::decode(&old).unwrap().numeric();
		let result = if arithmetic.data[0] == Op::Subtract as u8 {
			old - 1.0
		} else {
			old + 1.0
		};
		write_scalar(heap, top, heap.read(top).edges[0], Value::Number(result));
		job.edges[ACTIVE] = arithmetic.edges[0];
	}
	Ok(())
}

fn begin_import_phase(heap: &Heap<'_>, job: &mut Record, phase: u8) {
	job.edges[ACTIVE] = heap.read(job.edges[CODE]).edges[module::FIRST_IMPORT];
	job.data[0] = phase;
}

fn named(heap: &Heap<'_>, instruction: Record, name: &[u8]) -> bool {
	syntax::span_matches(
		heap,
		instruction.edges[1],
		instruction.data[1],
		instruction.word(16),
		name,
	)
}

fn array_literal(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	op: Op,
) -> Result<(), MemoryError> {
	match op {
		Op::CreateArray => {
			heap.require(2)?;
			let array = array::allocate(heap, 0)?;
			let mut operand = object::from_id(heap, array).unwrap();
			operand.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(operand)?;
		}
		Op::ArrayInsert => {
			let value = heap.read(job.edges[STACK]);
			let array = heap.read(value.edges[0]);
			array::append(heap, array.edges[1], Some(value))?;
			job.edges[STACK] = value.edges[0];
		}
		Op::ArrayElision => {
			let array = heap.read(job.edges[STACK]);
			array::append(heap, array.edges[1], None)?;
		}
		_ => unreachable!(),
	}
	job.edges[ACTIVE] = instruction.edges[0];
	Ok(())
}

fn spread_array(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	op: Op,
) -> Result<(), MemoryError> {
	let top = job.edges[STACK];
	let source = heap.read(top);
	let frame = job.edges[NATIVE];
	if frame == Id::NONE {
		let target = if op == Op::SpreadArray {
			heap.read(source.edges[0]).edges[1]
		} else {
			Id::NONE
		};
		job.edges[NATIVE] = array::start_spread(heap, top, target)?;
		return Ok(());
	}
	let Some(destination) = collect_iterator_values(heap, job, frame, frame)?
	else {
		return Ok(());
	};
	if op == Op::SpreadArray {
		job.edges[STACK] = source.edges[0];
	} else {
		let mut packed = object::from_id(heap, destination).unwrap();
		packed.edges[0] = source.edges[0];
		packed.data[intrinsic::SPREAD_ARGUMENT] = 1;
		heap.write(top, packed);
	}
	job.edges[ACTIVE] = instruction.edges[0];
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn collect_iterator_values(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	resume: Id,
) -> Result<Option<Id>, MemoryError> {
	use crate::iterator_protocol::{self, Mode, Step};
	let (state, destination, acquiring) = array::spread_state(heap.read(frame));
	let mode = if acquiring { Mode::Acquire } else { Mode::Read };
	if !acquiring {
		iterator_protocol::leave_body(heap, state);
	}
	match drive_iterator_protocol(heap, job, state, resume, mode)? {
		None => {}
		Some(Step::Ready) => array::spread_begin(heap, frame),
		Some(Step::Value) => {
			if array::length(heap, destination) == u32::MAX {
				iterator_protocol::take_element(heap, state, true);
				raise_runtime(heap, job, RANGE);
				return Ok(None);
			}
			array::append(
				heap,
				destination,
				Some(iterator_protocol::value(heap, state)),
			)?;
			iterator_protocol::take_element(heap, state, false);
		}
		Some(Step::Invalid) => raise_runtime(heap, job, TYPE),
		Some(Step::Done) => return Ok(Some(destination)),
		Some(_) => unreachable!(),
	}
	Ok(None)
}

fn index_property(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	op: Op,
) -> Result<(), MemoryError> {
	let top = job.edges[STACK];
	let value = heap.read(top);
	let write = op != Op::GetIndex;
	let index_id = if write { value.edges[0] } else { top };
	let index = heap.read(index_id);
	let base = property_owner_operand(heap, index.edges[0], None)?;
	if base.kind == Kind::SuperReference {
		if base.edges[1] == Id::NONE {
			raise_runtime(heap, job, TYPE);
		} else if !coerce_property_operand(heap, job, index_id, index)? {
			if let Some(key) = PropertyKey::from_operand(heap, index) {
				if write {
					return set_super_property(
						heap,
						job,
						instruction,
						index.edges[0],
						key,
					);
				}
				if base.edges[3] != Id::NONE {
					let mut key_value = index;
					key_value.edges[0] = heap.read(base.edges[3]).edges[0];
					intrinsic::detach_receiver(&mut key_value);
					heap.write(base.edges[3], key_value);
				}
				return object_property(
					heap,
					job,
					index.edges[0],
					instruction,
					op,
					key,
				);
			}
			if !rewrite_property_key(heap, index_id, index)? {
				raise_runtime(heap, job, TYPE);
			}
		}
		return Ok(());
	}
	if base.data[0] == intrinsic::PRIMITIVE
		&& matches!(Value::decode(&base), Some(Value::Undefined | Value::Null))
	{
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	if coerce_property_operand(heap, job, index_id, index)? {
		return Ok(());
	}
	if base.data[0] == intrinsic::ARRAY
		&& text::index_key(heap, index).is_some()
	{
		return array_index(
			heap,
			job,
			index,
			base,
			write,
			instruction.edges[0],
		);
	}
	let typed_numeric = base.data[0] == intrinsic::TYPED_ARRAY
		&& (text::index_key(heap, index).is_some()
			|| index.data[0] == intrinsic::PRIMITIVE
				&& matches!(Value::decode(&index), Some(Value::Number(_)))
			|| linking::Name::from_text(heap, index)
				.is_some_and(|name| text::canonical_numeric_name(heap, name)));
	if typed_numeric
		&& write
		&& !typed_element_ready(heap, base.edges[1], value)
	{
		return convert_typed_index_value(
			heap,
			job,
			base.edges[1],
			text::index_key(heap, index),
			value,
			true,
		);
	}
	let named_properties = (object::stores_properties(base) && !typed_numeric)
		|| op != Op::DefineIndex && base.data[0] == intrinsic::PROXY
		|| op == Op::SetIndex
			&& (base.data[0] == intrinsic::BIGINT
				|| crate::boolean::primitive(base).is_some());
	let primitive_properties = !write
		&& (matches!(
			base.data[0],
			intrinsic::TEXT | intrinsic::SYMBOL | intrinsic::BIGINT
		) || crate::number::primitive(base).is_some()
			|| crate::boolean::primitive(base).is_some());
	if !matches!(index.data[0], intrinsic::TEXT | intrinsic::SYMBOL)
		&& (primitive_properties
			|| base.data[0] == intrinsic::MODULE_NAMESPACE
			|| named_properties)
		&& rewrite_property_key(heap, index_id, index)?
	{
		return Ok(());
	}
	if let Some(key) = PropertyKey::from_operand(heap, index) {
		if key.is_private(heap)
			&& !object::stores_properties(base)
			&& base.data[0] != intrinsic::PROXY
		{
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		if base.data[0] == intrinsic::ARRAY
			&& write
			&& key.matches(heap, b"length")
		{
			assign_array_length(heap, job, instruction, base, value)?;
			return Ok(());
		}
		if primitive_properties || named_properties {
			return object_property(
				heap,
				job,
				index.edges[0],
				instruction,
				op,
				key,
			);
		}
		if base.data[0] == intrinsic::MODULE_NAMESPACE && !write {
			return namespace_property(heap, job, base, instruction, key);
		}
		if !write
			&& matches!(
				base.data[0],
				intrinsic::BUILTIN_FUNCTION
					| intrinsic::NAMESPACE
					| intrinsic::NATIVE_FUNCTION
			)
			&& let Some(name) = key.name()
		{
			let named = name_instruction(instruction, name);
			if let Some(result) = intrinsic::property(heap, base, named)? {
				let mut result = intrinsic::materialize(heap, result)?;
				result.edges[0] = base.edges[0];
				heap.write(top, result);
				job.edges[ACTIVE] = instruction.edges[0];
				return Ok(());
			}
		}
	}
	let frame = job.edges[NATIVE];
	let mut result = if base.data[0] != intrinsic::TYPED_ARRAY {
		if write {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		Record::new(Kind::Operand)
	} else if frame == Id::NONE {
		let access = buffer::start_access(heap, base.edges[1], index)?;
		if access != Id::NONE {
			job.edges[NATIVE] = access;
			return Ok(());
		}
		Record::new(Kind::Operand)
	} else {
		let bits = write.then(|| buffer::converted_bits(heap, value));
		let Some(result) = buffer::access_element(heap, frame, bits)? else {
			return Ok(());
		};
		result
	};

	if write {
		let mut value = value;
		value.edges[0] = base.edges[0];
		heap.write(top, value);
	} else {
		result.edges[0] = base.edges[0];
		heap.write(top, result);
	}
	job.edges[ACTIVE] = instruction.edges[0];
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn name_instruction(mut instruction: Record, name: linking::Name) -> Record {
	instruction.edges[1] = name.cursor;
	instruction.data[1] = name.offset;
	instruction.set_word(16, name.length);
	instruction
}

fn convert_typed_index_value(
	heap: &mut Heap<'_>,
	job: &mut Record,
	view: Id,
	index: Option<u32>,
	value: Record,
	computed: bool,
) -> Result<(), MemoryError> {
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::TypedArrayWriteValue as u8;
	resume.data[1] = u8::from(computed);
	resume.edges[1] = view;
	resume.set_word(16, index.unwrap_or(u32::MAX));
	let op = typed_element_conversion(buffer::element_type(heap.read(view)));
	request_conversion(heap, job, resume, op, value)
}

fn typed_element_ready(heap: &Heap<'_>, view: Id, value: Record) -> bool {
	let element = buffer::element_type(heap.read(view));
	value.data[0]
		== if element.uses_bigint() {
			intrinsic::BIGINT
		} else {
			intrinsic::PRIMITIVE
		}
}

fn typed_element_conversion(element: buffer::Element) -> Op {
	if element.uses_bigint() {
		Op::ToBigInt
	} else {
		Op::Positive
	}
}

fn typed_index_value(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	let converted = heap.read(job.edges[STACK]);
	let index = instruction.word(16);
	if index != u32::MAX {
		let cursor = job.edges[NATIVE];
		if cursor == Id::NONE {
			let mut key = Record::new(Kind::Operand);
			Value::Number(f64::from(index)).encode(&mut key);
			let access = buffer::start_access(heap, instruction.edges[1], key)?;
			if access != Id::NONE {
				job.edges[NATIVE] = access;
				return Ok(());
			}
		} else {
			let bits = buffer::converted_bits(heap, converted);
			if buffer::access_element(heap, cursor, Some(bits))?.is_none() {
				return Ok(());
			}
		}
	}
	let id = converted.edges[0];
	let mut value = heap.read(id);
	let mut target = heap.read(value.edges[0]);
	if instruction.data[1] != 0 {
		target = heap.read(target.edges[0]);
	}
	value.edges[0] = target.edges[0];
	heap.write(id, value);
	job.edges[STACK] = id;
	job.edges[NATIVE] = Id::NONE;
	job.edges[ACTIVE] = heap.read(instruction.edges[0]).edges[0];
	Ok(())
}

fn assign_array_length(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	array: Record,
	mut rhs: Record,
) -> Result<(), MemoryError> {
	let state = job.edges[NATIVE];
	if state == Id::NONE {
		if !array::length_writable(heap.read(array.edges[1])) {
			raise_runtime(heap, job, TYPE);
		} else {
			job.edges[NATIVE] = array_length::start(
				heap,
				array.edges[1],
				job.edges[STACK],
				None,
				false,
			)?;
		}
		return Ok(());
	}
	match array_length::step(heap, state) {
		array_length::Step::Pending => {}
		array_length::Step::Number(value) => {
			request_property_number(heap, job, state, state, value)?
		}
		array_length::Step::Done(true) => {
			rhs.edges[0] = array.edges[0];
			intrinsic::detach_receiver(&mut rhs);
			heap.write(job.edges[STACK], rhs);
			job.edges[ACTIVE] = instruction.edges[0];
			job.edges[NATIVE] = Id::NONE;
		}
		array_length::Step::Done(false) => raise_runtime(heap, job, TYPE),
		array_length::Step::Range => raise_runtime(heap, job, RANGE),
	}
	Ok(())
}

fn request_property_number(
	heap: &mut Heap<'_>,
	job: &mut Record,
	resume_native: Id,
	state: Id,
	value: Record,
) -> Result<(), MemoryError> {
	let mut resume = Record::new(Kind::Instruction);
	let (receive, convert) =
		if heap.read(state).kind == Kind::PropertyDefinition {
			(
				Op::TypedArrayDefinitionValue,
				typed_element_conversion(
					crate::property_definition::element_type(heap, state),
				),
			)
		} else {
			(Op::ArrayLengthValue, Op::Positive)
		};
	resume.data[0] = receive as u8;
	resume.edges[1] = resume_native;
	resume.edges[2] = state;
	request_conversion(heap, job, resume, convert, value)
}

fn request_conversion(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut resume: Record,
	op: Op,
	mut value: Record,
) -> Result<(), MemoryError> {
	heap.require(3)?;
	resume.edges[0] = job.edges[ACTIVE];
	let mut convert = Record::new(Kind::Instruction);
	convert.data[0] = op as u8;
	convert.edges[0] = heap.allocate(resume)?;
	job.edges[ACTIVE] = heap.allocate(convert)?;
	value.edges[0] = job.edges[STACK];
	job.edges[STACK] = heap.allocate(value)?;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn convert_top_and_resume(
	heap: &mut Heap<'_>,
	job: &mut Record,
	resume: Record,
	op: Op,
) -> Result<(), MemoryError> {
	heap.require(2)?;
	let mut convert = Record::new(Kind::Instruction);
	convert.data[0] = op as u8;
	convert.edges[0] = heap.allocate(resume)?;
	job.edges[ACTIVE] = heap.allocate(convert)?;
	Ok(())
}

fn construct_with_length(
	heap: &mut Heap<'_>,
	job: &mut Record,
	resume: Record,
	function: Record,
	length: u64,
) -> Result<(), MemoryError> {
	let mut argument = Record::new(Kind::Operand);
	Value::Number(length as f64).encode(&mut argument);
	construct_with_arguments(heap, job, resume, function, &[argument])
}

fn construct_with_arguments(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut resume: Record,
	mut function: Record,
	arguments: &[Record],
) -> Result<(), MemoryError> {
	let count = arguments.len() as u32;
	heap.require(3 + count)?;
	resume.edges[0] = job.edges[ACTIVE];
	let resume = heap.allocate(resume)?;
	intrinsic::detach_receiver(&mut function);
	function.edges[0] = job.edges[STACK];
	let mut stack = heap.allocate(function)?;
	for mut argument in arguments.iter().copied() {
		argument.edges[0] = stack;
		stack = heap.allocate(argument)?;
	}
	install_call(heap, job, stack, resume, count, Op::Construct)
}

fn launch_proxy_definition(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	result: Op,
	module_state: Id,
	definition: Id,
) -> Result<(), MemoryError> {
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = result as u8;
	resume.edges[0] = job.edges[ACTIVE];
	resume.edges[1] = frame;
	resume.edges[2] = module_state;
	let resume = heap.allocate(resume)?;
	let mut instruction = Record::new(Kind::Instruction);
	instruction.data[0] = Op::ProxyDefine as u8;
	instruction.edges[0] = resume;
	instruction.edges[2] = definition;
	job.edges[ACTIVE] = heap.allocate(instruction)?;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn script_construction_prototype(
	heap: &mut Heap<'_>,
	frame: Id,
) -> Result<Option<Id>, MemoryError> {
	let target = native::construction_target(heap, frame);
	if target == Id::NONE {
		return Ok(None);
	}
	let prototype = object::constructor_prototype(heap, target)?;
	Ok(object::stores_properties(prototype).then_some(prototype.edges[1]))
}

fn read_proxy_construction_prototype(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	target: Id,
	script: bool,
) -> Result<bool, MemoryError> {
	let Some(proxy) = object::constructor_reference(heap, target)
		.filter(|value| value.data[0] == intrinsic::PROXY)
	else {
		return Ok(false);
	};
	heap.require(4)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ProxyConstructionPrototype as u8;
	resume.data[1] = u8::from(script);
	resume.edges[0] = job.edges[ACTIVE];
	resume.edges[1] = frame;
	let resume = heap.allocate(resume)?;
	schedule_named_read(heap, job, resume, proxy, "prototype")?;
	Ok(true)
}

fn construct_date(
	heap: &mut Heap<'_>,
	frame: Id,
	time: f64,
) -> Result<Record, MemoryError> {
	let prototype = script_construction_prototype(heap, frame)?;
	date::object(heap, time, prototype)
}

fn request_array_like(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	sequence: Id,
	result: Op,
	request: crate::apply_arguments::Request,
) -> Result<(), MemoryError> {
	let key_slots = match request {
		crate::apply_arguments::Request::PresentNamed { name, .. } => {
			1 + name.len().div_ceil(syntax::CHUNK_BYTES) as u32
		}
		crate::apply_arguments::Request::Symbol { index, .. } => {
			crate::symbol::well_known_slots(heap, index)
		}
		crate::apply_arguments::Request::SetLength { .. }
		| crate::apply_arguments::Request::SetNamed { .. }
		| crate::apply_arguments::Request::SetElement { .. } => 1,
		_ => 0,
	};
	heap.require(4 + key_slots)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = result as u8;
	resume.edges[0] = job.edges[ACTIVE];
	resume.edges[1] = frame;
	resume.edges[2] = sequence;
	let resume = heap.allocate(resume)?;
	schedule_array_like_request(heap, job, resume, request)
}

fn request_prepared_array_call(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	state: Id,
	builtin: intrinsic::Builtin,
	receiver: Record,
	values: &[Value],
) -> Result<(), MemoryError> {
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ArrayReorderValue as u8;
	resume.edges[1] = frame;
	resume.edges[2] = state;
	let mut method = intrinsic::callable_value(builtin);
	method.data[3] = 1;
	let mut arguments = [Record::new(Kind::Operand); 4];
	for (&value, argument) in values.iter().zip(&mut arguments) {
		value.encode(argument);
	}
	call_with_arguments(
		heap,
		job,
		resume,
		method,
		receiver,
		&arguments[..values.len()],
	)
}

fn schedule_array_like_request(
	heap: &mut Heap<'_>,
	job: &mut Record,
	resume: Id,
	request: crate::apply_arguments::Request,
) -> Result<(), MemoryError> {
	use crate::apply_arguments::Request;
	let mut read = Record::new(Kind::Instruction);
	read.edges[0] = resume;
	let index_key = |index: u64| {
		let mut operand = Record::new(Kind::Operand);
		Value::Number(index as f64).encode(&mut operand);
		operand
	};
	let (mut receiver, op, key) = match request {
		Request::Length(receiver) => {
			return schedule_named_read(heap, job, resume, receiver, "length");
		}
		Request::SetLength { receiver, length } => {
			return schedule_named_write(
				heap,
				job,
				read,
				receiver,
				"length",
				index_key(length),
			);
		}
		Request::Named { receiver, name } => {
			return schedule_named_read(heap, job, resume, receiver, name);
		}
		Request::SetNamed {
			receiver,
			name,
			value,
		} => {
			return schedule_named_write(
				heap, job, read, receiver, name, value,
			);
		}
		Request::Symbol { receiver, index } => {
			let id = crate::symbol::well_known(heap, index)?;
			(receiver, Op::GetIndex, Some(crate::symbol::operand(id)))
		}
		Request::Key { receiver, key } => (receiver, Op::GetIndex, Some(key)),
		Request::Element { receiver, index } => {
			(receiver, Op::GetIndex, Some(index_key(index)))
		}
		Request::DeleteElement { receiver, index } => {
			(receiver, Op::DeleteIndex, Some(index_key(index)))
		}
		Request::SetElement {
			mut receiver,
			index,
			mut value,
		} => {
			read.data[0] = Op::SetIndex as u8;
			let next = heap.allocate(read)?;
			let mut key = index_key(index);
			intrinsic::detach_receiver(&mut value);
			receiver.edges[0] = job.edges[STACK];
			key.edges[0] = heap.allocate(receiver)?;
			value.edges[0] = heap.allocate(key)?;
			job.edges[STACK] = heap.allocate(value)?;
			job.edges[ACTIVE] = next;
			job.edges[NATIVE] = Id::NONE;
			return Ok(());
		}
		Request::Present { receiver, index } => {
			(receiver, Op::HasProperty, Some(index_key(index)))
		}
		Request::PresentNamed { receiver, name } => {
			let key = text::operand(text::ascii(heap, name)?);
			(receiver, Op::HasProperty, Some(key))
		}
		Request::Number(value) => (value, Op::Positive, None),
		Request::BigInt(value) => (value, Op::ToBigInt, None),
	};
	read.data[0] = op as u8;
	let next = heap.allocate(read)?;
	let mut stack = job.edges[STACK];
	if let Some(key) = key {
		let (mut base, mut top) = if op == Op::HasProperty {
			(key, receiver)
		} else {
			(receiver, key)
		};
		base.edges[0] = stack;
		top.edges[0] = heap.allocate(base)?;
		stack = heap.allocate(top)?;
	} else {
		receiver.edges[0] = stack;
		stack = heap.allocate(receiver)?;
	}
	job.edges[STACK] = stack;
	job.edges[ACTIVE] = next;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn schedule_named_write(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut write: Record,
	mut receiver: Record,
	name: &'static str,
	mut value: Record,
) -> Result<(), MemoryError> {
	let name = linking::Name {
		cursor: syntax::store_source(heap, name, 0)?,
		offset: 0,
		length: name.len() as u32,
	};
	write.data[0] = Op::SetProperty as u8;
	let next = heap.allocate(name_instruction(write, name))?;
	intrinsic::detach_receiver(&mut value);
	receiver.edges[0] = job.edges[STACK];
	value.edges[0] = heap.allocate(receiver)?;
	job.edges[STACK] = heap.allocate(value)?;
	job.edges[ACTIVE] = next;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn schedule_named_read(
	heap: &mut Heap<'_>,
	job: &mut Record,
	resume: Id,
	mut receiver: Record,
	name: &str,
) -> Result<(), MemoryError> {
	let mut read = Record::new(Kind::Instruction);
	read.data[0] = Op::GetProperty as u8;
	read.edges[0] = resume;
	let name = linking::Name {
		cursor: syntax::store_source(heap, name, 0)?,
		offset: 0,
		length: name.len() as u32,
	};
	receiver.edges[0] = job.edges[STACK];
	job.edges[STACK] = heap.allocate(receiver)?;
	job.edges[ACTIVE] = heap.allocate(name_instruction(read, name))?;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn invoke_promise_then(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	receiver: Record,
	mut first: Record,
	second: Option<Record>,
) -> Result<(), MemoryError> {
	heap.require(5 + u32::from(second.is_some()))?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::PromiseInvokeThen as u8;
	resume.edges[0] = next;
	intrinsic::detach_receiver(&mut first);
	first.edges[0] = Id::NONE;
	resume.edges[1] = heap.allocate(first)?;
	if let Some(mut second) = second {
		intrinsic::detach_receiver(&mut second);
		second.edges[0] = Id::NONE;
		resume.edges[2] = heap.allocate(second)?;
	}
	let resume = heap.allocate(resume)?;
	schedule_named_read(heap, job, resume, receiver, "then")
}

fn finish_proxy_extensibility(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	method: crate::proxy::Extensibility,
	success: bool,
) {
	let original = heap.read(instruction.edges[1]);
	if let Some(mut result) = method.result(original, success) {
		let slot = job.edges[STACK];
		result.edges[0] = heap.read(slot).edges[0];
		heap.write(slot, result);
		job.edges[ACTIVE] = instruction.edges[0];
	} else {
		raise_runtime(heap, job, TYPE);
	}
}

fn start_proxy_property_test(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	proxy: Record,
	mut key: Record,
	operation: crate::proxy::property::Test,
) -> Result<(), MemoryError> {
	let Some((target, handler)) = crate::proxy::parts(heap, proxy) else {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	};
	heap.require(5)?;
	key.edges[0] = Id::NONE;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ProxyPropertyTest as u8;
	resume.data[1] = operation as u8;
	resume.edges[0] = next;
	resume.edges[1] = target;
	resume.edges[2] = heap.allocate(key)?;
	let resume = heap.allocate(resume)?;
	schedule_named_read(heap, job, resume, handler, operation.name())
}

fn proxy_property_test(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	use crate::proxy::property::{self, Phase, Test};
	let (operation, phase) = property::operation(instruction);
	let slot = job.edges[STACK];
	let value = heap.read(slot);
	let target = heap.read(instruction.edges[1]);
	let key = heap.read(instruction.edges[2]);
	let truth = truthy(heap, &value);
	let accepted = operation != Test::Has;
	let mut resume = instruction;
	let finish = |heap: &mut Heap<'_>, job: &mut Record, result: bool| {
		if !result && operation == Test::StrictDelete {
			raise_runtime(heap, job, TYPE);
		} else {
			write_scalar(heap, slot, value.edges[0], Value::Boolean(result));
			job.edges[ACTIVE] = instruction.edges[0];
		}
	};
	let method = match phase {
		Phase::Trap if object::is_nullish(value) => {
			resume.data[2] = Phase::Forward as u8;
			operation.reflect()
		}
		Phase::Trap => {
			heap.require(4)?;
			resume.data[2] = Phase::Result as u8;
			let resume = heap.allocate(resume)?;
			let mut stack = slot;
			for mut argument in [target, key] {
				argument.edges[0] = stack;
				stack = heap.allocate(argument)?;
			}
			return install_accessor_call(heap, job, stack, resume, 2);
		}
		Phase::Forward => {
			finish(heap, job, truth);
			return Ok(());
		}
		Phase::Result if !operation.needs_invariant(truth) => {
			finish(heap, job, truth);
			return Ok(());
		}
		Phase::Result => {
			resume.data[2] = Phase::Descriptor as u8;
			intrinsic::Builtin::ReflectGetOwnPropertyDescriptor
		}
		Phase::Descriptor if object::is_nullish(value) => {
			finish(heap, job, accepted);
			return Ok(());
		}
		Phase::Descriptor if property::configurable(heap, value) => {
			resume.data[2] = Phase::Extensible as u8;
			intrinsic::Builtin::ReflectIsExtensible
		}
		Phase::Extensible if truth => {
			finish(heap, job, accepted);
			return Ok(());
		}
		Phase::Descriptor | Phase::Extensible => {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
	};
	let args = [target, key];
	let count = if matches!(phase, Phase::Descriptor) {
		1
	} else {
		2
	};
	heap.require(4 + count as u32)?;
	job.edges[STACK] = value.edges[0];
	call_with_arguments_to(
		heap,
		job,
		resume,
		intrinsic::callable_value(method),
		Record::new(Kind::Operand),
		&args[..count],
	)
}

fn start_proxy_set(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	proxy: Record,
	operands: [Record; 3],
	assignment: bool,
) -> Result<(), MemoryError> {
	let Some((target, handler)) = crate::proxy::parts(heap, proxy) else {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	};
	heap.require(8)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ProxySet as u8;
	resume.edges[0] = next;
	resume.edges[2] =
		crate::proxy::set::start(heap, target, operands, assignment)?;
	let resume = heap.allocate(resume)?;
	schedule_named_read(heap, job, resume, handler, "set")
}

fn start_proxy_receiver_set(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	receiver_id: Id,
	operands: [Record; 3],
) -> Result<(), MemoryError> {
	heap.require(10)?;
	let [key, _, receiver] = operands;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ProxySet as u8;
	resume.data[1] = crate::proxy::set::Phase::ReceiverDescriptor as u8;
	resume.edges[0] = next;
	resume.edges[2] =
		crate::proxy::set::start(heap, receiver_id, operands, false)?;
	let rest = job.edges[STACK];
	request_proxy_builtin(
		heap,
		job,
		resume,
		rest,
		intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
		&[receiver, key],
	)
}

fn finish_proxy_set(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	success: bool,
) {
	if let Some(mut result) =
		crate::proxy::set::result(heap, instruction.edges[2], success)
	{
		let slot = job.edges[STACK];
		result.edges[0] = heap.read(slot).edges[0];
		heap.write(slot, result);
		job.edges[ACTIVE] = instruction.edges[0];
	} else {
		raise_runtime(heap, job, TYPE);
	}
}

fn proxy_set_step(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	use crate::proxy::set::{self, Invariant, Phase};
	let slot = job.edges[STACK];
	let value = heap.read(slot);
	let args = set::arguments(heap, instruction.edges[2]);
	let mut resume = instruction;
	match Phase::decode(instruction.data[1]).unwrap() {
		Phase::Trap if object::is_nullish(value) => {
			resume.data[1] = Phase::Forwarded as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				value.edges[0],
				intrinsic::Builtin::ReflectSet,
				&args,
			)?;
		}
		Phase::Trap => {
			heap.require(6)?;
			resume.data[1] = Phase::Result as u8;
			let resume = heap.allocate(resume)?;
			let mut stack = slot;
			for mut argument in args {
				argument.edges[0] = stack;
				stack = heap.allocate(argument)?;
			}
			install_accessor_call(heap, job, stack, resume, 4)?;
		}
		Phase::Result if truthy(heap, &value) => {
			resume.data[1] = Phase::Descriptor as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				value.edges[0],
				intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
				&args[..2],
			)?;
		}
		Phase::Result | Phase::Forwarded => {
			let success = truthy(heap, &value);
			finish_proxy_set(heap, job, instruction, success);
		}
		Phase::Descriptor => match set::invariant(heap, value) {
			Invariant::None => finish_proxy_set(heap, job, instruction, true),
			Invariant::MissingSetter => raise_runtime(heap, job, TYPE),
			Invariant::FixedData(old) => {
				resume.data[1] = Phase::Compare as u8;
				request_proxy_builtin(
					heap,
					job,
					resume,
					value.edges[0],
					intrinsic::Builtin::ObjectIs,
					&[old, args[2]],
				)?;
			}
		},
		Phase::Compare => {
			if truthy(heap, &value) {
				finish_proxy_set(heap, job, instruction, true);
			} else {
				raise_runtime(heap, job, TYPE);
			}
		}
		Phase::ReceiverDescriptor => {
			use crate::proxy::descriptor;
			let create = descriptor::undefined(value);
			if create || descriptor::descriptor_flag(heap, value, b"writable") {
				heap.require(7 + descriptor::assignment_slots(create))?;
				let descriptor = descriptor::assignment(heap, args[2], create)?;
				resume.data[1] = Phase::Forwarded as u8;
				request_proxy_builtin(
					heap,
					job,
					resume,
					value.edges[0],
					intrinsic::Builtin::ReflectDefineProperty,
					&[args[3], args[1], descriptor],
				)?;
			} else {
				finish_proxy_set(heap, job, instruction, false);
			}
		}
	}
	Ok(())
}

fn start_proxy_descriptor(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	proxy: Record,
	key: Record,
	query: crate::proxy::descriptor::Query,
) -> Result<(), MemoryError> {
	let Some((target, handler)) = crate::proxy::parts(heap, proxy) else {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	};
	heap.require(6)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ProxyDescriptor as u8;
	resume.edges[0] = next;
	resume.edges[2] =
		crate::proxy::descriptor::start(heap, target, key, query)?;
	let resume = heap.allocate(resume)?;
	schedule_named_read(heap, job, resume, handler, "getOwnPropertyDescriptor")
}

fn finish_proxy_descriptor(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	mut value: Record,
) {
	let slot = job.edges[STACK];
	value.edges[0] = heap.read(slot).edges[0];
	heap.write(slot, value);
	job.edges[ACTIVE] = instruction.edges[0];
}

fn request_proxy_builtin(
	heap: &mut Heap<'_>,
	job: &mut Record,
	resume: Record,
	rest: Id,
	method: intrinsic::Builtin,
	args: &[Record],
) -> Result<(), MemoryError> {
	heap.require(4 + args.len() as u32)?;
	job.edges[STACK] = rest;
	call_with_arguments_to(
		heap,
		job,
		resume,
		intrinsic::callable_value(method),
		Record::new(Kind::Operand),
		args,
	)
}

fn request_descriptor_field(
	heap: &mut Heap<'_>,
	job: &mut Record,
	resume: Record,
	rest: Id,
	field: (&str, Record),
	presence: bool,
) -> Result<(), MemoryError> {
	heap.require(8)?;
	let (name, receiver) = field;
	let key = text::operand(text::ascii(heap, name)?);
	let method = if presence {
		intrinsic::Builtin::ReflectHas
	} else {
		intrinsic::Builtin::ReflectGet
	};
	request_proxy_builtin(heap, job, resume, rest, method, &[receiver, key])
}

fn request_inherited_descriptor_field(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	definition: Id,
	proxy: Id,
) -> Result<(), MemoryError> {
	let (name, _) = crate::property_definition::pending_field(heap, definition);
	let owner = object::from_id(heap, proxy).unwrap();
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::DescriptorField as u8;
	resume.data[1] = 1;
	resume.edges[0] = job.edges[ACTIVE];
	resume.edges[1] = frame;
	resume.edges[2] = definition;
	let rest = job.edges[STACK];
	request_descriptor_field(heap, job, resume, rest, (name, owner), true)
}

fn proxy_descriptor_step(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	use crate::proxy::descriptor::{self, Compatibility, Phase};
	let state = instruction.edges[2];
	let fields = descriptor::fields(heap, state);
	let phase = Phase::decode(instruction.data[1]).unwrap();
	let mut resume = instruction;
	let slot = job.edges[STACK];
	if phase == Phase::NextField {
		if let Some(field) = descriptor::field(heap, fields) {
			resume.data[1] = Phase::FieldPresence as u8;
			return request_descriptor_field(
				heap, job, resume, slot, field, true,
			);
		}
		match descriptor::compatibility(heap, state) {
			Compatibility::Valid => {
				heap.require(10)?;
				let mut result = descriptor::complete(heap, state)?;
				result.edges[0] = slot;
				job.edges[STACK] = heap.allocate(result)?;
				job.edges[ACTIVE] = instruction.edges[0];
			}
			Compatibility::Invalid => raise_runtime(heap, job, TYPE),
			Compatibility::Compare(left, right) => {
				resume.data[1] = Phase::Compare as u8;
				request_proxy_builtin(
					heap,
					job,
					resume,
					slot,
					intrinsic::Builtin::ObjectIs,
					&[left, right],
				)?;
			}
		}
		return Ok(());
	}
	let value = heap.read(slot);
	let args = descriptor::target_key(heap, state);
	let missing = Record::new(Kind::Operand);
	match phase {
		Phase::Trap if object::is_nullish(value) => {
			resume.data[1] = Phase::Forwarded as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				value.edges[0],
				intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
				&args,
			)?;
		}
		Phase::Trap => {
			heap.require(4)?;
			resume.data[1] = Phase::Reported as u8;
			let resume = heap.allocate(resume)?;
			let mut stack = slot;
			for mut argument in args {
				argument.edges[0] = stack;
				stack = heap.allocate(argument)?;
			}
			install_accessor_call(heap, job, stack, resume, 2)?;
		}
		Phase::Reported => {
			if crate::coercion::is_primitive(value)
				&& !descriptor::undefined(value)
			{
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			heap.require(6)?;
			descriptor::save(heap, state, slot, true);
			resume.data[1] = Phase::Current as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				value.edges[0],
				intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
				&args,
			)?;
		}
		Phase::Current => {
			if descriptor::undefined(descriptor::reported(heap, state)) {
				if descriptor::undefined(value) {
					let result = descriptor::result(heap, state, missing);
					finish_proxy_descriptor(heap, job, instruction, result);
					return Ok(());
				}
				if !descriptor::descriptor_flag(heap, value, b"configurable") {
					raise_runtime(heap, job, TYPE);
					return Ok(());
				}
			}
			heap.require(5)?;
			descriptor::save(heap, state, slot, false);
			resume.data[1] = Phase::Extensible as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				value.edges[0],
				intrinsic::Builtin::ReflectIsExtensible,
				&args[..1],
			)?;
		}
		Phase::Extensible => {
			let extensible = truthy(heap, &value);
			if descriptor::undefined(descriptor::reported(heap, state)) {
				if extensible {
					let result = descriptor::result(heap, state, missing);
					finish_proxy_descriptor(heap, job, instruction, result);
				} else {
					raise_runtime(heap, job, TYPE);
				}
			} else {
				heap.require(2)?;
				descriptor::build(heap, state, extensible)?;
				resume.data[1] = Phase::NextField as u8;
				job.edges[STACK] = value.edges[0];
				job.edges[ACTIVE] = heap.allocate(resume)?;
			}
		}
		Phase::FieldPresence if truthy(heap, &value) => {
			let field = descriptor::field(heap, fields).unwrap();
			resume.data[1] = Phase::FieldValue as u8;
			request_descriptor_field(
				heap,
				job,
				resume,
				value.edges[0],
				field,
				false,
			)?;
		}
		Phase::FieldPresence | Phase::FieldValue => {
			heap.require(1)?;
			let observed = (phase == Phase::FieldValue).then_some(slot);
			if !descriptor::advance_field(heap, fields, observed) {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			resume.data[1] = Phase::NextField as u8;
			job.edges[STACK] = value.edges[0];
			job.edges[ACTIVE] = heap.allocate(resume)?;
		}
		Phase::Compare => {
			if truthy(heap, &value) {
				let result = descriptor::complete(heap, state)?;
				finish_proxy_descriptor(heap, job, instruction, result);
			} else {
				raise_runtime(heap, job, TYPE);
			}
		}
		Phase::Forwarded => {
			let result = descriptor::result(heap, state, value);
			finish_proxy_descriptor(heap, job, instruction, result);
		}
		Phase::NextField => unreachable!(),
	}
	Ok(())
}

fn start_proxy_definition(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	operands: [Record; 3],
	reflect: bool,
) -> Result<(), MemoryError> {
	let [owner, key, source] = operands;
	heap.require(6)?;
	let state = crate::proxy::define::start(heap, owner, key, source, reflect)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ProxyDefine as u8;
	resume.edges[0] = next;
	resume.edges[2] = state;
	job.edges[ACTIVE] = heap.allocate(resume)?;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn finish_proxy_definition(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	success: bool,
) {
	if let Some(result) =
		crate::proxy::define::result(heap, instruction.edges[2], success)
	{
		finish_proxy_descriptor(heap, job, instruction, result);
	} else {
		raise_runtime(heap, job, TYPE);
	}
}

fn forward_proxy_definition(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut resume: Record,
	rest: Id,
	target_key: [Record; 2],
	fields: Id,
) -> Result<(), MemoryError> {
	heap.require(7 + crate::proxy::descriptor::partial_slots(heap, fields))?;
	let descriptor = crate::proxy::descriptor::partial(heap, fields, true)?;
	let [target, key] = target_key;
	resume.data[1] = crate::proxy::define::Phase::Forwarded as u8;
	request_proxy_builtin(
		heap,
		job,
		resume,
		rest,
		intrinsic::Builtin::ReflectDefineProperty,
		&[target, key, descriptor],
	)
}

fn proxy_define_step(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	use crate::proxy::define::{self, Phase};
	use crate::proxy::descriptor::{self, Compatibility};
	let state = instruction.edges[2];
	let fields = define::fields(heap, state);
	let phase = Phase::decode(instruction.data[1]).unwrap();
	let slot = job.edges[STACK];
	let mut resume = instruction;
	if phase == Phase::NextField {
		if let Some(field) = descriptor::field(heap, fields) {
			resume.data[1] = Phase::FieldPresence as u8;
			return request_descriptor_field(
				heap, job, resume, slot, field, true,
			);
		}
		if !descriptor::well_formed(heap, fields) {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		let owner_key = define::owner_and_key(heap, state);
		if owner_key[0].data[0] != intrinsic::PROXY {
			return forward_proxy_definition(
				heap, job, resume, slot, owner_key, fields,
			);
		}
		let Some((target, handler)) = crate::proxy::parts(heap, owner_key[0])
		else {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		};
		heap.require(4)?;
		define::capture_target(heap, state, target);
		resume.data[1] = Phase::Trap as u8;
		let resume = heap.allocate(resume)?;
		return schedule_named_read(
			heap,
			job,
			resume,
			handler,
			"defineProperty",
		);
	}
	let value = heap.read(slot);
	match phase {
		Phase::FieldPresence if truthy(heap, &value) => {
			let field = descriptor::field(heap, fields).unwrap();
			resume.data[1] = Phase::FieldValue as u8;
			request_descriptor_field(
				heap,
				job,
				resume,
				value.edges[0],
				field,
				false,
			)?;
		}
		Phase::FieldPresence | Phase::FieldValue => {
			heap.require(1)?;
			let observed = (phase == Phase::FieldValue).then_some(slot);
			if !descriptor::advance_field(heap, fields, observed) {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			resume.data[1] = Phase::NextField as u8;
			job.edges[STACK] = value.edges[0];
			job.edges[ACTIVE] = heap.allocate(resume)?;
		}
		Phase::Trap if object::is_nullish(value) => {
			let target_key = define::target_and_key(heap, state);
			forward_proxy_definition(
				heap,
				job,
				resume,
				value.edges[0],
				target_key,
				fields,
			)?;
		}
		Phase::Trap if intrinsic::callable(value) => {
			heap.require(5 + descriptor::partial_slots(heap, fields))?;
			let descriptor = descriptor::partial(heap, fields, false)?;
			let [target, key] = define::target_and_key(heap, state);
			resume.data[1] = Phase::TrapResult as u8;
			let resume = heap.allocate(resume)?;
			let mut stack = slot;
			for mut argument in [target, key, descriptor] {
				argument.edges[0] = stack;
				stack = heap.allocate(argument)?;
			}
			install_accessor_call(heap, job, stack, resume, 3)?;
		}
		Phase::Trap => raise_runtime(heap, job, TYPE),
		Phase::TrapResult if truthy(heap, &value) => {
			let args = define::target_and_key(heap, state);
			resume.data[1] = Phase::Current as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				value.edges[0],
				intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
				&args,
			)?;
		}
		Phase::TrapResult | Phase::Forwarded => {
			let success = truthy(heap, &value);
			finish_proxy_definition(heap, job, instruction, success);
		}
		Phase::Current => {
			heap.require(5)?;
			let [target, _] = define::target_and_key(heap, state);
			define::save_current(heap, state, slot);
			resume.data[1] = Phase::Extensible as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				value.edges[0],
				intrinsic::Builtin::ReflectIsExtensible,
				&[target],
			)?;
		}
		Phase::Extensible => {
			let current = define::current(heap, state);
			let extensible = truthy(heap, &value);
			match descriptor::partial_compatibility(
				heap, fields, current, extensible,
			) {
				Compatibility::Valid => {
					finish_proxy_definition(heap, job, instruction, true)
				}
				Compatibility::Invalid => raise_runtime(heap, job, TYPE),
				Compatibility::Compare(left, right) => {
					resume.data[1] = Phase::Compare as u8;
					request_proxy_builtin(
						heap,
						job,
						resume,
						value.edges[0],
						intrinsic::Builtin::ObjectIs,
						&[left, right],
					)?;
				}
			}
		}
		Phase::Compare => {
			if truthy(heap, &value) {
				finish_proxy_definition(heap, job, instruction, true);
			} else {
				raise_runtime(heap, job, TYPE);
			}
		}
		Phase::NextField => unreachable!(),
	}
	Ok(())
}

fn start_proxy_keys(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	proxy: Record,
	mode: crate::property_keys::Mode,
) -> Result<(), MemoryError> {
	let Some((target, handler)) = crate::proxy::parts(heap, proxy) else {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	};
	heap.require(7)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ProxyKeys as u8;
	resume.edges[0] = next;
	resume.edges[2] = crate::proxy::keys::start(heap, proxy, target, mode)?;
	let resume = heap.allocate(resume)?;
	schedule_named_read(heap, job, resume, handler, "ownKeys")
}

fn advance_proxy_keys(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut resume: Record,
	rest: Id,
	phase: crate::proxy::keys::Phase,
) -> Result<(), MemoryError> {
	resume.data[1] = phase as u8;
	let resume = heap.allocate(resume)?;
	job.edges[STACK] = rest;
	job.edges[ACTIVE] = resume;
	Ok(())
}

fn return_proxy_keys(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	rest: Id,
) -> Result<(), MemoryError> {
	let mut result = crate::proxy::keys::result(heap, instruction.edges[2]);
	result.edges[0] = rest;
	job.edges[STACK] = heap.allocate(result)?;
	job.edges[ACTIVE] = instruction.edges[0];
	Ok(())
}

fn filter_proxy_keys(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	rest: Id,
) -> Result<(), MemoryError> {
	use crate::proxy::keys;
	let state = instruction.edges[2];
	if matches!(keys::mode(heap, state), crate::property_keys::Mode::All) {
		return return_proxy_keys(heap, job, instruction, rest);
	}
	heap.require(2)?;
	keys::begin_filter(heap, state)?;
	advance_proxy_keys(heap, job, instruction, rest, keys::Phase::Filter)
}

fn compare_proxy_keys(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut resume: Record,
	phase: crate::proxy::keys::Phase,
) -> Result<(), MemoryError> {
	use crate::proxy::keys::{self, Phase};
	let state = resume.edges[2];
	let slot = job.edges[STACK];
	let duplicate = phase == Phase::Duplicate;
	let Some((key, probe)) = keys::comparison(heap, state) else {
		if !duplicate {
			return filter_proxy_keys(heap, job, resume, slot);
		}
		let target = keys::target(heap, state);
		resume.data[1] = Phase::Extensible as u8;
		return request_proxy_builtin(
			heap,
			job,
			resume,
			slot,
			intrinsic::Builtin::ReflectIsExtensible,
			&[target],
		);
	};
	if !matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL) {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	let Some(probe) = probe else {
		if duplicate {
			keys::move_item(heap, state);
		} else {
			raise_runtime(heap, job, TYPE);
		}
		return Ok(());
	};
	if equal(&key, &probe) {
		if duplicate {
			raise_runtime(heap, job, TYPE);
		} else {
			keys::move_item(heap, state);
		}
	} else if key.data[0] == intrinsic::TEXT && probe.data[0] == intrinsic::TEXT
	{
		resume.data[1] = if duplicate {
			Phase::DuplicateResult
		} else {
			Phase::MatchKey
		} as u8;
		request_proxy_builtin(
			heap,
			job,
			resume,
			slot,
			intrinsic::Builtin::ObjectIs,
			&[key, probe],
		)?;
	} else {
		keys::move_scan(heap, state);
	}
	Ok(())
}

fn proxy_keys_step(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	use crate::property_keys::Mode;
	use crate::proxy::descriptor;
	use crate::proxy::keys::{self, Phase};
	let state = instruction.edges[2];
	let mut resume = instruction;
	let phase = Phase::decode(instruction.data[1]).unwrap();
	let slot = job.edges[STACK];
	match phase {
		Phase::Duplicate | Phase::MatchKeys => {
			return compare_proxy_keys(heap, job, resume, phase);
		}
		Phase::TargetDescriptors => {
			if let Some(key) = keys::current_key(heap, state) {
				let target = keys::target(heap, state);
				resume.data[1] = Phase::TargetDescriptor as u8;
				return request_proxy_builtin(
					heap,
					job,
					resume,
					slot,
					intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
					&[target, key],
				);
			}
			heap.require(1)?;
			if keys::prepare_matches(heap, state) {
				return advance_proxy_keys(
					heap,
					job,
					resume,
					slot,
					Phase::MatchKeys,
				);
			}
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		Phase::Filter => {
			let Some(key) = keys::current_key(heap, state) else {
				return return_proxy_keys(heap, job, instruction, slot);
			};
			let symbol = key.data[0] == intrinsic::SYMBOL;
			let mode = keys::mode(heap, state);
			if !symbol && matches!(mode, Mode::Enumerable) {
				let proxy = keys::input(heap, state);
				resume.data[1] = Phase::FilterDescriptor as u8;
				return request_proxy_builtin(
					heap,
					job,
					resume,
					slot,
					intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
					&[proxy, key],
				);
			}
			let keep = match mode {
				Mode::Names => !symbol,
				Mode::Symbols => symbol,
				Mode::Enumerable => false,
				Mode::All => unreachable!(),
			};
			return keys::filter_key(heap, state, keep);
		}
		_ => {}
	}
	let value = heap.read(slot);
	let rest = value.edges[0];
	match phase {
		Phase::Trap if object::is_nullish(value) => {
			let target = keys::target(heap, state);
			resume.data[1] = Phase::Forwarded as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				rest,
				intrinsic::Builtin::ReflectOwnKeys,
				&[target],
			)?;
		}
		Phase::Trap => {
			let mut target = keys::target(heap, state);
			heap.require(3)?;
			resume.data[1] = Phase::TrapResult as u8;
			let resume = heap.allocate(resume)?;
			target.edges[0] = slot;
			let stack = heap.allocate(target)?;
			install_accessor_call(heap, job, stack, resume, 1)?;
		}
		Phase::TrapResult => {
			if crate::coercion::is_primitive(value) {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			resume.data[1] = Phase::List as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				rest,
				intrinsic::Builtin::ReflectApply,
				&[
					intrinsic::callable_value(intrinsic::Builtin::ArrayOf),
					Record::new(Kind::Operand),
					value,
				],
			)?;
		}
		Phase::List => {
			heap.require(1)?;
			keys::begin_list(heap, state, value.edges[1]);
			advance_proxy_keys(heap, job, resume, rest, Phase::Duplicate)?;
		}
		Phase::DuplicateResult | Phase::MatchKey => {
			let equal = truthy(heap, &value);
			if equal && phase == Phase::DuplicateResult {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			heap.require(1)?;
			if equal {
				keys::move_item(heap, state);
			} else {
				keys::move_scan(heap, state);
			}
			let next = if phase == Phase::DuplicateResult {
				Phase::Duplicate
			} else {
				Phase::MatchKeys
			};
			advance_proxy_keys(heap, job, resume, rest, next)?;
		}
		Phase::Extensible => {
			heap.require(5)?;
			let target = keys::target(heap, state);
			let extensible = truthy(heap, &value);
			keys::set_extensible(heap, state, extensible);
			resume.data[1] = Phase::TargetKeys as u8;
			request_proxy_builtin(
				heap,
				job,
				resume,
				rest,
				intrinsic::Builtin::ReflectOwnKeys,
				&[target],
			)?;
		}
		Phase::TargetKeys => {
			heap.require(2)?;
			keys::begin_target_keys(heap, state, value.edges[1])?;
			advance_proxy_keys(
				heap,
				job,
				resume,
				rest,
				Phase::TargetDescriptors,
			)?;
		}
		Phase::TargetDescriptor => {
			heap.require(2)?;
			let nonconfigurable = !descriptor::undefined(value)
				&& !descriptor::descriptor_flag(heap, value, b"configurable");
			keys::record_required(heap, state, nonconfigurable)?;
			advance_proxy_keys(
				heap,
				job,
				resume,
				rest,
				Phase::TargetDescriptors,
			)?;
		}
		Phase::Forwarded => {
			heap.require(2)?;
			keys::begin_list(heap, state, value.edges[1]);
			filter_proxy_keys(heap, job, resume, rest)?;
		}
		Phase::FilterDescriptor => {
			heap.require(2)?;
			let enumerable =
				descriptor::descriptor_flag(heap, value, b"enumerable");
			keys::filter_key(heap, state, enumerable)?;
			advance_proxy_keys(heap, job, resume, rest, Phase::Filter)?;
		}
		Phase::Duplicate
		| Phase::MatchKeys
		| Phase::TargetDescriptors
		| Phase::Filter => unreachable!(),
	}
	Ok(())
}

fn finish_proxy_prototype(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	success: bool,
) {
	if let Some(mut result) =
		crate::proxy::prototype::result(heap, instruction.edges[2], success)
	{
		let slot = job.edges[STACK];
		result.edges[0] = heap.read(slot).edges[0];
		heap.write(slot, result);
		job.edges[ACTIVE] = instruction.edges[0];
	} else {
		raise_runtime(heap, job, TYPE);
	}
}

fn check_proxy_target_prototype(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut resume: Record,
	rest: Id,
	op: Op,
	method: intrinsic::Builtin,
) -> Result<(), MemoryError> {
	resume.data[0] = op as u8;
	let target = crate::proxy::prototype::target(heap, resume.edges[2]);
	job.edges[STACK] = rest;
	call_with_arguments_to(
		heap,
		job,
		resume,
		intrinsic::callable_value(method),
		Record::new(Kind::Operand),
		&[target],
	)
}

fn start_proxy_get(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	proxy: Record,
	key: Record,
	receiver: Record,
	attach: bool,
) -> Result<(), MemoryError> {
	let Some((target, handler)) = crate::proxy::parts(heap, proxy) else {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	};
	heap.require(7)?;
	let state = crate::proxy::get::start(heap, target, key, receiver, attach)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ProxyGetTrap as u8;
	resume.edges[0] = next;
	resume.edges[2] = state;
	let resume = heap.allocate(resume)?;
	schedule_named_read(heap, job, resume, handler, "get")
}

fn finish_proxy_get(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	mut value: Record,
) -> Result<(), MemoryError> {
	intrinsic::detach_receiver(&mut value);
	if let Some(receiver) =
		crate::proxy::get::receiver(heap, instruction.edges[2])
	{
		attach_receiver(heap, &mut value, receiver)?;
	}
	let slot = job.edges[STACK];
	value.edges[0] = heap.read(slot).edges[0];
	heap.write(slot, value);
	job.edges[ACTIVE] = instruction.edges[0];
	Ok(())
}

fn guard_array_iterator(
	heap: &mut Heap<'_>,
	stack: Id,
	iterator: Id,
) -> Result<Id, MemoryError> {
	let mut guard = Record::new(Kind::Handler);
	guard.data[0] = ARRAY_ITERATOR_HANDLER;
	guard.edges[0] = stack;
	guard.edges[1] = iterator;
	heap.allocate(guard)
}

fn array_index(
	heap: &mut Heap<'_>,
	job: &mut Record,
	index: Record,
	base: Record,
	write: bool,
	next: Id,
) -> Result<(), MemoryError> {
	let top = job.edges[STACK];
	let mut value = if write {
		heap.read(top)
	} else {
		Record::new(Kind::Operand)
	};
	let frame = job.edges[NATIVE];
	if heap
		.get(frame)
		.is_some_and(|record| record.kind == Kind::ByteAccess)
	{
		let Some(mut value) = crate::buffer::access_element(heap, frame, None)?
		else {
			return Ok(());
		};
		value.edges[0] = base.edges[0];
		heap.write(top, value);
		job.edges[ACTIVE] = next;
		job.edges[NATIVE] = Id::NONE;
		return Ok(());
	}
	if frame == Id::NONE {
		if let Some(index) = text::index_key(heap, index) {
			job.edges[NATIVE] =
				array::start_search(heap, base.edges[1], index)?;
			return Ok(());
		}
	} else {
		let result = array::search(heap, frame);
		let receiver = heap.read(base.edges[1]);
		let property = match result {
			array::Search::Pending => return Ok(()),
			array::Search::Found(item) => Some(heap.read(item)),
			array::Search::Missing { .. } => {
				match array::search_inherited(heap, frame, receiver)? {
					object::Search::Pending => return Ok(()),
					object::Search::Proxy(proxy) => {
						let proxy = object::from_id(heap, proxy).unwrap();
						let key = array::inherited_key(heap, frame);
						job.edges[STACK] = base.edges[0];
						return if write {
							start_proxy_set(
								heap,
								job,
								next,
								proxy,
								[key, value, base],
								true,
							)
						} else {
							start_proxy_get(
								heap, job, next, proxy, key, base, true,
							)
						};
					}
					object::Search::Found(property) => {
						Some(heap.read(property))
					}
					object::Search::ArrayLength(array) => {
						let mut result = if write {
							value
						} else {
							array::length_operand(heap, array)
						};
						result.edges[0] = base.edges[0];
						heap.write(top, result);
						job.edges[ACTIVE] = next;
						job.edges[NATIVE] = Id::NONE;
						return Ok(());
					}
					object::Search::TypedElement(view, index) => {
						if write {
							None
						} else {
							let mut key = Record::new(Kind::Operand);
							Value::Number(f64::from(index)).encode(&mut key);
							let access =
								crate::buffer::start_access(heap, view, key)?;
							if access != Id::NONE {
								job.edges[NATIVE] = access;
								return Ok(());
							}
							None
						}
					}
					object::Search::TypedInvalid(_) if write => {
						value.edges[0] = base.edges[0];
						heap.write(top, value);
						job.edges[ACTIVE] = next;
						job.edges[NATIVE] = Id::NONE;
						return Ok(());
					}
					object::Search::Missing
					| object::Search::TypedInvalid(_) => None,
				}
			}
		};
		if let Some(accessor) = property.and_then(object::accessor) {
			if let Some(method) = object::accessor_method(heap, accessor, write)
			{
				return if write {
					call_setter(heap, job, method, base, value, next)
				} else {
					call_getter(heap, job, method, base, next, true)
				};
			}
			if write {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
		}
		if write {
			let writable = property.is_none_or(|item| {
				object::attributes(item) & object::WRITABLE != 0
			}) && (matches!(result, array::Search::Found(_))
				|| object::is_extensible(receiver)
					&& (array::length_writable(receiver)
						|| heap.read(frame).word(0) < receiver.word(0)));
			if !writable {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			array::put(heap, base.edges[1], frame, result, value)?;
			intrinsic::detach_receiver(&mut value);
		} else if let Some(property) = property {
			value = object::operand(property);
			attach_receiver(heap, &mut value, base)?;
		}
	}
	value.edges[0] = base.edges[0];
	heap.write(top, value);
	job.edges[ACTIVE] = next;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn concat_text(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	left: Record,
	right: Record,
) -> Result<(), MemoryError> {
	let frame = job.edges[NATIVE];
	if frame == Id::NONE {
		heap.require(if left.data[0] == right.data[0] { 2 } else { 4 })?;
		let first = text::primitive_text(heap, left)?.unwrap();
		let second = text::primitive_text(heap, right)?.unwrap();
		job.edges[NATIVE] = text::concat(heap, first, second)?;
		return Ok(());
	}
	match text::step(heap, frame)? {
		text::Build::Running => {}
		text::Build::Done(text) => {
			let id = right.edges[0];
			let mut operand = text::operand(text);
			operand.edges[0] = left.edges[0];
			heap.write(id, operand);
			job.edges[STACK] = id;
			job.edges[ACTIVE] = instruction.edges[0];
			job.edges[NATIVE] = Id::NONE;
		}
		text::Build::Invalid => unreachable!(),
	}
	Ok(())
}

fn compare_text(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	op: Op,
	left: Record,
	right: Record,
) -> Result<(), MemoryError> {
	let frame = job.edges[NATIVE];
	let a = heap.read(left.edges[1]);
	let b = heap.read(right.edges[1]);
	let left_len = a.word(4);
	let right_len = b.word(4);
	let order = if left.edges[1] == right.edges[1] {
		Ordering::Equal
	} else if left_len == 0
		|| right_len == 0
		|| is_equality(op) && left_len != right_len
	{
		left_len.cmp(&right_len)
	} else if frame == Id::NONE {
		job.edges[NATIVE] = text::compare_start(heap, a, b)?;
		return Ok(());
	} else if let Some(order) = text::compare_step(heap, frame) {
		order
	} else {
		return Ok(());
	};
	finish_comparison(heap, job, instruction, op, left, right, Some(order));
	Ok(())
}

fn finish_comparison(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	op: Op,
	left: Record,
	right: Record,
	order: Option<Ordering>,
) {
	let result = match op {
		Op::Less => order.is_some_and(Ordering::is_lt),
		Op::LessEqual => order.is_some_and(Ordering::is_le),
		Op::Greater => order.is_some_and(Ordering::is_gt),
		Op::GreaterEqual => order.is_some_and(Ordering::is_ge),
		Op::StrictEqual | Op::LooseEqual => order == Some(Ordering::Equal),
		Op::StrictNotEqual | Op::LooseNotEqual => {
			order != Some(Ordering::Equal)
		}
		_ => unreachable!(),
	};
	let id = right.edges[0];
	write_scalar(heap, id, left.edges[0], Value::Boolean(result));
	job.edges[STACK] = id;
	job.edges[ACTIVE] = instruction.edges[0];
	job.edges[NATIVE] = Id::NONE;
}

fn compare_bigints(
	heap: &mut Heap<'_>,
	job: &mut Record,
	left: Record,
	right: Record,
) -> Result<Option<Ordering>, MemoryError> {
	if let Some(order) = crate::bigint::simple_order(left, right) {
		return Ok(Some(order));
	}
	let cursor = job.edges[NATIVE];
	if heap
		.get(cursor)
		.is_some_and(|state| state.kind == Kind::BigIntCompare)
	{
		Ok(crate::bigint::compare_step(heap, cursor))
	} else {
		job.edges[NATIVE] = crate::bigint::compare_start(heap, left, right)?;
		Ok(None)
	}
}

fn compare_bigint_text(
	heap: &mut Heap<'_>,
	job: &mut Record,
	integer: Id,
	text: Id,
	reverse: bool,
) -> Result<Option<Option<Ordering>>, MemoryError> {
	use crate::bigint;
	let cursor = job.edges[NATIVE];
	let order = match heap.get(cursor).map(|state| state.kind) {
		None => {
			job.edges[NATIVE] = bigint::start_string(heap, heap.read(text))?;
			None
		}
		Some(Kind::BigIntParse) => match bigint::parse_step(heap, cursor)? {
			bigint::Parse::Pending => None,
			bigint::Parse::Invalid => return Ok(Some(None)),
			bigint::Parse::Done(value) => {
				bigint::finish(heap, value);
				let (integer, parsed) = (heap.read(integer), heap.read(value));
				let (left, right) = if reverse {
					(parsed, integer)
				} else {
					(integer, parsed)
				};
				compare_bigints(heap, job, left, right)?
			}
		},
		Some(Kind::BigIntCompare) => bigint::compare_step(heap, cursor),
		_ => unreachable!(),
	};
	Ok(order.map(Some))
}

fn bigint_operator(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	op: Op,
) -> Result<bool, MemoryError> {
	use crate::bigint;
	let unary = match numeric_operator(op) {
		Some(unary) => unary,
		None if op == Op::Add || is_equality(op) => false,
		_ => return Ok(false),
	};
	let top = job.edges[STACK];
	let right = heap.read(top);
	let right_bigint = right.data[0] == intrinsic::BIGINT;
	if unary {
		if !right_bigint {
			return Ok(false);
		}
		let magnitude = match op {
			Op::Negative => Some(bigint::negate(heap, right.edges[1])?),
			Op::BitNot if job.edges[NATIVE] == Id::NONE => {
				job.edges[NATIVE] = bigint::bitwise::start(
					heap,
					heap.read(right.edges[1]),
					None,
					bigint::bitwise::Mode::Not,
				)?;
				None
			}
			Op::BitNot => bigint::bitwise::step(heap, job.edges[NATIVE])?,
			_ => {
				raise_runtime(heap, job, TYPE);
				None
			}
		};
		if let Some(magnitude) = magnitude {
			let mut result = bigint::operand(magnitude);
			result.edges[0] = right.edges[0];
			heap.write(top, result);
			job.edges[ACTIVE] = instruction.edges[0];
			job.edges[NATIVE] = Id::NONE;
		}
		return Ok(true);
	}
	let left = heap.read(right.edges[0]);
	let left_bigint = left.data[0] == intrinsic::BIGINT;
	if !left_bigint && !right_bigint {
		return Ok(false);
	}
	if op == Op::Add {
		if left.data[0] == intrinsic::TEXT {
			return format_integer_slot(heap, job, top, right);
		}
		if right.data[0] == intrinsic::TEXT {
			return format_integer_slot(heap, job, right.edges[0], left);
		}
	}
	if left_bigint
		&& right_bigint
		&& matches!(
			op,
			Op::Add
				| Op::Subtract
				| Op::Multiply
				| Op::Exponent
				| Op::Divide
				| Op::Remainder
				| Op::BitAnd
				| Op::BitOr
				| Op::BitXor
				| Op::LeftShift
				| Op::RightShift
		) {
		let cursor = job.edges[NATIVE];
		let value = match op {
			Op::Multiply => {
				let a = heap.read(left.edges[1]);
				let b = heap.read(right.edges[1]);
				if bigint::is_zero(a) {
					Some(left.edges[1])
				} else if bigint::is_zero(b) {
					Some(right.edges[1])
				} else if cursor == Id::NONE {
					job.edges[NATIVE] = bigint::multiply::start(heap, a, b)?;
					None
				} else {
					bigint::multiply::step(heap, cursor, b)?
				}
			}
			Op::Exponent
			| Op::Divide
			| Op::Remainder
			| Op::LeftShift
			| Op::RightShift
				if cursor == Id::NONE =>
			{
				let start = match op {
					Op::Exponent => bigint::power::start(
						heap,
						left.edges[1],
						right.edges[1],
					)?,
					Op::LeftShift | Op::RightShift => bigint::shift::start(
						heap,
						left.edges[1],
						right.edges[1],
						op == Op::RightShift,
					)?,
					_ => bigint::divide::start(
						heap,
						left.edges[1],
						right.edges[1],
						op == Op::Remainder,
					)?,
				};
				match start {
					bigint::ArithmeticStart::Value(value) => Some(value),
					bigint::ArithmeticStart::Frame(frame) => {
						job.edges[NATIVE] = frame;
						None
					}
					bigint::ArithmeticStart::Range => {
						raise_runtime(heap, job, RANGE);
						return Ok(true);
					}
				}
			}
			Op::Exponent => bigint::power::step(heap, cursor)?,
			Op::Divide | Op::Remainder => bigint::divide::step(heap, cursor)?,
			Op::LeftShift | Op::RightShift => {
				bigint::shift::step(heap, cursor)?
			}
			Op::BitAnd | Op::BitOr | Op::BitXor if cursor == Id::NONE => {
				let mode = match op {
					Op::BitAnd => bigint::bitwise::Mode::And,
					Op::BitOr => bigint::bitwise::Mode::Or,
					_ => bigint::bitwise::Mode::Xor,
				};
				job.edges[NATIVE] = bigint::bitwise::start(
					heap,
					heap.read(left.edges[1]),
					Some(heap.read(right.edges[1])),
					mode,
				)?;
				None
			}
			Op::BitAnd | Op::BitOr | Op::BitXor => {
				bigint::bitwise::step(heap, cursor)?
			}
			_ if cursor == Id::NONE => {
				job.edges[NATIVE] = bigint::start_sum(
					heap,
					left.edges[1],
					right.edges[1],
					op == Op::Subtract,
				)?;
				None
			}
			_ => bigint::sum_step(heap, cursor)?,
		};
		if let Some(value) = value {
			let id = right.edges[0];
			let mut result = bigint::operand(value);
			result.edges[0] = left.edges[0];
			heap.write(id, result);
			job.edges[STACK] = id;
			job.edges[ACTIVE] = instruction.edges[0];
			job.edges[NATIVE] = Id::NONE;
		}
		return Ok(true);
	}
	if is_relational(op) || is_equality(op) {
		let order = if left_bigint && right_bigint {
			let Some(order) = compare_bigints(
				heap,
				job,
				heap.read(left.edges[1]),
				heap.read(right.edges[1]),
			)?
			else {
				return Ok(true);
			};
			Some(order)
		} else if is_relational(op) || is_loose_equality(op) {
			let (integer, other) = if left_bigint {
				(left, right)
			} else {
				(right, left)
			};
			if other.data[0] == intrinsic::TEXT {
				let Some(order) = compare_bigint_text(
					heap,
					job,
					integer.edges[1],
					other.edges[1],
					!left_bigint,
				)?
				else {
					return Ok(true);
				};
				finish_comparison(
					heap,
					job,
					instruction,
					op,
					left,
					right,
					order,
				);
				return Ok(true);
			}
			let number = (other.data[0] == intrinsic::PRIMITIVE)
				.then(|| Value::decode(&other).unwrap())
				.filter(|other| {
					is_relational(op)
						|| matches!(other, Value::Number(_) | Value::Boolean(_))
				});
			number
				.and_then(|value| {
					bigint::compare_number(
						heap,
						heap.read(integer.edges[1]),
						value.numeric(),
					)
				})
				.map(|order| if left_bigint { order } else { order.reverse() })
		} else {
			None
		};
		finish_comparison(heap, job, instruction, op, left, right, order);
	} else {
		raise_runtime(heap, job, TYPE);
	}
	Ok(true)
}

fn named_property_operand(
	heap: &mut Heap<'_>,
	job: &mut Record,
	name: linking::Name,
) -> Result<Option<Record>, MemoryError> {
	let frame = job.edges[NATIVE];
	if frame == Id::NONE {
		job.edges[NATIVE] = text::copy_name(heap, name)?;
		return Ok(None);
	}
	Ok(match text::step(heap, frame)? {
		text::Build::Running => None,
		text::Build::Done(value) => Some(text::operand(value)),
		text::Build::Invalid => unreachable!(),
	})
}

fn continue_at_proxy_prototype(
	heap: &mut Heap<'_>,
	job: &mut Record,
	op: Op,
	proxy: Id,
	mut receiver: Record,
) -> Result<(), MemoryError> {
	heap.require(2)?;
	let rest = receiver.edges[0];
	receiver.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut receiver);
	let mut reference = Record::new(Kind::SuperReference);
	reference.edges[0] = rest;
	reference.edges[1] = proxy;
	reference.edges[2] = heap.allocate(receiver)?;
	let reference = heap.allocate(reference)?;
	let top = job.edges[STACK];
	match op {
		Op::GetProperty => job.edges[STACK] = reference,
		Op::GetIndex | Op::SetProperty | Op::SetIndex => {
			let slot = if op == Op::SetIndex {
				heap.read(top).edges[0]
			} else {
				top
			};
			let mut operand = heap.read(slot);
			operand.edges[0] = reference;
			heap.write(slot, operand);
		}
		_ => unreachable!(),
	}
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn object_property(
	heap: &mut Heap<'_>,
	job: &mut Record,
	target_id: Id,
	instruction: Record,
	op: Op,
	key: impl Into<PropertyKey>,
) -> Result<(), MemoryError> {
	let key = key.into();
	let private = key.is_private(heap);
	let input = heap.read(target_id);
	let (mut target, receiver) = if input.kind == Kind::SuperReference {
		let Some(mut target) = object::from_id(heap, input.edges[1]) else {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		};
		target.edges[0] = input.edges[0];
		(target, super_receiver(heap, input))
	} else {
		(input, input)
	};
	if private && target.data[0] == intrinsic::PROXY {
		let store = crate::proxy::private_store(heap, target.edges[1], false)?;
		if store == Id::NONE {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		let original = target;
		target = object::ordinary(store);
		target.edges[0] = original.edges[0];
	}
	let frame = job.edges[NATIVE];
	if heap
		.get(frame)
		.is_some_and(|record| record.kind == Kind::ByteAccess)
	{
		let Some(mut value) = crate::buffer::access_element(heap, frame, None)?
		else {
			return Ok(());
		};
		let id = job.edges[STACK];
		value.edges[0] = target.edges[0];
		heap.write(id, value);
		job.edges[ACTIVE] = instruction.edges[0];
		job.edges[NATIVE] = Id::NONE;
		return Ok(());
	}
	let read = matches!(op, Op::GetProperty | Op::GetIndex);
	let assignment = matches!(op, Op::SetProperty | Op::SetIndex);
	if !read
		&& target.data[0] == intrinsic::BUILTIN_FUNCTION
		&& intrinsic::Builtin::from_operand(target)
			== Some(intrinsic::Builtin::Object)
		&& target.edges[1] == Id::NONE
	{
		let id = object::object_constructor(heap)?;
		let mut resolved = object::from_id(heap, id).unwrap();
		resolved.edges[0] = target.edges[0];
		target = resolved;
	}
	if (read || assignment) && target.data[0] == intrinsic::PROXY {
		let input = heap.read(job.edges[STACK]);
		let key = if op == Op::GetIndex {
			input
		} else if op == Op::SetIndex {
			heap.read(input.edges[0])
		} else {
			let Some(key) =
				named_property_operand(heap, job, key.name().unwrap())?
			else {
				return Ok(());
			};
			key
		};
		job.edges[STACK] = target.edges[0];
		if assignment {
			return start_proxy_set(
				heap,
				job,
				instruction.edges[0],
				target,
				[key, input, receiver],
				true,
			);
		}
		return start_proxy_get(
			heap,
			job,
			instruction.edges[0],
			target,
			key,
			receiver,
			true,
		);
	}
	if read
		&& let Some(mut value) = crate::builtin_namespace::read_initial_property(
			heap,
			target.edges[1],
			key,
		) {
		attach_receiver(heap, &mut value, receiver)?;
		let mut value = intrinsic::materialize(heap, value)?;
		value.edges[0] = target.edges[0];
		heap.write(job.edges[STACK], value);
		job.edges[ACTIVE] = instruction.edges[0];
		job.edges[NATIVE] = Id::NONE;
		return Ok(());
	}
	if target.data[0] == intrinsic::TYPED_ARRAY
		&& key
			.name()
			.is_some_and(|name| text::canonical_numeric_name(heap, name))
	{
		let id = job.edges[STACK];
		if read {
			write_scalar(heap, id, target.edges[0], Value::Undefined);
		} else {
			let mut value = heap.read(id);
			if !typed_element_ready(heap, target.edges[1], value) {
				return convert_typed_index_value(
					heap,
					job,
					target.edges[1],
					None,
					value,
					op == Op::SetIndex,
				);
			}
			value.edges[0] = target.edges[0];
			heap.write(id, value);
		}
		job.edges[NATIVE] = Id::NONE;
		job.edges[ACTIVE] = instruction.edges[0];
		return Ok(());
	}
	let string_id = if target.data[0] == intrinsic::TEXT {
		Some(target.edges[1])
	} else {
		heap.get(target.edges[1])
			.and_then(|data| object::boxed_string_id(heap, data))
	};
	if target.data[0] == intrinsic::ARRAY
		&& read
		&& key.matches(heap, b"length")
	{
		let mut value = array::length_operand(heap, target.edges[1]);
		value.edges[0] = target.edges[0];
		heap.write(job.edges[STACK], value);
		job.edges[ACTIVE] = instruction.edges[0];
		return Ok(());
	}
	if let Some(string_id) = string_id
		&& let Some(string) = heap.get(string_id)
		&& let Some(name) = key.name()
		&& let Some(property) = text::own_property(heap, string, name)
	{
		if !read {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		let mut value = match property {
			text::StringProperty::Length => text::length_operand(string),
			text::StringProperty::Index(index) => {
				if frame == Id::NONE {
					job.edges[NATIVE] =
						text::start_access(heap, string_id, index)?;
					return Ok(());
				}
				let Some(unit) = text::access(heap, frame) else {
					return Ok(());
				};
				text::operand(text::single_unit(heap, unit)?)
			}
		};
		value.edges[0] = target.edges[0];
		heap.write(job.edges[STACK], value);
		job.edges[ACTIVE] = instruction.edges[0];
		job.edges[NATIVE] = Id::NONE;
		return Ok(());
	}
	let function_prototype = target.data[0] == intrinsic::SCRIPT_FUNCTION
		&& lexical::has_own_prototype(heap.read(target.edges[1]))
		&& key.matches(heap, b"prototype");
	if function_prototype
		&& !read
		&& !lexical::prototype_writable(heap.read(target.edges[1]))
	{
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	enum VirtualProperty {
		ArrayLength(Id),
		TypedElement(Id, u32),
		TypedInvalid(Id),
	}
	let mut virtual_property = None;
	let property = if function_prototype {
		Id::NONE
	} else if frame == Id::NONE {
		let owner = match target.data[0] {
			intrinsic::TEXT => object::string_prototype(heap)?,
			intrinsic::SYMBOL => crate::symbol::prototype(heap)?,
			intrinsic::BIGINT => crate::bigint::prototype(heap)?,
			intrinsic::PRIMITIVE
				if crate::boolean::primitive(target).is_some() =>
			{
				crate::boolean::prototype(heap)?
			}
			intrinsic::PRIMITIVE => crate::number::prototype(heap)?,
			_ => target.edges[1],
		};
		job.edges[NATIVE] = object::prepare_search(
			heap,
			owner,
			!private && (read || assignment),
		)?;
		return Ok(());
	} else {
		match object::search(heap, frame, key)? {
			object::Search::Pending => return Ok(()),
			object::Search::Proxy(proxy) => {
				let mut receiver = receiver;
				receiver.edges[0] = target.edges[0];
				return continue_at_proxy_prototype(
					heap, job, op, proxy, receiver,
				);
			}
			object::Search::Found(id) => id,
			object::Search::Missing => Id::NONE,
			object::Search::ArrayLength(array) => {
				virtual_property = Some(VirtualProperty::ArrayLength(array));
				Id::NONE
			}
			object::Search::TypedElement(view, index) => {
				virtual_property =
					Some(VirtualProperty::TypedElement(view, index));
				Id::NONE
			}
			object::Search::TypedInvalid(view) => {
				virtual_property = Some(VirtualProperty::TypedInvalid(view));
				Id::NONE
			}
		}
	};
	if private && property == Id::NONE {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	let id = job.edges[STACK];
	if read && let Some(virtual_property) = virtual_property {
		let mut value = match virtual_property {
			VirtualProperty::ArrayLength(array) => {
				array::length_operand(heap, array)
			}
			VirtualProperty::TypedElement(view, index) => {
				let mut key = Record::new(Kind::Operand);
				Value::Number(f64::from(index)).encode(&mut key);
				let access = crate::buffer::start_access(heap, view, key)?;
				if access != Id::NONE {
					job.edges[NATIVE] = access;
					return Ok(());
				}
				Record::new(Kind::Operand)
			}
			VirtualProperty::TypedInvalid(_) => Record::new(Kind::Operand),
		};
		value.edges[0] = target.edges[0];
		heap.write(id, value);
		job.edges[ACTIVE] = instruction.edges[0];
		job.edges[NATIVE] = Id::NONE;
		return Ok(());
	}
	if let Some(accessor) = heap.get(property).and_then(object::accessor) {
		if read
			&& let Some(getter) = object::accessor_method(heap, accessor, false)
		{
			return call_getter(
				heap,
				job,
				getter,
				receiver,
				instruction.edges[0],
				true,
			);
		}
		if assignment {
			if let Some(setter) = object::accessor_method(heap, accessor, true)
			{
				let value = heap.read(id);
				return call_setter(
					heap,
					job,
					setter,
					receiver,
					value,
					instruction.edges[0],
				);
			}
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		if private && read {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
	}
	if read {
		let mut value = if function_prototype {
			object::function_prototype(heap, target.edges[1])?
		} else if let Some(property) = heap.get(property) {
			object::operand(property)
		} else {
			Record::new(Kind::Operand)
		};
		if intrinsic::Builtin::from_operand(value)
			== Some(intrinsic::Builtin::Eval)
		{
			value.data[2] = 0;
		}
		attach_receiver(heap, &mut value, receiver)?;
		let mut value = intrinsic::materialize(heap, value)?;
		value.edges[0] = target.edges[0];
		heap.write(id, value);
	} else {
		if crate::coercion::is_primitive(target) {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		let mut value = heap.read(id);
		if function_prototype {
			object::assign_function_prototype(heap, target.edges[1], value)?;
		} else if let Some(virtual_property) = virtual_property {
			match virtual_property {
				VirtualProperty::ArrayLength(array) => {
					if !array::length_writable(heap.read(array))
						|| target.edges[1] == array
						|| !object::is_extensible(heap.read(target.edges[1]))
					{
						raise_runtime(heap, job, TYPE);
						return Ok(());
					}
					object::set_property(
						heap,
						target.edges[1],
						Id::NONE,
						key,
						value,
					)?;
				}
				VirtualProperty::TypedElement(view, index) => {
					if target.edges[1] == view {
						return convert_typed_index_value(
							heap,
							job,
							view,
							Some(index),
							value,
							op == Op::SetIndex,
						);
					}
					if !object::is_extensible(heap.read(target.edges[1])) {
						raise_runtime(heap, job, TYPE);
						return Ok(());
					}
					object::set_property(
						heap,
						target.edges[1],
						Id::NONE,
						key,
						value,
					)?;
				}
				VirtualProperty::TypedInvalid(view) => {
					if target.edges[1] == view {
						return convert_typed_index_value(
							heap,
							job,
							view,
							None,
							value,
							op == Op::SetIndex,
						);
					}
				}
			}
		} else {
			let mut property = property;
			if assignment && let Some(current) = heap.get(property) {
				if object::attributes(current) & object::WRITABLE == 0 {
					raise_runtime(heap, job, TYPE);
					return Ok(());
				}
				let owner = object::search_owner(heap, frame);
				if owner != Id::NONE && owner != target.edges[1] {
					property = Id::NONE;
				}
			}
			if property == Id::NONE
				&& !object::is_extensible(heap.read(target.edges[1]))
			{
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			let accessor = instruction.data[compiler::ACCESSOR_MODE];
			if !assignment && accessor != 0 {
				object::define_accessor_method(
					heap,
					target.edges[1],
					property,
					key,
					value,
					accessor == compiler::SETTER,
					object::CONFIGURABLE | object::ENUMERABLE,
				)?;
			} else if assignment {
				object::set_property(
					heap,
					target.edges[1],
					property,
					key,
					value,
				)?;
			} else {
				object::set_data_property(
					heap,
					target.edges[1],
					property,
					key,
					value,
					object::DATA_ATTRIBUTES,
				)?;
			}
		}
		if matches!(op, Op::DefineProperty | Op::DefineIndex) {
			lexical::assign_method_home(heap, value, target.edges[1]);
			job.edges[STACK] = target_id;
		} else {
			intrinsic::detach_receiver(&mut value);
			value.edges[0] = target.edges[0];
			heap.write(id, value);
		}
	}
	job.edges[ACTIVE] = instruction.edges[0];
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn super_receiver(heap: &Heap<'_>, reference: Record) -> Record {
	let mut receiver = heap
		.get(reference.edges[2])
		.unwrap_or_else(|| Record::new(Kind::Operand));
	receiver.edges[0] = reference.edges[0];
	receiver
}

fn virtual_property_writable(
	heap: &Heap<'_>,
	target: Record,
	key: PropertyKey,
) -> Option<bool> {
	match target.kind {
		Kind::Array if key.matches(heap, b"length") => {
			Some(array::length_writable(target))
		}
		Kind::Function
			if lexical::has_own_prototype(target)
				&& key.matches(heap, b"prototype") =>
		{
			Some(lexical::prototype_writable(target))
		}
		_ => {
			let string = object::boxed_string(heap, target)?;
			text::own_property(heap, string, key.name()?).map(|_| false)
		}
	}
}

fn set_super_property(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	reference_id: Id,
	key: PropertyKey,
) -> Result<(), MemoryError> {
	let mut reference = heap.read(reference_id);
	let receiver = super_receiver(heap, reference);
	let frame = job.edges[NATIVE];
	let value_id = job.edges[STACK];
	let mut value = heap.read(value_id);
	if reference.data[0] == 0 {
		let base = reference.edges[1];
		let Some(target) = heap.get(base) else {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		};
		if target.kind == Kind::Proxy {
			return object_property(
				heap,
				job,
				reference_id,
				instruction,
				Op::decode(instruction.data[0]).unwrap(),
				key,
			);
		}
		let writable = if let Some(writable) =
			virtual_property_writable(heap, target, key)
		{
			writable
		} else if frame == Id::NONE {
			job.edges[NATIVE] = object::prepare_search(heap, base, true)?;
			return Ok(());
		} else {
			match object::search(heap, frame, key)? {
				object::Search::Pending => return Ok(()),
				object::Search::Proxy(proxy) => {
					let mut receiver = receiver;
					receiver.edges[0] = reference.edges[0];
					return continue_at_proxy_prototype(
						heap,
						job,
						Op::decode(instruction.data[0]).unwrap(),
						proxy,
						receiver,
					);
				}
				object::Search::ArrayLength(array) => {
					array::length_writable(heap.read(array))
				}
				object::Search::TypedElement(_, _) => true,
				object::Search::TypedInvalid(_) => false,
				object::Search::Missing => true,
				object::Search::Found(id) => {
					let property = heap.read(id);
					if let Some(accessor) = object::accessor(property) {
						if let Some(setter) =
							object::accessor_method(heap, accessor, true)
						{
							return call_setter(
								heap,
								job,
								setter,
								receiver,
								value,
								instruction.edges[0],
							);
						}
						false
					} else {
						object::attributes(property) & object::WRITABLE != 0
					}
				}
			}
		};
		if !writable || !object::stores_properties(receiver) {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		reference.data[0] = 1;
		heap.write(reference_id, reference);
		job.edges[NATIVE] = Id::NONE;
		return Ok(());
	}
	let owner = receiver.edges[1];
	let target = heap.read(owner);
	if let Some(writable) = virtual_property_writable(heap, target, key) {
		if !writable {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		if target.kind == Kind::Array {
			return assign_array_length(
				heap,
				job,
				instruction,
				receiver,
				value,
			);
		}
		object::assign_function_prototype(heap, owner, value)?;
	} else if target.kind == Kind::Array
		&& let Some(index) =
			key.name().and_then(|name| text::index_name(heap, name))
	{
		if frame == Id::NONE {
			job.edges[NATIVE] = array::start_search(heap, owner, index)?;
			return Ok(());
		}
		let result = array::search(heap, frame);
		let writable = match result {
			array::Search::Pending => return Ok(()),
			array::Search::Found(id) => writable_own_data(heap.read(id)),
			array::Search::Missing { .. } => {
				object::is_extensible(target)
					&& (array::length_writable(target)
						|| index < array::length(heap, owner))
			}
		};
		if !writable {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
		array::put(heap, owner, frame, result, value)?;
	} else {
		if frame == Id::NONE {
			job.edges[NATIVE] = object::prepare_search(heap, owner, false)?;
			return Ok(());
		}
		let property = match object::search(heap, frame, key)? {
			object::Search::Pending => return Ok(()),
			object::Search::Found(id) if writable_own_data(heap.read(id)) => id,
			object::Search::Missing if object::is_extensible(target) => {
				Id::NONE
			}
			object::Search::ArrayLength(_)
			| object::Search::TypedElement(_, _)
			| object::Search::TypedInvalid(_) => {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			_ => {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
		};
		object::set_property(heap, owner, property, key, value)?;
	}
	intrinsic::detach_receiver(&mut value);
	value.edges[0] = reference.edges[0];
	heap.write(value_id, value);
	job.edges[ACTIVE] = instruction.edges[0];
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn writable_own_data(property: Record) -> bool {
	object::accessor(property).is_none()
		&& object::attributes(property) & object::WRITABLE != 0
}

fn call_getter(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut getter: Record,
	mut receiver: Record,
	mut next: Id,
	method: bool,
) -> Result<(), MemoryError> {
	heap.require(3 + 2 * u32::from(method))?;
	attach_receiver(heap, &mut getter, receiver)?;
	getter.edges[0] = receiver.edges[0];
	if method {
		receiver.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut receiver);
		let mut resume = Record::new(Kind::Instruction);
		resume.data[0] = Op::AccessorResult as u8;
		resume.edges[0] = next;
		resume.edges[1] = heap.allocate(receiver)?;
		next = heap.allocate(resume)?;
	}
	let stack = heap.allocate(getter)?;
	install_accessor_call(heap, job, stack, next, 0)
}

fn call_setter(
	heap: &mut Heap<'_>,
	job: &mut Record,
	setter: Record,
	receiver: Record,
	value: Record,
	next: Id,
) -> Result<(), MemoryError> {
	call_setter_returning(heap, job, setter, receiver, value, value, next)
}

fn call_setter_returning(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut setter: Record,
	receiver: Record,
	mut value: Record,
	mut result: Record,
	next: Id,
) -> Result<(), MemoryError> {
	heap.require(6)?;
	attach_receiver(heap, &mut setter, receiver)?;
	intrinsic::detach_receiver(&mut value);
	intrinsic::detach_receiver(&mut result);
	result.edges[0] = receiver.edges[0];
	setter.edges[0] = heap.allocate(result)?;
	value.edges[0] = heap.allocate(setter)?;
	let stack = heap.allocate(value)?;
	let mut drop_result = Record::new(Kind::Instruction);
	drop_result.data[0] = Op::Drop as u8;
	drop_result.edges[0] = next;
	let next = heap.allocate(drop_result)?;
	install_accessor_call(heap, job, stack, next, 1)
}

fn install_accessor_call(
	heap: &mut Heap<'_>,
	job: &mut Record,
	stack: Id,
	next: Id,
	arguments: u32,
) -> Result<(), MemoryError> {
	install_call(heap, job, stack, next, arguments, Op::Call)
}

fn install_call(
	heap: &mut Heap<'_>,
	job: &mut Record,
	stack: Id,
	next: Id,
	arguments: u32,
	op: Op,
) -> Result<(), MemoryError> {
	let mut call = Record::new(Kind::Instruction);
	call.data[0] = op as u8;
	call.edges[0] = next;
	call.edges[2] = job.edges[CODE];
	call.set_word(20, arguments);
	job.edges[ACTIVE] = heap.allocate(call)?;
	job.edges[STACK] = stack;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn convert_bigint(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Option<Id>,
	input: Record,
	cursor: Id,
	allow_number: bool,
) -> Result<Option<Id>, MemoryError> {
	use crate::bigint;
	let input = match heap.get(cursor) {
		Some(state) if state.kind == Kind::BigIntParse => {
			return Ok(match bigint::parse_step(heap, cursor)? {
				bigint::Parse::Pending => None,
				bigint::Parse::Invalid => {
					raise_runtime(heap, job, SYNTAX);
					None
				}
				bigint::Parse::Done(value) => {
					bigint::finish(heap, value);
					Some(value)
				}
			});
		}
		Some(state) => {
			let Some(value) = crate::coercion::result(heap, state) else {
				continue_coercion(heap, job, frame.unwrap_or(cursor), cursor)?;
				return Ok(None);
			};
			value
		}
		None if crate::coercion::supports_object(input) => {
			let cursor = crate::coercion::start(heap, input, Hint::Number)?;
			set_bigint_cursor(heap, job, frame, cursor);
			return Ok(None);
		}
		None => input,
	};
	let numeric = match input.data[0] {
		intrinsic::BIGINT => return Ok(Some(input.edges[1])),
		intrinsic::TEXT => {
			let cursor = bigint::start_string(heap, heap.read(input.edges[1]))?;
			set_bigint_cursor(heap, job, frame, cursor);
			return Ok(None);
		}
		intrinsic::PRIMITIVE => match Value::decode(&input).unwrap() {
			Value::Boolean(value) => Some(f64::from(value)),
			Value::Number(number) if allow_number => {
				if !number.is_finite() || libm::trunc(number) != number {
					raise_runtime(heap, job, RANGE);
					return Ok(None);
				}
				Some(number)
			}
			_ => None,
		},
		_ => None,
	};
	if let Some(numeric) = numeric {
		bigint::from_number(heap, numeric).map(Some)
	} else {
		raise_runtime(heap, job, TYPE);
		Ok(None)
	}
}

fn set_bigint_cursor(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Option<Id>,
	cursor: Id,
) {
	if let Some(frame) = frame {
		native::set_builtin_cursor(heap, frame, cursor);
	} else {
		job.edges[NATIVE] = cursor;
	}
}

fn continue_coercion(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	state: Id,
) -> Result<Option<Record>, MemoryError> {
	use crate::coercion::Step;
	match crate::coercion::step(heap, state)? {
		Step::Pending => {}
		Step::ReadProxy {
			target,
			key,
			receiver,
		} => {
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::CoercionResult as u8;
			resume.data[1] = 1;
			resume.edges[0] = job.edges[ACTIVE];
			resume.edges[1] = frame;
			resume.edges[2] = state;
			let rest = job.edges[STACK];
			request_proxy_builtin(
				heap,
				job,
				resume,
				rest,
				intrinsic::Builtin::ReflectGet,
				&[target, key, receiver],
			)?;
		}
		Step::Done(value) => return Ok(Some(value)),
		Step::Invalid => raise_runtime(heap, job, TYPE),
		Step::Uninitialized => raise_runtime(heap, job, REFERENCE),
		Step::Call {
			callable,
			receiver,
			getter,
			argument,
		} => {
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::CoercionResult as u8;
			resume.data[1] = u8::from(getter);
			resume.edges[1] = frame;
			resume.edges[2] = state;
			call_and_resume(
				heap,
				job,
				resume,
				callable,
				receiver,
				argument.map(Hint::name),
			)?;
		}
	}
	Ok(None)
}

fn call_and_resume(
	heap: &mut Heap<'_>,
	job: &mut Record,
	resume: Record,
	callable: Record,
	receiver: Record,
	argument: Option<&str>,
) -> Result<(), MemoryError> {
	if argument.is_some() {
		heap.require(7)?;
	}
	let argument = argument
		.map(|name| text::ascii(heap, name).map(text::operand))
		.transpose()?;
	call_with_arguments(
		heap,
		job,
		resume,
		callable,
		receiver,
		argument.as_slice(),
	)
}

fn call_with_arguments(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut resume: Record,
	callable: Record,
	receiver: Record,
	arguments: &[Record],
) -> Result<(), MemoryError> {
	resume.edges[0] = job.edges[ACTIVE];
	call_with_arguments_to(heap, job, resume, callable, receiver, arguments)
}

fn call_with_arguments_to(
	heap: &mut Heap<'_>,
	job: &mut Record,
	resume: Record,
	mut callable: Record,
	receiver: Record,
	arguments: &[Record],
) -> Result<(), MemoryError> {
	let argc = arguments.len() as u32;
	heap.require(4 + argc)?;
	let resume = heap.allocate(resume)?;
	attach_receiver(heap, &mut callable, receiver)?;
	callable.edges[0] = job.edges[STACK];
	let mut stack = heap.allocate(callable)?;
	for mut value in arguments.iter().copied() {
		value.edges[0] = stack;
		stack = heap.allocate(value)?;
	}
	install_accessor_call(heap, job, stack, resume, argc)
}

fn call_with_argument_list(
	heap: &mut Heap<'_>,
	job: &mut Record,
	mut resume: Record,
	mut function: Record,
	arguments: Id,
) -> Result<(), MemoryError> {
	heap.require(5)?;
	resume.edges[0] = job.edges[ACTIVE];
	intrinsic::detach_receiver(&mut function);
	function.edges[0] = job.edges[STACK];
	let mut call = Record::new(Kind::Instruction);
	call.data[0] = Op::Call as u8;
	call.edges[0] = heap.allocate(resume)?;
	job.edges[ACTIVE] = heap.allocate(call)?;
	job.edges[STACK] = heap.allocate(function)?;
	job.edges[NATIVE] = native::start_with_arguments(heap, arguments)?;
	Ok(())
}

fn drive_proxy_integrity(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	instruction: Record,
	state: Id,
) -> Result<bool, MemoryError> {
	use crate::proxy_integrity::{self, Step};
	let make_resume = || {
		let mut resume = Record::new(Kind::Instruction);
		resume.data[0] = Op::ProxyIntegrityResult as u8;
		resume.edges[1] = frame;
		resume.edges[2] = state;
		resume
	};
	let mut request = |heap: &mut Heap<'_>,
	                   method: intrinsic::Builtin,
	                   args: &[Record]|
	 -> Result<(), MemoryError> {
		let mut resume = make_resume();
		resume.edges[0] = job.edges[ACTIVE];
		let rest = job.edges[STACK];
		request_proxy_builtin(heap, job, resume, rest, method, args)
	};
	match proxy_integrity::step(heap, state)? {
		Step::Pending => Ok(true),
		Step::RequestPreventExtensions { proxy } => {
			request(
				heap,
				intrinsic::Builtin::ReflectPreventExtensions,
				&[proxy],
			)?;
			Ok(true)
		}
		Step::RequestIsExtensible { proxy } => {
			request(heap, intrinsic::Builtin::ReflectIsExtensible, &[proxy])?;
			Ok(true)
		}
		Step::RequestOwnKeys { proxy } => {
			request(heap, intrinsic::Builtin::ReflectOwnKeys, &[proxy])?;
			Ok(true)
		}
		Step::RequestDescriptor { proxy, key } => {
			request(
				heap,
				intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
				&[proxy, key],
			)?;
			Ok(true)
		}
		Step::RequestDefine {
			proxy,
			key,
			descriptor,
		} => {
			request(
				heap,
				intrinsic::Builtin::ReflectDefineProperty,
				&[proxy, key, descriptor],
			)?;
			Ok(true)
		}
		Step::Done(result) => {
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
			Ok(false)
		}
		Step::TypeError => {
			raise_runtime(heap, job, TYPE);
			Ok(false)
		}
	}
}

fn drive_object_assignment(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	state: Id,
) -> Result<Option<Record>, MemoryError> {
	use crate::object_assign::{self, Step};
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::AssignPropertyResult as u8;
	resume.edges[1] = frame;
	resume.edges[2] = state;
	match object_assign::step(heap, state)? {
		Step::Pending => {}
		Step::ReadGetter { getter, receiver } => {
			call_and_resume(heap, job, resume, getter, receiver, None)?;
		}
		Step::RequestKeys { proxy } => {
			resume.edges[0] = job.edges[ACTIVE];
			let rest = job.edges[STACK];
			request_proxy_builtin(
				heap,
				job,
				resume,
				rest,
				intrinsic::Builtin::ReflectOwnKeys,
				&[proxy],
			)?;
		}
		Step::RequestDescriptor { proxy, key } => {
			resume.edges[0] = job.edges[ACTIVE];
			let rest = job.edges[STACK];
			request_proxy_builtin(
				heap,
				job,
				resume,
				rest,
				intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
				&[proxy, key],
			)?;
		}
		Step::RequestGet { proxy, key } => {
			resume.edges[0] = job.edges[ACTIVE];
			let rest = job.edges[STACK];
			request_proxy_builtin(
				heap,
				job,
				resume,
				rest,
				intrinsic::Builtin::ReflectGet,
				&[proxy, key, proxy],
			)?;
		}
		Step::Set {
			target,
			key,
			value,
			define,
		} => {
			heap.require(5)?;
			resume.data[1] = 1;
			resume.edges[0] = job.edges[ACTIVE];
			let mut setter = Record::new(Kind::Instruction);
			setter.data[0] = if define {
				Op::DefineIndex
			} else {
				Op::SetIndex
			} as u8;
			setter.edges[0] = heap.allocate(resume)?;
			let mut stack = job.edges[STACK];
			for mut operand in [target, key, value] {
				operand.edges[0] = stack;
				stack = heap.allocate(operand)?;
			}
			job.edges[STACK] = stack;
			job.edges[ACTIVE] = heap.allocate(setter)?;
			job.edges[NATIVE] = Id::NONE;
		}
		Step::Done(result) => return Ok(Some(result)),
		Step::Uninitialized => raise_runtime(heap, job, REFERENCE),
	}
	Ok(None)
}

fn guard_iterator_body(
	heap: &mut Heap<'_>,
	job: &mut Record,
	protocol: Id,
) -> Result<(), MemoryError> {
	job.edges[STACK] =
		crate::iteration::attach_protocol(heap, protocol, job.edges[STACK])?;
	install_iterator_handler(heap, job, BINDING_ITERATOR_HANDLER)?;
	crate::iterator_protocol::enter_body(heap, protocol);
	Ok(())
}

fn leave_iterator_body(heap: &mut Heap<'_>, job: &mut Record, protocol: Id) {
	let handler = heap.read(job.edges[STACK]);
	job.edges[STACK] = heap.read(handler.edges[0]).edges[0];
	crate::iterator_protocol::leave_body(heap, protocol);
}

fn guard_promise_rejection(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	state: Id,
) -> Result<(), MemoryError> {
	let mut guard = Record::new(Kind::Handler);
	guard.data[0] = PROMISE_REJECTION_HANDLER;
	guard.edges[0] = job.edges[STACK];
	guard.edges[1] = job.edges[ACTIVE];
	guard.edges[2] = state;
	guard.edges[3] = frame;
	job.edges[STACK] = heap.allocate(guard)?;
	Ok(())
}

fn drive_combinator(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	state: Id,
) -> Result<Option<Record>, MemoryError> {
	use crate::combinator::{self, Step};
	use crate::iterator_protocol::{Mode, Step as IteratorStep};
	let op = Op::PromiseCombinatorValue;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = op as u8;
	resume.edges[1] = frame;
	resume.edges[2] = state;
	match combinator::step(heap, state)? {
		Step::Pending => {}
		Step::Construct {
			constructor,
			executor,
		} => {
			construct_with_arguments(
				heap,
				job,
				resume,
				constructor,
				&[executor],
			)?;
		}
		Step::Guard => {
			guard_promise_rejection(heap, job, frame, state)?;
			combinator::guarded(heap, state);
		}
		Step::Read { receiver, name } => {
			request_array_like(
				heap,
				job,
				frame,
				state,
				op,
				crate::apply_arguments::Request::Named { receiver, name },
			)?;
		}
		Step::Iterate(iterator) => {
			match drive_iterator_protocol(
				heap,
				job,
				iterator,
				frame,
				Mode::Read,
			)? {
				Some(IteratorStep::Value) => {
					heap.require(3)?;
					guard_iterator_body(heap, job, iterator)?;
					if !combinator::yielded(heap, state)? {
						raise_runtime(heap, job, RANGE);
					}
				}
				Some(IteratorStep::Done) => combinator::exhausted(heap, state)?,
				Some(IteratorStep::Invalid) => raise_runtime(heap, job, TYPE),
				None => {}
				_ => unreachable!(),
			}
		}
		Step::Resolve {
			method,
			receiver,
			argument,
		} => {
			call_with_arguments(
				heap,
				job,
				resume,
				method,
				receiver,
				&[argument],
			)?;
		}
		Step::Then {
			method,
			receiver,
			handlers,
		} => {
			call_with_arguments(
				heap, job, resume, method, receiver, &handlers,
			)?;
		}
		Step::Settle {
			method,
			argument,
			unguard,
		} => {
			heap.require(5)?;
			if unguard {
				job.edges[STACK] = heap.read(job.edges[STACK]).edges[0];
				combinator::unguard(heap, state);
			}
			call_with_arguments(
				heap,
				job,
				resume,
				method,
				Record::new(Kind::Operand),
				&[argument],
			)?;
		}
		Step::Done { value, guarded } => {
			if guarded {
				job.edges[STACK] = heap.read(job.edges[STACK]).edges[0];
			}
			return Ok(Some(value));
		}
		Step::Type => raise_runtime(heap, job, TYPE),
	}
	Ok(None)
}

fn drive_group_by(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	state: Id,
) -> Result<Option<Record>, MemoryError> {
	use crate::collection::group_by::{self, Step};
	use crate::iterator_protocol::{Mode, Step as Protocol};
	let mut action = group_by::step(heap, state)?;
	if let Step::Read(protocol) = action {
		action = match drive_iterator_protocol(
			heap,
			job,
			protocol,
			frame,
			Mode::Read,
		)? {
			Some(Protocol::Value) => {
				group_by::yielded(heap, state);
				Step::Pending
			}
			Some(Protocol::Done) => group_by::exhausted(heap, state)?,
			Some(Protocol::Invalid) => {
				raise_runtime(heap, job, TYPE);
				Step::Pending
			}
			None => Step::Pending,
			_ => unreachable!(),
		};
	}
	match action {
		Step::Done(value) => return Ok(Some(value)),
		Step::Pending => {}
		Step::IndexLimit(iterator) => {
			heap.require(2)?;
			guard_iterator_body(heap, job, iterator)?;
			raise_runtime(heap, job, TYPE);
		}
		Step::Callback {
			iterator,
			callback,
			element,
			index,
		} => {
			heap.require(8)?;
			guard_iterator_body(heap, job, iterator)?;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::GroupByKey as u8;
			resume.edges[1] = frame;
			resume.edges[2] = state;
			let mut position = Record::new(Kind::Operand);
			Value::Number(index as f64).encode(&mut position);
			call_with_arguments(
				heap,
				job,
				resume,
				heap.read(callback),
				Record::new(Kind::Operand),
				&[heap.read(element), position],
			)?;
		}
		Step::Read(_) => unreachable!(),
	}
	Ok(None)
}

fn drive_set_operation(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	state: Id,
) -> Result<Option<Record>, MemoryError> {
	use crate::collection::set_operation::{self, Step};
	use crate::iterator_protocol::{Mode, Step as Protocol};
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::SetOperationValue as u8;
	resume.edges[1] = frame;
	resume.edges[2] = state;
	match set_operation::step(heap, state)? {
		Step::Get { other, name } => {
			heap.require(4)?;
			resume.edges[0] = job.edges[ACTIVE];
			let resume = heap.allocate(resume)?;
			schedule_named_read(heap, job, resume, heap.read(other), name)?;
		}
		Step::CallHas {
			other,
			function,
			key,
		} => {
			call_with_arguments(
				heap,
				job,
				resume,
				heap.read(function),
				heap.read(other),
				&[heap.read(key)],
			)?;
		}
		Step::Acquire(protocol) => {
			match drive_iterator_protocol(
				heap,
				job,
				protocol,
				frame,
				Mode::Acquire,
			)? {
				Some(Protocol::Ready) => set_operation::keys_ready(heap, state),
				Some(Protocol::Invalid) => raise_runtime(heap, job, TYPE),
				None => {}
				_ => unreachable!(),
			}
		}
		Step::Iterate { protocol, closing } => {
			match drive_iterator_protocol(
				heap,
				job,
				protocol,
				frame,
				Mode::Read,
			)? {
				Some(Protocol::Done) => {
					return Ok(Some(if closing {
						set_operation::boolean(false)
					} else {
						set_operation::completed(heap, state)
					}));
				}
				Some(Protocol::Value) => set_operation::yielded(heap, state)?,
				Some(Protocol::Invalid) => raise_runtime(heap, job, TYPE),
				None => {}
				_ => unreachable!(),
			}
		}
		Step::Done(value) => return Ok(Some(value)),
		Step::Pending => {}
	}
	Ok(None)
}

fn drive_array_build(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	state: Id,
) -> Result<Option<Record>, MemoryError> {
	use crate::array_build::{self, Step};
	use crate::iterator_protocol::{Mode, Step as Protocol};
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ArrayBuildValue as u8;
	resume.edges[1] = frame;
	resume.edges[2] = state;
	match array_build::step(heap, state)? {
		Step::Pending => {}
		Step::Request(request) => request_array_like(
			heap,
			job,
			frame,
			state,
			Op::ArrayBuildValue,
			request,
		)?,
		Step::Construct { function, length } => {
			let function = heap.read(function);
			if let Some(length) = length {
				construct_with_length(heap, job, resume, function, length)?;
			} else {
				construct_with_arguments(heap, job, resume, function, &[])?;
			}
		}
		Step::Iterate(protocol) => {
			match drive_iterator_protocol(
				heap,
				job,
				protocol,
				frame,
				Mode::Read,
			)? {
				Some(Protocol::Value) => {
					heap.require(2)?;
					array_build::yielded(heap, state);
					guard_iterator_body(heap, job, protocol)?;
				}
				Some(Protocol::Done) => array_build::exhausted(heap, state),
				Some(Protocol::Invalid) => raise_runtime(heap, job, TYPE),
				None => {}
				_ => unreachable!(),
			}
		}
		Step::Map {
			function,
			receiver,
			value,
			index,
		} => {
			let mut position = Record::new(Kind::Operand);
			Value::Number(index as f64).encode(&mut position);
			let receiver = heap
				.get(receiver)
				.unwrap_or_else(|| Record::new(Kind::Operand));
			call_with_arguments(
				heap,
				job,
				resume,
				heap.read(function),
				receiver,
				&[heap.read(value), position],
			)?;
		}
		Step::ConvertNumber { cursor, value } => {
			request_property_number(heap, job, frame, cursor, value)?
		}
		Step::DefineProxy(definition) => {
			launch_proxy_definition(
				heap,
				job,
				frame,
				Op::ArrayBuildValue,
				state,
				definition,
			)?;
		}
		Step::Written(Some(protocol)) => {
			leave_iterator_body(heap, job, protocol)
		}
		Step::Written(None) => {}
		Step::IndexLimit(protocol) => {
			heap.require(2)?;
			guard_iterator_body(heap, job, protocol)?;
			raise_runtime(heap, job, TYPE);
		}
		Step::Done(result) => return Ok(Some(result)),
		Step::TypeError => raise_runtime(heap, job, TYPE),
		Step::RangeError => raise_runtime(heap, job, RANGE),
	}
	Ok(None)
}

fn finish_iterator_helper(
	heap: &mut Heap<'_>,
	job: &mut Record,
	state: Id,
	value: Record,
	done: bool,
) -> Result<Record, MemoryError> {
	use crate::iterator_helper;
	let result = crate::iterator_object::result(heap, value, done)?;
	if let Some(outer) = iterator_helper::outer_for_inner(heap, state) {
		leave_iterator_body(heap, job, outer);
	}
	iterator_helper::finish(heap, state, done);
	job.edges[STACK] = heap.read(job.edges[STACK]).edges[0];
	Ok(result)
}

fn set_iterator_property(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	receiver: Record,
	mut value: Record,
	property: crate::iterator_constructor::Property,
	cursor: Id,
) -> Result<(), MemoryError> {
	use crate::iterator_constructor::Property;
	let next = heap.read(job.edges[ACTIVE]).edges[0];
	if !object::stores_properties(receiver)
		|| receiver.edges[1] == crate::iterator_object::base_prototype(heap)?
	{
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	let owner = receiver.edges[1];
	if cursor == Id::NONE {
		let cursor = object::prepare_search(heap, owner, false)?;
		native::set_builtin_cursor(heap, frame, cursor);
		return Ok(());
	}
	let key = match property {
		Property::Constructor => None,
		Property::Tag => Some(PropertyKey::Symbol(crate::symbol::well_known(
			heap,
			crate::symbol::TO_STRING_TAG,
		)?)),
	};
	let search = if let Some(key) = key {
		object::search(heap, cursor, key)?
	} else {
		object::search_known_name(heap, cursor, b"constructor")?
	};
	match search {
		object::Search::Proxy(_)
		| object::Search::ArrayLength(_)
		| object::Search::TypedElement(_, _)
		| object::Search::TypedInvalid(_) => unreachable!(),
		object::Search::Pending => return Ok(()),
		object::Search::Missing if object::is_extensible(heap.read(owner)) => {
			if let Some(key) = key {
				object::set_property(heap, owner, Id::NONE, key, value)?;
			} else {
				heap.require(2)?;
				object::add_intrinsic_property(
					heap,
					owner,
					"constructor",
					value,
					object::DATA_ATTRIBUTES,
				)?;
			}
		}
		object::Search::Found(property) => {
			let entry = heap.read(property);
			if let Some(accessor) = object::accessor(entry)
				&& let Some(mut setter) =
					object::accessor_method(heap, accessor, true)
			{
				heap.require(5)?;
				let mut discard = Record::new(Kind::Instruction);
				discard.data[0] = Op::Void as u8;
				discard.edges[0] = next;
				let discard = heap.allocate(discard)?;
				attach_receiver(heap, &mut setter, receiver)?;
				setter.edges[0] = job.edges[STACK];
				value.edges[0] = heap.allocate(setter)?;
				let stack = heap.allocate(value)?;
				install_accessor_call(heap, job, stack, discard, 1)?;
				return Ok(());
			}
			if object::accessor(entry).is_some()
				|| object::attributes(entry) & object::WRITABLE == 0
			{
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			object::set_property(
				heap,
				owner,
				property,
				object::property_key(entry),
				value,
			)?;
		}
		object::Search::Missing => {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		}
	}
	job.edges[STACK] =
		native::push_result(heap, frame, job.edges[STACK], Value::Undefined);
	job.edges[ACTIVE] = next;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn drive_iterator_protocol(
	heap: &mut Heap<'_>,
	job: &mut Record,
	state: Id,
	frame: Id,
	mode: crate::iterator_protocol::Mode,
) -> Result<Option<crate::iterator_protocol::Step>, MemoryError> {
	use crate::iterator_protocol::{self, Key, Step};
	let action = iterator_protocol::step(heap, state, mode);
	let slots = match action {
		Step::Call { .. }
		| Step::Get {
			key: Key::Name(_), ..
		} => 4,
		Step::Get {
			key: Key::Symbol(index),
			..
		} => 4 + crate::symbol::well_known_slots(heap, index),
		Step::Await(_) => 3,
		Step::AwaitResult { .. } => 8,
		Step::RejectType => {
			let mut rejected = *job;
			raise_runtime(heap, &mut rejected, TYPE);
			await_rejected_completion(heap, &mut rejected, job.edges[STACK])?;
			*job = rejected;
			return Ok(None);
		}
		other => return Ok(Some(other)),
	};
	let guarded = iterator_protocol::defers_errors(heap, state);
	heap.require(slots + u32::from(guarded))?;
	if guarded {
		install_iterator_handler(heap, job, ASYNC_FROM_SYNC_HANDLER)?;
	}
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::IteratorProtocolResult as u8;
	resume.data[1] = u8::from(matches!(mode, iterator_protocol::Mode::Skip));
	resume.data[2] = u8::from(guarded);
	resume.edges[1] = frame;
	resume.edges[2] = state;
	match action {
		Step::Call { method, receiver } => {
			call_and_resume(heap, job, resume, method, receiver, None)?;
		}
		Step::Await(value) => {
			request_conversion(heap, job, resume, Op::Await, value)?;
		}
		Step::AwaitResult { value, done } => {
			let result = crate::iterator_object::result(heap, value, done)?;
			request_conversion(heap, job, resume, Op::Await, result)?;
		}
		Step::Get { mut receiver, key } => {
			resume.edges[0] = job.edges[ACTIVE];
			let mut get = Record::new(Kind::Instruction);
			get.edges[0] = heap.allocate(resume)?;
			intrinsic::detach_receiver(&mut receiver);
			receiver.edges[0] = job.edges[STACK];
			let mut stack = heap.allocate(receiver)?;
			match key {
				Key::Name(name) => {
					let name = linking::Name {
						cursor: syntax::store_source(heap, name, 0)?,
						offset: 0,
						length: name.len() as u32,
					};
					get = name_instruction(get, name);
					get.data[0] = Op::GetProperty as u8;
				}
				Key::Symbol(index) => {
					let symbol = crate::symbol::well_known(heap, index)?;
					let mut key = crate::symbol::operand(symbol);
					key.edges[0] = stack;
					stack = heap.allocate(key)?;
					get.data[0] = Op::GetIndex as u8;
				}
			}
			job.edges[ACTIVE] = heap.allocate(get)?;
			job.edges[STACK] = stack;
			job.edges[NATIVE] = Id::NONE;
		}
		_ => unreachable!(),
	}
	Ok(None)
}

fn install_iterator_handler(
	heap: &mut Heap<'_>,
	job: &mut Record,
	kind: u8,
) -> Result<(), MemoryError> {
	let mut handler = Record::new(Kind::Handler);
	handler.data[0] = kind;
	handler.edges[0] = job.edges[STACK];
	handler.edges[1] = job.edges[ACTIVE];
	handler.edges[2] = current_scope(heap, job);
	job.edges[STACK] = heap.allocate(handler)?;
	Ok(())
}

fn queue_class_element(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	op: Op,
) -> Result<(), MemoryError> {
	let initializer = heap.read(job.edges[STACK]);
	let (key, class) = match op {
		Op::AddClassFieldIndex => {
			let key = initializer.edges[0];
			(key, heap.read(key).edges[0])
		}
		Op::AddClassStaticBlock => (Id::NONE, initializer.edges[0]),
		_ => (job.edges[ACTIVE], initializer.edges[0]),
	};
	let static_element = op == Op::AddClassStaticBlock
		|| instruction.data[compiler::STATIC_METHOD] != 0;
	if static_element
		&& heap
			.get(key)
			.and_then(|key| crate::class::field_key(heap, key))
			.is_some_and(|key| key.matches(heap, b"prototype"))
	{
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	let class_object = heap.read(class).edges[1];
	crate::class::add_element(
		heap,
		class_object,
		key,
		initializer.edges[1],
		static_element,
	)?;
	let home = if static_element {
		class_object
	} else {
		lexical::method_home(heap, heap.read(class_object))
	};
	lexical::assign_method_home(heap, initializer, home);
	job.edges[STACK] = class;
	Ok(())
}

fn class_field_key_record(
	heap: &mut Heap<'_>,
	key: Id,
) -> Result<Option<Record>, MemoryError> {
	let record = heap.read(key);
	match record.kind {
		Kind::Operand
			if matches!(
				record.data[0],
				intrinsic::TEXT | intrinsic::SYMBOL
			) =>
		{
			Ok(Some(record))
		}
		Kind::Instruction if record.data[0] == Op::AddClassField as u8 => {
			let name = crate::linking::Name::from_instruction(record);
			let builder = text::copy_name(heap, name)?;
			loop {
				match text::step(heap, builder)? {
					text::Build::Running => {}
					text::Build::Done(text) => {
						return Ok(Some(text::operand(text)));
					}
					text::Build::Invalid => return Ok(None),
				}
			}
		}
		_ => Ok(None),
	}
}

fn start_class_proxy_field(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	receiver: Record,
	key: Id,
	value: Record,
) -> Result<(), MemoryError> {
	let Some(key) = class_field_key_record(heap, key)? else {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	};
	let descriptor =
		object::descriptor_object(heap, value, object::DATA_ATTRIBUTES)?;
	heap.require(8)?;
	let old_stack = job.edges[STACK];
	let mut scratch = Record::new(Kind::Operand);
	scratch.edges[0] = old_stack;
	let scratch = heap.allocate(scratch)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ClassElementResult as u8;
	resume.data[1] = 1;
	resume.edges[0] = job.edges[ACTIVE];
	resume.edges[1] = frame;
	resume.edges[2] = old_stack;
	let resume = heap.allocate(resume)?;
	let definition =
		crate::proxy::define::start(heap, receiver, key, descriptor, false)?;
	let mut proxy = Record::new(Kind::Instruction);
	proxy.data[0] = Op::ProxyDefine as u8;
	proxy.edges[0] = resume;
	proxy.edges[2] = definition;
	job.edges[ACTIVE] = heap.allocate(proxy)?;
	job.edges[STACK] = scratch;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn initialize_class_elements(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	let receiver = heap.read(job.edges[STACK]);
	let receiver_id = receiver.edges[1];
	let frame = job.edges[NATIVE];
	if frame == Id::NONE {
		let first = crate::class::static_elements(heap, receiver_id);
		if first == Id::NONE {
			job.edges[ACTIVE] = instruction.edges[0];
		} else {
			let mut state = Record::new(Kind::ClassElementState);
			state.edges[0] = first;
			job.edges[NATIVE] = heap.allocate(state)?;
			crate::class::clear_static_elements(heap, receiver_id);
		}
		return Ok(());
	}
	let mut state = heap.read(frame);
	if let Some(method) = heap.get(state.edges[3]) {
		let owner = if receiver.data[0] == intrinsic::PROXY {
			crate::proxy::private_store(heap, receiver_id, true)?
		} else if object::stores_properties(receiver) {
			receiver_id
		} else {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		};
		let search = state.edges[4];
		let key = object::property_key(method);
		if search == Id::NONE {
			state.edges[4] = object::prepare_search(heap, owner, false)?;
		} else {
			match object::search(heap, search, key)? {
				object::Search::Proxy(_) => unreachable!(),
				object::Search::Pending => return Ok(()),
				object::Search::Found(_)
				| object::Search::ArrayLength(_)
				| object::Search::TypedElement(_, _) => {
					raise_runtime(heap, job, TYPE);
					return Ok(());
				}
				object::Search::Missing | object::Search::TypedInvalid(_) => {}
			}
			if let Some(accessor) = object::accessor(method) {
				object::set_accessor_property(
					heap,
					owner,
					Id::NONE,
					key,
					accessor,
					0,
				)?;
			} else {
				object::set_data_property(
					heap,
					owner,
					Id::NONE,
					key,
					object::operand(method),
					0,
				)?;
			}
			state.edges[3] = object::next_property(method);
			state.edges[4] = Id::NONE;
		}
		heap.write(frame, state);
		return Ok(());
	}
	let Some(field) = heap.get(state.edges[0]) else {
		if instruction.data[compiler::POP_FIELD_RECEIVER] != 0 {
			job.edges[STACK] = receiver.edges[0];
		}
		job.edges[NATIVE] = Id::NONE;
		job.edges[ACTIVE] = instruction.edges[0];
		return Ok(());
	};
	let (next, key, initializer) = crate::class::element_parts(field);
	if initializer != Id::NONE && state.edges[1] == Id::NONE {
		let mut resume = Record::new(Kind::Instruction);
		resume.data[0] = Op::ClassElementResult as u8;
		resume.edges[1] = frame;
		let initializer = object::from_id(heap, initializer).unwrap();
		return call_and_resume(heap, job, resume, initializer, receiver, None);
	}
	if key != Id::NONE {
		use crate::property_definition::Step;
		let private = crate::class::field_key(heap, heap.read(key))
			.is_some_and(|key| key.is_private(heap));
		let value = heap
			.get(state.edges[1])
			.unwrap_or_else(|| Record::new(Kind::Operand));
		if !private && receiver.data[0] == intrinsic::PROXY {
			return start_class_proxy_field(
				heap, job, frame, receiver, key, value,
			);
		}
		let target = if private {
			if receiver.data[0] == intrinsic::PROXY {
				crate::proxy::private_store(heap, receiver_id, true)?
			} else if object::stores_properties(receiver) {
				receiver_id
			} else {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
		} else if object::stores_properties(receiver) {
			receiver_id
		} else {
			raise_runtime(heap, job, TYPE);
			return Ok(());
		};
		let definition = state.edges[2];
		if definition == Id::NONE {
			state.edges[2] = crate::property_definition::start_data(
				heap, target, key, value,
			)?;
			heap.write(frame, state);
			return Ok(());
		}
		match crate::property_definition::step(heap, definition)? {
			Step::Pending => return Ok(()),
			Step::Done(true) => {}
			Step::ConvertNumber { cursor, value } => {
				return request_property_number(
					heap, job, frame, cursor, value,
				);
			}
			Step::ReadAccessor { .. } | Step::Prepared => unreachable!(),
			error => {
				raise_runtime(
					heap,
					job,
					match error {
						Step::Range => RANGE,
						Step::Uninitialized => REFERENCE,
						_ => TYPE,
					},
				);
				return Ok(());
			}
		}
	}
	state.edges = [next, Id::NONE, Id::NONE, Id::NONE, Id::NONE];
	heap.write(frame, state);
	Ok(())
}

fn start_instance_elements(
	heap: &mut Heap<'_>,
	job: &mut Record,
	fields: Id,
	methods: Id,
	next: Id,
	pop: bool,
) -> Result<(), MemoryError> {
	let mut state = Record::new(Kind::ClassElementState);
	state.edges[0] = fields;
	state.edges[3] = methods;
	let mut instruction = Record::new(Kind::Instruction);
	instruction.data[0] = Op::InitializeInstanceElements as u8;
	instruction.data[compiler::POP_FIELD_RECEIVER] = u8::from(pop);
	instruction.edges[0] = next;
	job.edges[NATIVE] = heap.allocate(state)?;
	job.edges[ACTIVE] = heap.allocate(instruction)?;
	Ok(())
}

fn define_class_method(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	let method = heap.read(job.edges[STACK]);
	let computed = instruction.data[0] == Op::DefineClassIndex as u8;
	let class_id = if computed {
		heap.read(method.edges[0]).edges[0]
	} else {
		method.edges[0]
	};
	let class = heap.read(class_id);
	let property_key = if computed {
		let key = heap.read(method.edges[0]);
		let Some(property_key) = PropertyKey::from_operand(heap, key) else {
			if coerce_property_operand(heap, job, method.edges[0], key)? {
				return Ok(());
			}
			if !rewrite_property_key(heap, method.edges[0], key)? {
				raise_runtime(heap, job, TYPE);
			}
			return Ok(());
		};
		property_key
	} else {
		PropertyKey::from(linking::Name::from_instruction(instruction))
	};
	let static_method = instruction.data[compiler::STATIC_METHOD] != 0;
	if static_method && property_key.matches(heap, b"prototype") {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	let home = if static_method {
		class.edges[1]
	} else {
		object::function_prototype(heap, class.edges[1])?.edges[1]
	};
	let private = property_key.is_private(heap);
	let target = if private && !static_method {
		crate::class::instance_private_methods(heap, class.edges[1])?
	} else {
		home
	};
	let search = job.edges[NATIVE];
	if search == Id::NONE {
		job.edges[NATIVE] = object::prepare_search(heap, target, false)?;
		return Ok(());
	}
	let property = match object::search(heap, search, property_key)? {
		object::Search::Proxy(_)
		| object::Search::ArrayLength(_)
		| object::Search::TypedElement(_, _)
		| object::Search::TypedInvalid(_) => unreachable!(),
		object::Search::Pending => return Ok(()),
		object::Search::Found(property) => property,
		object::Search::Missing => Id::NONE,
	};
	let accessor = instruction.data[compiler::ACCESSOR_MODE];
	if accessor == 0 {
		object::set_data_property(
			heap,
			target,
			property,
			property_key,
			method,
			if private {
				0
			} else {
				object::WRITABLE | object::CONFIGURABLE
			},
		)?;
	} else {
		object::define_accessor_method(
			heap,
			target,
			property,
			property_key,
			method,
			accessor == compiler::SETTER,
			if private { 0 } else { object::CONFIGURABLE },
		)?;
	}
	lexical::assign_method_home(heap, method, home);
	job.edges[STACK] = class_id;
	job.edges[NATIVE] = Id::NONE;
	job.edges[ACTIVE] = instruction.edges[0];
	Ok(())
}

fn delete_property_operation(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	op: Op,
) -> Result<(), MemoryError> {
	let top = job.edges[STACK];
	let operand = heap.read(top);
	let owner = if op == Op::DeleteIndex {
		heap.read(operand.edges[0])
	} else {
		operand
	};
	if owner.kind == Kind::SuperReference {
		raise_runtime(heap, job, REFERENCE);
		return Ok(());
	}
	if owner.data[0] == intrinsic::PRIMITIVE
		&& matches!(Value::decode(&owner), Some(Value::Null | Value::Undefined))
	{
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	let property_key = if op == Op::DeleteIndex {
		if coerce_property_operand(heap, job, top, operand)? {
			return Ok(());
		}
		let Some(property_key) = PropertyKey::from_operand(heap, operand)
		else {
			if !rewrite_property_key(heap, top, operand)? {
				raise_runtime(heap, job, TYPE);
			}
			return Ok(());
		};
		property_key
	} else {
		PropertyKey::from(linking::Name::from_instruction(instruction))
	};
	if owner.data[0] == intrinsic::PROXY {
		let key = if op == Op::DeleteIndex {
			operand
		} else {
			let Some(key) = named_property_operand(
				heap,
				job,
				property_key.name().unwrap(),
			)?
			else {
				return Ok(());
			};
			key
		};
		job.edges[STACK] = owner.edges[0];
		return start_proxy_property_test(
			heap,
			job,
			instruction.edges[0],
			owner,
			key,
			crate::proxy::property::Test::StrictDelete,
		);
	}
	let Some(deleted) =
		delete_own_property(heap, owner, property_key, &mut job.edges[NATIVE])?
	else {
		return Ok(());
	};
	if !deleted {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	write_scalar(heap, top, owner.edges[0], Value::Boolean(true));
	job.edges[NATIVE] = Id::NONE;
	job.edges[ACTIVE] = instruction.edges[0];
	Ok(())
}

fn delete_own_property(
	heap: &mut Heap<'_>,
	owner: Record,
	key: PropertyKey,
	cursor: &mut Id,
) -> Result<Option<bool>, MemoryError> {
	let owner = intrinsic::materialize_method_owner(heap, owner)?;
	let id = owner.edges[1];
	let name = key.name();
	if owner.data[0] == intrinsic::TYPED_ARRAY
		&& let Some(index) = name.and_then(|name| text::index_name(heap, name))
	{
		return Ok(Some(index >= buffer::element_count(heap, heap.read(id))));
	}
	if owner.data[0] == intrinsic::TYPED_ARRAY
		&& name.is_some_and(|name| text::canonical_numeric_name(heap, name))
	{
		return Ok(Some(true));
	}
	if let Some(name) = name
		&& intrinsic::is_fixed_constant(
			heap,
			owner,
			name_instruction(Record::new(Kind::Instruction), name),
		) {
		return Ok(Some(false));
	}
	if owner.data[0] == intrinsic::MODULE_NAMESPACE
		&& key.is_well_known(heap, crate::symbol::TO_STRING_TAG)
	{
		return Ok(Some(false));
	}
	let unboxed = object::boxed_value(heap, owner).unwrap_or(owner);
	if unboxed.data[0] == intrinsic::TEXT
		&& let Some(name) = name
		&& text::own_property(heap, heap.read(unboxed.edges[1]), name).is_some()
	{
		return Ok(Some(false));
	}
	if owner.data[0] == intrinsic::ARRAY {
		if key.matches(heap, b"length") {
			return Ok(Some(false));
		}
		if let Some(index) = name.and_then(|name| text::index_name(heap, name))
		{
			if *cursor == Id::NONE {
				*cursor = array::start_search(heap, id, index)?;
				return Ok(None);
			}
			return Ok(match array::search(heap, *cursor) {
				array::Search::Pending => None,
				array::Search::Missing { .. } => Some(true),
				array::Search::Found(item) => {
					let configurable = object::attributes(heap.read(item))
						& object::CONFIGURABLE
						!= 0;
					if configurable {
						array::remove_item(heap, id, item);
					}
					Some(configurable)
				}
			});
		}
	}
	if owner.data[0] == intrinsic::SCRIPT_FUNCTION
		&& lexical::has_own_prototype(heap.read(id))
		&& key.matches(heap, b"prototype")
	{
		return Ok(Some(false));
	}
	let deleted = match owner.data[0] {
		_ if object::stores_properties(owner) => {
			if *cursor == Id::NONE {
				*cursor = object::prepare_search(heap, id, false)?;
				return Ok(None);
			}
			match object::search(heap, *cursor, key)? {
				object::Search::Proxy(_) => unreachable!(),
				object::Search::Pending => None,
				object::Search::Missing => Some(true),
				object::Search::ArrayLength(_)
				| object::Search::TypedElement(_, _)
				| object::Search::TypedInvalid(_) => Some(false),
				object::Search::Found(property) => {
					let configurable = object::attributes(heap.read(property))
						& object::CONFIGURABLE
						!= 0;
					if configurable {
						object::remove_property(heap, id, property, *cursor);
					}
					Some(configurable)
				}
			}
		}
		intrinsic::MODULE_NAMESPACE if let Some(name) = name => {
			if *cursor == Id::NONE {
				*cursor = export_resolution::start(heap, id, name, Id::NONE)?;
				return Ok(None);
			}
			match export_resolution::step(heap, *cursor)? {
				export_resolution::Step::Pending
				| export_resolution::Step::Waiting => None,
				export_resolution::Step::Found(_) => Some(false),
				export_resolution::Step::Missing
				| export_resolution::Step::Ambiguous => Some(true),
			}
		}
		_ => Some(true),
	};
	Ok(deleted)
}

fn rewrite_property_key(
	heap: &mut Heap<'_>,
	id: Id,
	key: Record,
) -> Result<bool, MemoryError> {
	let primitive = object::boxed_value(heap, key).unwrap_or(key);
	let mut value = if primitive.data[0] == intrinsic::SYMBOL {
		primitive
	} else {
		let Some(text) = text::primitive_text(heap, primitive)? else {
			return Ok(false);
		};
		text::operand(text)
	};
	value.edges[0] = key.edges[0];
	heap.write(id, value);
	Ok(true)
}

fn prepare_undefined_key(
	heap: &mut Heap<'_>,
	frame: Id,
) -> Result<(), MemoryError> {
	heap.require(3)?;
	let name = text::operand(text::ascii(heap, "undefined")?);
	let key = heap.allocate(name)?;
	native::set_property_key(heap, frame, key);
	Ok(())
}

fn convert_native_key(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	slot: Id,
	key: Record,
	cursor: Id,
) -> Result<(), MemoryError> {
	let mut value = key;
	if heap
		.get(cursor)
		.is_some_and(|entry| entry.kind == Kind::BigIntFormat)
	{
		let Some(text) = crate::bigint::format::step(heap, cursor)? else {
			return Ok(());
		};
		value = text::operand(text);
	} else if crate::coercion::supports_object(value) {
		if cursor == Id::NONE {
			let conversion = crate::coercion::start(heap, key, Hint::String)?;
			native::set_builtin_cursor(heap, frame, conversion);
			return Ok(());
		}
		let Some(primitive) = continue_coercion(heap, job, frame, cursor)?
		else {
			return Ok(());
		};
		value = primitive;
	}
	if value.data[0] == intrinsic::BIGINT {
		let cursor =
			crate::bigint::format::start(heap, heap.read(value.edges[1]), 10)?;
		native::set_builtin_cursor(heap, frame, cursor);
		return Ok(());
	}
	value.edges[0] = key.edges[0];
	if rewrite_property_key(heap, slot, value)? {
		native::set_builtin_cursor(heap, frame, Id::NONE);
	} else {
		raise_runtime(heap, job, TYPE);
	}
	Ok(())
}

fn property_membership(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	let top = job.edges[STACK];
	let owner = heap.read(top);
	let key_id = owner.edges[0];
	let key = heap.read(key_id);
	if crate::coercion::is_primitive(owner) {
		raise_runtime(heap, job, TYPE);
		return Ok(());
	}
	if !matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL) {
		if coerce_property_operand(heap, job, key_id, key)? {
			return Ok(());
		}
		if !rewrite_property_key(heap, key_id, key)? {
			raise_runtime(heap, job, TYPE);
		}
		return Ok(());
	}
	if owner.data[0] == intrinsic::PROXY
		&& !PropertyKey::from_operand(heap, key)
			.unwrap()
			.is_private(heap)
	{
		job.edges[STACK] = key.edges[0];
		return start_proxy_property_test(
			heap,
			job,
			instruction.edges[0],
			owner,
			key,
			crate::proxy::property::Test::Has,
		);
	}
	let found = match has_property(
		heap,
		owner,
		key,
		&mut job.edges[NATIVE],
		false,
		false,
	)? {
		PropertyPresence::Pending => return Ok(()),
		PropertyPresence::Proxy(proxy) => {
			let proxy = object::from_id(heap, proxy).unwrap();
			job.edges[STACK] = key.edges[0];
			return start_proxy_property_test(
				heap,
				job,
				instruction.edges[0],
				proxy,
				key,
				crate::proxy::property::Test::Has,
			);
		}
		PropertyPresence::Absent | PropertyPresence::TypedInvalid(_) => false,
		PropertyPresence::Present(..) => true,
		PropertyPresence::Uninitialized => unreachable!(),
	};
	write_scalar(heap, top, key.edges[0], Value::Boolean(found));
	job.edges[ACTIVE] = instruction.edges[0];
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

pub(crate) enum PropertyPresence {
	Pending,
	Proxy(Id),
	Absent,
	Present(Record, u8),
	TypedInvalid(Id),
	Uninitialized,
}

fn typed_element_presence(
	heap: &mut Heap<'_>,
	view: Id,
	key: Record,
	cursor: &mut Id,
	describe: bool,
) -> Result<PropertyPresence, MemoryError> {
	if !describe {
		return Ok(PropertyPresence::Present(
			Record::new(Kind::Operand),
			object::DATA_ATTRIBUTES,
		));
	}
	let access = crate::buffer::start_access(heap, view, key)?;
	if access == Id::NONE {
		return Ok(PropertyPresence::Present(
			Record::new(Kind::Operand),
			object::DATA_ATTRIBUTES,
		));
	}
	*cursor = access;
	Ok(PropertyPresence::Pending)
}

fn array_length_presence(heap: &Heap<'_>, array: Id) -> PropertyPresence {
	PropertyPresence::Present(
		array::length_operand(heap, array),
		object::WRITABLE * u8::from(array::length_writable(heap.read(array))),
	)
}

fn property_presence(property: Record, describe: bool) -> PropertyPresence {
	let value = if describe && object::accessor(property).is_some() {
		property
	} else {
		object::operand(property)
	};
	PropertyPresence::Present(value, object::attributes(property))
}

pub(crate) fn has_property(
	heap: &mut Heap<'_>,
	owner: Record,
	key: Record,
	cursor: &mut Id,
	own: bool,
	describe: bool,
) -> Result<PropertyPresence, MemoryError> {
	use PropertyPresence::{Absent, Pending, Present, Proxy, Uninitialized};
	let owner = intrinsic::materialize_method_owner(heap, owner)?;
	let property_key = PropertyKey::from_operand(heap, key).unwrap();
	let own = own || property_key.is_private(heap);
	if property_key.is_private(heap) && owner.data[0] == intrinsic::PROXY {
		let store = crate::proxy::private_store(heap, owner.edges[1], false)?;
		if store == Id::NONE {
			return Ok(Absent);
		}
		return has_property(
			heap,
			object::ordinary(store),
			key,
			cursor,
			true,
			describe,
		);
	}
	let name = property_key.name();
	let target = owner.edges[1];
	if !own && owner.data[0] == intrinsic::PROXY {
		return Ok(Proxy(target));
	}
	let empty = Record::new(Kind::Operand);
	if heap
		.get(*cursor)
		.is_some_and(|record| record.kind == Kind::ByteAccess)
	{
		return Ok(
			if let Some(value) =
				crate::buffer::access_element(heap, *cursor, None)?
			{
				Present(value, object::DATA_ATTRIBUTES)
			} else {
				Pending
			},
		);
	}
	let is_array = owner.data[0] == intrinsic::ARRAY;
	if owner.data[0] == intrinsic::TYPED_ARRAY
		&& let Some(index) = text::index_key(heap, key)
	{
		if index >= buffer::element_count(heap, heap.read(target)) {
			return Ok(Absent);
		}
		if !describe {
			return Ok(Present(empty, object::DATA_ATTRIBUTES));
		}
		if *cursor == Id::NONE {
			*cursor = buffer::start_access(heap, target, key)?;
			return Ok(Pending);
		}
		return Ok(
			if let Some(value) = buffer::access_element(heap, *cursor, None)? {
				Present(value, object::DATA_ATTRIBUTES)
			} else {
				Pending
			},
		);
	}
	if owner.data[0] == intrinsic::TYPED_ARRAY
		&& name.is_some_and(|name| text::canonical_numeric_name(heap, name))
	{
		return Ok(Absent);
	}
	if is_array && let Some(index) = text::index_key(heap, key) {
		if *cursor == Id::NONE {
			*cursor = array::start_search(heap, target, index)?;
			return Ok(Pending);
		}
		let property = match array::search(heap, *cursor) {
			array::Search::Pending => return Ok(Pending),
			array::Search::Found(slot) => slot,
			array::Search::Missing { .. } if own => return Ok(Absent),
			array::Search::Missing { .. } => {
				match array::search_inherited(heap, *cursor, heap.read(target))?
				{
					object::Search::Pending => return Ok(Pending),
					object::Search::Proxy(proxy) => return Ok(Proxy(proxy)),
					object::Search::Missing => {
						return Ok(Absent);
					}
					object::Search::Found(slot) => slot,
					object::Search::ArrayLength(array) => {
						return Ok(array_length_presence(heap, array));
					}
					object::Search::TypedElement(view, _) => {
						return typed_element_presence(
							heap, view, key, cursor, describe,
						);
					}
					object::Search::TypedInvalid(view) => {
						return Ok(PropertyPresence::TypedInvalid(view));
					}
				}
			}
		};
		return Ok(property_presence(heap.read(property), describe));
	}
	let name_is = |heap: &Heap<'_>, name_bytes: &[u8]| {
		property_key.matches(heap, name_bytes)
	};
	let unboxed = object::boxed_value(heap, owner).unwrap_or(owner);
	if unboxed.data[0] == intrinsic::TEXT
		&& let Some(name) = name
	{
		let string = heap.read(unboxed.edges[1]);
		match text::own_property(heap, string, name) {
			Some(text::StringProperty::Length) => {
				return Ok(Present(text::length_operand(string), 0));
			}
			Some(text::StringProperty::Index(index)) => {
				if !describe {
					return Ok(Present(empty, object::ENUMERABLE));
				}
				if *cursor == Id::NONE {
					*cursor =
						text::start_access(heap, unboxed.edges[1], index)?;
					return Ok(Pending);
				}
				return if let Some(unit) = text::access(heap, *cursor) {
					Ok(Present(
						text::operand(text::single_unit(heap, unit)?),
						object::ENUMERABLE,
					))
				} else {
					Ok(Pending)
				};
			}
			None => {}
		}
	}
	let found = match owner.data[0] {
		_ if object::stores_properties(owner) => {
			if is_array && name_is(heap, b"length") {
				return Ok(Present(
					array::length_operand(heap, target),
					object::WRITABLE
						* u8::from(array::length_writable(heap.read(target))),
				));
			}
			if owner.data[0] == intrinsic::SCRIPT_FUNCTION
				&& name_is(heap, b"prototype")
			{
				let function = heap.read(target);
				if lexical::has_own_prototype(function) {
					let attributes = object::WRITABLE
						* u8::from(lexical::prototype_writable(function));
					let value = if describe {
						object::function_prototype(heap, target)?
					} else {
						empty
					};
					return Ok(Present(value, attributes));
				}
			}
			if *cursor == Id::NONE {
				*cursor = object::prepare_search(heap, target, !own)?;
				return Ok(Pending);
			}
			match object::search(heap, *cursor, property_key)? {
				object::Search::Pending => Pending,
				object::Search::Proxy(proxy) => Proxy(proxy),
				object::Search::Found(id) => {
					property_presence(heap.read(id), describe)
				}
				object::Search::ArrayLength(array) => {
					return Ok(array_length_presence(heap, array));
				}
				object::Search::TypedElement(view, _) => {
					return typed_element_presence(
						heap, view, key, cursor, describe,
					);
				}
				object::Search::TypedInvalid(view) => {
					return Ok(PropertyPresence::TypedInvalid(view));
				}
				object::Search::Missing => Absent,
			}
		}
		intrinsic::MODULE_NAMESPACE if let Some(name) = name => {
			if *cursor == Id::NONE {
				*cursor =
					export_resolution::start(heap, target, name, Id::NONE)?;
				return Ok(Pending);
			}
			match export_resolution::step(heap, *cursor)? {
				export_resolution::Step::Pending
				| export_resolution::Step::Waiting => Pending,
				export_resolution::Step::Found(binding) if own || describe => {
					match lexical::read_binding(heap, binding) {
						lexical::BindingRead::Value(value) => Present(
							value,
							object::ENUMERABLE | object::WRITABLE,
						),
						lexical::BindingRead::Uninitialized => Uninitialized,
						lexical::BindingRead::Indirect(binding) => {
							export_resolution::follow_binding(
								heap, *cursor, binding,
							);
							Pending
						}
					}
				}
				export_resolution::Step::Found(_) => Present(empty, 0),
				export_resolution::Step::Missing
				| export_resolution::Step::Ambiguous => Absent,
			}
		}
		intrinsic::MODULE_NAMESPACE
			if property_key
				.is_well_known(heap, crate::symbol::TO_STRING_TAG) =>
		{
			let value = if describe {
				text::operand(text::ascii(heap, "Module")?)
			} else {
				empty
			};
			Present(value, 0)
		}
		intrinsic::BUILTIN_FUNCTION
		| intrinsic::NATIVE_FUNCTION
		| intrinsic::NAMESPACE => {
			if let Some(name) = name
				&& ![b"call", b"bind", b"apply".as_slice()]
					.iter()
					.any(|method| name_is(heap, method))
			{
				let instruction =
					name_instruction(Record::new(Kind::Instruction), name);
				if let Some(value) =
					intrinsic::property(heap, owner, instruction)?
				{
					let flags = if name_is(heap, b"prototype")
						|| intrinsic::is_fixed_constant(
							heap,
							owner,
							instruction,
						) {
						0
					} else if name_is(heap, b"length") || name_is(heap, b"name")
					{
						object::CONFIGURABLE
					} else {
						object::WRITABLE | object::CONFIGURABLE
					};
					return Ok(Present(value, flags));
				}
			}
			if own || !intrinsic::callable(owner) {
				Absent
			} else if *cursor == Id::NONE {
				let prototype = object::function_prototype_intrinsic(heap)?;
				*cursor = object::prepare_search(heap, prototype, true)?;
				Pending
			} else {
				match object::search(heap, *cursor, property_key)? {
					object::Search::Pending => Pending,
					object::Search::Proxy(proxy) => Proxy(proxy),
					object::Search::Missing => Absent,
					object::Search::Found(id) => {
						property_presence(heap.read(id), describe)
					}
					object::Search::ArrayLength(array) => {
						array_length_presence(heap, array)
					}
					object::Search::TypedElement(view, _) => {
						return typed_element_presence(
							heap, view, key, cursor, describe,
						);
					}
					object::Search::TypedInvalid(view) => {
						PropertyPresence::TypedInvalid(view)
					}
				}
			}
		}
		_ => Absent,
	};
	Ok(found)
}

pub(crate) fn valid_property_cursor(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(|cursor| {
		matches!(
			cursor.kind,
			Kind::ArraySearch
				| Kind::PropertySearch
				| Kind::ExportResolution
				| Kind::ByteAccess
				| Kind::Coercion
				| Kind::BigIntFormat
		)
	})
}

const INSTANCE_ENTER: u8 = 0;
const INSTANCE_WAIT_HAS: u8 = 1;
const INSTANCE_WAIT_HANDLER: u8 = 2;
const INSTANCE_WAIT_PROTOTYPE: u8 = 3;
const INSTANCE_WALK: u8 = 4;
const INSTANCE_WAIT_WALK: u8 = 5;

const INSTANCE_TOP: u8 = 0;
const INSTANCE_ORDINARY: u8 = 1;
const INSTANCE_FALLBACK: u8 = 2;

fn instance_detached(mut value: Record) -> Record {
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	value
}

fn start_instance(
	heap: &mut Heap<'_>,
	constructor: Record,
	value: Record,
	mode: u8,
	rest: Id,
) -> Result<Id, MemoryError> {
	heap.require(6)?;
	let constructor = heap.allocate(instance_detached(constructor))?;
	let value = heap.allocate(instance_detached(value))?;
	let mut state = Record::new(Kind::HasInstance);
	state.data[0] = INSTANCE_ENTER;
	state.data[1] = mode;
	state.edges[0] = constructor;
	state.edges[1] = value;
	state.edges[4] = rest;
	heap.allocate(state)
}

fn instance_prepare_receiver(
	heap: &mut Heap<'_>,
	value: Record,
) -> Result<Record, MemoryError> {
	let value = intrinsic::materialize(heap, value)?;
	intrinsic::materialize_method_owner(heap, value)
}

fn instance_resume(state: Id, next: Id) -> Record {
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::InstanceOfValue as u8;
	resume.edges[0] = next;
	resume.edges[1] = state;
	resume
}

fn instance_finish(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	rest: Id,
	found: bool,
) -> Result<(), MemoryError> {
	heap.require(1)?;
	let mut result = Record::new(Kind::Operand);
	Value::Boolean(found).encode(&mut result);
	result.edges[0] = rest;
	job.edges[STACK] = heap.allocate(result)?;
	job.edges[ACTIVE] = next;
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn instance_type_error(heap: &mut Heap<'_>, job: &mut Record, state: Record) {
	job.edges[STACK] = state.edges[4];
	raise_runtime(heap, job, TYPE);
}

fn instance_of(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	let top = job.edges[STACK];
	let right = heap.read(top);
	let left = heap.read(right.edges[0]);
	let rest = left.edges[0];
	let state = start_instance(heap, right, left, INSTANCE_TOP, rest)?;
	job.edges[STACK] = rest;
	let resume = instance_resume(state, instruction.edges[0]);
	let resume = heap.allocate(resume)?;
	job.edges[ACTIVE] = resume;
	job.edges[NATIVE] = Id::NONE;
	instance_value(heap, job, heap.read(resume))
}

fn instance_value(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
) -> Result<(), MemoryError> {
	let state_id = instruction.edges[1];
	let next = instruction.edges[0];
	let mut state = heap.read(state_id);
	let rest = state.edges[4];
	match state.data[0] {
		INSTANCE_ENTER => {
			let mut constructor = heap.read(state.edges[0]);
			let value = heap.read(state.edges[1]);
			let mode = state.data[1];
			if mode == INSTANCE_TOP {
				if crate::coercion::is_primitive(constructor) {
					instance_type_error(heap, job, state);
					return Ok(());
				}
				constructor = instance_prepare_receiver(heap, constructor)?;
				let symbol = crate::symbol::well_known(
					heap,
					crate::symbol::HAS_INSTANCE,
				)?;
				heap.require(8)?;
				heap.write(state.edges[0], constructor);
				state.data[0] = INSTANCE_WAIT_HAS;
				heap.write(state_id, state);
				let resume = heap.allocate(instance_resume(state_id, next))?;
				let mut base = instance_detached(constructor);
				base.edges[0] = rest;
				let base = heap.allocate(base)?;
				let mut key = crate::symbol::operand(symbol);
				key.edges[0] = base;
				job.edges[STACK] = heap.allocate(key)?;
				let mut get = Record::new(Kind::Instruction);
				get.data[0] = Op::GetIndex as u8;
				get.edges[0] = resume;
				job.edges[ACTIVE] = heap.allocate(get)?;
				job.edges[NATIVE] = Id::NONE;
				return Ok(());
			}
			if !intrinsic::callable(constructor) {
				if mode == INSTANCE_FALLBACK {
					instance_type_error(heap, job, state);
					return Ok(());
				}
				return instance_finish(heap, job, next, rest, false);
			}
			if intrinsic::is_bound(constructor) {
				let target =
					crate::bound::target(heap.read(constructor.edges[1]));
				let target = instance_detached(heap.read(target));
				heap.write(state.edges[0], target);
				state.data[0] = INSTANCE_ENTER;
				state.data[1] = INSTANCE_TOP;
				heap.write(state_id, state);
				job.edges[STACK] = rest;
				return Ok(());
			}
			if crate::coercion::is_primitive(value) {
				return instance_finish(heap, job, next, rest, false);
			}
			constructor = instance_prepare_receiver(heap, constructor)?;
			heap.require(8)?;
			heap.write(state.edges[0], constructor);
			state.data[0] = INSTANCE_WAIT_PROTOTYPE;
			heap.write(state_id, state);
			let resume = heap.allocate(instance_resume(state_id, next))?;
			job.edges[STACK] = rest;
			schedule_named_read(heap, job, resume, constructor, "prototype")
		}
		INSTANCE_WAIT_HAS => {
			let handler = heap.read(job.edges[STACK]);
			if object::is_nullish(handler) {
				state.data[0] = INSTANCE_ENTER;
				state.data[1] = INSTANCE_FALLBACK;
				heap.write(state_id, state);
				job.edges[STACK] = rest;
				return Ok(());
			}
			if !intrinsic::callable(handler) {
				instance_type_error(heap, job, state);
				return Ok(());
			}
			if intrinsic::Builtin::from_operand(handler)
				== Some(intrinsic::Builtin::FunctionHasInstance)
			{
				state.data[0] = INSTANCE_ENTER;
				state.data[1] = INSTANCE_ORDINARY;
				heap.write(state_id, state);
				job.edges[STACK] = rest;
				return instance_value(heap, job, instruction);
			}
			heap.require(8)?;
			let handler = heap.allocate(instance_detached(handler))?;
			state.edges[2] = handler;
			state.data[0] = INSTANCE_WAIT_HANDLER;
			heap.write(state_id, state);
			let constructor = heap.read(state.edges[0]);
			let value = heap.read(state.edges[1]);
			let resume = instance_resume(state_id, next);
			job.edges[STACK] = rest;
			call_with_arguments_to(
				heap,
				job,
				resume,
				heap.read(handler),
				constructor,
				&[value],
			)
		}
		INSTANCE_WAIT_HANDLER => {
			let value = heap.read(job.edges[STACK]);
			let found = truthy(heap, &value);
			instance_finish(heap, job, next, rest, found)
		}
		INSTANCE_WAIT_PROTOTYPE => {
			let prototype = heap.read(job.edges[STACK]);
			if crate::coercion::is_primitive(prototype) {
				instance_type_error(heap, job, state);
				return Ok(());
			}
			heap.require(2)?;
			let prototype = heap.allocate(instance_detached(prototype))?;
			state.edges[2] = prototype;
			state.data[0] = INSTANCE_WALK;
			heap.write(state_id, state);
			job.edges[STACK] = rest;
			instance_value(heap, job, instruction)
		}
		INSTANCE_WALK => {
			for _ in 0..8 {
				let current = heap.read(state.edges[1]);
				if current.data[0] == intrinsic::PROXY {
					heap.require(8)?;
					state.data[0] = INSTANCE_WAIT_WALK;
					heap.write(state_id, state);
					let resume = instance_resume(state_id, next);
					job.edges[STACK] = rest;
					return call_with_arguments_to(
						heap,
						job,
						resume,
						intrinsic::callable_value(
							intrinsic::Builtin::ReflectGetPrototypeOf,
						),
						Record::new(Kind::Operand),
						&[current],
					);
				}
				let Some(parent) =
					object::operand_prototype(heap, current, false)?
				else {
					return instance_finish(heap, job, next, rest, false);
				};
				if parent == Id::NONE {
					return instance_finish(heap, job, next, rest, false);
				}
				let parent = object::from_id(heap, parent).unwrap();
				let prototype = heap.read(state.edges[2]);
				if equal(&parent, &prototype) {
					return instance_finish(heap, job, next, rest, true);
				}
				heap.write(state.edges[1], instance_detached(parent));
			}
			heap.write(state_id, state);
			job.edges[STACK] = rest;
			Ok(())
		}
		INSTANCE_WAIT_WALK => {
			let parent = heap.read(job.edges[STACK]);
			if crate::class::is_null(parent) {
				return instance_finish(heap, job, next, rest, false);
			}
			let prototype = heap.read(state.edges[2]);
			if equal(&parent, &prototype) {
				return instance_finish(heap, job, next, rest, true);
			}
			heap.write(state.edges[1], instance_detached(parent));
			state.data[0] = INSTANCE_WALK;
			heap.write(state_id, state);
			job.edges[STACK] = rest;
			instance_value(heap, job, instruction)
		}
		_ => unreachable!(),
	}
}

fn start_proxy_prototype_walk(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	requested: Id,
	owner: Record,
	rest: Id,
) -> Result<(), MemoryError> {
	heap.require(5)?;
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::ProxyPrototypeWalk as u8;
	resume.edges[0] = next;
	resume.edges[1] = requested;
	job.edges[STACK] = rest;
	call_with_arguments_to(
		heap,
		job,
		resume,
		intrinsic::callable_value(intrinsic::Builtin::ReflectGetPrototypeOf),
		Record::new(Kind::Operand),
		&[owner],
	)
}

fn namespace_property(
	heap: &mut Heap<'_>,
	job: &mut Record,
	object: Record,
	instruction: Record,
	key: impl Into<PropertyKey>,
) -> Result<(), MemoryError> {
	let key = key.into();
	let Some(name) = key.name() else {
		let mut result =
			if key.is_well_known(heap, crate::symbol::TO_STRING_TAG) {
				text::operand(text::ascii(heap, "Module")?)
			} else {
				Record::new(Kind::Operand)
			};
		result.edges[0] = object.edges[0];
		heap.write(job.edges[STACK], result);
		job.edges[ACTIVE] = instruction.edges[0];
		return Ok(());
	};
	let frame = job.edges[NATIVE];
	if frame == Id::NONE {
		job.edges[NATIVE] =
			export_resolution::start(heap, object.edges[1], name, Id::NONE)?;
		return Ok(());
	}
	let mut result = match export_resolution::step(heap, frame)? {
		export_resolution::Step::Pending | export_resolution::Step::Waiting => {
			return Ok(());
		}
		export_resolution::Step::Missing
		| export_resolution::Step::Ambiguous => Record::new(Kind::Operand),
		export_resolution::Step::Found(binding) => {
			match lexical::read_binding(heap, binding) {
				lexical::BindingRead::Value(value) => value,
				lexical::BindingRead::Indirect(target) => {
					export_resolution::follow_binding(heap, frame, target);
					return Ok(());
				}
				lexical::BindingRead::Uninitialized => {
					raise_runtime(heap, job, REFERENCE);
					job.set_word(4, instruction.word(24));
					return Ok(());
				}
			}
		}
	};
	attach_receiver(heap, &mut result, object)?;
	result.edges[0] = object.edges[0];
	heap.write(job.edges[STACK], result);
	job.edges[ACTIVE] = instruction.edges[0];
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn attach_receiver(
	heap: &mut Heap<'_>,
	value: &mut Record,
	mut receiver: Record,
) -> Result<(), MemoryError> {
	if value.data[0] == intrinsic::SCRIPT_FUNCTION
		&& heap.read(value.edges[1]).data[lexical::ARROW_CLOSURE] == 0
		|| crate::proxy::callable(*value)
	{
		receiver.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut receiver);
		value.edges[intrinsic::SCRIPT_RECEIVER] = heap.allocate(receiver)?;
	} else if let Some(method) = intrinsic::explicit_call(*value)
		&& intrinsic::callable(receiver)
	{
		*value = intrinsic::call_reference(heap, receiver, method)?;
	} else if intrinsic::uses_object_receiver(*value) {
		receiver.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut receiver);
		value.edges[intrinsic::SCRIPT_RECEIVER] = heap.allocate(receiver)?;
	} else if let Some(tag) = match intrinsic::Builtin::from_operand(*value) {
		Some(intrinsic::Builtin::WeakDeref) => Some(intrinsic::WEAK_REFERENCE),
		Some(intrinsic::Builtin::Register | intrinsic::Builtin::Unregister) => {
			Some(intrinsic::REGISTRY)
		}
		_ => None,
	} {
		value.edges[intrinsic::SCRIPT_RECEIVER] = if receiver.data[0] == tag {
			receiver.edges[1]
		} else {
			Id::NONE
		};
	} else if intrinsic::uses_array_receiver(*value) {
		if receiver.data[0] == intrinsic::ARRAY {
			value.edges[intrinsic::SCRIPT_RECEIVER] = receiver.edges[1];
		} else {
			receiver.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut receiver);
			value.edges[intrinsic::SCRIPT_RECEIVER] =
				heap.allocate(receiver)?;
		}
	}
	Ok(())
}

fn property_owner_operand(
	heap: &mut Heap<'_>,
	slot: Id,
	read: Option<Record>,
) -> Result<Record, MemoryError> {
	let original = heap.read(slot);
	if original.kind != Kind::Operand
		|| original.data[0] != intrinsic::BUILTIN_FUNCTION
	{
		return Ok(original);
	}
	let call_reference = original.edges[1] == Id::NONE
		&& read.is_some_and(|instruction| {
			named(heap, instruction, b"call")
				|| named(heap, instruction, b"apply")
				|| named(heap, instruction, b"bind")
		});
	let value = if call_reference {
		intrinsic::materialize(heap, original)?
	} else {
		intrinsic::materialize_method_owner(heap, original)?
	};
	if value.edges[1] != original.edges[1] {
		heap.write(slot, value);
	}
	Ok(value)
}

pub(crate) fn release_await(heap: &mut Heap<'_>, task: Id) {
	let id = heap.read(task).edges[module::CURRENT];
	let mut job = heap.read(id);
	job.data[EXCEPTION] = 1;
	heap.write(id, job);
}

fn resume_await(heap: &mut Heap<'_>, job: &mut Record) {
	let slot = job.edges[STACK];
	let value = heap.read(slot);
	if value.data[0] == intrinsic::PROMISE {
		let promise = heap.read(value.edges[1]);
		match promise.data[0] {
			promise::FULFILLED => {
				let mut result = promise::result(promise);
				result.edges[0] = value.edges[0];
				heap.write(slot, result);
			}
			promise::REJECTED => {
				job.data[4..16].copy_from_slice(&promise.data[4..16]);
				let phase = promise.data[1];
				if phase == THROW {
					let reason = promise::result(promise);
					heap.write(slot, reason);
					raise_operand(heap, job, slot, value.edges[0]);
				} else if catchable(phase) {
					job.edges[STACK] = value.edges[0];
					raise_runtime(heap, job, phase);
				} else {
					stop(job, phase);
				}
				return;
			}
			_ => unreachable!(),
		}
	}
	job.data[0] = RUN;
	job.edges[ACTIVE] = heap.read(job.edges[ACTIVE]).edges[0];
}

fn syntax_error(job: &mut Record, offset: u32) {
	job.data[0] = SYNTAX;
	job.set_word(4, offset);
	job.edges[ACTIVE] = Id::NONE;
}

fn invoke<C>(
	heap: &mut Heap<'_>,
	job: &mut Record,
	task: &mut Record,
	graph: &mut Record,
	host: &mut HostTick<'_, C>,
	instruction: Record,
	op: Op,
) -> Result<u64, MemoryError> {
	let frame = job.edges[NATIVE];
	if frame == Id::NONE {
		let scope = (!matches!(op, Op::Call | Op::Construct))
			.then(|| current_scope(heap, job));
		let frame = native::start(heap, instruction, scope)?;
		if op == Op::Construct && instruction.data[compiler::SUPER_CALL] != 0 {
			let target = current_new_target(heap, job);
			native::set_construction_target(heap, frame, target);
			if instruction.data[compiler::FORWARD_SUPER_ARGUMENTS] != 0 {
				let caller = heap.read(job.edges[ACTIVATION]).edges[3];
				native::forward_arguments(heap, frame, caller);
			}
		}
		job.edges[NATIVE] = frame;
		return Ok(1);
	}
	if native::prepare_property_target(heap, frame)? {
		return Ok(1);
	}
	let (outcome, mut work) = native::step(
		heap,
		frame,
		&mut job.edges[STACK],
		instruction,
		task.edges[module::KEPT_OBJECTS],
		host,
	);
	match outcome {
		Outcome::Pending => return Ok(work),
		Outcome::BindExplicitCall => {
			native::bind_call(heap, frame, &mut job.edges[STACK], None)?;
			return Ok(work);
		}
		Outcome::BindHasOwnLength { target } => {
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::BindResult as u8;
			resume.edges[0] = job.edges[ACTIVE];
			resume.edges[1] = frame;
			let key = text::operand(text::ascii(heap, "length")?);
			call_with_arguments_to(
				heap,
				job,
				resume,
				intrinsic::callable_value(intrinsic::Builtin::HasOwnProperty),
				target,
				&[key],
			)?;
			return Ok(work);
		}
		Outcome::BindReadLength { target } => {
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::BindResult as u8;
			resume.edges[0] = job.edges[ACTIVE];
			resume.edges[1] = frame;
			let resume = heap.allocate(resume)?;
			schedule_named_read(heap, job, resume, target, "length")?;
			return Ok(work);
		}
		Outcome::BindReadName { target } => {
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::BindResult as u8;
			resume.edges[0] = job.edges[ACTIVE];
			resume.edges[1] = frame;
			let resume = heap.allocate(resume)?;
			schedule_named_read(heap, job, resume, target, "name")?;
			return Ok(work);
		}
		Outcome::BindBuildName => {
			let builder = native::bind_builder(heap, frame);
			match text::step(heap, builder)? {
				text::Build::Running => return Ok(work),
				text::Build::Invalid => unreachable!(),
				text::Build::Done(name) => {
					let (target, receiver, length) =
						native::take_bind_inputs(heap, frame);
					let function = crate::bound::finish(
						heap, target, receiver, length, name,
					)?;
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						function,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StepBoundCall => {
			native::step_bound_call(heap, frame, &mut job.edges[STACK])?;
			return Ok(work);
		}
		Outcome::ApplyArguments {
			source,
			cursor,
			reflect,
		} => {
			if cursor != Id::NONE {
				use crate::apply_arguments::{self, Sequence};
				match apply_arguments::advance(heap, cursor)? {
					Sequence::Pending | Sequence::Element(_) => {}
					Sequence::Request(request) => {
						request_array_like(
							heap,
							job,
							frame,
							cursor,
							Op::ArrayLikeValue,
							request,
						)?;
					}
					Sequence::Done => {
						let arguments =
							apply_arguments::arguments(heap, cursor);
						native::bind_call(
							heap,
							frame,
							&mut job.edges[STACK],
							Some(arguments),
						)?;
					}
				}
			} else {
				let source = heap
					.get(source)
					.unwrap_or_else(|| Record::new(Kind::Operand));
				if crate::coercion::is_primitive(source) {
					if !reflect
						&& source.data[0] == intrinsic::PRIMITIVE
						&& matches!(
							Value::decode(&source),
							Some(Value::Null | Value::Undefined)
						) {
						native::bind_call(
							heap,
							frame,
							&mut job.edges[STACK],
							Some(Id::NONE),
						)?;
					} else {
						raise_runtime(heap, job, TYPE);
					}
				} else {
					let cursor = crate::apply_arguments::start(heap, source)?;
					native::set_apply_cursor(heap, frame, cursor);
				}
			}
			return Ok(work);
		}
		Outcome::StartGlobalProperty => {
			let owner = object::global_object(heap)?;
			native::start_global_property(heap, frame, owner)?;
			return Ok(work);
		}
		Outcome::FindGlobalProperty { object, search } => {
			if !global_property(
				heap,
				job,
				frame,
				instruction,
				op,
				object,
				search,
			)? {
				return Ok(work);
			}
		}
		Outcome::GatherSpread => {
			native::gather_spread(heap, frame)?;
			return Ok(work);
		}
		Outcome::ReserveCompletion => {
			native::reserve_completion(heap, frame, host.root)?;
			return Ok(work);
		}
		Outcome::StartGenerated(input) => {
			let referrer = heap
				.get(instruction.edges[2])
				.unwrap_or_else(|| heap.read(job.edges[CODE]));
			native::begin_generated(
				heap,
				frame,
				input,
				current_scope(heap, job),
				referrer,
				instruction.data[compiler::EVAL_CONTEXT],
			)?;
			return Ok(work);
		}
		Outcome::AdvanceGenerated(state) => {
			match generated::step(heap, state)? {
				generated::Step::Pending => return Ok(work),
				generated::Step::ConvertArgument(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::GeneratedArgument as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(heap, job, resume, Op::ToString, value)?;
					return Ok(work);
				}
				generated::Step::Invalid(offset) => {
					heap.clear_syntax_failure();
					raise_runtime(heap, job, SYNTAX);
					job.set_word(4, offset);
				}
				generated::Step::Ready { function, receiver } => {
					if let Some(receiver) = receiver {
						let receiver = match receiver {
							generated::Receiver::CallSite => {
								capture_receiver(heap, job, 1)?
							}
							generated::Receiver::Global => {
								let global = object::global_object(heap)?;
								heap.require(2)?;
								heap.allocate(object::ordinary(global))?
							}
							generated::Receiver::Undefined => Id::NONE,
						};
						let function = heap.allocate(function)?;
						native::invoke_generated(
							heap, frame, function, receiver,
						);
						return Ok(work);
					}
					heap.require(7)?;
					let entry = function.edges[0];
					let function = heap.allocate(function)?;
					lexical::set_function_length(heap, function, entry)?;
					let name = text::operand(text::ascii(heap, "anonymous")?);
					object::add_intrinsic_property(
						heap,
						function,
						"name",
						name,
						object::CONFIGURABLE,
					)?;
					let mut result = Record::new(Kind::Operand);
					result.data[0] = intrinsic::SCRIPT_FUNCTION;
					result.edges[1] = function;
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::Call {
			code,
			scope,
			asynchronous: true,
		} => {
			start_async_call(heap, job, graph, frame, code, scope)?;
			return Ok(work);
		}
		Outcome::CreateScriptReceiver { derived } => {
			let target = native::construction_target(heap, frame);
			if !derived
				&& read_proxy_construction_prototype(
					heap, job, frame, target, true,
				)? {
				return Ok(work);
			}
			native::create_script_receiver(heap, frame, derived)?;
			return Ok(work);
		}
		Outcome::InstanceCall { constructor, value } => {
			let next = instruction.edges[0];
			let rest = job.edges[STACK];
			let state = start_instance(
				heap,
				constructor,
				value,
				INSTANCE_ORDINARY,
				rest,
			)?;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::InstanceOfValue as u8;
			resume.edges[0] = next;
			resume.edges[1] = state;
			job.edges[ACTIVE] = heap.allocate(resume)?;
			job.edges[NATIVE] = Id::NONE;
			return Ok(work);
		}
		Outcome::StartProxyCall {
			function,
			arguments,
			new_target,
			construct,
		} => {
			let Some((target, handler)) = crate::proxy::parts(heap, function)
			else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			heap.require(6)?;
			let receiver = if !construct {
				function.edges[intrinsic::SCRIPT_RECEIVER]
			} else if new_target != Id::NONE {
				new_target
			} else {
				let mut function = function;
				intrinsic::detach_receiver(&mut function);
				function.edges[0] = Id::NONE;
				heap.allocate(function)?
			};
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::ProxyCallTrap as u8;
			resume.data[1] = u8::from(construct);
			resume.edges[0] = job.edges[ACTIVE];
			resume.edges[1] = frame;
			resume.edges[2] = crate::proxy::call::start(
				heap, target, receiver, arguments, construct,
			)?;
			let resume = heap.allocate(resume)?;
			let trap = if construct { "construct" } else { "apply" };
			schedule_named_read(heap, job, resume, handler, trap)?;
			return Ok(work);
		}
		Outcome::ResumeGenerator {
			context,
			resume,
			value,
		} => {
			use generator::Resume;
			let phase = heap.read(context).data[0];
			match (phase, resume) {
				(generator::RUNNING, _) => raise_runtime(heap, job, TYPE),
				(generator::START | generator::COMPLETE, Resume::Throw) => {
					generator::end(heap, context);
					let error =
						native::push_operand(heap, frame, Id::NONE, value);
					raise_operand(heap, job, error, job.edges[STACK]);
					return Ok(work);
				}
				(generator::START | generator::COMPLETE, Resume::Return)
				| (generator::COMPLETE, Resume::Next) => {
					let value = if matches!(resume, Resume::Return) {
						value
					} else {
						Record::new(Kind::Operand)
					};
					let result =
						crate::iterator_object::result(heap, value, true)?;
					generator::end(heap, context);
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				_ => {
					resume_generator(heap, job, frame, context, resume, value)?;
					return Ok(work);
				}
			}
		}
		Outcome::ResumeAsyncGenerator {
			generator,
			resume,
			value,
		} => {
			let promise = if let Some(generator) = generator {
				let (promise, activate) =
					async_generator::enqueue(heap, generator, resume, value)?;
				if activate {
					let state = heap.read(generator);
					let mut entry = Record::new(Kind::Evaluation);
					entry.data[0] = RUN;
					entry.data[ASYNC_JOB] = 1;
					entry.edges[CODE] = state.edges[async_generator::CODE];
					entry.edges[ACTIVE] =
						state.edges[async_generator::DISPATCH];
					let entry = heap.allocate(entry)?;
					module::activate_async(heap, graph, entry, generator)?;
				}
				promise
			} else {
				let promise = heap.allocate(Record::new(Kind::Promise))?;
				promise::reject_phase(
					heap,
					promise,
					TYPE,
					Record::new(Kind::Operand),
				);
				promise
			};
			job.edges[STACK] = native::push_operand(
				heap,
				frame,
				job.edges[STACK],
				promise::operand(promise),
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::ConstructFromPrototype(target) => {
			if read_proxy_construction_prototype(
				heap, job, frame, target, false,
			)? {
				return Ok(work);
			}
			let instance = native::construct_receiver(heap, target, 0)?;
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], instance);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::Call {
			code,
			scope,
			asynchronous: false,
		} => {
			let (fields, methods) = native::base_instance_elements(heap, frame);
			let initialize = fields != Id::NONE || methods != Id::NONE;
			heap.require(1 + 2 * u32::from(initialize))?;
			let mut activation = Record::new(Kind::Activation);
			activation.data[0] = SCRIPT_ACTIVATION;
			activation.edges[lexical::ACT_SCOPE] = scope;
			activation.edges[0] = job.edges[ACTIVATION];
			activation.edges[1] = job.edges[STACK];
			activation.edges[2] = job.edges[ACTIVE];
			activation.edges[3] = frame;
			job.edges[ACTIVATION] = heap.allocate(activation)?;
			job.edges[STACK] = Id::NONE;
			job.edges[ACTIVE] = code;
			job.edges[NATIVE] = Id::NONE;
			if initialize {
				job.edges[STACK] = native::js_receiver(heap, frame);
				start_instance_elements(
					heap, job, fields, methods, code, true,
				)?;
			}
			return Ok(work);
		}
		Outcome::ArrayRange => raise_runtime(heap, job, RANGE),
		Outcome::WrapObject(primitive) => {
			let value = object::wrap(heap, primitive)?;
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartBuiltinIterator { mode, input } => {
			let Some(result) =
				crate::iterator_object::create(heap, input, mode)?
			else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::AdvanceBuiltinIterator { input, string } => {
			use crate::iterator_object::{self, Step};
			match iterator_object::next(heap, input, string)? {
				Step::Pending => return Ok(work),
				Step::Invalid => raise_runtime(heap, job, TYPE),
				Step::ReadProxyValue {
					target,
					key,
					receiver,
					iterator,
					index,
				} => {
					let rest =
						guard_array_iterator(heap, job.edges[STACK], iterator)?;
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ArrayIteratorValue as u8;
					resume.edges[0] = instruction.edges[0];
					resume.edges[1] = frame;
					resume.set_number(8, u64::from(index));
					request_proxy_builtin(
						heap,
						job,
						resume,
						rest,
						intrinsic::Builtin::ReflectGet,
						&[target, key, receiver],
					)?;
					return Ok(work);
				}
				Step::ReadGetter {
					getter,
					mut receiver,
					iterator,
					index,
				} => {
					receiver.edges[0] =
						guard_array_iterator(heap, job.edges[STACK], iterator)?;
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ArrayIteratorValue as u8;
					resume.edges[0] = instruction.edges[0];
					resume.edges[1] = frame;
					resume.set_number(8, u64::from(index));
					let resume = heap.allocate(resume)?;
					call_getter(heap, job, getter, receiver, resume, false)?;
					return Ok(work);
				}
				Step::ReadLength { iterator, receiver } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ArrayIteratorLength as u8;
					resume.edges[0] = instruction.edges[0];
					resume.edges[1] = frame;
					let mut number = Record::new(Kind::Instruction);
					number.data[0] = Op::Positive as u8;
					number.edges[0] = heap.allocate(resume)?;
					let number = heap.allocate(number)?;
					job.edges[STACK] =
						guard_array_iterator(heap, job.edges[STACK], iterator)?;
					schedule_array_like_request(
						heap,
						job,
						number,
						crate::apply_arguments::Request::Length(receiver),
					)?;
					return Ok(work);
				}
				Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::CreateWithPrototype {
			prototype,
			properties,
		} => {
			if properties.is_some() {
				heap.require(5)?;
			}
			let object = object::with_prototype(heap, prototype)?;
			if let Some(source) = properties {
				let state =
					crate::bulk_definitions::start(heap, object, source)?;
				native::set_builtin_cursor(heap, frame, state);
				return Ok(work);
			}
			job.edges[STACK] = native::push_operand(
				heap,
				frame,
				job.edges[STACK],
				object::ordinary(object),
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::GetPrototypeOf { input, box_strings } => {
			let Some(prototype) =
				object::operand_prototype(heap, input, box_strings)?
			else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			job.edges[STACK] = if prototype == Id::NONE {
				native::push_result(heap, frame, job.edges[STACK], Value::Null)
			} else {
				native::push_operand(
					heap,
					frame,
					job.edges[STACK],
					object::from_id(heap, prototype).unwrap(),
				)
			};
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::IsPrototypeOf {
			receiver,
			candidate,
			cursor,
		} => {
			let mut found = false;
			if !crate::coercion::is_primitive(candidate) {
				if receiver.data[0] == intrinsic::PRIMITIVE
					&& matches!(
						Value::decode(&receiver),
						Some(Value::Undefined | Value::Null)
					) {
					raise_runtime(heap, job, TYPE);
					return Ok(work);
				}
				if let Some(requested) = object::operand_id(receiver) {
					let current =
						object::from_id(heap, cursor).unwrap_or(candidate);
					if current.data[0] == intrinsic::PROXY {
						let rest = job.edges[STACK];
						start_proxy_prototype_walk(
							heap,
							job,
							instruction.edges[0],
							requested,
							current,
							rest,
						)?;
						return Ok(work);
					}
					if let Some(parent) =
						object::operand_prototype(heap, current, false)?
						&& parent != Id::NONE
					{
						if parent != requested {
							native::set_builtin_cursor(heap, frame, parent);
							return Ok(work);
						}
						found = true;
					}
				}
			}
			job.edges[STACK] = native::push_result(
				heap,
				frame,
				job.edges[STACK],
				Value::Boolean(found),
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::ConvertString {
			mut input,
			target,
			coercion,
		} => {
			use native::StringTarget;
			if heap
				.get(coercion)
				.is_some_and(|entry| entry.kind == Kind::BigIntFormat)
			{
				let Some(text) = crate::bigint::format::step(heap, coercion)?
				else {
					return Ok(work);
				};
				input = Some(text::operand(text));
			}
			if let Some(symbol) =
				input.filter(|value| value.data[0] == intrinsic::SYMBOL)
				&& matches!(target, StringTarget::String)
			{
				let cursor =
					crate::symbol::start_string(heap, symbol.edges[1])?;
				native::set_builtin_cursor(heap, frame, cursor);
				return Ok(work);
			}
			if let Some(object) =
				input.filter(|value| !crate::coercion::is_primitive(*value))
			{
				if !crate::coercion::supports_object(object) {
					raise_runtime(heap, job, TYPE);
					return Ok(work);
				}
				if coercion == Id::NONE {
					let state =
						crate::coercion::start(heap, object, Hint::String)?;
					native::set_builtin_cursor(heap, frame, state);
					return Ok(work);
				}
				let Some(primitive) =
					continue_coercion(heap, job, frame, coercion)?
				else {
					return Ok(work);
				};
				input = Some(primitive);
			}
			if input.is_some_and(|value| value.data[0] == intrinsic::SYMBOL) {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			}
			if let Some(value) =
				input.filter(|value| value.data[0] == intrinsic::BIGINT)
			{
				let cursor = crate::bigint::format::start(
					heap,
					heap.read(value.edges[1]),
					10,
				)?;
				native::set_builtin_cursor(heap, frame, cursor);
				return Ok(work);
			}
			let boxed = matches!(target, StringTarget::Wrapper);
			if boxed {
				let text_slots = input.map_or(1, |value| {
					2 * u32::from(value.data[0] != intrinsic::TEXT)
				});
				heap.require(text_slots + object::string_wrapper_slots(heap))?;
			}
			let text = match input {
				Some(value) => text::primitive_text(heap, value)?.unwrap(),
				None if matches!(target, StringTarget::Symbol) => Id::NONE,
				None => text::ascii(heap, "")?,
			};
			let value = match target {
				StringTarget::String => text::operand(text),
				StringTarget::Wrapper => {
					object::wrap(heap, Some(text::operand(text)))?
				}
				StringTarget::Symbol => crate::symbol::create(heap, text)?,
				StringTarget::RegisteredSymbol => {
					let cursor = crate::symbol::start_intern(heap, text)?;
					native::set_builtin_cursor(heap, frame, cursor);
					return Ok(work);
				}
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartSymbolString(symbol) => {
			let cursor = crate::symbol::start_string(heap, symbol)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		operation @ (Outcome::StepSymbolString(cursor)
		| Outcome::StepSymbolIntern(cursor)) => {
			let result = if matches!(operation, Outcome::StepSymbolString(_)) {
				crate::symbol::stringify(heap, cursor)?
			} else {
				crate::symbol::intern(heap, cursor)?
			};
			let Some(value) = result else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::HasProperty {
			owner: owner_id,
			key: key_id,
			mut cursor,
			own,
			describe,
			box_primitives,
			enumerable,
			key_first,
		} => {
			let owner = heap.get(owner_id);
			let invalid_owner = || match owner {
				Some(owner) => match owner.data[0] {
					intrinsic::PRIMITIVE => {
						!box_primitives
							|| matches!(
								Value::decode(&owner),
								Some(Value::Undefined | Value::Null)
							)
					}
					intrinsic::TEXT | intrinsic::SYMBOL => !box_primitives,
					_ => false,
				},
				None => true,
			};
			if !key_first && invalid_owner() {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			}
			let Some(key) = heap.get(key_id) else {
				prepare_undefined_key(heap, frame)?;
				return Ok(work);
			};
			if !matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL) {
				convert_native_key(heap, job, frame, key_id, key, cursor)?;
				return Ok(work);
			}
			if key_first && invalid_owner() {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			}
			let owner = owner.unwrap();
			if owner.data[0] == intrinsic::PROXY {
				if own {
					use crate::proxy::descriptor::Query;
					let query = if describe {
						Query::Descriptor
					} else if enumerable {
						Query::Enumerable
					} else {
						Query::Own
					};
					start_proxy_descriptor(
						heap,
						job,
						instruction.edges[0],
						owner,
						key,
						query,
					)?;
				} else {
					start_proxy_property_test(
						heap,
						job,
						instruction.edges[0],
						owner,
						key,
						crate::proxy::property::Test::Has,
					)?;
				}
				return Ok(work);
			}
			let result = match has_property(
				heap,
				owner,
				key,
				&mut cursor,
				own,
				describe,
			)? {
				PropertyPresence::Pending => {
					native::set_builtin_cursor(heap, frame, cursor);
					return Ok(work);
				}
				PropertyPresence::Proxy(proxy) => {
					let proxy = object::from_id(heap, proxy).unwrap();
					start_proxy_property_test(
						heap,
						job,
						instruction.edges[0],
						proxy,
						key,
						crate::proxy::property::Test::Has,
					)?;
					return Ok(work);
				}
				PropertyPresence::Present(value, flags) if describe => {
					object::descriptor_object(heap, value, flags)?
				}
				presence @ (PropertyPresence::Present(..)
				| PropertyPresence::Absent
				| PropertyPresence::TypedInvalid(_))
					if !describe =>
				{
					let present = matches!(presence, PropertyPresence::Present(_, flags) if !enumerable || flags & object::ENUMERABLE != 0);
					let mut value = Record::new(Kind::Operand);
					Value::Boolean(present).encode(&mut value);
					value
				}
				PropertyPresence::Absent
				| PropertyPresence::TypedInvalid(_) => Record::new(Kind::Operand),
				PropertyPresence::Uninitialized => {
					raise_runtime(heap, job, REFERENCE);
					return Ok(work);
				}
				PropertyPresence::Present(..) => unreachable!(),
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartPropertyKeys { input, mode } => {
			if input.data[0] == intrinsic::PROXY {
				start_proxy_keys(heap, job, instruction.edges[0], input, mode)?;
				return Ok(work);
			}
			let cursor = crate::property_keys::start_any(heap, input, mode)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::ReflectGet {
			target,
			key,
			receiver,
			mut cursor,
		} => {
			let Some(target) = heap
				.get(target)
				.filter(|value| !crate::coercion::is_primitive(*value))
			else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			let Some(operand) = heap.get(key) else {
				prepare_undefined_key(heap, frame)?;
				return Ok(work);
			};
			if !matches!(operand.data[0], intrinsic::TEXT | intrinsic::SYMBOL) {
				convert_native_key(heap, job, frame, key, operand, cursor)?;
				return Ok(work);
			}
			if target.data[0] == intrinsic::PROXY {
				start_proxy_get(
					heap,
					job,
					instruction.edges[0],
					target,
					operand,
					heap.read(receiver),
					false,
				)?;
				return Ok(work);
			}
			let value = match has_property(
				heap,
				target,
				operand,
				&mut cursor,
				false,
				true,
			)? {
				PropertyPresence::Pending => {
					native::set_builtin_cursor(heap, frame, cursor);
					return Ok(work);
				}
				PropertyPresence::Proxy(proxy) => {
					let proxy = object::from_id(heap, proxy).unwrap();
					let receiver = heap.read(receiver);
					start_proxy_get(
						heap,
						job,
						instruction.edges[0],
						proxy,
						operand,
						receiver,
						false,
					)?;
					return Ok(work);
				}
				PropertyPresence::Present(value, _) => value,
				PropertyPresence::Absent
				| PropertyPresence::TypedInvalid(_) => Record::new(Kind::Operand),
				PropertyPresence::Uninitialized => {
					raise_runtime(heap, job, REFERENCE);
					return Ok(work);
				}
			};
			let mut value = if let Some(accessor) = object::accessor(value) {
				if let Some(getter) =
					object::accessor_method(heap, accessor, false)
				{
					let mut receiver = heap.read(receiver);
					receiver.edges[0] = job.edges[STACK];
					call_getter(
						heap,
						job,
						getter,
						receiver,
						instruction.edges[0],
						false,
					)?;
					return Ok(work);
				}
				Record::new(Kind::Operand)
			} else {
				intrinsic::materialize(heap, value)?
			};
			intrinsic::detach_receiver(&mut value);
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::ReflectSet {
			target,
			key,
			receiver,
			value,
			mut cursor,
			check_receiver,
		} => {
			use crate::property_definition;
			let Some(target) = heap
				.get(target)
				.filter(|value| !crate::coercion::is_primitive(*value))
			else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			let Some(operand) = heap.get(key) else {
				prepare_undefined_key(heap, frame)?;
				return Ok(work);
			};
			let Some(property_key) = PropertyKey::from_operand(heap, operand)
			else {
				convert_native_key(heap, job, frame, key, operand, cursor)?;
				return Ok(work);
			};
			let receiver_id = receiver;
			let mut receiver = heap.read(receiver_id);
			let value = heap
				.get(value)
				.unwrap_or_else(|| Record::new(Kind::Operand));
			if target.data[0] == intrinsic::PROXY {
				start_proxy_set(
					heap,
					job,
					instruction.edges[0],
					target,
					[operand, value, receiver],
					false,
				)?;
				return Ok(work);
			}
			let ok = 'assignment: {
				if !check_receiver {
					if target.data[0] == intrinsic::MODULE_NAMESPACE {
						break 'assignment false;
					}
					if target.data[0] == intrinsic::TYPED_ARRAY
						&& let Some(name) = property_key.name()
						&& text::canonical_numeric_name(heap, name)
					{
						if same_value(&target, &receiver) {
							let state =
								property_definition::start_typed_assignment(
									heap,
									target.edges[1],
									operand.edges[1],
									value,
								)?;
							native::set_builtin_cursor(heap, frame, state);
							return Ok(work);
						}
						if text::index_name(heap, name).is_none_or(|index| {
							index
								>= buffer::element_count(
									heap,
									heap.read(target.edges[1]),
								)
						}) {
							break 'assignment true;
						}
					}
				} else {
					receiver =
						intrinsic::materialize_method_owner(heap, receiver)?;
					if !object::stores_properties(receiver)
						&& !matches!(
							receiver.data[0],
							intrinsic::MODULE_NAMESPACE | intrinsic::PROXY
						) {
						break 'assignment false;
					}
				}
				let object = if check_receiver { receiver } else { target };
				let exists = match has_property(
					heap,
					object,
					operand,
					&mut cursor,
					check_receiver,
					true,
				)? {
					PropertyPresence::Pending => {
						native::set_builtin_cursor(heap, frame, cursor);
						return Ok(work);
					}
					PropertyPresence::Absent => false,
					PropertyPresence::TypedInvalid(view) => {
						if receiver.edges[1] == view {
							let state =
								property_definition::start_typed_assignment(
									heap,
									view,
									operand.edges[1],
									value,
								)?;
							native::set_builtin_cursor(heap, frame, state);
							return Ok(work);
						}
						break 'assignment true;
					}
					PropertyPresence::Proxy(proxy) => {
						let proxy = object::from_id(heap, proxy).unwrap();
						start_proxy_set(
							heap,
							job,
							instruction.edges[0],
							proxy,
							[operand, value, receiver],
							false,
						)?;
						return Ok(work);
					}
					PropertyPresence::Uninitialized => {
						raise_runtime(heap, job, REFERENCE);
						return Ok(work);
					}
					PropertyPresence::Present(property, flags) => {
						if let Some(accessor) = object::accessor(property) {
							if !check_receiver
								&& let Some(setter) = object::accessor_method(
									heap, accessor, true,
								) {
								let mut success = Record::new(Kind::Operand);
								Value::Boolean(true).encode(&mut success);
								receiver.edges[0] = job.edges[STACK];
								call_setter_returning(
									heap,
									job,
									setter,
									receiver,
									value,
									success,
									instruction.edges[0],
								)?;
								return Ok(work);
							}
							break 'assignment false;
						}
						if flags & object::WRITABLE == 0 {
							break 'assignment false;
						}
						true
					}
				};
				if !check_receiver {
					if receiver.data[0] == intrinsic::PROXY {
						start_proxy_receiver_set(
							heap,
							job,
							instruction.edges[0],
							receiver_id,
							[operand, value, receiver],
						)?;
						return Ok(work);
					}
					native::begin_reflect_receiver_lookup(heap, frame);
					return Ok(work);
				}
				let id = receiver.edges[1];
				if receiver.data[0] == intrinsic::SCRIPT_FUNCTION
					&& lexical::has_own_prototype(heap.read(id))
					&& property_key.matches(heap, b"prototype")
				{
					object::assign_function_prototype(heap, id, value)?;
					break 'assignment true;
				}
				let state = property_definition::start_assignment(
					heap,
					id,
					operand.edges[1],
					value,
					!exists,
				)?;
				native::set_builtin_cursor(heap, frame, state);
				return Ok(work);
			};
			job.edges[STACK] = native::push_result(
				heap,
				frame,
				job.edges[STACK],
				Value::Boolean(ok),
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::DeleteProperty {
			owner,
			key,
			mut cursor,
		} => {
			let Some(owner) = heap
				.get(owner)
				.filter(|owner| !crate::coercion::is_primitive(*owner))
			else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			let Some(operand) = heap.get(key) else {
				prepare_undefined_key(heap, frame)?;
				return Ok(work);
			};
			let Some(property_key) = PropertyKey::from_operand(heap, operand)
			else {
				convert_native_key(heap, job, frame, key, operand, cursor)?;
				return Ok(work);
			};
			if owner.data[0] == intrinsic::PROXY {
				start_proxy_property_test(
					heap,
					job,
					instruction.edges[0],
					owner,
					operand,
					crate::proxy::property::Test::Delete,
				)?;
				return Ok(work);
			}
			let Some(deleted) =
				delete_own_property(heap, owner, property_key, &mut cursor)?
			else {
				native::set_builtin_cursor(heap, frame, cursor);
				return Ok(work);
			};
			job.edges[STACK] = native::push_result(
				heap,
				frame,
				job.edges[STACK],
				Value::Boolean(deleted),
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartPropertyDefinition {
			arguments,
			cursor,
			reflect,
		} => {
			let Some(owner) = heap.get(arguments).filter(|value| {
				matches!(
					value.data[0],
					intrinsic::MODULE_NAMESPACE | intrinsic::PROXY
				) || object::stores_properties(*value)
			}) else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			let key_id = owner.edges[0];
			let Some(key) = heap.get(key_id) else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			if !matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL) {
				convert_native_key(heap, job, frame, key_id, key, cursor)?;
				return Ok(work);
			}
			let Some(source) = heap
				.get(key.edges[0])
				.filter(|value| !crate::coercion::is_primitive(*value))
			else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			if owner.data[0] == intrinsic::PROXY
				|| source.data[0] == intrinsic::PROXY
			{
				start_proxy_definition(
					heap,
					job,
					instruction.edges[0],
					[owner, key, source],
					reflect,
				)?;
				return Ok(work);
			}
			if !object::stores_properties(source) {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			}
			let state = crate::property_definition::start(
				heap,
				owner.edges[1],
				key.edges[1],
				source.edges[1],
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StartBulkDefinitions { target, source } => {
			let state = crate::bulk_definitions::start(heap, target, source)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StartObjectAssign(target) => {
			let Some(state) = crate::object_assign::start(heap, target)? else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepObjectAssign(state) => {
			let Some(result) =
				drive_object_assignment(heap, job, frame, state)?
			else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartProxyIntegrity { input, operation } => {
			let state = crate::proxy_integrity::start(heap, input, operation)?;
			native::set_builtin_cursor(heap, frame, state);
			if drive_proxy_integrity(heap, job, frame, instruction, state)? {
				return Ok(work);
			}
		}
		Outcome::StepProxyIntegrity(state) => {
			if drive_proxy_integrity(heap, job, frame, instruction, state)? {
				return Ok(work);
			}
		}
		Outcome::StepBulkDefinitions(state) => {
			use crate::bulk_definitions::{self, Step};
			match bulk_definitions::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::ReadDescriptor { getter, receiver } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::BulkDescriptorValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					call_and_resume(heap, job, resume, getter, receiver, None)?;
					return Ok(work);
				}
				Step::RequestKeys { proxy } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::BulkDescriptorValue as u8;
					resume.edges[0] = job.edges[ACTIVE];
					resume.edges[1] = frame;
					resume.edges[2] = state;
					let rest = job.edges[STACK];
					request_proxy_builtin(
						heap,
						job,
						resume,
						rest,
						intrinsic::Builtin::ReflectOwnKeys,
						&[proxy],
					)?;
					return Ok(work);
				}
				Step::RequestDescriptor { proxy, key } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::BulkDescriptorValue as u8;
					resume.edges[0] = job.edges[ACTIVE];
					resume.edges[1] = frame;
					resume.edges[2] = state;
					let rest = job.edges[STACK];
					request_proxy_builtin(
						heap,
						job,
						resume,
						rest,
						intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
						&[proxy, key],
					)?;
					return Ok(work);
				}
				Step::RequestGet { proxy, key } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::BulkDescriptorValue as u8;
					resume.edges[0] = job.edges[ACTIVE];
					resume.edges[1] = frame;
					resume.edges[2] = state;
					let rest = job.edges[STACK];
					request_proxy_builtin(
						heap,
						job,
						resume,
						rest,
						intrinsic::Builtin::ReflectGet,
						&[proxy, key, proxy],
					)?;
					return Ok(work);
				}
				Step::ReadField {
					definition,
					getter,
					receiver,
				} => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::DescriptorField as u8;
					resume.edges[1] = frame;
					resume.edges[2] = definition;
					call_and_resume(heap, job, resume, getter, receiver, None)?;
					return Ok(work);
				}
				Step::ReadProxyField { definition, proxy } => {
					request_inherited_descriptor_field(
						heap, job, frame, definition, proxy,
					)?;
					return Ok(work);
				}
				Step::ConvertNumber { cursor, value } => {
					request_property_number(heap, job, frame, cursor, value)?;
					return Ok(work);
				}
				Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Invalid => raise_runtime(heap, job, TYPE),
				Step::Range => raise_runtime(heap, job, RANGE),
				Step::Uninitialized => raise_runtime(heap, job, REFERENCE),
			}
		}
		Outcome::StepPropertyDefinition { state, reflect } => {
			use crate::property_definition::{self, Step};
			match property_definition::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::ReadProxyField(proxy) => {
					request_inherited_descriptor_field(
						heap, job, frame, state, proxy,
					)?;
					return Ok(work);
				}
				Step::ReadAccessor { getter, receiver } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::DescriptorField as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					call_and_resume(heap, job, resume, getter, receiver, None)?;
					return Ok(work);
				}
				Step::ConvertNumber { cursor, value } => {
					request_property_number(heap, job, frame, cursor, value)?;
					return Ok(work);
				}
				Step::Done(false) if !reflect => raise_runtime(heap, job, TYPE),
				Step::Done(ok) => {
					let result = if reflect {
						let mut value = Record::new(Kind::Operand);
						Value::Boolean(ok).encode(&mut value);
						value
					} else {
						property_definition::target(heap, state)
					};
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Invalid => raise_runtime(heap, job, TYPE),
				Step::Range => raise_runtime(heap, job, RANGE),
				Step::Uninitialized => raise_runtime(heap, job, REFERENCE),
				Step::Prepared => unreachable!(),
			}
		}
		Outcome::StepPropertyKeys(cursor) => {
			use crate::namespace_keys::Step;
			let result = match crate::property_keys::advance(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::Done(result) => result,
				Step::Uninitialized => {
					raise_runtime(heap, job, REFERENCE);
					return Ok(work);
				}
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::NamespaceIntegrity {
			module,
			cursor,
			operation,
		} => {
			use crate::intrinsic::Builtin;
			use crate::namespace_keys::{self, Step};
			if cursor == Id::NONE {
				let frozen = matches!(
					operation,
					Builtin::ObjectFreeze | Builtin::ObjectIsFrozen
				);
				let state =
					namespace_keys::start_integrity(heap, module, frozen)?;
				native::set_builtin_cursor(heap, frame, state);
				return Ok(work);
			}
			let has_export = match namespace_keys::step(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::Uninitialized => {
					raise_runtime(heap, job, REFERENCE);
					return Ok(work);
				}
				Step::Done(result) => {
					Value::decode(&result) == Some(Value::Boolean(true))
				}
			};
			let result = match operation {
				Builtin::ObjectFreeze if has_export => {
					raise_runtime(heap, job, TYPE);
					return Ok(work);
				}
				Builtin::ObjectIsFrozen | Builtin::ObjectIsSealed => {
					let mut result = Record::new(Kind::Operand);
					let sealed = matches!(operation, Builtin::ObjectIsSealed);
					Value::Boolean(sealed || !has_export).encode(&mut result);
					result
				}
				_ => crate::module::namespace(module),
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartPropertyValues { input, mode } => {
			let cursor = crate::own_values::start(heap, input, mode)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::FunctionSource(function) => {
			let name = intrinsic::Builtin::from_operand(function)
				.filter(|builtin| *builtin != intrinsic::Builtin::BoundFunction)
				.and_then(|builtin| {
					intrinsic::method_metadata(heap, builtin, function.data[3])
				})
				.map_or("", |(name, _)| name);
			let mut source = [0; 96];
			let mut length = 0;
			for part in ["function ", name, "() { [native code] }"] {
				let end = length + part.len();
				source[length..end].copy_from_slice(part.as_bytes());
				length = end;
			}
			let source = core::str::from_utf8(&source[..length]).unwrap();
			let result = text::operand(text::ascii(heap, source)?);
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::ObjectTag { input, cursor } => {
			use crate::object_tag::{self, Step};
			let result = if cursor == Id::NONE {
				if input.data[0] == intrinsic::PROMISE {
					object::promise_prototype(heap)?;
				} else if input.data[0] == intrinsic::ARRAY_BUFFER {
					object::prototype(heap, heap.read(input.edges[1]))?;
				} else if input.data[0] == intrinsic::BIGINT {
					crate::bigint::prototype(heap)?;
				}
				let key = crate::symbol::existing_well_known(
					heap,
					crate::symbol::TO_STRING_TAG,
				);
				if key != Id::NONE && object_tag::can_lookup(input) {
					let cursor = object_tag::start(heap, input, key)?;
					native::set_builtin_cursor(heap, frame, cursor);
					return Ok(work);
				}
				text::operand(text::ascii(
					heap,
					intrinsic::object_tag(heap, input),
				)?)
			} else {
				match object_tag::step(heap, cursor)? {
					Step::Pending => return Ok(work),
					Step::ReadProxy {
						target,
						key,
						receiver,
					} => {
						let mut resume = Record::new(Kind::Instruction);
						resume.data[0] = Op::ObjectTagResult as u8;
						resume.edges[0] = job.edges[ACTIVE];
						resume.edges[1] = frame;
						resume.edges[2] = cursor;
						let rest = job.edges[STACK];
						request_proxy_builtin(
							heap,
							job,
							resume,
							rest,
							intrinsic::Builtin::ReflectGet,
							&[target, key, receiver],
						)?;
						return Ok(work);
					}
					Step::ReadGetter { getter, receiver } => {
						let mut resume = Record::new(Kind::Instruction);
						resume.data[0] = Op::ObjectTagResult as u8;
						resume.edges[1] = frame;
						resume.edges[2] = cursor;
						call_and_resume(
							heap, job, resume, getter, receiver, None,
						)?;
						return Ok(work);
					}
					Step::TypeError => {
						raise_runtime(heap, job, TYPE);
						return Ok(work);
					}
					Step::Done(result) => result,
				}
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StepPropertyValues(cursor) => {
			let step = crate::own_values::step(heap, cursor)?;
			let Some(result) =
				drive_own_values_step(heap, job, frame, cursor, step)?
			else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartStringify(arguments) => {
			let cursor = crate::json_stringify::start(heap, arguments)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::IteratorConstructor => {
			let constructor = crate::iterator_constructor::constructor(heap)?;
			let value = object::from_id(heap, constructor).unwrap();
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::AbstractIterator => {
			let prototype = match script_construction_prototype(heap, frame)? {
				Some(prototype) => prototype,
				None => crate::iterator_object::base_prototype(heap)?,
			};
			let value =
				object::ordinary(object::with_prototype(heap, prototype)?);
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::IteratorSetProperty {
			receiver,
			value,
			property,
			cursor,
		} => {
			set_iterator_property(
				heap, job, frame, receiver, value, property, cursor,
			)?;
			return Ok(work);
		}
		Outcome::InvalidIteratorCallback(receiver) => {
			heap.require(4)?;
			let iterator = crate::iterator_protocol::start_direct_for_close(
				heap, receiver,
			)?;
			job.edges[STACK] = crate::iteration::attach_protocol(
				heap,
				iterator,
				job.edges[STACK],
			)?;
			install_iterator_handler(heap, job, BINDING_ITERATOR_HANDLER)?;
			raise_runtime(heap, job, TYPE);
		}
		Outcome::StartIteratorHelper {
			method,
			receiver,
			callback,
		} => {
			let state = crate::iterator_helper::start(
				heap, method, receiver, callback,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::ConvertIteratorLimit {
			method,
			receiver,
			limit,
		} => {
			heap.require(7)?;
			let protocol = crate::iterator_protocol::start_direct_for_close(
				heap, receiver,
			)?;
			job.edges[STACK] = crate::iteration::attach_protocol(
				heap,
				protocol,
				job.edges[STACK],
			)?;
			install_iterator_handler(heap, job, BINDING_ITERATOR_HANDLER)?;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::IteratorLimitValue as u8;
			resume.data[1] = method as u8;
			resume.edges[1] = frame;
			resume.edges[2] = protocol;
			request_conversion(heap, job, resume, Op::Positive, limit)?;
			return Ok(work);
		}
		Outcome::EnterIteratorHelper { state, close } => {
			use crate::iterator_helper;
			let outer = iterator_helper::outer_for_inner(heap, state);
			heap.require(if outer.is_some() { 3 } else { 1 })?;
			let mut guard = Record::new(Kind::Handler);
			guard.data[0] = ITERATOR_HELPER_HANDLER;
			guard.edges[0] = job.edges[STACK];
			guard.edges[1] = state;
			job.edges[STACK] = heap.allocate(guard)?;
			if let Some(protocol) = outer {
				guard_iterator_body(heap, job, protocol)?;
			}
			iterator_helper::begin(heap, state, close);
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::DoneIterator => {
			let value = crate::iterator_object::result(
				heap,
				Record::new(Kind::Operand),
				true,
			)?;
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StepIteratorHelper(state) => {
			use crate::iterator_helper::{self, Step};
			use crate::iterator_protocol::{Mode, Step as Protocol};
			let value = match iterator_helper::step(heap, state) {
				Step::Acquire { protocol, inner } => {
					match drive_iterator_protocol(
						heap,
						job,
						protocol,
						frame,
						Mode::Acquire,
					)? {
						None => return Ok(work),
						Some(Protocol::Ready) if inner => {
							iterator_helper::inner_ready(heap, state);
							return Ok(work);
						}
						Some(Protocol::Ready) => {
							let result = crate::iterator_constructor::helper(
								heap, state,
							)?;
							iterator_helper::created(heap, state);
							result
						}
						Some(Protocol::Invalid) => {
							raise_runtime(heap, job, TYPE);
							return Ok(work);
						}
						_ => unreachable!(),
					}
				}
				Step::Iterate {
					protocol,
					mode,
					inner,
				} => match drive_iterator_protocol(
					heap, job, protocol, frame, mode,
				)? {
					None => return Ok(work),
					Some(Protocol::Value) => {
						iterator_helper::yielded(heap, state, inner);
						return Ok(work);
					}
					Some(Protocol::Skipped) => {
						iterator_helper::skipped(heap, state);
						return Ok(work);
					}
					Some(Protocol::Done) if inner => {
						let outer =
							iterator_helper::inner_finished(heap, state);
						leave_iterator_body(heap, job, outer);
						return Ok(work);
					}
					Some(Protocol::Done) => finish_iterator_helper(
						heap,
						job,
						state,
						Record::new(Kind::Operand),
						true,
					)?,
					Some(Protocol::Invalid) => {
						raise_runtime(heap, job, TYPE);
						return Ok(work);
					}
					_ => unreachable!(),
				},
				Step::Call {
					protocol,
					callback,
					element,
					index,
				} => {
					heap.require(8)?;
					guard_iterator_body(heap, job, protocol)?;
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::IteratorHelperValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					call_with_arguments(
						heap,
						job,
						resume,
						callback,
						Record::new(Kind::Operand),
						&[element, index],
					)?;
					return Ok(work);
				}
				Step::Emit(value) => {
					finish_iterator_helper(heap, job, state, value, false)?
				}
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartIteratorConsumer {
			method,
			receiver,
			arguments,
		} => {
			let state = crate::iterator_consumer::start(
				heap, method, receiver, arguments,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StartGroupBy {
			input,
			callback,
			object_keys,
		} => {
			let state = crate::collection::group_by::start(
				heap,
				input,
				callback,
				object_keys,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepGroupBy(state) => {
			let Some(value) = drive_group_by(heap, job, frame, state)? else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartSetOperation {
			method,
			source,
			other,
		} => {
			let state = crate::collection::set_operation::start(
				heap, method, source, other,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepSetOperation(state) => {
			let Some(value) = drive_set_operation(heap, job, frame, state)?
			else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StepIteratorConsumer(state) => {
			use crate::iterator_consumer;
			use crate::iterator_protocol::{self, Mode, Step};
			let protocol = iterator_consumer::protocol(heap, state);
			if let Some((callback, arguments, count)) =
				iterator_consumer::call(heap, state)
			{
				heap.require(6 + count as u32)?;
				job.edges[STACK] = crate::iteration::attach_protocol(
					heap,
					protocol,
					job.edges[STACK],
				)?;
				install_iterator_handler(heap, job, BINDING_ITERATOR_HANDLER)?;
				iterator_protocol::enter_body(heap, protocol);
				let mut resume = Record::new(Kind::Instruction);
				resume.data[0] = Op::IteratorConsumerValue as u8;
				resume.edges[1] = frame;
				resume.edges[2] = state;
				call_with_arguments(
					heap,
					job,
					resume,
					callback,
					Record::new(Kind::Operand),
					&arguments[..count],
				)?;
				return Ok(work);
			}
			match drive_iterator_protocol(
				heap,
				job,
				protocol,
				frame,
				Mode::Read,
			)? {
				None => return Ok(work),
				Some(Step::Value) => {
					iterator_consumer::yielded(heap, state)?;
					return Ok(work);
				}
				Some(Step::Done) => {
					if let Some(value) = iterator_consumer::result(heap, state)
					{
						job.edges[STACK] = native::push_operand(
							heap,
							frame,
							job.edges[STACK],
							value,
						);
						job.edges[ACTIVE] = instruction.edges[0];
					} else {
						raise_runtime(heap, job, TYPE);
					}
				}
				Some(Step::Invalid) => raise_runtime(heap, job, TYPE),
				_ => unreachable!(),
			}
		}
		Outcome::StartIteratorFrom(input) => {
			let cursor = crate::iterator_constructor::start(heap, input)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StepIteratorFrom(cursor) => {
			use crate::iterator_protocol::{Mode, Step};
			if let Some(protocol) =
				crate::iterator_constructor::protocol(heap, cursor)
			{
				match drive_iterator_protocol(
					heap,
					job,
					protocol,
					frame,
					Mode::Acquire,
				)? {
					None => return Ok(work),
					Some(Step::Invalid) => {
						raise_runtime(heap, job, TYPE);
						return Ok(work);
					}
					Some(Step::Ready) => {}
					_ => unreachable!(),
				}
			}
			let Some(value) =
				crate::iterator_constructor::finish(heap, cursor)?
			else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::IteratorWrappedNext {
			mut receiver,
			method,
		} => {
			receiver.edges[0] = job.edges[STACK];
			call_getter(
				heap,
				job,
				method,
				receiver,
				instruction.edges[0],
				false,
			)?;
			return Ok(work);
		}
		Outcome::IteratorWrappedReturn(mut receiver) => {
			heap.require(5)?;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::IteratorWrappedReturn as u8;
			resume.edges[0] = instruction.edges[0];
			let resume = heap.allocate(resume)?;
			receiver.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(receiver)?;
			schedule_named_read(heap, job, resume, receiver, "return")?;
			return Ok(work);
		}
		Outcome::StartArrayJoin {
			receiver,
			separator,
			typed,
		} => {
			let cursor =
				crate::array_join::start(heap, receiver, separator, typed)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StartArrayToLocaleString { receiver, typed } => {
			let cursor =
				crate::array_join::start_locale(heap, receiver, typed)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::ObjectToLocaleString(mut receiver) => {
			if object::is_nullish(receiver) {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			}
			heap.require(5)?;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::ObjectToLocaleStringMethod as u8;
			resume.edges[0] = instruction.edges[0];
			let resume = heap.allocate(resume)?;
			receiver.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(receiver)?;
			schedule_named_read(heap, job, resume, receiver, "toString")?;
			return Ok(work);
		}
		Outcome::ArrayPop(receiver) => {
			let running = crate::array_pop::start(
				heap,
				job.edges[STACK],
				frame,
				instruction.edges[0],
				receiver,
			)?;
			if let Some(running) = running {
				job.edges[STACK] = running.stack;
				job.edges[ACTIVE] = running.instruction;
				job.edges[NATIVE] = Id::NONE;
			} else {
				raise_runtime(heap, job, TYPE);
			}
			return Ok(work);
		}
		Outcome::ArrayToString(mut receiver) => {
			if object::is_nullish(receiver) {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			}
			let wrapper_slots = object::wrapper_slots(heap, receiver);
			heap.require(5 + wrapper_slots)?;
			if wrapper_slots != 0 {
				receiver = object::wrap(heap, Some(receiver))?;
			}
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::ArrayToStringMethod as u8;
			resume.edges[0] = instruction.edges[0];
			let resume = heap.allocate(resume)?;
			receiver.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(receiver)?;
			schedule_named_read(heap, job, resume, receiver, "join")?;
			return Ok(work);
		}
		Outcome::StartArrayTraversal {
			method,
			receiver,
			arguments,
			typed,
			prepared_slice,
		} => {
			let cursor = crate::array_traversal::start(
				heap, method, receiver, arguments, typed,
			)?;
			if prepared_slice {
				crate::array_traversal::prepare_slice(heap, cursor);
			}
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StartArrayConcat {
			receiver,
			arguments,
		} => {
			let cursor = crate::array_concat::start(heap, receiver, arguments)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StartArrayBuild {
			constructor,
			arguments,
			variadic,
		} => {
			let state = crate::array_build::start(
				heap,
				constructor,
				arguments,
				variadic,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepArrayBuild(state) => {
			let Some(value) = drive_array_build(heap, job, frame, state)?
			else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartArrayMutation {
			method,
			receiver,
			arguments,
			prepared_copy,
		} => {
			let state = crate::array_mutation::start(
				heap, method, receiver, arguments,
			)?;
			if prepared_copy {
				crate::array_mutation::prepare_copy(heap, state);
			}
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepArrayMutation(state) => {
			use crate::array_mutation::{self, Step};
			match array_mutation::step(heap, state) {
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::ArrayMutationValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Pending => return Ok(work),
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartArrayPush {
			receiver,
			arguments,
		} => {
			let state = crate::array_push::start(heap, receiver, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepArrayPush(state) => {
			use crate::array_push::{self, Step};
			match array_push::step(heap, state) {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::ArrayPushValue,
						request,
					)?;
					return Ok(work);
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartArrayReorder {
			method,
			receiver,
			arguments,
			typed,
		} => {
			let state = crate::array_reorder::start(
				heap, method, receiver, arguments, typed,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepArrayReorder(state) => {
			use crate::array_reorder::{self, Step};
			match array_reorder::step(heap, state)? {
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::ArrayReorderValue,
						request,
					)?;
					return Ok(work);
				}
				Step::CollectRemoved {
					receiver,
					start,
					end,
				} => {
					request_prepared_array_call(
						heap,
						job,
						frame,
						state,
						intrinsic::Builtin::ArraySlice,
						receiver,
						&[
							Value::Number(start as f64),
							Value::Number(end as f64),
						],
					)?;
					return Ok(work);
				}
				Step::MoveTail {
					receiver,
					from,
					to,
					count,
					reverse,
				} => {
					request_prepared_array_call(
						heap,
						job,
						frame,
						state,
						intrinsic::Builtin::ArrayCopyWithin,
						receiver,
						&[
							Value::Number(from as f64),
							Value::Number(to as f64),
							Value::Number(count as f64),
							Value::Boolean(reverse),
						],
					)?;
					return Ok(work);
				}
				Step::ConstructOutput { function, length } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ArrayReorderValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					construct_with_length(heap, job, resume, function, length)?;
					return Ok(work);
				}
				Step::Pending => return Ok(work),
				Step::Range => raise_runtime(heap, job, RANGE),
				Step::Type => raise_runtime(heap, job, TYPE),
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartArraySort {
			receiver,
			comparator,
			copy,
			typed,
		} => {
			let state = crate::array_sort::start(
				heap, receiver, comparator, copy, typed,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepArraySort(state) => {
			use crate::array_sort::{self, Step};
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::ArraySortValue as u8;
			resume.edges[1] = frame;
			resume.edges[2] = state;
			match array_sort::step(heap, state)? {
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::ArraySortValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Convert(op, value) => {
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				Step::Compare {
					function,
					arguments,
				} => {
					call_with_arguments(
						heap,
						job,
						resume,
						function,
						Record::new(Kind::Operand),
						&arguments,
					)?;
					return Ok(work);
				}
				Step::ConstructOutput { function, length } => {
					construct_with_length(heap, job, resume, function, length)?;
					return Ok(work);
				}
				Step::Pending => return Ok(work),
				Step::Range => raise_runtime(heap, job, RANGE),
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartArrayFlatten {
			receiver,
			arguments,
			mapped,
		} => {
			let cursor =
				crate::array_flatten::start(heap, receiver, arguments, mapped)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StepArrayFlatten(cursor) => {
			use crate::array_flatten::{self, Step};
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::ArrayFlattenValue as u8;
			resume.edges[1] = frame;
			resume.edges[2] = cursor;
			match array_flatten::step(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::ConvertNumber { cursor, value } => {
					request_property_number(heap, job, frame, cursor, value)?;
					return Ok(work);
				}
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						cursor,
						Op::ArrayFlattenValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Construct(function) => {
					construct_with_length(heap, job, resume, function, 0)?;
					return Ok(work);
				}
				Step::Map {
					function,
					receiver,
					arguments,
				} => {
					call_with_arguments(
						heap, job, resume, function, receiver, &arguments,
					)?;
					return Ok(work);
				}
				Step::DefineProxy(definition) => {
					launch_proxy_definition(
						heap,
						job,
						frame,
						Op::ArrayFlattenValue,
						cursor,
						definition,
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Type => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StepArrayConcat(cursor) => {
			use crate::array_concat::{self, Step};
			match array_concat::step(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::ConvertNumber { cursor, value } => {
					request_property_number(heap, job, frame, cursor, value)?;
					return Ok(work);
				}
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						cursor,
						Op::ArrayConcatValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Construct(function) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ArrayConcatValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					construct_with_length(heap, job, resume, function, 0)?;
					return Ok(work);
				}
				Step::DefineProxy(definition) => {
					launch_proxy_definition(
						heap,
						job,
						frame,
						Op::ArrayConcatValue,
						cursor,
						definition,
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StartStringIndex {
			method,
			receiver,
			argument,
		} => {
			let cursor =
				crate::string_index::start(heap, method, receiver, argument)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StepStringIndex(cursor) => {
			use crate::string_index::Step;
			match crate::string_index::advance(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::Convert(op, value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::StringIndexValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartStringReplace {
			receiver,
			arguments,
			all,
		} => {
			let state =
				crate::string_replace::start(heap, receiver, arguments, all)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepStringReplace(state) => {
			use crate::string_replace::{self, Step};
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::StringReplaceValue as u8;
			resume.edges[1] = frame;
			resume.edges[2] = state;
			match string_replace::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::StringReplaceValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Convert(value) => {
					request_conversion(heap, job, resume, Op::ToString, value)?;
					return Ok(work);
				}
				Step::CallHook {
					function,
					receiver,
					arguments,
				} => {
					call_with_arguments(
						heap, job, resume, function, receiver, &arguments,
					)?;
					return Ok(work);
				}
				Step::CallReplacer {
					function,
					arguments,
				} => {
					call_with_arguments(
						heap,
						job,
						resume,
						function,
						Record::new(Kind::Operand),
						&arguments,
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Type => raise_runtime(heap, job, TYPE),
				Step::Range => raise_runtime(heap, job, RANGE),
			}
		}
		Outcome::StartRegExpReplace {
			receiver,
			arguments,
		} => {
			let state =
				crate::regexp::replace::start(heap, receiver, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepRegExpReplace(state) => {
			use crate::regexp::replace::{self, Step};
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::RegExpReplaceValue as u8;
			resume.edges[1] = frame;
			resume.edges[2] = state;
			match replace::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::RegExpReplaceValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Convert(op, value) => {
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				Step::Collect {
					method,
					receiver,
					input,
				} => {
					call_with_arguments(
						heap,
						job,
						resume,
						method,
						receiver,
						&[input],
					)?;
					return Ok(work);
				}
				Step::Call {
					function,
					arguments,
				} => {
					call_with_argument_list(
						heap, job, resume, function, arguments,
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Type => raise_runtime(heap, job, TYPE),
				Step::Range => raise_runtime(heap, job, RANGE),
			}
		}
		Outcome::StartRegExpDerived {
			method,
			receiver,
			arguments,
		} => {
			use crate::intrinsic::Builtin;
			use crate::regexp::derived::{match_all, split, string_match_all};
			let state = match method {
				Builtin::RegExpSplit => {
					split::start(heap, receiver, arguments)?
				}
				Builtin::RegExpMatchAll => {
					match_all::start(heap, receiver, arguments)?
				}
				Builtin::StringMatchAll => {
					string_match_all::start(heap, receiver, arguments)?
				}
				_ => unreachable!(),
			};
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::EnterRegExpIterator(state) => {
			let mut guard = Record::new(Kind::Handler);
			guard.data[0] = REGEXP_ITERATOR_HANDLER;
			guard.edges[0] = job.edges[STACK];
			guard.edges[1] = state;
			job.edges[STACK] = heap.allocate(guard)?;
			crate::regexp::derived::iterator::begin(heap, state);
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepRegExpDerived(state) => {
			use crate::regexp::derived::{self, Step};
			let kind = heap.read(state).kind;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::RegExpDerivedValue as u8;
			resume.edges[1] = frame;
			resume.edges[2] = state;
			match derived::step(heap, state, kind)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::RegExpDerivedValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Convert(op, value) => {
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				Step::Construct {
					function,
					arguments,
				} => {
					construct_with_arguments(
						heap, job, resume, function, &arguments,
					)?;
					return Ok(work);
				}
				Step::Exec { receiver, input } => {
					call_with_arguments(
						heap,
						job,
						resume,
						derived::exec_method(),
						receiver,
						&[input],
					)?;
					return Ok(work);
				}
				Step::Call {
					method,
					receiver,
					argument,
				} => {
					call_with_arguments(
						heap,
						job,
						resume,
						method,
						receiver,
						&[argument],
					)?;
					return Ok(work);
				}
				Step::CreateGlobal { pattern, flags } => {
					call_with_arguments(
						heap,
						job,
						resume,
						derived::create_method(),
						Record::new(Kind::Operand),
						&[pattern, flags],
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					if kind == Kind::RegExpIterator {
						job.edges[STACK] = heap.read(job.edges[STACK]).edges[0];
					}
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Type => raise_runtime(heap, job, TYPE),
				Step::Range => raise_runtime(heap, job, RANGE),
			}
		}
		Outcome::StartStringUnicode { receiver, mode } => {
			let state = crate::string_unicode::start(heap, receiver, mode)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepStringUnicode(state) => {
			use crate::string_unicode::{self, Step};
			match string_unicode::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Range => raise_runtime(heap, job, RANGE),
				Step::Convert(receiver) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::StringUnicodeValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(
						heap,
						job,
						resume,
						Op::ToString,
						receiver,
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartStringNormalize {
			receiver,
			arguments,
		} => {
			let state =
				crate::string_normalize::start(heap, receiver, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepStringNormalize(state) => {
			use crate::string_normalize::Step;
			match crate::string_normalize::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Range => raise_runtime(heap, job, RANGE),
				Step::Convert(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::StringNormalizeValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(heap, job, resume, Op::ToString, value)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartStringCompare {
			receiver,
			arguments,
		} => {
			let state =
				crate::string_compare::start(heap, receiver, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepStringCompare(state) => {
			use crate::string_compare::Step;
			match crate::string_compare::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Convert(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::StringCompareValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(heap, job, resume, Op::ToString, value)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartStringAssembly {
			method,
			receiver,
			arguments,
		} => {
			let state = crate::string_assembly::start(
				heap, method, receiver, arguments,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StartCollection { flavor, input } => {
			let prototype = script_construction_prototype(heap, frame)?;
			let output = crate::collection::create(
				heap,
				flavor,
				prototype,
				2 * u32::from(input != Id::NONE),
			)?;
			if input != Id::NONE {
				let state = crate::collection_input::start(
					heap, flavor, output, input,
				)?;
				native::set_builtin_cursor(heap, frame, state);
				return Ok(work);
			}
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], output);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StepCollectionInput(state) => {
			use crate::collection_input::{self, Step};
			match collection_input::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::CollectionInputValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Iterate { protocol, mode } => {
					use crate::iterator_protocol::{self, Step};
					match drive_iterator_protocol(
						heap, job, protocol, frame, mode,
					)? {
						None => return Ok(work),
						Some(Step::Ready) => {
							collection_input::acquired(heap, state);
							return Ok(work);
						}
						Some(Step::Value) => {
							heap.require(2)?;
							job.edges[STACK] =
								crate::iteration::attach_protocol(
									heap,
									protocol,
									job.edges[STACK],
								)?;
							install_iterator_handler(
								heap,
								job,
								BINDING_ITERATOR_HANDLER,
							)?;
							let item = iterator_protocol::take_element(
								heap, protocol, true,
							);
							if !collection_input::entry(heap, state, item) {
								raise_runtime(heap, job, TYPE);
							}
							return Ok(work);
						}
						Some(Step::Done) => {
							let result = collection_input::result(heap, state);
							job.edges[STACK] = native::push_operand(
								heap,
								frame,
								job.edges[STACK],
								result,
							);
							job.edges[ACTIVE] = instruction.edges[0];
						}
						Some(Step::Invalid) => raise_runtime(heap, job, TYPE),
						_ => unreachable!(),
					}
				}
				Step::Call => {
					let adder = collection_input::adder(heap, state);
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::CollectionInputValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					call_with_arguments(
						heap,
						job,
						resume,
						adder.function,
						adder.receiver,
						adder.arguments(),
					)?;
					return Ok(work);
				}
				Step::CoerceKey(key) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::CollectionInputValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(
						heap,
						job,
						resume,
						Op::ToPropertyKey,
						heap.read(key),
					)?;
					return Ok(work);
				}
				Step::Stored(protocol) => {
					leave_iterator_body(heap, job, protocol);
					return Ok(work);
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StartObjectFromEntries(input) => {
			let state = crate::collection_input::start_object(heap, input)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::CreateCollectionIterator {
			receiver,
			collection,
			flavor,
			projection,
		} => {
			let iterator = crate::collection::iterator::create(
				heap, receiver, collection, flavor, projection,
			)?;
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], iterator);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StepCollectionIterator(state) => {
			let Some(result) = crate::collection::iterator::next(heap, state)?
			else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartCollectionForEach {
			receiver,
			collection,
			flavor,
			callback,
		} => {
			let state = crate::collection::iterator::start_for_each(
				heap, receiver, collection, flavor, callback,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepCollectionForEach(state) => {
			use crate::collection::iterator::{self, ForEach};
			match iterator::for_each(heap, state) {
				ForEach::Pending => return Ok(work),
				ForEach::Done => {
					job.edges[STACK] = native::push_result(
						heap,
						frame,
						job.edges[STACK],
						Value::Undefined,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				ForEach::Call {
					entry,
					continuation,
				} => {
					let callback =
						iterator::callback(heap, continuation, entry);
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::CollectionForEachValue as u8;
					resume.edges[1] = frame;
					call_with_arguments(
						heap,
						job,
						resume,
						callback.function,
						callback.receiver,
						&callback.arguments,
					)?;
					heap.write(state, continuation);
					return Ok(work);
				}
			}
		}
		Outcome::StartCollectionMethod {
			method,
			receiver,
			collection,
			arguments,
		} => {
			let state = crate::collection::start(
				heap, method, receiver, collection, arguments,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepCollectionMethod(state) => {
			use crate::collection::MethodStep;
			let value = match crate::collection::step(heap, state)? {
				MethodStep::Pending => return Ok(work),
				MethodStep::Done(value) => value,
				MethodStep::Type => {
					raise_runtime(heap, job, TYPE);
					return Ok(work);
				}
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartStringSplit {
			receiver,
			arguments,
		} => {
			let state = crate::string_split::start(heap, receiver, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepStringSplit(state) => {
			use crate::string_split::{self, Step};
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::StringSplitValue as u8;
			resume.edges[1] = frame;
			resume.edges[2] = state;
			match string_split::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Convert(op, value) => {
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::StringSplitValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Call {
					function,
					receiver,
					arguments,
				} => {
					call_with_arguments(
						heap, job, resume, function, receiver, &arguments,
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StartStringSearch {
			method,
			receiver,
			argument,
		} => {
			let state =
				crate::string_search::start(heap, method, receiver, argument)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepStringSearch(state) => {
			use crate::string_search::{self, Step};
			match string_search::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Convert(op, value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::StringSearchValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::StringSearchValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_result(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StepStringAssembly(cursor) => {
			use crate::string_assembly::Step;
			match crate::string_assembly::advance(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::Convert(op, value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::StringAssemblyValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::RangeError => raise_runtime(heap, job, RANGE),
			}
		}
		Outcome::StartDataView {
			target,
			arguments,
			method,
		} => {
			let cursor =
				crate::data_view::start(heap, target, arguments, method)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StepDataView(cursor) => {
			use crate::data_view::Step;
			let target = native::construction_target(heap, frame);
			match crate::data_view::step(heap, cursor, target)? {
				Step::Pending => return Ok(work),
				conversion @ (Step::Convert(value)
				| Step::ConvertBigInt(value)) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::DataViewValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					let op = if matches!(conversion, Step::ConvertBigInt(_)) {
						Op::ToBigInt
					} else {
						Op::Positive
					};
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::RangeError => raise_runtime(heap, job, RANGE),
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StartStringRaw(arguments) => {
			if let Some(cursor) = crate::string_raw::start(heap, arguments)? {
				native::set_builtin_cursor(heap, frame, cursor);
				return Ok(work);
			}
			raise_runtime(heap, job, TYPE);
		}
		Outcome::StepStringRaw(cursor) => {
			use crate::string_raw::Step;
			match crate::string_raw::step(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						cursor,
						Op::StringRawValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Convert(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::StringRawValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					request_conversion(heap, job, resume, Op::ToString, value)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StartStringCodeUnits {
			arguments,
			code_points,
		} => {
			let cursor =
				crate::string_code_units::start(heap, arguments, code_points)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StepStringCodeUnits(cursor) => {
			use crate::string_code_units::Step;
			match crate::string_code_units::step(heap, heap.read(cursor)) {
				Step::Convert(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::StringCodeUnitValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					request_conversion(heap, job, resume, Op::Positive, value)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StepArrayTraversal(cursor) => {
			use crate::array_traversal::{self, Step};
			match array_traversal::step(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::ConvertNumber { cursor, value } => {
					request_property_number(heap, job, frame, cursor, value)?;
					return Ok(work);
				}
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						cursor,
						Op::ArrayTraversalResult,
						request,
					)?;
					return Ok(work);
				}
				Step::Call => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ArrayTraversalResult as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					let callback = array_traversal::callback(heap, cursor);
					call_with_arguments(
						heap,
						job,
						resume,
						callback.function,
						callback.receiver,
						callback.arguments(),
					)?;
					return Ok(work);
				}
				Step::Construct { function, length } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ArrayTraversalResult as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					construct_with_length(heap, job, resume, function, length)?;
					return Ok(work);
				}
				Step::DefineProxy(definition) => {
					launch_proxy_definition(
						heap,
						job,
						frame,
						Op::ArrayTraversalResult,
						cursor,
						definition,
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
				Step::RangeError => raise_runtime(heap, job, RANGE),
			}
		}
		Outcome::StepArrayJoin(cursor) => {
			let result = match crate::array_join::step(heap, cursor)? {
				crate::array_join::Step::Pending => return Ok(work),
				crate::array_join::Step::Enter(array)
					if array != Id::NONE && array::is_joining(heap, array) =>
				{
					text::operand(text::ascii(heap, "")?)
				}
				crate::array_join::Step::Enter(array) => {
					if array != Id::NONE {
						let mut guard = Record::new(Kind::Handler);
						guard.data[0] = ARRAY_JOIN_HANDLER;
						guard.edges[0] = job.edges[STACK];
						guard.edges[1] = array;
						job.edges[STACK] = heap.allocate(guard)?;
						array::set_joining(heap, array, true);
					}
					crate::array_join::enter(heap, cursor);
					return Ok(work);
				}
				crate::array_join::Step::Request { sequence, request } => {
					request_array_like(
						heap,
						job,
						frame,
						sequence,
						Op::ArrayLikeValue,
						request,
					)?;
					return Ok(work);
				}
				crate::array_join::Step::ToString(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ArrayJoinString as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					request_conversion(heap, job, resume, Op::ToString, value)?;
					return Ok(work);
				}
				crate::array_join::Step::GetLocaleString(value) => {
					heap.require(5)?;
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ArrayJoinMethod as u8;
					resume.edges[0] = job.edges[ACTIVE];
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					let resume = heap.allocate(resume)?;
					schedule_named_read(
						heap,
						job,
						resume,
						value,
						"toLocaleString",
					)?;
					return Ok(work);
				}
				crate::array_join::Step::Done(result) => {
					let array = crate::array_join::source_array(heap, cursor);
					if array != Id::NONE {
						array::set_joining(heap, array, false);
						job.edges[STACK] = heap.read(job.edges[STACK]).edges[0];
					}
					result
				}
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartJsonRevive { value, callback } => {
			let state = crate::json_revive::start(heap, value, callback)?;
			native::begin_json_revive(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepJsonRevive(state) => {
			use crate::json_revive::Step;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::JsonReviveValue as u8;
			resume.edges[1] = frame;
			resume.edges[2] = state;
			match crate::json_revive::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Read(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::JsonReviveValue,
						request,
					)?;
					return Ok(work);
				}
				Step::ProxyKeys { proxy, mode } => {
					heap.require(3)?;
					let mut next = Record::new(Kind::Instruction);
					next.data[0] = Op::JsonReviveValue as u8;
					next.edges[0] = job.edges[ACTIVE];
					next.edges[1] = frame;
					next.edges[2] = state;
					let next = heap.allocate(next)?;
					start_proxy_keys(heap, job, next, proxy, mode)?;
					return Ok(work);
				}
				Step::Call {
					callback,
					holder,
					key,
					value,
				} => {
					call_with_arguments(
						heap,
						job,
						resume,
						callback,
						holder,
						&[key, value],
					)?;
					return Ok(work);
				}
				Step::Apply {
					holder,
					key,
					replacement,
				} => {
					let empty = Record::new(Kind::Operand);
					if replacement.data[0] == intrinsic::PRIMITIVE
						&& Value::decode(&replacement) == Some(Value::Undefined)
					{
						let delete = intrinsic::callable_value(
							intrinsic::Builtin::ReflectDeleteProperty,
						);
						call_with_arguments(
							heap,
							job,
							resume,
							delete,
							empty,
							&[holder, key],
						)?;
					} else {
						heap.require(16)?;
						let descriptor = object::descriptor_object(
							heap,
							replacement,
							object::DATA_ATTRIBUTES,
						)?;
						object::set_prototype(
							heap,
							descriptor.edges[1],
							Id::NONE,
						);
						let define = intrinsic::callable_value(
							intrinsic::Builtin::ReflectDefineProperty,
						);
						call_with_arguments(
							heap,
							job,
							resume,
							define,
							empty,
							&[holder, key, descriptor],
						)?;
					}
					return Ok(work);
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
				Step::ReferenceError => raise_runtime(heap, job, REFERENCE),
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StepStringify(cursor) => {
			match crate::json_stringify::step(heap, cursor)? {
				crate::json_stringify::Step::Pending => return Ok(work),
				crate::json_stringify::Step::Read(request) => {
					request_array_like(
						heap,
						job,
						frame,
						cursor,
						Op::JsonStringifyValue,
						request,
					)?;
					return Ok(work);
				}
				crate::json_stringify::Step::Array { sequence, request } => {
					request_array_like(
						heap,
						job,
						frame,
						sequence,
						Op::ArrayLikeValue,
						request,
					)?;
					return Ok(work);
				}
				crate::json_stringify::Step::Call {
					method,
					receiver,
					key,
					value,
				} => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::JsonStringifyValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					let arguments = [
						key,
						value.unwrap_or_else(|| Record::new(Kind::Operand)),
					];
					let count = 1 + usize::from(value.is_some());
					call_with_arguments(
						heap,
						job,
						resume,
						method,
						receiver,
						&arguments[..count],
					)?;
					return Ok(work);
				}
				crate::json_stringify::Step::Convert { value, numeric } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::JsonStringifyValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					let op = if numeric { Op::Positive } else { Op::ToString };
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				crate::json_stringify::Step::ProxyKeys { proxy, mode } => {
					heap.require(3)?;
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::JsonStringifyValue as u8;
					resume.edges[0] = job.edges[ACTIVE];
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					let resume = heap.allocate(resume)?;
					start_proxy_keys(heap, job, resume, proxy, mode)?;
					return Ok(work);
				}
				crate::json_stringify::Step::TypeError => {
					raise_runtime(heap, job, TYPE)
				}
				crate::json_stringify::Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::BoxedScalar(value) => {
			let prototype = script_construction_prototype(heap, frame)?;
			let value = object::boxed_scalar(heap, value, prototype)?;
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::NumberText { value, format } => {
			let text = crate::number::format(heap, value, format)?;
			work += u64::from(heap.read(text).word(0));
			let value = text::operand(text);
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartNumberConversion(text) => {
			let conversion = syntax::start_numeric(heap, text)?;
			native::set_number_cursor(heap, frame, conversion);
			return Ok(work);
		}
		Outcome::StartParseFloat(input) => {
			let conversion = syntax::start_numeric_prefix(heap, input, None)?;
			native::set_builtin_cursor(heap, frame, conversion);
			return Ok(work);
		}
		Outcome::StartUriConversion { text, mode } => {
			let cursor = crate::uri::start(heap, text, mode)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StepUriConversion(cursor) => {
			use crate::uri::Step;
			match crate::uri::step(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Invalid => {
					let error = error::allocate(heap, error::Class::Uri, None)?;
					let value = object::from_id(heap, error).unwrap();
					let operand =
						native::push_operand(heap, frame, Id::NONE, value);
					raise_operand(heap, job, operand, job.edges[STACK]);
					return Ok(work);
				}
			}
		}
		Outcome::ConvertParseIntRadix { text, radix } => {
			let value = heap
				.get(radix)
				.unwrap_or_else(|| Record::new(Kind::Operand));
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::ParseIntRadix as u8;
			resume.edges[1] = frame;
			resume.edges[2] = text;
			request_conversion(heap, job, resume, Op::Positive, value)?;
			return Ok(work);
		}
		Outcome::StartNumberCoercion(value) => {
			let conversion = crate::coercion::start(heap, value, Hint::Number)?;
			native::set_number_cursor(heap, frame, conversion);
			return Ok(work);
		}
		Outcome::StepNumberCoercion(conversion) => {
			continue_coercion(heap, job, frame, conversion)?;
			return Ok(work);
		}
		Outcome::StartTextComparison { left, right } => {
			let left = heap.read(left);
			let right = heap.read(right);
			let comparison = text::compare_start(heap, left, right)?;
			native::set_builtin_cursor(heap, frame, comparison);
			return Ok(work);
		}
		Outcome::StartBigIntComparison { left, right } => {
			let cursor = crate::bigint::compare_start(
				heap,
				heap.read(left),
				heap.read(right),
			)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StartBigIntFormat { value, radix } => {
			let cursor =
				crate::bigint::format::start(heap, heap.read(value), radix)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StepBigIntFormat(cursor) => {
			let Some(text) = crate::bigint::format::step(heap, cursor)? else {
				return Ok(work);
			};
			job.edges[STACK] = native::push_operand(
				heap,
				frame,
				job.edges[STACK],
				text::operand(text),
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::ConvertBigInt {
			input,
			cursor,
			width,
		} => {
			use crate::bigint;
			let value = if let Some((bits, signed)) = width {
				match heap.get(cursor).map(|state| state.kind) {
					Some(Kind::BigIntTruncate) => {
						bigint::truncate::step(heap, cursor)?
					}
					Some(Kind::BigInt) => match bigint::truncate::start(
						heap, cursor, bits, signed,
					)? {
						bigint::ArithmeticStart::Value(value) => Some(value),
						bigint::ArithmeticStart::Frame(state) => {
							native::set_builtin_cursor(heap, frame, state);
							None
						}
						bigint::ArithmeticStart::Range => {
							raise_runtime(heap, job, RANGE);
							None
						}
					},
					_ => {
						if let Some(value) = convert_bigint(
							heap,
							job,
							Some(frame),
							input,
							cursor,
							false,
						)? {
							native::set_builtin_cursor(heap, frame, value);
						}
						None
					}
				}
			} else {
				convert_bigint(heap, job, Some(frame), input, cursor, true)?
			};
			let Some(value) = value else {
				return Ok(work);
			};
			job.edges[STACK] = native::push_operand(
				heap,
				frame,
				job.edges[STACK],
				bigint::operand(value),
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartPromiseStatic {
			method,
			constructor,
			input,
		} => {
			let state =
				promise::statics::start(heap, method, constructor, input)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepPromiseStatic(state) => {
			use promise::statics::{self, Step};
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::PromiseStaticValue as u8;
			resume.edges[1] = frame;
			resume.edges[2] = state;
			match statics::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Read(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::PromiseStaticValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Construct {
					constructor,
					executor,
				} => {
					construct_with_arguments(
						heap,
						job,
						resume,
						constructor,
						&[executor],
					)?;
					return Ok(work);
				}
				Step::Try {
					callback,
					arguments,
				} => {
					heap.require(6)?;
					guard_promise_rejection(heap, job, frame, state)?;
					resume.data[0] = Op::PromiseTryResult as u8;
					call_with_argument_list(
						heap,
						job,
						resume,
						promise_callback(callback),
						arguments,
					)?;
					return Ok(work);
				}
				Step::Settle { method, argument } => {
					call_with_arguments(
						heap,
						job,
						resume,
						method,
						Record::new(Kind::Operand),
						&[argument],
					)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Type => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::PromiseDefaultResult { value, reject } => {
			if !reject
				&& let Some((receiver, property)) = thenable::probe(heap, value)
			{
				let lookup = thenable::wrap(heap, receiver, property)?;
				native::set_builtin_cursor(heap, frame, lookup);
				return Ok(work);
			}
			let target = heap.allocate(Record::new(Kind::Promise))?;
			promise::settle_value(heap, target, value, reject);
			job.edges[STACK] = native::push_operand(
				heap,
				frame,
				job.edges[STACK],
				promise::operand(target),
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::ContinueThenable {
			lookup,
			return_promise,
		} => {
			let progress = thenable::step(heap, lookup)?;
			let Some(target) =
				drive_thenable(heap, job, frame, lookup, progress)?
			else {
				return Ok(work);
			};
			let value = if return_promise {
				promise::operand(target)
			} else {
				Record::new(Kind::Operand)
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartPromiseSpecies { receiver, finally } => {
			let state = promise::species::start(heap, receiver, finally)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepPromiseSpecies {
			state,
			receiver,
			arguments,
		} => {
			use promise::species::Step;
			match promise::species::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Read(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::PromiseSpeciesValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Construct {
					constructor,
					executor,
				} => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::PromiseSpeciesValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					construct_with_arguments(
						heap,
						job,
						resume,
						constructor,
						&[executor],
					)?;
					return Ok(work);
				}
				Step::Type => {
					raise_runtime(heap, job, TYPE);
					return Ok(work);
				}
				Step::Ready(capability) => {
					let target = reaction::then(
						heap,
						receiver.edges[1],
						arguments,
						capability,
					)?;
					let result = if capability == Id::NONE {
						promise::operand(target)
					} else {
						promise::capability::promise(heap, capability)
					};
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Finally(constructor) => {
					let callback = heap
						.get(arguments)
						.unwrap_or_else(|| Record::new(Kind::Operand));
					let [fulfilled, rejected] = promise::finally::handlers(
						heap,
						constructor,
						callback,
					)?;
					invoke_promise_then(
						heap,
						job,
						instruction.edges[0],
						receiver,
						fulfilled,
						Some(rejected),
					)?;
					return Ok(work);
				}
			}
		}
		Outcome::PromiseFinallyCallback {
			context,
			value,
			reject,
		} => {
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::PromiseFinallyCallbackResult as u8;
			resume.data[1] = u8::from(reject);
			resume.edges[0] = instruction.edges[0];
			resume.edges[1] = context;
			resume.edges[2] = value;
			call_with_arguments_to(
				heap,
				job,
				resume,
				promise::finally::callback(heap, context),
				Record::new(Kind::Operand),
				&[],
			)?;
			return Ok(work);
		}
		Outcome::PromiseReaction { origin, arguments } => {
			let target = reaction::then(heap, origin, arguments, Id::NONE)?;
			job.edges[STACK] = native::push_operand(
				heap,
				frame,
				job.edges[STACK],
				promise::operand(target),
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::PromiseCatch { receiver, callback } => {
			invoke_promise_then(
				heap,
				job,
				instruction.edges[0],
				receiver,
				Record::new(Kind::Operand),
				Some(callback),
			)?;
			return Ok(work);
		}
		Outcome::PromiseExecutor(callback) => {
			let prototype = script_construction_prototype(heap, frame)?;
			start_promise_executor(
				heap,
				job,
				callback,
				instruction.edges[2],
				prototype,
			)?;
			return Ok(work);
		}
		Outcome::CreateProxy {
			target,
			handler,
			revocable,
		} => {
			let value = crate::proxy::create(heap, target, handler, revocable)?;
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartProxyExtensibility { input, method } => {
			let Some((target, handler)) =
				crate::proxy::parts(heap, heap.read(input))
			else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			heap.require(4)?;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::ProxyExtensibilityTrap as u8;
			resume.data[1] = method as u8;
			resume.edges[0] = instruction.edges[0];
			resume.edges[1] = input;
			resume.edges[2] = target;
			let resume = heap.allocate(resume)?;
			schedule_named_read(heap, job, resume, handler, method.name())?;
			return Ok(work);
		}
		Outcome::StartProxyPrototype {
			input,
			prototype,
			operation,
		} => {
			let Some((target, handler)) =
				crate::proxy::parts(heap, heap.read(input))
			else {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			};
			heap.require(5)?;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::ProxyPrototypeTrap as u8;
			resume.edges[0] = instruction.edges[0];
			resume.edges[2] = crate::proxy::prototype::start(
				heap, target, input, prototype, operation,
			)?;
			let resume = heap.allocate(resume)?;
			schedule_named_read(heap, job, resume, handler, operation.name())?;
			return Ok(work);
		}
		Outcome::StartCombinator {
			constructor,
			input,
			mode,
		} => {
			let state =
				crate::combinator::start(heap, constructor, input, mode)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::AdvanceCombinator(state) => {
			let Some(value) = drive_combinator(heap, job, frame, state)? else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::SettleCombinatorElement {
			element,
			value,
			reject,
		} => {
			if let Some((method, argument)) =
				crate::combinator::settle_element(heap, element, value, reject)?
			{
				let mut resume = Record::new(Kind::Instruction);
				resume.data[0] = Op::PromiseElementValue as u8;
				resume.edges[1] = frame;
				call_with_arguments(
					heap,
					job,
					resume,
					method,
					Record::new(Kind::Operand),
					&[argument],
				)?;
				native::set_builtin_cursor(heap, frame, element);
				return Ok(work);
			}
			job.edges[STACK] = native::push_result(
				heap,
				frame,
				job.edges[STACK],
				Value::Undefined,
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::PromiseSettlement {
			resolver,
			value,
			reject,
		} => {
			if let Some(target) = promise::unresolved_target(heap, resolver) {
				if reject {
					promise::settle_value(heap, target, value, true);
				} else if (value.data[0] != intrinsic::PROMISE
					|| value.edges[1] != target)
					&& let Some((receiver, property)) =
						thenable::probe(heap, value)
				{
					let lookup =
						thenable::start(heap, target, receiver, property)?;
					promise::claim_resolver(heap, resolver);
					native::set_builtin_cursor(heap, frame, lookup);
					return Ok(work);
				} else {
					reaction::resolve(heap, target, value)?;
				}
				promise::claim_resolver(heap, resolver);
			}
			job.edges[STACK] = native::push_result(
				heap,
				frame,
				job.edges[STACK],
				Value::Undefined,
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartErrorString(receiver) => {
			let state = error::string::start(heap, receiver)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepErrorString(state) => {
			use error::string::{self, Step};
			match string::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Read(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::ErrorStringValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Convert(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ErrorStringValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(heap, job, resume, Op::ToString, value)?;
					return Ok(work);
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Range => raise_runtime(heap, job, RANGE),
			}
		}
		Outcome::StartErrorInit { class, arguments } => {
			let prototype = script_construction_prototype(heap, frame)?;
			let state = error::init::start(heap, class, prototype, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepErrorInit(state) => {
			use error::init::{self, Step};
			match init::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Read(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::ErrorInitValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Convert(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::ErrorInitValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(heap, job, resume, Op::ToString, value)?;
					return Ok(work);
				}
				Step::Iterate(protocol) => {
					use crate::iterator_protocol::{Mode, Step as Protocol};
					match drive_iterator_protocol(
						heap,
						job,
						protocol,
						frame,
						Mode::Read,
					)? {
						None => return Ok(work),
						Some(Protocol::Value) => {
							if init::append(heap, state, protocol)? {
								return Ok(work);
							}
							raise_runtime(heap, job, RANGE);
						}
						Some(Protocol::Done) => {
							init::iteration_done(heap, state);
							return Ok(work);
						}
						Some(Protocol::Invalid) => {
							raise_runtime(heap, job, TYPE)
						}
						_ => unreachable!(),
					}
				}
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::Type => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::ArrayBegin { length, items } => {
			let prototype = script_construction_prototype(heap, frame)?;
			let array = array::allocate(heap, length)?;
			if let Some(prototype) = prototype {
				object::set_prototype(heap, array, prototype);
			}
			native::array_begin(heap, frame, array, items);
			return Ok(work);
		}
		Outcome::ArrayAppend { target, value } => {
			array::append(heap, target, Some(value))?;
			native::array_next(heap, frame, value.edges[0]);
			return Ok(work);
		}
		Outcome::Buffer(request) => match request {
			buffer::Request::Allocate {
				length,
				element,
				maximum,
			} => {
				let prototype = script_construction_prototype(heap, frame)?;
				let builder =
					buffer::start(heap, length, element, prototype, maximum)?;
				native::store_buffer_builder(heap, frame, builder);
				return Ok(work);
			}
			buffer::Request::View(view) => {
				let prototype = script_construction_prototype(heap, frame)?;
				let operand = buffer::create_view(heap, view, prototype)?;
				job.edges[STACK] = native::push_operand(
					heap,
					frame,
					job.edges[STACK],
					operand,
				);
				job.edges[ACTIVE] = instruction.edges[0];
			}
			buffer::Request::Range => raise_runtime(heap, job, RANGE),
			buffer::Request::Type => raise_runtime(heap, job, TYPE),
		},
		Outcome::ReadBufferMaximum(options) => {
			request_array_like(
				heap,
				job,
				frame,
				frame,
				Op::BufferMaximumValue,
				crate::apply_arguments::Request::Named {
					receiver: options,
					name: "maxByteLength",
				},
			)?;
			return Ok(work);
		}
		Outcome::StartBufferResize { target, length } => {
			let state = buffer::start_resize(heap, target, length)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepBufferResize(state) => {
			if !buffer::resize_step(heap, state)? {
				return Ok(work);
			}
			job.edges[STACK] = native::push_result(
				heap,
				frame,
				job.edges[STACK],
				Value::Undefined,
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartBufferTransfer {
			source,
			length,
			maximum,
		} => {
			let state = buffer::start_transfer(heap, source, length, maximum)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepBufferTransfer(state) => {
			let Some(result) = buffer::transfer_step(heap, state)? else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], result);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartBufferSlice { source, arguments } => {
			let cursor = crate::buffer_slice::start(heap, source, arguments)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StepBufferSlice(cursor) => {
			use crate::buffer_slice::{self, Step};
			match buffer_slice::step(heap, cursor)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						cursor,
						Op::BufferSliceValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Construct { function, length } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::BufferSliceValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = cursor;
					construct_with_length(
						heap,
						job,
						resume,
						function,
						u64::from(length),
					)?;
					return Ok(work);
				}
				Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::BufferStep(builder) => {
			let Some(operand) = buffer::step(heap, builder)? else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], operand);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartTypedArrayInput { source, element } => {
			let prototype = script_construction_prototype(heap, frame)?;
			let state = crate::typed_array_input::start(
				heap, source, element, prototype,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepTypedArrayInput(state) => {
			use crate::typed_array_input::{self, Step};
			match typed_array_input::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::TypedArrayInputValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Collect(spread) => {
					if let Some(result) =
						collect_iterator_values(heap, job, spread, frame)?
					{
						typed_array_input::collected(heap, state, result);
					}
					return Ok(work);
				}
				Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
				Step::RangeError => raise_runtime(heap, job, RANGE),
			}
		}
		Outcome::StartTypedArrayOf {
			constructor,
			arguments,
		} => {
			let state =
				crate::typed_array_of::start(heap, constructor, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepTypedArrayOf(state) => {
			use crate::typed_array_of::{self, Step};
			match typed_array_of::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::TypedArrayOfValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Construct { function, length } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::TypedArrayOfValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					let function = heap.read(function);
					construct_with_length(heap, job, resume, function, length)?;
					typed_array_of::constructed(heap, state);
					return Ok(work);
				}
				Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StartTypedArrayFrom {
			constructor,
			arguments,
		} => {
			let state =
				crate::typed_array_from::start(heap, constructor, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepTypedArrayFrom(state) => {
			use crate::typed_array_from::{self, Step};
			match typed_array_from::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::TypedArrayFromValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Collect(spread) => {
					if let Some(result) =
						collect_iterator_values(heap, job, spread, frame)?
					{
						typed_array_from::collected(heap, state, result);
					}
					return Ok(work);
				}
				Step::Construct { function, length } => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::TypedArrayFromValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					let function = heap.read(function);
					construct_with_length(heap, job, resume, function, length)?;
					typed_array_from::constructed(heap, state);
					return Ok(work);
				}
				Step::Map {
					function,
					receiver,
					value,
					index,
				} => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::TypedArrayFromValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					let mut position = Record::new(Kind::Operand);
					Value::Number(index as f64).encode(&mut position);
					let receiver = heap
						.get(receiver)
						.unwrap_or_else(|| Record::new(Kind::Operand));
					call_with_arguments(
						heap,
						job,
						resume,
						heap.read(function),
						receiver,
						&[heap.read(value), position],
					)?;
					return Ok(work);
				}
				Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StartTypedArraySet { target, source } => {
			let state = crate::typed_array_set::start(heap, target, source)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepTypedArraySet(state) => {
			use crate::typed_array_set::{self, Step};
			match typed_array_set::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::TypedArraySetValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Done => {
					job.edges[STACK] = native::push_result(
						heap,
						frame,
						job.edges[STACK],
						Value::Undefined,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
				Step::RangeError => raise_runtime(heap, job, RANGE),
			}
		}
		Outcome::StartTypedArrayFill { target, arguments } => {
			let state =
				crate::typed_array_fill::start(heap, target, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepTypedArrayFill(state) => {
			use crate::typed_array_fill::{self, Step};
			match typed_array_fill::step(heap, state) {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::TypedArrayFillValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StartTypedArrayCopyWithin { view, arguments } => {
			let state =
				crate::typed_array_copy_within::start(heap, view, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepTypedArrayCopyWithin(state) => {
			use crate::typed_array_copy_within::{self, Step};
			match typed_array_copy_within::step(heap, state) {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::TypedArrayCopyWithinValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::StartTypedArrayRange {
			target,
			arguments,
			slice,
		} => {
			let state = crate::typed_array_range::start(
				heap, target, arguments, slice,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepTypedArrayRange(state) => {
			use crate::typed_array_range::{self, Step};
			match typed_array_range::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Request(request) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::TypedArrayRangeValue,
						request,
					)?;
					return Ok(work);
				}
				Step::Construct {
					function,
					arguments,
					count,
				} => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::TypedArrayRangeValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					construct_with_arguments(
						heap,
						job,
						resume,
						function,
						&arguments[..count],
					)?;
					return Ok(work);
				}
				Step::Done(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						result,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
				Step::TypeError => raise_runtime(heap, job, TYPE),
			}
		}
		Outcome::FinalizationRegistry(callback) => {
			let prototype = finalizer::prototype(heap)?;
			let id = finalizer::registry(
				heap,
				callback,
				job.edges[CODE],
				prototype,
			)?;
			let operand = object::from_id(heap, id).unwrap();
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], operand);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::FinalizationRegistryPrototype(callback) => {
			heap.require(6)?;
			let raw = native::construction_target(heap, frame);
			let target = object::constructor_reference(heap, raw)
				.or_else(|| object::from_id(heap, raw))
				.unwrap_or_else(|| Record::new(Kind::Operand));
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::FinalizationRegistryConstruct as u8;
			resume.edges[0] = instruction.edges[0];
			resume.edges[2] = callback;
			let resume = heap.allocate(resume)?;
			schedule_named_read(heap, job, resume, target, "prototype")?;
			return Ok(work);
		}
		Outcome::WeakRefConstruct { target, custom } => {
			let next = instruction.edges[0];
			if custom {
				heap.require(6)?;
				let raw = native::construction_target(heap, frame);
				let target_value = object::constructor_reference(heap, raw)
					.or_else(|| object::from_id(heap, raw))
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let mut resume = Record::new(Kind::Instruction);
				resume.data[0] = Op::WeakRefConstruct as u8;
				resume.edges[0] = next;
				resume.edges[2] = target;
				let resume = heap.allocate(resume)?;
				schedule_named_read(
					heap,
					job,
					resume,
					target_value,
					"prototype",
				)?;
			} else {
				let prototype = weak::prototype(heap)?;
				heap.require(3)?;
				let mut resume = Record::new(Kind::Instruction);
				resume.data[0] = Op::WeakRefConstruct as u8;
				resume.data[1] = 1;
				resume.edges[0] = next;
				resume.edges[2] = target;
				resume.edges[3] = task.edges[module::KEPT_OBJECTS];
				resume.edges[4] = prototype;
				job.edges[ACTIVE] = heap.allocate(resume)?;
				job.edges[NATIVE] = Id::NONE;
			}
			return Ok(work);
		}
		Outcome::Register {
			registry,
			target,
			held,
			token,
		} => {
			finalizer::register(heap, registry, target, held, token)?;
			job.edges[STACK] = native::push_result(
				heap,
				frame,
				job.edges[STACK],
				Value::Undefined,
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::Weak {
			target,
			keep,
			construct,
		} => {
			let operand =
				weak::complete(heap, task, target, keep, construct, None)?;
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], operand);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::ConvertBuiltinInput(value, conversion) => {
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::BuiltinInputValue as u8;
			resume.edges[1] = frame;
			request_conversion(heap, job, resume, conversion, value)?;
			return Ok(work);
		}
		Outcome::DateInput { value, construct } => {
			if value.data[0] == intrinsic::SYMBOL {
				raise_runtime(heap, job, TYPE);
				return Ok(work);
			}
			let time = if value.data[0] == intrinsic::TEXT {
				date::parse(heap, value.edges[1])
			} else {
				Value::decode(&value).unwrap().numeric()
			};
			job.edges[STACK] = if construct {
				let value = construct_date(heap, frame, time)?;
				native::push_operand(heap, frame, job.edges[STACK], value)
			} else {
				native::push_result(
					heap,
					frame,
					job.edges[STACK],
					Value::Number(time),
				)
			};
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StartDatePrimitive { receiver, hint } => {
			let cursor = crate::coercion::start_ordinary(heap, receiver, hint)?;
			native::set_builtin_cursor(heap, frame, cursor);
			return Ok(work);
		}
		Outcome::StepDatePrimitive(cursor) => {
			let Some(value) = continue_coercion(heap, job, frame, cursor)?
			else {
				return Ok(work);
			};
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::DateToJson {
			mut receiver,
			cursor,
		} => {
			if cursor == Id::NONE {
				if object::is_nullish(receiver) {
					raise_runtime(heap, job, TYPE);
					return Ok(work);
				}
				let wrapper_slots = object::wrapper_slots(heap, receiver);
				if wrapper_slots != 0
					|| crate::coercion::supports_object(receiver)
				{
					heap.require(2 + wrapper_slots)?;
					if wrapper_slots != 0 {
						receiver = object::wrap(heap, Some(receiver))?;
					}
					let cursor =
						crate::coercion::start(heap, receiver, Hint::Number)?;
					native::set_builtin_cursor(heap, frame, cursor);
					return Ok(work);
				}
			} else {
				let Some(value) = continue_coercion(heap, job, frame, cursor)?
				else {
					return Ok(work);
				};
				if value.data[0] == intrinsic::PRIMITIVE
					&& let Some(Value::Number(number)) = Value::decode(&value)
					&& !number.is_finite()
				{
					job.edges[STACK] = native::push_result(
						heap,
						frame,
						job.edges[STACK],
						Value::Null,
					);
					job.edges[ACTIVE] = instruction.edges[0];
					job.edges[NATIVE] = Id::NONE;
					return Ok(work);
				}
				receiver = crate::coercion::receiver(heap, cursor);
			}
			heap.require(4)?;
			let mut call = Record::new(Kind::Instruction);
			call.data[0] = Op::Call as u8;
			call.edges[0] = instruction.edges[0];
			call.edges[2] = job.edges[CODE];
			let call = heap.allocate(call)?;
			schedule_named_read(heap, job, call, receiver, "toISOString")?;
			return Ok(work);
		}
		Outcome::StartDateSetter {
			backing,
			method,
			arguments,
		} => {
			let state = date::setter::start(heap, backing, method, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepDateSetter(state) => {
			match date::setter::step(heap, state) {
				date::CalendarStep::Number(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::DateSetterValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(heap, job, resume, Op::Positive, value)?;
					return Ok(work);
				}
				date::CalendarStep::Done(time) => {
					job.edges[STACK] = native::push_result(
						heap,
						frame,
						job.edges[STACK],
						Value::Number(time),
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartRegExp {
			operation,
			variant,
			arguments,
			receiver,
			constructing,
		} => {
			let prototype = if operation == intrinsic::Builtin::RegExp {
				script_construction_prototype(heap, frame)?.unwrap_or(Id::NONE)
			} else {
				Id::NONE
			};
			let state = crate::regexp::start(
				heap,
				operation,
				variant,
				arguments,
				receiver,
				constructing,
				prototype,
			)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepRegExp(state) => {
			use crate::regexp::Step;
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::RegExpValue as u8;
			resume.edges[1] = frame;
			resume.edges[2] = state;
			match crate::regexp::step(heap, state)? {
				Step::Pending => return Ok(work),
				Step::Convert(op, value) => {
					request_conversion(heap, job, resume, op, value)?;
					return Ok(work);
				}
				Step::Read(receiver, name) => {
					heap.require(4)?;
					resume.edges[0] = job.edges[ACTIVE];
					let resume = heap.allocate(resume)?;
					schedule_named_read(heap, job, resume, receiver, name)?;
					return Ok(work);
				}
				Step::ReadSymbol(receiver, index) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::RegExpValue,
						crate::apply_arguments::Request::Symbol {
							receiver,
							index,
						},
					)?;
					return Ok(work);
				}
				Step::Write(receiver, name, value) => {
					request_array_like(
						heap,
						job,
						frame,
						state,
						Op::RegExpValue,
						crate::apply_arguments::Request::SetNamed {
							receiver,
							name,
							value,
						},
					)?;
					return Ok(work);
				}
				Step::Call {
					method,
					receiver,
					argument,
				} => {
					call_with_arguments(
						heap,
						job,
						resume,
						method,
						receiver,
						&[argument],
					)?;
					return Ok(work);
				}
				Step::Type => raise_runtime(heap, job, TYPE),
				Step::Syntax => raise_runtime(heap, job, SYNTAX),
				Step::Done(value) => {
					job.edges[STACK] = native::push_operand(
						heap,
						frame,
						job.edges[STACK],
						value,
					);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::StartDateCalendar(arguments) => {
			let state = date::start_calendar(heap, arguments)?;
			native::set_builtin_cursor(heap, frame, state);
			return Ok(work);
		}
		Outcome::StepDateCalendar { state, utc } => {
			match date::calendar(heap, state) {
				date::CalendarStep::Number(value) => {
					let mut resume = Record::new(Kind::Instruction);
					resume.data[0] = Op::DateCalendarValue as u8;
					resume.edges[1] = frame;
					resume.edges[2] = state;
					request_conversion(heap, job, resume, Op::Positive, value)?;
					return Ok(work);
				}
				date::CalendarStep::Done(time) => {
					job.edges[STACK] = if utc {
						native::push_result(
							heap,
							frame,
							job.edges[STACK],
							Value::Number(time),
						)
					} else {
						let value = construct_date(heap, frame, time)?;
						native::push_operand(
							heap,
							frame,
							job.edges[STACK],
							value,
						)
					};
					job.edges[ACTIVE] = instruction.edges[0];
				}
			}
		}
		Outcome::Date { time, method } => {
			let operand = if let Some(method) = method {
				match date::evaluate(heap, time, method)? {
					date::Outcome::Number(value) => {
						let mut operand = Record::new(Kind::Operand);
						value.encode(&mut operand);
						Some(operand)
					}
					date::Outcome::Text(text) => Some(text::operand(text)),
					date::Outcome::Range => None,
				}
			} else {
				Some(construct_date(heap, frame, time)?)
			};
			if let Some(operand) = operand {
				job.edges[STACK] = native::push_operand(
					heap,
					frame,
					job.edges[STACK],
					operand,
				);
				job.edges[ACTIVE] = instruction.edges[0];
			} else {
				raise_runtime(heap, job, RANGE);
			}
		}
		Outcome::Binding(binding) => {
			if op == Op::SetName {
				let cell = heap.read(binding);
				let definition = heap.read(cell.edges[lexical::DEFINITION]);
				if definition.data[0] & lexical::IMPORTED != 0 {
					raise_runtime(heap, job, TYPE);
				} else if cell.data[lexical::INITIALIZED] == 0 {
					raise_runtime(heap, job, REFERENCE);
					job.set_word(4, instruction.word(24));
				} else if definition.data[0] & lexical::CONSTANT != 0 {
					raise_runtime(heap, job, TYPE);
				} else {
					let id = job.edges[STACK];
					let mut value = heap.read(id);
					intrinsic::detach_receiver(&mut value);
					heap.write(id, value);
					lexical::store(heap, binding, cell, value);
					job.edges[ACTIVE] = instruction.edges[0];
				}
			} else {
				if !lexical::materialize_arguments(heap, binding)? {
					native::follow_binding(heap, frame, binding);
					return Ok(work);
				}
				match lexical::read_binding(heap, binding) {
					lexical::BindingRead::Value(operand) => {
						job.edges[STACK] = native::push_operand(
							heap,
							frame,
							job.edges[STACK],
							operand,
						);
						job.edges[ACTIVE] = instruction.edges[0];
					}
					lexical::BindingRead::Indirect(target) => {
						native::follow_binding(heap, frame, target);
						return Ok(work);
					}
					lexical::BindingRead::Uninitialized => {
						raise_runtime(heap, job, REFERENCE);
						job.set_word(4, instruction.word(24));
					}
				}
			}
		}
		Outcome::Resolved(_) if op == Op::SetName => {
			raise_runtime(heap, job, TYPE)
		}
		Outcome::Resolved(operand) => {
			let operand = intrinsic::materialize(heap, operand)?;
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], operand);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::StaticText(value) => {
			let value = text::operand(text::ascii(heap, value)?);
			job.edges[STACK] =
				native::push_operand(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::Return(value) => {
			job.edges[STACK] =
				native::push_result(heap, frame, job.edges[STACK], value);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::Throw(value) => {
			let operand = native::push_operand(heap, frame, Id::NONE, value);
			raise_operand(heap, job, operand, job.edges[STACK]);
			return Ok(work);
		}
		Outcome::UnknownName
			if op == Op::ResolveName
				&& instruction.data[compiler::OPTIONAL_NAME] != 0 =>
		{
			job.edges[STACK] = native::push_result(
				heap,
				frame,
				job.edges[STACK],
				Value::Undefined,
			);
			job.edges[ACTIVE] = instruction.edges[0];
		}
		Outcome::UnknownName => {
			raise_runtime(heap, job, REFERENCE);
			job.set_word(4, instruction.word(24));
		}
		Outcome::UninitializedReceiver => raise_runtime(heap, job, REFERENCE),
		Outcome::NotCallable => raise_runtime(heap, job, TYPE),
		Outcome::Incompatible(id) => {
			stop(job, INCOMPATIBLE);
			job.set_number(8, id.0);
		}
		Outcome::InvalidObject(id) => {
			stop(job, NATIVE_OBJECT);
			job.set_number(8, id.0);
		}
		Outcome::WorkLimit(id) => {
			stop(job, WORK_LIMIT);
			job.set_number(8, id.0);
		}
	}
	job.edges[NATIVE] = Id::NONE;
	Ok(work)
}

fn global_property(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	instruction: Record,
	op: Op,
	owner: Id,
	search: Id,
) -> Result<bool, MemoryError> {
	let name = linking::Name::from_instruction(instruction);
	let existing = match object::search(heap, search, name)? {
		object::Search::Proxy(_) => unreachable!(),
		object::Search::Pending => return Ok(false),
		object::Search::Found(property) => Some(property),
		object::Search::Missing
		| object::Search::ArrayLength(_)
		| object::Search::TypedElement(_, _)
		| object::Search::TypedInvalid(_) => None,
	};
	if let Some(accessor) =
		existing.and_then(|id| object::accessor(heap.read(id)))
	{
		let mut receiver = object::ordinary(owner);
		match op {
			Op::ResolveName => {
				if let Some(getter) =
					object::accessor_method(heap, accessor, false)
				{
					receiver.edges[0] = job.edges[STACK];
					call_getter(
						heap,
						job,
						getter,
						receiver,
						instruction.edges[0],
						false,
					)?;
					return Ok(true);
				}
			}
			Op::SetName => {
				if let Some(setter) =
					object::accessor_method(heap, accessor, true)
				{
					let value = heap.read(job.edges[STACK]);
					receiver.edges[0] = value.edges[0];
					call_setter(
						heap,
						job,
						setter,
						receiver,
						value,
						instruction.edges[0],
					)?;
				} else {
					raise_runtime(heap, job, TYPE);
				}
				return Ok(true);
			}
			_ => {}
		}
	}
	let value = existing.map(|id| object::operand(heap.read(id)));
	let optional =
		op == Op::ResolveName && instruction.data[compiler::OPTIONAL_NAME] != 0;
	if value.is_none() && !optional {
		raise_runtime(heap, job, REFERENCE);
		job.set_word(4, instruction.word(24));
		return Ok(true);
	}
	if op == Op::ResolveName {
		let mut operand = value.unwrap_or_else(|| Record::new(Kind::Operand));
		operand = intrinsic::materialize(heap, operand)?;
		if intrinsic::Builtin::from_operand(operand)
			== Some(intrinsic::Builtin::Eval)
		{
			operand.data[2] = 1;
		}
		job.edges[STACK] =
			native::push_operand(heap, frame, job.edges[STACK], operand);
	} else if let Some(property) = existing {
		if object::attributes(heap.read(property)) & object::WRITABLE == 0 {
			raise_runtime(heap, job, TYPE);
			return Ok(true);
		}
		let mut assigned = heap.read(job.edges[STACK]);
		intrinsic::detach_receiver(&mut assigned);
		heap.write(job.edges[STACK], assigned);
		object::set_property(heap, owner, property, name, assigned)?;
	} else {
		raise_runtime(heap, job, TYPE);
		return Ok(true);
	}
	job.edges[ACTIVE] = instruction.edges[0];
	Ok(true)
}

pub(crate) fn current_scope(heap: &Heap<'_>, job: &Record) -> Id {
	heap.get(job.edges[ACTIVATION])
		.filter(|frame| frame.data[0] != PROMISE_ACTIVATION)
		.map_or(Id::NONE, |frame| frame.edges[lexical::ACT_SCOPE])
}

fn current_receiver(heap: &Heap<'_>, job: &Record) -> Id {
	let Some(activation) = heap.get(job.edges[ACTIVATION]) else {
		return Id::NONE;
	};
	match activation.data[0] {
		SCRIPT_ACTIVATION => native::js_receiver(heap, activation.edges[3]),
		ASYNC_ACTIVATION => activation.edges[0],
		GENERATOR_ACTIVATION => {
			let context = native::active_generator(heap, activation.edges[3]);
			heap.read(context).edges[generator::RECEIVER]
		}
		ASYNC_GENERATOR_ACTIVATION => {
			let context =
				heap.read(activation.edges[0]).edges[async_generator::CONTEXT];
			heap.read(context).edges[generator::RECEIVER]
		}
		_ => Id::NONE,
	}
}

fn current_new_target(heap: &Heap<'_>, job: &Record) -> Id {
	if let Some(activation) = heap.get(job.edges[ACTIVATION])
		&& activation.data[0] == SCRIPT_ACTIVATION
	{
		let target = native::construction_target(heap, activation.edges[3]);
		if target != Id::NONE {
			return target;
		}
	}
	lexical::captured_new_target(heap, current_receiver(heap, job))
}

fn current_method_home(heap: &Heap<'_>, job: &Record) -> Id {
	let captured = lexical::captured_home(heap, current_receiver(heap, job));
	if captured != Id::NONE {
		return captured;
	}
	heap.get(job.edges[ACTIVATION])
		.map_or(Id::NONE, |activation| match activation.data[0] {
			SCRIPT_ACTIVATION => native::method_home(heap, activation.edges[3]),
			ASYNC_ACTIVATION => activation.edges[1],
			_ => Id::NONE,
		})
}

fn capture_receiver(
	heap: &mut Heap<'_>,
	job: &Record,
	remaining_slots: u32,
) -> Result<Id, MemoryError> {
	lexical::capture_receiver(
		heap,
		current_receiver(heap, job),
		current_new_target(heap, job),
		current_method_home(heap, job),
		remaining_slots,
	)
}

fn binding_input(heap: &Heap<'_>, mut top: Id, target_slots: u8) -> Id {
	for _ in 0..target_slots {
		top = heap.read(top).edges[0];
	}
	top
}

fn current_arguments(heap: &Heap<'_>, job: &Record) -> Id {
	heap.get(job.edges[ACTIVATION])
		.map_or(Id::NONE, |activation| match activation.data[0] {
			ASYNC_ACTIVATION => activation.edges[3],
			GENERATOR_ACTIVATION => {
				let context =
					native::active_generator(heap, activation.edges[3]);
				heap.read(context).edges[generator::ARGUMENTS]
			}
			ASYNC_GENERATOR_ACTIVATION => {
				let context = heap.read(activation.edges[0]).edges
					[async_generator::CONTEXT];
				heap.read(context).edges[generator::ARGUMENTS]
			}
			_ => native::js_arguments(heap, activation.edges[3]),
		})
}

pub(crate) fn module_scope(heap: &Heap<'_>, job: &Record) -> Id {
	let code = heap.read(job.edges[CODE]);
	heap.get(code.edges[1])
		.map_or(Id::NONE, |instruction| instruction.edges[3])
}

fn start_async_call(
	heap: &mut Heap<'_>,
	caller: &Record,
	graph: &mut Record,
	frame: Id,
	code: Id,
	scope: Id,
) -> Result<(), MemoryError> {
	heap.require(4)?;
	let promise = heap.allocate(Record::new(Kind::Promise))?;
	let mut activation = Record::new(Kind::Activation);
	activation.data[0] = ASYNC_ACTIVATION;
	activation.edges[0] = native::js_receiver(heap, frame);
	activation.edges[1] = native::method_home(heap, frame);
	activation.edges[3] = native::js_arguments(heap, frame);
	activation.edges[lexical::ACT_SCOPE] = scope;
	let mut job = Record::new(Kind::Evaluation);
	job.data[0] = RUN;
	job.data[ASYNC_JOB] = 1;
	job.edges[CODE] = caller.edges[CODE];
	job.edges[ACTIVE] = code;
	job.edges[ACTIVATION] = heap.allocate(activation)?;
	let job = heap.allocate(job)?;
	module::activate_async(heap, graph, job, promise)?;
	native::deliver(heap, frame, Ok(promise::operand(promise)));
	Ok(())
}

fn start_promise_executor(
	heap: &mut Heap<'_>,
	job: &mut Record,
	callback: Record,
	owner: Id,
	prototype: Option<Id>,
) -> Result<(), MemoryError> {
	let function_prototype = object::function_prototype_intrinsic(heap)?;
	heap.require(10)?;
	let target =
		install_promise_call(heap, job, owner, 2, Op::PromiseExecutorResult)?;
	if let Some(prototype) = prototype {
		object::set_prototype(heap, target, prototype);
	}
	let resolver = promise::resolver(heap, target)?;
	let [mut resolve, mut reject] =
		promise::resolving_functions(heap, resolver, function_prototype)?;
	resolve.edges[0] = heap.allocate(promise_callback(callback))?;
	reject.edges[0] = heap.allocate(resolve)?;
	job.edges[STACK] = heap.allocate(reject)?;
	Ok(())
}

fn promise_callback(mut callback: Record) -> Record {
	callback.edges[0] = Id::NONE;
	callback.edges[2] = Id::NONE;
	callback.data[2] = 0;
	callback
}

fn install_promise_call(
	heap: &mut Heap<'_>,
	job: &mut Record,
	owner: Id,
	stack_arguments: u32,
	completion: Op,
) -> Result<Id, MemoryError> {
	let target = heap.allocate(Record::new(Kind::Promise))?;
	let mut activation = Record::new(Kind::Activation);
	activation.data[0] = PROMISE_ACTIVATION;
	activation.edges = [
		job.edges[ACTIVATION],
		job.edges[STACK],
		job.edges[ACTIVE],
		job.edges[NATIVE],
		target,
	];
	job.edges[ACTIVATION] = heap.allocate(activation)?;
	let mut end = Record::new(Kind::Instruction);
	end.data[0] = completion as u8;
	let mut call = Record::new(Kind::Instruction);
	call.data[0] = Op::Call as u8;
	call.set_word(20, stack_arguments);
	call.edges[0] = heap.allocate(end)?;
	call.edges[2] = owner;
	job.edges[ACTIVE] = heap.allocate(call)?;
	job.edges[NATIVE] = Id::NONE;
	Ok(target)
}

fn scope_step(
	heap: &mut Heap<'_>,
	job: &mut Record,
	instruction: Record,
	op: Op,
) -> Result<(), MemoryError> {
	let setup = job.edges[NATIVE];
	let argument = instruction.edges[1];
	match op {
		Op::OpenScope
			if argument == Id::NONE && instruction.edges[2] == Id::NONE => {}
		Op::OpenScope if setup == Id::NONE => {
			let args = current_arguments(heap, job);
			job.edges[NATIVE] = lexical::prepare_scope(
				heap,
				argument,
				current_scope(heap, job),
				args,
			)?;
			return Ok(());
		}
		Op::CloneLoopScope if setup == Id::NONE => {
			job.edges[NATIVE] =
				lexical::prepare_clone(heap, current_scope(heap, job))?;
			return Ok(());
		}
		Op::OpenScope | Op::CloneLoopScope => {
			let scope = if op == Op::CloneLoopScope {
				lexical::clone_step(heap, setup)?
			} else {
				lexical::scope_step(heap, setup)?
			};
			let Some(scope) = scope else {
				return Ok(());
			};
			let frame_id = job.edges[ACTIVATION];
			let mut frame = heap
				.get(frame_id)
				.unwrap_or_else(|| Record::new(Kind::Activation));
			frame.edges[lexical::ACT_SCOPE] = scope;
			if frame_id == Id::NONE {
				job.edges[ACTIVATION] = heap.allocate(frame)?;
			} else {
				heap.write(frame_id, frame);
			}
			if op == Op::CloneLoopScope {
				let id = job.edges[STACK];
				let mut handler = heap.read(id);
				handler.edges[2] = scope;
				heap.write(id, handler);
			}
		}
		Op::CloseScope => {
			if heap.read(argument).edges[1] != Id::NONE {
				let frame_id = job.edges[ACTIVATION];
				let mut frame = heap.read(frame_id);
				let scope = heap.read(frame.edges[lexical::ACT_SCOPE]);
				frame.edges[lexical::ACT_SCOPE] =
					scope.edges[lexical::PARENT_SCOPE];
				heap.write(frame_id, frame);
			}
		}
		Op::BindParameter
			if heap.read(argument).data[0] & lexical::PARAMETER == 0 => {}
		Op::Initialize | Op::BindParameter if setup == Id::NONE => {
			job.edges[NATIVE] = lexical::prepare_initialization(
				heap,
				current_scope(heap, job),
				argument,
			)?;
			return Ok(());
		}
		Op::Initialize => {
			let value = heap.read(job.edges[STACK]);
			if !lexical::initialize_step(heap, setup, value) {
				return Ok(());
			}
			job.edges[STACK] = value.edges[0];
		}
		Op::BindParameter => {
			let skip = instruction.edges[2];
			let Some(use_default) =
				lexical::bind_parameter_step(heap, setup, skip != Id::NONE)
			else {
				return Ok(());
			};
			if skip != Id::NONE && !use_default {
				job.edges[NATIVE] = Id::NONE;
				job.edges[ACTIVE] = skip;
				return Ok(());
			}
		}
		_ => unreachable!(),
	}
	job.edges[ACTIVE] = instruction.edges[0];
	job.edges[NATIVE] = Id::NONE;
	Ok(())
}

fn stop(job: &mut Record, phase: u8) {
	job.data[0] = phase;
	job.edges[ACTIVE] = Id::NONE;
	job.edges[STACK] = Id::NONE;
	job.edges[ACTIVATION] = Id::NONE;
	job.edges[NATIVE] = Id::NONE;
}

fn running_generator(heap: &Heap<'_>, job: &Record) -> Option<Id> {
	let activation = heap.get(job.edges[ACTIVATION])?;
	(activation.data[0] == GENERATOR_ACTIVATION)
		.then(|| native::active_generator(heap, activation.edges[3]))
}

fn running_async_generator(heap: &Heap<'_>, job: &Record) -> Option<Id> {
	let activation = heap.get(job.edges[ACTIVATION])?;
	(activation.data[0] == ASYNC_GENERATOR_ACTIVATION)
		.then_some(activation.edges[0])
}

fn suspend_generator(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
	stack: Id,
	result: Record,
) {
	let generator = running_generator(heap, job).unwrap();
	save_generator(heap, job, generator, next, stack);
	return_from_call(heap, job, Ok(result));
}

fn save_generator(
	heap: &mut Heap<'_>,
	job: &Record,
	generator: Id,
	next: Id,
	stack: Id,
) {
	let mut context = heap.read(generator);
	context.data[0] = generator::YIELDED;
	context.edges[generator::INSTRUCTION] = next;
	context.edges[generator::STACK] = stack;
	context.edges[generator::SCOPE] = current_scope(heap, job);
	heap.write(generator, context);
}

fn next_async_generator_request(
	heap: &mut Heap<'_>,
	job: &mut Record,
	generator: Id,
	dispatch: Id,
) {
	async_generator::dequeue(heap, generator);
	stop(job, RUN);
	job.data[EXCEPTION] = 0;
	job.edges[ACTIVE] = dispatch;
}

fn async_iterator_result(
	heap: &mut Heap<'_>,
	value: Record,
	done: bool,
) -> Result<Id, MemoryError> {
	heap.require(6)?;
	let result = crate::iterator_object::result(heap, value, done)?;
	heap.allocate(result)
}

fn resolve_async_iterator_result(
	heap: &Heap<'_>,
	job: &mut Record,
	state: Record,
	value: Id,
) {
	stop(job, RUN);
	job.data[EXCEPTION] = 0;
	job.edges[ACTIVE] =
		heap.read(state.edges[async_generator::DISPATCH]).edges[0];
	job.edges[STACK] = value;
}

fn yield_async_generator(
	heap: &mut Heap<'_>,
	job: &mut Record,
	generator: Id,
	instruction: Id,
	stack: Id,
	value: Record,
) -> Result<(), MemoryError> {
	let result = async_iterator_result(heap, value, false)?;
	let state = heap.read(generator);
	let context = state.edges[async_generator::CONTEXT];
	save_generator(heap, job, context, instruction, stack);
	resolve_async_iterator_result(heap, job, state, result);
	Ok(())
}

fn resolve_async_generator(
	heap: &mut Heap<'_>,
	job: &mut Record,
	generator: Id,
) -> Result<(), MemoryError> {
	let state = heap.read(generator);
	let request = async_generator::request(heap, state).unwrap();
	let result = heap.read(job.edges[STACK]);
	let progress = thenable::resolve(
		heap,
		request.promise,
		result,
		&mut job.edges[NATIVE],
	)?;
	let lookup = job.edges[NATIVE];
	if drive_thenable(heap, job, lookup, lookup, progress)?.is_some() {
		next_async_generator_request(
			heap,
			job,
			generator,
			state.edges[async_generator::DISPATCH],
		);
	}
	Ok(())
}

fn complete_async_generator(
	heap: &mut Heap<'_>,
	job: &mut Record,
	generator: Id,
) -> Result<(), MemoryError> {
	let state = heap.read(generator);
	let request = async_generator::request(heap, state).unwrap();
	if completed(*job) {
		let value = heap
			.get(job.edges[NATIVE])
			.unwrap_or_else(|| Record::new(Kind::Operand));
		let result = async_iterator_result(heap, value, true)?;
		resolve_async_iterator_result(heap, job, state, result);
	} else {
		reject_job_result(heap, request.promise, *job);
		next_async_generator_request(
			heap,
			job,
			generator,
			state.edges[async_generator::DISPATCH],
		);
	}
	generator::end(heap, state.edges[async_generator::CONTEXT]);
	Ok(())
}

fn continue_async_generator(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	job: &mut Record,
	task: Record,
) -> Result<(), MemoryError> {
	use generator::Resume;
	let generator_id = task.edges[module::TASK_IMPORT];
	let state = heap.read(generator_id);
	let Some(request) = async_generator::request(heap, state) else {
		async_generator::idle(heap, generator_id);
		stop(job, COMPLETE);
		module::resume_async_caller(heap, graph, task);
		return Ok(());
	};
	let context = state.edges[async_generator::CONTEXT];
	let mut suspended = heap.read(context);
	let phase = suspended.data[0];
	let value = heap.read(request.argument);
	if phase == generator::COMPLETE
		|| (phase == generator::START
			&& !matches!(request.resume, Resume::Next))
	{
		match request.resume {
			Resume::Next => {
				let result = async_iterator_result(
					heap,
					Record::new(Kind::Operand),
					true,
				)?;
				resolve_async_iterator_result(heap, job, state, result);
				return Ok(());
			}
			Resume::Throw => {
				promise::settle_value(heap, request.promise, value, true);
			}
			Resume::Return => {
				await_generator_return(heap, job, value)?;
				generator::end(heap, context);
				return Ok(());
			}
		}
		generator::end(heap, context);
		next_async_generator_request(
			heap,
			job,
			generator_id,
			state.edges[async_generator::DISPATCH],
		);
		return Ok(());
	}
	let delegate = suspended.edges[generator::STACK];
	let delegating = phase == generator::YIELDED
		&& heap
			.get(delegate)
			.is_some_and(|state| state.kind == Kind::GeneratorDelegation);
	let slots = if delegating && matches!(request.resume, Resume::Return) {
		6
	} else if phase == generator::START {
		1
	} else {
		4
	};
	heap.require(slots)?;
	let mut activation = Record::new(Kind::Activation);
	activation.data[0] = ASYNC_GENERATOR_ACTIVATION;
	activation.edges[0] = generator_id;
	activation.edges[lexical::ACT_SCOPE] = suspended.edges[generator::SCOPE];
	job.edges[ACTIVATION] = heap.allocate(activation)?;
	job.edges[ACTIVE] = suspended.edges[generator::INSTRUCTION];
	job.edges[STACK] = suspended.edges[generator::STACK];
	suspended.data[0] = generator::RUNNING;
	suspended.edges[..3].fill(Id::NONE);
	heap.write(context, suspended);
	if delegating {
		if matches!(request.resume, Resume::Return) {
			await_delegated_return(heap, job, delegate, value)?;
		} else {
			crate::generator_delegation::resume(
				heap,
				delegate,
				request.resume,
				request.argument,
			);
		}
	} else if phase == generator::YIELDED {
		match request.resume {
			Resume::Next => {
				let mut operand = value;
				operand.edges[0] = job.edges[STACK];
				job.edges[STACK] = heap.allocate(operand)?;
			}
			Resume::Throw => {
				raise_operand(heap, job, request.argument, job.edges[STACK]);
			}
			Resume::Return => await_generator_return(heap, job, value)?,
		}
	}
	Ok(())
}

fn await_generator_return(
	heap: &mut Heap<'_>,
	job: &mut Record,
	value: Record,
) -> Result<(), MemoryError> {
	let mut instruction = Record::new(Kind::Instruction);
	instruction.data[0] = Op::Return as u8;
	request_conversion(heap, job, instruction, Op::Await, value)
}

fn await_delegated_return(
	heap: &mut Heap<'_>,
	job: &mut Record,
	delegate: Id,
	value: Record,
) -> Result<(), MemoryError> {
	let mut rejected = Record::new(Kind::Instruction);
	rejected.data[0] = Op::YieldDelegateResume as u8;
	rejected.data[1] = generator::Resume::Throw as u8;
	rejected.edges[0] = job.edges[ACTIVE];
	rejected.edges[2] = delegate;
	let mut handler = Record::new(Kind::Handler);
	handler.data[0] = CATCH_HANDLER;
	handler.edges[0] = delegate;
	handler.edges[1] = heap.allocate(rejected)?;
	handler.edges[2] = current_scope(heap, job);
	job.edges[STACK] = heap.allocate(handler)?;
	let mut resume = rejected;
	resume.data[1] = generator::Resume::Return as u8;
	request_conversion(heap, job, resume, Op::Await, value)
}

fn resume_generator(
	heap: &mut Heap<'_>,
	job: &mut Record,
	frame: Id,
	context: Id,
	resume: generator::Resume,
	mut value: Record,
) -> Result<(), MemoryError> {
	let mut suspended = heap.read(context);
	let yielded = suspended.data[0] == generator::YIELDED;
	heap.require(1 + u32::from(yielded))?;
	let mut activation = Record::new(Kind::Activation);
	activation.data[0] = GENERATOR_ACTIVATION;
	activation.edges[0] = job.edges[ACTIVATION];
	activation.edges[1] = job.edges[STACK];
	activation.edges[2] = job.edges[ACTIVE];
	activation.edges[3] = frame;
	activation.edges[lexical::ACT_SCOPE] = suspended.edges[generator::SCOPE];
	job.edges[ACTIVATION] = heap.allocate(activation)?;
	job.edges[ACTIVE] = suspended.edges[generator::INSTRUCTION];
	job.edges[STACK] = suspended.edges[generator::STACK];
	job.edges[NATIVE] = Id::NONE;
	suspended.data[0] = generator::RUNNING;
	suspended.edges[..3].fill(Id::NONE);
	heap.write(context, suspended);
	if yielded {
		let stack = job.edges[STACK];
		let delegation = heap
			.get(stack)
			.is_some_and(|record| record.kind == Kind::GeneratorDelegation);
		intrinsic::detach_receiver(&mut value);
		value.edges[0] =
			if !delegation && matches!(resume, generator::Resume::Next) {
				stack
			} else {
				Id::NONE
			};
		let value = heap.allocate(value)?;
		if delegation {
			crate::generator_delegation::resume(heap, stack, resume, value);
			return Ok(());
		}
		match resume {
			generator::Resume::Next => job.edges[STACK] = value,
			generator::Resume::Return => {
				job.data[0] = UNWIND;
				job.edges[NATIVE] = value;
				job.data[EXCEPTION] = RETURN_COMPLETION;
			}
			generator::Resume::Throw => {
				raise_operand(heap, job, value, job.edges[STACK]);
			}
		}
	}
	Ok(())
}

fn delegate_yield(
	heap: &mut Heap<'_>,
	job: &mut Record,
	next: Id,
) -> Result<(), MemoryError> {
	use crate::generator_delegation::{self, Step};
	use crate::iterator_protocol::{Mode, Step as IteratorStep};
	let id = job.edges[STACK];
	let state = heap.read(id);
	let asynchronous = running_async_generator(heap, job);
	if state.kind != Kind::GeneratorDelegation {
		job.edges[STACK] =
			generator_delegation::start(heap, id, asynchronous.is_some())?;
		return Ok(());
	}
	match generator_delegation::step(heap, state) {
		Step::Acquire(protocol) => {
			if let Some(action) = drive_iterator_protocol(
				heap,
				job,
				protocol,
				Id::NONE,
				Mode::Acquire,
			)? {
				match action {
					IteratorStep::Ready => {
						generator_delegation::acquired(heap, id)
					}
					IteratorStep::Invalid => raise_runtime(heap, job, TYPE),
					_ => unreachable!(),
				}
			}
		}
		Step::Request(request) => {
			let mut resume = delegate_resume_instruction(id);
			resume.edges[0] = job.edges[ACTIVE];
			let guarded = generator_delegation::guard_script_action(state);
			heap.require(4 + u32::from(guarded))?;
			if guarded {
				install_iterator_handler(heap, job, ASYNC_FROM_SYNC_HANDLER)?;
				resume.data[1] = 1;
			}
			let resume = heap.allocate(resume)?;
			schedule_array_like_request(heap, job, resume, request)?;
		}
		Step::Call {
			receiver,
			method,
			argument,
		} => {
			let mut resume = delegate_resume_instruction(id);
			if generator_delegation::guard_script_action(state) {
				heap.require(6)?;
				install_iterator_handler(heap, job, ASYNC_FROM_SYNC_HANDLER)?;
				resume.data[1] = 1;
			}
			call_with_arguments(
				heap,
				job,
				resume,
				method,
				receiver,
				&[argument],
			)?;
		}
		Step::Yield(result) => {
			if let Some(generator) = asynchronous {
				yield_async_generator(
					heap,
					job,
					generator,
					job.edges[ACTIVE],
					id,
					result,
				)?;
				generator_delegation::suspend(heap, id);
			} else {
				generator_delegation::suspend(heap, id);
				suspend_generator(heap, job, job.edges[ACTIVE], id, result);
			}
		}
		Step::Await {
			mut value,
			wrap,
			close,
		} => {
			let mut resume = delegate_resume_instruction(id);
			heap.require(
				3 + u32::from(close.is_some()) + 5 * u32::from(wrap.is_some()),
			)?;
			if let Some(done) = wrap {
				value = crate::iterator_object::result(heap, value, done)?;
			}
			if let Some(protocol) = close {
				install_iterator_handler(heap, job, BINDING_ITERATOR_HANDLER)?;
				generator_delegation::prepare_close_guard(
					heap, state, protocol,
				);
				resume.data[1] = 1;
			}
			request_conversion(heap, job, resume, Op::Await, value)?;
		}
		Step::Close(protocol) => {
			if drive_iterator_protocol(
				heap,
				job,
				protocol,
				Id::NONE,
				Mode::Read,
			)?
			.is_some()
			{
				raise_delegation_type_error(heap, job, state)?;
			}
		}
		Step::Done {
			value,
			returning: true,
		} => {
			begin_return(heap, job, value, state.edges[0])?;
		}
		Step::Done {
			value,
			returning: false,
		} => {
			let mut operand = heap.read(value);
			operand.edges[0] = state.edges[0];
			heap.write(value, operand);
			job.edges[STACK] = value;
			job.edges[ACTIVE] = next;
		}
		Step::TypeError => raise_delegation_type_error(heap, job, state)?,
	}
	Ok(())
}

fn delegate_resume_instruction(state: Id) -> Record {
	let mut resume = Record::new(Kind::Instruction);
	resume.data[0] = Op::YieldDelegateResult as u8;
	resume.edges[2] = state;
	resume
}

fn raise_delegation_type_error(
	heap: &mut Heap<'_>,
	job: &mut Record,
	state: Record,
) -> Result<(), MemoryError> {
	if crate::generator_delegation::defer_type_error(state) {
		let mut rejected = *job;
		raise_runtime(heap, &mut rejected, TYPE);
		await_rejected_completion(heap, &mut rejected, job.edges[STACK])?;
		*job = rejected;
	} else {
		raise_runtime(heap, job, TYPE);
	}
	Ok(())
}

fn return_from_call(
	heap: &mut Heap<'_>,
	job: &mut Record,
	result: Result<Record, Record>,
) {
	let activation_id = job.edges[ACTIVATION];
	if let Some(activation) = heap
		.get(activation_id)
		.filter(|activation| activation.data[0] != 0)
	{
		job.data[0] = RUN;
		job.edges[ACTIVATION] = activation.edges[0];
		job.edges[STACK] = activation.edges[1];
		job.edges[ACTIVE] = activation.edges[2];
		job.edges[NATIVE] = activation.edges[3];
		if activation.data[0] == PROMISE_ACTIVATION {
			let target = activation.edges[4];
			if let Err(error) = result
				&& !promise::already_resolved(heap, target)
			{
				promise::settle_value(heap, target, error, true);
			}
			job.edges[STACK] = native::push_operand(
				heap,
				activation.edges[3],
				job.edges[STACK],
				promise::operand(target),
			);
			job.edges[ACTIVE] = heap.read(activation.edges[2]).edges[0];
			job.edges[NATIVE] = Id::NONE;
		} else {
			native::deliver(heap, activation.edges[3], result);
			if activation.data[0] == GENERATOR_ACTIVATION {
				heap.write(activation_id, Record::new(Kind::Activation));
			}
		}
	} else {
		unreachable!();
	}
}

fn execute(
	heap: &mut Heap<'_>,
	job: &mut Record,
	task: &mut Record,
	instruction: Record,
	op: Op,
) -> Result<(), MemoryError> {
	let mut next = instruction.edges[0];

	match op {
		Op::Nop | Op::OptionalEnd => {}
		Op::WeakRefConstruct => {
			let instruction_id = job.edges[ACTIVE];
			let mut instruction = instruction;
			if instruction.data[1] == 0 {
				let top = heap.read(job.edges[STACK]);
				let rest = top.edges[0];
				let prototype = if crate::coercion::is_primitive(top) {
					weak::prototype(heap)?
				} else if let Some(prototype) = object::operand_id(top) {
					prototype
				} else {
					weak::prototype(heap)?
				};
				instruction.edges[3] = task.edges[module::KEPT_OBJECTS];
				instruction.edges[4] = prototype;
				instruction.data[1] = 1;
				job.edges[STACK] = rest;
				heap.write(instruction_id, instruction);
				return Ok(());
			}
			let target = instruction.edges[2];
			let prototype = instruction.edges[4];
			let cursor = instruction.edges[3];
			let mut keep = true;
			if cursor != Id::NONE {
				let entry = heap.read(cursor);
				if entry.edges[1] == target {
					keep = false;
				} else {
					instruction.edges[3] = entry.edges[0];
					heap.write(instruction_id, instruction);
					return Ok(());
				}
			}
			let rest = job.edges[STACK];
			heap.require(2 + u32::from(keep))?;
			let mut operand = weak::complete(
				heap,
				task,
				target,
				keep,
				true,
				Some(prototype),
			)?;
			operand.edges[0] = rest;
			job.edges[STACK] = heap.allocate(operand)?;
			job.edges[ACTIVE] = instruction.edges[0];
			return Ok(());
		}
		Op::FinalizationRegistryConstruct => {
			let top = heap.read(job.edges[STACK]);
			let rest = top.edges[0];
			let prototype = if crate::coercion::is_primitive(top) {
				finalizer::prototype(heap)?
			} else if let Some(prototype) = object::operand_id(top) {
				prototype
			} else {
				finalizer::prototype(heap)?
			};
			let callback = heap.read(instruction.edges[2]);
			let missing = u32::from(heap.cleanup() == Id::NONE);
			heap.require(3 + missing)?;
			let id = finalizer::registry(
				heap,
				callback,
				job.edges[CODE],
				prototype,
			)?;
			let mut result = object::from_id(heap, id).unwrap();
			result.edges[0] = rest;
			job.edges[STACK] = heap.allocate(result)?;
			job.edges[ACTIVE] = instruction.edges[0];
			return Ok(());
		}
		Op::AccessorResult => {
			let id = job.edges[STACK];
			let mut value = heap.read(id);
			let receiver = heap.read(instruction.edges[1]);
			let tail = value.edges[0];
			attach_receiver(heap, &mut value, receiver)?;
			value.edges[0] = tail;
			heap.write(id, value);
		}
		Op::DescriptorField => {
			use crate::property_definition;
			let value = heap.read(job.edges[STACK]);
			let definition = instruction.edges[2];
			if instruction.data[1] != 0 {
				if truthy(heap, &value) {
					let field =
						property_definition::pending_field(heap, definition);
					let mut resume = instruction;
					resume.data[1] = 0;
					return request_descriptor_field(
						heap,
						job,
						resume,
						value.edges[0],
						field,
						false,
					);
				}
				property_definition::skip_field(heap, definition);
			} else if !property_definition::receive_field(
				heap, definition, value,
			)? {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayLengthValue => {
			let value = heap.read(job.edges[STACK]);
			let number = Value::decode(&value).unwrap().numeric();
			array_length::receive_number(heap, instruction.edges[2], number);
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::TypedArrayDefinitionValue => {
			let value = heap.read(job.edges[STACK]);
			crate::property_definition::receive_element(
				heap,
				instruction.edges[2],
				value,
			);
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayIteratorValue => {
			let value = heap.read(job.edges[STACK]);
			let guard = heap.read(value.edges[0]);
			let result = crate::iterator_object::finish_getter(
				heap,
				guard.edges[1],
				instruction.number(8),
				value,
			)?;
			job.edges[STACK] = native::push_operand(
				heap,
				instruction.edges[1],
				guard.edges[0],
				result,
			);
		}
		Op::ArrayIteratorLength => {
			use crate::iterator_object::{self, LengthStep};
			let value = heap.read(job.edges[STACK]);
			let guard = heap.read(value.edges[0]);
			let number = Value::decode(&value).unwrap().numeric();
			match iterator_object::receive_length(heap, guard.edges[1], number)?
			{
				LengthStep::Result(result) => {
					job.edges[STACK] = native::push_operand(
						heap,
						instruction.edges[1],
						guard.edges[0],
						result,
					);
				}
				LengthStep::Read { receiver, index } => {
					heap.require(4)?;
					let mut resume = instruction;
					resume.data[0] = Op::ArrayIteratorValue as u8;
					resume.set_number(8, index);
					let resume = heap.allocate(resume)?;
					job.edges[STACK] = value.edges[0];
					schedule_array_like_request(
						heap,
						job,
						resume,
						crate::apply_arguments::Request::Element {
							receiver,
							index,
						},
					)?;
					return Ok(());
				}
			}
		}
		Op::ArrayPopContinue => {
			use crate::array_pop::{self, Step};
			match array_pop::step(heap, job.edges[STACK], instruction)? {
				Step::Run(running) => {
					job.edges[STACK] = running.stack;
					job.edges[ACTIVE] = running.instruction;
					return Ok(());
				}
				Step::Done { stack, value } => {
					job.edges[STACK] = native::push_operand(
						heap,
						instruction.edges[1],
						stack,
						value,
					);
				}
			}
		}
		Op::ArrayLikeValue => {
			let value = job.edges[STACK];
			job.edges[STACK] = heap.read(value).edges[0];
			crate::apply_arguments::receive(heap, instruction.edges[2], value);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayJoinString => {
			let value = heap.read(job.edges[STACK]);
			crate::array_join::receive_string(
				heap,
				instruction.edges[2],
				value.edges[1],
			);
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayJoinMethod => {
			use crate::array_join;
			let cursor = instruction.edges[2];
			let mut state = heap.read(cursor);
			if state.data[0] == array_join::GET_LOCALE {
				let mut method = heap.read(job.edges[STACK]);
				if !intrinsic::callable(method) {
					raise_runtime(heap, job, TYPE);
					return Ok(());
				}
				let receiver = heap.read(state.edges[4]);
				let mut pending = *job;
				pending.edges[STACK] = method.edges[0];
				intrinsic::detach_receiver(&mut method);
				call_with_arguments_to(
					heap,
					&mut pending,
					instruction,
					method,
					receiver,
					&[],
				)?;
				state.data[0] = array_join::CALL_LOCALE;
				heap.write(cursor, state);
				*job = pending;
			} else {
				let mut resume = instruction;
				resume.data[0] = Op::ArrayJoinString as u8;
				convert_top_and_resume(heap, job, resume, Op::ToString)?;
			}
			return Ok(());
		}
		Op::ArrayTraversalResult => {
			job.edges[STACK] = crate::array_traversal::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayFlattenValue => {
			job.edges[STACK] = crate::array_flatten::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayConcatValue => {
			job.edges[STACK] = crate::array_concat::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::TypedArrayInputValue => {
			job.edges[STACK] = crate::typed_array_input::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::TypedArraySetValue => {
			job.edges[STACK] = crate::typed_array_set::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::TypedArrayFillValue => {
			job.edges[STACK] = crate::typed_array_fill::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::TypedArrayRangeValue => {
			job.edges[STACK] = crate::typed_array_range::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::TypedArrayCopyWithinValue => {
			job.edges[STACK] = crate::typed_array_copy_within::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::TypedArrayOfValue => {
			job.edges[STACK] = crate::typed_array_of::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::TypedArrayFromValue => {
			job.edges[STACK] = crate::typed_array_from::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::TypedArrayWriteValue => {
			return typed_index_value(heap, job, instruction);
		}
		Op::StringIndexValue => {
			let result = heap.read(job.edges[STACK]);
			crate::string_index::receive(heap, instruction.edges[2], result);
			job.edges[STACK] = result.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::BuiltinInputValue => {
			let slot = job.edges[STACK];
			let mut value = heap.read(slot);
			job.edges[STACK] = value.edges[0];
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			let frame = instruction.edges[1];
			native::set_builtin_cursor(heap, frame, slot);
			job.edges[NATIVE] = frame;
		}
		Op::ParseIntRadix => {
			let value = heap.read(job.edges[STACK]);
			let number = Value::decode(&value).unwrap().numeric();
			let radix = truncated_modulo(number, 32) as i32;
			let conversion = syntax::start_numeric_prefix(
				heap,
				instruction.edges[2],
				Some(radix),
			)?;
			let frame = instruction.edges[1];
			native::set_builtin_cursor(heap, frame, conversion);
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = frame;
		}
		Op::IteratorLimitValue => {
			let value = heap.read(job.edges[STACK]);
			let number = Value::decode(&value).unwrap().numeric();
			let limit = crate::coercion::integer_or_infinity(number);
			if number.is_nan() || limit < 0.0 {
				raise_runtime(heap, job, RANGE);
				return Ok(());
			}
			let method =
				crate::iterator_helper::Method::decode(instruction.data[1])
					.unwrap();
			let protocol = instruction.edges[2];
			let state = crate::iterator_helper::start_limited(
				heap, method, protocol, limit,
			)?;
			let handler = heap.read(value.edges[0]);
			job.edges[STACK] = heap.read(handler.edges[0]).edges[0];
			let frame = instruction.edges[1];
			native::set_builtin_cursor(heap, frame, state);
			job.edges[NATIVE] = frame;
		}
		Op::IteratorHelperValue => {
			let stack = crate::iterator_helper::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			)?;
			if let Some(stack) = stack {
				job.edges[STACK] = stack;
				job.edges[NATIVE] = instruction.edges[1];
			} else {
				raise_runtime(heap, job, TYPE);
			}
		}
		Op::IteratorConsumerValue => {
			job.edges[STACK] = crate::iterator_consumer::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::GroupByKey => {
			use crate::collection::group_by;
			let slot = job.edges[STACK];
			let state = instruction.edges[2];
			if instruction.data[1] == 0 && group_by::property_keys(heap, state)
			{
				let mut resume = instruction;
				resume.data[1] = 1;
				return convert_top_and_resume(
					heap,
					job,
					resume,
					Op::ToPropertyKey,
				);
			}
			let guard = heap.read(slot).edges[0];
			let iterator = group_by::receive(heap, state, slot)?;
			job.edges[STACK] = guard;
			leave_iterator_body(heap, job, iterator);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayBuildValue => {
			job.edges[STACK] = crate::array_build::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayMutationValue => {
			job.edges[STACK] = crate::array_mutation::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayPushValue => {
			job.edges[STACK] = crate::array_push::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArrayReorderValue => {
			job.edges[STACK] = crate::array_reorder::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ArraySortValue => {
			job.edges[STACK] = crate::array_sort::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::SetOperationValue => {
			use crate::collection::set_operation::{self, Error};
			let state = instruction.edges[2];
			if instruction.data[1] == 0
				&& set_operation::reading_size(heap, state)
			{
				let mut resume = instruction;
				resume.data[1] = 1;
				return convert_top_and_resume(heap, job, resume, Op::Positive);
			}
			match set_operation::receive(heap, state, job.edges[STACK]) {
				Ok(stack) => {
					job.edges[STACK] = stack;
					job.edges[NATIVE] = instruction.edges[1];
				}
				Err(error) => {
					raise_runtime(
						heap,
						job,
						match error {
							Error::Type => TYPE,
							Error::Range => RANGE,
						},
					);
					return Ok(());
				}
			}
		}
		Op::JsonReviveValue => {
			job.edges[STACK] = crate::json_revive::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::JsonStringifyValue => {
			job.edges[STACK] = crate::json_stringify::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::DateSetterValue => {
			job.edges[STACK] = date::setter::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::DateCalendarValue => {
			let number = heap.read(job.edges[STACK]);
			date::calendar_value(
				heap,
				instruction.edges[2],
				Value::decode(&number).unwrap().numeric(),
			);
			job.edges[STACK] = number.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::CollectionForEachValue => {
			job.edges[STACK] = heap.read(job.edges[STACK]).edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::CollectionInputValue => {
			let (rest, called) = crate::collection_input::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[STACK] = if called {
				let iteration = heap.read(rest).edges[0];
				heap.read(iteration).edges[0]
			} else {
				rest
			};
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::StringSplitValue => {
			job.edges[STACK] = crate::string_split::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::StringSearchValue => {
			let result = heap.read(job.edges[STACK]);
			crate::string_search::receive(heap, instruction.edges[2], result);
			job.edges[STACK] = result.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::StringReplaceValue => {
			job.edges[STACK] = crate::string_replace::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::RegExpReplaceValue => {
			job.edges[STACK] = crate::regexp::replace::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::RegExpDerivedValue => {
			job.edges[STACK] = crate::regexp::derived::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ErrorStringValue => {
			job.edges[STACK] = error::string::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ErrorInitValue => {
			job.edges[STACK] = error::init::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::PromiseSpeciesValue => {
			job.edges[STACK] = promise::species::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::PromiseStaticValue => {
			job.edges[STACK] = promise::statics::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::PromiseCombinatorValue => {
			let (stack, body) = crate::combinator::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[STACK] = stack;
			if let Some(iterator) = body {
				leave_iterator_body(heap, job, iterator);
			}
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::PromiseElementValue => {
			job.edges[STACK] = heap.read(job.edges[STACK]).edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::StringUnicodeValue => {
			let result = heap.read(job.edges[STACK]);
			crate::string_unicode::receive(
				heap,
				instruction.edges[2],
				result.edges[1],
			);
			job.edges[STACK] = result.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::StringNormalizeValue => {
			let result = heap.read(job.edges[STACK]);
			crate::string_normalize::receive(
				heap,
				instruction.edges[2],
				result.edges[1],
			);
			job.edges[STACK] = result.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::StringCompareValue => {
			let result = heap.read(job.edges[STACK]);
			crate::string_compare::receive(
				heap,
				instruction.edges[2],
				result.edges[1],
			);
			job.edges[STACK] = result.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::StringAssemblyValue => {
			let result = heap.read(job.edges[STACK]);
			crate::string_assembly::receive(heap, instruction.edges[2], result);
			job.edges[STACK] = result.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::DataViewValue => {
			let result = heap.read(job.edges[STACK]);
			crate::data_view::receive(heap, instruction.edges[2], result);
			job.edges[STACK] = result.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::RegExpValue => {
			let top = job.edges[STACK];
			crate::regexp::receive(heap, instruction.edges[2], top);
			job.edges[STACK] = heap.read(top).edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::StringCodeUnitValue => {
			let value = heap.read(job.edges[STACK]);
			if !crate::string_code_units::receive(
				heap,
				instruction.edges[2],
				value,
			)? {
				raise_runtime(heap, job, RANGE);
				return Ok(());
			}
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::BufferMaximumValue => {
			let frame = instruction.edges[1];
			job.edges[STACK] =
				native::receive_buffer_maximum(heap, frame, job.edges[STACK]);
			job.edges[NATIVE] = frame;
		}
		Op::BufferSliceValue => {
			job.edges[STACK] = crate::buffer_slice::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::StringRawValue => {
			job.edges[STACK] = crate::string_raw::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::IteratorWrappedReturn => {
			let slot = job.edges[STACK];
			let method = heap.read(slot);
			let receiver = heap.read(method.edges[0]);
			if object::is_nullish(method) {
				let mut result = crate::iterator_object::result(
					heap,
					Record::new(Kind::Operand),
					true,
				)?;
				result.edges[0] = receiver.edges[0];
				heap.write(slot, result);
			} else {
				call_getter(heap, job, method, receiver, next, false)?;
				return Ok(());
			}
		}
		Op::ArrayToStringMethod => {
			let method = heap.read(job.edges[STACK]);
			let receiver = heap.read(method.edges[0]);
			let callable = if intrinsic::callable(method) {
				method
			} else {
				intrinsic::callable_value(intrinsic::Builtin::ObjectToString)
			};
			call_getter(heap, job, callable, receiver, next, false)?;
			return Ok(());
		}
		Op::ObjectToLocaleStringMethod => {
			let method = heap.read(job.edges[STACK]);
			let receiver = heap.read(method.edges[0]);
			if !intrinsic::callable(method) {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			call_getter(heap, job, method, receiver, next, false)?;
			return Ok(());
		}
		Op::BulkDescriptorValue => {
			let value = heap.read(job.edges[STACK]);
			if !crate::bulk_definitions::receive(
				heap,
				instruction.edges[2],
				value,
			)? {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::SpreadObject => {
			let source = job.edges[STACK];
			let target = heap.read(source).edges[0];
			let state = job.edges[NATIVE];
			if state == Id::NONE {
				job.edges[NATIVE] =
					crate::object_assign::start_copy(heap, target, source)?;
				return Ok(());
			}
			if drive_object_assignment(heap, job, state, state)?.is_none() {
				return Ok(());
			}
			job.edges[STACK] = target;
			job.edges[NATIVE] = Id::NONE;
		}
		Op::AssignPropertyResult => {
			job.edges[STACK] = crate::object_assign::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
				instruction.data[1] != 0,
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ProxyIntegrityResult => {
			job.edges[STACK] = crate::proxy_integrity::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::CoercionResult => {
			job.edges[STACK] = crate::coercion::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
				instruction.data[1] != 0,
			);
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::BindResult => {
			let value = heap.read(job.edges[STACK]);
			job.edges[STACK] = value.edges[0];
			let frame = instruction.edges[1];
			native::receive_bind(heap, frame, value)?;
			job.edges[NATIVE] = frame;
		}
		Op::ImportSpecifierValue => {
			let mut value = heap.read(job.edges[STACK]);
			let guard = heap.read(value.edges[0]);
			let slot = guard.edges[2];
			value.edges[0] = heap.read(slot).edges[0];
			heap.write(slot, value);
			job.edges[STACK] = guard.edges[0];
		}
		Op::ImportWithValue => {
			let value = heap.read(job.edges[STACK]);
			let state = instruction.edges[2];
			import_options::receive_with(heap, state, value)?;
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = state;
		}
		Op::OwnValueResult => {
			let value = heap.read(job.edges[STACK]);
			if !crate::own_values::receive(heap, instruction.edges[2], value)? {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ObjectTagResult => {
			let value = heap.read(job.edges[STACK]);
			crate::object_tag::receive(heap, instruction.edges[2], value)?;
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::IteratorProtocolResult => {
			let stack = crate::iterator_protocol::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
				instruction.data[1] != 0,
			);
			job.edges[STACK] = if instruction.data[2] == 0 {
				stack
			} else {
				heap.read(stack).edges[0]
			};
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::YieldDelegateResult => {
			let outer = crate::generator_delegation::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[STACK] = if instruction.data[1] == 0 {
				outer
			} else {
				heap.read(outer).edges[0]
			};
		}
		Op::YieldDelegateResume => {
			let slot = job.edges[STACK];
			let mut value = heap.read(slot);
			let state = instruction.edges[2];
			value.edges[0] = Id::NONE;
			intrinsic::detach_receiver(&mut value);
			heap.write(slot, value);
			let resume =
				generator::Resume::decode(instruction.data[1]).unwrap();
			crate::generator_delegation::resume(heap, state, resume, slot);
			job.edges[STACK] = state;
		}
		Op::GeneratedArgument => {
			let value = heap.read(job.edges[STACK]);
			generated::receive_argument(heap, instruction.edges[2], value);
			job.edges[STACK] = value.edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::ThenableGetterResult => {
			let slot = job.edges[STACK];
			let handler = heap.read(heap.read(slot).edges[0]);
			thenable::receive(heap, handler.edges[3], slot);
			job.edges[STACK] = handler.edges[0];
			job.edges[NATIVE] = handler.edges[2];
		}
		Op::PromiseInvokeThen => {
			let second = heap.get(instruction.edges[2]);
			heap.require(2 + u32::from(second.is_some()))?;
			let mut first = heap.read(instruction.edges[1]);
			first.edges[0] = job.edges[STACK];
			let mut stack = heap.allocate(first)?;
			let mut count = 1;
			if let Some(mut second) = second {
				second.edges[0] = stack;
				stack = heap.allocate(second)?;
				count = 2;
			}
			install_accessor_call(heap, job, stack, next, count)?;
			return Ok(());
		}
		Op::PromiseFinallyCallbackResult => {
			heap.require(5)?;
			let value = heap.read(job.edges[STACK]);
			let mut resume = Record::new(Kind::Instruction);
			resume.data[0] = Op::PromiseFinallyResolved as u8;
			resume.data[1] = instruction.data[1];
			resume.edges[0] = next;
			resume.edges[2] = instruction.edges[2];
			let constructor =
				promise::finally::constructor(heap, instruction.edges[1]);
			job.edges[STACK] = value.edges[0];
			call_with_arguments_to(
				heap,
				job,
				resume,
				intrinsic::callable_value(intrinsic::Builtin::PromiseResolve),
				constructor,
				&[value],
			)?;
			return Ok(());
		}
		Op::PromiseFinallyResolved => {
			let promise = heap.read(job.edges[STACK]);
			let thunk = promise::finally::thunk(
				heap,
				instruction.edges[2],
				instruction.data[1] != 0,
			)?;
			job.edges[STACK] = promise.edges[0];
			invoke_promise_then(heap, job, next, promise, thunk, None)?;
			return Ok(());
		}
		Op::ProxyExtensibilityTrap => {
			let trap = heap.read(job.edges[STACK]);
			let mut target = heap.read(instruction.edges[2]);
			let mut resume = instruction;
			resume.data[0] = Op::ProxyExtensibilityResult as u8;
			if object::is_nullish(trap) {
				heap.require(5)?;
				let method =
					crate::proxy::Extensibility::decode(instruction.data[1])
						.unwrap();
				resume.data[2] = 1;
				job.edges[STACK] = trap.edges[0];
				call_with_arguments_to(
					heap,
					job,
					resume,
					intrinsic::callable_value(method.reflect()),
					Record::new(Kind::Operand),
					&[target],
				)?;
			} else {
				heap.require(3)?;
				let resume = heap.allocate(resume)?;
				target.edges[0] = job.edges[STACK];
				let stack = heap.allocate(target)?;
				install_accessor_call(heap, job, stack, resume, 1)?;
			}
			return Ok(());
		}
		Op::ProxyExtensibilityResult => {
			let method =
				crate::proxy::Extensibility::decode(instruction.data[1])
					.unwrap();
			let result = heap.read(job.edges[STACK]);
			let success = truthy(heap, &result);
			if instruction.data[2] != 0 || !method.checking() && !success {
				finish_proxy_extensibility(
					heap,
					job,
					instruction,
					method,
					success,
				);
			} else {
				heap.require(5)?;
				let target = heap.read(instruction.edges[2]);
				let mut resume = instruction;
				resume.data[0] = Op::ProxyExtensibilityInvariant as u8;
				resume.data[2] = u8::from(method.checking() && success);
				resume.edges[2] = Id::NONE;
				job.edges[STACK] = result.edges[0];
				call_with_arguments_to(
					heap,
					job,
					resume,
					intrinsic::callable_value(
						intrinsic::Builtin::ReflectIsExtensible,
					),
					Record::new(Kind::Operand),
					&[target],
				)?;
			}
			return Ok(());
		}
		Op::ProxyExtensibilityInvariant => {
			let method =
				crate::proxy::Extensibility::decode(instruction.data[1])
					.unwrap();
			let actual = truthy(heap, &heap.read(job.edges[STACK]));
			let expected = instruction.data[2] != 0;
			if actual == expected {
				finish_proxy_extensibility(
					heap,
					job,
					instruction,
					method,
					!method.checking() || expected,
				);
			} else {
				raise_runtime(heap, job, TYPE);
			}
			return Ok(());
		}
		Op::ProxySet => return proxy_set_step(heap, job, instruction),
		Op::ProxyKeys => return proxy_keys_step(heap, job, instruction),
		Op::ProxyDefine => return proxy_define_step(heap, job, instruction),
		Op::ProxyDescriptor => {
			return proxy_descriptor_step(heap, job, instruction);
		}
		Op::ProxyPropertyTest => {
			return proxy_property_test(heap, job, instruction);
		}
		Op::ProxyPrototypeTrap => {
			use crate::proxy::prototype::{self, Operation};
			let state = instruction.edges[2];
			let operation = prototype::operation(heap, state);
			let trap = heap.read(job.edges[STACK]);
			let target = prototype::target(heap, state);
			let parent = prototype::parent(heap, state);
			let args = [target, parent.unwrap_or(Record::new(Kind::Operand))];
			let count = 1 + usize::from(operation != Operation::Get);
			let mut resume = instruction;
			if object::is_nullish(trap) {
				heap.require(4 + count as u32)?;
				resume.data[0] = Op::ProxyPrototypeForwarded as u8;
				job.edges[STACK] = trap.edges[0];
				call_with_arguments_to(
					heap,
					job,
					resume,
					intrinsic::callable_value(operation.fallback()),
					Record::new(Kind::Operand),
					&args[..count],
				)?;
			} else {
				heap.require(2 + count as u32)?;
				resume.data[0] = Op::ProxyPrototypeTrapResult as u8;
				let resume = heap.allocate(resume)?;
				let mut stack = job.edges[STACK];
				for mut argument in args[..count].iter().copied() {
					argument.edges[0] = stack;
					stack = heap.allocate(argument)?;
				}
				install_accessor_call(heap, job, stack, resume, count as u32)?;
			}
			return Ok(());
		}
		Op::ProxyPrototypeTrapResult => {
			use crate::proxy::prototype::{self, Operation};
			let slot = job.edges[STACK];
			let value = heap.read(slot);
			let state = instruction.edges[2];
			let get = prototype::operation(heap, state) == Operation::Get;
			if get && !prototype::valid_value(value) {
				raise_runtime(heap, job, TYPE);
			} else if !get && !truthy(heap, &value) {
				finish_proxy_prototype(heap, job, instruction, false);
			} else {
				heap.require(5)?;
				if get {
					prototype::save_prototype(heap, state, slot);
				}
				check_proxy_target_prototype(
					heap,
					job,
					instruction,
					value.edges[0],
					Op::ProxyPrototypeExtensible,
					intrinsic::Builtin::ReflectIsExtensible,
				)?;
			}
			return Ok(());
		}
		Op::ProxyPrototypeExtensible => {
			let value = heap.read(job.edges[STACK]);
			if truthy(heap, &value) {
				finish_proxy_prototype(heap, job, instruction, true);
			} else {
				heap.require(5)?;
				check_proxy_target_prototype(
					heap,
					job,
					instruction,
					value.edges[0],
					Op::ProxyPrototypeInvariant,
					intrinsic::Builtin::ReflectGetPrototypeOf,
				)?;
			}
			return Ok(());
		}
		Op::ProxyPrototypeInvariant => {
			let actual = heap.read(job.edges[STACK]);
			let expected =
				crate::proxy::prototype::parent(heap, instruction.edges[2])
					.unwrap();
			if equal(&actual, &expected) {
				finish_proxy_prototype(heap, job, instruction, true);
			} else {
				raise_runtime(heap, job, TYPE);
			}
			return Ok(());
		}
		Op::ProxyPrototypeWalk => {
			let slot = job.edges[STACK];
			let current = heap.read(slot);
			let requested = instruction.edges[1];
			if crate::class::is_null(current) {
				write_scalar(
					heap,
					slot,
					current.edges[0],
					Value::Boolean(false),
				);
			} else if object::operand_id(current) == Some(requested) {
				write_scalar(
					heap,
					slot,
					current.edges[0],
					Value::Boolean(true),
				);
			} else {
				start_proxy_prototype_walk(
					heap,
					job,
					next,
					requested,
					current,
					current.edges[0],
				)?;
				return Ok(());
			}
		}
		Op::ProxyPrototypeForwarded => {
			use crate::proxy::prototype::{self, Operation};
			if prototype::operation(heap, instruction.edges[2])
				== Operation::ObjectSet
			{
				let success = truthy(heap, &heap.read(job.edges[STACK]));
				finish_proxy_prototype(heap, job, instruction, success);
				return Ok(());
			}
		}
		Op::ProxyCallTrap => {
			let trap = heap.read(job.edges[STACK]);
			let state = instruction.edges[2];
			if object::is_nullish(trap) {
				let frame = instruction.edges[1];
				let (target, receiver, arguments) =
					crate::proxy::call::forward(heap, state);
				let mut stack = trap.edges[0];
				native::forward_proxy_call(
					heap, frame, &mut stack, target, receiver, arguments,
				)?;
				job.edges[STACK] = stack;
				job.edges[ACTIVE] = next;
				job.edges[NATIVE] = frame;
			} else if intrinsic::callable(trap) {
				heap.require(2)?;
				crate::proxy::call::begin_arguments(heap, state)?;
				let mut resume = instruction;
				resume.data[0] = Op::ProxyCallArguments as u8;
				job.edges[ACTIVE] = heap.allocate(resume)?;
			} else {
				raise_runtime(heap, job, TYPE);
			}
			return Ok(());
		}
		Op::ProxyCallArguments => {
			if let Some(arguments) =
				crate::proxy::call::arguments_step(heap, instruction.edges[2])?
			{
				let mut continuation = heap.read(next).edges[0];
				let construct = instruction.data[1] != 0;
				heap.require(4 + u32::from(construct))?;
				if construct {
					let mut result = Record::new(Kind::Instruction);
					result.data[0] = Op::ProxyCallResult as u8;
					result.edges[0] = continuation;
					continuation = heap.allocate(result)?;
				}
				let mut stack = job.edges[STACK];
				for mut argument in arguments {
					argument.edges[0] = stack;
					stack = heap.allocate(argument)?;
				}
				install_accessor_call(heap, job, stack, continuation, 3)?;
			}
			return Ok(());
		}
		Op::ProxyCallResult => {
			if crate::coercion::is_primitive(heap.read(job.edges[STACK])) {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
		}
		Op::ProxyConstructionPrototype => {
			let frame = instruction.edges[1];
			let prototype = heap.read(job.edges[STACK]);
			if crate::coercion::is_primitive(prototype) {
				let cursor = if instruction.edges[2] == Id::NONE {
					native::construction_target(heap, frame)
				} else {
					instruction.edges[2]
				};
				let constructor =
					object::constructor_reference(heap, cursor).unwrap();
				let parent = if constructor.data[0] == intrinsic::PROXY {
					let Some((target, _)) =
						crate::proxy::parts(heap, constructor)
					else {
						raise_runtime(heap, job, TYPE);
						return Ok(());
					};
					target
				} else if intrinsic::is_bound(constructor) {
					crate::bound::target(heap.read(constructor.edges[1]))
				} else {
					Id::NONE
				};
				if parent != Id::NONE {
					let mut resume = instruction;
					resume.edges[2] = parent;
					job.edges[ACTIVE] = heap.allocate(resume)?;
					return Ok(());
				}
			}
			if instruction.data[1] != 0 {
				native::create_script_receiver_with_prototype(
					heap, frame, prototype,
				)?;
				job.edges[STACK] = prototype.edges[0];
				job.edges[ACTIVE] = next;
				job.edges[NATIVE] = frame;
			} else {
				let instance =
					native::receiver_with_prototype(heap, prototype)?;
				job.edges[STACK] = native::push_operand(
					heap,
					frame,
					prototype.edges[0],
					instance,
				);
				job.edges[ACTIVE] = heap.read(next).edges[0];
			}
			return Ok(());
		}
		Op::ProxyGetTrap => {
			let trap = heap.read(job.edges[STACK]);
			let mut resume = instruction;
			let arguments =
				crate::proxy::get::arguments(heap, instruction.edges[2]);
			if object::is_nullish(trap) {
				heap.require(7)?;
				resume.data[0] = Op::ProxyGetFinish as u8;
				job.edges[STACK] = trap.edges[0];
				call_with_arguments_to(
					heap,
					job,
					resume,
					intrinsic::callable_value(intrinsic::Builtin::ReflectGet),
					Record::new(Kind::Operand),
					&arguments,
				)?;
			} else {
				heap.require(5)?;
				resume.data[0] = Op::ProxyGetTrapResult as u8;
				let resume = heap.allocate(resume)?;
				let mut stack = job.edges[STACK];
				for mut argument in arguments {
					argument.edges[0] = stack;
					stack = heap.allocate(argument)?;
				}
				install_accessor_call(heap, job, stack, resume, 3)?;
			}
			return Ok(());
		}
		Op::ProxyGetTrapResult => {
			heap.require(6)?;
			let state = instruction.edges[2];
			let slot = job.edges[STACK];
			job.edges[STACK] = heap.read(slot).edges[0];
			crate::proxy::get::receive(heap, state, slot);
			let arguments = crate::proxy::get::arguments(heap, state);
			let mut resume = instruction;
			resume.data[0] = Op::ProxyGetDescriptor as u8;
			call_with_arguments_to(
				heap,
				job,
				resume,
				intrinsic::callable_value(
					intrinsic::Builtin::ReflectGetOwnPropertyDescriptor,
				),
				Record::new(Kind::Operand),
				&arguments[..2],
			)?;
			return Ok(());
		}
		Op::ProxyGetDescriptor => {
			use crate::proxy::get::{self, Invariant};
			let descriptor = heap.read(job.edges[STACK]);
			let result = get::result(heap, instruction.edges[2]);
			match get::invariant(heap, descriptor) {
				Invariant::None => {
					finish_proxy_get(heap, job, instruction, result)?
				}
				Invariant::MissingGetter => {
					if result.data[0] == intrinsic::PRIMITIVE
						&& Value::decode(&result) == Some(Value::Undefined)
					{
						finish_proxy_get(heap, job, instruction, result)?;
					} else {
						raise_runtime(heap, job, TYPE);
					}
				}
				Invariant::FixedData(value) => {
					heap.require(6)?;
					job.edges[STACK] = descriptor.edges[0];
					let mut resume = instruction;
					resume.data[0] = Op::ProxyGetCompare as u8;
					call_with_arguments_to(
						heap,
						job,
						resume,
						intrinsic::callable_value(intrinsic::Builtin::ObjectIs),
						Record::new(Kind::Operand),
						&[value, result],
					)?;
				}
			}
			return Ok(());
		}
		Op::ProxyGetCompare => {
			if truthy(heap, &heap.read(job.edges[STACK])) {
				let result =
					crate::proxy::get::result(heap, instruction.edges[2]);
				finish_proxy_get(heap, job, instruction, result)?;
			} else {
				raise_runtime(heap, job, TYPE);
			}
			return Ok(());
		}
		Op::ProxyGetFinish => {
			let result = heap.read(job.edges[STACK]);
			finish_proxy_get(heap, job, instruction, result)?;
			return Ok(());
		}
		Op::FinishAsyncThenable => {
			stop(job, COMPLETE);
			job.edges[STACK] = instruction.edges[2];
			return Ok(());
		}
		Op::ToBigInt => {
			let slot = job.edges[STACK];
			let input = heap.read(slot);
			let Some(value) = convert_bigint(
				heap,
				job,
				None,
				input,
				job.edges[NATIVE],
				false,
			)?
			else {
				return Ok(());
			};
			let mut value = crate::bigint::operand(value);
			value.edges[0] = input.edges[0];
			heap.write(slot, value);
			job.edges[NATIVE] = Id::NONE;
		}
		Op::ToPropertyKey => {
			let slot = job.edges[STACK];
			let key = heap.read(slot);
			if coerce_property_operand(heap, job, slot, key)? {
				return Ok(());
			}
			if !matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL)
				&& !rewrite_property_key(heap, slot, key)?
			{
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
		}
		Op::ToDatePrimitive => {
			let slot = job.edges[STACK];
			let input = heap.read(slot);
			if coerce_object_operand(heap, job, slot, input, Hint::Default)? {
				return Ok(());
			}
			if !crate::coercion::is_primitive(input) {
				let mut primitive = text::operand(text::ascii(
					heap,
					intrinsic::object_tag(heap, input),
				)?);
				primitive.edges[0] = input.edges[0];
				heap.write(slot, primitive);
			}
		}
		Op::ToString => {
			let top = job.edges[STACK];
			let input = heap.read(top);
			if coerce_property_operand(heap, job, top, input)? {
				return Ok(());
			}
			if input.data[0] == intrinsic::SYMBOL {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			let text = if let Some(text) = text::primitive_text(heap, input)? {
				text
			} else {
				text::ascii(heap, intrinsic::object_tag(heap, input))?
			};
			let mut value = text::operand(text);
			value.edges[0] = input.edges[0];
			heap.write(top, value);
			job.edges[NATIVE] = Id::NONE;
		}
		Op::PushCompletion => {
			heap.require(1)?;
			let rest = job.edges[STACK];
			let record = if instruction.data[1] != 0 {
				completion_undefined(rest)
			} else {
				completion_empty(rest)
			};
			job.edges[STACK] = heap.allocate(record)?;
		}
		Op::SetCompletionUndefined => {
			if let Some(slot) = nearest_completion(heap, job.edges[STACK]) {
				write_completion_undefined(heap, slot);
			}
		}
		Op::MergeCompletion => {
			let top = job.edges[STACK];
			if let Some(record) = heap
				.get(top)
				.filter(|record| record.kind == Kind::Completion)
			{
				let rest = record.edges[0];
				if record.data[0] != COMPLETION_EMPTY
					&& let Some(outer) = nearest_completion(heap, rest)
					&& let Some(value) = completion_operand(record)
				{
					write_completion(heap, outer, value);
				}
				job.edges[STACK] = rest;
			}
		}
		Op::PopCompletion => {
			let top = job.edges[STACK];
			if heap
				.get(top)
				.is_some_and(|record| record.kind == Kind::Completion)
			{
				job.edges[STACK] = heap.read(top).edges[0];
			}
		}
		Op::EnterHandler
		| Op::EnterFinally
		| Op::EnterLoop
		| Op::EnterLabel => {
			let mut handler = Record::new(Kind::Handler);
			handler.data[0] = match op {
				Op::EnterFinally => FINALLY_HANDLER,
				Op::EnterLoop => LOOP_HANDLER,
				Op::EnterLabel => LABEL_HANDLER,
				_ => CATCH_HANDLER,
			};
			handler.edges[0] = job.edges[STACK];
			handler.edges[1] = instruction.edges[1];
			handler.edges[2] = current_scope(heap, job);
			if op != Op::EnterLabel {
				handler.edges[3] = instruction.edges[2];
			}
			if matches!(op, Op::EnterLoop | Op::EnterLabel) {
				handler.edges[4] = job.edges[ACTIVE];
			}
			job.edges[STACK] = heap.allocate(handler)?;
		}
		Op::LeaveHandler | Op::LeaveLoop => {
			job.edges[STACK] = heap.read(job.edges[STACK]).edges[0]
		}
		Op::EnterSwitch => {
			let selector = job.edges[STACK];
			let mut handler = Record::new(Kind::Handler);
			handler.data[0] = SWITCH_HANDLER;
			handler.edges[0] = heap.read(selector).edges[0];
			handler.edges[1] = instruction.edges[1];
			handler.edges[2] = current_scope(heap, job);
			handler.edges[SWITCH_SELECTOR] = selector;
			job.edges[STACK] = heap.allocate(handler)?;
		}
		Op::BeginSwitchCase => {
			let handler_id = job.edges[STACK];
			let handler = heap.read(handler_id);
			if handler.data[SWITCH_MATCHED] != 0 {
				next = instruction.edges[1];
			} else {
				let mut selector = heap.read(handler.edges[SWITCH_SELECTOR]);
				selector.edges[0] = handler_id;
				job.edges[STACK] = heap.allocate(selector)?;
			}
		}
		Op::MatchSwitchCase => {
			let result = heap.read(job.edges[STACK]);
			let handler_id = result.edges[0];
			let mut handler = heap.read(handler_id);
			if Value::decode(&result) == Some(Value::Boolean(true)) {
				handler.data[SWITCH_MATCHED] = 1;
				heap.write(handler_id, handler);
			} else {
				next = instruction.edges[1];
			}
			job.edges[STACK] = handler_id;
		}
		Op::SwitchDefault => {
			let handler_id = job.edges[STACK];
			let mut handler = heap.read(handler_id);
			if handler.data[SWITCH_MATCHED] == 0 {
				handler.edges[SWITCH_DEFAULT_BODY] = next;
				heap.write(handler_id, handler);
				next = instruction.edges[1];
			}
		}
		Op::FinishSwitch => {
			let handler_id = job.edges[STACK];
			let mut handler = heap.read(handler_id);
			if handler.data[SWITCH_MATCHED] == 0
				&& handler.edges[SWITCH_DEFAULT_BODY] != Id::NONE
			{
				next = handler.edges[SWITCH_DEFAULT_BODY];
				handler.data[SWITCH_MATCHED] = 1;
				heap.write(handler_id, handler);
			} else {
				job.edges[STACK] = handler.edges[0];
			}
		}
		Op::StartIteration | Op::StartBindingIteration => {
			use crate::iterator_protocol::{Mode, Step};
			let binding = op == Op::StartBindingIteration;
			let input = job.edges[STACK];
			let source = heap.read(input);
			let iterator = if instruction.data[compiler::ENUMERATE_KEYS] != 0 {
				crate::for_in::start(heap, job.edges[STACK])?
			} else {
				let state = job.edges[NATIVE];
				if state == Id::NONE {
					job.edges[NATIVE] =
						if instruction.data[compiler::ASYNC_ITERATION] != 0 {
							crate::iterator_protocol::start_async(heap, input)?
						} else {
							crate::iterator_protocol::start(heap, input)?
						};
					return Ok(());
				}
				match drive_iterator_protocol(
					heap,
					job,
					state,
					state,
					Mode::Acquire,
				)? {
					None => return Ok(()),
					Some(Step::Invalid) => {
						raise_runtime(heap, job, TYPE);
						return Ok(());
					}
					Some(Step::Ready) => {
						heap.require(1 + u32::from(binding))?;
						let iterator = crate::iteration::attach_protocol(
							heap,
							state,
							source.edges[0],
						)?;
						job.edges[NATIVE] = Id::NONE;
						if binding {
							crate::iterator_protocol::enter_body(heap, state);
							let mut handler = Record::new(Kind::Handler);
							handler.data[0] = BINDING_ITERATOR_HANDLER;
							handler.edges[0] = iterator;
							handler.edges[2] = current_scope(heap, job);
							heap.allocate(handler)?
						} else {
							iterator
						}
					}
					_ => unreachable!(),
				}
			};
			job.edges[STACK] = iterator;
		}
		Op::NextIteration | Op::NextBindingValue | Op::SkipBindingValue => {
			use crate::iterator_protocol::{self, Mode, Step};
			let mode = if op == Op::SkipBindingValue {
				Mode::Skip
			} else {
				Mode::Read
			};
			let top = job.edges[STACK];
			let handler = if op == Op::NextBindingValue {
				binding_input(
					heap,
					top,
					instruction.data[compiler::BINDING_TARGET_SLOTS],
				)
			} else {
				top
			};
			let iterator = heap.read(handler).edges[0];
			if let Some(state) = crate::iteration::protocol(heap.read(iterator))
			{
				iterator_protocol::leave_body(heap, state);
				match drive_iterator_protocol(heap, job, state, Id::NONE, mode)?
				{
					None => return Ok(()),
					Some(Step::Done) if op == Op::NextBindingValue => {
						let mut value = Record::new(Kind::Operand);
						value.edges[0] = top;
						job.edges[STACK] = heap.allocate(value)?;
					}
					Some(Step::Done) if op == Op::SkipBindingValue => {}
					Some(Step::Done) => next = instruction.edges[1],
					Some(Step::Skipped) => {
						iterator_protocol::take_element(heap, state, true);
					}
					Some(Step::Value) => {
						let slot =
							iterator_protocol::take_element(heap, state, true);
						let mut value = heap.read(slot);
						value.edges[0] = top;
						heap.write(slot, value);
						job.edges[STACK] = slot;
					}
					Some(Step::Invalid) => {
						raise_runtime(heap, job, TYPE);
						return Ok(());
					}
					_ => unreachable!(),
				}
			} else {
				match crate::iteration::step(heap, iterator, handler)? {
					crate::iteration::Step::Pending => return Ok(()),
					crate::iteration::Step::Done => next = instruction.edges[1],
					crate::iteration::Step::Uninitialized => {
						raise_runtime(heap, job, REFERENCE);
						return Ok(());
					}
					crate::iteration::Step::Value(value) => {
						job.edges[STACK] = value
					}
					crate::iteration::Step::Proxy(request) => {
						use crate::for_in::{Read, Request};
						use intrinsic::Builtin;
						let empty = Record::new(Kind::Operand);
						let (read, method, args) = match request {
							Request::Keys(owner) => (
								Read::Keys,
								Builtin::ObjectGetOwnPropertyNames,
								[owner, empty],
							),
							Request::Descriptor(owner, key) => (
								Read::Descriptor,
								Builtin::ReflectGetOwnPropertyDescriptor,
								[owner, key],
							),
							Request::Prototype(owner) => (
								Read::Prototype,
								Builtin::ReflectGetPrototypeOf,
								[owner, empty],
							),
						};
						let count =
							1 + usize::from(matches!(read, Read::Descriptor));
						let mut resume = Record::new(Kind::Instruction);
						resume.data[0] = Op::ForInProxyResult as u8;
						resume.data[1] = read as u8;
						resume.edges[0] = job.edges[ACTIVE];
						resume.edges[1] = iterator;
						request_proxy_builtin(
							heap,
							job,
							resume,
							top,
							method,
							&args[..count],
						)?;
						return Ok(());
					}
					crate::iteration::Step::ReadGetter { .. }
					| crate::iteration::Step::ReadProxyValue { .. } => unreachable!(),
				}
			}
		}
		Op::ForInProxyResult => {
			let slot = job.edges[STACK];
			let rest = heap.read(slot).edges[0];
			let read =
				crate::for_in::Read::decode(instruction.data[1]).unwrap();
			crate::for_in::receive(heap, instruction.edges[1], slot, read);
			job.edges[STACK] = rest;
		}
		Op::TakeBindingRest => {
			let top = job.edges[STACK];
			let handler = binding_input(
				heap,
				top,
				instruction.data[compiler::BINDING_TARGET_SLOTS],
			);
			let frame = job.edges[NATIVE];
			if frame == Id::NONE {
				let iterator = heap.read(heap.read(handler).edges[0]);
				let state = crate::iteration::protocol(iterator).unwrap();
				job.edges[NATIVE] = array::start_rest(heap, state)?;
				return Ok(());
			}
			let Some(array) = collect_iterator_values(heap, job, frame, frame)?
			else {
				return Ok(());
			};
			let mut value = object::from_id(heap, array).unwrap();
			value.edges[0] = top;
			job.edges[STACK] = heap.allocate(value)?;
			job.edges[NATIVE] = Id::NONE;
		}
		Op::EndBindingIteration => {
			let stack = job.edges[STACK];
			let mut handler = heap.read(stack);
			let iterator = heap.read(handler.edges[0]);
			let state = crate::iteration::protocol(iterator).unwrap();
			if crate::iterator_protocol::closeable(heap, state) {
				heap.require(2)?;
				handler.edges[1] = next;
				heap.write(stack, handler);
				begin_iterator_close(
					heap,
					job,
					stack,
					handler,
					state,
					BINDING_COMPLETE,
				)?;
				return Ok(());
			}
			job.edges[STACK] = iterator.edges[0];
		}
		Op::CloseIteration => {
			use crate::iterator_protocol::{Mode, Step};
			match drive_iterator_protocol(
				heap,
				job,
				instruction.edges[2],
				Id::NONE,
				Mode::Read,
			)? {
				None => {}
				Some(Step::Done) => {
					let cleanup = heap.read(job.edges[STACK]);
					if cleanup.data[HANDLER_RESULT] == BINDING_COMPLETE {
						let binding = heap.read(cleanup.edges[0]);
						job.edges[STACK] = heap.read(binding.edges[0]).edges[0];
						job.edges[ACTIVE] = binding.edges[1];
					} else {
						resume_iterator_close(heap, job, cleanup)?;
					}
				}
				Some(Step::Invalid) => raise_runtime(heap, job, TYPE),
				_ => unreachable!(),
			}
			return Ok(());
		}
		Op::BreakLoop | Op::ContinueLoop => {
			heap.require(1)?;
			let value = nearest_completion(heap, job.edges[STACK])
				.and_then(|slot| completion_operand(heap.read(slot)));
			let branch = branch_record(instruction.edges[1], value);
			job.data[0] = UNWIND;
			job.edges[NATIVE] = heap.allocate(branch)?;
			job.data[EXCEPTION] = if op == Op::BreakLoop {
				BREAK_COMPLETION
			} else {
				CONTINUE_COMPLETION
			};
			return Ok(());
		}
		Op::BeginFinally => {
			let mut handler = heap.read(job.edges[STACK]);
			handler.data[0] = FINALLY_COMPLETION;
			heap.write(job.edges[STACK], handler);
		}
		Op::EndFinally => {
			let handler = heap.read(job.edges[STACK]);
			job.edges[STACK] = handler.edges[0];
			if handler.data[HANDLER_RESULT] != 0 {
				if matches!(
					handler.data[HANDLER_RESULT],
					BREAK_COMPLETION | CONTINUE_COMPLETION
				) {
					normalize_branch_undefined(heap, handler.edges[3]);
				}
				restore_completion(job, handler);
				return Ok(());
			}
		}
		Op::BigIntLiteral => {
			let cursor = job.edges[NATIVE];
			if cursor == Id::NONE {
				let name = linking::Name::from_instruction(instruction);
				job.edges[NATIVE] = crate::bigint::start_literal(heap, name)?;
				return Ok(());
			}
			match crate::bigint::parse_step(heap, cursor)? {
				crate::bigint::Parse::Pending => return Ok(()),
				crate::bigint::Parse::Done(value) => {
					let mut operand = crate::bigint::operand(value);
					operand.edges[0] = job.edges[STACK];
					job.edges[STACK] = heap.allocate(operand)?;
					crate::bigint::finish(heap, value);
					job.edges[NATIVE] = Id::NONE;
				}
				crate::bigint::Parse::Invalid => {
					job.edges[NATIVE] = Id::NONE;
					syntax_error(job, instruction.word(24));
					return Ok(());
				}
			}
		}
		Op::RegExpLiteral => {
			job.edges[STACK] = crate::regexp::literal(
				heap,
				instruction.edges[1],
				job.edges[STACK],
			)?;
		}
		Op::PushText => {
			let mut operand = text::operand(instruction.edges[1]);
			operand.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(operand)?;
		}
		Op::StartTemplate => {
			heap.require(3)?;
			let mut frame = Record::new(Kind::TemplateFrame);
			frame.edges[0] = job.edges[STACK];
			frame.edges[1] = text::start_output(heap)?;
			job.edges[STACK] = heap.allocate(frame)?;
		}
		Op::AppendTemplate => {
			let input = heap.read(job.edges[STACK]);
			let id = input.edges[0];
			let mut frame = heap.read(id);
			let writer = frame.edges[1];
			if frame.data[0] == 0 {
				text::append_text(heap, writer, input.edges[1]);
				frame.data[0] = 1;
				heap.write(id, frame);
				return Ok(());
			}
			match text::step(heap, writer)? {
				text::Build::Running => return Ok(()),
				text::Build::Invalid => unreachable!(),
				text::Build::Done(_) => {
					frame.data[0] = 0;
					heap.write(id, frame);
					job.edges[STACK] = id;
				}
			}
		}
		Op::FinishTemplate => {
			let id = job.edges[STACK];
			let frame = heap.read(id);
			let mut value = text::output(heap, frame.edges[1]);
			value.edges[0] = frame.edges[0];
			heap.write(id, value);
		}
		Op::TemplateObject => {
			let Some(mut value) =
				crate::template::object(heap, instruction.edges[1])?
			else {
				return Ok(());
			};
			value.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(value)?;
		}
		Op::This => {
			let receiver = current_receiver(heap, job);
			if lexical::uninitialized_receiver(heap, receiver) {
				raise_runtime(heap, job, REFERENCE);
				return Ok(());
			}
			let mut operand = heap
				.get(lexical::receiver_value(heap, receiver))
				.unwrap_or_else(|| Record::new(Kind::Operand));
			operand.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(operand)?;
		}
		Op::NewTarget => {
			let target = current_new_target(heap, job);
			let mut operand = object::constructor_reference(heap, target)
				.unwrap_or_else(|| Record::new(Kind::Operand));
			intrinsic::detach_receiver(&mut operand);
			operand.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(operand)?;
		}
		Op::GetValue => {
			let id = job.edges[STACK];
			let mut operand = heap.read(id);
			intrinsic::detach_receiver(&mut operand);
			if intrinsic::Builtin::from_operand(operand)
				== Some(intrinsic::Builtin::Eval)
			{
				operand.data[2] = 0;
			}
			heap.write(id, operand);
		}
		Op::Push | Op::PushFunction | Op::CreateClass => {
			let mut operand = if op == Op::Push {
				Record::new(Kind::Operand)
			} else if op == Op::PushFunction && instruction.edges[2] != Id::NONE
			{
				heap.require(8)?;
				lexical::named_closure(
					heap,
					instruction.edges[1],
					current_scope(heap, job),
					instruction.data[2] != 0,
					instruction.edges[2],
					instruction.edges[3],
				)?
			} else {
				let method = instruction.data[compiler::METHOD] != 0;
				let entry = instruction.edges[1];
				let name = instruction.edges[3];
				let slots =
					4 + u32::from(
						method && lexical::generator_entry(heap.read(entry)),
					) + 2 * u32::from(name != Id::NONE);
				let receiver = if instruction.data[compiler::LEXICAL_THIS] != 0
				{
					Some(capture_receiver(heap, job, slots)?)
				} else {
					heap.require(slots)?;
					None
				};
				let value = lexical::closure(
					heap,
					entry,
					current_scope(heap, job),
					instruction.data[2] != 0,
					receiver,
					method,
				)?;
				if name != Id::NONE {
					lexical::set_closure_name(heap, value.edges[1], name)?;
				}
				value
			};
			if op == Op::CreateClass {
				let mut function = heap.read(operand.edges[1]);
				function.data[lexical::CLASS_CLOSURE] = 1;
				heap.write(operand.edges[1], function);
			}
			operand.edges[0] = job.edges[STACK];
			Value::decode(&instruction).unwrap().encode(&mut operand);
			job.edges[STACK] = heap.allocate(operand)?;
		}
		Op::Duplicate => {
			let input = job.edges[STACK];
			let mut copy = heap.read(input);
			copy.edges[0] = input;
			job.edges[STACK] = heap.allocate(copy)?;
		}
		Op::DuplicatePair => {
			heap.require(2)?;
			let input = job.edges[STACK];
			let mut key = heap.read(input);
			let mut base = heap.read(key.edges[0]);
			if base.kind == Kind::SuperReference {
				base.edges[3] = input;
			}
			base.edges[0] = input;
			key.edges[0] = heap.allocate(base)?;
			job.edges[STACK] = heap.allocate(key)?;
		}
		Op::RotateBindingInputs => {
			let target = job.edges[STACK];
			let last_target = binding_input(
				heap,
				target,
				instruction.data[compiler::BINDING_TARGET_SLOTS] - 1,
			);
			let mut reference = heap.read(last_target);
			let source = reference.edges[0];
			let last_source = binding_input(
				heap,
				source,
				instruction.data[compiler::BINDING_SOURCE_SLOTS] - 1,
			);
			let mut input = heap.read(last_source);
			reference.edges[0] = input.edges[0];
			input.edges[0] = target;
			heap.write(last_target, reference);
			heap.write(last_source, input);
			job.edges[STACK] = source;
		}
		Op::ReadClassHeritage => {
			let slot = job.edges[STACK];
			let parent = heap.read(slot);
			if crate::class::is_null(parent) {
				let class = heap.read(parent.edges[0]);
				crate::class::attach(heap, class.edges[1], parent, parent)?;
				job.edges[STACK] = parent.edges[0];
			} else {
				if !intrinsic::constructable(heap, parent) {
					raise_runtime(heap, job, TYPE);
					return Ok(());
				}
				heap.require(4)?;
				let mut resume = Record::new(Kind::Instruction);
				resume.data[0] = Op::SetClassHeritage as u8;
				resume.edges[0] = next;
				let resume = heap.allocate(resume)?;
				schedule_named_read(heap, job, resume, parent, "prototype")?;
				return Ok(());
			}
		}
		Op::ReadSuperConstructor => {
			let mut parent =
				lexical::super_constructor(heap, current_receiver(heap, job));
			parent.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(parent)?;
		}
		Op::OpenSuperProperty => {
			let receiver = current_receiver(heap, job);
			if lexical::uninitialized_receiver(heap, receiver) {
				raise_runtime(heap, job, REFERENCE);
				return Ok(());
			}
			let home = current_method_home(heap, job);
			let mut reference = Record::new(Kind::SuperReference);
			reference.edges[0] = job.edges[STACK];
			reference.edges[1] = if instruction.data[1] != 0 {
				home
			} else {
				object::prototype(heap, heap.read(home))?
			};
			reference.edges[2] = lexical::receiver_value(heap, receiver);
			job.edges[STACK] = heap.allocate(reference)?;
		}
		Op::ResolveSuperProperty => {
			let id = heap.read(job.edges[STACK]).edges[0];
			let mut reference = heap.read(id);
			reference.edges[1] =
				object::prototype(heap, heap.read(reference.edges[1]))?;
			heap.write(id, reference);
		}
		Op::AddClassField
		| Op::AddClassFieldIndex
		| Op::AddClassStaticBlock => {
			queue_class_element(heap, job, instruction, op)?;
			if job.data[0] == UNWIND {
				return Ok(());
			}
		}
		Op::InitializeStaticElements | Op::InitializeInstanceElements => {
			return initialize_class_elements(heap, job, instruction);
		}
		Op::ClassElementResult => {
			let frame = instruction.edges[1];
			let mut state = heap.read(frame);
			if instruction.data[1] != 0 {
				job.edges[STACK] = instruction.edges[2];
				if let Some(field) = heap.get(state.edges[0]) {
					state.edges[0] = crate::class::element_parts(field).0;
					state.edges[1..].fill(Id::NONE);
				}
				job.edges[NATIVE] = frame;
				heap.write(frame, state);
			} else {
				state.edges[1] = job.edges[STACK];
				job.edges[STACK] = heap.read(state.edges[1]).edges[0];
				job.edges[NATIVE] = frame;
				heap.write(frame, state);
			}
		}
		Op::BindSuperReceiver => {
			let receiver = current_receiver(heap, job);
			let instance = heap.read(job.edges[STACK]);
			let class = heap.read(lexical::derived_class(heap, receiver));
			let (fields, methods) =
				crate::class::instance_elements(heap, class);
			let initialize = fields != Id::NONE || methods != Id::NONE;
			if initialize && lexical::uninitialized_receiver(heap, receiver) {
				heap.require(3)?;
			}
			if !lexical::bind_super_receiver(heap, receiver, instance)? {
				raise_runtime(heap, job, REFERENCE);
				return Ok(());
			}
			if initialize {
				start_instance_elements(
					heap,
					job,
					fields,
					methods,
					instruction.edges[0],
					false,
				)?;
				return Ok(());
			}
		}
		Op::SetClassHeritage => {
			let proto = heap.read(job.edges[STACK]);
			let parent = heap.read(proto.edges[0]);
			let class = heap.read(parent.edges[0]);
			if !crate::class::attach(heap, class.edges[1], parent, proto)? {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			job.edges[STACK] = parent.edges[0];
		}
		Op::SetClassConstructor => {
			let implementation = heap.read(job.edges[STACK]);
			let class = heap.read(implementation.edges[0]);
			let mut function = heap.read(class.edges[1]);
			let implementation_function = heap.read(implementation.edges[1]);
			function.edges[..2]
				.copy_from_slice(&implementation_function.edges[..2]);
			crate::class::set_explicit_constructor(heap, function);
			heap.write(class.edges[1], function);
			job.edges[STACK] = implementation.edges[0];
		}
		Op::LogicalGate => {
			let mut left = heap.read(job.edges[STACK]);
			let keep = match instruction.data[1] {
				0 => !truthy(heap, &left),
				1 => truthy(heap, &left),
				2 => {
					left.data[0] != intrinsic::PRIMITIVE
						|| !matches!(
							Value::decode(&left),
							Some(Value::Undefined | Value::Null)
						)
				}
				_ => unreachable!(),
			};
			if keep {
				if instruction.data[2] != 0 {
					for _ in 0..instruction.data[2] {
						left.edges[0] = heap.read(left.edges[0]).edges[0];
					}
					heap.write(job.edges[STACK], left);
				}
				next = instruction.edges[1];
			} else {
				job.edges[STACK] = left.edges[0];
			}
		}
		Op::OptionalGate => {
			let top = job.edges[STACK];
			let mut value = heap.read(top);
			if value.data[0] == intrinsic::PRIMITIVE
				&& matches!(
					Value::decode(&value),
					Some(Value::Undefined | Value::Null)
				) {
				write_scalar(heap, top, value.edges[0], Value::Undefined);
				next = instruction.edges[1];
			} else if instruction.data[1] != 0
				&& intrinsic::Builtin::from_operand(value)
					== Some(intrinsic::Builtin::Eval)
			{
				value.data[2] = 0;
				heap.write(top, value);
			}
		}
		Op::Jump => next = instruction.edges[1],
		Op::RequireBindingObject => {
			let source = job.edges[STACK];
			let value = heap.read(source);
			if value.data[0] == intrinsic::PRIMITIVE
				&& matches!(
					Value::decode(&value),
					Some(Value::Null | Value::Undefined)
				) {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			if instruction.data[1] != 0 {
				job.edges[STACK] = crate::binding_object::start(heap, source)?;
			}
		}
		Op::BindingReceiver => {
			let top = job.edges[STACK];
			let source = heap.read(top);
			let mut value = if source.kind == Kind::BindingObject {
				crate::binding_object::source(heap, source)
			} else {
				source
			};
			intrinsic::detach_receiver(&mut value);
			value.edges[0] = top;
			job.edges[STACK] = heap.allocate(value)?;
		}
		Op::TrackBindingName | Op::TrackBindingKey => {
			let value = heap.read(job.edges[STACK]);
			let receiver = if op == Op::TrackBindingName {
				value
			} else {
				heap.read(value.edges[0])
			};
			let frame = heap.read(receiver.edges[0]);
			if frame.kind == Kind::BindingObject {
				let key = if op == Op::TrackBindingName {
					PropertyKey::from(linking::Name::from_instruction(
						instruction,
					))
				} else {
					PropertyKey::from_operand(heap, value).unwrap()
				};
				let exclusions = crate::binding_object::exclusions(frame);
				let cursor = job.edges[NATIVE];
				if cursor == Id::NONE {
					job.edges[NATIVE] =
						object::prepare_search(heap, exclusions, false)?;
					return Ok(());
				}
				match object::search(heap, cursor, key)? {
					object::Search::Proxy(_) => unreachable!(),
					object::Search::Pending => return Ok(()),
					object::Search::Found(_)
					| object::Search::ArrayLength(_)
					| object::Search::TypedElement(_, _) => {}
					object::Search::Missing
					| object::Search::TypedInvalid(_) => {
						object::set_property(
							heap,
							exclusions,
							Id::NONE,
							key,
							Record::new(Kind::Operand),
						)?;
					}
				}
				job.edges[NATIVE] = Id::NONE;
			}
		}
		Op::BindingRestValue => {
			let top = job.edges[STACK];
			let source = binding_input(
				heap,
				top,
				instruction.data[compiler::BINDING_TARGET_SLOTS],
			);
			let state = job.edges[NATIVE];
			if state == Id::NONE {
				heap.require(3)?;
				let target = object::wrap(heap, None)?;
				let target = heap.allocate(target)?;
				job.edges[NATIVE] =
					crate::object_assign::start_copy(heap, target, source)?;
				return Ok(());
			}
			let Some(mut value) =
				drive_object_assignment(heap, job, state, state)?
			else {
				return Ok(());
			};
			value.edges[0] = top;
			job.edges[STACK] = heap.allocate(value)?;
			job.edges[NATIVE] = Id::NONE;
		}
		Op::BindingDefault => {
			let value = heap.read(job.edges[STACK]);
			if value.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&value) == Some(Value::Undefined)
			{
				job.edges[STACK] = value.edges[0];
			} else {
				next = instruction.edges[1];
			}
		}
		Op::ReadParameter => {
			let cursor = job.edges[NATIVE];
			if cursor == Id::NONE {
				let args = current_arguments(heap, job);
				job.edges[NATIVE] = lexical::start_parameter_access(
					heap,
					args,
					instruction.word(20),
					instruction.data[compiler::PARAMETER_REST] != 0,
				)?;
				return Ok(());
			}
			let Some(mut value) = lexical::parameter_step(heap, cursor)? else {
				return Ok(());
			};
			intrinsic::detach_receiver(&mut value);
			value.edges[0] = job.edges[STACK];
			job.edges[STACK] = heap.allocate(value)?;
			job.edges[NATIVE] = Id::NONE;
		}
		Op::TypeOf => {
			let top = job.edges[STACK];
			let operand = heap.read(top);
			let name = match operand.data[0] {
				intrinsic::PRIMITIVE => {
					match Value::decode(&operand).unwrap() {
						Value::Undefined => "undefined",
						Value::Null => "object",
						Value::Boolean(_) => "boolean",
						Value::Number(_) => "number",
					}
				}
				intrinsic::TEXT => "string",
				intrinsic::SYMBOL => "symbol",
				intrinsic::BIGINT => "bigint",
				_ if intrinsic::callable(operand) => "function",
				_ => "object",
			};
			let mut result = text::operand(text::ascii(heap, name)?);
			result.edges[0] = operand.edges[0];
			heap.write(top, result);
		}
		Op::Void => {
			let top = job.edges[STACK];
			write_scalar(heap, top, heap.read(top).edges[0], Value::Undefined);
		}
		Op::DeleteValue => {
			let top = job.edges[STACK];
			write_scalar(
				heap,
				top,
				heap.read(top).edges[0],
				Value::Boolean(true),
			);
		}
		Op::GetProperty => {
			let id = job.edges[STACK];
			let operand = heap.read(id);
			if operand.data[0] == intrinsic::PRIMITIVE
				&& matches!(
					Value::decode(&operand),
					Some(Value::Null | Value::Undefined)
				) {
				raise_runtime(heap, job, TYPE);
				return Ok(());
			}
			let mut property = Record::new(Kind::Operand);
			property.edges[0] = operand.edges[0];
			let caller = if intrinsic::callable(operand) {
				if named(heap, instruction, b"call") {
					Some(intrinsic::Builtin::FunctionCall)
				} else if named(heap, instruction, b"apply") {
					Some(intrinsic::Builtin::FunctionApply)
				} else if named(heap, instruction, b"bind") {
					Some(intrinsic::Builtin::FunctionBind)
				} else {
					None
				}
			} else {
				None
			};
			if let Some(method) = caller {
				property = intrinsic::call_reference(heap, operand, method)?;
				property.edges[0] = operand.edges[0];
			} else if operand.data[0] == intrinsic::REGISTRY {
				let (name, length) = intrinsic::read_name(heap, instruction);
				let method = match &name[..length] {
					b"register" => Some(intrinsic::Builtin::Register),
					b"unregister" => Some(intrinsic::Builtin::Unregister),
					_ => None,
				};
				if let Some(method) = method {
					property = intrinsic::callable_value(method);
					property.edges[0] = operand.edges[0];
					property.edges[2] = operand.edges[1];
				}
			} else if operand.data[0] == intrinsic::WEAK_REFERENCE
				&& syntax::span_matches(
					heap,
					instruction.edges[1],
					instruction.data[1],
					instruction.word(16),
					b"deref",
				) {
				property =
					intrinsic::callable_value(intrinsic::Builtin::WeakDeref);
				property.edges[0] = operand.edges[0];
				property.edges[2] = operand.edges[1];
			} else if let Some(mut value) =
				intrinsic::property(heap, operand, instruction)?
			{
				value.edges[0] = operand.edges[0];
				property = value;
			} else if intrinsic::callable(operand)
				&& !named(heap, instruction, b"name")
				&& !named(heap, instruction, b"length")
			{
				// Function objects own `name` and `length`; never inherit them.
				let frame = job.edges[NATIVE];
				let key = PropertyKey::from(linking::Name::from_instruction(
					instruction,
				));
				let found = if frame == Id::NONE {
					let prototype = object::function_prototype_intrinsic(heap)?;
					job.edges[NATIVE] =
						object::prepare_search(heap, prototype, true)?;
					return Ok(());
				} else {
					match object::search(heap, frame, key)? {
						object::Search::Pending => return Ok(()),
						object::Search::Proxy(proxy) => {
							let mut receiver = operand;
							receiver.edges[0] = operand.edges[0];
							job.edges[NATIVE] = Id::NONE;
							return continue_at_proxy_prototype(
								heap,
								job,
								Op::GetProperty,
								proxy,
								receiver,
							);
						}
						object::Search::Found(property) => Some(property),
						object::Search::Missing
						| object::Search::ArrayLength(_)
						| object::Search::TypedElement(_, _)
						| object::Search::TypedInvalid(_) => None,
					}
				};
				job.edges[NATIVE] = Id::NONE;
				let mut receiver = operand;
				receiver.edges[0] = operand.edges[0];
				if let Some(found) = found {
					let found = heap.read(found);
					if let Some(accessor) = object::accessor(found) {
						if let Some(getter) =
							object::accessor_method(heap, accessor, false)
						{
							return call_getter(
								heap,
								job,
								getter,
								receiver,
								instruction.edges[0],
								true,
							);
						}
					} else {
						let mut value = object::operand(found);
						value.edges[0] = operand.edges[0];
						attach_receiver(heap, &mut value, receiver)?;
						property = value;
					}
				}
			}
			let property = intrinsic::materialize(heap, property)?;
			heap.write(id, property);
		}
		Op::ReturnEval => {
			let result = nearest_completion(heap, job.edges[STACK])
				.and_then(|slot| completion_operand(heap.read(slot)))
				.unwrap_or_else(|| {
					let mut value = Record::new(Kind::Operand);
					Value::Undefined.encode(&mut value);
					value
				});
			return_from_call(heap, job, Ok(result));
			return Ok(());
		}
		Op::StartGenerator => {
			let activation = heap.read(job.edges[ACTIVATION]);
			let frame = activation.edges[3];
			let mut context = Record::new(Kind::GeneratorContext);
			context.edges[generator::INSTRUCTION] = next;
			context.edges[generator::SCOPE] = current_scope(heap, job);
			context.edges[generator::RECEIVER] =
				capture_receiver(heap, job, 0)?;
			context.edges[generator::ARGUMENTS] =
				native::js_arguments(heap, frame);
			let function = native::script_function(heap, frame);
			let code = heap.read(function).edges[2];
			let code = if code == Id::NONE {
				job.edges[CODE]
			} else {
				code
			};
			let result = generator::create(heap, function, context, code)?;
			return_from_call(heap, job, Ok(result));
			return Ok(());
		}
		Op::Yield => {
			let value = heap.read(job.edges[STACK]);
			if let Some(generator) = running_async_generator(heap, job) {
				yield_async_generator(
					heap,
					job,
					generator,
					next,
					value.edges[0],
					value,
				)?;
			} else {
				let result =
					crate::iterator_object::result(heap, value, false)?;
				suspend_generator(heap, job, next, value.edges[0], result);
			}
			return Ok(());
		}
		Op::YieldDelegate => {
			return delegate_yield(heap, job, next);
		}
		Op::EvalValue => {
			let operand = heap.read(job.edges[STACK]);
			if let Some(slot) = nearest_completion(heap, operand.edges[0]) {
				write_completion(heap, slot, operand);
			}
			job.edges[STACK] = operand.edges[0];
		}
		Op::ReturnUndefined => {
			begin_return(heap, job, Id::NONE, job.edges[STACK])?;
			return Ok(());
		}
		Op::PromiseTryResult => {
			let guard = promise::statics::receive(
				heap,
				instruction.edges[2],
				job.edges[STACK],
			);
			job.edges[STACK] = heap.read(guard).edges[0];
			job.edges[NATIVE] = instruction.edges[1];
		}
		Op::PromiseExecutorResult => {
			return_from_call(heap, job, Ok(Record::new(Kind::Operand)));
			return Ok(());
		}
		_ => {
			let top = job.edges[STACK];
			let operand = heap.read(top);
			let value = Value::decode(&operand).unwrap();
			match op {
				Op::Drop => job.edges[STACK] = operand.edges[0],
				Op::Return => {
					begin_return(heap, job, top, operand.edges[0])?;
					return Ok(());
				}
				Op::Throw => {
					raise_operand(heap, job, top, operand.edges[0]);
					return Ok(());
				}
				Op::JumpFalse => {
					job.edges[STACK] = operand.edges[0];
					if !truthy(heap, &operand) {
						next = instruction.edges[1];
					}
				}
				Op::Positive | Op::Negative | Op::Not | Op::BitNot => {
					let result = match op {
						Op::Positive => Value::Number(value.numeric()),
						Op::Negative => Value::Number(-value.numeric()),
						Op::BitNot => Value::Number(f64::from(
							!(truncated_modulo(value.numeric(), 32) as i32),
						)),
						_ => Value::Boolean(!truthy(heap, &operand)),
					};
					write_scalar(heap, top, operand.edges[0], result);
				}
				_ => {
					let left_id = operand.edges[0];
					let left = heap.read(left_id);
					let result = if is_equality(op) {
						let equal =
							if matches!(op, Op::LooseEqual | Op::LooseNotEqual)
							{
								loose_equal(&left, &operand)
							} else {
								equal(&left, &operand)
							};
						Value::Boolean(
							equal
								== matches!(
									op,
									Op::StrictEqual | Op::LooseEqual
								),
						)
					} else {
						binary(op, Value::decode(&left).unwrap(), value)
					};
					write_scalar(heap, left_id, left.edges[0], result);
					job.edges[STACK] = left_id;
				}
			}
		}
	}
	job.edges[ACTIVE] = next;
	Ok(())
}

fn write_scalar(heap: &mut Heap<'_>, id: Id, rest: Id, value: Value) {
	let mut operand = Record::new(Kind::Operand);
	value.encode(&mut operand);
	operand.edges[0] = rest;
	heap.write(id, operand);
}

pub(crate) fn truthy(heap: &Heap<'_>, operand: &Record) -> bool {
	match operand.data[0] {
		intrinsic::PRIMITIVE => Value::decode(operand).unwrap().truthy(),
		intrinsic::TEXT => heap.read(operand.edges[1]).word(0) != 0,
		intrinsic::BIGINT => {
			!crate::bigint::is_zero(heap.read(operand.edges[1]))
		}
		_ => true,
	}
}

fn is_equality(op: Op) -> bool {
	matches!(op, Op::StrictEqual | Op::StrictNotEqual) || is_loose_equality(op)
}

fn is_loose_equality(op: Op) -> bool {
	matches!(op, Op::LooseEqual | Op::LooseNotEqual)
}

fn is_relational(op: Op) -> bool {
	matches!(
		op,
		Op::Less | Op::LessEqual | Op::Greater | Op::GreaterEqual
	)
}

fn loose_equal(left: &Record, right: &Record) -> bool {
	if left.data[0] != intrinsic::PRIMITIVE
		|| right.data[0] != intrinsic::PRIMITIVE
	{
		return equal(left, right);
	}
	let a = Value::decode(left).unwrap();
	let b = Value::decode(right).unwrap();
	match (a, b) {
		(Value::Undefined, Value::Null) | (Value::Null, Value::Undefined) => {
			true
		}
		(Value::Boolean(_), Value::Number(_))
		| (Value::Number(_), Value::Boolean(_)) => a.numeric() == b.numeric(),
		_ => a == b,
	}
}

pub(crate) fn equal(left: &Record, right: &Record) -> bool {
	if left.data[0] != right.data[0] {
		return false;
	}
	match left.data[0] {
		intrinsic::PRIMITIVE => Value::decode(left) == Value::decode(right),
		intrinsic::NATIVE_FUNCTION => left.number(16) == right.number(16),
		intrinsic::NAMESPACE => left.data[1] == right.data[1],
		intrinsic::BUILTIN_FUNCTION => {
			intrinsic::Builtin::from_operand(*left)
				== intrinsic::Builtin::from_operand(*right)
				&& left.data[3] == right.data[3]
				&& (left.edges[1] == right.edges[1]
					|| left.edges[1] == Id::NONE
						&& object::backed_builtin(*right)
					|| right.edges[1] == Id::NONE
						&& object::backed_builtin(*left))
		}
		intrinsic::SCRIPT_FUNCTION
		| intrinsic::TEXT
		| intrinsic::PROMISE
		| intrinsic::MODULE_NAMESPACE
		| intrinsic::ORDINARY_OBJECT
		| intrinsic::WEAK_REFERENCE
		| intrinsic::REGISTRY
		| intrinsic::ARRAY_BUFFER
		| intrinsic::TYPED_ARRAY
		| intrinsic::ARRAY
		| intrinsic::ERROR_OBJECT
		| intrinsic::BIGINT
		| intrinsic::PROXY
		| intrinsic::SYMBOL => left.edges[1] == right.edges[1],
		_ => unreachable!(),
	}
}

pub(crate) fn same_value(left: &Record, right: &Record) -> bool {
	if left.data[0] == intrinsic::PRIMITIVE
		&& right.data[0] == intrinsic::PRIMITIVE
		&& let (Some(Value::Number(left)), Some(Value::Number(right))) =
			(Value::decode(left), Value::decode(right))
	{
		left.to_bits() == right.to_bits() || left.is_nan() && right.is_nan()
	} else {
		equal(left, right)
	}
}

#[inline(always)]
fn binary(op: Op, left: Value, right: Value) -> Value {
	let a = left.numeric();
	let b = right.numeric();
	match op {
		Op::Add => Value::Number(a + b),
		Op::Subtract => Value::Number(a - b),
		Op::Multiply => Value::Number(a * b),
		Op::Divide => Value::Number(a / b),
		Op::Remainder => Value::Number(a % b),
		Op::Exponent => Value::Number(crate::exponentiate(a, b)),
		Op::Less => Value::Boolean(a < b),
		Op::LessEqual => Value::Boolean(a <= b),
		Op::Greater => Value::Boolean(a > b),
		Op::GreaterEqual => Value::Boolean(a >= b),
		Op::BitAnd => Value::Number(f64::from(
			(truncated_modulo(a, 32) & truncated_modulo(b, 32)) as i32,
		)),
		Op::BitOr => Value::Number(f64::from(
			(truncated_modulo(a, 32) | truncated_modulo(b, 32)) as i32,
		)),
		Op::BitXor => Value::Number(f64::from(
			(truncated_modulo(a, 32) ^ truncated_modulo(b, 32)) as i32,
		)),
		Op::LeftShift => Value::Number(f64::from(
			(truncated_modulo(a, 32) << truncated_modulo(b, 5)) as i32,
		)),
		Op::RightShift => Value::Number(f64::from(
			(truncated_modulo(a, 32) as i32) >> truncated_modulo(b, 5),
		)),
		Op::UnsignedRightShift => Value::Number(f64::from(
			truncated_modulo(a, 32) >> truncated_modulo(b, 5),
		)),
		_ => unreachable!(),
	}
}

fn completion_from_operand(rest: Id, mut value: Record) -> Record {
	value.kind = Kind::Completion;
	value.edges[0] = rest;
	value.edges[2] = Id::NONE;
	value.data[2] = 0;
	value
}

fn completion_empty(rest: Id) -> Record {
	let mut record = Record::new(Kind::Completion);
	record.data[0] = COMPLETION_EMPTY;
	record.edges[0] = rest;
	record
}

fn completion_undefined(rest: Id) -> Record {
	let mut value = Record::new(Kind::Operand);
	Value::Undefined.encode(&mut value);
	completion_from_operand(rest, value)
}

fn completion_operand(record: Record) -> Option<Record> {
	if record.data[0] == COMPLETION_EMPTY {
		return None;
	}
	let mut value = record;
	value.kind = Kind::Operand;
	value.edges[0] = Id::NONE;
	Some(value)
}

fn branch_record(target: Id, value: Option<Record>) -> Record {
	match value {
		Some(mut value) => {
			value.kind = Kind::Branch;
			value.edges[0] = target;
			value
		}
		None => {
			let mut branch = Record::new(Kind::Branch);
			branch.data[0] = COMPLETION_EMPTY;
			branch.edges[0] = target;
			branch
		}
	}
}

fn branch_target_id(heap: &Heap<'_>, branch: Id) -> Id {
	heap.read(branch).edges[0]
}

fn nearest_completion(heap: &Heap<'_>, mut stack: Id) -> Option<Id> {
	while stack != Id::NONE {
		let record = heap.get(stack)?;
		if record.kind == Kind::Completion {
			return Some(stack);
		}
		stack = record.edges[0];
	}
	None
}

fn write_completion(heap: &mut Heap<'_>, slot: Id, value: Record) {
	let rest = heap.read(slot).edges[0];
	heap.write(slot, completion_from_operand(rest, value));
}

fn write_completion_undefined(heap: &mut Heap<'_>, slot: Id) {
	let rest = heap.read(slot).edges[0];
	heap.write(slot, completion_undefined(rest));
}

fn write_completion_empty(heap: &mut Heap<'_>, slot: Id) {
	let rest = heap.read(slot).edges[0];
	heap.write(slot, completion_empty(rest));
}

fn write_branch_to_completion(heap: &mut Heap<'_>, slot: Id, branch: Record) {
	match completion_operand(branch) {
		Some(value) => write_completion(heap, slot, value),
		None => write_completion_empty(heap, slot),
	}
}

fn fill_branch_from_slot(heap: &mut Heap<'_>, branch_id: Id, slot: Id) {
	let branch = heap.read(branch_id);
	if branch.data[0] != COMPLETION_EMPTY {
		return;
	}
	let slot_value = heap.read(slot);
	if let Some(value) = completion_operand(slot_value) {
		let target = branch.edges[0];
		heap.write(branch_id, branch_record(target, Some(value)));
	}
}

fn normalize_branch_undefined(heap: &mut Heap<'_>, branch_id: Id) {
	let branch = heap.read(branch_id);
	if branch.data[0] == COMPLETION_EMPTY {
		let target = branch.edges[0];
		let mut value = Record::new(Kind::Operand);
		Value::Undefined.encode(&mut value);
		heap.write(branch_id, branch_record(target, Some(value)));
	}
}

pub(crate) fn valid_stack_slot(heap: &Heap<'_>, id: Id) -> bool {
	id == Id::NONE
		|| heap.get(id).is_some_and(|entry| {
			matches!(
				entry.kind,
				Kind::Operand
					| Kind::Handler
					| Kind::Iteration
					| Kind::BindingObject
					| Kind::SuperReference
					| Kind::TemplateFrame
					| Kind::GeneratorDelegation
					| Kind::Completion
			)
		})
}

fn valid_completion_value(heap: &Heap<'_>, record: Record) -> bool {
	record.edges[3] == Id::NONE
		&& record.edges[4] == Id::NONE
		&& if record.data[0] == COMPLETION_EMPTY {
			record.edges[1] == Id::NONE && record.edges[2] == Id::NONE
		} else {
			intrinsic::valid_operand(heap, record)
		}
}

pub(crate) fn valid_instance(heap: &Heap<'_>, record: Record) -> bool {
	let operand = |index: usize| {
		heap.get(record.edges[index]).is_some_and(|entry| {
			entry.kind == Kind::Operand && intrinsic::valid_operand(heap, entry)
		})
	};
	let optional =
		|index: usize| record.edges[index] == Id::NONE || operand(index);
	operand(0)
		&& operand(1)
		&& optional(2)
		&& optional(3)
		&& valid_stack_slot(heap, record.edges[4])
		&& record.data[0] <= INSTANCE_WAIT_WALK
		&& record.data[1] <= INSTANCE_FALLBACK
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let stack = |id| valid_stack_slot(heap, id);
	match record.kind {
		Kind::Completion => {
			stack(record.edges[0]) && valid_completion_value(heap, record)
		}
		Kind::Branch => {
			(record.edges[0] == Id::NONE
				|| crate::compiler::branch_target(heap, record.edges[0])
					.is_some()
				|| is(record.edges[0], Kind::Instruction))
				&& valid_completion_value(heap, record)
		}
		Kind::TemplateFrame => {
			stack(record.edges[0])
				&& is(record.edges[1], Kind::TextBuilder)
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
				&& record.data[0] <= 1
		}
		Kind::ClassElementState => {
			optional(record.edges[0], Kind::ClassElement)
				&& optional(record.edges[1], Kind::Operand)
				&& optional(record.edges[2], Kind::PropertyDefinition)
				&& (record.edges[3] == Id::NONE
					|| heap.get(record.edges[3]).is_some_and(|entry| {
						entry.kind == Kind::Property
							&& object::property_key(entry).is_private(heap)
					}))
				&& (record.edges[4] == Id::NONE
					|| record.edges[3] != Id::NONE
						&& is(record.edges[4], Kind::PropertySearch))
		}
		Kind::SuperReference => {
			stack(record.edges[0])
				&& (record.edges[1] == Id::NONE
					|| object::from_id(heap, record.edges[1]).is_some())
				&& optional(record.edges[2], Kind::Operand)
				&& optional(record.edges[3], Kind::Operand)
				&& record.edges[4] == Id::NONE
				&& record.data[0] <= 1
				&& (record.data[0] == 0
					|| record.edges[1] != Id::NONE
						&& heap
							.get(record.edges[2])
							.is_some_and(object::stores_properties))
		}
		Kind::Evaluation => {
			let active = record.edges[ACTIVE];
			let correct_phase = match record.data[0] {
				LEX => is(active, Kind::Lexer),
				COMPILE => is(active, Kind::Compiler),
				RUN => optional(active, Kind::Instruction),
				AWAIT => {
					record.data[EXCEPTION] <= 1
						&& is(record.edges[STACK], Kind::Operand)
						&& heap.get(active).is_some_and(|instruction| {
							instruction.kind == Kind::Instruction
								&& instruction.data[0] == Op::Await as u8
						})
				}
				UNWIND => {
					is(active, Kind::Instruction)
						&& (catchable(record.data[EXCEPTION])
							|| matches!(
								record.data[EXCEPTION],
								RETURN_COMPLETION
									| BREAK_COMPLETION
									| CONTINUE_COMPLETION
							))
						&& (record.data[EXCEPTION] != THROW
							|| is(record.edges[NATIVE], Kind::Operand))
				}
				LOAD | DEPENDENCIES | DEPENDENCY_CHECK => {
					optional(active, Kind::Import)
				}
				LINK => {
					active == Id::NONE
						|| heap.get(active).is_some_and(|import| {
							import.kind == Kind::Import
								&& module::state(&import) == module::LOADED
						})
				}
				DEPENDENCY_WAIT => {
					active == Id::NONE
						&& record.data[HAS_PENDING_DEPENDENCY] == 1
				}
				LINK_PREPARE => heap.get(active).is_some_and(|entry| {
					entry.kind == Kind::Instruction
						&& entry.data[0] == Op::OpenScope as u8
				}),
				EXPORT_PREPARE => optional(active, Kind::ExportAlias),
				LOADED_GRAPH | LINKED | LOAD_FAILED | LINK_FAILED
				| NATIVE_OBJECT | TYPE | RANGE => active == Id::NONE,
				COMPLETE | SYNTAX | THROW | REFERENCE | INCOMPATIBLE
				| WORK_LIMIT => active == Id::NONE,
				_ => false,
			};
			correct_phase
				&& record.data[HAS_PENDING_DEPENDENCY] <= 1
				&& record.data[COMPLETION_NOTIFIED] <= 1
				&& record.data[ASYNC_JOB] <= 1
				&& record.data[1] <= RETRY
				&& (record.data[0] != THROW || Value::decode(&record).is_some())
				&& is(record.edges[CODE], Kind::Code)
				&& (stack(record.edges[STACK])
					|| record.data[0] == COMPLETE
						&& record.data[ASYNC_JOB] != 0
						&& is(record.edges[STACK], Kind::ThenableLookup))
				&& optional(record.edges[ACTIVATION], Kind::Activation)
				&& (record.edges[NATIVE] == Id::NONE
					|| match record.data[0] {
						LINK_PREPARE => {
							is(record.edges[NATIVE], Kind::ScopeSetup)
						}
						EXPORT_PREPARE => {
							is(record.edges[NATIVE], Kind::ExportValidation)
						}
						COMPLETE if record.data[ASYNC_JOB] != 0 => {
							is(record.edges[NATIVE], Kind::Operand)
						}
						LINK => {
							is(record.edges[NATIVE], Kind::ExportResolution)
						}
						UNWIND => match record.data[EXCEPTION] {
							BREAK_COMPLETION | CONTINUE_COMPLETION => {
								is(record.edges[NATIVE], Kind::Branch)
							}
							_ => is(record.edges[NATIVE], Kind::Operand),
						},
						RUN => heap.get(active).is_some_and(|entry| {
							match Op::decode(entry.data[0]) {
								Some(
									Op::SetProperty
									| Op::SetIndex
									| Op::DefineProperty
									| Op::DefineIndex,
								) if is(
									record.edges[NATIVE],
									Kind::ArrayLengthChange,
								) =>
								{
									true
								}
								Some(
									Op::Call
									| Op::Construct
									| Op::ResolveName
									| Op::SetName,
								) => is(record.edges[NATIVE], Kind::Native),
								Some(
									Op::OpenScope
									| Op::Initialize
									| Op::BindParameter
									| Op::CloneLoopScope,
								) => is(record.edges[NATIVE], Kind::ScopeSetup),
								Some(Op::GetProperty) => {
									is(
										record.edges[NATIVE],
										Kind::ExportResolution,
									) || is(
										record.edges[NATIVE],
										Kind::PropertySearch,
									) || is(
										record.edges[NATIVE],
										Kind::TextBuilder,
									) && heap
										.get(record.edges[STACK])
										.is_some_and(|input| {
											input.data[0] == intrinsic::PROXY
												|| input.kind
													== Kind::SuperReference
													&& is(
														input.edges[1],
														Kind::Proxy,
													)
										})
								}
								Some(Op::SetProperty)
									if is(
										record.edges[NATIVE],
										Kind::TextBuilder,
									) =>
								{
									heap.get(record.edges[STACK])
										.and_then(|value| {
											heap.get(value.edges[0])
										})
										.is_some_and(|input| {
											input.data[0] == intrinsic::PROXY
												|| input.kind
													== Kind::SuperReference
													&& is(
														input.edges[1],
														Kind::Proxy,
													)
										})
								}
								Some(
									Op::InitializeStaticElements
									| Op::InitializeInstanceElements,
								) => is(
									record.edges[NATIVE],
									Kind::ClassElementState,
								),
								Some(
									Op::DefineProperty
									| Op::SetProperty
									| Op::DefineClassMethod
									| Op::DefineClassIndex
									| Op::TrackBindingName
									| Op::TrackBindingKey,
								) => {
									is(
										record.edges[NATIVE],
										Kind::PropertySearch,
									) || (entry.data[0]
										== Op::DefineClassIndex as u8
										&& (is(
											record.edges[NATIVE],
											Kind::BigIntFormat,
										) || is(
											record.edges[NATIVE],
											Kind::Coercion,
										)))
								}
								Some(
									Op::SpreadArray
									| Op::SpreadArgument
									| Op::TakeBindingRest,
								) => is(record.edges[NATIVE], Kind::ArraySpread),
								Some(
									Op::SpreadObject | Op::BindingRestValue,
								) => {
									is(record.edges[NATIVE], Kind::ObjectAssign)
								}
								Some(
									Op::StartIteration
									| Op::StartBindingIteration,
								) => is(
									record.edges[NATIVE],
									Kind::IteratorProtocol,
								),
								Some(Op::ReadParameter) => {
									heap.get(record.edges[NATIVE]).is_some_and(
										|access| {
											access.kind == Kind::ParameterAccess
											&& (access.edges[1] != Id::NONE)
												== (entry.data[compiler::PARAMETER_REST] != 0)
										},
									)
								}
								Some(Op::DeleteProperty)
									if is(
										record.edges[NATIVE],
										Kind::TextBuilder,
									) =>
								{
									heap.get(record.edges[STACK]).is_some_and(
										|owner| {
											owner.data[0] == intrinsic::PROXY
										},
									)
								}
								Some(
									Op::HasProperty
									| Op::DeleteProperty
									| Op::DeleteIndex,
								) => valid_property_cursor(
									heap,
									record.edges[NATIVE],
								),
								Some(Op::InstanceOf) => {
									object::property_owner(
										heap,
										record.edges[NATIVE],
									) || is(record.edges[NATIVE], Kind::Proxy)
								}
								Some(Op::BigIntLiteral) => {
									is(record.edges[NATIVE], Kind::BigIntParse)
								}
								Some(op)
									if is_equality(op) || is_relational(op) =>
								{
									is(record.edges[NATIVE], Kind::TextCompare)
										|| is(
											record.edges[NATIVE],
											Kind::BigIntParse,
										)
										|| is(
											record.edges[NATIVE],
											Kind::BigIntCompare,
										)
										|| (numeric_operator(op).is_some()
											&& (is(
												record.edges[NATIVE],
												Kind::NumericString,
											) || is(
												record.edges[NATIVE],
												Kind::Coercion,
											)))
								}
								Some(Op::Add) => {
									is(record.edges[NATIVE], Kind::TextBuilder)
										|| is(
											record.edges[NATIVE],
											Kind::BigIntFormat,
										)
										|| is(
											record.edges[NATIVE],
											Kind::BigIntSum,
										)
										|| is(
											record.edges[NATIVE],
											Kind::Coercion,
										)
								}
								Some(Op::ToPropertyKey | Op::ToString) => {
									is(record.edges[NATIVE], Kind::Coercion)
										|| is(
											record.edges[NATIVE],
											Kind::BigIntFormat,
										)
								}
								Some(Op::ToBigInt) => {
									is(record.edges[NATIVE], Kind::BigIntParse)
										|| is(
											record.edges[NATIVE],
											Kind::Coercion,
										)
								}
								Some(Op::ToDatePrimitive) => {
									is(record.edges[NATIVE], Kind::Coercion)
								}
								Some(Op::DynamicImport) => {
									entry.data[compiler::IMPORT_OPTIONS] != 0
										&& is(
											record.edges[NATIVE],
											Kind::ImportOptions,
										)
								}
								Some(
									Op::Await
									| Op::ReactionResult
									| Op::AsyncGeneratorResolve,
								) => is(
									record.edges[NATIVE],
									Kind::ThenableLookup,
								),
								Some(op) if numeric_operator(op).is_some() => {
									match heap
										.get(record.edges[NATIVE])
										.map(|value| value.kind)
									{
										Some(Kind::BigIntSum) => {
											op == Op::Subtract
										}
										Some(Kind::BigIntMultiply) => {
											op == Op::Multiply
										}
										Some(Kind::BigIntPower) => {
											op == Op::Exponent
										}
										Some(Kind::BigIntDivide) => matches!(
											op,
											Op::Divide | Op::Remainder
										),
										Some(Kind::BigIntShift) => matches!(
											op,
											Op::LeftShift | Op::RightShift
										),
										Some(Kind::BigIntBitwise) => matches!(
											op,
											Op::BitAnd
												| Op::BitOr
												| Op::BitXor
												| Op::BitNot
										),
										Some(
											Kind::NumericString
											| Kind::Coercion,
										) => true,
										_ => false,
									}
								}
								Some(
									Op::GetIndex
									| Op::SetIndex
									| Op::DefineIndex,
								) => {
									is(record.edges[NATIVE], Kind::BigIntFormat)
										|| is(
											record.edges[NATIVE],
											Kind::ExportResolution,
										)
										|| is(
											record.edges[NATIVE],
											Kind::PropertySearch,
										)
										|| is(
											record.edges[NATIVE],
											Kind::TextAccess,
										)
										|| is(
											record.edges[NATIVE],
											Kind::ByteAccess,
										)
										|| is(
											record.edges[NATIVE],
											Kind::ArraySearch,
										)
										|| is(
											record.edges[NATIVE],
											Kind::Coercion,
										)
								}
								Some(Op::TypedArrayWriteValue) => {
									is(record.edges[NATIVE], Kind::ByteAccess)
								}
								_ => false,
							}
						}),
						phase if catchable(phase) => {
							is(record.edges[NATIVE], Kind::Operand)
						}
						_ => false,
					})
		}
		Kind::Operand => {
			Value::decode(&record).is_some()
				&& stack(record.edges[0])
				&& intrinsic::valid_operand(heap, record)
		}
		Kind::Code => {
			record.data[0] <= 1
				&& record.data[JSON_SOURCE] <= 1
				&& optional(record.edges[0], Kind::Source)
				&& optional(record.edges[1], Kind::Instruction)
				&& module::valid_subscribers(
					heap,
					record.edges[module::SUBSCRIBERS],
				)
				&& optional(record.edges[module::FIRST_IMPORT], Kind::Import)
				&& optional(record.edges[4], Kind::Import)
		}
		Kind::Activation => {
			(if record.data[0] == PROMISE_ACTIVATION {
				is(record.edges[lexical::ACT_SCOPE], Kind::Promise)
			} else {
				optional(record.edges[lexical::ACT_SCOPE], Kind::Environment)
			}) && match record.data[0] {
				0 => record.edges[..4].iter().all(|&edge| edge == Id::NONE),
				ASYNC_ACTIVATION => {
					lexical::is_receiver(heap, record.edges[0])
						&& (record.edges[1] == Id::NONE
							|| object::from_id(heap, record.edges[1]).is_some())
						&& record.edges[2] == Id::NONE
						&& optional(record.edges[3], Kind::Operand)
				}
				ASYNC_GENERATOR_ACTIVATION => {
					is(record.edges[0], Kind::AsyncGenerator)
						&& record.edges[1..4]
							.iter()
							.all(|&edge| edge == Id::NONE)
				}
				SCRIPT_ACTIVATION | PROMISE_ACTIVATION
				| GENERATOR_ACTIVATION => {
					optional(record.edges[0], Kind::Activation)
						&& stack(record.edges[1])
						&& heap.get(record.edges[2]).is_some_and(|entry| {
							entry.kind == Kind::Instruction
								&& matches!(
									Op::decode(entry.data[0]),
									Some(Op::Call | Op::Construct)
								)
						})
						&& is(record.edges[3], Kind::Native)
						&& (record.data[0] != GENERATOR_ACTIVATION
							|| native::generator_context(
								heap,
								heap.read(record.edges[3]),
							)
							.and_then(|context| heap.get(context))
							.is_some_and(
								|context| {
									context.kind == Kind::GeneratorContext
										&& context.data[0] == generator::RUNNING
								},
							))
				}
				_ => false,
			}
		}
		Kind::Function => {
			record.data[0] <= 1
				&& (record.data[lexical::FUNCTION_INTRINSIC] == 0
					|| record.data[lexical::FUNCTION_INTRINSIC] == 1
						&& record.data[0] == 0
						&& record.data[lexical::METHOD_CLOSURE] == 1
						&& record.data[lexical::ARROW_CLOSURE] == 0)
				&& record.data[object::NON_EXTENSIBLE] <= 1
				&& record.data[lexical::ARROW_CLOSURE] <= 1
				&& record.data[lexical::METHOD_CLOSURE] <= 1
				&& record.data[lexical::PROTOTYPE_READONLY] <= 1
				&& (record.data[lexical::GENERATOR_CLOSURE] == 0
					|| record.data[lexical::GENERATOR_CLOSURE] == 1
						&& record.data[lexical::ARROW_CLOSURE] == 0
						&& record.data[lexical::FUNCTION_INTRINSIC] == 0)
				&& record.data[lexical::CLASS_CLOSURE]
					<= u8::from(lexical::is_constructor(record))
				&& if record.data[lexical::CLASS_CLOSURE] == 1
					&& is(
						record.edges[lexical::FUNCTION_PROTOTYPE],
						Kind::ClassHeritage,
					) {
					true
				} else if record.data[lexical::ARROW_CLOSURE] != 0 {
					lexical::is_receiver(
						heap,
						record.edges[lexical::CAPTURED_THIS],
					)
				} else if lexical::generator_method(record) {
					is(
						record.edges[lexical::FUNCTION_PROTOTYPE],
						Kind::GeneratorMethod,
					)
				} else if lexical::has_own_prototype(record) {
					optional(
						record.edges[lexical::CAPTURED_THIS],
						Kind::Operand,
					)
				} else if record.data[lexical::METHOD_CLOSURE] != 0 {
					record.edges[4] == Id::NONE
						|| object::from_id(heap, record.edges[4]).is_some()
				} else {
					record.edges[lexical::CAPTURED_THIS] == Id::NONE
				}
				&& is(record.edges[0], Kind::Instruction)
				&& optional(record.edges[1], Kind::Environment)
				&& optional(record.edges[2], Kind::Code)
				&& optional(
					record.edges[object::FUNCTION_PROPERTIES],
					Kind::Property,
				)
		}
		Kind::Handler => {
			stack(record.edges[0])
				&& match record.data[0] {
					LOOP_HANDLER => {
						crate::compiler::branch_target(heap, record.edges[4])
							== Some(Op::EnterLoop)
					}
					LABEL_HANDLER => {
						crate::compiler::branch_target(heap, record.edges[4])
							== Some(Op::EnterLabel)
					}
					_ => true,
				}
				&& match record.data[0] {
					BINDING_ITERATOR_HANDLER => {
						optional(record.edges[1], Kind::Instruction)
					}
					ARRAY_ITERATOR_HANDLER => is(record.edges[1], Kind::Object),
					ARRAY_JOIN_HANDLER => is(record.edges[1], Kind::Array),
					ITERATOR_HELPER_HANDLER => {
						is(record.edges[1], Kind::IteratorHelper)
					}
					REGEXP_ITERATOR_HANDLER => {
						is(record.edges[1], Kind::RegExpIterator)
					}
					IMPORT_REJECTION_HANDLER => {
						heap.get(record.edges[1]).is_some_and(|instruction| {
							instruction.kind == Kind::Instruction
								&& instruction.data[0]
									== Op::DynamicImport as u8
						})
					}
					_ => is(record.edges[1], Kind::Instruction),
				}
				&& match record.data[0] {
					THENABLE_GETTER_HANDLER => {
						optional(record.edges[2], Kind::Native)
							|| is(record.edges[2], Kind::ThenableLookup)
					}
					PROMISE_REJECTION_HANDLER => {
						is(record.edges[2], Kind::PromiseStatic)
							|| is(record.edges[2], Kind::PromiseCombinator)
					}
					REACTION_REJECTION_HANDLER => {
						is(record.edges[2], Kind::PromiseCapability)
					}
					IMPORT_REJECTION_HANDLER => {
						let slot = record.edges[2];
						is(slot, Kind::Operand)
							&& heap.get(record.edges[0]).is_some_and(|top| {
								if heap.read(record.edges[1]).data
									[compiler::IMPORT_OPTIONS]
									== 0
								{
									record.edges[0] == slot
								} else {
									top.kind == Kind::Operand
										&& top.edges[0] == slot
								}
							})
					}
					_ => optional(record.edges[2], Kind::Environment),
				}
				&& match record.data[0] {
					CATCH_HANDLER
					| FINALLY_HANDLER
					| ARRAY_ITERATOR_HANDLER
					| ARRAY_JOIN_HANDLER
					| ITERATOR_HELPER_HANDLER
					| REGEXP_ITERATOR_HANDLER
					| IMPORT_REJECTION_HANDLER
					| LABEL_HANDLER
					| REACTION_REJECTION_HANDLER
					| ASYNC_FROM_SYNC_HANDLER => record.edges[3] == Id::NONE,
					THENABLE_GETTER_HANDLER => {
						is(record.edges[3], Kind::ThenableLookup)
					}
					PROMISE_REJECTION_HANDLER => {
						is(record.edges[3], Kind::Native)
					}
					LOOP_HANDLER => is(record.edges[3], Kind::Instruction),
					SWITCH_HANDLER => {
						record.data[SWITCH_MATCHED] <= 1
							&& is(record.edges[SWITCH_SELECTOR], Kind::Operand)
							&& optional(
								record.edges[SWITCH_DEFAULT_BODY],
								Kind::Instruction,
							)
					}
					BINDING_ITERATOR_HANDLER => {
						record.edges[3] == Id::NONE
							&& heap.get(record.edges[0]).is_some_and(|entry| {
								entry.kind == Kind::GeneratorDelegation
									|| crate::iteration::protocol(entry)
										.is_some()
							})
					}
					ITERATOR_CLOSE_HANDLER => {
						(record.data[DELAY_CLOSE_REJECTION] == 0
							|| record.data[DELAY_CLOSE_REJECTION] == 1
								&& catchable(record.data[HANDLER_RESULT]))
							&& heap.get(record.edges[0]).is_some_and(
								|handler| {
									handler.kind == Kind::Handler
										&& (handler.data[0]
											== BINDING_ITERATOR_HANDLER
											|| handler.data[0] == LOOP_HANDLER
												&& record.data[HANDLER_RESULT]
													!= BINDING_COMPLETE)
								},
							)
							&& heap.get(record.edges[1]).is_some_and(
								|instruction| {
									instruction.kind == Kind::Instruction
										&& instruction.data[0]
											== Op::CloseIteration as u8
								},
							)
							&& match record.data[HANDLER_RESULT] {
								THROW => is(record.edges[3], Kind::Operand),
								RETURN_COMPLETION => {
									optional(record.edges[3], Kind::Operand)
								}
								BREAK_COMPLETION | CONTINUE_COMPLETION => {
									is(record.edges[3], Kind::Branch)
								}
								phase => {
									(phase == BINDING_COMPLETE
										|| catchable(phase))
										&& record.edges[3] == Id::NONE
								}
							}
					}
					FINALLY_COMPLETION => match record.data[HANDLER_RESULT] {
						THROW => is(record.edges[3], Kind::Operand),
						RETURN_COMPLETION => {
							optional(record.edges[3], Kind::Operand)
						}
						BREAK_COMPLETION | CONTINUE_COMPLETION => {
							is(record.edges[3], Kind::Branch)
						}
						phase => {
							(phase == 0 || catchable(phase))
								&& record.edges[3] == Id::NONE
						}
					},
					_ => false,
				}
		}
		Kind::ErrorObject => error::valid(heap, record),
		_ => unreachable!(),
	}
}
