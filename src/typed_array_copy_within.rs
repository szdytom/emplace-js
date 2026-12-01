use crate::apply_arguments::Request;
use crate::buffer::{self, PAGE, PagePosition};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, coercion, intrinsic};

const VIEW: usize = 0;
const ARGUMENTS: usize = 1;
const PAGES: usize = 2;

const BACKWARD: usize = 1;
const OFFSETS: usize = 2;
const LENGTH: usize = 4;
const TARGET: usize = 8;
const START: usize = 12;
const END: usize = 16;
const REMAINING: usize = 20;
const SKIPS: [usize; 2] = [24, 28];

const TARGET_INDEX: u8 = 0;
const START_INDEX: u8 = 1;
const END_INDEX: u8 = 2;
const CHECK: u8 = 3;
const SEEK: u8 = 4;
const COPY: u8 = 5;
const DONE: u8 = 6;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Done(Record),
	TypeError,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	view: Id,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::TypedArrayCopyWithin);
	state.edges[VIEW] = view;
	state.edges[ARGUMENTS] = arguments;
	state.set_word(LENGTH, buffer::element_count(heap, heap.read(view)));
	heap.allocate(state)
}

struct CopyRange {
	backward: bool,
	offsets: [u32; 2],
	length: u32,
}

fn count(state: Record) -> u32 {
	state
		.word(END)
		.saturating_sub(state.word(START))
		.min(state.word(LENGTH) - state.word(TARGET))
}

fn copy_range(
	heap: &Heap<'_>,
	state: Record,
	view: Record,
) -> Option<CopyRange> {
	let source = state.word(START);
	let target = state.word(TARGET);
	let count = count(state);
	let length = buffer::element_count(heap, view);
	let available = length.saturating_sub(source.max(target));
	let backward = source < target && target < source + count;
	// A backward copy starts at the original end of the range.
	let count = if backward && count > available {
		0
	} else {
		count.min(available)
	};
	if count == 0 {
		return None;
	}
	let width = buffer::element_type(view).bytes();
	let base = buffer::view_byte_offset(view);
	Some(CopyRange {
		backward,
		offsets: [source, target].map(|index| base + index * width),
		length: count * width,
	})
}

impl CopyRange {
	fn position(
		&self,
		buffer: Record,
		side: usize,
		copied: u32,
	) -> (Id, u32, u8) {
		let start = self.offsets[side];
		if self.backward {
			let last = start + (self.length - copied - 1);
			(
				buffer.edges[1],
				(buffer::byte_length(buffer) - 1) / PAGE - last / PAGE,
				(last % PAGE + 1) as u8,
			)
		} else {
			let next = start + copied;
			(buffer.edges[0], next / PAGE, (next % PAGE) as u8)
		}
	}
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Step {
	let mut state = heap.read(id);
	let view = state.edges[VIEW];
	match state.data[0] {
		TARGET_INDEX | START_INDEX | END_INDEX => {
			return Step::Request(Request::Number(
				heap.get(state.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand)),
			));
		}
		CHECK => {
			let record = heap.read(view);
			if count(state) == 0 {
				complete(&mut state);
			} else if !buffer::view_in_bounds(heap, record) {
				return Step::TypeError;
			} else if let Some(copy) = copy_range(heap, state, record) {
				state.data[0] = SEEK;
				state.data[BACKWARD] = u8::from(copy.backward);
				state.set_word(REMAINING, copy.length);
				let buffer = heap.read(record.edges[0]);
				for (side, skip) in SKIPS.into_iter().enumerate() {
					let (page, pages, offset) = copy.position(buffer, side, 0);
					state.edges[PAGES + side] = page;
					state.set_word(skip, pages);
					state.data[OFFSETS + side] = offset;
				}
			} else {
				complete(&mut state);
			}
		}
		SEEK => {
			let mut seeking = false;
			for (side, skip) in SKIPS.into_iter().enumerate() {
				let pages = state.word(skip);
				if pages != 0 {
					let page = &mut state.edges[PAGES + side];
					*page =
						heap.read(*page).edges[state.data[BACKWARD] as usize];
					state.set_word(skip, pages - 1);
					seeking = true;
				}
			}
			if !seeking {
				state.data[0] = COPY;
			}
		}
		COPY => {
			let mut from = PagePosition {
				page: state.edges[PAGES],
				offset: state.data[OFFSETS],
			};
			let mut to = PagePosition {
				page: state.edges[PAGES + 1],
				offset: state.data[OFFSETS + 1],
			};
			let remaining = state.word(REMAINING);
			let copied = if state.data[BACKWARD] == 0 {
				buffer::copy_span(heap, &mut from, &mut to, remaining)
			} else {
				buffer::copy_span_backward(heap, &mut from, &mut to, remaining)
			};
			if copied == remaining {
				complete(&mut state);
			} else {
				state.set_word(REMAINING, remaining - copied);
				state.edges[PAGES] = from.page;
				state.edges[PAGES + 1] = to.page;
				state.data[OFFSETS] = from.offset;
				state.data[OFFSETS + 1] = to.offset;
			}
		}
		DONE => {
			return Step::Done(buffer::operand(intrinsic::TYPED_ARRAY, view));
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	Step::Pending
}

fn complete(state: &mut Record) {
	let view = state.edges[VIEW];
	*state = Record::new(Kind::TypedArrayCopyWithin);
	state.edges[VIEW] = view;
	state.data[0] = DONE;
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let value = heap.read(slot);
	let length = state.word(LENGTH);
	let index = coercion::relative_index(
		Value::decode(&value).unwrap().numeric(),
		length,
	);
	let next = heap
		.get(state.edges[ARGUMENTS])
		.map_or(Id::NONE, |argument| argument.edges[0]);
	state.edges[ARGUMENTS] = next;
	match state.data[0] {
		TARGET_INDEX => {
			state.set_word(TARGET, index);
			state.data[0] = START_INDEX;
		}
		START_INDEX => {
			state.set_word(START, index);
			if heap.get(next).is_none_or(|end| {
				end.data[0] == intrinsic::PRIMITIVE
					&& Value::decode(&end) == Some(Value::Undefined)
			}) {
				state.edges[ARGUMENTS] = Id::NONE;
				state.set_word(END, length);
				state.data[0] = CHECK;
			} else {
				state.data[0] = END_INDEX;
			}
		}
		END_INDEX => {
			state.edges[ARGUMENTS] = Id::NONE;
			state.set_word(END, index);
			state.data[0] = CHECK;
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	value.edges[0]
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some(view) = heap
		.get(state.edges[VIEW])
		.filter(|view| view.kind == Kind::TypedArray)
	else {
		return false;
	};
	let phase = state.data[0];
	let argument = state.edges[ARGUMENTS];
	let length = state.word(LENGTH);
	let remaining = state.word(REMAINING);
	if phase > DONE
		|| state.edges[4] != Id::NONE
		|| [TARGET, START, END]
			.iter()
			.any(|&word| state.word(word) > length)
		|| (argument != Id::NONE || phase == END_INDEX)
			&& !(phase <= END_INDEX
				&& heap
					.get(argument)
					.is_some_and(|arg| arg.kind == Kind::Operand))
	{
		return false;
	}
	if !matches!(phase, SEEK | COPY) {
		return remaining == 0
			&& state.edges[PAGES..].iter().all(|&id| id == Id::NONE);
	}
	if !buffer::valid(heap, view)
		|| !buffer::view_in_bounds(heap, view)
		|| remaining == 0
	{
		return false;
	}
	let Some(copy) = copy_range(heap, state, view) else {
		return false;
	};
	if remaining > copy.length
		|| !remaining.is_multiple_of(buffer::element_type(view).bytes())
		|| state.data[BACKWARD] != u8::from(copy.backward)
		|| phase == SEEK && remaining != copy.length
	{
		return false;
	}
	let backing = heap.read(view.edges[0]);
	SKIPS.into_iter().enumerate().all(|(side, skip)| {
		let (mut page, distance, offset) =
			copy.position(backing, side, copy.length - remaining);
		let skip = state.word(skip);
		if offset != state.data[OFFSETS + side]
			|| skip > distance
			|| distance >= heap.end()
			|| phase == COPY && skip != 0
		{
			return false;
		}
		for _ in 0..distance - skip {
			let Some(record) = heap.get(page).filter(|p| p.kind == Kind::Bytes)
			else {
				return false;
			};
			page = record.edges[copy.backward as usize];
		}
		page == state.edges[PAGES + side]
			&& heap.get(page).is_some_and(|p| p.kind == Kind::Bytes)
	})
}
