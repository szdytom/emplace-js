use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	Interpreter, MemoryError, Value, evaluation, intrinsic, linking, module,
	object, syntax,
};

const PENDING_HOST: usize = 4;
const HOST_SERIAL: usize = 16;

pub(crate) const UNSETTLED: u8 = 0;
pub(crate) const FULFILLED: u8 = 1;
pub(crate) const REJECTED: u8 = 2;
const RESOLVING: usize = 4;

/// Identifies a host completion within an interpreter and its snapshots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostCompletionId(pub u64);

/// A host completion identifier did not match a pending request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostCompletionError;

impl Interpreter<'_> {
	/// Lists the promises for which the host can still submit completions.
	///
	/// The same identifiers are available after restoring a snapshot.
	pub fn pending_host_completions(
		&self,
	) -> impl Iterator<Item = HostCompletionId> {
		let mut next = self.heap.read(self.root).edges[PENDING_HOST];
		core::iter::from_fn(move || {
			let record = self.heap.get(next)?;
			next = record.edges[0];
			Some(completion_id(&record))
		})
	}

	/// Fulfills the promise associated with a pending request.
	pub fn resolve_host_completion(
		&mut self,
		id: HostCompletionId,
		value: Value,
	) -> Result<(), HostCompletionError> {
		self.settle_host_completion(id, value, false)
	}

	/// Rejects the promise associated with a pending request.
	pub fn reject_host_completion(
		&mut self,
		id: HostCompletionId,
		reason: Value,
	) -> Result<(), HostCompletionError> {
		self.settle_host_completion(id, reason, true)
	}

	fn settle_host_completion(
		&mut self,
		id: HostCompletionId,
		value: Value,
		reject: bool,
	) -> Result<(), HostCompletionError> {
		let mut owner = self.root;
		let mut record = self.heap.read(owner);
		let mut edge = PENDING_HOST;
		while let Some(completion) = self.heap.get(record.edges[edge]) {
			if completion_id(&completion) == id {
				let mut operand = Record::new(Kind::Operand);
				value.encode(&mut operand);
				settle_value(
					&mut self.heap,
					completion.edges[1],
					operand,
					reject,
				);
				record.edges[edge] = completion.edges[0];
				self.heap.write(owner, record);

				let graph_id = self.heap.read(self.root).edges[module::GRAPH];
				let mut graph = self.heap.read(graph_id);
				module::reset_scan(&mut graph);
				self.heap.write(graph_id, graph);
				return Ok(());
			}
			owner = record.edges[edge];
			record = completion;
			edge = 0;
		}
		Err(HostCompletionError)
	}
}

pub(crate) fn has_pending(heap: &Heap<'_>, root: Id) -> bool {
	heap.read(root).edges[PENDING_HOST] != Id::NONE
}

pub(crate) fn completion_id(completion: &Record) -> HostCompletionId {
	HostCompletionId(completion.number(0))
}

pub(crate) fn reserve(
	heap: &mut Heap<'_>,
	root_id: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut root = heap.read(root_id);
	let id = root.number(HOST_SERIAL).wrapping_add(1);
	let mut completion = Record::new(Kind::HostCompletion);
	completion.edges[1] = heap.allocate(Record::new(Kind::Promise))?;
	completion.set_number(0, id);
	let slot = heap.allocate(completion)?;
	root.set_number(HOST_SERIAL, id);
	heap.write(root_id, root);
	Ok(slot)
}

pub(crate) fn publish(heap: &mut Heap<'_>, root_id: Id, id: Id) -> Id {
	let mut root = heap.read(root_id);
	let mut completion = heap.read(id);
	completion.edges[0] = root.edges[PENDING_HOST];
	root.edges[PENDING_HOST] = id;
	heap.write(id, completion);
	heap.write(root_id, root);
	completion.edges[1]
}

pub(crate) const FIRST_REACTION: usize = 1;
pub(crate) const LAST_REACTION: usize = 2;
pub(crate) const PROPERTIES: usize = 3;
const PROTOTYPE: usize = 4;
const CUSTOM_PROTOTYPE: usize = 25;

pub(crate) fn prototype_override(record: Record) -> Option<Id> {
	(record.data[CUSTOM_PROTOTYPE] != 0).then_some(record.edges[PROTOTYPE])
}

pub(crate) fn set_prototype(record: &mut Record, prototype: Id) {
	record.data[CUSTOM_PROTOTYPE] = 1;
	record.edges[PROTOTYPE] = prototype;
}

pub(crate) fn operand(id: Id) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.data[0] = intrinsic::PROMISE;
	value.edges[1] = id;
	value
}

pub(crate) fn result(promise: Record) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.data[0] = promise.data[2];
	value.data[1] = promise.data[3];
	value.data[3] = promise.data[6];
	value.data[7..24].copy_from_slice(&promise.data[7..24]);
	value.edges[1] = promise.edges[0];
	value
}

pub(crate) fn already_resolved(heap: &Heap<'_>, id: Id) -> bool {
	let promise = heap.read(id);
	promise.data[0] != UNSETTLED || promise.data[RESOLVING] != 0
}

pub(crate) fn mark_resolved(heap: &mut Heap<'_>, id: Id) {
	let mut promise = heap.read(id);
	promise.data[RESOLVING] = 1;
	heap.write(id, promise);
}

pub(crate) fn resolver(
	heap: &mut Heap<'_>,
	promise: Id,
) -> Result<Id, MemoryError> {
	let mut cell = Record::new(Kind::PromiseResolver);
	cell.edges[0] = promise;
	heap.allocate(cell)
}

pub(crate) fn unresolved_target(heap: &Heap<'_>, resolver: Id) -> Option<Id> {
	let cell = heap.read(resolver);
	let target = cell.edges[0];
	(cell.data[0] == 0 && heap.read(target).data[0] == UNSETTLED)
		.then_some(target)
}

pub(crate) fn claim_resolver(heap: &mut Heap<'_>, resolver: Id) {
	let mut cell = heap.read(resolver);
	cell.data[0] = 1;
	heap.write(resolver, cell);
}

pub(crate) fn resolving_function(
	id: Id,
	function: intrinsic::Builtin,
) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.data[0] = intrinsic::BUILTIN_FUNCTION;
	value.data[1] = function as u8;
	value.edges[1] = id;
	value
}

pub(crate) fn with_resolvers(
	heap: &mut Heap<'_>,
) -> Result<Record, MemoryError> {
	heap.require(9)?;
	let promise = heap.allocate(Record::new(Kind::Promise))?;
	let resolver = resolver(heap, promise)?;
	let object = heap.allocate(Record::new(Kind::Object))?;
	for (name, value) in [
		("promise", operand(promise)),
		(
			"resolve",
			resolving_function(
				resolver,
				intrinsic::Builtin::PromiseResolveFunction,
			),
		),
		(
			"reject",
			resolving_function(
				resolver,
				intrinsic::Builtin::PromiseRejectFunction,
			),
		),
	] {
		let key = linking::Name {
			cursor: syntax::store_source(heap, name, 0)?,
			offset: 0,
			length: name.len() as u32,
		};
		object::set_property(heap, object, Id::NONE, key, value)?;
	}
	Ok(object::ordinary(object))
}

fn publish_result(heap: &mut Heap<'_>, id: Id, mut result: Record) {
	let previous = heap.read(id);
	let first = previous.edges[FIRST_REACTION];
	let last = previous.edges[LAST_REACTION];
	result.edges[FIRST_REACTION] = Id::NONE;
	result.edges[LAST_REACTION] = Id::NONE;
	result.edges[PROPERTIES] = previous.edges[PROPERTIES];
	result.edges[PROTOTYPE] = previous.edges[PROTOTYPE];
	result.data[CUSTOM_PROTOTYPE] = previous.data[CUSTOM_PROTOTYPE];
	result.data[object::NON_EXTENSIBLE] = previous.data[object::NON_EXTENSIBLE];
	heap.write(id, result);
	if first != Id::NONE {
		crate::reaction::queue(heap, first, last);
	}
}

pub(crate) fn settle_value(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
	reject: bool,
) {
	let mut promise = Record::new(Kind::Promise);
	promise.data[0] = if reject { REJECTED } else { FULFILLED };
	promise.data[1] = if reject { evaluation::THROW } else { 0 };
	promise.data[2] = value.data[0];
	promise.data[3] = value.data[1];
	promise.data[6] = value.data[3];
	promise.data[7..24].copy_from_slice(&value.data[7..24]);
	promise.edges[0] = value.edges[1];
	publish_result(heap, id, promise);
}

pub(crate) fn reject_phase(
	heap: &mut Heap<'_>,
	id: Id,
	phase: u8,
	source: Record,
) {
	let mut result = Record::new(Kind::Promise);
	result.data[0] = REJECTED;
	result.data[1] = phase;
	result.data[4..16].copy_from_slice(&source.data[4..16]);
	publish_result(heap, id, result);
}

pub(crate) fn forward(heap: &mut Heap<'_>, id: Id, origin: Record) {
	publish_result(heap, id, origin);
}

pub(crate) fn valid_pending(heap: &Heap<'_>, root: Record) -> bool {
	let mut next = root.edges[PENDING_HOST];
	for _ in 0..heap.end() {
		let Some(completion) = heap.get(next) else {
			return next == Id::NONE;
		};
		if completion.kind != Kind::HostCompletion
			|| completion.number(0) > root.number(HOST_SERIAL)
			|| heap.get(completion.edges[1]).is_none_or(|promise| {
				promise.kind != Kind::Promise || promise.data[0] != UNSETTLED
			}) {
			return false;
		}
		next = completion.edges[0];
	}
	next == Id::NONE
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|slot| slot.kind == kind);
	match record.kind {
		Kind::PromiseResolver => {
			is(record.edges[0], Kind::Promise) && record.data[0] <= 1
		}
		Kind::HostCompletion => {
			record.number(0) != 0
				&& (record.edges[0] == Id::NONE
					|| is(record.edges[0], Kind::HostCompletion))
				&& is(record.edges[1], Kind::Promise)
		}
		Kind::Promise => {
			record.data[CUSTOM_PROTOTYPE] <= 1
				&& record.data[object::NON_EXTENSIBLE] <= 1
				&& (record.edges[PROPERTIES] == Id::NONE
					|| is(record.edges[PROPERTIES], Kind::Property))
				&& (record.edges[PROTOTYPE] == Id::NONE
					|| record.data[CUSTOM_PROTOTYPE] == 1
						&& object::from_id(heap, record.edges[PROTOTYPE])
							.is_some_and(object::stores_properties))
				&& (match record.data[0] {
					UNSETTLED => {
						record.edges[0] == Id::NONE
							&& record.data[RESOLVING] <= 1
							&& crate::reaction::valid_list(
								heap,
								record.edges[FIRST_REACTION],
								record.edges[LAST_REACTION],
							)
					}
					FULFILLED => valid_value(heap, record),
					REJECTED if record.data[1] == evaluation::THROW => {
						valid_value(heap, record)
					}
					REJECTED => {
						evaluation::is_error(record.data[1])
							&& record.edges[0] == Id::NONE
					}
					_ => false,
				})
				&& (record.data[0] == UNSETTLED
					|| record.edges[FIRST_REACTION] == Id::NONE
						&& record.edges[LAST_REACTION] == Id::NONE)
		}
		_ => unreachable!(),
	}
}

fn valid_value(heap: &Heap<'_>, promise: Record) -> bool {
	let value = result(promise);
	Value::decode(&value).is_some() && intrinsic::valid_operand(heap, value)
}
