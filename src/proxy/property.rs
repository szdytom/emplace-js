use crate::heap::{Heap, Record};
use crate::intrinsic::{self, Builtin};
use crate::{Value, object};

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Test {
	Has,
	Delete,
	StrictDelete,
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Phase {
	Trap,
	Result,
	Forward,
	Descriptor,
	Extensible,
}

impl Test {
	fn decode(value: u8) -> Option<Self> {
		[Self::Has, Self::Delete, Self::StrictDelete]
			.get(usize::from(value))
			.copied()
	}

	pub(crate) fn name(self) -> &'static str {
		match self {
			Self::Has => "has",
			Self::Delete | Self::StrictDelete => "deleteProperty",
		}
	}

	pub(crate) fn reflect(self) -> Builtin {
		match self {
			Self::Has => Builtin::ReflectHas,
			Self::Delete | Self::StrictDelete => Builtin::ReflectDeleteProperty,
		}
	}

	pub(crate) fn needs_invariant(self, result: bool) -> bool {
		match self {
			Self::Has => !result,
			Self::Delete | Self::StrictDelete => result,
		}
	}
}

impl Phase {
	fn decode(value: u8) -> Option<Self> {
		[
			Self::Trap,
			Self::Result,
			Self::Forward,
			Self::Descriptor,
			Self::Extensible,
		]
		.get(usize::from(value))
		.copied()
	}
}

pub(crate) fn operation(instruction: Record) -> (Test, Phase) {
	(
		Test::decode(instruction.data[1]).unwrap(),
		Phase::decode(instruction.data[2]).unwrap(),
	)
}

pub(crate) fn valid(heap: &Heap<'_>, instruction: Record) -> bool {
	Test::decode(instruction.data[1]).is_some()
		&& Phase::decode(instruction.data[2]).is_some()
		&& heap.get(instruction.edges[2]).is_some_and(|key| {
			key.kind == crate::heap::Kind::Operand
				&& matches!(key.data[0], intrinsic::TEXT | intrinsic::SYMBOL)
		})
}

pub(crate) fn configurable(heap: &Heap<'_>, descriptor: Record) -> bool {
	let id = object::operand_id(descriptor).unwrap();
	let mut property = object::first_property(heap.read(id));
	for _ in 0..4 {
		let field = heap.read(property);
		if object::property_key(field).matches(heap, b"configurable") {
			return Value::decode(&object::operand(field))
				== Some(Value::Boolean(true));
		}
		property = object::next_property(field);
	}
	unreachable!()
}
