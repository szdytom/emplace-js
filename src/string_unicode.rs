use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, syntax, text};

const SOURCE: usize = 0;
const CURSOR: usize = 1;
const WRITER: usize = 2;
const PHASE: usize = 0;
const REPAIR: usize = 1;
const OFFSET: usize = 2;

const CONVERT: u8 = 0;
const CHECK: u8 = 1;
const REBUILD: u8 = 2;

pub(crate) enum Step {
	Convert(Record),
	Pending,
	Done(Record),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	repair: bool,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::StringUnicode);
	state.data[REPAIR] = u8::from(repair);
	state.edges[SOURCE] = receiver;
	let value = heap.read(receiver);
	if value.data[0] == intrinsic::TEXT {
		set_source(heap, &mut state, value.edges[1]);
	}
	heap.allocate(state)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, string: Id) {
	let mut state = heap.read(id);
	set_source(heap, &mut state, string);
	heap.write(id, state);
}

fn set_source(heap: &Heap<'_>, state: &mut Record, string: Id) {
	state.edges[SOURCE] = string;
	state.edges[CURSOR] = heap.read(string).edges[0];
	state.data[OFFSET] = 0;
	state.data[PHASE] = CHECK;
}

fn boolean(result: bool) -> Record {
	let mut value = Record::new(Kind::Operand);
	Value::Boolean(result).encode(&mut value);
	value
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let phase = state.data[PHASE];
	let source = state.edges[SOURCE];
	let cursor = state.edges[CURSOR];
	let writer = state.edges[WRITER];
	let repair = state.data[REPAIR] != 0;
	if phase == CONVERT {
		return Ok(Step::Convert(heap.read(source)));
	}
	if cursor == Id::NONE {
		return Ok(Step::Done(match phase {
			REBUILD => text::output(heap, writer),
			_ if repair => text::operand(source),
			_ => boolean(true),
		}));
	}
	let (point, next, offset) =
		text::read_point(heap, cursor, state.data[OFFSET]);
	let unpaired = (0xd800..=0xdfff).contains(&point);
	if phase == CHECK && unpaired {
		if !repair {
			return Ok(Step::Done(boolean(false)));
		}
		state.edges[WRITER] = text::start_output(heap)?;
		state.edges[CURSOR] = heap.read(source).edges[0];
		state.data[OFFSET] = 0;
		state.data[PHASE] = REBUILD;
	} else {
		if phase == REBUILD {
			text::write_point(
				heap,
				writer,
				if unpaired { 0xfffd } else { point },
			)?;
		}
		state.edges[CURSOR] = next;
		state.data[OFFSET] = offset;
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let [source, cursor, writer, unused1, unused2] = state.edges;
	state.data[REPAIR] <= 1
		&& unused1 == Id::NONE
		&& unused2 == Id::NONE
		&& syntax::valid_cursor(heap, cursor, state.data[OFFSET])
		&& match state.data[PHASE] {
			CONVERT => {
				is(source, Kind::Operand)
					&& cursor == Id::NONE
					&& writer == Id::NONE
			}
			CHECK => is(source, Kind::Text) && writer == Id::NONE,
			REBUILD => {
				state.data[REPAIR] != 0
					&& is(source, Kind::Text)
					&& is(writer, Kind::TextBuilder)
			}
			_ => false,
		}
}
