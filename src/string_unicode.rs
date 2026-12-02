mod casing;
mod data;

use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::Builtin;
use crate::{MemoryError, Value, intrinsic, syntax, text};

const SOURCE: usize = 0;
const CURSOR: usize = 1;
const WRITER: usize = 2;
const LOOKAHEAD: usize = 3;
const PHASE: usize = 0;
const MODE: usize = 1;
const OFFSET: usize = 2;
const PRECEDING_CASED: usize = 3;
const LOOK_OFFSET: usize = 4;

const CONVERT: u8 = 0;
const CHECK: u8 = 1;
const REBUILD: u8 = 2;
const CASE_MAP: u8 = 3;
const SIGMA: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Mode {
	Check,
	Repair,
	Lower,
	Upper,
}

impl Mode {
	fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			0 => Self::Check,
			1 => Self::Repair,
			2 => Self::Lower,
			3 => Self::Upper,
			_ => return None,
		})
	}

	pub(crate) fn for_builtin(builtin: Builtin) -> Option<Self> {
		Some(match builtin {
			Builtin::StringIsWellFormed => Self::Check,
			Builtin::StringToWellFormed => Self::Repair,
			Builtin::StringToLowerCase | Builtin::StringToLocaleLowerCase => {
				Self::Lower
			}
			Builtin::StringToUpperCase | Builtin::StringToLocaleUpperCase => {
				Self::Upper
			}
			_ => return None,
		})
	}

	fn cases(self) -> bool {
		matches!(self, Self::Lower | Self::Upper)
	}
}

pub(crate) enum Step {
	Convert(Record),
	Pending,
	Done(Record),
	Range,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	mode: Mode,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::StringUnicode);
	state.data[MODE] = mode as u8;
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
	let mode = Mode::decode(state.data[MODE]).unwrap();
	if phase == CONVERT {
		return Ok(Step::Convert(heap.read(source)));
	}
	if phase == SIGMA {
		return finish_sigma(heap, id, state);
	}
	if cursor == Id::NONE {
		return Ok(Step::Done(match phase {
			REBUILD | CASE_MAP => text::output(heap, writer),
			_ if mode == Mode::Check => boolean(true),
			_ => text::operand(source),
		}));
	}
	if mode.cases() && phase == CHECK {
		state.edges[WRITER] = text::start_output(heap)?;
		state.data[PHASE] = CASE_MAP;
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	let (point, next, offset) =
		text::read_point(heap, cursor, state.data[OFFSET]);
	if phase == CASE_MAP {
		state.edges[CURSOR] = next;
		state.data[OFFSET] = offset;
		return map_point(heap, id, state, mode, point);
	}
	let unpaired = (0xd800..=0xdfff).contains(&point);
	if phase == CHECK && unpaired {
		if mode == Mode::Check {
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

fn map_point(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	mode: Mode,
	point: u32,
) -> Result<Step, MemoryError> {
	let lower = mode == Mode::Lower;
	if lower && point == 0x03a3 && state.data[PRECEDING_CASED] != 0 {
		state.edges[LOOKAHEAD] = state.edges[CURSOR];
		state.data[LOOK_OFFSET] = state.data[OFFSET];
		state.data[PHASE] = SIGMA;
	} else {
		let (mapped, count) = casing::mapping(point, lower);
		if !write_points(heap, state.edges[WRITER], &mapped[..count])? {
			return Ok(Step::Range);
		}
		if lower && !casing::is_case_ignorable(point) {
			state.data[PRECEDING_CASED] = u8::from(casing::is_cased(point));
		}
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

fn finish_sigma(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
) -> Result<Step, MemoryError> {
	let look = state.edges[LOOKAHEAD];
	let mut final_sigma = true;
	if look != Id::NONE {
		let (point, next, offset) =
			text::read_point(heap, look, state.data[LOOK_OFFSET]);
		if casing::is_case_ignorable(point) {
			state.edges[LOOKAHEAD] = next;
			state.data[LOOK_OFFSET] = offset;
			heap.write(id, state);
			return Ok(Step::Pending);
		}
		final_sigma = !casing::is_cased(point);
	}
	let point = if final_sigma { 0x03c2 } else { 0x03c3 };
	if !write_points(heap, state.edges[WRITER], &[point])? {
		return Ok(Step::Range);
	}
	state.data[PHASE] = CASE_MAP;
	state.edges[LOOKAHEAD] = Id::NONE;
	state.data[LOOK_OFFSET] = 0;
	heap.write(id, state);
	Ok(Step::Pending)
}

fn write_points(
	heap: &mut Heap<'_>,
	writer: Id,
	points: &[u32],
) -> Result<bool, MemoryError> {
	let mut units = [0; 6];
	let mut count = 0;
	let mut bytes = 0;
	for &point in points {
		if point < 0x10000 {
			units[count] = point as u16;
			count += 1;
			bytes += 1 + u32::from(point >= 0x80) + u32::from(point >= 0x800);
		} else {
			let point = point - 0x10000;
			units[count] = 0xd800 | (point >> 10) as u16;
			units[count + 1] = 0xdc00 | (point & 0x3ff) as u16;
			count += 2;
			bytes += 6;
		}
	}
	let output = heap.read(text::output(heap, writer).edges[1]);
	if output.word(4).checked_add(bytes).is_none() {
		return Ok(false);
	}
	text::write_short_units(heap, writer, &units[..count])?;
	Ok(true)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let Some(mode) = Mode::decode(state.data[MODE]) else {
		return false;
	};
	let [source, cursor, writer, lookahead, unused] = state.edges;
	let phase = state.data[PHASE];
	unused == Id::NONE
		&& state.data[PRECEDING_CASED] <= u8::from(mode == Mode::Lower)
		&& (phase == SIGMA || lookahead == Id::NONE)
		&& syntax::valid_cursor(heap, lookahead, state.data[LOOK_OFFSET])
		&& syntax::valid_cursor(heap, cursor, state.data[OFFSET])
		&& match phase {
			CONVERT => {
				is(source, Kind::Operand)
					&& cursor == Id::NONE
					&& writer == Id::NONE
			}
			CHECK => is(source, Kind::Text) && writer == Id::NONE,
			REBUILD => {
				mode == Mode::Repair
					&& is(source, Kind::Text)
					&& is(writer, Kind::TextBuilder)
			}
			CASE_MAP | SIGMA => {
				mode.cases()
					&& (phase != SIGMA
						|| mode == Mode::Lower
							&& state.data[PRECEDING_CASED] != 0)
					&& is(source, Kind::Text)
					&& is(writer, Kind::TextBuilder)
			}
			_ => false,
		}
}
