use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, evaluation, export_resolution, intrinsic, lexical, linking,
	object, promise, reaction, syntax,
};

const TARGET: usize = 0;
const RECEIVER: usize = 1;
const PROPERTY: usize = 2;
const OWNER: usize = 3;
const METHOD: usize = 4;
const SEARCH: u8 = 0;
const DONE: u8 = 1;
const RECEIVED: u8 = 2;

pub(crate) enum Step {
	Pending,
	Read(Read),
	Done(Id),
}

pub(crate) enum Read {
	Getter { getter: Record, receiver: Record },
	Proxy { target: Record, receiver: Record },
}

impl Read {
	pub(crate) fn call_slots(&self) -> u32 {
		match self {
			Self::Getter { .. } => 5,
			Self::Proxy { .. } => 10,
		}
	}
}

pub(crate) fn probe(heap: &Heap<'_>, value: Record) -> Option<(Id, Id)> {
	let receiver = object::operand_id(value)?;
	if value.data[0] == intrinsic::MODULE_NAMESPACE {
		return Some((receiver, Id::NONE));
	}
	let owner = heap.read(receiver);
	let property = object::first_property(owner);
	(matches!(value.data[0], intrinsic::PROMISE | intrinsic::PROXY)
		|| property != Id::NONE
		|| object::known_prototype(heap, owner) != Id::NONE)
		.then_some((receiver, property))
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	target: Id,
	receiver: Id,
	property: Id,
) -> Result<Id, MemoryError> {
	let mut lookup = Record::new(Kind::ThenableLookup);
	lookup.edges[TARGET] = target;
	lookup.edges[RECEIVER] = receiver;
	lookup.edges[PROPERTY] = property;
	lookup.edges[OWNER] = receiver;
	heap.allocate(lookup)
}

pub(crate) fn wrap(
	heap: &mut Heap<'_>,
	receiver: Id,
	property: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let target = heap.allocate(Record::new(Kind::Promise))?;
	start(heap, target, receiver, property)
}

pub(crate) fn resolve(
	heap: &mut Heap<'_>,
	target: Id,
	value: Record,
	lookup: &mut Id,
) -> Result<Step, MemoryError> {
	if *lookup != Id::NONE {
		return step(heap, *lookup);
	}
	if (value.data[0] != intrinsic::PROMISE || value.edges[1] != target)
		&& let Some((receiver, property)) = probe(heap, value)
	{
		*lookup = start(heap, target, receiver, property)?;
		return Ok(Step::Pending);
	}
	reaction::resolve(heap, target, value)?;
	Ok(Step::Done(target))
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut lookup = heap.read(id);
	let target = lookup.edges[TARGET];
	if lookup.data[0] == DONE {
		return Ok(Step::Done(target));
	}
	if lookup.data[0] == RECEIVED {
		let callable = heap.read(lookup.edges[METHOD]);
		return finish(heap, id, lookup, callable);
	}
	let receiver = lookup.edges[RECEIVER];
	if heap.read(receiver).kind == Kind::Evaluation {
		if !resolve_namespace(heap, &mut lookup)? {
			heap.write(id, lookup);
			return Ok(Step::Pending);
		}
		lookup.data[0] = DONE;
		heap.write(id, lookup);
		return Ok(Step::Done(target));
	}
	let owner = lookup.edges[OWNER];
	if heap.read(owner).kind == Kind::Proxy {
		return Ok(Step::Read(Read::Proxy {
			target: object::from_id(heap, owner).unwrap(),
			receiver: object::from_id(heap, receiver).unwrap(),
		}));
	}
	if let Some(property) = heap.get(lookup.edges[PROPERTY]) {
		if !object::property_key(property).matches(heap, b"then") {
			lookup.edges[PROPERTY] = object::next_property(property);
			heap.write(id, lookup);
			return Ok(Step::Pending);
		}
		if let Some(getter) = object::accessor(property)
			.and_then(|accessor| object::accessor_method(heap, accessor, false))
		{
			return Ok(Step::Read(Read::Getter {
				getter,
				receiver: object::from_id(heap, receiver).unwrap(),
			}));
		}
		return finish(heap, id, lookup, object::operand(property));
	} else {
		let prototype = object::prototype(heap, heap.read(owner))?;
		if let Some(parent) = heap.get(prototype) {
			lookup.edges[OWNER] = prototype;
			lookup.edges[PROPERTY] = object::first_property(parent);
			heap.write(id, lookup);
			return Ok(Step::Pending);
		}
	}
	finish(heap, id, lookup, Record::new(Kind::Operand))
}

fn finish(
	heap: &mut Heap<'_>,
	id: Id,
	mut lookup: Record,
	callable: Record,
) -> Result<Step, MemoryError> {
	let target = lookup.edges[TARGET];
	let receiver = lookup.edges[RECEIVER];
	if intrinsic::callable(callable) {
		reaction::enqueue_thenable(heap, target, receiver, callable)?;
	} else {
		let value = object::from_id(heap, receiver).unwrap();
		promise::settle_value(heap, target, value, false);
	}
	lookup.edges[METHOD] = Id::NONE;
	lookup.data[0] = DONE;
	heap.write(id, lookup);
	Ok(Step::Done(target))
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) {
	let mut value = heap.read(slot);
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	heap.write(slot, value);
	let mut lookup = heap.read(id);
	lookup.edges[METHOD] = slot;
	lookup.data[0] = RECEIVED;
	heap.write(id, lookup);
}

pub(crate) fn reject(
	heap: &mut Heap<'_>,
	id: Id,
	reason: Option<Record>,
	phase: u8,
	job: Record,
) {
	let mut lookup = heap.read(id);
	if let Some(reason) = reason {
		promise::settle_value(heap, lookup.edges[TARGET], reason, true);
	} else {
		promise::reject_phase(heap, lookup.edges[TARGET], phase, job);
	}
	lookup.data[0] = DONE;
	heap.write(id, lookup);
}

fn resolve_namespace(
	heap: &mut Heap<'_>,
	lookup: &mut Record,
) -> Result<bool, MemoryError> {
	let receiver = lookup.edges[RECEIVER];
	let target = lookup.edges[TARGET];
	let resolution = lookup.edges[PROPERTY];
	if resolution == Id::NONE {
		heap.require(4)?;
		let name = linking::Name {
			cursor: syntax::store_source(heap, "then", 0)?,
			offset: 0,
			length: 4,
		};
		lookup.edges[PROPERTY] =
			export_resolution::start(heap, receiver, name, Id::NONE)?;
		return Ok(false);
	}
	match export_resolution::step(heap, resolution)? {
		export_resolution::Step::Pending | export_resolution::Step::Waiting => {
			return Ok(false);
		}
		export_resolution::Step::Found(binding) => {
			match lexical::read_binding(heap, binding) {
				lexical::BindingRead::Value(callable)
					if intrinsic::callable(callable) =>
				{
					reaction::enqueue_thenable(
						heap, target, receiver, callable,
					)?;
					return Ok(true);
				}
				lexical::BindingRead::Value(_) => {}
				lexical::BindingRead::Indirect(binding) => {
					export_resolution::follow_binding(
						heap, resolution, binding,
					);
					return Ok(false);
				}
				lexical::BindingRead::Uninitialized => {
					promise::reject_phase(
						heap,
						target,
						evaluation::REFERENCE,
						Record::new(Kind::Evaluation),
					);
					return Ok(true);
				}
			}
		}
		export_resolution::Step::Missing
		| export_resolution::Step::Ambiguous => {}
	}
	promise::settle_value(
		heap,
		target,
		crate::module::namespace(receiver),
		false,
	);
	Ok(true)
}

pub(crate) fn valid(heap: &Heap<'_>, lookup: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	is(lookup.edges[TARGET], Kind::Promise)
		&& matches!(lookup.data[0], SEARCH | DONE | RECEIVED)
		&& if lookup.data[0] == RECEIVED {
			is(lookup.edges[METHOD], Kind::Operand)
		} else {
			lookup.edges[METHOD] == Id::NONE
		}
		&& object::from_id(heap, lookup.edges[RECEIVER]).is_some()
		&& (lookup.edges[OWNER] == lookup.edges[RECEIVER]
			|| object::valid_prototype(heap, lookup.edges[OWNER]))
		&& (lookup.edges[PROPERTY] == Id::NONE
			|| is(
				lookup.edges[PROPERTY],
				if is(lookup.edges[RECEIVER], Kind::Evaluation) {
					Kind::ExportResolution
				} else {
					Kind::Property
				},
			))
}
