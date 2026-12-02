use super::{CONTEXT, CompileError, Compiler, Op};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, lexical, linking::Name, syntax, text};

pub(super) const STATE: usize = 4;
const CONTEXT_CURRENT: usize = 0;
const CHECKS: usize = 1;
const SCAN_CONTEXT: usize = 2;
const CANDIDATE: usize = 3;
const COMPARISON: usize = 4;
const CHECK_STARTED: usize = 0;

const PARENT: usize = 0;
const SCOPE: usize = 1;
const OUTER_SCOPE: usize = 2;

const NEXT_CHECK: usize = 0;
const NAME: usize = 1;
const START: usize = 2;
const DEFINITION: usize = 3;

pub(super) fn inherit_eval_scope(
	heap: &mut Heap<'_>,
	context: Id,
	scope: Id,
) -> Result<(), MemoryError> {
	let mut state = Record::new(Kind::PrivateCompile);
	state.edges[CONTEXT_CURRENT] = scope;
	let mut compiler = heap.read(context);
	compiler.edges[STATE] = heap.allocate(state)?;
	heap.write(context, compiler);
	Ok(())
}

impl Compiler<'_, '_> {
	pub(super) fn enter_private_scope(&mut self) -> Result<(), MemoryError> {
		let compiler_context = self.state.edges[CONTEXT];
		let mut context = self.heap.read(compiler_context);
		let state_id = context.edges[STATE];
		self.heap.require(2 + u32::from(state_id == Id::NONE))?;
		let mut state = self
			.heap
			.get(state_id)
			.unwrap_or_else(|| Record::new(Kind::PrivateCompile));
		let outer = self.current_scope();
		let scope = self.append(Op::OpenScope)?;
		let mut table = Record::new(Kind::PrivateContext);
		table.edges[PARENT] = state.edges[CONTEXT_CURRENT];
		table.edges[SCOPE] = scope;
		table.edges[OUTER_SCOPE] = outer;
		state.edges[CONTEXT_CURRENT] = self.heap.allocate(table)?;
		if state_id == Id::NONE {
			context.edges[STATE] = self.heap.allocate(state)?;
		} else {
			self.heap.write(state_id, state);
		}
		context.edges[super::SCOPE] = scope;
		self.heap.write(compiler_context, context);
		Ok(())
	}

	pub(super) fn leave_private_scope(&mut self) -> Result<(), MemoryError> {
		let state_id = self.scope_context().edges[STATE];
		let mut state = self.heap.read(state_id);
		let context = self.heap.read(state.edges[CONTEXT_CURRENT]);
		self.emit(Op::CloseScope, context.edges[SCOPE], Value::Undefined)?;
		self.leave_scope(context.edges[OUTER_SCOPE]);
		state.edges[CONTEXT_CURRENT] = context.edges[PARENT];
		self.heap.write(state_id, state);
		Ok(())
	}

	pub(super) fn declare_private_name(
		&mut self,
		token_id: Id,
		accessor: u8,
		static_element: bool,
	) -> Result<(), CompileError> {
		let token = self.heap.read(token_id);
		let name = Name::from_token(token);
		if syntax::span_matches(
			self.heap,
			name.cursor,
			name.offset,
			name.length,
			b"#constructor",
		) {
			return Err(CompileError::Syntax(token.word(4)));
		}
		self.heap.require(3)?;
		let state_id = self.scope_context().edges[STATE];
		let table = self
			.heap
			.read(self.heap.read(state_id).edges[CONTEXT_CURRENT]);
		let scope = table.edges[SCOPE];
		let mut open = self.heap.read(scope);
		let prior = open.edges[1];
		let mut definition = Record::new(Kind::Declaration);
		definition.data[0] = lexical::CONSTANT;
		definition.data[1] = name.offset;
		definition.data[lexical::PRIVATE_NAME] = 1;
		definition.data[lexical::PRIVATE_ACCESSOR] =
			accessor | (lexical::PRIVATE_STATIC * u8::from(static_element));
		definition.set_word(4, name.length);
		definition.set_word(8, token.word(4));
		definition.edges[0] = prior;
		definition.edges[1] = name.cursor;
		let definition = self.heap.allocate(definition)?;
		open.edges[1] = definition;
		self.heap.write(scope, open);
		if prior != Id::NONE {
			self.check_private_name(state_id, token_id, prior, definition)?;
		}
		self.emit_name(Op::ResolveName, token)?;
		Ok(())
	}

	pub(super) fn use_private_name(
		&mut self,
		token_id: Id,
	) -> Result<(), CompileError> {
		let token = self.heap.read(token_id);
		let state_id = self.scope_context().edges[STATE];
		let table = self
			.heap
			.get(state_id)
			.map_or(Id::NONE, |state| state.edges[CONTEXT_CURRENT]);
		if table == Id::NONE {
			return Err(CompileError::Syntax(token.word(4)));
		}
		self.heap.require(2)?;
		self.check_private_name(state_id, token_id, table, Id::NONE)?;
		self.emit_name(Op::ResolveName, token)?;
		Ok(())
	}

	fn check_private_name(
		&mut self,
		state_id: Id,
		token: Id,
		start: Id,
		definition: Id,
	) -> Result<(), MemoryError> {
		let mut state = self.heap.read(state_id);
		let mut check = Record::new(Kind::PrivateCheck);
		check.edges[NEXT_CHECK] = state.edges[CHECKS];
		check.edges[NAME] = token;
		check.edges[START] = start;
		check.edges[DEFINITION] = definition;
		state.edges[CHECKS] = self.heap.allocate(check)?;
		self.heap.write(state_id, state);
		Ok(())
	}
}

pub(super) enum Check {
	Pending,
	Done,
	Invalid(u32),
}

fn move_to_table(heap: &Heap<'_>, state: &mut Record, table: Id) {
	state.edges[SCAN_CONTEXT] = table;
	let entry = heap.read(table);
	state.edges[CANDIDATE] = if entry.kind == Kind::Environment {
		entry.edges[lexical::BINDINGS]
	} else {
		heap.read(entry.edges[SCOPE]).edges[1]
	};
}

fn next_check(state: &mut Record, check: Record) {
	state.edges[CHECKS] = check.edges[NEXT_CHECK];
	state.edges[SCAN_CONTEXT..].fill(Id::NONE);
	state.data[CHECK_STARTED] = 0;
}

pub(super) fn validate_step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<Check, MemoryError> {
	let mut state = heap.read(id);
	let Some(check) = heap.get(state.edges[CHECKS]) else {
		return Ok(Check::Done);
	};
	let definition_id = check.edges[DEFINITION];
	let declaration = definition_id != Id::NONE;
	let token = heap.read(check.edges[NAME]);
	let comparison = state.edges[COMPARISON];
	let candidate = state.edges[CANDIDATE];
	if state.data[CHECK_STARTED] == 0 {
		if declaration {
			state.edges[CANDIDATE] = check.edges[START];
		} else {
			move_to_table(heap, &mut state, check.edges[START]);
		}
		state.data[CHECK_STARTED] = 1;
	} else if comparison != Id::NONE {
		let Some(order) = text::compare_step(heap, comparison) else {
			return Ok(Check::Pending);
		};
		if order.is_eq() && !declaration {
			next_check(&mut state, check);
		} else {
			let previous = heap.read(candidate);
			if order.is_eq() {
				let mut definition = heap.read(definition_id);
				let left = definition.data[lexical::PRIVATE_ACCESSOR];
				let right = previous.data[lexical::PRIVATE_ACCESSOR];
				if left & !lexical::PRIVATE_STATIC == 0
					|| left ^ right != (super::GETTER | super::SETTER)
				{
					return Ok(Check::Invalid(token.word(4)));
				}
				definition.data[lexical::PRIVATE_NAME] = lexical::PRIVATE_ALIAS;
				heap.write(definition_id, definition);
			}
			state.edges[CANDIDATE] = previous.edges[0];
			state.edges[COMPARISON] = Id::NONE;
		}
	} else if let Some(entry) = heap.get(candidate) {
		let definition = if entry.kind == Kind::Binding {
			heap.read(entry.edges[lexical::DEFINITION])
		} else {
			entry
		};
		let wanted = Name::from_token(token);
		let name = Name::from_declaration(definition);
		if definition.data[lexical::PRIVATE_NAME] != 0
			&& wanted.length == name.length
		{
			state.edges[COMPARISON] = text::compare_names(heap, wanted, name)?;
		} else {
			state.edges[CANDIDATE] = entry.edges[0];
		}
	} else if declaration {
		next_check(&mut state, check);
	} else {
		let parent = heap.read(state.edges[SCAN_CONTEXT]).edges[PARENT];
		if parent == Id::NONE {
			return Ok(Check::Invalid(token.word(4)));
		}
		move_to_table(heap, &mut state, parent);
	}
	heap.write(id, state);
	Ok(Check::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let context =
		|id| is(id, Kind::PrivateContext) || is(id, Kind::Environment);
	let optional_context = |id| id == Id::NONE || context(id);
	let scope = |id| {
		heap.get(id).is_some_and(|entry| {
			entry.kind == Kind::Instruction
				&& entry.data[0] == Op::OpenScope as u8
		})
	};
	match record.kind {
		Kind::PrivateCompile => {
			optional_context(record.edges[CONTEXT_CURRENT])
				&& optional(record.edges[CHECKS], Kind::PrivateCheck)
				&& optional_context(record.edges[SCAN_CONTEXT])
				&& optional(
					record.edges[CANDIDATE],
					if is(record.edges[SCAN_CONTEXT], Kind::Environment) {
						Kind::Binding
					} else {
						Kind::Declaration
					},
				)
				&& optional(record.edges[COMPARISON], Kind::TextCompare)
				&& (record.edges[COMPARISON] == Id::NONE
					|| record.edges[CANDIDATE] != Id::NONE)
				&& match record.data[CHECK_STARTED] {
					0 => record.edges[SCAN_CONTEXT..]
						.iter()
						.all(|&edge| edge == Id::NONE),
					1 => {
						record.edges[CHECKS] != Id::NONE
							&& (record.edges[SCAN_CONTEXT] != Id::NONE
								|| heap.read(record.edges[CHECKS]).edges
									[DEFINITION]
									!= Id::NONE)
					}
					_ => false,
				}
		}
		Kind::PrivateContext => {
			optional_context(record.edges[PARENT])
				&& scope(record.edges[SCOPE])
				&& scope(record.edges[OUTER_SCOPE])
				&& record.edges[3..].iter().all(|&edge| edge == Id::NONE)
		}
		Kind::PrivateCheck => {
			optional(record.edges[NEXT_CHECK], Kind::PrivateCheck)
				&& heap.get(record.edges[NAME]).is_some_and(|token| {
					token.kind == Kind::Token
						&& token.data[0] == syntax::Token::PrivateName as u8
				})
				&& if record.edges[DEFINITION] == Id::NONE {
					context(record.edges[START])
				} else {
					is(record.edges[DEFINITION], Kind::Declaration)
						&& is(record.edges[START], Kind::Declaration)
				}
				&& record.edges[4] == Id::NONE
		}
		_ => false,
	}
}
