use crate::compiler::{self, CompileStep, Op};
use crate::heap::{Heap, Id, Kind, Record};
use crate::syntax::{self, LexStep};
use crate::{
	Interpreter, MemoryError, ScriptError, StartError, StepStatus, Value,
};

pub(crate) const JOB: usize = 1;
const SOURCE: usize = 0;
const ACTIVE: usize = 1;
const STACK: usize = 2;
const CODE: usize = 3;

const LEX: u8 = 0;
const COMPILE: u8 = 1;
const RUN: u8 = 2;
const COMPLETE: u8 = 3;
const SYNTAX: u8 = 4;
const THROW: u8 = 5;

const NORMAL: u8 = 0;
const FINISH_COLLECTION: u8 = 1;
const COLLECT: u8 = 2;
const RETRY: u8 = 3;

impl Interpreter<'_> {
	/// Schedules a UTF-8 source as a strict JavaScript module.
	///
	/// This copies the caller's source into interpreter memory. Lexer and
	/// compiler work begins when the host calls [`Self::step`].
	pub fn start_module(&mut self, source: &str) -> Result<(), StartError> {
		let mut root = self.heap.read(self.root);
		if let Some(job) = self.heap.get(root.edges[JOB])
			&& status(&job).is_none()
		{
			return Err(StartError::Busy);
		}
		let source = syntax::store_source(&mut self.heap, source)?;
		let mut job = Record::new(Kind::Evaluation);
		job.edges[SOURCE] = source;
		job.edges[ACTIVE] = self.heap.allocate(syntax::start(source))?;
		root.edges[JOB] = self.heap.allocate(job)?;
		self.heap.write(self.root, root);
		Ok(())
	}

	/// Drives the current evaluation with at most the supplied logical work.
	pub fn step(&mut self, mut budget: u64) -> StepStatus {
		let id = self.heap.read(self.root).edges[JOB];
		if id == Id::NONE {
			return StepStatus::Idle;
		}
		loop {
			let mut job = self.heap.read(id);
			if let Some(status) = status(&job) {
				return status;
			}
			if budget == 0 {
				return StepStatus::BudgetExhausted;
			}
			budget -= 1;
			match job.data[1] {
				FINISH_COLLECTION | COLLECT => {
					if self.heap.collect_step() {
						job.data[1] += 1;
					}
				}
				recovery => match advance(&mut self.heap, &mut job) {
					Ok(()) => job.data[1] = NORMAL,
					Err(_) if recovery == RETRY => {
						return StepStatus::MemoryExhausted;
					}
					Err(_) => {
						job.data[1] = if self.heap.is_collecting() {
							FINISH_COLLECTION
						} else {
							COLLECT
						};
					}
				},
			}
			self.heap.write(id, job);
		}
	}
}

fn status(job: &Record) -> Option<StepStatus> {
	Some(match job.data[0] {
		COMPLETE => StepStatus::Complete,
		SYNTAX => StepStatus::Failed(ScriptError::Syntax {
			offset: job.word(4),
		}),
		THROW => {
			StepStatus::Failed(ScriptError::Thrown(Value::decode(job).unwrap()))
		}
		_ => return None,
	})
}

fn advance(heap: &mut Heap<'_>, job: &mut Record) -> Result<(), MemoryError> {
	match job.data[0] {
		LEX => match syntax::step(heap, job.edges[ACTIVE])? {
			LexStep::Running => {}
			LexStep::Finished(tokens) => {
				job.edges[ACTIVE] = compiler::start(heap, tokens)?;
				job.data[0] = COMPILE;
			}
			LexStep::Syntax(offset) => syntax_error(job, offset),
		},
		COMPILE => match compiler::step(heap, job.edges[ACTIVE])? {
			CompileStep::Running => {}
			CompileStep::Finished(code) => {
				job.edges[ACTIVE] = code;
				job.edges[CODE] = code;
				job.data[0] = RUN;
			}
			CompileStep::Syntax(offset) => syntax_error(job, offset),
		},
		RUN => execute(heap, job)?,
		_ => unreachable!(),
	}
	Ok(())
}

fn syntax_error(job: &mut Record, offset: u32) {
	job.data[0] = SYNTAX;
	job.set_word(4, offset);
	job.edges[ACTIVE] = Id::NONE;
}

fn execute(heap: &mut Heap<'_>, job: &mut Record) -> Result<(), MemoryError> {
	if job.edges[ACTIVE] == Id::NONE {
		job.data[0] = COMPLETE;
		return Ok(());
	}
	let instruction = heap.read(job.edges[ACTIVE]);
	let op = Op::decode(instruction.data[0]).unwrap();
	let mut next = instruction.edges[0];

	match op {
		Op::Nop => {}
		Op::Push => {
			let mut operand = Record::new(Kind::Operand);
			operand.edges[0] = job.edges[STACK];
			Value::decode(&instruction).unwrap().encode(&mut operand);
			job.edges[STACK] = heap.allocate(operand)?;
		}
		Op::Jump => next = instruction.edges[1],
		_ => {
			let top = job.edges[STACK];
			let mut operand = heap.read(top);
			let value = Value::decode(&operand).unwrap();
			match op {
				Op::Drop => job.edges[STACK] = operand.edges[0],
				Op::Throw => {
					job.data[0] = THROW;
					value.encode(job);
					job.edges[STACK] = Id::NONE;
					next = Id::NONE;
				}
				Op::JumpFalse => {
					job.edges[STACK] = operand.edges[0];
					if !value.truthy() {
						next = instruction.edges[1];
					}
				}
				Op::Positive | Op::Negative | Op::Not => {
					let result = match op {
						Op::Positive => Value::Number(value.numeric()),
						Op::Negative => Value::Number(-value.numeric()),
						_ => Value::Boolean(!value.truthy()),
					};
					result.encode(&mut operand);
					heap.write(top, operand);
				}
				_ => {
					let left_id = operand.edges[0];
					let mut left = heap.read(left_id);
					let a = Value::decode(&left).unwrap();
					binary(op, a, value).encode(&mut left);
					heap.write(left_id, left);
					job.edges[STACK] = left_id;
				}
			}
		}
	}
	job.edges[ACTIVE] = next;
	Ok(())
}

fn binary(op: Op, left: Value, right: Value) -> Value {
	let a = left.numeric();
	let b = right.numeric();
	match op {
		Op::Add => Value::Number(a + b),
		Op::Subtract => Value::Number(a - b),
		Op::Multiply => Value::Number(a * b),
		Op::Divide => Value::Number(a / b),
		Op::Remainder => Value::Number(a % b),
		Op::Less => Value::Boolean(a < b),
		Op::LessEqual => Value::Boolean(a <= b),
		Op::Greater => Value::Boolean(a > b),
		Op::GreaterEqual => Value::Boolean(a >= b),
		Op::StrictEqual => Value::Boolean(left == right),
		Op::StrictNotEqual => Value::Boolean(left != right),
		_ => unreachable!(),
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Evaluation => {
			let active = record.edges[ACTIVE];
			let correct_phase = match record.data[0] {
				LEX => is(active, Kind::Lexer),
				COMPILE => is(active, Kind::Compiler),
				RUN => optional(active, Kind::Instruction),
				COMPLETE | SYNTAX | THROW => active == Id::NONE,
				_ => false,
			};
			correct_phase
				&& record.data[1] <= RETRY
				&& (record.data[0] != THROW || Value::decode(&record).is_some())
				&& optional(record.edges[SOURCE], Kind::Source)
				&& optional(record.edges[STACK], Kind::Operand)
				&& optional(record.edges[CODE], Kind::Instruction)
		}
		Kind::Operand => {
			Value::decode(&record).is_some()
				&& optional(record.edges[0], Kind::Operand)
		}
		_ => unreachable!(),
	}
}
