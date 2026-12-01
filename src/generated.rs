use crate::compiler::{self, CompileStep};
use crate::heap::{Heap, Id, Kind, Record};
use crate::syntax::{self, LexStep, Token};
use crate::{MemoryError, intrinsic, text};

const ACTIVE: usize = 0;
const OWNER: usize = 1;
const SCOPE: usize = 2;
const TOKENS: usize = 3;
const PARAMETERS: usize = 4;
const COPYING: usize = 2;
const EVAL_CONTEXT: usize = 3;
const FUNCTION_KIND: usize = 4;

const LEX: u8 = 0;
const DIRECTIVES: u8 = 1;
const COMPILE: u8 = 2;
const GATHER_PARAMETERS: u8 = 3;
const LEX_PARAMETERS: u8 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Mode {
	DirectEval = 0,
	IndirectEval = 1,
	Function = 2,
	JsonParse = 3,
}

impl Mode {
	fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			0 => Self::DirectEval,
			1 => Self::IndirectEval,
			2 => Self::Function,
			3 => Self::JsonParse,
			_ => return None,
		})
	}

	fn compiler(self) -> compiler::Mode {
		match self {
			Self::DirectEval | Self::IndirectEval => compiler::Mode::Eval,
			Self::Function => compiler::Mode::Function,
			Self::JsonParse => compiler::Mode::JsonParse,
		}
	}
}

pub(crate) enum Step {
	Pending,
	ConvertArgument(Record),
	Invalid(u32),
	Ready {
		function: Record,
		receiver: Option<Receiver>,
	},
}

pub(crate) enum Receiver {
	CallSite,
	Global,
	Undefined,
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum FunctionKind {
	Normal,
	Generator,
	Async,
	AsyncGenerator,
}

impl FunctionKind {
	fn decode(tag: u8) -> Option<Self> {
		Some(match tag {
			0 => Self::Normal,
			1 => Self::Generator,
			2 => Self::Async,
			3 => Self::AsyncGenerator,
			_ => return None,
		})
	}

	pub(crate) fn generator(self) -> bool {
		matches!(self, Self::Generator | Self::AsyncGenerator)
	}

	pub(crate) fn asynchronous(self) -> bool {
		matches!(self, Self::Async | Self::AsyncGenerator)
	}
}

pub(crate) enum Input {
	Eval { source: Id, direct: bool },
	Function { arguments: Id, kind: FunctionKind },
	JsonParse(Record),
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	input: Input,
	scope: Id,
	referrer: Record,
	eval_context: u8,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut code = Record::new(Kind::Code);
	code.data[0] = referrer.data[0];
	code.set_number(8, referrer.number(8));
	let mut state = Record::new(Kind::Generated);
	match input {
		Input::Eval { source, direct } => {
			code.edges[0] = source;
			state.edges[ACTIVE] = heap.allocate(syntax::start(source, true))?;
			state.data[1] = if direct {
				state.edges[SCOPE] = scope;
				state.data[EVAL_CONTEXT] = eval_context;
				Mode::DirectEval as u8
			} else {
				Mode::IndirectEval as u8
			};
		}
		Input::Function { arguments, kind } => {
			state.data[0] = GATHER_PARAMETERS;
			state.data[1] = Mode::Function as u8;
			state.data[FUNCTION_KIND] = kind as u8;
			state.edges[PARAMETERS] = arguments;
		}
		Input::JsonParse(argument) => {
			if argument.data[0] == intrinsic::PRIMITIVE {
				// Reserve the generated frame and the bounded primitive text.
				heap.require(5)?;
			}
			let source = text::primitive_text(heap, argument)?
				.map_or(Id::NONE, |text| heap.read(text).edges[0]);
			code.edges[0] = source;
			state.edges[ACTIVE] = heap.allocate(syntax::start_json(source))?;
			state.data[1] = Mode::JsonParse as u8;
		}
	}
	state.edges[OWNER] = heap.allocate(code)?;
	heap.allocate(state)
}

fn append_source(
	heap: &mut Heap<'_>,
	state: &mut Record,
	mut chunk: Record,
) -> Result<(), MemoryError> {
	chunk.edges[0] = Id::NONE;
	let id = heap.allocate(chunk)?;
	if let Some(mut tail) = heap.get(state.edges[SCOPE]) {
		tail.edges[0] = id;
		heap.write(state.edges[SCOPE], tail);
	} else {
		state.edges[ACTIVE] = id;
	}
	state.edges[SCOPE] = id;
	Ok(())
}

fn gather_parameter(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<Step, MemoryError> {
	let Some(argument) = heap.get(state.edges[PARAMETERS]) else {
		return Ok(Step::Invalid(0));
	};
	if state.data[COPYING] == 0 {
		if argument.data[0] != intrinsic::TEXT {
			return Ok(Step::ConvertArgument(argument));
		}
		begin_argument_copy(heap, state, argument);
		return Ok(Step::Pending);
	}
	let next = argument.edges[0];
	if next == Id::NONE {
		state.edges[ACTIVE] =
			heap.allocate(syntax::start(state.edges[ACTIVE], false))?;
		let mut owner = heap.read(state.edges[OWNER]);
		owner.edges[0] = state.edges[TOKENS];
		heap.write(state.edges[OWNER], owner);
		state.edges[SCOPE] = Id::NONE;
		state.edges[TOKENS] = Id::NONE;
		state.edges[PARAMETERS] = Id::NONE;
		state.data[COPYING] = 0;
		state.data[0] = LEX_PARAMETERS;
	} else if let Some(chunk) = heap.get(state.edges[TOKENS]) {
		append_source(heap, state, chunk)?;
		state.edges[TOKENS] = chunk.edges[0];
	} else {
		if heap.read(next).edges[0] != Id::NONE {
			let mut comma = Record::new(Kind::Source);
			comma.data[0] = 1;
			comma.data[1] = b',';
			append_source(heap, state, comma)?;
		}
		state.edges[PARAMETERS] = next;
		state.data[COPYING] = 0;
	}
	Ok(Step::Pending)
}

fn begin_argument_copy(heap: &Heap<'_>, state: &mut Record, value: Record) {
	state.edges[TOKENS] = heap.read(value.edges[1]).edges[0];
	state.data[COPYING] = 1;
}

pub(crate) fn receive_argument(heap: &mut Heap<'_>, id: Id, value: Record) {
	let mut state = heap.read(id);
	begin_argument_copy(heap, &mut state, value);
	heap.write(id, state);
}

fn compile(
	heap: &mut Heap<'_>,
	state: &mut Record,
	tokens: Id,
	mode: Mode,
) -> Result<(), MemoryError> {
	state.edges[ACTIVE] = if mode == Mode::Function {
		compiler::start_function(
			heap,
			tokens,
			state.edges[PARAMETERS],
			state.edges[OWNER],
			FunctionKind::decode(state.data[FUNCTION_KIND]).unwrap(),
		)?
	} else if mode == Mode::DirectEval {
		compiler::start_eval(
			heap,
			tokens,
			state.edges[OWNER],
			state.data[EVAL_CONTEXT],
		)?
	} else {
		compiler::start_mode(heap, tokens, state.edges[OWNER], mode.compiler())?
	};
	state.edges[TOKENS] = Id::NONE;
	state.edges[PARAMETERS] = Id::NONE;
	state.data[0] = COMPILE;
	Ok(())
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let active = state.edges[ACTIVE];
	let mode = Mode::decode(state.data[1]).unwrap();
	match state.data[0] {
		GATHER_PARAMETERS => {
			let outcome = gather_parameter(heap, &mut state)?;
			if !matches!(outcome, Step::Pending) {
				return Ok(outcome);
			}
		}
		LEX_PARAMETERS => match syntax::step(heap, active)? {
			LexStep::Running => {}
			LexStep::Syntax(offset) => return Ok(Step::Invalid(offset)),
			LexStep::Finished(tokens) => {
				let body = heap.read(state.edges[OWNER]).edges[0];
				state.edges[ACTIVE] =
					heap.allocate(syntax::start(body, false))?;
				state.edges[PARAMETERS] = tokens;
				state.data[0] = LEX;
			}
		},
		LEX => match syntax::step(heap, active)? {
			LexStep::Running => {}
			LexStep::Syntax(offset) => return Ok(Step::Invalid(offset)),
			LexStep::Finished(tokens)
				if matches!(mode, Mode::DirectEval | Mode::JsonParse) =>
			{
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
			if !compiler::directive_terminator(next) {
				return Ok(Step::Invalid(token.word(4)));
			}
			if compiler::strict_directive(heap, token) {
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
				let kind =
					FunctionKind::decode(state.data[FUNCTION_KIND]).unwrap();
				function.data[crate::lexical::GENERATOR_CLOSURE] =
					u8::from(kind.generator());
				function.data[0] = u8::from(kind.asynchronous());
				return Ok(Step::Ready {
					function,
					receiver: match mode {
						Mode::DirectEval => Some(Receiver::CallSite),
						Mode::IndirectEval => Some(Receiver::Global),
						Mode::JsonParse => Some(Receiver::Undefined),
						Mode::Function => None,
					},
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
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	Mode::decode(record.data[1]).is_some()
		&& FunctionKind::decode(record.data[FUNCTION_KIND]).is_some()
		&& (record.data[1] == Mode::Function as u8
			|| record.data[FUNCTION_KIND] == 0)
		&& record.data[EVAL_CONTEXT]
			<= compiler::MAX_EVAL_CONTEXT
				* u8::from(record.data[1] == Mode::DirectEval as u8)
		&& is(record.edges[OWNER], Kind::Code)
		&& optional(
			record.edges[SCOPE],
			if record.data[0] == GATHER_PARAMETERS {
				Kind::Source
			} else {
				Kind::Environment
			},
		)
		&& match record.data[0] {
			GATHER_PARAMETERS => {
				record.data[1] == Mode::Function as u8
					&& record.data[COPYING] <= 1
					&& optional(record.edges[PARAMETERS], Kind::Operand)
					&& optional(record.edges[ACTIVE], Kind::Source)
					&& optional(record.edges[TOKENS], Kind::Source)
			}
			LEX => {
				is(record.edges[ACTIVE], Kind::Lexer)
					&& optional(record.edges[PARAMETERS], Kind::Token)
			}
			LEX_PARAMETERS => {
				record.data[1] == Mode::Function as u8
					&& is(record.edges[ACTIVE], Kind::Lexer)
			}
			DIRECTIVES => {
				matches!(
					Mode::decode(record.data[1]),
					Some(Mode::IndirectEval | Mode::Function)
				) && is(record.edges[ACTIVE], Kind::Token)
					&& is(record.edges[TOKENS], Kind::Token)
					&& optional(record.edges[PARAMETERS], Kind::Token)
			}
			COMPILE => is(record.edges[ACTIVE], Kind::Compiler),
			_ => false,
		}
}
