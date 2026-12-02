use crate::apply_arguments::Request;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, text};

const RECEIVER: usize = 0;
const NAME: usize = 1;
const MESSAGE: usize = 2;
const WRITER: usize = 3;
const PHASE: usize = 0;
const READ_NAME: u8 = 0;
const DEFAULT_NAME: u8 = 1;
const CONVERT_NAME: u8 = 2;
const READ_MESSAGE: u8 = 3;
const CONVERT_MESSAGE: u8 = 4;
const ASSEMBLE: u8 = 5;
const COPY_NAME: u8 = 6;
const SEPARATOR: u8 = 7;
const COPY_MESSAGE: u8 = 8;

pub(crate) enum Step {
	Pending,
	Read(Request),
	Convert(Record),
	Done(Record),
	Range,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::ErrorString);
	state.edges[RECEIVER] = receiver;
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let [receiver, name, message, writer, _] = state.edges;
	let phase = state.data[PHASE];
	match phase {
		READ_NAME | READ_MESSAGE => {
			return Ok(Step::Read(Request::Named {
				receiver: heap.read(receiver),
				name: if phase == READ_NAME {
					"name"
				} else {
					"message"
				},
			}));
		}
		DEFAULT_NAME => {
			state.edges[NAME] = text::ascii(heap, "Error")?;
			state.data[PHASE] = READ_MESSAGE;
		}
		CONVERT_NAME | CONVERT_MESSAGE => {
			let value = if phase == CONVERT_NAME { name } else { message };
			return Ok(Step::Convert(heap.read(value)));
		}
		ASSEMBLE => {
			const SEPARATOR_BYTES: u32 = 2;
			let name_bytes = heap.read(name).word(4);
			let message_bytes =
				heap.get(message).map_or(0, |text| text.word(4));
			if message_bytes == 0 {
				return Ok(Step::Done(text::operand(name)));
			}
			if name_bytes == 0 {
				return Ok(Step::Done(text::operand(message)));
			}
			if name_bytes
				.checked_add(message_bytes)
				.and_then(|sum| sum.checked_add(SEPARATOR_BYTES))
				.is_none()
			{
				return Ok(Step::Range);
			}
			let writer = text::start_output(heap)?;
			text::append_text(heap, writer, name);
			state.edges[WRITER] = writer;
			state.data[PHASE] = COPY_NAME;
		}
		COPY_NAME | COPY_MESSAGE => match text::step(heap, writer)? {
			text::Build::Running => {}
			text::Build::Done(output) if phase == COPY_MESSAGE => {
				return Ok(Step::Done(text::operand(output)));
			}
			text::Build::Done(_) => state.data[PHASE] = SEPARATOR,
			text::Build::Invalid => unreachable!(),
		},
		SEPARATOR => {
			text::write_ascii(heap, writer, b": ")?;
			text::append_text(heap, writer, message);
			state.data[PHASE] = COPY_MESSAGE;
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	let undefined = value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined);
	state.data[PHASE] = match state.data[PHASE] {
		READ_NAME if undefined => DEFAULT_NAME,
		READ_NAME => {
			state.edges[NAME] = slot;
			CONVERT_NAME
		}
		CONVERT_NAME => {
			state.edges[NAME] = value.edges[1];
			READ_MESSAGE
		}
		READ_MESSAGE if undefined => ASSEMBLE,
		READ_MESSAGE => {
			state.edges[MESSAGE] = slot;
			CONVERT_MESSAGE
		}
		CONVERT_MESSAGE => {
			state.edges[MESSAGE] = value.edges[1];
			ASSEMBLE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	value.edges[0]
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let [receiver, name, message, writer, unused] = state.edges;
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let phase = state.data[PHASE];
	is(receiver, Kind::Operand)
		&& unused == Id::NONE
		&& match phase {
			READ_NAME | DEFAULT_NAME => name == Id::NONE,
			CONVERT_NAME => is(name, Kind::Operand),
			READ_MESSAGE..=COPY_MESSAGE => is(name, Kind::Text),
			_ => false,
		}
		&& match phase {
			READ_NAME..=READ_MESSAGE => message == Id::NONE,
			CONVERT_MESSAGE => is(message, Kind::Operand),
			ASSEMBLE => message == Id::NONE || is(message, Kind::Text),
			COPY_NAME..=COPY_MESSAGE => is(message, Kind::Text),
			_ => false,
		}
		&& if phase >= COPY_NAME {
			is(writer, Kind::TextBuilder)
		} else {
			writer == Id::NONE
		}
}
