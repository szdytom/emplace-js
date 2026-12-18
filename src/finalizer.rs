use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, evaluation, module, object, symbol, text, weak};

pub(crate) const REGISTERED: u8 = 0;
pub(crate) const QUEUED: u8 = 1;
const REMOVED: u8 = 2;

pub(crate) const REGISTRY_HEAD: usize = 1;
pub(crate) const REGISTRATION: usize = 2;
pub(crate) const REGISTRY_PROTOTYPE: usize = 3;
pub(crate) const REGISTRY_PROPERTIES: usize = 4;
pub(crate) const LINK_NEXT: usize = 1;
const LINK_PREVIOUS: usize = 0;
pub(crate) const TOKEN: usize = 1;

fn detach(mut value: Record) -> Record {
	value.edges[0] = Id::NONE;
	value.edges[2] = Id::NONE;
	value.data[2] = 0;
	value
}

pub(crate) fn registry(
	heap: &mut Heap<'_>,
	callback: Record,
	code: Id,
	prototype: Id,
) -> Result<Id, MemoryError> {
	heap.require(2 + u32::from(heap.cleanup() == Id::NONE))?;
	if heap.cleanup() == Id::NONE {
		let queue = heap.allocate(Record::new(Kind::CleanupQueue))?;
		heap.attach_cleanup(queue);
	}
	let mut registry = Record::new(Kind::Registry);
	registry.edges[0] = heap.allocate(detach(callback))?;
	registry.edges[2] = code;
	registry.edges[REGISTRY_PROTOTYPE] = prototype;
	registry.data[0] = u8::from(prototype == Id::NONE);
	heap.allocate(registry)
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = object::find_builtin(heap, Builtin::FinalizationRegistry, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function_parent = object::function_prototype_intrinsic(heap)?;
	let parent = object::object_prototype(heap)?;
	heap.require(
		object::builtin_slots(heap)
			+ 40
			+ symbol::well_known_slots(heap, symbol::TO_STRING_TAG),
	)?;
	let prototype = object::with_prototype(heap, parent)?;
	let constructor = object::allocate_builtin(
		heap,
		Builtin::FinalizationRegistry,
		0,
		function_parent,
		prototype,
	)?;
	object::define_constructor_properties(
		heap,
		constructor,
		prototype,
		"FinalizationRegistry",
		1.0,
	)?;
	for (name, builtin) in [
		("register", Builtin::Register),
		("unregister", Builtin::Unregister),
	] {
		object::add_intrinsic_property(
			heap,
			prototype,
			name,
			intrinsic::callable_value(builtin),
			object::WRITABLE | object::CONFIGURABLE,
		)?;
	}
	let tag = symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	let value = text::operand(text::ascii(heap, "FinalizationRegistry")?);
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(tag),
		value,
		object::CONFIGURABLE,
	)?;
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let constructor = constructor(heap)?;
	Ok(object::builtin_instance_prototype(heap, constructor))
}

pub(crate) fn register(
	heap: &mut Heap<'_>,
	registry: Id,
	target: Id,
	held: Record,
	token: Id,
) -> Result<(), MemoryError> {
	heap.require(3)?;
	let mut owner = heap.read(registry);
	let mut registration = Record::new(Kind::Registration);
	registration.edges[0] = target;
	registration.edges[TOKEN] = token;
	registration.edges[3] = registry;
	registration.edges[4] = heap.allocate(detach(held))?;
	let id = heap.allocate(registration)?;

	let mut link = Record::new(Kind::RegistryLink);
	let previous = owner.edges[REGISTRY_HEAD];
	link.edges[LINK_NEXT] = previous;
	link.edges[REGISTRATION] = id;
	let link = heap.allocate(link)?;
	if let Some(mut previous_head) = heap.get(previous) {
		previous_head.edges[LINK_PREVIOUS] = link;
		heap.write(previous, previous_head);
	}
	registration.edges[2] = link;
	heap.write(id, registration);
	owner.edges[REGISTRY_HEAD] = link;
	heap.write(registry, owner);
	Ok(())
}

pub(crate) fn unregister(heap: &mut Heap<'_>, registry: Id, id: Id) {
	let registration = heap.read(id);
	let link_id = registration.edges[2];
	let link = heap.read(link_id);
	let previous = link.edges[LINK_PREVIOUS];
	let next = link.edges[LINK_NEXT];
	if let Some(mut older) = heap.get(next) {
		older.edges[LINK_PREVIOUS] = previous;
		heap.write(next, older);
	}
	if let Some(mut newer) = heap.get(previous) {
		newer.edges[LINK_NEXT] = next;
		heap.write(previous, newer);
	} else {
		let mut owner = heap.read(registry);
		owner.edges[REGISTRY_HEAD] = next;
		heap.write(registry, owner);
	}
	let mut removed = Record::new(Kind::Registration);
	removed.data[0] = REMOVED;
	if registration.data[0] == QUEUED {
		removed.edges[0] = registration.edges[0];
	}
	heap.write(id, removed);
}

pub(crate) fn ready(heap: &Heap<'_>) -> bool {
	heap.get(heap.cleanup())
		.is_some_and(|queue| queue.edges[0] != Id::NONE)
}

pub(crate) fn run_ready(
	heap: &mut Heap<'_>,
	graph: &mut Record,
) -> Result<(), MemoryError> {
	let queue_id = heap.cleanup();
	let mut queue = heap.read(queue_id);
	let id = queue.edges[0];
	let registration = heap.read(id);
	if registration.data[0] == QUEUED {
		heap.require(5)?;
		let registry = registration.edges[3];
		let owner = heap.read(registry);
		let callable = heap.read(owner.edges[0]);
		let held = heap.read(registration.edges[4]);
		let job = evaluation::allocate_cleanup_job(
			heap,
			owner.edges[2],
			callable,
			held,
		)?;
		module::activate_cleanup(heap, graph, job)?;
		unregister(heap, registry, id);
	}
	queue.edges[0] = registration.edges[0];
	if queue.edges[0] == Id::NONE {
		queue.edges[1] = Id::NONE;
	}
	heap.write(queue_id, queue);
	Ok(())
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|item| item.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Registry => {
			record.data[0] <= 1
				&& record.data[31] <= 1
				&& record.data[1..31].iter().all(|&byte| byte == 0)
				&& record.data[32..].iter().all(|&byte| byte == 0)
				&& is(record.edges[0], Kind::Operand)
				&& intrinsic::callable(heap.read(record.edges[0]))
				&& optional(record.edges[REGISTRY_HEAD], Kind::RegistryLink)
				&& is(record.edges[2], Kind::Code)
				&& (record.edges[REGISTRY_PROTOTYPE] == Id::NONE
					|| object::valid_prototype(
						heap,
						record.edges[REGISTRY_PROTOTYPE],
					))
				&& (record.data[0] == 0
					|| record.edges[REGISTRY_PROTOTYPE] == Id::NONE)
				&& optional(record.edges[REGISTRY_PROPERTIES], Kind::Property)
		}
		Kind::RegistryLink => {
			optional(record.edges[LINK_PREVIOUS], Kind::RegistryLink)
				&& optional(record.edges[LINK_NEXT], Kind::RegistryLink)
				&& is(record.edges[REGISTRATION], Kind::Registration)
		}
		Kind::Registration => {
			let state = record.data[0];
			match state {
				REGISTERED | QUEUED => {
					let weak_edges = if state == REGISTERED {
						record.edges[0] == Id::NONE
							|| weak::valid_target(heap, record.edges[0])
					} else {
						optional(record.edges[0], Kind::Registration)
					};
					weak_edges
						&& (record.edges[TOKEN] == Id::NONE
							|| weak::valid_target(heap, record.edges[TOKEN]))
						&& is(record.edges[2], Kind::RegistryLink)
						&& is(record.edges[3], Kind::Registry)
						&& is(record.edges[4], Kind::Operand)
				}
				REMOVED => {
					optional(record.edges[0], Kind::Registration)
						&& record.edges[1..]
							.iter()
							.all(|&edge| edge == Id::NONE)
				}
				_ => false,
			}
		}
		Kind::CleanupQueue => {
			let mut next = record.edges[0];
			let mut last = Id::NONE;
			for _ in 0..heap.end() {
				if next == Id::NONE {
					break;
				}
				let registration = heap.read(next);
				if registration.kind != Kind::Registration
					|| !matches!(registration.data[0], QUEUED | REMOVED)
				{
					return false;
				}
				last = next;
				next = registration.edges[0];
			}
			next == Id::NONE && last == record.edges[1]
		}
		_ => unreachable!(),
	}
}
