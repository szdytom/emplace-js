//! Bounded runs of instructions that cannot switch tasks or call user code.

use super::*;

mod trace;

// Match the native `FIND` and `COMPARE` work charges. Large lookups and
// indirect bindings still use the suspendable native frame.
fn lookup(
	heap: &Heap<'_>,
	mut scope: Id,
	instruction: &Record,
	limit: u64,
) -> Option<(Id, u64)> {
	let mut work = 1;
	let name = linking::Name::from_instruction(*instruction);
	while scope != Id::NONE && work < limit {
		let env = heap.read(scope);
		work += 1;
		scope = env.edges[lexical::PARENT_SCOPE];
		let mut binding = env.edges[lexical::BINDINGS];
		while binding != Id::NONE {
			if work == limit {
				return None;
			}
			work += 1;
			let cell = heap.read(binding);
			let definition = heap.read(cell.edges[lexical::DEFINITION]);
			let id = binding;
			binding = cell.edges[0];
			let candidate = linking::Name {
				cursor: definition.edges[1],
				offset: definition.data[1],
				length: definition.word(4),
			};
			if definition.data[lexical::HIDDEN_EXPORT] != 0
				|| !same_name(heap, name, candidate, &mut work, limit)?
			{
				continue;
			}
			let flags = definition.data[0];
			if cell.data[lexical::INITIALIZED] == 0
				|| flags & lexical::IMPORTED != 0
				|| (instruction.data[0] == Op::SetName as u8
					&& flags & lexical::CONSTANT != 0)
			{
				return None;
			}
			return Some((id, work));
		}
	}
	None
}

fn same_name(
	heap: &Heap<'_>,
	mut a: linking::Name,
	mut b: linking::Name,
	work: &mut u64,
	limit: u64,
) -> Option<bool> {
	if a.length != b.length {
		return Some(false);
	}
	for _ in 0..a.length {
		if *work == limit {
			return None;
		}
		*work += 1;
		let (x, next, offset) = syntax::read_source(heap, a.cursor, a.offset);
		(a.cursor, a.offset) = (next, offset);
		let (y, next, offset) = syntax::read_source(heap, b.cursor, b.offset);
		(b.cursor, b.offset) = (next, offset);
		if x != y {
			return Some(false);
		}
	}
	Some(true)
}

// Only direct scalar data properties. Misses require the full prototype,
// descriptor and receiver machinery.
fn property(
	heap: &Heap<'_>,
	owner: Id,
	instruction: Record,
	limit: u64,
) -> Option<(Id, u64)> {
	let object = heap.read(owner);
	if object.kind != Kind::Object
		|| object::boxed_string(heap, object).is_some()
	{
		return None;
	}
	let query = linking::Name::from_instruction(instruction);
	let mut id = object::first_property(object);
	let mut work = 1;
	while id != Id::NONE && work < limit {
		work += 1;
		let candidate = heap.read(id);
		if let Some(key) = object::property_key(candidate).name()
			&& same_name(heap, query, key, &mut work, limit)?
		{
			if object::accessor(candidate).is_some()
				|| candidate.data[0] != intrinsic::PRIMITIVE
				|| (instruction.data[0] == Op::SetProperty as u8
					&& object::attributes(candidate) & object::WRITABLE == 0)
			{
				return None;
			}
			return Some((id, work));
		}
		id = object::next_property(candidate);
	}
	None
}

fn arithmetic(op: Op) -> bool {
	matches!(
		op,
		Op::Add
			| Op::Subtract
			| Op::Multiply
			| Op::Divide
			| Op::Remainder
			| Op::Exponent
			| Op::BitAnd
			| Op::BitOr
			| Op::BitXor
			| Op::LeftShift
			| Op::RightShift
			| Op::UnsignedRightShift
	) || is_relational(op)
}

pub(super) fn run(
	heap: &mut Heap<'_>,
	job: &mut Record,
	task: &mut Record,
	budget: u64,
) -> u64 {
	let mut left = budget;
	while left != 0 && job.edges[ACTIVE] != Id::NONE {
		let instruction = heap.read(job.edges[ACTIVE]);
		let op = Op::decode(instruction.data[0]).unwrap();
		let top = job.edges[STACK];
		if op == Op::Nop
			&& left >= 256
			&& let Some(work) = trace::run(heap, job, left)
		{
			left -= work;
			continue;
		}
		match op {
			Op::OpenScope
			| Op::CloseScope
			| Op::BindParameter
			| Op::Initialize
			| Op::CloneLoopScope => {
				loop {
					left -= 1;
					if scope_step(heap, job, instruction, op).is_err() {
						job.data[1] = recovery_phase(heap);
						return budget - left;
					}
					if left == 0 || job.edges[NATIVE] == Id::NONE {
						break;
					}
				}
				continue;
			}
			Op::UpdateValue
				if heap.read(top).data[0] == intrinsic::PRIMITIVE =>
			{
				if prepare_update(heap, job, instruction).is_err() {
					break;
				}
				left -= 1;
				continue;
			}
			Op::GetProperty | Op::SetProperty => {
				let input = heap.read(top);
				let owner = if op == Op::SetProperty {
					if input.data[0] != intrinsic::PRIMITIVE {
						break;
					}
					heap.read(input.edges[0])
				} else {
					input
				};
				if owner.kind != Kind::Operand
					|| owner.data[0] != intrinsic::ORDINARY_OBJECT
				{
					break;
				}
				let Some((id, work)) =
					property(heap, owner.edges[1], instruction, left.min(64))
				else {
					break;
				};
				let mut cell = heap.read(id);
				let mut value = if op == Op::GetProperty {
					object::operand(cell)
				} else {
					object::record_value(&mut cell, input);
					heap.write(id, cell);
					input
				};
				value.edges[0] = owner.edges[0];
				heap.write(top, value);
				left -= work;
				job.edges[ACTIVE] = instruction.edges[0];
				continue;
			}
			Op::ResolveName | Op::SetName => {
				let Some((binding, work)) = lookup(
					heap,
					current_scope(heap, job),
					&instruction,
					left.min(64),
				) else {
					break;
				};
				let cell = heap.read(binding);
				if op == Op::SetName {
					let mut value = heap.read(top);
					intrinsic::detach_receiver(&mut value);
					heap.write(top, value);
					lexical::store(heap, binding, cell, value);
				} else {
					let mut value = lexical::operand(cell);
					value.edges[0] = top;
					let Ok(id) = heap.allocate(value) else { break };
					job.edges[STACK] = id;
				}
				left -= work;
				job.edges[ACTIVE] = instruction.edges[0];
				continue;
			}
			Op::Nop
			| Op::Jump
			| Op::JumpFalse
			| Op::Drop
			| Op::Push
			| Op::GetValue
			| Op::Duplicate => {}
			_ if arithmetic(op) || is_equality(op) => {
				let right = heap.read(top);
				if right.data[0] != intrinsic::PRIMITIVE
					|| heap.read(right.edges[0]).data[0] != intrinsic::PRIMITIVE
				{
					break;
				}
			}
			_ => break,
		}
		if execute(heap, job, task, instruction, op).is_err() {
			break;
		}
		left -= 1;
	}
	budget - left
}
