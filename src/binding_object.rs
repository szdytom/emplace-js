use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, evaluation, object};

const REST: usize = 0;
const SOURCE: usize = 1;
const EXCLUDED: usize = 2;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	source: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut frame = Record::new(Kind::BindingObject);
	frame.edges[REST] = heap.read(source).edges[0];
	frame.edges[SOURCE] = source;
	frame.edges[EXCLUDED] = object::wrap(heap, None)?.edges[1];
	heap.allocate(frame)
}

pub(crate) fn source(heap: &Heap<'_>, frame: Record) -> Record {
	heap.read(frame.edges[SOURCE])
}

pub(crate) fn exclusions(frame: Record) -> Id {
	frame.edges[EXCLUDED]
}

pub(crate) fn valid(heap: &Heap<'_>, frame: Record) -> bool {
	evaluation::valid_stack_slot(heap, frame.edges[REST])
		&& heap.get(frame.edges[SOURCE]).is_some_and(|value| {
			value.kind == Kind::Operand && value.edges[0] == frame.edges[REST]
		})
		&& heap
			.get(frame.edges[EXCLUDED])
			.is_some_and(|object| object.kind == Kind::Object)
		&& frame.edges[3..].iter().all(|&edge| edge == Id::NONE)
}
