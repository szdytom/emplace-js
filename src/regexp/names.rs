use super::*;

const WRITER: usize = 0;
const CANDIDATE: usize = 1;
const COMPARISON: usize = 2;
const DIGITS: usize = 0;
const BRACED: usize = 1;
const POINT: usize = 4;

pub(super) const NEXT_NAME: usize = 0;
pub(super) const NAME_TEXT: usize = 1;
pub(super) const PRIMARY: usize = 2;
pub(super) const DUPLICATES: usize = 3;
pub(super) const NUMBER: usize = 4;
pub(super) const ORDINAL: usize = 8;
const CHECK_NAME: usize = 0;
const EARLIER: usize = 1;
const CHECK_BRANCH: usize = 2;

pub(super) enum Parse {
	Pending(Position),
	Done { name: Id, after: Position },
	Invalid,
}

pub(super) enum Lookup {
	Pending,
	Missing,
	Found(Id),
}

pub(super) enum Check {
	Pending,
	Valid,
	Invalid,
}

pub(super) fn start_parse(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut state = Record::new(Kind::RegExpNameCompile);
	state.edges[WRITER] = text::start_output(heap)?;
	heap.allocate(state)
}

pub(super) fn name(heap: &Heap<'_>, id: Id) -> Id {
	text::output(heap, heap.read(id).edges[WRITER]).edges[1]
}

pub(super) fn has_parser(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(|state| {
		state.kind == Kind::RegExpNameCompile
			&& is(heap, state.edges[WRITER], Kind::TextBuilder)
	})
}

pub(super) fn parse(
	heap: &mut Heap<'_>,
	id: Id,
	position: Position,
) -> Result<Parse, MemoryError> {
	let mut state = heap.read(id);
	let writer = state.edges[WRITER];
	let first = heap.read(name(heap, id)).word(0) == 0;
	let Some((point, next)) = position.read(heap, true) else {
		return Ok(Parse::Invalid);
	};
	let (point, after) = if state.data[BRACED] != 0 {
		if point == u32::from(b'}') && state.data[DIGITS] != 0 {
			state.data[BRACED] = 0;
			state.data[DIGITS] = 0;
			(state.word(POINT), next)
		} else {
			let Some(digit) =
				char::from_u32(point).and_then(|ch| ch.to_digit(16))
			else {
				return Ok(Parse::Invalid);
			};
			let value = state.word(POINT) * 16 + digit;
			if value > 0x10ffff {
				return Ok(Parse::Invalid);
			}
			state.set_word(POINT, value);
			state.data[DIGITS] = 1;
			heap.write(id, state);
			return Ok(Parse::Pending(next));
		}
	} else {
		match u8::try_from(point).ok() {
			Some(b'>') if !first => {
				return Ok(Parse::Done {
					name: name(heap, id),
					after: next,
				});
			}
			Some(b'\\') => {
				let Some((b'u', escape)) = next.ascii(heap) else {
					return Ok(Parse::Invalid);
				};
				if let Some((b'{', first_digit)) = escape.ascii(heap) {
					state.data[BRACED] = 1;
					state.set_word(POINT, 0);
					heap.write(id, state);
					return Ok(Parse::Pending(first_digit));
				}
				let Some(decoded) =
					super::compile::unicode_escape(heap, escape, true)
				else {
					return Ok(Parse::Invalid);
				};
				decoded
			}
			_ => (point, next),
		}
	};
	if !char::from_u32(point)
		.is_some_and(|ch| syntax::accepts_identifier_character(ch, first))
	{
		return Ok(Parse::Invalid);
	}
	text::write_point(heap, writer, point)?;
	heap.write(id, state);
	Ok(Parse::Pending(after))
}

pub(super) fn start_lookup(
	heap: &mut Heap<'_>,
	first: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::RegExpNameCompile);
	state.edges[CANDIDATE] = first;
	heap.allocate(state)
}

pub(super) fn prepare_lookup(heap: &mut Heap<'_>, id: Id, first: Id) {
	let mut state = heap.read(id);
	state.edges[CANDIDATE] = first;
	state.edges[COMPARISON] = Id::NONE;
	heap.write(id, state);
}

pub(super) fn candidate(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[CANDIDATE]
}

pub(super) fn lookup(
	heap: &mut Heap<'_>,
	id: Id,
	name: Id,
) -> Result<Lookup, MemoryError> {
	let mut state = heap.read(id);
	let Some(candidate) = heap.get(state.edges[CANDIDATE]) else {
		return Ok(Lookup::Missing);
	};
	let comparison = state.edges[COMPARISON];
	if comparison == Id::NONE {
		let left = heap.read(candidate.edges[NAME_TEXT]);
		let right = heap.read(name);
		if left.word(4) == right.word(4) {
			state.edges[COMPARISON] = text::compare_start(heap, left, right)?;
		} else {
			state.edges[CANDIDATE] = candidate.edges[NEXT_NAME];
		}
	} else if let Some(order) = text::compare_step(heap, comparison) {
		if order.is_eq() {
			return Ok(Lookup::Found(state.edges[CANDIDATE]));
		}
		state.edges[COMPARISON] = Id::NONE;
		state.edges[CANDIDATE] = candidate.edges[NEXT_NAME];
	}
	heap.write(id, state);
	Ok(Lookup::Pending)
}

pub(super) fn append(
	heap: &mut Heap<'_>,
	program: &mut Record,
	name: Id,
	primary: Id,
) -> Result<(), MemoryError> {
	let mut entry = Record::new(Kind::RegExpName);
	entry.edges[NAME_TEXT] = name;
	entry.set_word(NUMBER, program.word(CAPTURE_COUNT) + 1);
	if let Some(first) = heap.get(primary) {
		entry.edges[PRIMARY] = primary;
		entry.edges[DUPLICATES] = first.edges[DUPLICATES];
		entry.set_word(ORDINAL, first.word(ORDINAL));
	} else {
		entry.set_word(ORDINAL, program.word(NAME_COUNT));
	}
	let entry = heap.allocate(entry)?;
	if let Some(mut first) = heap.get(primary) {
		first.edges[DUPLICATES] = entry;
		heap.write(primary, first);
		program.data[DUPLICATE_NAMES] = 1;
	} else {
		program.set_word(NAME_COUNT, program.word(NAME_COUNT) + 1);
	}
	let previous = program.edges[LAST_NAME];
	if let Some(mut last) = heap.get(previous) {
		last.edges[NEXT_NAME] = entry;
		heap.write(previous, last);
	} else {
		program.edges[NAMES] = entry;
	}
	program.edges[LAST_NAME] = entry;
	Ok(())
}

pub(super) fn start_check(
	heap: &mut Heap<'_>,
	first: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::RegExpNameCheck);
	state.edges[CHECK_NAME] = first;
	heap.allocate(state)
}

fn predecessor(entry: Record) -> Id {
	let previous = entry.edges[DUPLICATES];
	if previous == Id::NONE {
		entry.edges[PRIMARY]
	} else {
		previous
	}
}

pub(super) fn check(heap: &mut Heap<'_>, id: Id, branches: Id) -> Check {
	let mut state = heap.read(id);
	let Some(entry) = heap.get(state.edges[CHECK_NAME]) else {
		return Check::Valid;
	};
	let primary = entry.edges[PRIMARY];
	let earlier = state.edges[EARLIER];
	if primary == Id::NONE {
		state.edges[CHECK_NAME] = entry.edges[NEXT_NAME];
	} else if earlier == Id::NONE {
		state.edges[EARLIER] = predecessor(entry);
		state.edges[CHECK_BRANCH] = branches;
	} else if let Some(branch) = heap.get(state.edges[CHECK_BRANCH]) {
		let first = heap.read(earlier).word(NUMBER);
		let second = entry.word(NUMBER);
		let scope_end = heap.read(branch.edges[BRANCH_SCOPE]).word(SCOPE_END);
		// The separator must lie between both groups, inside a disjunction containing both.
		if branch.word(BRANCH_BASE) < first
			&& first <= branch.word(BRANCH_BOUNDARY)
			&& branch.word(BRANCH_BOUNDARY) < second
			&& second <= scope_end
		{
			if earlier == primary {
				state.edges[CHECK_NAME] = entry.edges[NEXT_NAME];
				state.edges[EARLIER] = Id::NONE;
				state.edges[CHECK_BRANCH] = Id::NONE;
			} else {
				state.edges[EARLIER] = predecessor(heap.read(earlier));
				state.edges[CHECK_BRANCH] = branches;
			}
		} else {
			state.edges[CHECK_BRANCH] = branch.edges[PREVIOUS_BRANCH];
		}
	} else {
		return Check::Invalid;
	}
	heap.write(id, state);
	Check::Pending
}

pub(super) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
		Kind::RegExpName => {
			optional(heap, record.edges[NEXT_NAME], Kind::RegExpName)
				&& heap.get(record.edges[NAME_TEXT]).is_some_and(|name| {
					name.kind == Kind::Text && name.word(0) != 0
				})
				&& optional(heap, record.edges[PRIMARY], Kind::RegExpName)
				&& optional(heap, record.edges[DUPLICATES], Kind::RegExpName)
				&& record.edges[4] == Id::NONE
				&& (1..heap.end()).contains(&record.word(NUMBER))
				&& record.word(ORDINAL) < record.word(NUMBER)
				&& heap.get(record.edges[PRIMARY]).is_none_or(|first| {
					first.edges[PRIMARY] == Id::NONE
						&& first.word(NUMBER) < record.word(NUMBER)
						&& first.word(ORDINAL) == record.word(ORDINAL)
				})
				&& heap.get(record.edges[DUPLICATES]).is_none_or(|duplicate| {
					if record.edges[PRIMARY] == Id::NONE {
						duplicate.edges[PRIMARY] != Id::NONE
							&& record.word(NUMBER) < duplicate.word(NUMBER)
					} else {
						duplicate.edges[PRIMARY] == record.edges[PRIMARY]
							&& duplicate.word(NUMBER) < record.word(NUMBER)
					}
				})
		}
		Kind::RegExpNameCheck => {
			optional(heap, record.edges[CHECK_NAME], Kind::RegExpName)
				&& optional(heap, record.edges[EARLIER], Kind::RegExpName)
				&& (record.edges[CHECK_BRANCH] == Id::NONE
					|| record.edges[EARLIER] != Id::NONE
						&& instruction_is(
							heap,
							record.edges[CHECK_BRANCH],
							Op::Choice,
						))
				&& (record.edges[CHECK_NAME] != Id::NONE
					|| record.edges[EARLIER] == Id::NONE)
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::RegExpNameCompile => {
			optional(heap, record.edges[WRITER], Kind::TextBuilder)
				&& optional(heap, record.edges[CANDIDATE], Kind::RegExpName)
				&& (record.edges[COMPARISON] == Id::NONE
					|| record.edges[CANDIDATE] != Id::NONE
						&& is(
							heap,
							record.edges[COMPARISON],
							Kind::TextCompare,
						))
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
				&& record.data[BRACED] <= 1
				&& record.data[DIGITS] <= record.data[BRACED]
				&& record.word(POINT) <= 0x10ffff
		}
		_ => false,
	}
}
