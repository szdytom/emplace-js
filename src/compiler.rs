use crate::heap::{Heap, Id, Kind, Record};
use crate::syntax::Token;
use crate::{MemoryError, Value};

const TOKEN: usize = 0;
const FIRST: usize = 1;
const LAST: usize = 2;
const TOP: usize = 3;
const CODE_OWNER: usize = 4;
const FUNCTION_DEPTH: usize = 0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Op {
	Nop = 0,
	Push,
	Drop,
	Throw,
	Jump,
	JumpFalse,
	Positive,
	Negative,
	Not,
	Add,
	Subtract,
	Multiply,
	Divide,
	Remainder,
	Less,
	LessEqual,
	Greater,
	GreaterEqual,
	StrictEqual,
	StrictNotEqual,
	Call,
	ResolveName,
	PushFunction,
	Return,
	ReturnUndefined,
	GetProperty,
	DynamicImport,
	Await,
}

impl Op {
	const ALL: [Self; 28] = [
		Self::Nop,
		Self::Push,
		Self::Drop,
		Self::Throw,
		Self::Jump,
		Self::JumpFalse,
		Self::Positive,
		Self::Negative,
		Self::Not,
		Self::Add,
		Self::Subtract,
		Self::Multiply,
		Self::Divide,
		Self::Remainder,
		Self::Less,
		Self::LessEqual,
		Self::Greater,
		Self::GreaterEqual,
		Self::StrictEqual,
		Self::StrictNotEqual,
		Self::Call,
		Self::ResolveName,
		Self::PushFunction,
		Self::Return,
		Self::ReturnUndefined,
		Self::GetProperty,
		Self::DynamicImport,
		Self::Await,
	];

	pub(crate) fn decode(byte: u8) -> Option<Self> {
		Self::ALL.get(byte as usize).copied()
	}
}

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Task {
	Statements = 0,
	Statement,
	ControlStart,
	ControlTest,
	ControlBody,
	Alternate,
	Expression,
	Infix,
	Group,
	Emit,
	Terminator,
	Property,
	CallArgument,
	FunctionStart,
	FunctionBody,
	ModuleImport,
	ModuleExport,
	DynamicImport,
}

impl Task {
	const ALL: [Self; 18] = [
		Self::Statements,
		Self::Statement,
		Self::ControlStart,
		Self::ControlTest,
		Self::ControlBody,
		Self::Alternate,
		Self::Expression,
		Self::Infix,
		Self::Group,
		Self::Emit,
		Self::Terminator,
		Self::Property,
		Self::CallArgument,
		Self::FunctionStart,
		Self::FunctionBody,
		Self::ModuleImport,
		Self::ModuleExport,
		Self::DynamicImport,
	];

	fn decode(byte: u8) -> Option<Self> {
		Self::ALL.get(byte as usize).copied()
	}
}

pub(crate) enum CompileStep {
	Running,
	Finished(Id),
	Syntax(u32),
}

enum CompileError {
	Syntax(u32),
	Memory(MemoryError),
}

impl From<MemoryError> for CompileError {
	fn from(value: MemoryError) -> Self {
		Self::Memory(value)
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	tokens: Id,
	owner: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut compiler = Record::new(Kind::Compiler);
	compiler.edges[TOKEN] = tokens;
	compiler.edges[CODE_OWNER] = owner;
	compiler.edges[TOP] = heap.allocate(Record::new(Kind::Task))?;
	heap.allocate(compiler)
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<CompileStep, MemoryError> {
	let state = heap.read(id);
	if state.edges[TOP] == Id::NONE {
		return Ok(CompileStep::Finished(state.edges[FIRST]));
	}
	let mut compiler = Compiler { heap, state };
	match compiler.advance() {
		Ok(()) => {
			compiler.heap.write(id, compiler.state);
			Ok(CompileStep::Running)
		}
		Err(CompileError::Syntax(offset)) => Ok(CompileStep::Syntax(offset)),
		Err(CompileError::Memory(error)) => Err(error),
	}
}

struct Compiler<'a, 'mem> {
	heap: &'a mut Heap<'mem>,
	state: Record,
}

impl Compiler<'_, '_> {
	fn token(&self) -> Record {
		self.heap.read(self.state.edges[TOKEN])
	}

	fn consume(&mut self, token: Record) {
		self.state.edges[TOKEN] = token.edges[0];
	}

	fn expect(&mut self, expected: Token) -> Result<(), CompileError> {
		let token = self.token();
		if token.data[0] != expected as u8 {
			return Err(CompileError::Syntax(token.word(4)));
		}
		self.consume(token);
		Ok(())
	}

	fn push(&mut self, task: Task, arg: u8) -> Result<(), MemoryError> {
		let mut record = Record::new(Kind::Task);
		record.edges[0] = self.state.edges[TOP];
		record.data[0] = task as u8;
		record.data[1] = arg;
		self.state.edges[TOP] = self.heap.allocate(record)?;
		Ok(())
	}

	fn pop(&mut self, record: Record) {
		self.state.edges[TOP] = record.edges[0];
	}

	fn replace(&mut self, id: Id, mut record: Record, task: Task, arg: u8) {
		record.data[0] = task as u8;
		record.data[1] = arg;
		self.heap.write(id, record);
	}

	fn emit(
		&mut self,
		op: Op,
		argument: Id,
		value: Value,
	) -> Result<Id, MemoryError> {
		let mut instruction = Record::new(Kind::Instruction);
		instruction.edges[1] = argument;
		instruction.data[0] = op as u8;
		value.encode(&mut instruction);
		let id = self.heap.allocate(instruction)?;
		if self.state.edges[LAST] == Id::NONE {
			self.state.edges[FIRST] = id;
		} else {
			let mut previous = self.heap.read(self.state.edges[LAST]);
			previous.edges[0] = id;
			self.heap.write(self.state.edges[LAST], previous);
		}
		self.state.edges[LAST] = id;
		Ok(id)
	}

	fn append(&mut self, op: Op) -> Result<Id, MemoryError> {
		self.emit(op, Id::NONE, Value::Undefined)
	}

	fn patch(&mut self, branch: Id, target: Id) {
		let mut instruction = self.heap.read(branch);
		instruction.edges[1] = target;
		self.heap.write(branch, instruction);
	}

	fn module_terminator(&mut self) -> Result<(), CompileError> {
		let token = self.token();
		match Token::decode(token.data[0]).unwrap() {
			Token::Semicolon => self.consume(token),
			Token::End => {}
			_ if token.data[1] != 0 => {}
			_ => return Err(CompileError::Syntax(token.word(4))),
		}
		Ok(())
	}

	fn emit_name(&mut self, op: Op, token: Record) -> Result<(), MemoryError> {
		let id = self.emit(op, token.edges[1], Value::Undefined)?;
		let mut instruction = self.heap.read(id);
		instruction.data[1] = token.data[2];
		instruction.set_word(16, token.word(8));
		instruction.set_word(24, token.word(4));
		self.heap.write(id, instruction);
		Ok(())
	}

	fn finish_call(
		&mut self,
		id: Id,
		task: Record,
		arg: u8,
		count: u32,
	) -> Result<(), CompileError> {
		self.expect(Token::RightParen)?;
		let call = self.append(Op::Call)?;
		let mut instruction = self.heap.read(call);
		instruction.set_word(20, count);
		self.heap.write(call, instruction);
		self.replace(id, task, Task::Infix, arg);
		Ok(())
	}

	fn advance(&mut self) -> Result<(), CompileError> {
		let id = self.state.edges[TOP];
		let mut task = self.heap.read(id);
		let token = self.token();
		let symbol = Token::decode(token.data[0]).unwrap();
		let arg = task.data[1];

		match Task::decode(task.data[0]).unwrap() {
			Task::Statements if arg == 0 && symbol == Token::End => {
				self.pop(task)
			}
			Task::Statements if arg != 0 && symbol == Token::RightBrace => {
				self.consume(token);
				self.pop(task);
			}
			Task::Statements => self.push(Task::Statement, arg)?,
			Task::Statement => match symbol {
				Token::Import
					if arg == 0
						&& self.heap.read(token.edges[0]).data[0]
							== Token::String as u8 =>
				{
					self.consume(token);
					self.replace(id, task, Task::ModuleImport, 0);
				}
				Token::Export if arg == 0 => {
					self.consume(token);
					self.replace(id, task, Task::ModuleExport, 0);
				}
				Token::Function => {
					return Err(CompileError::Syntax(token.word(4)));
				}
				Token::Semicolon => {
					self.consume(token);
					self.pop(task);
				}
				Token::LeftBrace => {
					self.consume(token);
					self.replace(id, task, Task::Statements, 1);
				}
				Token::While | Token::If => {
					if symbol == Token::While {
						task.edges[2] = self.append(Op::Nop)?;
					}
					self.consume(token);
					self.replace(id, task, Task::ControlStart, 0);
				}
				_ => {
					match symbol {
						Token::Return => {
							if self.state.word(FUNCTION_DEPTH) == 0 {
								return Err(CompileError::Syntax(
									token.word(4),
								));
							}
							self.consume(token);
							let next = self.token();
							if next.data[1] != 0
								|| matches!(
									Token::decode(next.data[0]),
									Some(Token::RightBrace | Token::Semicolon)
								) {
								self.append(Op::ReturnUndefined)?;
								if next.data[0] == Token::Semicolon as u8 {
									self.consume(next);
								}
								self.pop(task);
								return Ok(());
							}
						}
						Token::Throw => {
							self.consume(token);
							let next = self.token();
							if next.data[1] != 0 {
								return Err(CompileError::Syntax(next.word(4)));
							}
						}
						_ => {}
					}
					let op = match symbol {
						Token::Return => Op::Return,
						Token::Throw => Op::Throw,
						_ => Op::Drop,
					};
					self.push(Task::Expression, 0)?;
					self.replace(id, task, Task::Terminator, op as u8);
				}
			},
			Task::ControlStart => {
				self.expect(Token::LeftParen)?;
				self.push(Task::Expression, 0)?;
				self.replace(id, task, Task::ControlTest, 0);
			}
			Task::ControlTest => {
				self.expect(Token::RightParen)?;
				self.heap.require(2)?;
				task.edges[1] = self.append(Op::JumpFalse)?;
				self.push(Task::Statement, 1)?;
				self.replace(id, task, Task::ControlBody, 0);
			}
			Task::ControlBody if task.edges[2] != Id::NONE => {
				self.heap.require(2)?;
				self.emit(Op::Jump, task.edges[2], Value::Undefined)?;
				let end = self.append(Op::Nop)?;
				self.patch(task.edges[1], end);
				self.pop(task);
			}
			Task::ControlBody if symbol == Token::Else => {
				self.heap.require(3)?;
				let jump = self.append(Op::Jump)?;
				let start = self.append(Op::Nop)?;
				self.patch(task.edges[1], start);
				task.edges[1] = jump;
				self.consume(token);
				self.push(Task::Statement, 1)?;
				self.replace(id, task, Task::Alternate, 0);
			}
			Task::ControlBody | Task::Alternate => {
				let end = self.append(Op::Nop)?;
				self.patch(task.edges[1], end);
				self.pop(task);
			}
			Task::ModuleImport => {
				self.expect(Token::String)?;
				self.module_terminator()?;
				crate::module::add_import(
					self.heap,
					self.state.edges[CODE_OWNER],
					token,
				)?;
				self.pop(task);
			}
			Task::ModuleExport => {
				self.expect(Token::LeftBrace)?;
				self.expect(Token::RightBrace)?;
				self.module_terminator()?;
				self.pop(task);
			}
			Task::Terminator => {
				if symbol != Token::Semicolon
					&& !matches!(symbol, Token::End | Token::RightBrace)
					&& token.data[1] == 0
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.append(Op::decode(arg).unwrap())?;
				if symbol == Token::Semicolon {
					self.consume(token);
				}
				self.pop(task);
			}
			Task::Expression => {
				match symbol {
					Token::LeftParen => {
						self.push(Task::Expression, 0)?;
						self.replace(id, task, Task::Group, arg);
					}
					Token::Function => {
						self.replace(id, task, Task::FunctionStart, arg);
					}
					Token::Import => {
						self.replace(id, task, Task::DynamicImport, arg);
					}
					Token::Await if self.state.word(FUNCTION_DEPTH) == 0 => {
						self.push(Task::Expression, 9)?;
						task.data[2] = Op::Await as u8;
						self.replace(id, task, Task::Emit, arg);
					}
					Token::Name => {
						self.emit_name(Op::ResolveName, token)?;
						self.replace(id, task, Task::Infix, arg);
					}
					Token::Plus | Token::Minus | Token::Not => {
						let op = match symbol {
							Token::Plus => Op::Positive,
							Token::Minus => Op::Negative,
							_ => Op::Not,
						};
						self.push(Task::Expression, 9)?;
						task.data[2] = op as u8;
						self.replace(id, task, Task::Emit, arg);
					}
					_ => {
						let value = match symbol {
							Token::Number => {
								Value::Number(f64::from_bits(token.number(16)))
							}
							Token::True => Value::Boolean(true),
							Token::False => Value::Boolean(false),
							Token::Null => Value::Null,
							_ => {
								return Err(CompileError::Syntax(
									token.word(4),
								));
							}
						};
						self.emit(Op::Push, Id::NONE, value)?;
						self.replace(id, task, Task::Infix, arg);
					}
				}
				self.consume(token);
			}
			Task::DynamicImport => {
				self.expect(Token::LeftParen)?;
				let specifier = self.token();
				self.expect(Token::String)?;
				self.expect(Token::RightParen)?;
				self.emit_name(Op::DynamicImport, specifier)?;
				self.replace(id, task, Task::Infix, arg);
			}
			Task::FunctionStart => {
				self.expect(Token::LeftParen)?;
				self.expect(Token::RightParen)?;
				self.expect(Token::LeftBrace)?;
				self.heap.require(3)?;
				task.edges[1] = self.append(Op::Jump)?;
				task.edges[2] = self.append(Op::Nop)?;
				self.push(Task::Statements, 1)?;
				self.state.set_word(
					FUNCTION_DEPTH,
					self.state.word(FUNCTION_DEPTH) + 1,
				);
				self.replace(id, task, Task::FunctionBody, arg);
			}
			Task::FunctionBody => {
				self.heap.require(2)?;
				self.append(Op::ReturnUndefined)?;
				let function = self.emit(
					Op::PushFunction,
					task.edges[2],
					Value::Undefined,
				)?;
				self.patch(task.edges[1], function);
				self.state.set_word(
					FUNCTION_DEPTH,
					self.state.word(FUNCTION_DEPTH) - 1,
				);
				task.edges[1] = Id::NONE;
				task.edges[2] = Id::NONE;
				self.replace(id, task, Task::Infix, arg);
			}
			Task::Property => {
				if !matches!(
					symbol,
					Token::Name
						| Token::While
						| Token::If
						| Token::Else
						| Token::Throw
						| Token::True
						| Token::False
						| Token::Null
						| Token::Function
						| Token::Return
				) {
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.emit_name(Op::GetProperty, token)?;
				self.consume(token);
				self.replace(id, task, Task::Infix, arg);
			}
			Task::CallArgument if symbol == Token::Comma => {
				self.consume(token);
				let count = task.word(8);
				if self.token().data[0] == Token::RightParen as u8 {
					self.finish_call(id, task, arg, count)?;
				} else {
					self.push(Task::Expression, 0)?;
					task.set_word(8, count + 1);
					self.heap.write(id, task);
				}
			}
			Task::CallArgument => {
				self.finish_call(id, task, arg, task.word(8))?;
			}
			Task::Group => {
				self.expect(Token::RightParen)?;
				self.replace(id, task, Task::Infix, arg);
			}
			Task::Infix if symbol == Token::Dot => {
				self.consume(token);
				self.replace(id, task, Task::Property, arg);
			}
			Task::Infix if symbol == Token::LeftParen => {
				self.consume(token);
				if self.token().data[0] == Token::RightParen as u8 {
					self.finish_call(id, task, arg, 0)?;
				} else {
					self.push(Task::Expression, 0)?;
					task.set_word(8, 1);
					self.replace(id, task, Task::CallArgument, arg);
				}
			}
			Task::Infix => {
				if let Some((op, precedence)) = infix(symbol)
					&& precedence >= arg
				{
					self.push(Task::Expression, precedence + 1)?;
					self.consume(token);
					task.data[2] = op as u8;
					self.replace(id, task, Task::Emit, arg);
				} else {
					self.pop(task);
				}
			}
			Task::Emit => {
				self.append(Op::decode(task.data[2]).unwrap())?;
				self.replace(id, task, Task::Infix, arg);
			}
		}
		Ok(())
	}
}

fn infix(token: Token) -> Option<(Op, u8)> {
	Some(match token {
		Token::StrictEqual => (Op::StrictEqual, 1),
		Token::StrictNotEqual => (Op::StrictNotEqual, 1),
		Token::Less => (Op::Less, 3),
		Token::LessEqual => (Op::LessEqual, 3),
		Token::Greater => (Op::Greater, 3),
		Token::GreaterEqual => (Op::GreaterEqual, 3),
		Token::Plus => (Op::Add, 5),
		Token::Minus => (Op::Subtract, 5),
		Token::Multiply => (Op::Multiply, 7),
		Token::Divide => (Op::Divide, 7),
		Token::Remainder => (Op::Remainder, 7),
		_ => return None,
	})
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Compiler => {
			is(record.edges[TOKEN], Kind::Token)
				&& is(record.edges[CODE_OWNER], Kind::Code)
				&& optional(record.edges[FIRST], Kind::Instruction)
				&& optional(record.edges[LAST], Kind::Instruction)
				&& optional(record.edges[TOP], Kind::Task)
		}
		Kind::Task => {
			let Some(task) = Task::decode(record.data[0]) else {
				return false;
			};
			match task {
				Task::Emit if Op::decode(record.data[2]).is_none() => {
					return false;
				}
				Task::Terminator
					if !matches!(
						Op::decode(record.data[1]),
						Some(Op::Drop | Op::Throw | Op::Return)
					) =>
				{
					return false;
				}
				Task::ControlBody | Task::Alternate
					if !is(record.edges[1], Kind::Instruction) =>
				{
					return false;
				}
				_ => {}
			}
			optional(record.edges[0], Kind::Task)
				&& optional(record.edges[1], Kind::Instruction)
				&& optional(record.edges[2], Kind::Instruction)
		}
		Kind::Instruction => {
			Op::decode(record.data[0]).is_some()
				&& Value::decode(&record).is_some()
				&& optional(record.edges[0], Kind::Instruction)
				&& if matches!(
					Op::decode(record.data[0]),
					Some(Op::ResolveName | Op::GetProperty | Op::DynamicImport)
				) {
					record.word(16)
						>= if record.data[0] == Op::DynamicImport as u8 {
							2
						} else {
							1
						}
						&& record.edges[1] != Id::NONE
						&& crate::syntax::has_span(
							heap,
							record.edges[1],
							record.data[1],
							record.word(16),
						)
				} else {
					optional(record.edges[1], Kind::Instruction)
				}
		}
		_ => unreachable!(),
	}
}
