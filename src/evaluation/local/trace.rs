//! Translate a closed scalar loop into register operations for this tick.
//! No heap pointers or translated instructions survive the call.

use super::*;

const LOCALS: usize = 16;
const REGISTERS: usize = LOCALS + 16;
const LIMIT: usize = 64;

#[derive(Clone, Copy)]
enum Action {
	Copy(usize, usize),
	Literal(usize, Value),
	Binary(usize, Op),
	Update(usize, bool, bool),
	Guard(u64, Id),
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
	if start
		!= if clones {
			heap.read(entry).edges[0]
		} else {
			entry
		} {
		return None;
	}
	let scope = current_scope(heap, job);
	let mut locals = [Id::NONE; LOCALS];
	let mut written = [false; LOCALS];
	let mut values = [Value::Undefined; REGISTERS];
	let mut actions = [Action::Copy(0, 0); LIMIT];
	let mut count = 0;
	let mut depth = LOCALS;
	let mut pc = start;
	let mut work = 0;
	for _ in 0..LIMIT {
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
			Op::CloneLoopScope if clones && depth == LOCALS => {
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
				if depth != LOCALS || work > budget {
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
						lexical::store(heap, id, heap.read(id), operand);
					}
				}
				return Some(spent);
			}
			Op::JumpFalse if depth == LOCALS + 1 => {
				depth -= 1;
				Action::Guard(work, inst.edges[1])
			}
			Op::Push => {
				depth += 1;
				Action::Literal(depth - 1, Value::decode(&inst)?)
			}
			Op::ResolveName | Op::SetName => {
				let (id, cost) = lookup(heap, scope, &inst, 64)?;
				work += cost - 1;
				let slot =
					locals.iter().position(|&v| v == id || v == Id::NONE)?;
				if locals[slot] == Id::NONE {
					let cell = heap.read(id);
					if cell.data[0] != intrinsic::PRIMITIVE {
						return None;
					}
					values[slot] = Value::decode(&cell)?;
					locals[slot] = id;
				}
				if op == Op::ResolveName {
					depth += 1;
					Action::Copy(depth - 1, slot)
				} else if depth > LOCALS {
					written[slot] = true;
					Action::Copy(slot, depth - 1)
				} else {
					return None;
				}
			}
			Op::Drop if depth > LOCALS => {
				depth -= 1;
				continue;
			}
			Op::UpdateValue
				if depth > LOCALS
					&& inst.data[compiler::UPDATE_REFERENCE_SLOTS] == 0 =>
			{
				let arithmetic = heap.read(pc);
				pc = arithmetic.edges[0];
				let postfix = inst.data[compiler::UPDATE_POSTFIX] != 0;
				let input = depth - 1;
				depth += usize::from(postfix);
				Action::Update(
					input,
					postfix,
					arithmetic.data[0] == Op::Subtract as u8,
				)
			}
			_ if depth >= LOCALS + 2 && arithmetic(op) => {
				depth -= 1;
				Action::Binary(depth - 1, op)
			}
			_ => return None,
		};
		if depth > REGISTERS {
			return None;
		}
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
				Action::Literal(dst, v) => values[dst] = v,
				Action::Binary(i, op) => {
					values[i] = binary(op, values[i], values[i + 1])
				}
				Action::Update(i, postfix, subtract) => {
					let v = values[i].numeric();
					if postfix {
						values[i] = Value::Number(v);
					}
					values[i + usize::from(postfix)] =
						Value::Number(if subtract { v - 1.0 } else { v + 1.0 });
				}
				Action::Guard(cost, target) => {
					if !values[LOCALS].truthy() {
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
