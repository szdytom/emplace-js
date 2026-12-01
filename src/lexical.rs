use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, syntax};

pub(crate) const CONSTANT: u8 = 1;
pub(crate) const EXPORTED: u8 = 2;
pub(crate) const IMPORTED: u8 = 4;
pub(crate) const INITIALIZED: usize = 32;

pub(crate) const PARENT_SCOPE: usize = 0;
pub(crate) const BINDINGS: usize = 1;
pub(crate) const DEFINITION: usize = 1;
pub(crate) const ACT_SCOPE: usize = 4;

const NEXT: usize = 0;
const SCOPE: usize = 1;

const OPEN: u8 = 0;
const INITIALIZE: u8 = 1;

pub(crate) fn prepare_scope(
	heap: &mut Heap<'_>,
	declaration: Id,
	parent: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut env = Record::new(Kind::Environment);
	env.edges[PARENT_SCOPE] = parent;

	let mut setup = Record::new(Kind::ScopeSetup);
	setup.edges[SCOPE] = heap.allocate(env)?;
	setup.edges[NEXT] = declaration;
	heap.allocate(setup)
}

pub(crate) fn scope_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Option<Id>, MemoryError> {
	let mut setup = heap.read(id);
	let declaration = setup.edges[NEXT];
	let scope = setup.edges[SCOPE];
	if declaration == Id::NONE {
		return Ok(Some(scope));
	}
	let mut env = heap.read(scope);
	let mut binding = Record::new(Kind::Binding);
	binding.edges[NEXT] = env.edges[BINDINGS];
	binding.edges[DEFINITION] = declaration;
	env.edges[BINDINGS] = heap.allocate(binding)?;
	heap.write(scope, env);
	setup.edges[NEXT] = heap.read(declaration).edges[NEXT];
	heap.write(id, setup);
	Ok(None)
}

pub(crate) fn prepare_initialization(
	heap: &mut Heap<'_>,
	env: Id,
	declaration: Id,
) -> Result<Id, MemoryError> {
	let mut setup = Record::new(Kind::ScopeSetup);
	setup.data[0] = INITIALIZE;
	setup.edges[NEXT] = heap.read(env).edges[BINDINGS];
	setup.edges[SCOPE] = declaration;
	heap.allocate(setup)
}

pub(crate) fn initialize_step(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
) -> bool {
	let mut setup = heap.read(id);
	let binding = setup.edges[NEXT];
	let cell = heap.read(binding);
	if cell.edges[DEFINITION] == setup.edges[SCOPE] {
		store(heap, binding, cell, value);
		true
	} else {
		setup.edges[NEXT] = cell.edges[NEXT];
		heap.write(id, setup);
		false
	}
}

pub(crate) fn store(
	heap: &mut Heap<'_>,
	binding: Id,
	mut cell: Record,
	value: Record,
) {
	cell.edges[2] = value.edges[1];
	cell.edges[3] = value.edges[2];
	cell.data[..INITIALIZED].copy_from_slice(&value.data[..INITIALIZED]);
	cell.data[2] = 0;
	cell.data[INITIALIZED] = 1;
	heap.write(binding, cell);
}

pub(crate) fn operand(binding: Record) -> Record {
	let mut operand = Record::new(Kind::Operand);
	operand.edges[1] = binding.edges[2];
	operand.edges[2] = binding.edges[3];
	operand.data[..INITIALIZED].copy_from_slice(&binding.data[..INITIALIZED]);
	operand
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Declaration => {
			record.data[0] & !(CONSTANT | EXPORTED | IMPORTED) == 0
				&& record.word(4) != 0
				&& syntax::has_span(
					heap,
					record.edges[1],
					record.data[1],
					record.word(4),
				)
				&& optional(record.edges[0], Kind::Declaration)
				&& if record.data[0] & IMPORTED == 0 {
					record.edges[2..].iter().all(|&edge| edge == Id::NONE)
				} else {
					is(record.edges[2], Kind::Import)
						&& record.word(12) != 0
						&& syntax::has_span(
							heap,
							record.edges[3],
							record.data[2],
							record.word(12),
						)
						&& optional(record.edges[4], Kind::Binding)
				}
		}
		Kind::Environment => {
			optional(record.edges[PARENT_SCOPE], Kind::Environment)
				&& optional(record.edges[BINDINGS], Kind::Binding)
		}
		Kind::Binding => {
			let value = operand(record);
			record.data[INITIALIZED] <= 1
				&& optional(record.edges[NEXT], Kind::Binding)
				&& is(record.edges[DEFINITION], Kind::Declaration)
				&& Value::decode(&value).is_some()
				&& intrinsic::valid_operand(heap, value)
		}
		Kind::ScopeSetup => match record.data[0] {
			OPEN => {
				optional(record.edges[NEXT], Kind::Declaration)
					&& is(record.edges[SCOPE], Kind::Environment)
			}
			INITIALIZE => {
				is(record.edges[NEXT], Kind::Binding)
					&& is(record.edges[SCOPE], Kind::Declaration)
			}
			_ => false,
		},
		_ => unreachable!(),
	}
}
