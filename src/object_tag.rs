use crate::heap::{Heap, Id, Kind, Record};
use crate::{
	MemoryError, Value, coercion, intrinsic, object, symbol, syntax, text,
};

const RECEIVER: usize = 0;
const KEY: usize = 1;
const SEARCH: usize = 2;
const OUTPUT: usize = 3;
const CHUNK: usize = 4;
const OFFSET: usize = 1;
const REMAINING: usize = 4;

const LOOKUP: u8 = 0;
const WRITE: u8 = 1;
const FALLBACK: u8 = 2;
const CHECK_ARRAY: u8 = 3;

pub(crate) enum Step {
	Pending,
	ReadGetter {
		getter: Record,
		receiver: Record,
	},
	ReadProxy {
		target: Record,
		key: Record,
		receiver: Record,
	},
	TypeError,
	Done(Record),
}

pub(crate) fn can_lookup(input: Record) -> bool {
	object::can_be_prototype(input)
		|| intrinsic::callable(input)
		|| matches!(
			input.data[0],
			intrinsic::TEXT | intrinsic::SYMBOL | intrinsic::BIGINT
		)
		|| input.data[0] == intrinsic::PRIMITIVE
			&& matches!(
				Value::decode(&input),
				Some(Value::Boolean(_) | Value::Number(_))
			)
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	input: Record,
	key: Id,
) -> Result<Id, MemoryError> {
	let slots = match input.data[0] {
		intrinsic::TEXT => object::string_wrapper_slots(heap),
		intrinsic::SYMBOL => 1 + symbol::prototype_slots(heap),
		intrinsic::BIGINT => object::wrapper_slots(heap, input),
		intrinsic::PRIMITIVE => 1,
		_ => 0,
	};
	heap.require(3 + slots)?;
	let mut receiver = if coercion::is_primitive(input) {
		object::wrap(heap, Some(input))?
	} else {
		input
	};
	heap.require(3)?;
	receiver.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut receiver);
	let mut state = Record::new(Kind::ObjectTag);
	state.edges[RECEIVER] = heap.allocate(receiver)?;
	state.edges[KEY] = key;
	state.edges[SEARCH] = state.edges[RECEIVER];
	state.data[0] = CHECK_ARRAY;
	heap.allocate(state)
}

fn store_tag(
	heap: &mut Heap<'_>,
	state: &mut Record,
	tag: Record,
) -> Result<(), MemoryError> {
	if tag.data[0] == intrinsic::TEXT {
		heap.require(3)?;
		let output = text::start_output(heap)?;
		text::write_ascii(heap, output, b"[object ")?;
		let value = heap.read(tag.edges[1]);
		state.edges[OUTPUT] = output;
		state.edges[CHUNK] = value.edges[0];
		state.set_word(REMAINING, value.word(0));
		state.data[0] = WRITE;
	} else {
		state.data[0] = FALLBACK;
	}
	state.edges[KEY] = Id::NONE;
	state.edges[SEARCH] = Id::NONE;
	Ok(())
}

pub(crate) fn receive(
	heap: &mut Heap<'_>,
	id: Id,
	tag: Record,
) -> Result<(), MemoryError> {
	let mut state = heap.read(id);
	store_tag(heap, &mut state, tag)?;
	heap.write(id, state);
	Ok(())
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let receiver = heap.read(state.edges[RECEIVER]);
	match state.data[0] {
		LOOKUP => {
			let key = object::PropertyKey::Symbol(state.edges[KEY]);
			match object::search(heap, state.edges[SEARCH], key)? {
				object::Search::Pending => {}
				object::Search::Proxy(proxy) => {
					return Ok(Step::ReadProxy {
						target: object::from_id(heap, proxy).unwrap(),
						key: symbol::operand(state.edges[KEY]),
						receiver,
					});
				}
				object::Search::Missing => {
					store_tag(heap, &mut state, Record::new(Kind::Operand))?;
				}
				object::Search::Found(id) => {
					let property = heap.read(id);
					if let Some(getter) =
						object::accessor(property).and_then(|pair| {
							object::accessor_method(heap, pair, false)
						}) {
						return Ok(Step::ReadGetter { getter, receiver });
					}
					store_tag(heap, &mut state, object::operand(property))?;
				}
				object::Search::ArrayLength(_)
				| object::Search::TypedElement(_, _)
				| object::Search::TypedInvalid(_) => unreachable!(),
			}
		}
		WRITE => {
			let output = state.edges[OUTPUT];
			let remaining = state.word(REMAINING);
			if remaining == 0 {
				text::write_ascii(heap, output, b"]")?;
				return Ok(Step::Done(text::output(heap, output)));
			}
			let (unit, next, offset) =
				text::read_unit(heap, state.edges[CHUNK], state.data[OFFSET]);
			text::write_point(heap, output, u32::from(unit))?;
			state.edges[CHUNK] = next;
			state.data[OFFSET] = offset;
			state.set_word(REMAINING, remaining - 1);
		}
		CHECK_ARRAY => {
			let candidate = heap.read(state.edges[SEARCH]);
			match candidate.data[0] {
				intrinsic::PROXY => {
					let Some((target, _)) =
						crate::proxy::parts(heap, candidate)
					else {
						return Ok(Step::TypeError);
					};
					state.edges[SEARCH] = target;
				}
				_ => {
					let name = if candidate.data[0] == intrinsic::ARRAY {
						"[object Array]"
					} else if object::boxed_value(heap, receiver)
						.is_some_and(|value| value.data[0] == intrinsic::SYMBOL)
					{
						"[object Object]"
					} else {
						intrinsic::object_tag(heap, receiver)
					};
					let owner = if object::can_be_prototype(receiver) {
						receiver.edges[1]
					} else {
						object::function_prototype_intrinsic(heap)?
					};
					state.edges[SEARCH] =
						object::prepare_search(heap, owner, true)?;
					state.edges[OUTPUT] = text::ascii(heap, name)?;
					state.data[0] = LOOKUP;
				}
			}
		}
		FALLBACK => {
			return Ok(Step::Done(text::operand(state.edges[OUTPUT])));
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	heap.get(state.edges[RECEIVER]).is_some_and(|receiver| {
		receiver.kind == Kind::Operand
			&& can_lookup(receiver)
			&& !coercion::is_primitive(receiver)
	}) && match state.data[0] {
		LOOKUP => {
			heap.get(state.edges[KEY]).is_some_and(|key| {
				symbol::has_well_known_index(key, symbol::TO_STRING_TAG)
			}) && is(state.edges[SEARCH], Kind::PropertySearch)
				&& is(state.edges[OUTPUT], Kind::Text)
				&& state.edges[CHUNK] == Id::NONE
		}
		WRITE => {
			state.edges[KEY] == Id::NONE
				&& state.edges[SEARCH] == Id::NONE
				&& is(state.edges[OUTPUT], Kind::TextBuilder)
				&& (state.word(REMAINING) == 0)
					== (state.edges[CHUNK] == Id::NONE)
				&& syntax::has_span(
					heap,
					state.edges[CHUNK],
					state.data[OFFSET],
					state.word(REMAINING),
				)
		}
		FALLBACK => {
			state.edges[KEY] == Id::NONE
				&& state.edges[SEARCH] == Id::NONE
				&& is(state.edges[OUTPUT], Kind::Text)
				&& state.edges[CHUNK] == Id::NONE
		}
		CHECK_ARRAY => {
			heap.get(state.edges[KEY]).is_some_and(|key| {
				symbol::has_well_known_index(key, symbol::TO_STRING_TAG)
			}) && is(state.edges[SEARCH], Kind::Operand)
				&& state.edges[OUTPUT] == Id::NONE
				&& state.edges[CHUNK] == Id::NONE
		}
		_ => false,
	}
}
