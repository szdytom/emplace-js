mod merge;

use crate::apply_arguments::{Request, to_length};
use crate::compiler::Op;
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, array, coercion, intrinsic, object, text};

const RECEIVER: usize = 0;
const COMPARATOR: usize = 1;
const ITEMS: usize = 2;
const VALUE: usize = 3;
const EXTRA: usize = 4;
const PHASE: usize = 0;
const COPY: usize = 1;
const LENGTH: usize = 8;
const INDEX: usize = 16;
const COUNT: usize = 24;
const REVISION: usize = 28;

const READ_LENGTH: u8 = 0;
const CONVERT_LENGTH: u8 = 1;
const CHECK_LENGTH: u8 = 2;
const PRESENT: u8 = 3;
const ELEMENT: u8 = 4;
const SORT: u8 = 5;
const CALL_COMPARE: u8 = 6;
const CONVERT_COMPARISON: u8 = 7;
const LEFT_TEXT: u8 = 8;
const RIGHT_TEXT: u8 = 9;
const START_TEXT_COMPARISON: u8 = 10;
const COMPARE_TEXT: u8 = 11;
const ALLOCATE_OUTPUT: u8 = 12;
const WRITE: u8 = 13;

pub(crate) enum Step {
	Pending,
	Request(Request),
	Convert(Op, Record),
	Compare {
		function: Record,
		arguments: [Record; 2],
	},
	Done(Record),
	Range,
}

fn undefined(value: Record) -> bool {
	value.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&value) == Some(Value::Undefined)
}

pub(crate) fn valid_comparator(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id)
		.is_none_or(|value| undefined(value) || intrinsic::callable(value))
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut receiver: Record,
	comparator: Id,
	copy: bool,
) -> Result<Id, MemoryError> {
	let slots = object::wrapper_slots(heap, receiver);
	heap.require(2 + slots)?;
	if slots != 0 {
		receiver = object::wrap(heap, Some(receiver))?;
	}
	receiver.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut receiver);
	let mut state = Record::new(Kind::ArraySort);
	state.data[COPY] = u8::from(copy);
	state.edges[RECEIVER] = heap.allocate(receiver)?;
	state.edges[COMPARATOR] = comparator;
	heap.allocate(state)
}

fn next_element(state: Record) -> u8 {
	if state.data[COPY] == 0 {
		PRESENT
	} else {
		ELEMENT
	}
}

fn reset_array_cursor(heap: &Heap<'_>, state: &mut Record, receiver: Record) {
	if receiver.data[0] == intrinsic::ARRAY {
		let array = heap.read(receiver.edges[1]);
		state.edges[VALUE] = array::first_item(array);
		state.set_number(REVISION, array::revision(array));
	}
}

enum ArrayItem {
	Scan,
	Present(Id, Record),
	Absent,
}

fn array_item(
	heap: &Heap<'_>,
	state: &mut Record,
	receiver: Record,
	index: u64,
) -> ArrayItem {
	if receiver.data[0] != intrinsic::ARRAY {
		return ArrayItem::Absent;
	}
	let array = heap.read(receiver.edges[1]);
	if state.number(REVISION) != array::revision(array) {
		reset_array_cursor(heap, state, receiver);
	}
	let cursor = state.edges[VALUE];
	let Some(item) = heap.get(cursor) else {
		return ArrayItem::Absent;
	};
	let (next, slot, _) = array::indexed_item(item);
	match u64::from(slot).cmp(&index) {
		core::cmp::Ordering::Less => {
			state.edges[VALUE] = next;
			ArrayItem::Scan
		}
		core::cmp::Ordering::Equal => ArrayItem::Present(cursor, item),
		core::cmp::Ordering::Greater => ArrayItem::Absent,
	}
}

fn finish_sort(
	heap: &Heap<'_>,
	state: &mut Record,
	head: Id,
	receiver: Record,
) {
	state.edges[ITEMS] = head;
	state.edges[EXTRA] = Id::NONE;
	state.edges[VALUE] = Id::NONE;
	state.set_number(INDEX, 0);
	state.data[PHASE] = if state.data[COPY] != 0 {
		ALLOCATE_OUTPUT
	} else {
		reset_array_cursor(heap, state, receiver);
		WRITE
	};
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let receiver = heap.read(state.edges[RECEIVER]);
	let phase = state.data[PHASE];
	let length = state.number(LENGTH);
	let index = state.number(INDEX);
	let items = state.edges[ITEMS];
	let extra = state.edges[EXTRA];
	let copy = state.data[COPY] != 0;
	let step = match phase {
		READ_LENGTH => Step::Request(Request::Length(receiver)),
		CONVERT_LENGTH | CONVERT_COMPARISON => {
			Step::Convert(Op::Positive, heap.read(state.edges[VALUE]))
		}
		CHECK_LENGTH => {
			if copy && length > u64::from(u32::MAX) {
				return Ok(Step::Range);
			}
			reset_array_cursor(heap, &mut state, receiver);
			state.data[PHASE] = next_element(state);
			Step::Pending
		}
		PRESENT | ELEMENT if index == length => {
			let count = state.word(COUNT);
			if count > 1 {
				state.edges[ITEMS] = merge::start(heap, items, count)?;
				state.edges[EXTRA] = Id::NONE;
				state.edges[VALUE] = Id::NONE;
				state.data[PHASE] = SORT;
			} else {
				finish_sort(heap, &mut state, items, receiver);
			}
			Step::Pending
		}
		PRESENT | ELEMENT => {
			match array_item(heap, &mut state, receiver, index) {
				ArrayItem::Scan => Step::Pending,
				ArrayItem::Present(_, item)
					if object::accessor(item).is_none() =>
				{
					let (next, _, value) = array::indexed_item(item);
					let slot = heap.allocate(value)?;
					append_input(heap, &mut state, slot);
					state.edges[VALUE] = next;
					state.set_number(INDEX, index + 1);
					state.data[PHASE] = next_element(state);
					Step::Pending
				}
				_ if phase == PRESENT => {
					Step::Request(Request::Present { receiver, index })
				}
				_ => Step::Request(Request::Element { receiver, index }),
			}
		}
		SORT => {
			match merge::step(heap, items) {
				merge::Step::Pending => {}
				merge::Step::Done(head) => {
					finish_sort(heap, &mut state, head, receiver)
				}
				merge::Step::Compare => {
					let [left, right] = merge::pair(heap, items).map(undefined);
					if left || right {
						merge::choose(heap, items, !left || right);
					} else {
						state.data[PHASE] = if heap
							.get(state.edges[COMPARATOR])
							.is_none_or(undefined)
						{
							LEFT_TEXT
						} else {
							CALL_COMPARE
						};
					}
				}
			}
			Step::Pending
		}
		CALL_COMPARE => Step::Compare {
			function: heap.read(state.edges[COMPARATOR]),
			arguments: merge::pair(heap, items),
		},
		LEFT_TEXT | RIGHT_TEXT => {
			let pair = merge::pair(heap, items);
			Step::Convert(Op::ToString, pair[usize::from(phase == RIGHT_TEXT)])
		}
		START_TEXT_COMPARISON => {
			let left = heap.read(state.edges[VALUE]);
			let right = heap.read(extra);
			state.edges[EXTRA] = text::compare_start(heap, left, right)?;
			state.edges[VALUE] = Id::NONE;
			state.data[PHASE] = COMPARE_TEXT;
			Step::Pending
		}
		COMPARE_TEXT => {
			if let Some(order) = text::compare_step(heap, extra) {
				merge::choose(heap, items, order.is_le());
				state.edges[EXTRA] = Id::NONE;
				state.data[PHASE] = SORT;
			}
			Step::Pending
		}
		ALLOCATE_OUTPUT => {
			state.edges[EXTRA] = array::allocate(heap, 0)?;
			state.data[PHASE] = WRITE;
			Step::Pending
		}
		WRITE if index == length => {
			return Ok(Step::Done(if copy {
				object::from_id(heap, extra).unwrap()
			} else {
				receiver
			}));
		}
		WRITE if copy => {
			let item = heap.read(items);
			array::append(heap, extra, Some(item))?;
			state.edges[ITEMS] = item.edges[0];
			state.set_number(INDEX, index + 1);
			Step::Pending
		}
		WRITE => {
			if let Some(value) = heap.get(items) {
				match array_item(heap, &mut state, receiver, index) {
					ArrayItem::Scan => Step::Pending,
					ArrayItem::Present(cursor, item)
						if object::accessor(item).is_none()
							&& object::attributes(item) & object::WRITABLE
								!= 0 =>
					{
						array::replace_item(heap, cursor, value);
						state.edges[VALUE] = array::indexed_item(item).0;
						state.edges[ITEMS] = value.edges[0];
						state.set_number(INDEX, index + 1);
						Step::Pending
					}
					_ => Step::Request(Request::SetElement {
						receiver,
						index,
						value,
					}),
				}
			} else {
				Step::Request(Request::DeleteElement { receiver, index })
			}
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(step)
}

fn append_input(heap: &mut Heap<'_>, state: &mut Record, slot: Id) {
	if let Some(mut tail) = heap.get(state.edges[EXTRA]) {
		tail.edges[0] = slot;
		heap.write(state.edges[EXTRA], tail);
	} else {
		state.edges[ITEMS] = slot;
	}
	state.edges[EXTRA] = slot;
	state.set_word(COUNT, state.word(COUNT) + 1);
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, slot: Id) -> Id {
	let mut state = heap.read(id);
	let phase = state.data[PHASE];
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	state.data[PHASE] = match phase {
		READ_LENGTH | CALL_COMPARE => {
			state.edges[VALUE] = slot;
			if phase == READ_LENGTH {
				CONVERT_LENGTH
			} else {
				CONVERT_COMPARISON
			}
		}
		CONVERT_LENGTH => {
			state.edges[VALUE] = Id::NONE;
			state.set_number(
				LENGTH,
				to_length(Value::decode(&value).unwrap().numeric()),
			);
			CHECK_LENGTH
		}
		PRESENT if Value::decode(&value) == Some(Value::Boolean(true)) => {
			ELEMENT
		}
		PRESENT | ELEMENT => {
			if phase == ELEMENT {
				value.edges[0] = Id::NONE;
				intrinsic::detach_receiver(&mut value);
				heap.write(slot, value);
				append_input(heap, &mut state, slot);
			}
			state.set_number(INDEX, state.number(INDEX) + 1);
			next_element(state)
		}
		CONVERT_COMPARISON => {
			let number = Value::decode(&value).unwrap().numeric();
			merge::choose(
				heap,
				state.edges[ITEMS],
				number.is_nan() || number <= 0.0,
			);
			state.edges[VALUE] = Id::NONE;
			SORT
		}
		LEFT_TEXT => {
			state.edges[VALUE] = value.edges[1];
			RIGHT_TEXT
		}
		RIGHT_TEXT => {
			state.edges[EXTRA] = value.edges[1];
			START_TEXT_COMPARISON
		}
		WRITE => {
			if let Some(item) = heap.get(state.edges[ITEMS]) {
				state.edges[ITEMS] = item.edges[0];
			}
			state.set_number(INDEX, state.number(INDEX) + 1);
			WRITE
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	if state.kind == Kind::ArrayMerge {
		return merge::valid(heap, state);
	}
	let [receiver, comparator, items, value, extra] = state.edges;
	let phase = state.data[PHASE];
	let length = state.number(LENGTH);
	let index = state.number(INDEX);
	let count = state.word(COUNT);
	let copy = state.data[COPY] != 0;
	let kind =
		|id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let optional_operand = |id| id == Id::NONE || kind(id, Kind::Operand);
	let array_cursor = || {
		value == Id::NONE
			|| kind(value, Kind::ArrayItem)
				&& heap.read(receiver).data[0] == intrinsic::ARRAY
	};
	heap.get(receiver).is_some_and(|receiver| {
		receiver.kind == Kind::Operand && !coercion::is_primitive(receiver)
	}) && optional_operand(comparator)
		&& valid_comparator(heap, comparator)
		&& state.data[COPY] <= 1
		&& length <= crate::array_output::MAX_LENGTH
		&& index <= length
		&& u64::from(count) <= length
		&& count <= heap.end()
		&& match phase {
			READ_LENGTH | CONVERT_LENGTH | CHECK_LENGTH => {
				index == 0
					&& count == 0
					&& items == Id::NONE
					&& extra == Id::NONE
					&& (phase == CONVERT_LENGTH && kind(value, Kind::Operand)
						|| phase != CONVERT_LENGTH && value == Id::NONE)
			}
			PRESENT | ELEMENT => {
				array_cursor()
					&& optional_operand(items)
					&& optional_operand(extra)
					&& (items == Id::NONE) == (count == 0)
					&& (extra == Id::NONE) == (count == 0)
					&& u64::from(count) <= index
			}
			SORT..=COMPARE_TEXT => {
				index == length
					&& count > 1
					&& kind(items, Kind::ArrayMerge)
					&& (phase == SORT || merge::comparing(heap, items))
					&& match phase {
						RIGHT_TEXT => {
							kind(value, Kind::Text) && extra == Id::NONE
						}
						START_TEXT_COMPARISON => {
							kind(value, Kind::Text) && kind(extra, Kind::Text)
						}
						COMPARE_TEXT => {
							value == Id::NONE && kind(extra, Kind::TextCompare)
						}
						CONVERT_COMPARISON => {
							kind(value, Kind::Operand) && extra == Id::NONE
						}
						_ => value == Id::NONE && extra == Id::NONE,
					}
			}
			ALLOCATE_OUTPUT | WRITE => {
				optional_operand(items)
					&& (items == Id::NONE) == (index >= u64::from(count))
					&& if phase == ALLOCATE_OUTPUT {
						copy && index == 0
							&& extra == Id::NONE
							&& value == Id::NONE
					} else if copy {
						kind(extra, Kind::Array)
							&& count as u64 == length
							&& value == Id::NONE
					} else {
						extra == Id::NONE && array_cursor()
					}
			}
			_ => false,
		}
}
