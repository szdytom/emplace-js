use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, evaluation, export_resolution, intrinsic, lexical, linking,
	object, promise, reaction, syntax,
};

const TARGET: usize = 0;
const RECEIVER: usize = 1;
const PROPERTY: usize = 2;
const OWNER: usize = 3;

pub(crate) fn probe(heap: &Heap<'_>, value: Record) -> Option<(Id, Id)> {
	let receiver = object::operand_id(value)?;
	if value.data[0] == intrinsic::MODULE_NAMESPACE {
		return Some((receiver, Id::NONE));
	}
	let owner = heap.read(receiver);
	let property = object::first_property(owner);
	(property != Id::NONE || object::known_prototype(heap, owner) != Id::NONE)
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
) -> Result<bool, MemoryError> {
	if *lookup != Id::NONE {
		return Ok(step(heap, *lookup)?.is_some());
	}
	if let Some((receiver, property)) = probe(heap, value) {
		*lookup = start(heap, target, receiver, property)?;
		return Ok(false);
	}
	reaction::resolve(heap, target, value)?;
	Ok(true)
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut lookup = heap.read(id);
	let target = lookup.edges[TARGET];
	if lookup.data[0] != 0 {
		return Ok(Some(target));
	}
	let receiver = lookup.edges[RECEIVER];
	if heap.read(receiver).kind == Kind::Evaluation {
		if !resolve_namespace(heap, &mut lookup)? {
			heap.write(id, lookup);
			return Ok(None);
		}
		lookup.data[0] = 1;
		heap.write(id, lookup);
		return Ok(Some(target));
	}
	if let Some(property) = heap.get(lookup.edges[PROPERTY]) {
		let name = object::property_name(property);
		if !syntax::span_matches(
			heap,
			name.cursor,
			name.offset,
			name.length,
			b"then",
		) {
			lookup.edges[PROPERTY] = object::next_property(property);
			heap.write(id, lookup);
			return Ok(None);
		}
		let callable = object::operand(property);
		if intrinsic::callable(callable) {
			reaction::enqueue_thenable(heap, target, receiver, callable)?;
			lookup.data[0] = 1;
			heap.write(id, lookup);
			return Ok(Some(target));
		}
	} else if let Some(owner) = heap.get(lookup.edges[OWNER]) {
		let prototype = object::known_prototype(heap, owner);
		if let Some(parent) = heap.get(prototype) {
			lookup.edges[OWNER] = prototype;
			lookup.edges[PROPERTY] = object::first_property(parent);
			heap.write(id, lookup);
			return Ok(None);
		}
	}
	let value = object::from_id(heap, receiver).unwrap();
	promise::settle_value(heap, target, value, false);
	lookup.data[0] = 1;
	heap.write(id, lookup);
	Ok(Some(target))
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
		&& lookup.data[0] <= 1
		&& object::from_id(heap, lookup.edges[RECEIVER]).is_some()
		&& (lookup.edges[OWNER] == lookup.edges[RECEIVER]
			|| is(lookup.edges[OWNER], Kind::Object))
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
