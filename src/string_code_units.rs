use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, text, truncated_modulo};

const ARGUMENT: usize = 0;
const WRITER: usize = 1;
const CODE_POINTS: usize = 0;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	arguments: Id,
	code_points: bool,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut state = Record::new(Kind::StringCodeUnits);
	state.edges[ARGUMENT] = arguments;
	state.edges[WRITER] = text::start_output(heap)?;
	state.data[CODE_POINTS] = u8::from(code_points);
	heap.allocate(state)
}

pub(crate) enum Step {
	Convert(Record),
	Done(Record),
}

pub(crate) fn step(heap: &Heap<'_>, state: Record) -> Step {
	heap.get(state.edges[ARGUMENT]).map_or_else(
		|| Step::Done(text::output(heap, state.edges[WRITER])),
		Step::Convert,
	)
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	value: Record,
) -> Result<bool, MemoryError> {
	let mut state = heap.read(id);
	let number = Value::decode(&value).unwrap().numeric();
	let point = if state.data[CODE_POINTS] == 0 {
		truncated_modulo(number, 16)
	} else if number == libm::trunc(number)
		&& (0.0..=1_114_111.0).contains(&number)
	{
		number as u32
	} else {
		return Ok(false);
	};
	text::write_point(heap, state.edges[WRITER], point)?;
	state.edges[ARGUMENT] = heap.read(state.edges[ARGUMENT]).edges[0];
	heap.write(id, state);
	Ok(true)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	state.data[CODE_POINTS] <= 1
		&& (state.edges[ARGUMENT] == Id::NONE
			|| heap
				.get(state.edges[ARGUMENT])
				.is_some_and(|value| value.kind == Kind::Operand))
		&& heap
			.get(state.edges[WRITER])
			.is_some_and(|builder| builder.kind == Kind::TextBuilder)
		&& state.edges[2..].iter().all(|&edge| edge == Id::NONE)
}
