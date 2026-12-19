//! Translate a closed scalar loop into register operations for this tick.
//! No heap pointers or translated instructions survive the call.

use super::*;

const LOCALS: usize = 16;
const REGISTERS: usize = LOCALS + 2 * LIMIT;
const LIMIT: usize = 64;

#[derive(Clone, Copy)]
enum Action {
	Copy(usize, usize),
	Binary(usize, Op, usize, usize),
	Update(usize, usize, bool),
	Guard(usize, u64, Id),
}

#[derive(Clone, Copy, PartialEq)]
enum Input {
	Object(Id),
	Scalar(usize),
}

impl Input {
	fn scalar(self) -> Option<usize> {
		match self {
			Self::Scalar(reg) => Some(reg),
			Self::Object(_) => None,
		}
	}
}

pub(super) fn run(
	heap: &mut Heap<'_>,
	job: &mut Record,
	budget: u64,
) -> Option<u64> {
	let handler = heap.get(job.edges[STACK])?;
	if handler.kind != Kind::Handler || handler.data[0] != LOOP_HANDLER {
		return None;
	}
	let start = job.edges[ACTIVE];
	let entry = heap.read(handler.edges[4]).edges[0];
	let clones = heap.read(entry).data[0] == Op::CloneLoopScope as u8;
	let head = if clones {
		heap.read(entry).edges[0]
	} else {
		entry
	};
	if start != head {
		return None;
	}
	let scope = current_scope(heap, job);
	let mut locals = [Id::NONE; LOCALS];
	let mut written = [false; LOCALS];
	let mut values = [Value::Undefined; REGISTERS];
	let mut actions = [Action::Copy(0, 0); LIMIT];
	let mut count = 0;
	let mut stack = [Input::Scalar(0); LIMIT];
	let mut depth = 0;
	let mut pc = start;
	let mut work = 0;
	for index in 0..LIMIT {
		let tmp = LOCALS + 2 * index;
		let inst = heap.get(pc)?;
		pc = inst.edges[0];
		let op = Op::decode(inst.data[0])?;
		work += 1;
		let action = match op {
			Op::Nop => continue,
			Op::OpenScope
				if inst.edges[1] == Id::NONE && inst.edges[2] == Id::NONE =>
			{
				continue;
			}
			Op::CloseScope if heap.read(inst.edges[1]).edges[1] == Id::NONE => {
				continue;
			}
			Op::CloneLoopScope if clones && depth == 0 => {
				// The first iteration already has a fresh environment. No
				// supported operation can capture it. One binding also keeps
				// the lookup order unchanged when cloning would reverse it.
				let binding =
					heap.get(heap.read(scope).edges[lexical::BINDINGS])?;
				if binding.edges[0] != Id::NONE {
					return None;
				}
				work += 2;
				continue;
			}
			Op::Jump => {
				pc = inst.edges[1];
				if pc != start {
					continue;
				}
				if depth != 0 || work > budget {
					return None;
				}
				let spent = execute_loop(
					&actions[..count],
					&mut values,
					job,
					work,
					budget,
				);
				for (i, id) in locals.into_iter().enumerate() {
					if written[i] {
						let mut operand = Record::new(Kind::Operand);
						values[i].encode(&mut operand);
						let mut cell = heap.read(id);
						if cell.kind == Kind::Property {
							object::record_value(&mut cell, operand);
							heap.write(id, cell);
						} else {
							lexical::store(heap, id, cell, operand);
						}
					}
				}
				return Some(spent);
			}
			Op::JumpFalse if depth == 1 => {
				// An alternative path through a loop update could have
				// captured the current environment on an earlier iteration.
				if clones
					&& heap.read(inst.edges[1]).data[0] != Op::LeaveLoop as u8
				{
					return None;
				}
				depth -= 1;
				Action::Guard(stack[0].scalar()?, work, inst.edges[1])
			}
			Op::Push => {
				values[tmp] = Value::decode(&inst)?;
				stack[depth] = Input::Scalar(tmp);
				depth += 1;
				continue;
			}
			Op::Duplicate if depth > 0 => {
				stack[depth] = stack[depth - 1];
				depth += 1;
				continue;
			}
			Op::ResolveName
			| Op::SetName
			| Op::GetProperty
			| Op::SetProperty => {
				let (id, cost) =
					if matches!(op, Op::GetProperty | Op::SetProperty) {
						let index =
							depth.checked_sub(if op == Op::GetProperty {
								1
							} else {
								2
							})?;
						let Input::Object(owner) = stack[index] else {
							return None;
						};
						depth -= 1;
						if op == Op::SetProperty {
							stack[index] = stack[depth];
						}
						property(heap, owner, inst, 64)?
					} else {
						lookup(heap, scope, &inst, 64)?
					};
				work += cost - 1;
				let slot =
					locals.iter().position(|&v| v == id || v == Id::NONE)?;
				if locals[slot] == Id::NONE {
					let cell = heap.read(id);
					if op == Op::ResolveName
						&& cell.data[0] == intrinsic::ORDINARY_OBJECT
					{
						stack[depth] = Input::Object(cell.edges[2]);
						depth += 1;
						continue;
					}
					if cell.data[0] != intrinsic::PRIMITIVE {
						return None;
					}
					values[slot] = Value::decode(&cell)?;
					locals[slot] = id;
				}
				if matches!(op, Op::ResolveName | Op::GetProperty) {
					stack[depth] = Input::Scalar(slot);
					depth += 1;
					continue;
				}
				// A nested assignment must not overwrite an earlier read.
				if depth == 0
					|| stack[..depth - 1].contains(&Input::Scalar(slot))
				{
					return None;
				}
				written[slot] = true;
				Action::Copy(slot, stack[depth - 1].scalar()?)
			}
			Op::Drop if depth > 0 => {
				depth -= 1;
				continue;
			}
			Op::UpdateValue
				if depth > 0
					&& inst.data[compiler::UPDATE_REFERENCE_SLOTS] == 0 =>
			{
				let arithmetic = heap.read(pc);
				pc = arithmetic.edges[0];
				let input = stack[depth - 1].scalar()?;
				if inst.data[compiler::UPDATE_POSTFIX] != 0 {
					stack[depth - 1] = Input::Scalar(tmp + 1);
					depth += 1;
				}
				stack[depth - 1] = Input::Scalar(tmp);
				Action::Update(
					tmp,
					input,
					arithmetic.data[0] == Op::Subtract as u8,
				)
			}
			_ if depth >= 2 && arithmetic(op) => {
				depth -= 1;
				let a = stack[depth - 1].scalar()?;
				stack[depth - 1] = Input::Scalar(tmp);
				Action::Binary(tmp, op, a, stack[depth].scalar()?)
			}
			_ => return None,
		};
		actions[count] = action;
		count += 1;
	}
	None
}

fn execute_loop(
	actions: &[Action],
	values: &mut [Value; REGISTERS],
	job: &mut Record,
	work: u64,
	budget: u64,
) -> u64 {
	let mut left = budget;
	while left >= work {
		for &action in actions {
			match action {
				Action::Copy(dst, src) => values[dst] = values[src],
				Action::Binary(dst, op, a, b) => {
					values[dst] = binary(op, values[a], values[b])
				}
				Action::Update(dst, src, subtract) => {
					let v = values[src].numeric();
					values[dst + 1] = Value::Number(v);
					values[dst] =
						Value::Number(if subtract { v - 1.0 } else { v + 1.0 });
				}
				Action::Guard(reg, cost, target) => {
					if !values[reg].truthy() {
						job.edges[ACTIVE] = target;
						return budget - left + cost;
					}
				}
			}
		}
		left -= work;
	}
	budget - left
}
