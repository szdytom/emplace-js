use crate::MemoryError;
use crate::compiler::{self, CompileStep};
use crate::heap::{Heap, Id, Kind, Record};
use crate::syntax::{self, LexStep, Token};

const ACTIVE: usize = 0;
const OWNER: usize = 1;
const SCOPE: usize = 2;
const TOKENS: usize = 3;

const LEX: u8 = 0;
const DIRECTIVES: u8 = 1;
const COMPILE: u8 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Mode {
	DirectEval = 0,
	IndirectEval = 1,
	Function = 2,
}

impl Mode {
	fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			0 => Self::DirectEval,
			1 => Self::IndirectEval,
			2 => Self::Function,
			_ => return None,
		})
	}

	fn compiler(self) -> compiler::Mode {
		match self {
			Self::DirectEval | Self::IndirectEval => compiler::Mode::Eval,
			Self::Function => compiler::Mode::Function,
		}
	}
}

pub(crate) enum Step {
	Pending,
	Invalid(u32),
	Ready { function: Record, run: bool },
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	source: Id,
	mode: Mode,
	scope: Id,
	referrer: Record,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut code = Record::new(Kind::Code);
	code.edges[0] = source;
	code.data[0] = referrer.data[0];
	code.set_number(8, referrer.number(8));
	let mut state = Record::new(Kind::Generated);
	state.edges[ACTIVE] =
		heap.allocate(syntax::start(source, mode != Mode::Function))?;
	state.edges[OWNER] = heap.allocate(code)?;
	state.edges[SCOPE] = if mode == Mode::DirectEval {
		scope
	} else {
		Id::NONE
	};
	state.data[1] = mode as u8;
	heap.allocate(state)
}

fn is_terminator(token: &Record) -> bool {
	let kind = Token::decode(token.data[0]).unwrap();
	kind == Token::End
		|| kind == Token::Semicolon
		|| (token.data[1] != 0
			&& !matches!(
				kind,
				Token::LeftParen
					| Token::Dot
					| Token::Plus
					| Token::Minus
					| Token::Multiply
					| Token::Divide
					| Token::Remainder
					| Token::Less
					| Token::LessEqual
					| Token::Greater
					| Token::GreaterEqual
					| Token::StrictEqual
					| Token::StrictNotEqual
					| Token::LogicalAnd
					| Token::LogicalOr
					| Token::Coalesce
					| Token::Question
					| Token::LooseEqual
					| Token::LooseNotEqual
			))
}

fn compile(
	heap: &mut Heap<'_>,
	state: &mut Record,
	tokens: Id,
	mode: Mode,
) -> Result<(), MemoryError> {
	state.edges[ACTIVE] = compiler::start_mode(
		heap,
		tokens,
		state.edges[OWNER],
		mode.compiler(),
	)?;
	state.edges[TOKENS] = Id::NONE;
	state.data[0] = COMPILE;
	Ok(())
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let active = state.edges[ACTIVE];
	let mode = Mode::decode(state.data[1]).unwrap();
	match state.data[0] {
		LEX => match syntax::step(heap, active)? {
			LexStep::Running => {}
			LexStep::Syntax(offset) => return Ok(Step::Invalid(offset)),
			LexStep::Finished(tokens) if mode == Mode::DirectEval => {
				compile(heap, &mut state, tokens, mode)?
			}
			LexStep::Finished(tokens) => {
				state.edges[ACTIVE] = tokens;
				state.edges[TOKENS] = tokens;
				state.data[0] = DIRECTIVES;
			}
		},
		DIRECTIVES => {
			let token = heap.read(active);
			if token.data[0] != Token::String as u8 {
				return Ok(Step::Invalid(token.word(4)));
			}
			let next = heap.read(token.edges[0]);
			if !is_terminator(&next) {
				return Ok(Step::Invalid(token.word(4)));
			}
			if syntax::matches_text(heap, token, b"'use strict'")
				|| syntax::matches_text(heap, token, b"\"use strict\"")
			{
				let first = state.edges[TOKENS];
				compile(heap, &mut state, first, mode)?;
			} else {
				state.edges[ACTIVE] = if next.data[0] == Token::Semicolon as u8
				{
					next.edges[0]
				} else {
					token.edges[0]
				};
			}
		}
		COMPILE => match compiler::step(heap, active)? {
			CompileStep::Running => {}
			CompileStep::Syntax(offset) => return Ok(Step::Invalid(offset)),
			CompileStep::Finished(code) => {
				let mut owner = heap.read(state.edges[OWNER]);
				owner.edges[1] = code;
				heap.write(state.edges[OWNER], owner);
				let mut function = Record::new(Kind::Function);
				function.edges[0] = code;
				function.edges[1] = state.edges[SCOPE];
				function.edges[2] = state.edges[OWNER];
				return Ok(Step::Ready {
					function,
					run: mode != Mode::Function,
				});
			}
		},
		_ => unreachable!(),
	}
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	Mode::decode(record.data[1]).is_some()
		&& is(record.edges[OWNER], Kind::Code)
		&& (record.edges[SCOPE] == Id::NONE
			|| is(record.edges[SCOPE], Kind::Environment))
		&& match record.data[0] {
			LEX => is(record.edges[ACTIVE], Kind::Lexer),
			DIRECTIVES => {
				is(record.edges[ACTIVE], Kind::Token)
					&& is(record.edges[TOKENS], Kind::Token)
			}
			COMPILE => is(record.edges[ACTIVE], Kind::Compiler),
			_ => false,
		}
}
