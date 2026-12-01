use crate::MemoryError;
use crate::heap::{DATA_BYTES, Heap, Id, Kind, Record};

pub(crate) const CHUNK_BYTES: usize = DATA_BYTES - 1;

// The lexer stores its cursor and the current token's starting location.
const INPUT: usize = 0;
const FIRST: usize = 1;
const LAST: usize = 2;
const START: usize = 3;
const MODE: usize = 0;
const OFFSET: usize = 1;
const START_OFFSET: usize = 2;
const LINE_BREAK: usize = 3;
const POSITION: usize = 4;
const TOKEN_POSITION: usize = 8;
const WORD: usize = 12;
const NUMBER: usize = 24;
const WORD_BYTES: usize = NUMBER - WORD;
const HASHBANG: usize = 32;

const SCAN: u8 = 0;
const IDENTIFIER: u8 = 1;
const INTEGER: u8 = 2;
const PUNCTUATOR: u8 = 3;
const LINE_COMMENT: u8 = 4;
const BLOCK_COMMENT: u8 = 5;
const COMMENT_STAR: u8 = 6;
const SINGLE_QUOTE: u8 = 7;
const DOUBLE_QUOTE: u8 = 8;
const SINGLE_ESCAPE: u8 = 9;
const DOUBLE_ESCAPE: u8 = 10;
const DONE: u8 = 11;
const RADIX_INTEGER: u8 = 12;
const RADIX_DIGIT: usize = WORD + 1;
const RADIX_SEPARATOR: usize = WORD + 2;
const RADIX_STICKY: usize = WORD + 3;
const RADIX_BITS: usize = WORD + 4;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub(crate) enum Token {
	End = 0,
	Name,
	Number,
	String,
	LeftParen,
	RightParen,
	LeftBrace,
	RightBrace,
	Semicolon,
	Multiply,
	Divide,
	Remainder,
	Plus,
	Minus,
	Less,
	LessEqual,
	Greater,
	GreaterEqual,
	Assign,
	StrictEqual,
	StrictNotEqual,
	Not,
	While,
	If,
	Else,
	Throw,
	True,
	False,
	Null,
	Comma,
	Function,
	Return,
	Dot,
	Import,
	Export,
	Await,
	Let,
	Const,
	Colon,
	New,
	LogicalAnd,
	LogicalOr,
	Coalesce,
	Question,
	LooseEqual,
	LooseNotEqual,
	LeftBracket,
	RightBracket,
	Try,
	Catch,
	TypeOf,
	Void,
	Finally,
	Arrow,
	Default,
	Reserved,
}

impl Token {
	const ALL: [Self; 56] = [
		Self::End,
		Self::Name,
		Self::Number,
		Self::String,
		Self::LeftParen,
		Self::RightParen,
		Self::LeftBrace,
		Self::RightBrace,
		Self::Semicolon,
		Self::Multiply,
		Self::Divide,
		Self::Remainder,
		Self::Plus,
		Self::Minus,
		Self::Less,
		Self::LessEqual,
		Self::Greater,
		Self::GreaterEqual,
		Self::Assign,
		Self::StrictEqual,
		Self::StrictNotEqual,
		Self::Not,
		Self::While,
		Self::If,
		Self::Else,
		Self::Throw,
		Self::True,
		Self::False,
		Self::Null,
		Self::Comma,
		Self::Function,
		Self::Return,
		Self::Dot,
		Self::Import,
		Self::Export,
		Self::Await,
		Self::Let,
		Self::Const,
		Self::Colon,
		Self::New,
		Self::LogicalAnd,
		Self::LogicalOr,
		Self::Coalesce,
		Self::Question,
		Self::LooseEqual,
		Self::LooseNotEqual,
		Self::LeftBracket,
		Self::RightBracket,
		Self::Try,
		Self::Catch,
		Self::TypeOf,
		Self::Void,
		Self::Finally,
		Self::Arrow,
		Self::Default,
		Self::Reserved,
	];

	pub(crate) fn decode(byte: u8) -> Option<Self> {
		Self::ALL.get(byte as usize).copied()
	}

	pub(crate) fn identifier_name(self) -> bool {
		matches!(
			self,
			Self::Name
				| Self::While
				| Self::If
				| Self::Else
				| Self::Throw
				| Self::True
				| Self::False
				| Self::Null
				| Self::Function
				| Self::Return
				| Self::Import
				| Self::Export
				| Self::Await
				| Self::Let
				| Self::Const
				| Self::New
				| Self::Try
				| Self::Catch
				| Self::TypeOf
				| Self::Void
				| Self::Finally
				| Self::Default
				| Self::Reserved
		)
	}

	fn identifier(prefix: &[u8]) -> Self {
		match prefix {
			b"while" => Self::While,
			b"if" => Self::If,
			b"else" => Self::Else,
			b"throw" => Self::Throw,
			b"true" => Self::True,
			b"false" => Self::False,
			b"null" => Self::Null,
			b"function" => Self::Function,
			b"return" => Self::Return,
			b"import" => Self::Import,
			b"export" => Self::Export,
			b"await" => Self::Await,
			b"let" => Self::Let,
			b"const" => Self::Const,
			b"new" => Self::New,
			b"try" => Self::Try,
			b"catch" => Self::Catch,
			b"typeof" => Self::TypeOf,
			b"void" => Self::Void,
			b"finally" => Self::Finally,
			b"default" => Self::Default,
			b"break" | b"case" | b"class" | b"continue" | b"debugger"
			| b"delete" | b"do" | b"enum" | b"extends" | b"for"
			| b"implements" | b"in" | b"instanceof" | b"interface"
			| b"package" | b"private" | b"protected" | b"public"
			| b"static" | b"super" | b"switch" | b"this" | b"var" | b"with"
			| b"yield" => Self::Reserved,
			_ => Self::Name,
		}
	}
}

pub(crate) enum LexStep {
	Running,
	Finished(Id),
	Syntax(u32),
}

pub(crate) fn store_source(
	heap: &mut Heap<'_>,
	source: &str,
	reserve: u32,
) -> Result<Id, MemoryError> {
	let length = u32::try_from(source.len())
		.map_err(|_| MemoryError::UnsupportedCapacity)?;
	heap.require(length.div_ceil(CHUNK_BYTES as u32) + reserve)?;
	let mut next = Id::NONE;
	for bytes in source.as_bytes().rchunks(CHUNK_BYTES) {
		let mut chunk = Record::new(Kind::Source);
		chunk.edges[0] = next;
		chunk.data[0] = bytes.len() as u8;
		chunk.data[1..1 + bytes.len()].copy_from_slice(bytes);
		next = heap.allocate(chunk)?;
	}
	Ok(next)
}

pub(crate) fn read_source(heap: &Heap<'_>, id: Id, offset: u8) -> (u8, Id, u8) {
	let chunk = heap.read(id);
	let byte = chunk.data[1 + offset as usize];
	if offset + 1 == chunk.data[0] {
		(byte, chunk.edges[0], 0)
	} else {
		(byte, id, offset + 1)
	}
}

pub(crate) fn valid_cursor(heap: &Heap<'_>, id: Id, offset: u8) -> bool {
	if id == Id::NONE {
		offset == 0
	} else {
		heap.get(id).is_some_and(|chunk| {
			chunk.kind == Kind::Source && offset < chunk.data[0]
		})
	}
}

pub(crate) fn matches_text(
	heap: &Heap<'_>,
	token: Record,
	expected: &[u8],
) -> bool {
	span_matches(heap, token.edges[1], token.data[2], token.word(8), expected)
}

pub(crate) fn span_matches(
	heap: &Heap<'_>,
	mut id: Id,
	mut offset: u8,
	length: u32,
	expected: &[u8],
) -> bool {
	if length as usize != expected.len() {
		return false;
	}
	for &wanted in expected {
		let (actual, next, next_offset) = read_source(heap, id, offset);
		if actual != wanted {
			return false;
		}
		id = next;
		offset = next_offset;
	}
	true
}

pub(crate) fn has_span(
	heap: &Heap<'_>,
	mut cursor: Id,
	mut offset: u8,
	mut len: u32,
) -> bool {
	for _ in 0..heap.end() {
		if len == 0 {
			return true;
		}
		let Some(chunk) = heap.get(cursor) else {
			return false;
		};
		if chunk.kind != Kind::Source || offset >= chunk.data[0] {
			return false;
		}
		let available = u32::from(chunk.data[0] - offset);
		if len <= available {
			return true;
		}
		len -= available;
		cursor = chunk.edges[0];
		offset = 0;
	}
	len == 0
}

pub(crate) fn start(source: Id, hashbang: bool) -> Record {
	let mut record = Record::new(Kind::Lexer);
	record.edges[INPUT] = source;
	record.data[HASHBANG] = u8::from(hashbang);
	record
}

fn peek(heap: &Heap<'_>, state: &Record) -> Option<u8> {
	let chunk = heap.get(state.edges[INPUT])?;
	Some(chunk.data[1 + state.data[OFFSET] as usize])
}

fn advance(heap: &Heap<'_>, state: &mut Record) {
	let chunk = heap.read(state.edges[INPUT]);
	state.data[OFFSET] += 1;
	state.set_word(POSITION, state.word(POSITION) + 1);
	if state.data[OFFSET] == chunk.data[0] {
		state.edges[INPUT] = chunk.edges[0];
		state.data[OFFSET] = 0;
	}
}

fn spacing(heap: &Heap<'_>, state: &Record, byte: u8) -> (u8, bool) {
	match byte {
		b' ' | b'\t' | 0x0b | 0x0c => return (1, false),
		b'\r' | b'\n' => return (1, true),
		0xc2 | 0xe1 | 0xe2 | 0xe3 | 0xef => {}
		_ => return (0, false),
	}
	let (_, id, offset) =
		read_source(heap, state.edges[INPUT], state.data[OFFSET]);
	if id == Id::NONE {
		return (0, false);
	}
	let (second, id, offset) = read_source(heap, id, offset);
	if byte == 0xc2 && second == 0xa0 {
		return (2, false);
	}
	if id == Id::NONE {
		return (0, false);
	}
	let (third, _, _) = read_source(heap, id, offset);
	match (byte, second, third) {
		(0xe2, 0x80, 0xa8 | 0xa9) => (3, true),
		(0xe1, 0x9a, 0x80)
		| (0xe2, 0x80, 0x80..=0x8a | 0xaf)
		| (0xe2, 0x81, 0x9f)
		| (0xe3, 0x80, 0x80)
		| (0xef, 0xbb, 0xbf) => (3, false),
		_ => (0, false),
	}
}

fn begin(state: &mut Record, mode: u8) {
	state.data[MODE] = mode;
	state.data[START_OFFSET] = state.data[OFFSET];
	state.edges[START] = state.edges[INPUT];
	state.set_word(TOKEN_POSITION, state.word(POSITION));
	state.data[WORD..WORD + WORD_BYTES].fill(0);
	state.set_number(NUMBER, 0);
}

fn length(state: &Record) -> u32 {
	state.word(POSITION) - state.word(TOKEN_POSITION)
}

fn base_prefix(byte: u8) -> Option<u8> {
	match byte {
		b'b' | b'B' => Some(2),
		b'o' | b'O' => Some(8),
		b'x' | b'X' => Some(16),
		_ => None,
	}
}

fn radix_digit(byte: u8, radix: u8) -> Option<u8> {
	let digit = match byte {
		b'0'..=b'9' => byte - b'0',
		b'a'..=b'f' => byte - b'a' + 10,
		b'A'..=b'F' => byte - b'A' + 10,
		_ => return None,
	};
	(digit < radix).then_some(digit)
}

fn push_radix_digit(state: &mut Record, digit: u8) {
	let mut top = state.number(NUMBER);
	let mut bits = state.word(RADIX_BITS);
	for shift in (0..state.data[WORD].trailing_zeros()).rev() {
		let bit = u64::from((digit >> shift) & 1);
		if bits == 0 && bit == 0 {
			continue;
		}
		bits = (bits + 1).min(1025);
		if bits <= 54 {
			top = (top << 1) | bit;
		} else {
			state.data[RADIX_STICKY] |= bit as u8;
		}
	}
	state.set_word(RADIX_BITS, bits);
	state.set_number(NUMBER, top);
	state.data[RADIX_DIGIT] = 1;
	state.data[RADIX_SEPARATOR] = 0;
}

fn radix_value(state: &Record) -> f64 {
	let bits = state.word(RADIX_BITS);
	let top = state.number(NUMBER);
	if bits <= 53 {
		return top as f64;
	}
	if bits > 1024 {
		return f64::INFINITY;
	}
	let mut exponent = u64::from(bits + 1022);
	let mut significand = top >> 1;
	if top & 1 != 0 && (significand & 1 != 0 || state.data[RADIX_STICKY] != 0) {
		significand += 1;
	}
	if significand == 1 << 53 {
		significand >>= 1;
		exponent += 1;
	}
	f64::from_bits((exponent << 52) | (significand & ((1 << 52) - 1)))
}

fn finish_token(
	heap: &mut Heap<'_>,
	state: &mut Record,
	token: Token,
) -> Result<(), MemoryError> {
	let mut record = Record::new(Kind::Token);
	record.edges[1] = state.edges[START];
	record.data[0] = token as u8;
	record.data[1] = state.data[LINE_BREAK];
	record.data[2] = state.data[START_OFFSET];
	record.set_word(4, state.word(TOKEN_POSITION));
	record.set_word(8, length(state));
	record.set_number(16, state.number(NUMBER));
	let id = heap.allocate(record)?;
	if state.edges[LAST] == Id::NONE {
		state.edges[FIRST] = id;
	} else {
		let mut last = heap.read(state.edges[LAST]);
		last.edges[0] = id;
		heap.write(state.edges[LAST], last);
	}
	state.edges[LAST] = id;
	state.data[MODE] = SCAN;
	state.data[LINE_BREAK] = 0;
	state.edges[START] = Id::NONE;
	Ok(())
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<LexStep, MemoryError> {
	let mut state = heap.read(id);
	let input = peek(heap, &state);
	match (state.data[MODE], input) {
		(DONE, _) => return Ok(LexStep::Finished(state.edges[FIRST])),
		(SCAN, None) => {
			begin(&mut state, SCAN);
			finish_token(heap, &mut state, Token::End)?;
			state.data[MODE] = DONE;
		}
		(SCAN, Some(ch)) => match ch {
			_ if let (width @ 1..=3, line) = spacing(heap, &state, ch) => {
				state.data[LINE_BREAK] |= u8::from(line);
				for _ in 0..width {
					advance(heap, &mut state);
				}
			}
			b'#' if state.word(POSITION) == 0 && state.data[HASHBANG] != 0 => {
				advance(heap, &mut state);
				if peek(heap, &state) != Some(b'!') {
					return Ok(LexStep::Syntax(0));
				}
				advance(heap, &mut state);
				state.data[MODE] = LINE_COMMENT;
			}
			b'0'..=b'9' => begin(&mut state, INTEGER),
			b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
				begin(&mut state, IDENTIFIER)
			}
			b'/' | b'<' | b'>' | b'=' | b'!' | b'&' | b'|' | b'?' => {
				begin(&mut state, PUNCTUATOR);
				state.data[WORD] = ch;
				advance(heap, &mut state);
			}
			b'\'' | b'"' => {
				begin(
					&mut state,
					if ch == b'\'' {
						SINGLE_QUOTE
					} else {
						DOUBLE_QUOTE
					},
				);
				advance(heap, &mut state);
			}
			_ => {
				let token = match ch {
					b'(' => Token::LeftParen,
					b')' => Token::RightParen,
					b'{' => Token::LeftBrace,
					b'[' => Token::LeftBracket,
					b']' => Token::RightBracket,
					b'}' => Token::RightBrace,
					b';' => Token::Semicolon,
					b',' => Token::Comma,
					b'.' => Token::Dot,
					b':' => Token::Colon,
					b'*' => Token::Multiply,
					b'%' => Token::Remainder,
					b'+' => Token::Plus,
					b'-' => Token::Minus,
					_ => {
						return Ok(LexStep::Syntax(state.word(POSITION)));
					}
				};
				begin(&mut state, SCAN);
				advance(heap, &mut state);
				finish_token(heap, &mut state, token)?;
			}
		},
		(IDENTIFIER, Some(ch))
			if ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'$') =>
		{
			let size = length(&state) as usize;
			if size < WORD_BYTES {
				state.data[WORD + size] = ch;
			}
			advance(heap, &mut state);
		}
		(IDENTIFIER, _) => {
			let size = length(&state) as usize;
			let token = if size <= WORD_BYTES {
				Token::identifier(&state.data[WORD..WORD + size])
			} else {
				Token::Name
			};
			finish_token(heap, &mut state, token)?;
		}
		(INTEGER, Some(ch))
			if length(&state) == 1
				&& state.data[WORD] == b'0'
				&& let Some(radix) = base_prefix(ch) =>
		{
			state.data[MODE] = RADIX_INTEGER;
			state.data[WORD] = radix;
			advance(heap, &mut state);
		}
		(INTEGER, Some(ch @ b'0'..=b'9')) => {
			if length(&state) == 1 && state.data[WORD] == b'0' {
				return Ok(LexStep::Syntax(state.word(TOKEN_POSITION)));
			}
			state.data[WORD] = ch;
			let value = f64::from_bits(state.number(NUMBER)) * 10.0
				+ f64::from(ch - b'0');
			state.set_number(NUMBER, value.to_bits());
			advance(heap, &mut state);
		}
		(INTEGER, _) => finish_token(heap, &mut state, Token::Number)?,
		(RADIX_INTEGER, Some(ch))
			if let Some(digit) = radix_digit(ch, state.data[WORD]) =>
		{
			push_radix_digit(&mut state, digit);
			advance(heap, &mut state);
		}
		(RADIX_INTEGER, Some(b'_'))
			if state.data[RADIX_DIGIT] != 0
				&& state.data[RADIX_SEPARATOR] == 0 =>
		{
			state.data[RADIX_SEPARATOR] = 1;
			advance(heap, &mut state);
		}
		(RADIX_INTEGER, next) => {
			if state.data[RADIX_DIGIT] == 0
				|| state.data[RADIX_SEPARATOR] != 0
				|| next.is_some_and(|byte| {
					byte.is_ascii_alphanumeric() || matches!(byte, b'$' | b'_')
				}) {
				return Ok(LexStep::Syntax(state.word(TOKEN_POSITION)));
			}
			let value = radix_value(&state);
			state.set_number(NUMBER, value.to_bits());
			finish_token(heap, &mut state, Token::Number)?;
		}
		(PUNCTUATOR, _) => {
			let first = state.data[WORD];
			let size = length(&state);
			match (first, size, input) {
				(b'/', _, Some(b'/')) => {
					advance(heap, &mut state);
					state.data[MODE] = LINE_COMMENT;
				}
				(b'/', _, Some(b'*')) => {
					advance(heap, &mut state);
					state.data[MODE] = BLOCK_COMMENT;
				}
				(b'&', 1, Some(b'&')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::LogicalAnd)?;
				}
				(b'|', 1, Some(b'|')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::LogicalOr)?;
				}
				(b'?', 1, Some(b'?')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::Coalesce)?;
				}
				(b'=', 1, Some(b'>')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::Arrow)?;
				}
				(b'=' | b'!', 1 | 2, Some(b'=')) => advance(heap, &mut state),
				(b'<', _, Some(b'=')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::LessEqual)?;
				}
				(b'>', _, Some(b'=')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::GreaterEqual)?;
				}
				_ => {
					let token = match (first, size) {
						(b'/', _) => Token::Divide,
						(b'<', _) => Token::Less,
						(b'>', _) => Token::Greater,
						(b'=', 1) => Token::Assign,
						(b'!', 1) => Token::Not,
						(b'?', 1) => Token::Question,
						(b'=', 2) => Token::LooseEqual,
						(b'!', 2) => Token::LooseNotEqual,
						(b'=', 3) => Token::StrictEqual,
						(b'!', 3) => Token::StrictNotEqual,
						_ => {
							return Ok(LexStep::Syntax(
								state.word(TOKEN_POSITION),
							));
						}
					};
					finish_token(heap, &mut state, token)?;
				}
			}
		}
		(LINE_COMMENT, None) => state.data[MODE] = SCAN,
		(LINE_COMMENT, Some(ch)) if spacing(heap, &state, ch).1 => {
			state.data[MODE] = SCAN;
		}
		(COMMENT_STAR, Some(b'/')) => {
			advance(heap, &mut state);
			state.data[MODE] = SCAN;
		}
		(BLOCK_COMMENT | COMMENT_STAR, Some(ch)) => {
			if spacing(heap, &state, ch).1 {
				state.data[LINE_BREAK] = 1;
			}
			state.data[MODE] = if ch == b'*' {
				COMMENT_STAR
			} else {
				BLOCK_COMMENT
			};
			advance(heap, &mut state);
		}
		(SINGLE_QUOTE | DOUBLE_QUOTE, Some(ch))
			if !matches!(ch, b'\r' | b'\n') =>
		{
			let single = state.data[MODE] == SINGLE_QUOTE;
			advance(heap, &mut state);
			if ch == if single { b'\'' } else { b'"' } {
				finish_token(heap, &mut state, Token::String)?;
			} else if ch == b'\\' {
				state.data[MODE] =
					if single { SINGLE_ESCAPE } else { DOUBLE_ESCAPE };
			}
		}
		(SINGLE_ESCAPE | DOUBLE_ESCAPE, Some(byte)) => {
			advance(heap, &mut state);
			if byte == b'\r' && peek(heap, &state) == Some(b'\n') {
				advance(heap, &mut state);
			}
			state.data[MODE] = if state.data[MODE] == SINGLE_ESCAPE {
				SINGLE_QUOTE
			} else {
				DOUBLE_QUOTE
			};
		}
		(LINE_COMMENT, Some(_)) => advance(heap, &mut state),
		_ => {
			return Ok(LexStep::Syntax(state.word(TOKEN_POSITION)));
		}
	}
	heap.write(id, state);
	Ok(LexStep::Running)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let optional = |id, kind| {
		id == Id::NONE || heap.get(id).is_some_and(|entry| entry.kind == kind)
	};
	let cursor = |id, offset| valid_cursor(heap, id, offset);
	match record.kind {
		Kind::Source => {
			(1..=CHUNK_BYTES).contains(&(record.data[0] as usize))
				&& optional(record.edges[0], Kind::Source)
		}
		Kind::Lexer => {
			record.data[MODE] <= RADIX_INTEGER
				&& (record.data[MODE] != RADIX_INTEGER
					|| (matches!(record.data[WORD], 2 | 8 | 16)
						&& record.data[RADIX_DIGIT] <= 1
						&& record.data[RADIX_SEPARATOR] <= 1
						&& record.data[RADIX_STICKY] <= 1
						&& record.word(RADIX_BITS) <= 1025))
				&& record.data[HASHBANG] <= 1
				&& record.word(TOKEN_POSITION) <= record.word(POSITION)
				&& cursor(record.edges[INPUT], record.data[OFFSET])
				&& (record.edges[START] == Id::NONE
					|| cursor(record.edges[START], record.data[START_OFFSET]))
				&& optional(record.edges[FIRST], Kind::Token)
				&& optional(record.edges[LAST], Kind::Token)
		}
		Kind::Token => {
			let token = Token::decode(record.data[0]);
			let length_valid = match token {
				Some(Token::End) => {
					record.word(8) == 0 && record.edges[1] == Id::NONE
				}
				Some(Token::String) => record.word(8) >= 2,
				Some(_) => record.word(8) != 0,
				None => false,
			};
			length_valid
				&& optional(record.edges[0], Kind::Token)
				&& cursor(record.edges[1], record.data[2])
				&& has_span(
					heap,
					record.edges[1],
					record.data[2],
					record.word(8),
				)
		}
		_ => unreachable!(),
	}
}
