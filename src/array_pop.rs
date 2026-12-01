use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, apply_arguments, array, coercion, intrinsic, object,
	syntax,
};

const FRAME: usize = 1;
const LENGTH_NAME: usize = 2;
const PHASE: usize = 1;
const INDEX: usize = 8;

const LENGTH: u8 = 0;
const ELEMENT: u8 = 1;
const DELETED: u8 = 2;
const RESIZED: u8 = 3;

pub(crate) struct Running {
	pub(crate) stack: Id,
	pub(crate) instruction: Id,
}

pub(crate) enum Step {
	Run(Running),
	Done { stack: Id, value: Record },
}

fn instruction(op: Op, next: Id) -> Record {
	let mut record = Record::new(Kind::Instruction);
	record.data[0] = op as u8;
	record.edges[0] = next;
	record
}

fn length_property(op: Op, next: Id, name: Id) -> Record {
	let mut record = instruction(op, next);
	record.edges[1] = name;
	record.set_word(16, 6);
	record
}

fn numeric(value: f64, stack: Id) -> Record {
	let mut operand = Record::new(Kind::Operand);
	Value::Number(value).encode(&mut operand);
	operand.edges[0] = stack;
	operand
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	stack: Id,
	frame: Id,
	next: Id,
	mut receiver: Record,
) -> Result<Option<Running>, MemoryError> {
	let array = receiver.data[0] == intrinsic::ARRAY;
	let wrapper = match receiver.data[0] {
		intrinsic::PRIMITIVE => {
			if matches!(
				Value::decode(&receiver),
				Some(Value::Null | Value::Undefined)
			) {
				return Ok(None);
			}
			1
		}
		intrinsic::TEXT => object::string_wrapper_slots(heap),
		intrinsic::SYMBOL => 1 + crate::symbol::prototype_slots(heap),
		_ => 0,
	};
	heap.require(if array { 4 } else { 6 + wrapper })?;
	if coercion::is_primitive(receiver) {
		receiver = object::wrap(heap, Some(receiver))?;
	}
	receiver.edges[0] = stack;
	let base = heap.allocate(receiver)?;
	let name = syntax::store_source(heap, "length", 0)?;
	let mut resume = instruction(Op::ArrayPopContinue, next);
	resume.edges[FRAME] = frame;
	resume.edges[LENGTH_NAME] = name;
	let resume = heap.allocate(resume)?;
	let running = if array {
		let length = f64::from(array::length(heap, receiver.edges[1]));
		Running {
			stack: heap.allocate(numeric(length, base))?,
			instruction: resume,
		}
	} else {
		let number = heap.allocate(instruction(Op::Positive, resume))?;
		let read =
			heap.allocate(length_property(Op::GetProperty, number, name))?;
		receiver.edges[0] = base;
		Running {
			stack: heap.allocate(receiver)?,
			instruction: read,
		}
	};
	Ok(Some(running))
}

fn access(
	heap: &mut Heap<'_>,
	resume: Record,
	op: Op,
	mut receiver: Record,
	stack: Id,
) -> Result<Step, MemoryError> {
	heap.require(4)?;
	let index = resume.number(INDEX) as f64;
	let name = resume.edges[LENGTH_NAME];
	let resume = heap.allocate(resume)?;
	let access = if op == Op::SetProperty {
		length_property(op, resume, name)
	} else {
		instruction(op, resume)
	};
	let access = heap.allocate(access)?;
	receiver.edges[0] = stack;
	let receiver = heap.allocate(receiver)?;
	let stack = heap.allocate(numeric(index, receiver))?;
	Ok(Step::Run(Running {
		stack,
		instruction: access,
	}))
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	stack: Id,
	mut resume: Record,
) -> Result<Step, MemoryError> {
	let input = heap.read(stack);
	match resume.data[PHASE] {
		LENGTH => {
			let length = apply_arguments::to_length(
				Value::decode(&input).unwrap().numeric(),
			);
			let owner = heap.read(input.edges[0]);
			if length == 0 {
				heap.require(5)?;
				let mut result = Record::new(Kind::Operand);
				result.edges[0] = input.edges[0];
				let result = heap.allocate(result)?;
				resume.data[PHASE] = RESIZED;
				access(heap, resume, Op::SetProperty, owner, result)
			} else {
				resume.data[PHASE] = ELEMENT;
				resume.set_number(INDEX, length - 1);
				access(heap, resume, Op::GetIndex, owner, input.edges[0])
			}
		}
		ELEMENT => {
			let owner = heap.read(input.edges[0]);
			resume.data[PHASE] = DELETED;
			access(heap, resume, Op::DeleteIndex, owner, stack)
		}
		DELETED => {
			let value = heap.read(input.edges[0]);
			let owner = heap.read(value.edges[0]);
			resume.data[PHASE] = RESIZED;
			access(heap, resume, Op::SetProperty, owner, input.edges[0])
		}
		RESIZED => {
			let mut value = heap.read(input.edges[0]);
			let stack = heap.read(value.edges[0]).edges[0];
			intrinsic::detach_receiver(&mut value);
			Ok(Step::Done { stack, value })
		}
		_ => unreachable!(),
	}
}

pub(crate) fn valid(heap: &Heap<'_>, resume: Record) -> bool {
	resume.data[PHASE] <= RESIZED
		&& resume.number(INDEX) < 9_007_199_254_740_991
		&& syntax::has_span(heap, resume.edges[LENGTH_NAME], 0, 6)
		&& syntax::span_matches(
			heap,
			resume.edges[LENGTH_NAME],
			0,
			6,
			b"length",
		)
		&& resume.edges[3..].iter().all(|&edge| edge == Id::NONE)
}
