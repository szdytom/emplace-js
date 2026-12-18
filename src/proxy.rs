use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, coercion, object, symbol, text};

const TARGET: usize = 0;
const HANDLER: usize = 1;
const PRIVATE_STORE: usize = 2;
const CALLABLE: u8 = 1;
const CONSTRUCTABLE: u8 = 2;

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = object::find_builtin(heap, Builtin::Proxy, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let prototype = object::function_prototype_intrinsic(heap)?;
	heap.require(8 + object::builtin_slots(heap))?;
	let constructor =
		object::allocate_builtin(heap, Builtin::Proxy, 0, prototype, Id::NONE)?;
	object::add_intrinsic_property(
		heap,
		constructor,
		"length",
		intrinsic::number_operand(2.0),
		object::CONFIGURABLE,
	)?;
	let name = text::operand(text::ascii(heap, "Proxy")?);
	object::add_intrinsic_property(
		heap,
		constructor,
		"name",
		name,
		object::CONFIGURABLE,
	)?;
	object::add_intrinsic_property(
		heap,
		constructor,
		"revocable",
		intrinsic::callable_value(Builtin::ProxyRevocable),
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

fn capabilities(heap: &Heap<'_>, target: Record) -> u8 {
	let callable = u8::from(intrinsic::callable(target)) * CALLABLE;
	let constructable =
		u8::from(intrinsic::constructable(heap, target)) * CONSTRUCTABLE;
	callable | constructable
}

pub(crate) fn operand(id: Id, capabilities: u8) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.data[0] = intrinsic::PROXY;
	value.data[1] = capabilities;
	value.edges[1] = id;
	value
}

pub(crate) fn callable(value: Record) -> bool {
	value.data[0] == intrinsic::PROXY && value.data[1] & CALLABLE != 0
}

pub(crate) fn constructable(value: Record) -> bool {
	value.data[1] & CONSTRUCTABLE != 0
}

pub(crate) fn create(
	heap: &mut Heap<'_>,
	mut target: Record,
	mut handler: Record,
	revocable: bool,
) -> Result<Record, MemoryError> {
	let prototype = if revocable {
		object::function_prototype_intrinsic(heap)?
	} else {
		Id::NONE
	};
	// A proxy can observe these lookups before guest code reads the symbols.
	symbol::well_known(heap, symbol::TO_PRIMITIVE)?;
	symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	heap.require(if revocable { 10 } else { 3 })?;
	intrinsic::detach_receiver(&mut target);
	intrinsic::detach_receiver(&mut handler);
	target.edges[0] = Id::NONE;
	handler.edges[0] = Id::NONE;
	let flags = capabilities(heap, target);
	let mut proxy = Record::new(Kind::Proxy);
	proxy.data[0] = flags;
	proxy.edges[TARGET] = heap.allocate(target)?;
	proxy.edges[HANDLER] = heap.allocate(handler)?;
	let id = heap.allocate(proxy)?;
	let proxy = operand(id, flags);
	if !revocable {
		return Ok(proxy);
	}
	let mut revoker = Record::new(Kind::ProxyRevoker);
	revoker.edges[0] = id;
	let revoker = heap.allocate(revoker)?;
	let revoke = object::allocate_builtin_closure(
		heap,
		Builtin::ProxyRevoke,
		prototype,
		revoker,
	)?;
	let result = heap.allocate(Record::new(Kind::Object))?;
	let attributes =
		object::WRITABLE | object::ENUMERABLE | object::CONFIGURABLE;
	object::add_intrinsic_property(heap, result, "proxy", proxy, attributes)?;
	object::add_intrinsic_property(heap, result, "revoke", revoke, attributes)?;
	Ok(object::ordinary(result))
}

pub(crate) fn revoke(heap: &mut Heap<'_>, id: Id) {
	let mut revoker = heap.read(id);
	let proxy = revoker.edges[0];
	if let Some(mut record) = heap.get(proxy) {
		record.edges[TARGET] = Id::NONE;
		record.edges[HANDLER] = Id::NONE;
		heap.write(proxy, record);
		revoker.edges[0] = Id::NONE;
		heap.write(id, revoker);
	}
}

pub(crate) fn private_store(
	heap: &mut Heap<'_>,
	proxy: Id,
	create: bool,
) -> Result<Id, MemoryError> {
	let record = heap.read(proxy);
	if record.edges[PRIVATE_STORE] != Id::NONE || !create {
		return Ok(record.edges[PRIVATE_STORE]);
	}
	heap.require(1)?;
	let store = object::with_prototype(heap, Id::NONE)?;
	let mut record = heap.read(proxy);
	record.edges[PRIVATE_STORE] = store;
	heap.write(proxy, record);
	Ok(store)
}

pub(crate) fn parts(heap: &Heap<'_>, value: Record) -> Option<(Id, Record)> {
	let proxy = heap.read(value.edges[1]);
	heap.get(proxy.edges[HANDLER])
		.map(|handler| (proxy.edges[TARGET], handler))
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Extensibility {
	ObjectCheck,
	ReflectCheck,
	ObjectPrevent,
	ReflectPrevent,
}

impl Extensibility {
	pub(crate) fn decode(value: u8) -> Option<Self> {
		[
			Self::ObjectCheck,
			Self::ReflectCheck,
			Self::ObjectPrevent,
			Self::ReflectPrevent,
		]
		.get(usize::from(value))
		.copied()
	}

	pub(crate) fn from_builtin(builtin: Builtin) -> Self {
		match builtin {
			Builtin::ObjectIsExtensible => Self::ObjectCheck,
			Builtin::ReflectIsExtensible => Self::ReflectCheck,
			Builtin::ObjectPreventExtensions => Self::ObjectPrevent,
			Builtin::ReflectPreventExtensions => Self::ReflectPrevent,
			_ => unreachable!(),
		}
	}

	pub(crate) fn checking(self) -> bool {
		matches!(self, Self::ObjectCheck | Self::ReflectCheck)
	}

	pub(crate) fn name(self) -> &'static str {
		if self.checking() {
			"isExtensible"
		} else {
			"preventExtensions"
		}
	}

	pub(crate) fn reflect(self) -> Builtin {
		if self.checking() {
			Builtin::ReflectIsExtensible
		} else {
			Builtin::ReflectPreventExtensions
		}
	}

	pub(crate) fn result(
		self,
		original: Record,
		success: bool,
	) -> Option<Record> {
		if matches!(self, Self::ObjectPrevent) {
			success.then_some(original)
		} else {
			let mut value = Record::new(Kind::Operand);
			Value::Boolean(success).encode(&mut value);
			Some(value)
		}
	}
}

pub(crate) fn valid_operand(heap: &Heap<'_>, value: Record) -> bool {
	heap.get(value.edges[1]).is_some_and(|proxy| {
		proxy.kind == Kind::Proxy && proxy.data[0] == value.data[1]
	}) && (value.edges[2] == Id::NONE
		|| callable(value)
			&& heap
				.get(value.edges[2])
				.is_some_and(|receiver| receiver.kind == Kind::Operand))
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
		Kind::Proxy => {
			matches!(record.data[0], 0 | 1 | 3)
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
				&& (record.edges[PRIVATE_STORE] == Id::NONE
					|| heap
						.get(record.edges[PRIVATE_STORE])
						.is_some_and(|entry| entry.kind == Kind::Object))
				&& if record.edges[TARGET] == Id::NONE {
					record.edges[HANDLER] == Id::NONE
				} else {
					heap.get(record.edges[TARGET]).is_some_and(|target| {
						target.kind == Kind::Operand
							&& !coercion::is_primitive(target)
							&& intrinsic::valid_operand(heap, target)
							&& capabilities(heap, target) == record.data[0]
					}) && heap.get(record.edges[HANDLER]).is_some_and(
						|handler| {
							handler.kind == Kind::Operand
								&& !coercion::is_primitive(handler)
						},
					)
				}
		}
		Kind::ProxyRevoker => {
			(record.edges[0] == Id::NONE
				|| heap.get(record.edges[0]).is_some_and(|proxy| {
					proxy.kind == Kind::Proxy && proxy.edges[TARGET] != Id::NONE
				}))
				&& record.edges[1..].iter().all(|&edge| edge == Id::NONE)
		}
		_ => unreachable!(),
	}
}
pub(crate) mod call;
pub(crate) mod define;
pub(crate) mod descriptor;
pub(crate) mod get;
pub(crate) mod keys;
pub(crate) mod property;
pub(crate) mod prototype;
pub(crate) mod set;
