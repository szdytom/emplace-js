use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, intrinsic, object};

const INPUT: usize = 0;
const SEARCH: usize = 1;
const VALUE: usize = 2;
const STRING_FIRST: usize = 1;
const METHOD_INDEX: usize = 2;

const FIND_METHOD: u8 = 0;
const READ_METHOD: u8 = 1;
const PRIMITIVE: u8 = 2;

pub(crate) enum Step {
	Pending,
	Call {
		callable: Record,
		receiver: Record,
		getter: bool,
	},
	Done(Record),
	Invalid,
}

pub(crate) fn is_primitive(value: Record) -> bool {
	matches!(
		value.data[0],
		intrinsic::PRIMITIVE | intrinsic::TEXT | intrinsic::SYMBOL
	)
}

pub(crate) fn result(heap: &Heap<'_>, state: Record) -> Option<Record> {
	(state.data[0] == PRIMITIVE).then(|| heap.read(state.edges[VALUE]))
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	mut value: Record,
	string_first: bool,
) -> Result<Id, MemoryError> {
	let symbol = object::boxed_value(heap, value)
		.filter(|primitive| primitive.data[0] == intrinsic::SYMBOL);
	heap.require(2 + u32::from(symbol.is_some()))?;
	value.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut value);
	let mut conversion = Record::new(Kind::Coercion);
	conversion.edges[INPUT] = heap.allocate(value)?;
	conversion.data[STRING_FIRST] = u8::from(string_first);
	if let Some(symbol) = symbol {
		conversion.data[0] = PRIMITIVE;
		conversion.edges[VALUE] = heap.allocate(symbol)?;
	}
	heap.allocate(conversion)
}

fn next_method(state: &mut Record) {
	state.data[0] = FIND_METHOD;
	state.data[METHOD_INDEX] += 1;
	state.edges[SEARCH] = Id::NONE;
	state.edges[VALUE] = Id::NONE;
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let receiver = heap.read(state.edges[INPUT]);
	let result = match state.data[0] {
		PRIMITIVE => Step::Done(heap.read(state.edges[VALUE])),
		READ_METHOD => {
			let callable = heap.read(state.edges[VALUE]);
			if intrinsic::callable(callable) {
				Step::Call {
					callable,
					receiver,
					getter: false,
				}
			} else {
				next_method(&mut state);
				Step::Pending
			}
		}
		FIND_METHOD if state.data[METHOD_INDEX] == 2 => Step::Invalid,
		FIND_METHOD => {
			let method =
				if state.data[METHOD_INDEX] ^ state.data[STRING_FIRST] != 0 {
					b"toString"
				} else {
					b"valueOf".as_slice()
				};
			let cursor = state.edges[SEARCH];
			if cursor == Id::NONE {
				state.edges[SEARCH] =
					object::prepare_search(heap, receiver.edges[1], true)?;
				Step::Pending
			} else {
				match object::search_known_name(heap, cursor, method)? {
					object::Search::Pending => Step::Pending,
					object::Search::Found(id) => {
						let property = heap.read(id);
						let accessor = object::accessor(property);
						let callable = accessor.map_or_else(
							|| Some(object::operand(property)),
							|pair| object::accessor_method(heap, pair, false),
						);
						if let Some(callable) =
							callable.filter(|value| intrinsic::callable(*value))
						{
							Step::Call {
								callable,
								receiver,
								getter: accessor.is_some(),
							}
						} else {
							next_method(&mut state);
							Step::Pending
						}
					}
					object::Search::Missing => {
						next_method(&mut state);
						Step::Pending
					}
				}
			}
		}
		_ => unreachable!(),
	};
	heap.write(id, state);
	Ok(result)
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	slot: Id,
	getter: bool,
) -> Id {
	let mut state = heap.read(id);
	let mut value = heap.read(slot);
	let rest = value.edges[0];
	if getter || is_primitive(value) {
		value.edges[0] = Id::NONE;
		intrinsic::detach_receiver(&mut value);
		heap.write(slot, value);
		state.edges[SEARCH] = Id::NONE;
		state.edges[VALUE] = slot;
		state.data[0] = if getter { READ_METHOD } else { PRIMITIVE };
	} else {
		next_method(&mut state);
	}
	heap.write(id, state);
	rest
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	let index = state.data[METHOD_INDEX];
	let cursor = state.edges[SEARCH];
	heap.get(state.edges[INPUT]).is_some_and(|input| {
		input.kind == Kind::Operand && object::stores_properties(input)
	}) && state.data[STRING_FIRST] <= 1
		&& index <= 2
		&& match state.data[0] {
			FIND_METHOD => {
				state.edges[VALUE] == Id::NONE
					&& (cursor == Id::NONE
						|| index < 2 && is(cursor, Kind::PropertySearch))
			}
			READ_METHOD => {
				index < 2
					&& cursor == Id::NONE
					&& is(state.edges[VALUE], Kind::Operand)
			}
			PRIMITIVE => {
				index < 2
					&& cursor == Id::NONE
					&& heap.get(state.edges[VALUE]).is_some_and(|value| {
						value.kind == Kind::Operand && is_primitive(value)
					})
			}
			_ => false,
		}
}
