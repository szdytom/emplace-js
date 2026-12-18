mod data;

use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, text};

const INPUT: usize = 0;
const WRITER: usize = 1;
const HEAD: usize = 2;
const WORK: usize = 3;
const EXTRA: usize = 4;

const PHASE: usize = 0;
const MODE: usize = 1;
const INPUT_OFFSET: usize = 2;
const PENDING_INDEX: usize = 3;
const LAST_CCC: usize = 4;
const FLAGS: usize = 5;
const FEED_CCC: usize = 6;
const PENDING_POINT: usize = 8;
const STARTER: usize = 12;
const DEFERRED: usize = 16;
const TAIL: usize = 20;
const FEED_POINT: usize = 24;

const RECEIVER: u8 = 0;
const FORM: u8 = 1;
const VALIDATE_FORM: u8 = 2;
const READ: u8 = 3;
const EXPAND: u8 = 4;
const INSERT: u8 = 5;
const FLUSH_SCAN: u8 = 6;
const EMIT_STARTER: u8 = 7;
const EMIT_MARKS: u8 = 8;

const STARTER_ACTIVE: u8 = 1;
const DEFERRED_FLAG: u8 = 2;
const FINAL_FLUSH: u8 = 4;

const S_BASE: u32 = 0xac00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11a7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_COUNT: u32 = L_COUNT * N_COUNT;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Form {
	Nfc = 0,
	Nfd = 1,
	Nfkc = 2,
	Nfkd = 3,
}

impl Form {
	pub(crate) fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			0 => Self::Nfc,
			1 => Self::Nfd,
			2 => Self::Nfkc,
			3 => Self::Nfkd,
			_ => return None,
		})
	}

	fn compatibility(self) -> bool {
		matches!(self, Self::Nfkc | Self::Nfkd)
	}

	fn composes(self) -> bool {
		matches!(self, Self::Nfc | Self::Nfkc)
	}
}

pub(crate) enum Step {
	Convert(Record),
	Pending,
	Done(Record),
	Range,
}

fn ccc(point: u32) -> u8 {
	let index = data::CCC.partition_point(|&(value, _)| value < point);
	data::CCC
		.get(index)
		.filter(|&&(value, _)| value == point)
		.map_or(0, |&(_, class)| class)
}

fn decomposition_len(point: u32, form: Form) -> u8 {
	let index = point.wrapping_sub(S_BASE);
	if index < S_COUNT {
		return if index.is_multiple_of(T_COUNT) { 2 } else { 3 };
	}
	let table = if form.compatibility() {
		data::COMPATIBILITY_INDEX
	} else {
		data::CANONICAL_INDEX
	};
	let index = table.partition_point(|&(value, _, _)| value < point);
	table
		.get(index)
		.filter(|&&(value, _, _)| value == point)
		.map_or(1, |&(_, length, _)| length)
}

fn decomposition_point(point: u32, form: Form, index: u8) -> u32 {
	let syllable = point.wrapping_sub(S_BASE);
	if syllable < S_COUNT {
		return match index {
			0 => L_BASE + syllable / N_COUNT,
			1 => V_BASE + (syllable % N_COUNT) / T_COUNT,
			_ => T_BASE + syllable % T_COUNT,
		};
	}
	let (table, sequence) = if form.compatibility() {
		(data::COMPATIBILITY_INDEX, data::COMPATIBILITY_SEQUENCE)
	} else {
		(data::CANONICAL_INDEX, data::CANONICAL_SEQUENCE)
	};
	let position = table.partition_point(|&(value, _, _)| value < point);
	if let Some(&(value, _, offset)) = table.get(position)
		&& value == point
	{
		sequence[offset as usize + index as usize]
	} else {
		point
	}
}

fn compose(first: u32, second: u32) -> Option<u32> {
	let l = first.wrapping_sub(L_BASE);
	let v = second.wrapping_sub(V_BASE);
	if l < L_COUNT && v < V_COUNT {
		return Some(S_BASE + (l * V_COUNT + v) * T_COUNT);
	}
	let syllable = first.wrapping_sub(S_BASE);
	let t = second.wrapping_sub(T_BASE);
	if syllable < S_COUNT
		&& syllable.is_multiple_of(T_COUNT)
		&& (1..T_COUNT).contains(&t)
	{
		return Some(first + t);
	}
	data::COMPOSITION
		.binary_search_by_key(&(first, second), |&(a, b, _)| (a, b))
		.ok()
		.map(|index| data::COMPOSITION[index].2)
}

fn text_matches(heap: &Heap<'_>, id: Id, expected: &[u8]) -> bool {
	let record = heap.read(id);
	record.word(0) as usize == expected.len()
		&& record.word(0) == record.word(4)
		&& text::units(heap, record)
			.zip(expected)
			.all(|(unit, &byte)| unit == u16::from(byte))
}

fn mark(point: u32, class: u8) -> Record {
	let mut record = Record::new(Kind::StringNormalizeMark);
	record.set_word(0, point);
	record.data[4] = class;
	record
}

fn mark_point(record: Record) -> u32 {
	record.word(0)
}

fn start_mark(
	heap: &mut Heap<'_>,
	point: u32,
	class: u8,
) -> Result<Id, MemoryError> {
	heap.allocate(mark(point, class))
}

pub(crate) fn start_text(
	heap: &mut Heap<'_>,
	string: Id,
	form: Form,
) -> Result<Id, MemoryError> {
	let writer = text::start_output(heap)?;
	let mut state = Record::new(Kind::StringNormalize);
	let source = heap.read(string);
	state.edges[INPUT] = source.edges[0];
	state.edges[WRITER] = writer;
	state.data[MODE] = form as u8;
	state.data[PHASE] = READ;
	heap.allocate(state)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	receiver: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::StringNormalize);
	state.edges[INPUT] = receiver;
	state.edges[EXTRA] = arguments;
	state.data[PHASE] = RECEIVER;
	let value = heap.read(receiver);
	if value.data[0] == intrinsic::TEXT {
		state.edges[INPUT] = value.edges[1];
		state.data[PHASE] = FORM;
	}
	heap.allocate(state)
}

fn begin_normalize(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	form: Form,
) -> Result<(), MemoryError> {
	let writer = text::start_output(heap)?;
	let source = heap.read(state.edges[INPUT]);
	state.edges[INPUT] = source.edges[0];
	state.edges[WRITER] = writer;
	state.edges[HEAD] = Id::NONE;
	state.edges[WORK] = Id::NONE;
	state.edges[EXTRA] = Id::NONE;
	state.data[MODE] = form as u8;
	state.data[PHASE] = READ;
	state.data[INPUT_OFFSET] = 0;
	state.data[PENDING_INDEX] = 0;
	state.data[LAST_CCC] = 0;
	state.data[FLAGS] = 0;
	state.data[FEED_CCC] = 0;
	state.set_word(PENDING_POINT, 0);
	state.set_word(STARTER, 0);
	state.set_word(DEFERRED, 0);
	state.set_word(TAIL, 0);
	state.set_word(FEED_POINT, 0);
	heap.write(id, state);
	Ok(())
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, string: Id) {
	let mut state = heap.read(id);
	match state.data[PHASE] {
		RECEIVER => {
			state.edges[INPUT] = string;
			state.data[PHASE] = FORM;
		}
		FORM => {
			state.edges[EXTRA] = string;
			state.data[PHASE] = VALIDATE_FORM;
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
}

fn next_after_point(state: &mut Record) {
	let form = Form::decode(state.data[MODE]).unwrap();
	state.data[PHASE] = if state.data[PENDING_INDEX]
		< decomposition_len(state.word(PENDING_POINT), form)
	{
		EXPAND
	} else {
		READ
	};
}

fn insert_mark(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	point: u32,
	class: u8,
) -> Result<Step, MemoryError> {
	let head = state.edges[HEAD];
	if head == Id::NONE {
		let node = start_mark(heap, point, class)?;
		state.edges[HEAD] = node;
		state.set_word(TAIL, node.get());
		next_after_point(&mut state);
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	let tail_id = Id::new(state.word(TAIL));
	let tail = heap.read(tail_id);
	if tail.data[4] <= class {
		let node = start_mark(heap, point, class)?;
		let mut tail = heap.read(tail_id);
		tail.edges[0] = node;
		heap.write(tail_id, tail);
		state.set_word(TAIL, node.get());
		next_after_point(&mut state);
		heap.write(id, state);
		return Ok(Step::Pending);
	}
	state.data[PHASE] = INSERT;
	state.edges[WORK] = Id::NONE;
	state.edges[EXTRA] = head;
	state.set_word(FEED_POINT, point);
	state.data[FEED_CCC] = class;
	heap.write(id, state);
	Ok(Step::Pending)
}

fn begin_flush(heap: &mut Heap<'_>, id: Id, mut state: Record) {
	let old_head = state.edges[HEAD];
	state.edges[HEAD] = Id::NONE;
	state.edges[WORK] = old_head;
	state.edges[EXTRA] = Id::NONE;
	state.data[LAST_CCC] = 0;
	state.set_word(TAIL, 0);
	state.data[PHASE] = FLUSH_SCAN;
	heap.write(id, state);
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let phase = state.data[PHASE];
	if phase == RECEIVER {
		return Ok(Step::Convert(heap.read(state.edges[INPUT])));
	}
	if phase == FORM {
		let argument = state.edges[EXTRA];
		if argument == Id::NONE {
			begin_normalize(heap, id, state, Form::Nfc)?;
			return Ok(Step::Pending);
		}
		let value = heap.read(argument);
		if value.data[0] == intrinsic::TEXT {
			state.edges[EXTRA] = value.edges[1];
			state.data[PHASE] = VALIDATE_FORM;
			heap.write(id, state);
			return Ok(Step::Pending);
		}
		if value.data[0] == intrinsic::PRIMITIVE
			&& Value::decode(&value) == Some(Value::Undefined)
		{
			begin_normalize(heap, id, state, Form::Nfc)?;
			return Ok(Step::Pending);
		}
		let mut converted = value;
		converted.edges[0] = Id::NONE;
		return Ok(Step::Convert(converted));
	}
	if phase == VALIDATE_FORM {
		let form = Form::parse_text(heap, state.edges[EXTRA]);
		let Some(form) = form else {
			return Ok(Step::Range);
		};
		begin_normalize(heap, id, state, form)?;
		return Ok(Step::Pending);
	}
	match phase {
		READ => {
			let cursor = state.edges[INPUT];
			if cursor == Id::NONE {
				let flags = state.data[FLAGS];
				if flags & STARTER_ACTIVE != 0 || state.edges[HEAD] != Id::NONE
				{
					state.data[FLAGS] = flags | FINAL_FLUSH;
					begin_flush(heap, id, state);
					return Ok(Step::Pending);
				}
				return Ok(Step::Done(text::output(heap, state.edges[WRITER])));
			}
			let (point, next, offset) =
				text::read_point(heap, cursor, state.data[INPUT_OFFSET]);
			state.edges[INPUT] = next;
			state.data[INPUT_OFFSET] = offset;
			state.set_word(PENDING_POINT, point);
			state.data[PENDING_INDEX] = 0;
			state.data[PHASE] = EXPAND;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		EXPAND => {
			let form = Form::decode(state.data[MODE]).unwrap();
			let original = state.word(PENDING_POINT);
			let index = state.data[PENDING_INDEX];
			if index >= decomposition_len(original, form) {
				state.data[PHASE] = READ;
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			let point = decomposition_point(original, form, index);
			state.data[PENDING_INDEX] = index + 1;
			let class = ccc(point);
			if class == 0 {
				let flags = state.data[FLAGS];
				if flags & STARTER_ACTIVE != 0 || state.edges[HEAD] != Id::NONE
				{
					state.set_word(DEFERRED, point);
					state.data[FLAGS] = flags | DEFERRED_FLAG;
					begin_flush(heap, id, state);
					return Ok(Step::Pending);
				}
				state.set_word(STARTER, point);
				state.data[FLAGS] = flags | STARTER_ACTIVE;
				next_after_point(&mut state);
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			insert_mark(heap, id, state, point, class)
		}
		INSERT => {
			let point = state.word(FEED_POINT);
			let class = state.data[FEED_CCC];
			let current = state.edges[EXTRA];
			if current != Id::NONE {
				let node = heap.read(current);
				if node.data[4] <= class {
					state.edges[WORK] = current;
					state.edges[EXTRA] = node.edges[0];
					heap.write(id, state);
					return Ok(Step::Pending);
				}
			}
			let node = start_mark(heap, point, class)?;
			let mut node_record = heap.read(node);
			node_record.edges[0] = current;
			heap.write(node, node_record);
			let previous = state.edges[WORK];
			if previous == Id::NONE {
				state.edges[HEAD] = node;
			} else {
				let mut previous = heap.read(previous);
				previous.edges[0] = node;
				heap.write(state.edges[WORK], previous);
			}
			if current == Id::NONE {
				state.set_word(TAIL, node.get());
			}
			state.edges[WORK] = Id::NONE;
			state.edges[EXTRA] = Id::NONE;
			next_after_point(&mut state);
			heap.write(id, state);
			Ok(Step::Pending)
		}
		FLUSH_SCAN => {
			let scan = state.edges[WORK];
			if scan == Id::NONE {
				let flags = state.data[FLAGS];
				let form = Form::decode(state.data[MODE]).unwrap();
				if flags & STARTER_ACTIVE != 0
					&& flags & DEFERRED_FLAG != 0
					&& form.composes()
					&& state.data[LAST_CCC] == 0
					&& let Some(composite) =
						compose(state.word(STARTER), state.word(DEFERRED))
				{
					state.set_word(STARTER, composite);
					state.data[FLAGS] = flags & !DEFERRED_FLAG;
					state.edges[HEAD] = Id::NONE;
					state.edges[EXTRA] = Id::NONE;
					state.edges[WORK] = Id::NONE;
					state.set_word(TAIL, 0);
					next_after_point(&mut state);
					heap.write(id, state);
					return Ok(Step::Pending);
				}
				state.data[PHASE] = EMIT_STARTER;
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			let node = heap.read(scan);
			let next = node.edges[0];
			let point = mark_point(node);
			let class = node.data[4];
			let flags = state.data[FLAGS];
			let form = Form::decode(state.data[MODE]).unwrap();
			let mut keep = true;
			if flags & STARTER_ACTIVE != 0
				&& form.composes()
				&& (state.data[LAST_CCC] < class || state.data[LAST_CCC] == 0)
				&& let Some(composite) = compose(state.word(STARTER), point)
			{
				state.set_word(STARTER, composite);
				keep = false;
			}
			if keep {
				let tail = state.edges[EXTRA];
				let mut kept = node;
				kept.edges[0] = Id::NONE;
				heap.write(scan, kept);
				if tail == Id::NONE {
					state.edges[HEAD] = scan;
				} else {
					let mut tail_record = heap.read(tail);
					tail_record.edges[0] = scan;
					heap.write(tail, tail_record);
				}
				state.edges[EXTRA] = scan;
				state.data[LAST_CCC] = class;
			}
			state.edges[WORK] = next;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		EMIT_STARTER => {
			let flags = state.data[FLAGS];
			if flags & STARTER_ACTIVE != 0 {
				text::write_point(
					heap,
					state.edges[WRITER],
					state.word(STARTER),
				)?;
				state.data[FLAGS] = flags & !STARTER_ACTIVE;
			}
			state.edges[WORK] = state.edges[HEAD];
			state.data[PHASE] = EMIT_MARKS;
			heap.write(id, state);
			Ok(Step::Pending)
		}
		EMIT_MARKS => {
			let scan = state.edges[WORK];
			if scan != Id::NONE {
				let node = heap.read(scan);
				text::write_point(heap, state.edges[WRITER], mark_point(node))?;
				state.edges[WORK] = node.edges[0];
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			let flags = state.data[FLAGS];
			state.edges[HEAD] = Id::NONE;
			state.edges[EXTRA] = Id::NONE;
			state.edges[WORK] = Id::NONE;
			state.set_word(TAIL, 0);
			if flags & DEFERRED_FLAG != 0 {
				state.data[FLAGS] = (flags & !DEFERRED_FLAG) | STARTER_ACTIVE;
				state.set_word(STARTER, state.word(DEFERRED));
				next_after_point(&mut state);
				heap.write(id, state);
				return Ok(Step::Pending);
			}
			if flags & FINAL_FLUSH != 0 {
				return Ok(Step::Done(text::output(heap, state.edges[WRITER])));
			}
			next_after_point(&mut state);
			heap.write(id, state);
			Ok(Step::Pending)
		}
		_ => unreachable!(),
	}
}

impl Form {
	fn parse_text(heap: &Heap<'_>, id: Id) -> Option<Self> {
		[
			(b"NFC".as_slice(), Self::Nfc),
			(b"NFD".as_slice(), Self::Nfd),
			(b"NFKC".as_slice(), Self::Nfkc),
			(b"NFKD".as_slice(), Self::Nfkd),
		]
		.into_iter()
		.find_map(|(name, form)| text_matches(heap, id, name).then_some(form))
	}
}

pub(crate) fn valid_mark(heap: &Heap<'_>, record: Record) -> bool {
	record.word(0) <= 0x10ffff
		&& record.edges[1..].iter().all(|&edge| edge == Id::NONE)
		&& (record.edges[0] == Id::NONE
			|| heap
				.get(record.edges[0])
				.is_some_and(|entry| entry.kind == Kind::StringNormalizeMark))
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let mark = |id| {
		id == Id::NONE
			|| heap
				.get(id)
				.is_some_and(|entry| entry.kind == Kind::StringNormalizeMark)
	};
	let Some(form) = Form::decode(state.data[MODE]) else {
		return false;
	};
	let phase = state.data[PHASE];
	if state.data[FLAGS] & !(STARTER_ACTIVE | DEFERRED_FLAG | FINAL_FLUSH) != 0
	{
		return false;
	}
	match phase {
		RECEIVER => {
			is(state.edges[INPUT], Kind::Operand)
				&& (state.edges[EXTRA] == Id::NONE
					|| is(state.edges[EXTRA], Kind::Operand))
				&& state.edges[WRITER] == Id::NONE
				&& state.edges[HEAD] == Id::NONE
				&& state.edges[WORK] == Id::NONE
		}
		FORM => {
			is(state.edges[INPUT], Kind::Text)
				&& (state.edges[EXTRA] == Id::NONE
					|| is(state.edges[EXTRA], Kind::Operand))
				&& state.edges[WRITER] == Id::NONE
				&& state.edges[HEAD] == Id::NONE
				&& state.edges[WORK] == Id::NONE
		}
		VALIDATE_FORM => {
			is(state.edges[INPUT], Kind::Text)
				&& is(state.edges[EXTRA], Kind::Text)
				&& state.edges[WRITER] == Id::NONE
		}
		_ if matches!(
			phase,
			READ | EXPAND | INSERT | FLUSH_SCAN | EMIT_STARTER | EMIT_MARKS
		) =>
		{
			let _ = form;
			let tail = state.word(TAIL);
			state.data[PENDING_INDEX] <= 18
				&& state.word(PENDING_POINT) <= 0x10ffff
				&& state.word(STARTER) <= 0x10ffff
				&& state.word(DEFERRED) <= 0x10ffff
				&& state.word(FEED_POINT) <= 0x10ffff
				&& crate::syntax::valid_cursor(
					heap,
					state.edges[INPUT],
					state.data[INPUT_OFFSET],
				)
				&& is(state.edges[WRITER], Kind::TextBuilder)
				&& mark(state.edges[HEAD])
				&& mark(state.edges[WORK])
				&& mark(state.edges[EXTRA])
				&& (tail == 0
					|| heap.get(Id::new(tail)).is_some_and(|entry| {
						entry.kind == Kind::StringNormalizeMark
					}))
		}
		_ => false,
	}
}
