use super::*;

const ENDPOINT: usize = 0;
const MATCH: usize = 1;
const CONTROL: usize = 2;
const SCAN: u8 = 0;
const TEST: u8 = 1;
const MATCHED: u8 = 2;

const PREVIOUS: usize = 0;
const CHUNK: usize = 1;
const OFFSET: usize = 0;
const WIDTH: usize = 4;
const CONSUMED: usize = 8;
const LAST_POINT: usize = 12;
const PROPERTY_NODE: usize = 16;
const BACKWARD_FLAG: usize = 1;

pub(super) enum Step {
	Pending,
	Miss,
	Matched {
		end: Position,
		consumed: u32,
		last_point: u32,
		shorter: bool,
	},
}

pub(super) fn start(
	heap: &mut Heap<'_>,
	input: Position,
	backward: bool,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut endpoint = Record::new(Kind::RegExpSetEndpoint);
	endpoint.edges[CHUNK] = input.chunk;
	endpoint.data[OFFSET] = input.offset;
	let mut state = Record::new(Kind::RegExpSetCandidate);
	state.edges[ENDPOINT] = heap.allocate(endpoint)?;
	state.data[BACKWARD_FLAG] = u8::from(backward);
	heap.allocate(state)
}

pub(super) fn can_start(
	heap: &Heap<'_>,
	node: Record,
	first: Option<u32>,
) -> bool {
	class_set::property_id(heap, node.edges[ALTERNATE]).is_none()
		|| first
			.and_then(|point| {
				unicode_strings::advance(unicode_strings::ROOT, point)
			})
			.is_some()
}

fn position(endpoint: Record) -> Position {
	Position {
		chunk: endpoint.edges[CHUNK],
		offset: endpoint.data[OFFSET],
	}
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	node: Record,
	input: Position,
	first: Option<u32>,
	text: Id,
	flags: u8,
) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let backward = state.data[BACKWARD_FLAG] != 0;
	let endpoint_id = state.edges[ENDPOINT];
	let endpoint = heap.read(endpoint_id);
	let width = endpoint.word(WIDTH);
	let property = class_set::property_id(heap, node.edges[ALTERNATE]);
	match state.data[0] {
		SCAN => {
			let next_point = if backward {
				let cursor = position(endpoint);
				text::read_previous(
					heap,
					text,
					cursor.chunk,
					cursor.offset,
					true,
				)
				.map(|(point, chunk, offset)| {
					(point, Position { chunk, offset })
				})
			} else {
				position(endpoint).read(heap, true)
			};
			if width < node.word(ARGUMENT)
				&& let Some((point, after)) = next_point
				&& let Some(property_node) = if property.is_some() && !backward
				{
					let from = if width == 0 {
						unicode_strings::ROOT
					} else {
						endpoint.word(PROPERTY_NODE) as u16
					};
					unicode_strings::advance(from, point)
				} else {
					Some(0)
				} {
				let mut next = Record::new(Kind::RegExpSetEndpoint);
				next.edges[PREVIOUS] = endpoint_id;
				next.edges[CHUNK] = after.chunk;
				next.data[OFFSET] = after.offset;
				next.set_word(WIDTH, width + 1);
				next.set_word(
					CONSUMED,
					endpoint.word(CONSUMED) + 1 + u32::from(point > 0xffff),
				);
				next.set_word(LAST_POINT, point);
				next.set_word(PROPERTY_NODE, u32::from(property_node));
				state.edges[ENDPOINT] = heap.allocate(next)?;
			} else {
				state.data[0] = TEST;
			}
			heap.write(id, state);
			Ok(Step::Pending)
		}
		TEST => {
			let matched = if let Some(property) = property
				&& !backward
			{
				Some(
					width != 0
						&& unicode_strings::contains(
							endpoint.word(PROPERTY_NODE) as u16,
							property,
						),
				)
			} else {
				let candidate_first = if backward && width == 0 {
					None
				} else if backward {
					Some(endpoint.word(LAST_POINT))
				} else {
					first
				};
				class_set::match_step(
					heap,
					&mut state.edges[MATCH],
					node.edges[ALTERNATE],
					class_set::Candidate {
						start: if backward {
							position(endpoint)
						} else {
							input
						},
						width,
						first: candidate_first,
					},
					flags,
				)?
			};
			match matched {
				None => {}
				Some(true) => state.data[0] = MATCHED,
				Some(false) if endpoint.edges[PREVIOUS] != Id::NONE => {
					state.edges[ENDPOINT] = endpoint.edges[PREVIOUS];
				}
				Some(false) => return Ok(Step::Miss),
			}
			heap.write(id, state);
			Ok(Step::Pending)
		}
		MATCHED => Ok(Step::Matched {
			end: position(endpoint),
			consumed: endpoint.word(CONSUMED),
			last_point: endpoint.word(LAST_POINT),
			shorter: endpoint.edges[PREVIOUS] != Id::NONE,
		}),
		_ => unreachable!(),
	}
}

pub(super) fn choose_shorter(heap: &mut Heap<'_>, id: Id, control: Id) {
	let mut state = heap.read(id);
	state.edges[ENDPOINT] = heap.read(state.edges[ENDPOINT]).edges[PREVIOUS];
	state.edges[CONTROL] = control;
	state.data[0] = TEST;
	heap.write(id, state);
}

pub(super) fn saved_control(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[CONTROL]
}

pub(super) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
		Kind::RegExpSetCandidate => {
			is(heap, record.edges[ENDPOINT], Kind::RegExpSetEndpoint)
				&& record.data[0] <= MATCHED
				&& record.data[BACKWARD_FLAG] <= 1
				&& (record.edges[MATCH] == Id::NONE
					|| record.data[0] == TEST
						&& is(heap, record.edges[MATCH], Kind::RegExpSetMatch))
				&& matching::optional_control(heap, record.edges[CONTROL])
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpSetEndpoint => {
			let width = record.word(WIDTH);
			let consumed = record.word(CONSUMED);
			position(record).valid(heap)
				&& unicode_strings::valid_node(record.word(PROPERTY_NODE))
				&& if let Some(previous) = heap.get(record.edges[PREVIOUS]) {
					previous.kind == Kind::RegExpSetEndpoint
						&& previous.word(WIDTH).checked_add(1) == Some(width)
						&& record.word(LAST_POINT) <= 0x10ffff
						&& previous.word(CONSUMED).checked_add(
							1 + u32::from(record.word(LAST_POINT) > 0xffff),
						) == Some(consumed)
				} else {
					record.edges[PREVIOUS] == Id::NONE
						&& width == 0
						&& consumed == 0
				}
				&& record.edges[2..].iter().all(|&edge| edge == Id::NONE)
		}
		_ => unreachable!(),
	}
}
