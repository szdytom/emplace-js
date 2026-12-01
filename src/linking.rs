use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, export_resolution, intrinsic, lexical, syntax};

const CANDIDATE: usize = 0;
const SOURCE: usize = 1;
const LEFT: usize = 2;
const RIGHT: usize = 3;
const USING_ALIASES: usize = 12;

const SCANNING: u8 = 0;
const COMPARING: u8 = 1;

const VALIDATE_LOCAL: u8 = 0;
const VALIDATE_DIRECT: u8 = 1;
const VALIDATE_ALIAS: u8 = 2;
const VALIDATION_LEFT: usize = 1;
const VALIDATION_RIGHT: usize = 2;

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

	pub(crate) fn from_token(token: Record) -> Self {
		Self {
			cursor: token.edges[1],
			offset: token.data[2],
			length: token.word(8),
		}
	}

	pub(crate) fn from_declaration(declaration: Record) -> Self {
		Self {
			cursor: declaration.edges[1],
			offset: declaration.data[1],
			length: declaration.word(4),
		}
	}

	pub(crate) fn imported(declaration: Record) -> Self {
		Self {
			cursor: declaration.edges[3],
			offset: declaration.data[2],
			length: declaration.word(12),
		}
	}
}

pub(crate) fn binding_export_name(
	heap: &Heap<'_>,
	binding: Record,
) -> Option<Name> {
	let definition = heap.read(binding.edges[lexical::DEFINITION]);
	(definition.data[0] & lexical::EXPORTED != 0)
		.then(|| Name::from_declaration(definition))
}

pub(crate) fn search_name(search: Record) -> Name {
	Name {
		cursor: search.edges[SOURCE],
		offset: search.data[1],
		length: search.word(4),
	}
}

fn prepare(heap: &Heap<'_>, env: Id, name: Name) -> Record {
	let mut search = Record::new(Kind::ExportSearch);
	search.edges[CANDIDATE] = heap
		.get(env)
		.map_or(Id::NONE, |scope| scope.edges[lexical::BINDINGS]);
	search.edges[SOURCE] = name.cursor;
	search.data[1] = name.offset;
	search.set_word(4, name.length);
	search
}

pub(crate) fn prepare_property(
	heap: &mut Heap<'_>,
	env: Id,
	name: Name,
) -> Result<Id, MemoryError> {
	heap.allocate(prepare(heap, env, name))
}

pub(crate) fn search_step(heap: &mut Heap<'_>, id: Id, env: Id) -> SearchStep {
	let mut search = heap.read(id);
	let Some(candidate) = heap.get(search.edges[CANDIDATE]) else {
		if search.data[USING_ALIASES] == 0
			&& let Some(scope) = heap.get(env)
			&& scope.edges[lexical::EXPORT_ALIASES] != Id::NONE
		{
			search.edges[CANDIDATE] = scope.edges[lexical::EXPORT_ALIASES];
			search.data[USING_ALIASES] = 1;
			heap.write(id, search);
			return SearchStep::Pending;
		}
		return SearchStep::Missing;
	};
	if search.data[0] == SCANNING {
		let name = if search.data[USING_ALIASES] != 0 {
			Some(Name::from_token(heap.read(candidate.edges[2])))
		} else {
			binding_export_name(heap, candidate)
		};
		if let Some(name) = name.filter(|name| name.length == search.word(4)) {
			if name.length == 0 {
				return found(search, candidate);
			}
			search.edges[LEFT] = search.edges[SOURCE];
			search.edges[RIGHT] = name.cursor;
			search.data[2] = search.data[1];
			search.data[3] = name.offset;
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
			return found(search, candidate);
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

fn found(search: Record, candidate: Record) -> SearchStep {
	let binding = if search.data[USING_ALIASES] == 0 {
		search.edges[CANDIDATE]
	} else {
		candidate.edges[3]
	};
	if binding == Id::NONE {
		SearchStep::Missing
	} else {
		SearchStep::Found(binding)
	}
}

pub(crate) enum LinkStep {
	Pending,
	Done,
	Missing(u32),
}

pub(crate) fn link_step(
	heap: &mut Heap<'_>,
	target: Id,
	first: Id,
	frame: &mut Id,
) -> Result<LinkStep, MemoryError> {
	if *frame == Id::NONE {
		if first == Id::NONE {
			return Ok(LinkStep::Done);
		}
		let declaration = heap.read(heap.read(first).edges[1]);
		*frame = export_resolution::start(
			heap,
			target,
			Name::imported(declaration),
			first,
		)?;
		return Ok(LinkStep::Pending);
	}
	let alias = heap.read(export_resolution::import_name(heap, *frame));
	let definition = alias.edges[1];
	let mut declaration = heap.read(definition);
	match export_resolution::step(heap, *frame)? {
		export_resolution::Step::Pending | export_resolution::Step::Waiting => {
			Ok(LinkStep::Pending)
		}
		export_resolution::Step::Missing
		| export_resolution::Step::Ambiguous => {
			Ok(LinkStep::Missing(declaration.word(16)))
		}
		export_resolution::Step::Found(binding) => {
			let next = alias.edges[0];
			let restarted = if next == Id::NONE {
				Id::NONE
			} else {
				let declaration = heap.read(heap.read(next).edges[1]);
				export_resolution::start(
					heap,
					target,
					Name::imported(declaration),
					next,
				)?
			};
			declaration.edges[4] = binding;
			heap.write(definition, declaration);
			*frame = restarted;
			Ok(if restarted == Id::NONE {
				LinkStep::Done
			} else {
				LinkStep::Pending
			})
		}
	}
}

pub(crate) enum Validation {
	Pending,
	Ready,
	Syntax(u32),
}

pub(crate) fn validate_alias(
	heap: &mut Heap<'_>,
	env: Id,
	alias_id: Id,
	frame: &mut Id,
) -> Result<Validation, MemoryError> {
	let bindings = heap.read(env).edges[lexical::BINDINGS];
	if *frame == Id::NONE {
		let mut record = Record::new(Kind::ExportValidation);
		record.edges[CANDIDATE] = bindings;
		*frame = heap.allocate(record)?;
		return Ok(Validation::Pending);
	}
	let mut record = heap.read(*frame);
	let mut alias = heap.read(alias_id);
	let stage = record.data[0];
	let token =
		heap.read(alias.edges[if stage == VALIDATE_LOCAL { 1 } else { 2 }]);
	let name = Name::from_token(token);
	if stage == VALIDATE_LOCAL
		&& alias.edges[4] == Id::NONE
		&& token.data[0] != syntax::Token::Name as u8
	{
		return Ok(Validation::Syntax(token.word(4)));
	}

	if let Some(candidate) = heap.get(record.edges[CANDIDATE]) {
		if stage == VALIDATE_LOCAL && alias.edges[4] != Id::NONE {
			if candidate.edges[lexical::DEFINITION] == alias.edges[4] {
				link_local_alias(
					heap,
					alias_id,
					&mut alias,
					&mut record,
					bindings,
				);
			} else {
				record.edges[CANDIDATE] = candidate.edges[0];
			}
		} else if record.data[1] == 0 {
			let other = if stage == VALIDATE_ALIAS {
				Some(Name::from_token(heap.read(candidate.edges[2])))
			} else {
				let definition =
					heap.read(candidate.edges[lexical::DEFINITION]);
				(definition.data[lexical::HIDDEN_EXPORT] == 0
					&& (stage == VALIDATE_LOCAL
						|| definition.data[0] & lexical::EXPORTED != 0))
					.then(|| Name::from_declaration(definition))
			};
			if let Some(other) =
				other.filter(|other| other.length == name.length)
			{
				if name.length == 0 {
					return Ok(Validation::Syntax(token.word(4)));
				}
				record.edges[VALIDATION_LEFT] = name.cursor;
				record.edges[VALIDATION_RIGHT] = other.cursor;
				record.data[1] = 1;
				record.data[2] = name.offset;
				record.data[3] = other.offset;
				record.set_word(4, name.length);
			} else {
				record.edges[CANDIDATE] = candidate.edges[0];
			}
		} else {
			let (left, next_left, offset_left) = syntax::read_source(
				heap,
				record.edges[VALIDATION_LEFT],
				record.data[2],
			);
			let (right, next_right, offset_right) = syntax::read_source(
				heap,
				record.edges[VALIDATION_RIGHT],
				record.data[3],
			);
			if left != right {
				record.edges[CANDIDATE] = candidate.edges[0];
				clear_validation_comparison(&mut record);
			} else if record.word(4) != 1 {
				record.edges[VALIDATION_LEFT] = next_left;
				record.edges[VALIDATION_RIGHT] = next_right;
				record.data[2] = offset_left;
				record.data[3] = offset_right;
				record.set_word(4, record.word(4) - 1);
			} else if stage == VALIDATE_LOCAL {
				link_local_alias(
					heap,
					alias_id,
					&mut alias,
					&mut record,
					bindings,
				);
			} else {
				return Ok(Validation::Syntax(token.word(4)));
			}
		}
	} else {
		match stage {
			VALIDATE_LOCAL => return Ok(Validation::Syntax(token.word(4))),
			VALIDATE_DIRECT => {
				record.data[0] = VALIDATE_ALIAS;
				record.edges[CANDIDATE] = alias.edges[0];
			}
			VALIDATE_ALIAS => return Ok(Validation::Ready),
			_ => unreachable!(),
		}
	}
	heap.write(*frame, record);
	Ok(Validation::Pending)
}

fn link_local_alias(
	heap: &mut Heap<'_>,
	id: Id,
	alias: &mut Record,
	validation: &mut Record,
	bindings: Id,
) {
	alias.edges[3] = validation.edges[CANDIDATE];
	heap.write(id, *alias);
	validation.edges[CANDIDATE] = bindings;
	validation.data[0] = VALIDATE_DIRECT;
	clear_validation_comparison(validation);
}

fn clear_validation_comparison(record: &mut Record) {
	record.data[1] = 0;
	record.edges[VALIDATION_LEFT] = Id::NONE;
	record.edges[VALIDATION_RIGHT] = Id::NONE;
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let optional = |id, kind| {
		id == Id::NONE || heap.get(id).is_some_and(|entry| entry.kind == kind)
	};
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	if record.kind == Kind::ExportAlias {
		return record.data[0] <= 1
			&& optional(record.edges[0], Kind::ExportAlias)
			&& is(record.edges[1], Kind::Token)
			&& is(record.edges[2], Kind::Token)
			&& optional(record.edges[3], Kind::Binding)
			&& optional(record.edges[4], Kind::Declaration);
	}
	if record.kind == Kind::ExportValidation {
		return record.data[0] <= VALIDATE_ALIAS
			&& record.data[1] <= 1
			&& optional(
				record.edges[CANDIDATE],
				if record.data[0] == VALIDATE_ALIAS {
					Kind::ExportAlias
				} else {
					Kind::Binding
				},
			)
			&& (record.data[1] == 0
				|| (record.edges[CANDIDATE] != Id::NONE
					&& record.word(4) != 0
					&& syntax::has_span(
						heap,
						record.edges[VALIDATION_LEFT],
						record.data[2],
						record.word(4),
					)
					&& syntax::has_span(
						heap,
						record.edges[VALIDATION_RIGHT],
						record.data[3],
						record.word(4),
					)));
	}
	record.data[0] <= COMPARING
		&& syntax::valid_cursor(heap, record.edges[SOURCE], record.data[1])
		&& syntax::has_span(
			heap,
			record.edges[SOURCE],
			record.data[1],
			record.word(4),
		)
		&& record.data[USING_ALIASES] <= 1
		&& optional(
			record.edges[CANDIDATE],
			if record.data[USING_ALIASES] == 0 {
				Kind::Binding
			} else {
				Kind::ExportAlias
			},
		)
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

pub(crate) fn valid_aliases(heap: &Heap<'_>, mut next: Id) -> bool {
	for _ in 0..heap.end() {
		let Some(alias) = heap.get(next) else {
			return next == Id::NONE;
		};
		if alias.kind != Kind::ExportAlias {
			return false;
		}
		next = alias.edges[0];
	}
	next == Id::NONE
}
