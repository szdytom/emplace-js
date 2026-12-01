use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, intrinsic, lexical, syntax};

const CANDIDATE: usize = 0;
const SOURCE: usize = 1;
const LEFT: usize = 2;
const RIGHT: usize = 3;
const IMPORT: usize = 4;

const SCANNING: u8 = 0;
const COMPARING: u8 = 1;

pub(crate) enum SearchStep {
	Pending,
	Found(Id),
	Missing,
}

#[derive(Clone, Copy)]
pub(crate) struct Name {
	pub cursor: Id,
	pub offset: u8,
	pub length: u32,
}

impl Name {
	pub(crate) fn from_instruction(instruction: Record) -> Self {
		Self {
			cursor: instruction.edges[1],
			offset: instruction.data[1],
			length: instruction.word(16),
		}
	}

	pub(crate) fn from_text(heap: &Heap<'_>, operand: Record) -> Option<Self> {
		if operand.data[0] != intrinsic::TEXT {
			return None;
		}
		let text = heap.read(operand.edges[1]);
		Some(Self {
			cursor: text.edges[0],
			offset: 0,
			length: text.word(4),
		})
	}
}

fn prepare(heap: &Heap<'_>, env: Id, name: Name, alias: Id) -> Record {
	let mut search = Record::new(Kind::ExportSearch);
	search.edges[CANDIDATE] = heap
		.get(env)
		.map_or(Id::NONE, |scope| scope.edges[lexical::BINDINGS]);
	search.edges[SOURCE] = name.cursor;
	search.edges[IMPORT] = alias;
	search.data[1] = name.offset;
	search.set_word(4, name.length);
	search
}

pub(crate) fn prepare_property(
	heap: &mut Heap<'_>,
	env: Id,
	name: Name,
) -> Result<Id, MemoryError> {
	heap.allocate(prepare(heap, env, name, Id::NONE))
}

fn prepare_alias(heap: &Heap<'_>, env: Id, alias: Id) -> Record {
	let declaration = heap.read(heap.read(alias).edges[1]);
	let name = Name {
		cursor: declaration.edges[3],
		offset: declaration.data[2],
		length: declaration.word(12),
	};
	prepare(heap, env, name, alias)
}

pub(crate) fn search_step(heap: &mut Heap<'_>, id: Id) -> SearchStep {
	let mut search = heap.read(id);
	let Some(candidate) = heap.get(search.edges[CANDIDATE]) else {
		return SearchStep::Missing;
	};
	if search.data[0] == SCANNING {
		let definition = heap.read(candidate.edges[lexical::DEFINITION]);
		if definition.data[0] & lexical::EXPORTED != 0
			&& definition.word(4) == search.word(4)
		{
			search.edges[LEFT] = search.edges[SOURCE];
			search.edges[RIGHT] = definition.edges[1];
			search.data[2] = search.data[1];
			search.data[3] = definition.data[1];
			search.set_word(8, search.word(4));
			search.data[0] = COMPARING;
		} else {
			search.edges[CANDIDATE] = candidate.edges[0];
		}
	} else {
		let (left, left_next, left_offset) =
			syntax::read_source(heap, search.edges[LEFT], search.data[2]);
		let (right, right_next, right_offset) =
			syntax::read_source(heap, search.edges[RIGHT], search.data[3]);
		if left != right {
			search.edges[CANDIDATE] = candidate.edges[0];
			search.edges[LEFT] = Id::NONE;
			search.edges[RIGHT] = Id::NONE;
			search.data[0] = SCANNING;
		} else if search.word(8) == 1 {
			return SearchStep::Found(search.edges[CANDIDATE]);
		} else {
			search.edges[LEFT] = left_next;
			search.edges[RIGHT] = right_next;
			search.data[2] = left_offset;
			search.data[3] = right_offset;
			search.set_word(8, search.word(8) - 1);
		}
	}
	heap.write(id, search);
	SearchStep::Pending
}

pub(crate) enum LinkStep {
	Pending,
	Done,
	Missing(u32),
}

pub(crate) fn link_step(
	heap: &mut Heap<'_>,
	env: Id,
	first: Id,
	frame: &mut Id,
) -> Result<LinkStep, MemoryError> {
	if *frame == Id::NONE {
		if first == Id::NONE {
			return Ok(LinkStep::Done);
		}
		*frame = heap.allocate(prepare_alias(heap, env, first))?;
		return Ok(LinkStep::Pending);
	}
	let result = search_step(heap, *frame);
	if matches!(result, SearchStep::Pending) {
		return Ok(LinkStep::Pending);
	}
	let alias = heap.read(heap.read(*frame).edges[IMPORT]);
	let definition = alias.edges[1];
	let mut declaration = heap.read(definition);
	match result {
		SearchStep::Found(binding) => {
			declaration.edges[4] = binding;
			heap.write(definition, declaration);
			if alias.edges[0] == Id::NONE {
				*frame = Id::NONE;
				Ok(LinkStep::Done)
			} else {
				heap.write(*frame, prepare_alias(heap, env, alias.edges[0]));
				Ok(LinkStep::Pending)
			}
		}
		SearchStep::Missing => Ok(LinkStep::Missing(declaration.word(16))),
		SearchStep::Pending => unreachable!(),
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let optional = |id, kind| {
		id == Id::NONE || heap.get(id).is_some_and(|entry| entry.kind == kind)
	};
	record.data[0] <= COMPARING
		&& record.word(4) != 0
		&& syntax::has_span(
			heap,
			record.edges[SOURCE],
			record.data[1],
			record.word(4),
		)
		&& optional(record.edges[CANDIDATE], Kind::Binding)
		&& optional(record.edges[IMPORT], Kind::ImportName)
		&& (record.data[0] != COMPARING
			|| (record.edges[CANDIDATE] != Id::NONE
				&& record.word(8) != 0
				&& syntax::has_span(
					heap,
					record.edges[LEFT],
					record.data[2],
					record.word(8),
				)
				&& syntax::has_span(
					heap,
					record.edges[RIGHT],
					record.data[3],
					record.word(8),
				)))
}
