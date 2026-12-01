use crate::heap::{Heap, Id, Kind, Record};
use crate::{Interpreter, MemoryError, Value, evaluation, module};

const PENDING_HOST: usize = 4;
const HOST_SERIAL: usize = 16;

pub(crate) const UNSETTLED: u8 = 0;
pub(crate) const FULFILLED: u8 = 1;
pub(crate) const REJECTED: u8 = 2;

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
				let mut promise = Record::new(Kind::Promise);
				if reject {
					promise.data[0] = REJECTED;
					promise.data[1] = evaluation::THROW;
				} else {
					promise.data[0] = FULFILLED;
				}
				value.encode(&mut promise);
				self.heap.write(completion.edges[1], promise);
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
		Kind::HostCompletion => {
			record.number(0) != 0
				&& (record.edges[0] == Id::NONE
					|| is(record.edges[0], Kind::HostCompletion))
				&& is(record.edges[1], Kind::Promise)
		}
		Kind::Promise => match record.data[0] {
			UNSETTLED => record.edges[0] == Id::NONE,
			FULFILLED if record.edges[0] == Id::NONE => {
				Value::decode(&record).is_some()
			}
			FULFILLED => is(record.edges[0], Kind::Evaluation),
			REJECTED => {
				evaluation::is_error(record.data[1])
					&& record.edges[0] == Id::NONE
					&& (record.data[1] != evaluation::THROW
						|| Value::decode(&record).is_some())
			}
			_ => false,
		},
		_ => unreachable!(),
	}
}
