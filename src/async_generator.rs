use crate::compiler::Op;
use crate::generator::{self, Resume};
use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, object, symbol};

pub(crate) const CONTEXT: usize = 0;
const HEAD: usize = 1;
const TAIL: usize = 2;
pub(crate) const CODE: usize = 3;
pub(crate) const DISPATCH: usize = 4;
const BUSY: usize = 0;

const NEXT: usize = 0;
const PROMISE: usize = 1;
const ARGUMENT: usize = 2;

pub(crate) fn instance_prototype(
	heap: &mut Heap<'_>,
) -> Result<Id, MemoryError> {
	let existing = symbol::async_generator_prototype(heap);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let parent = object::object_prototype(heap)?;
	object::function_constructor(heap)?;
	let iterator = symbol::well_known(heap, symbol::ASYNC_ITERATOR)?;
	symbol::well_known(heap, symbol::TO_STRING_TAG)?;
	heap.require(32)?;
	let prototype = object::with_prototype(heap, parent)?;
	object::set_data_property(
		heap,
		prototype,
		Id::NONE,
		object::PropertyKey::Symbol(iterator),
		intrinsic::callable_value(Builtin::IteratorIdentity),
		object::WRITABLE | object::CONFIGURABLE,
	)?;
	let (generator, _) = generator::build_prototypes(heap, prototype, true)?;
	symbol::set_async_generator_prototype(heap, generator);
	Ok(generator)
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	instance_prototype(heap)?;
	Ok(object::find_builtin(
		heap,
		Builtin::AsyncGeneratorFunction,
		0,
	))
}

pub(crate) fn create(
	heap: &mut Heap<'_>,
	context: Id,
	code: Id,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut resolve = Record::new(Kind::Instruction);
	resolve.data[0] = Op::AsyncGeneratorResolve as u8;
	let mut dispatch = Record::new(Kind::Instruction);
	dispatch.data[0] = Op::AsyncGeneratorContinue as u8;
	dispatch.edges[0] = heap.allocate(resolve)?;
	let mut state = Record::new(Kind::AsyncGenerator);
	state.edges[CONTEXT] = context;
	state.edges[CODE] = code;
	state.edges[DISPATCH] = heap.allocate(dispatch)?;
	heap.allocate(state)
}

pub(crate) fn state(heap: &Heap<'_>, receiver: Record) -> Option<Id> {
	generator::state(heap, receiver, generator::ASYNC_OBJECT_MODE)
}

pub(crate) fn enqueue(
	heap: &mut Heap<'_>,
	id: Id,
	resume: Resume,
	mut value: Record,
) -> Result<(Id, bool), MemoryError> {
	let mut state = heap.read(id);
	let activate = state.data[BUSY] == 0;
	heap.require(3 + 2 * u32::from(activate))?;
	let promise = heap.allocate(Record::new(Kind::Promise))?;
	let mut request = Record::new(Kind::AsyncGeneratorRequest);
	request.data[0] = resume as u8;
	request.edges[PROMISE] = promise;
	intrinsic::detach_receiver(&mut value);
	value.edges[0] = Id::NONE;
	request.edges[ARGUMENT] = heap.allocate(value)?;
	let tail = heap.allocate(request)?;
	if let Some(mut previous) = heap.get(state.edges[TAIL]) {
		previous.edges[NEXT] = tail;
		heap.write(state.edges[TAIL], previous);
	} else {
		state.edges[HEAD] = tail;
	}
	state.edges[TAIL] = tail;
	state.data[BUSY] = 1;
	heap.write(id, state);
	Ok((promise, activate))
}

pub(crate) struct Request {
	pub(crate) resume: Resume,
	pub(crate) argument: Id,
	pub(crate) promise: Id,
}

pub(crate) fn request(heap: &Heap<'_>, state: Record) -> Option<Request> {
	let request = heap.get(state.edges[HEAD])?;
	Some(Request {
		resume: Resume::decode(request.data[0]).unwrap(),
		argument: request.edges[ARGUMENT],
		promise: request.edges[PROMISE],
	})
}

pub(crate) fn dequeue(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	let request_id = state.edges[HEAD];
	let mut request = heap.read(request_id);
	state.edges[HEAD] = request.edges[NEXT];
	if state.edges[HEAD] == Id::NONE {
		state.edges[TAIL] = Id::NONE;
	}
	request.edges[NEXT] = Id::NONE;
	heap.write(request_id, request);
	heap.write(id, state);
}

pub(crate) fn idle(heap: &mut Heap<'_>, id: Id) {
	let mut state = heap.read(id);
	state.data[BUSY] = 0;
	heap.write(id, state);
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	if record.kind == Kind::AsyncGeneratorRequest {
		let next = record.edges[NEXT];
		return Resume::decode(record.data[0]).is_some()
			&& (next == Id::NONE || is(next, Kind::AsyncGeneratorRequest))
			&& is(record.edges[PROMISE], Kind::Promise)
			&& is(record.edges[ARGUMENT], Kind::Operand)
			&& record.edges[3..].iter().all(|&edge| edge == Id::NONE);
	}
	if record.data[BUSY] > 1
		|| !is(record.edges[CONTEXT], Kind::GeneratorContext)
		|| !is(record.edges[CODE], Kind::Code)
		|| !heap.get(record.edges[DISPATCH]).is_some_and(|op| {
			op.kind == Kind::Instruction
				&& op.data[0] == Op::AsyncGeneratorContinue as u8
				&& heap.get(op.edges[0]).is_some_and(|resolve| {
					resolve.kind == Kind::Instruction
						&& resolve.data[0] == Op::AsyncGeneratorResolve as u8
				})
		}) {
		return false;
	}
	let mut next = record.edges[HEAD];
	let mut last = Id::NONE;
	let running =
		heap.read(record.edges[CONTEXT]).data[0] == generator::RUNNING;
	if (record.data[BUSY] == 0 && next != Id::NONE)
		|| (running && next == Id::NONE)
	{
		return false;
	}
	for _ in 0..=heap.end() {
		if next == Id::NONE {
			return last == record.edges[TAIL];
		}
		let Some(request) = heap
			.get(next)
			.filter(|request| request.kind == Kind::AsyncGeneratorRequest)
		else {
			return false;
		};
		last = next;
		next = request.edges[NEXT];
	}
	false
}
