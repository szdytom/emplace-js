use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, combinator, evaluation, intrinsic, module, promise, thenable,
};

const NEXT: usize = 0;
const ORIGIN: usize = 1;
const TARGET: usize = 2;
const ON_FULFILLED: usize = 3;
const ON_REJECTED: usize = 4;

const QUEUE_HEAD: usize = 0;
const QUEUE_TAIL: usize = 1;
const READY_AWAIT: usize = 2;

const THEN: u8 = 0;
const AWAIT: u8 = 1;
const FORWARD: u8 = 2;
const ADOPT: u8 = 3;
const FINALLY: u8 = 4;
const AFTER_FINALLY: u8 = 5;
const COMBINATOR: u8 = 6;
const THENABLE: u8 = 7;

pub(crate) fn reserve_queue(
	heap: &mut Heap<'_>,
	count: u32,
) -> Result<(), MemoryError> {
	heap.require(count + u32::from(heap.reactions() == Id::NONE))?;
	if heap.reactions() == Id::NONE {
		let queue = heap.allocate(Record::new(Kind::ReactionQueue))?;
		heap.attach_reactions(queue);
	}
	Ok(())
}

pub(crate) fn subscribe_combinator(
	heap: &mut Heap<'_>,
	group: Id,
	position: Id,
	value: Record,
) -> Result<(), MemoryError> {
	let origin = if value.data[0] == intrinsic::PROMISE {
		value.edges[1]
	} else {
		let promise = heap.allocate(Record::new(Kind::Promise))?;
		promise::settle_value(heap, promise, value, false);
		promise
	};
	let mut reaction = Record::new(Kind::Reaction);
	reaction.data[0] = COMBINATOR;
	reaction.edges[ORIGIN] = origin;
	reaction.edges[TARGET] = group;
	reaction.edges[ON_FULFILLED] = position;
	let id = heap.allocate(reaction)?;
	attach(heap, id, origin);
	Ok(())
}

pub(crate) fn queue(heap: &mut Heap<'_>, head: Id, tail: Id) {
	let queue_id = heap.reactions();
	let mut queue = heap.read(queue_id);
	if let Some(mut previous) = heap.get(queue.edges[QUEUE_TAIL]) {
		previous.edges[NEXT] = head;
		heap.write(queue.edges[QUEUE_TAIL], previous);
	} else {
		queue.edges[QUEUE_HEAD] = head;
	}
	queue.edges[QUEUE_TAIL] = tail;
	heap.write(queue_id, queue);
}

fn enqueue_one(heap: &mut Heap<'_>, id: Id) {
	let mut reaction = heap.read(id);
	reaction.edges[NEXT] = Id::NONE;
	heap.write(id, reaction);
	queue(heap, id, id);
}

fn attach(heap: &mut Heap<'_>, id: Id, origin: Id) {
	let mut reaction = heap.read(id);
	reaction.edges[NEXT] = Id::NONE;
	heap.write(id, reaction);
	match heap.get(origin) {
		Some(mut promise) if promise.data[0] == promise::UNSETTLED => {
			if let Some(mut previous) =
				heap.get(promise.edges[promise::LAST_REACTION])
			{
				previous.edges[NEXT] = id;
				heap.write(promise.edges[promise::LAST_REACTION], previous);
			} else {
				promise.edges[promise::FIRST_REACTION] = id;
			}
			promise.edges[promise::LAST_REACTION] = id;
			heap.write(origin, promise);
		}
		_ => queue(heap, id, id),
	}
}

fn callback(candidate: Option<Record>) -> Option<Record> {
	candidate
		.filter(|&value| intrinsic::callable(value))
		.map(|mut value| {
			value.edges[0] = Id::NONE;
			value.edges[2] = Id::NONE;
			value.data[2] = 0;
			value
		})
}

pub(crate) fn then(
	heap: &mut Heap<'_>,
	origin: Id,
	args: Id,
	method: intrinsic::Builtin,
) -> Result<Id, MemoryError> {
	let first = heap.get(args);
	let second = first.and_then(|value| heap.get(value.edges[0]));
	let (fulfilled, rejected) = match method {
		intrinsic::Builtin::PromiseThen => (callback(first), callback(second)),
		intrinsic::Builtin::PromiseCatch => (None, callback(first)),
		intrinsic::Builtin::PromiseFinally => (callback(first), None),
		_ => unreachable!(),
	};
	reserve_queue(
		heap,
		2 + u32::from(fulfilled.is_some()) + u32::from(rejected.is_some()),
	)?;
	let child = heap.allocate(Record::new(Kind::Promise))?;
	let mut reaction = Record::new(Kind::Reaction);
	if matches!(method, intrinsic::Builtin::PromiseFinally)
		&& fulfilled.is_some()
	{
		reaction.data[0] = FINALLY;
	}
	reaction.edges[ORIGIN] = origin;
	reaction.edges[TARGET] = child;
	if let Some(fulfilled) = fulfilled {
		reaction.edges[ON_FULFILLED] = heap.allocate(fulfilled)?;
	}
	if let Some(rejected) = rejected {
		reaction.edges[ON_REJECTED] = heap.allocate(rejected)?;
	}
	let id = heap.allocate(reaction)?;
	attach(heap, id, origin);
	Ok(child)
}

pub(crate) fn wait(
	heap: &mut Heap<'_>,
	task: Id,
	operand: Record,
) -> Result<(), MemoryError> {
	reserve_queue(heap, 1)?;
	let mut reaction = Record::new(Kind::Reaction);
	reaction.data[0] = AWAIT;
	reaction.edges[TARGET] = task;
	let origin = if operand.data[0] == intrinsic::PROMISE {
		operand.edges[1]
	} else {
		Id::NONE
	};
	reaction.edges[ORIGIN] = origin;
	let id = heap.allocate(reaction)?;
	attach(heap, id, origin);
	Ok(())
}

pub(crate) fn complete(
	heap: &mut Heap<'_>,
	reaction: Id,
	value: Record,
	lookup: &mut Id,
) -> Result<thenable::Step, MemoryError> {
	let reaction = heap.read(reaction);
	if reaction.data[0] != FINALLY {
		return thenable::resolve(heap, reaction.edges[TARGET], value, lookup);
	}
	let origin = if *lookup != Id::NONE {
		match thenable::step(heap, *lookup)? {
			thenable::Step::Done(origin) => origin,
			pending => return Ok(pending),
		}
	} else if value.data[0] == intrinsic::PROMISE {
		value.edges[1]
	} else if let Some((receiver, property)) = thenable::probe(heap, value) {
		*lookup = thenable::wrap(heap, receiver, property)?;
		return Ok(thenable::Step::Pending);
	} else {
		Id::NONE
	};
	heap.require(3 + u32::from(origin == Id::NONE))?;
	let origin = if origin == Id::NONE {
		let promise = heap.allocate(Record::new(Kind::Promise))?;
		promise::settle_value(heap, promise, value, false);
		promise
	} else {
		origin
	};
	let intermediate = heap.allocate(Record::new(Kind::Promise))?;
	let mut next = Record::new(Kind::Reaction);
	next.data[0] = AFTER_FINALLY;
	next.edges[ORIGIN] = origin;
	next.edges[TARGET] = intermediate;
	next.edges[ON_FULFILLED] = reaction.edges[ORIGIN];
	let id = heap.allocate(next)?;
	attach(heap, id, origin);
	resolve(heap, reaction.edges[TARGET], promise::operand(intermediate))?;
	Ok(thenable::Step::Done(reaction.edges[TARGET]))
}

pub(crate) fn resolve(
	heap: &mut Heap<'_>,
	target: Id,
	value: Record,
) -> Result<(), MemoryError> {
	if value.data[0] != intrinsic::PROMISE {
		promise::settle_value(heap, target, value, false);
		return Ok(());
	}
	let origin = value.edges[1];
	if target == origin {
		promise::reject_phase(
			heap,
			target,
			evaluation::TYPE,
			Record::new(Kind::Promise),
		);
		return Ok(());
	}
	reserve_queue(heap, 1)?;
	let mut new = Record::new(Kind::Reaction);
	new.data[0] = ADOPT;
	new.edges[ORIGIN] = origin;
	new.edges[TARGET] = target;
	let id = heap.allocate(new)?;
	enqueue_one(heap, id);
	promise::mark_resolved(heap, target);
	Ok(())
}

pub(crate) fn enqueue_thenable(
	heap: &mut Heap<'_>,
	target: Id,
	receiver: Id,
	mut callback: Record,
) -> Result<(), MemoryError> {
	reserve_queue(heap, 2)?;
	callback.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut callback);
	let mut reaction = Record::new(Kind::Reaction);
	reaction.data[0] = THENABLE;
	reaction.edges[ORIGIN] = receiver;
	reaction.edges[TARGET] = target;
	reaction.edges[ON_FULFILLED] = heap.allocate(callback)?;
	let reaction = heap.allocate(reaction)?;
	enqueue_one(heap, reaction);
	promise::mark_resolved(heap, target);
	Ok(())
}

pub(crate) fn fail(heap: &mut Heap<'_>, reaction: Id, job: Record) {
	let reaction = heap.read(reaction);
	let target = reaction.edges[TARGET];
	if reaction.data[0] == THENABLE {
		let resolver = reaction.edges[ON_REJECTED];
		if promise::unresolved_target(heap, resolver).is_none() {
			return;
		}
		promise::claim_resolver(heap, resolver);
	}
	evaluation::reject_job_result(heap, target, job);
}

pub(crate) fn ready(heap: &Heap<'_>) -> bool {
	heap.get(heap.reactions())
		.is_some_and(|queue| queue.edges[QUEUE_HEAD] != Id::NONE)
}

pub(crate) fn priority(heap: &Heap<'_>) -> Id {
	heap.get(heap.reactions())
		.map_or(Id::NONE, |queue| queue.edges[READY_AWAIT])
}

pub(crate) fn clear_priority(heap: &mut Heap<'_>) {
	let id = heap.reactions();
	let mut queue = heap.read(id);
	queue.edges[READY_AWAIT] = Id::NONE;
	heap.write(id, queue);
}

fn pop(heap: &mut Heap<'_>, mut queue: Record, head: Record) {
	queue.edges[QUEUE_HEAD] = head.edges[NEXT];
	if head.edges[NEXT] == Id::NONE {
		queue.edges[QUEUE_TAIL] = Id::NONE;
	}
	heap.write(heap.reactions(), queue);
}

pub(crate) fn run_ready(
	heap: &mut Heap<'_>,
	graph: &mut Record,
	code: Id,
) -> Result<(), MemoryError> {
	let queue_id = heap.reactions();
	let mut queue = heap.read(queue_id);
	let head_id = queue.edges[QUEUE_HEAD];
	let mut reaction = heap.read(head_id);
	let target = reaction.edges[TARGET];
	match reaction.data[0] {
		AWAIT => {
			evaluation::release_await(heap, target);
			queue.edges[READY_AWAIT] = target;
			pop(heap, queue, reaction);
		}
		ADOPT => {
			pop(heap, queue, reaction);
			reaction.data[0] = FORWARD;
			heap.write(head_id, reaction);
			attach(heap, head_id, reaction.edges[ORIGIN]);
		}
		FORWARD | AFTER_FINALLY => {
			let mut origin = heap.read(reaction.edges[ORIGIN]);
			if reaction.data[0] == AFTER_FINALLY
				&& origin.data[0] == promise::FULFILLED
			{
				origin = heap.read(reaction.edges[ON_FULFILLED]);
			}
			pop(heap, queue, reaction);
			promise::forward(heap, target, origin);
		}
		COMBINATOR => {
			let origin = heap.read(reaction.edges[ORIGIN]);
			combinator::settle(
				heap,
				target,
				reaction.edges[ON_FULFILLED],
				origin,
			)?;
			pop(heap, heap.read(queue_id), heap.read(head_id));
		}
		THENABLE => {
			heap.require(11)?;
			let resolver = promise::resolver(heap, target)?;
			let receiver =
				crate::object::from_id(heap, reaction.edges[ORIGIN]).unwrap();
			let callback = heap.read(reaction.edges[ON_FULFILLED]);
			let job = evaluation::allocate_thenable_job(
				heap, code, callback, receiver, resolver,
			)?;
			reaction.edges[ON_REJECTED] = resolver;
			heap.write(head_id, reaction);
			module::activate_reaction(heap, graph, job, head_id)?;
			pop(heap, queue, reaction);
		}
		THEN | FINALLY => {
			let origin = heap.read(reaction.edges[ORIGIN]);
			let finally = reaction.data[0] == FINALLY;
			let callback = if finally || origin.data[0] == promise::FULFILLED {
				ON_FULFILLED
			} else {
				ON_REJECTED
			};
			if let Some(callable) = heap.get(reaction.edges[callback]) {
				let error = !finally
					&& origin.data[0] == promise::REJECTED
					&& origin.data[1] != evaluation::THROW;
				heap.require(5 + u32::from(!finally) + u32::from(error))?;
				let argument = if finally {
					None
				} else if error {
					Some(evaluation::error_argument(
						heap,
						origin.data[1],
						origin,
					)?)
				} else {
					Some(promise::result(origin))
				};
				let job = evaluation::allocate_reaction_job(
					heap, code, callable, argument,
				)?;
				module::activate_reaction(heap, graph, job, head_id)?;
				pop(heap, queue, reaction);
			} else {
				pop(heap, queue, reaction);
				promise::forward(heap, target, origin);
			}
		}
		_ => unreachable!(),
	}
	Ok(())
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|item| item.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Reaction => {
			if record.data[0] == THENABLE {
				return optional(record.edges[NEXT], Kind::Reaction)
					&& crate::object::from_id(heap, record.edges[ORIGIN])
						.is_some()
					&& is(record.edges[TARGET], Kind::Promise)
					&& heap.get(record.edges[ON_FULFILLED]).is_some_and(
						|value| {
							value.kind == Kind::Operand
								&& intrinsic::callable(value)
						},
					)
					&& optional(
						record.edges[ON_REJECTED],
						Kind::PromiseResolver,
					);
			}
			optional(record.edges[NEXT], Kind::Reaction)
				&& if record.data[0] == AWAIT {
					optional(record.edges[ORIGIN], Kind::Promise)
						&& is(record.edges[TARGET], Kind::ModuleTask)
				} else if record.data[0] == COMBINATOR {
					is(record.edges[ORIGIN], Kind::Promise)
						&& is(record.edges[TARGET], Kind::PromiseCombinator)
				} else {
					matches!(
						record.data[0],
						THEN | FORWARD | ADOPT | FINALLY | AFTER_FINALLY
					) && is(record.edges[ORIGIN], Kind::Promise)
						&& is(record.edges[TARGET], Kind::Promise)
				}
				&& if record.data[0] == AFTER_FINALLY {
					is(record.edges[ON_FULFILLED], Kind::Promise)
				} else if record.data[0] == COMBINATOR {
					combinator::valid_position(
						heap,
						record.edges[TARGET],
						record.edges[ON_FULFILLED],
					)
				} else {
					optional(record.edges[ON_FULFILLED], Kind::Operand)
				}
				&& optional(record.edges[ON_REJECTED], Kind::Operand)
		}
		Kind::ReactionQueue => {
			valid_list(heap, record.edges[QUEUE_HEAD], record.edges[QUEUE_TAIL])
				&& optional(record.edges[READY_AWAIT], Kind::ModuleTask)
		}
		_ => unreachable!(),
	}
}

pub(crate) fn valid_list(heap: &Heap<'_>, mut cursor: Id, tail: Id) -> bool {
	let mut last = Id::NONE;
	for _ in 0..heap.end() {
		if cursor == Id::NONE {
			break;
		}
		let Some(record) = heap
			.get(cursor)
			.filter(|record| record.kind == Kind::Reaction)
		else {
			return false;
		};
		last = cursor;
		cursor = record.edges[NEXT];
	}
	cursor == Id::NONE && last == tail
}
