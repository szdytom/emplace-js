use crate::apply_arguments::{self, Mode, Request, Sequence};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, array, intrinsic, linking, number, object, text};

const SEQUENCE: usize = 0;
const RESULT: usize = 1;
const SEEN: usize = 2;
const KEY: usize = 3;
const SEARCH: usize = 4;

const NEXT: u8 = 0;
const CONVERT: u8 = 1;
const CHECK: u8 = 2;

pub(super) enum Step {
	Pending,
	Fetch { sequence: Id, request: Request },
	Convert(Record),
	Done(Id),
}

pub(super) fn start(
	heap: &mut Heap<'_>,
	input: Record,
) -> Result<Id, MemoryError> {
	heap.require(4)?;
	let mut state = Record::new(Kind::JsonKeys);
	state.edges[SEQUENCE] =
		apply_arguments::start_sequence(heap, input, Mode::Json)?;
	state.edges[RESULT] = array::allocate(heap, 0)?;
	state.edges[SEEN] = object::wrap(heap, None)?.edges[1];
	heap.allocate(state)
}

pub(super) fn receive(heap: &mut Heap<'_>, id: Id, key: Id) {
	let mut state = heap.read(id);
	state.edges[KEY] = key;
	state.data[0] = CHECK;
	heap.write(id, state);
}

pub(super) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	match state.data[0] {
		NEXT => {
			let sequence = state.edges[SEQUENCE];
			heap.require(3)?;
			match apply_arguments::advance(heap, sequence)? {
				Sequence::Pending => return Ok(Step::Pending),
				Sequence::Request(request) => {
					return Ok(Step::Fetch { sequence, request });
				}
				Sequence::Done => return Ok(Step::Done(state.edges[RESULT])),
				Sequence::Element(slot) => {
					let value = heap.read(slot);
					if value.data[0] == intrinsic::TEXT {
						state.data[0] = CHECK;
					} else if number::primitive(value).is_some() {
						let text = text::primitive_text(heap, value)?.unwrap();
						heap.write(slot, text::operand(text));
						state.data[0] = CHECK;
					} else if object::boxed_value(heap, value).is_some_and(
						|value| {
							value.data[0] == intrinsic::TEXT
								|| number::primitive(value).is_some()
						},
					) {
						state.data[0] = CONVERT;
					} else {
						return Ok(Step::Pending);
					}
					state.edges[KEY] = slot;
				}
			}
		}
		CONVERT => return Ok(Step::Convert(heap.read(state.edges[KEY]))),
		CHECK => {
			let seen = state.edges[SEEN];
			let cursor = state.edges[SEARCH];
			if cursor == Id::NONE {
				state.edges[SEARCH] =
					object::prepare_search(heap, seen, false)?;
			} else {
				let key = heap.read(state.edges[KEY]);
				let name = linking::Name::from_text(heap, key).unwrap();
				match object::search(heap, cursor, name)? {
					object::Search::Proxy(_) => unreachable!(),
					object::Search::Pending => return Ok(Step::Pending),
					object::Search::Found(_)
					| object::Search::ArrayLength(_)
					| object::Search::TypedElement(_, _) => {}
					object::Search::Missing
					| object::Search::TypedInvalid(_) => {
						heap.require(2)?;
						object::set_property(
							heap,
							seen,
							Id::NONE,
							name,
							Record::new(Kind::Operand),
						)?;
						array::append(heap, state.edges[RESULT], Some(key))?;
					}
				}
				state.data[0] = NEXT;
				state.edges[KEY] = Id::NONE;
				state.edges[SEARCH] = Id::NONE;
			}
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|record| record.kind == kind);
	is(state.edges[SEQUENCE], Kind::ApplyArguments)
		&& is(state.edges[RESULT], Kind::Array)
		&& is(state.edges[SEEN], Kind::Object)
		&& match state.data[0] {
			NEXT => {
				state.edges[KEY] == Id::NONE && state.edges[SEARCH] == Id::NONE
			}
			CONVERT => {
				is(state.edges[KEY], Kind::Operand)
					&& state.edges[SEARCH] == Id::NONE
			}
			CHECK => {
				heap.get(state.edges[KEY]).is_some_and(|value| {
					value.kind == Kind::Operand
						&& value.data[0] == intrinsic::TEXT
				}) && (state.edges[SEARCH] == Id::NONE
					|| is(state.edges[SEARCH], Kind::PropertySearch))
			}
			_ => false,
		}
}
