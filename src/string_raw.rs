use crate::apply_arguments::{Request, to_length};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, object, text};

const SOURCE: usize = 0;
const ARGUMENTS: usize = 1;
const VALUE: usize = 2;
const WRITER: usize = 3;
const INDEX: usize = 8;
const LENGTH: usize = 16;

const READ_RAW: u8 = 0;
const WRAP_RAW: u8 = 1;
const READ_LENGTH: u8 = 2;
const CONVERT_LENGTH: u8 = 3;
const READ_SEGMENT: u8 = 4;
const CONVERT_SEGMENT: u8 = 5;
const APPEND_SEGMENT: u8 = 6;
const CONVERT_SUBSTITUTION: u8 = 7;
const APPEND_SUBSTITUTION: u8 = 8;
const DONE: u8 = 9;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Convert(Record),
	Done(Record),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	arguments: Id,
) -> Result<Option<Id>, MemoryError> {
	let Some(mut template) = heap
		.get(arguments)
		.filter(|value| !object::is_nullish(*value))
	else {
		return Ok(None);
	};
	let mut state = Record::new(Kind::StringRaw);
	state.edges[ARGUMENTS] = template.edges[0];
	let wrapper = object::wrapper_slots(heap, template);
	heap.require(4 + wrapper)?;
	if wrapper != 0 {
		template = object::wrap(heap, Some(template))?;
	}
	template.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut template);
	state.edges[SOURCE] = heap.allocate(template)?;
	state.edges[WRITER] = text::start_output(heap)?;
	heap.allocate(state).map(Some)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let source = heap.read(state.edges[SOURCE]);
	let writer = state.edges[WRITER];
	let phase = state.data[0];
	Ok(match phase {
		READ_RAW => Step::Request(Request::Named {
			receiver: source,
			name: "raw",
		}),
		WRAP_RAW => {
			if object::is_nullish(source) {
				return Ok(Step::TypeError);
			}
			if object::wrapper_slots(heap, source) != 0 {
				let wrapped = object::wrap(heap, Some(source))?;
				heap.write(state.edges[SOURCE], wrapped);
			}
			state.data[0] = READ_LENGTH;
			heap.write(id, state);
			Step::Pending
		}
		READ_LENGTH => Step::Request(Request::Length(source)),
		CONVERT_LENGTH => {
			Step::Request(Request::Number(heap.read(state.edges[VALUE])))
		}
		READ_SEGMENT => Step::Request(Request::Element {
			receiver: source,
			index: state.number(INDEX),
		}),
		CONVERT_SEGMENT => Step::Convert(heap.read(state.edges[VALUE])),
		CONVERT_SUBSTITUTION => {
			Step::Convert(heap.read(state.edges[ARGUMENTS]))
		}
		APPEND_SEGMENT | APPEND_SUBSTITUTION => match text::step(heap, writer)?
		{
			text::Build::Running => Step::Pending,
			text::Build::Invalid => unreachable!(),
			text::Build::Done(_) => {
				let next = state.number(INDEX) + 1;
				state.data[0] = if next == state.number(LENGTH) {
					DONE
				} else if phase == APPEND_SEGMENT
					&& state.edges[ARGUMENTS] != Id::NONE
				{
					CONVERT_SUBSTITUTION
				} else {
					state.set_number(INDEX, next);
					READ_SEGMENT
				};
				heap.write(id, state);
				Step::Pending
			}
		},
		DONE => Step::Done(text::output(heap, writer)),
		_ => unreachable!(),
	})
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let stack = value.edges[0];
	let phase = state.data[0];
	if matches!(phase, READ_RAW | READ_LENGTH | READ_SEGMENT) {
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut value);
		heap.write(slot, value);
	}
	state.data[0] = match phase {
		READ_RAW => {
			state.edges[SOURCE] = slot;
			WRAP_RAW
		}
		READ_LENGTH | READ_SEGMENT => {
			state.edges[VALUE] = slot;
			if phase == READ_LENGTH {
				CONVERT_LENGTH
			} else {
				CONVERT_SEGMENT
			}
		}
		CONVERT_LENGTH => {
			let length = to_length(Value::decode(&value).unwrap().numeric());
			state.set_number(LENGTH, length);
			state.edges[VALUE] = Id::NONE;
			if length == 0 { DONE } else { READ_SEGMENT }
		}
		CONVERT_SEGMENT | CONVERT_SUBSTITUTION => {
			text::append_text(heap, state.edges[WRITER], value.edges[1]);
			state.edges[VALUE] = Id::NONE;
			if phase == CONVERT_SEGMENT {
				APPEND_SEGMENT
			} else {
				state.edges[ARGUMENTS] =
					heap.read(state.edges[ARGUMENTS]).edges[0];
				APPEND_SUBSTITUTION
			}
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	stack
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let phase = state.data[0];
	let length = state.number(LENGTH);
	let index = state.number(INDEX);
	phase <= DONE
		&& length <= 9_007_199_254_740_991
		&& (if phase < READ_SEGMENT {
			length == 0 && index == 0
		} else {
			index < length || phase == DONE && length == 0 && index == 0
		})
		&& is(state.edges[SOURCE], Kind::Operand)
		&& (is(state.edges[ARGUMENTS], Kind::Operand)
			|| state.edges[ARGUMENTS] == Id::NONE
				&& phase != CONVERT_SUBSTITUTION)
		&& if matches!(phase, CONVERT_LENGTH | CONVERT_SEGMENT) {
			is(state.edges[VALUE], Kind::Operand)
		} else {
			state.edges[VALUE] == Id::NONE
		}
		&& is(state.edges[WRITER], Kind::TextBuilder)
		&& state.edges[4] == Id::NONE
}
