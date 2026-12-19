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
	let length = instruction.word(16);
	while scope != Id::NONE && work < limit {
		let env = heap.read(scope);
		work += 1;
		scope = env.edges[lexical::PARENT_SCOPE];
		let mut binding = env.edges[lexical::BINDINGS];
		'cells: while binding != Id::NONE {
			if work == limit {
				return None;
			}
			work += 1;
			let cell = heap.read(binding);
			let definition = heap.read(cell.edges[lexical::DEFINITION]);
			let id = binding;
			binding = cell.edges[0];
			if definition.data[lexical::HIDDEN_EXPORT] != 0
				|| definition.word(4) != length
			{
				continue;
			}
			let (mut a, mut i) = (instruction.edges[1], instruction.data[1]);
			let (mut b, mut j) = (definition.edges[1], definition.data[1]);
			for _ in 0..length {
				if work == limit {
					return None;
				}
				work += 1;
				let (x, next, offset) = syntax::read_source(heap, a, i);
				(a, i) = (next, offset);
				let (y, next, offset) = syntax::read_source(heap, b, j);
				(b, j) = (next, offset);
				if x != y {
					continue 'cells;
				}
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
