use crate::MemoryError;
use crate::heap::{DATA_BYTES, Heap, Id, Kind, Record};

mod identifier;
pub(crate) use identifier::accepts as accepts_identifier_character;
mod regexp;

use identifier::{COPY_PREFIX, ESCAPE_BRACED, SCAN as IDENTIFIER};
pub(crate) use regexp::spans as regexp_spans;

pub(crate) const CHUNK_BYTES: usize = DATA_BYTES - 1;
const MATCHING_DELIMITER: usize = 2;
const ENCLOSING_DELIMITER: usize = 3;
const ACTIVE_DELIMITER: usize = 4;

// The lexer stores its cursor and the current token's starting location.
const INPUT: usize = 0;
const FIRST: usize = 1;
const LAST: usize = 2;
const START: usize = 3;
const DECIMAL_FIRST: usize = 4;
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
const JSON_LEXER: usize = 33;
const TEMPLATE_CONTINUATION: usize = 34;
const PRIVATE_IDENTIFIER: usize = 35;

const SCAN: u8 = 0;
const DECIMAL: u8 = 2;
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
const DECIMAL_PHASE: usize = WORD;
const DECIMAL_FLAGS: usize = WORD + 1;
const DECIMAL_OFFSET: usize = WORD + 2;
const DECIMAL_SIGNIFICANT: usize = WORD + 4;
const DECIMAL_FRACTION: usize = WORD + 8;
const WHOLE: u8 = 0;
const FRACTION: u8 = 1;
const EXPONENT_SIGN: u8 = 2;
const EXPONENT_VALUE: u8 = 3;
const LEADING_ZERO: u8 = 1;
const LAST_DIGIT: u8 = 2;
const PENDING_SEPARATOR: u8 = 4;
const NEGATIVE_EXPONENT: u8 = 8;
const STICKY_DECIMAL: u8 = 16;
const DECIMAL_PREFIX: u32 = 768;
const EXPONENT_LIMIT: u64 = u32::MAX as u64 + 1000;
const MANTISSA_DIGIT: u8 = 32;
const NUMERIC_TRAILING: u8 = 13;
const NUMERIC_INFINITY: u8 = 14;
const TEMPLATE: u8 = 15;
const TEMPLATE_ESCAPE: u8 = 16;
const NUMERIC_SIGN: usize = 32;
const NUMERIC_PARSE: usize = 34;
const NUMERIC_RADIX: usize = 35;
const PARSE_FLOAT: u8 = 1;
const PARSE_INT: u8 = 2;
const INFINITY_TEXT: &[u8] = b"Infinity";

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
	Break,
	Continue,
	Do,
	For,
	Increment,
	Decrement,
	Var,
	BitAnd,
	BitOr,
	BitXor,
	BitNot,
	LeftShift,
	RightShift,
	UnsignedRightShift,
	With,
	Exponent,
	This,
	InstanceOf,
	Ellipsis,
	In,
	Class,
	Delete,
	QuotedModuleName,
	AddAssign,
	SubtractAssign,
	MultiplyAssign,
	DivideAssign,
	RemainderAssign,
	ExponentAssign,
	LeftShiftAssign,
	RightShiftAssign,
	UnsignedRightShiftAssign,
	BitAndAssign,
	BitOrAssign,
	BitXorAssign,
	LogicalAndAssign,
	LogicalOrAssign,
	CoalesceAssign,
	OptionalChain,
	TemplateLiteral,
	TemplateHead,
	TemplateMiddle,
	TemplateTail,
	Switch,
	Case,
	Yield,
	EscapedReserved,
	BigInt,
	PrivateName,
	RegExp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Failure {
	pub reason: u8,
	pub detail: u8,
}

impl Failure {
	pub(crate) const NONE: Self = Self {
		reason: 0,
		detail: 0,
	};

	pub(crate) const fn new(reason: u8, detail: u8) -> Self {
		Self { reason, detail }
	}
}

pub(crate) const MISSING_EXPRESSION: u8 = 1;
pub(crate) const CONST_INITIALIZER: u8 = 2;
pub(crate) const MISSING_BINDING: u8 = 3;
pub(crate) const UNEXPECTED_CLOSING: u8 = 4;
pub(crate) const INVALID_TOKEN: u8 = 5;
pub(crate) const EXPECTED: u8 = 6;
pub(crate) const UNTERMINATED_STRING: u8 = 7;
pub(crate) const UNTERMINATED_TEMPLATE: u8 = 8;
pub(crate) const UNTERMINATED_COMMENT: u8 = 9;
pub(crate) const UNEXPECTED_END: u8 = 10;
pub(crate) const INVALID_NUMBER: u8 = 11;
pub(crate) const INVALID_IDENTIFIER: u8 = 12;
pub(crate) const INVALID_REGEXP: u8 = 13;
pub(crate) const UNTERMINATED_REGEXP: u8 = 14;
pub(crate) const INVALID_STRING: u8 = 15;
pub(crate) const UNEXPECTED_TOKEN: u8 = 16;

impl Token {
	pub(crate) fn spelling(self) -> &'static str {
		match self {
			Self::End => "end of input",
			Self::String => "string",
			Self::LeftParen => "(",
			Self::RightParen => ")",
			Self::LeftBrace => "{",
			Self::RightBrace => "}",
			Self::Semicolon => ";",
			Self::Comma => ",",
			Self::Dot => ".",
			Self::Colon => ":",
			Self::Question => "?",
			Self::Assign => "=",
			Self::LeftBracket => "[",
			Self::RightBracket => "]",
			Self::While => "while",
			Self::If => "if",
			Self::Else => "else",
			Self::For => "for",
			Self::Do => "do",
			Self::Function => "function",
			Self::Class => "class",
			Self::Switch => "switch",
			Self::Case => "case",
			Self::Default => "default",
			Self::Try => "try",
			Self::Catch => "catch",
			Self::Finally => "finally",
			Self::Return => "return",
			Self::Throw => "throw",
			Self::Break => "break",
			Self::Continue => "continue",
			Self::Var => "var",
			Self::Let => "let",
			Self::Const => "const",
			Self::Name => "name",
			Self::Number => "number",
			_ => "",
		}
	}

	const ALL: [Self; 106] = [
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
		Self::Break,
		Self::Continue,
		Self::Do,
		Self::For,
		Self::Increment,
		Self::Decrement,
		Self::Var,
		Self::BitAnd,
		Self::BitOr,
		Self::BitXor,
		Self::BitNot,
		Self::LeftShift,
		Self::RightShift,
		Self::UnsignedRightShift,
		Self::With,
		Self::Exponent,
		Self::This,
		Self::InstanceOf,
		Self::Ellipsis,
		Self::In,
		Self::Class,
		Self::Delete,
		Self::QuotedModuleName,
		Self::AddAssign,
		Self::SubtractAssign,
		Self::MultiplyAssign,
		Self::DivideAssign,
		Self::RemainderAssign,
		Self::ExponentAssign,
		Self::LeftShiftAssign,
		Self::RightShiftAssign,
		Self::UnsignedRightShiftAssign,
		Self::BitAndAssign,
		Self::BitOrAssign,
		Self::BitXorAssign,
		Self::LogicalAndAssign,
		Self::LogicalOrAssign,
		Self::CoalesceAssign,
		Self::OptionalChain,
		Self::TemplateLiteral,
		Self::TemplateHead,
		Self::TemplateMiddle,
		Self::TemplateTail,
		Self::Switch,
		Self::Case,
		Self::Yield,
		Self::EscapedReserved,
		Self::BigInt,
		Self::PrivateName,
		Self::RegExp,
	];

	pub(crate) fn decode(byte: u8) -> Option<Self> {
		Self::ALL.get(byte as usize).copied()
	}

	fn closing_delimiter(self) -> Option<Self> {
		Some(match self {
			Self::LeftParen => Self::RightParen,
			Self::LeftBrace => Self::RightBrace,
			Self::LeftBracket => Self::RightBracket,
			_ => return None,
		})
	}

	pub(crate) fn template_substitution(self) -> bool {
		matches!(self, Self::TemplateHead | Self::TemplateMiddle)
	}

	fn opens_delimiter(self) -> bool {
		self.closing_delimiter().is_some() || self.template_substitution()
	}

	fn closed_by(self, token: Self) -> bool {
		self.closing_delimiter() == Some(token)
			|| self.template_substitution()
				&& matches!(token, Self::TemplateMiddle | Self::TemplateTail)
	}

	fn compound_assignment(first: u8, size: u32) -> Option<Self> {
		Some(match (first, size) {
			(b'+', 1) => Self::AddAssign,
			(b'-', 1) => Self::SubtractAssign,
			(b'*', 1) => Self::MultiplyAssign,
			(b'/', 1) => Self::DivideAssign,
			(b'%', 1) => Self::RemainderAssign,
			(b'*', 2) => Self::ExponentAssign,
			(b'<', 2) => Self::LeftShiftAssign,
			(b'>', 2) => Self::RightShiftAssign,
			(b'>', 3) => Self::UnsignedRightShiftAssign,
			(b'&', 1) => Self::BitAndAssign,
			(b'|', 1) => Self::BitOrAssign,
			(b'^', 1) => Self::BitXorAssign,
			(b'&', 2) => Self::LogicalAndAssign,
			(b'|', 2) => Self::LogicalOrAssign,
			(b'?', 2) => Self::CoalesceAssign,
			_ => return None,
		})
	}

	pub(crate) fn identifier_name(self) -> bool {
		matches!(
			self,
			Self::Name
				| Self::EscapedReserved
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
				| Self::Yield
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
				| Self::Break
				| Self::Continue
				| Self::Do
				| Self::For
				| Self::Var
				| Self::With
				| Self::InstanceOf
				| Self::In
				| Self::Class
				| Self::Delete
				| Self::This
				| Self::Switch
				| Self::Case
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
			b"break" => Self::Break,
			b"continue" => Self::Continue,
			b"do" => Self::Do,
			b"for" => Self::For,
			b"var" => Self::Var,
			b"with" => Self::With,
			b"this" => Self::This,
			b"instanceof" => Self::InstanceOf,
			b"in" => Self::In,
			b"class" => Self::Class,
			b"delete" => Self::Delete,
			b"switch" => Self::Switch,
			b"case" => Self::Case,
			b"yield" => Self::Yield,
			b"debugger" | b"enum" | b"extends" | b"implements"
			| b"interface" | b"package" | b"private" | b"protected"
			| b"public" | b"static" | b"super" => Self::Reserved,
			_ => Self::Name,
		}
	}
}

pub(crate) fn after_delimiter(
	heap: &Heap<'_>,
	opening: Record,
) -> Option<Record> {
	let closing = heap.get(opening.edges[MATCHING_DELIMITER])?;
	heap.get(closing.edges[0])
}

pub(crate) enum LexStep {
	Running,
	Finished(Id),
	Syntax(u32),
}

pub(crate) fn lex_failure(heap: &Heap<'_>, id: Id, json: bool) -> Failure {
	let Some(state) = heap.get(id) else {
		return Failure::NONE;
	};
	let mode = state.data[MODE];
	let input = peek(heap, &state);
	match mode {
		SINGLE_QUOTE | DOUBLE_QUOTE | SINGLE_ESCAPE | DOUBLE_ESCAPE
		| TEMPLATE | TEMPLATE_ESCAPE => {
			if matches!(mode, TEMPLATE | TEMPLATE_ESCAPE) {
				Failure::new(UNTERMINATED_TEMPLATE, 0)
			} else {
				Failure::new(UNTERMINATED_STRING, 0)
			}
		}
		BLOCK_COMMENT | COMMENT_STAR => Failure::new(UNTERMINATED_COMMENT, 0),
		DECIMAL | RADIX_INTEGER => Failure::new(INVALID_NUMBER, 0),
		mode if (regexp::BODY..=regexp::FLAGS).contains(&mode) => {
			if input.is_none() {
				Failure::new(UNTERMINATED_REGEXP, 0)
			} else {
				Failure::new(INVALID_REGEXP, 0)
			}
		}
		IDENTIFIER | COPY_PREFIX..=ESCAPE_BRACED => {
			Failure::new(INVALID_IDENTIFIER, 0)
		}
		SCAN if json => Failure::new(INVALID_TOKEN, 0),
		SCAN => Failure::new(INVALID_TOKEN, 0),
		PUNCTUATOR => Failure::new(INVALID_TOKEN, 0),
		_ => Failure::NONE,
	}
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

pub(crate) fn keyword(heap: &Heap<'_>, token: Record, expected: &[u8]) -> bool {
	token.data[3] == 0 && matches_text(heap, token, expected)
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

pub(crate) fn start_json(source: Id) -> Record {
	let mut lexer = start(source, false);
	lexer.data[JSON_LEXER] = 1;
	lexer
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
	if state.data[JSON_LEXER] != 0
		&& !matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
	{
		return (0, false);
	}
	source_spacing(heap, state.edges[INPUT], state.data[OFFSET], byte)
}

pub(crate) fn source_spacing(
	heap: &Heap<'_>,
	cursor: Id,
	offset: u8,
	byte: u8,
) -> (u8, bool) {
	match byte {
		b' ' | b'\t' | 0x0b | 0x0c => return (1, false),
		b'\r' | b'\n' => return (1, true),
		0xc2 | 0xe1 | 0xe2 | 0xe3 | 0xef => {}
		_ => return (0, false),
	}
	let (_, id, offset) = read_source(heap, cursor, offset);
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

pub(crate) fn base_prefix(byte: u8) -> Option<u8> {
	match byte {
		b'b' | b'B' => Some(2),
		b'o' | b'O' => Some(8),
		b'x' | b'X' => Some(16),
		_ => None,
	}
}

pub(crate) fn radix_digit(byte: u8, radix: u8) -> Option<u8> {
	let digit = match byte {
		b'0'..=b'9' => byte - b'0',
		b'a'..=b'z' => byte - b'a' + 10,
		b'A'..=b'Z' => byte - b'A' + 10,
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
	integer_binary64(
		state.number(NUMBER),
		state.word(RADIX_BITS),
		state.data[RADIX_STICKY] != 0,
	)
}

pub(crate) fn integer_binary64(top: u64, bits: u32, sticky: bool) -> f64 {
	if bits <= 53 {
		return top as f64;
	}
	if bits > 1024 {
		return f64::INFINITY;
	}
	let mut exponent = u64::from(bits + 1022);
	let mut significand = top >> 1;
	if top & 1 != 0 && (significand & 1 != 0 || sticky) {
		significand += 1;
	}
	if significand == 1 << 53 {
		significand >>= 1;
		exponent += 1;
	}
	f64::from_bits((exponent << 52) | (significand & ((1 << 52) - 1)))
}

fn decimal_digit(state: &mut Record, digit: u8) {
	if state.data[DECIMAL_PHASE] == FRACTION {
		state.set_word(DECIMAL_FRACTION, state.word(DECIMAL_FRACTION) + 1);
	}
	if digit != b'0' && state.edges[DECIMAL_FIRST] == Id::NONE {
		state.edges[DECIMAL_FIRST] = state.edges[INPUT];
		state.data[DECIMAL_OFFSET] = state.data[OFFSET];
	}
	if state.edges[DECIMAL_FIRST] != Id::NONE {
		let significant = state.word(DECIMAL_SIGNIFICANT) + 1;
		state.set_word(DECIMAL_SIGNIFICANT, significant);
		if significant > DECIMAL_PREFIX && digit != b'0' {
			state.data[DECIMAL_FLAGS] |= STICKY_DECIMAL;
		}
	}
}

fn decimal_value(heap: &Heap<'_>, state: &Record) -> Option<f64> {
	let significant = state.word(DECIMAL_SIGNIFICANT);
	if significant == 0 {
		return Some(0.0);
	}
	let mut exponent = state.number(NUMBER) as i64;
	if state.data[DECIMAL_FLAGS] & NEGATIVE_EXPONENT != 0 {
		exponent = -exponent;
	}
	let exponent = exponent - i64::from(state.word(DECIMAL_FRACTION))
		+ i64::from(significant)
		- 1;
	if exponent > 308 {
		return Some(f64::INFINITY);
	}
	if exponent < -324 {
		return Some(0.0);
	}

	// A binary64 rounding midpoint has at most 768 significant decimal digits.
	let mut digits = [0; DECIMAL_PREFIX as usize + 8];
	let mut id = state.edges[DECIMAL_FIRST];
	let mut offset = state.data[DECIMAL_OFFSET];
	let mut size = 0;
	let limit = significant.min(DECIMAL_PREFIX) as usize;
	for _ in 0..2 * limit + 1 {
		if !valid_cursor(heap, id, offset) || id == Id::NONE {
			return None;
		}
		let (byte, next, next_offset) = read_source(heap, id, offset);
		id = next;
		offset = next_offset;
		if byte.is_ascii_digit() {
			digits[size] = byte;
			size += 1;
			if size == limit {
				break;
			}
		} else if !matches!(byte, b'.' | b'_') {
			return None;
		}
	}
	if size != limit {
		return None;
	}
	if state.data[DECIMAL_FLAGS] & STICKY_DECIMAL != 0 {
		digits[size] = b'1';
		size += 1;
	}
	let adjusted = exponent - (size as i64 - 1);
	digits[size] = b'e';
	digits[size + 1] = if adjusted < 0 { b'-' } else { b'+' };
	let mut magnitude = adjusted.unsigned_abs();
	let mut suffix = [b'0'; 4];
	let mut start = suffix.len();
	loop {
		start -= 1;
		suffix[start] = b'0' + (magnitude % 10) as u8;
		magnitude /= 10;
		if magnitude == 0 {
			break;
		}
	}
	digits[size + 2..size + 2 + suffix.len() - start]
		.copy_from_slice(&suffix[start..]);
	let length = size + 2 + suffix.len() - start;
	core::str::from_utf8(&digits[..length]).ok()?.parse().ok()
}

pub(crate) enum NumericStep {
	Running,
	Done(f64),
	Invalid,
}

fn decimal_step(
	heap: &Heap<'_>,
	state: &mut Record,
	input: Option<u8>,
) -> NumericStep {
	let phase = state.data[DECIMAL_PHASE];
	let flags = state.data[DECIMAL_FLAGS];
	let separator = flags & PENDING_SEPARATOR != 0;
	let literal = state.kind == Kind::Lexer;
	let json = literal && state.data[JSON_LEXER] != 0;
	let prefix = !literal && state.data[NUMERIC_PARSE] != 0;
	let integer = prefix && state.data[NUMERIC_PARSE] == PARSE_INT;
	match (phase, input) {
		(WHOLE, Some(ch))
			if !json
				&& !prefix
				&& flags & LEADING_ZERO != 0
				&& length(state) == 1
				&& let Some(radix) = base_prefix(ch) =>
		{
			state.data[MODE] = RADIX_INTEGER;
			state.data[WORD] = radix;
			state.data[RADIX_DIGIT] = 0;
		}
		(WHOLE | FRACTION, Some(ch @ b'0'..=b'9')) => {
			if literal && phase == WHOLE && flags & LEADING_ZERO != 0 {
				return NumericStep::Invalid;
			}
			if phase == WHOLE && ch == b'0' && length(state) == 0 {
				state.data[DECIMAL_FLAGS] |= LEADING_ZERO;
			}
			decimal_digit(state, ch);
			state.data[DECIMAL_FLAGS] =
				(state.data[DECIMAL_FLAGS] | LAST_DIGIT) & !PENDING_SEPARATOR;
			if !literal {
				state.data[DECIMAL_FLAGS] |= MANTISSA_DIGIT;
			}
		}
		(WHOLE, Some(b'.')) if !separator && !integer => {
			state.data[DECIMAL_PHASE] = FRACTION;
			state.data[DECIMAL_FLAGS] &= !LAST_DIGIT;
		}
		(WHOLE | FRACTION, Some(b'e' | b'E'))
			if !separator
				&& !integer
				&& (literal || flags & MANTISSA_DIGIT != 0)
				&& (!json || phase != FRACTION || flags & LAST_DIGIT != 0) =>
		{
			state.data[DECIMAL_PHASE] = EXPONENT_SIGN;
			state.data[DECIMAL_FLAGS] &= !LAST_DIGIT;
		}
		(EXPONENT_SIGN, Some(ch @ (b'+' | b'-'))) => {
			state.data[DECIMAL_PHASE] = EXPONENT_VALUE;
			if ch == b'-' {
				state.data[DECIMAL_FLAGS] |= NEGATIVE_EXPONENT;
			}
		}
		(EXPONENT_SIGN | EXPONENT_VALUE, Some(ch @ b'0'..=b'9')) => {
			state.data[DECIMAL_PHASE] = EXPONENT_VALUE;
			let value = state.number(NUMBER) * 10 + u64::from(ch - b'0');
			state.set_number(NUMBER, value.min(EXPONENT_LIMIT));
			state.data[DECIMAL_FLAGS] =
				(flags | LAST_DIGIT) & !PENDING_SEPARATOR;
		}
		(_, Some(b'_'))
			if literal
				&& !json
				&& flags & LAST_DIGIT != 0
				&& (phase != WHOLE || flags & LEADING_ZERO == 0) =>
		{
			state.data[DECIMAL_FLAGS] =
				(flags | PENDING_SEPARATOR) & !LAST_DIGIT;
		}
		(_, next) => {
			if separator
				|| (!literal && flags & MANTISSA_DIGIT == 0)
				|| json && phase == FRACTION && flags & LAST_DIGIT == 0
				|| (!prefix
					&& phase >= EXPONENT_SIGN
					&& flags & LAST_DIGIT == 0)
				|| !prefix
					&& next.is_some_and(|byte| {
						byte.is_ascii_digit()
							|| if literal && !json {
								identifier::starts(heap, state, byte)
							} else {
								byte.is_ascii_alphabetic()
									|| matches!(byte, b'$' | b'_')
							}
					}) {
				return NumericStep::Invalid;
			}
			return match decimal_value(heap, state) {
				Some(value) => NumericStep::Done(value),
				None => NumericStep::Invalid,
			};
		}
	}
	advance(heap, state);
	NumericStep::Running
}

pub(crate) fn start_numeric(
	heap: &mut Heap<'_>,
	text: Id,
) -> Result<Id, MemoryError> {
	start_numeric_parse(heap, text, 0, 0)
}

pub(crate) fn start_numeric_prefix(
	heap: &mut Heap<'_>,
	text: Id,
	radix: Option<i32>,
) -> Result<Id, MemoryError> {
	let (mode, radix) = match radix {
		None => (PARSE_FLOAT, 0),
		Some(radix) if (0..=36).contains(&radix) => (PARSE_INT, radix as u8),
		Some(_) => (PARSE_INT, 1),
	};
	start_numeric_parse(heap, text, mode, radix)
}

fn start_numeric_parse(
	heap: &mut Heap<'_>,
	text: Id,
	mode: u8,
	radix: u8,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::NumericString);
	state.edges[INPUT] = heap.read(text).edges[0];
	state.data[NUMERIC_PARSE] = mode;
	state.data[NUMERIC_RADIX] = radix;
	heap.allocate(state)
}

fn begin_integer(
	heap: &Heap<'_>,
	state: &mut Record,
	input: Option<u8>,
	mut radix: u8,
) {
	if matches!(radix, 0 | 16) && input == Some(b'0') {
		let (_, next, offset) =
			read_source(heap, state.edges[INPUT], state.data[OFFSET]);
		if next != Id::NONE
			&& matches!(read_source(heap, next, offset).0, b'x' | b'X')
		{
			radix = 16;
			advance(heap, state);
			advance(heap, state);
		}
	}
	if matches!(radix, 0 | 10) {
		begin(state, DECIMAL);
	} else {
		begin(state, RADIX_INTEGER);
		state.data[WORD] = radix;
	}
}

pub(crate) fn step_numeric(heap: &mut Heap<'_>, id: Id) -> NumericStep {
	let mut state = heap.read(id);
	let input = peek(heap, &state);
	let whitespace = input.map_or(0, |byte| spacing(heap, &state, byte).0);
	let parse = state.data[NUMERIC_PARSE];
	match state.data[MODE] {
		SCAN => match input {
			_ if whitespace != 0 && state.data[NUMERIC_SIGN] == 0 => {
				for _ in 0..whitespace {
					advance(heap, &mut state);
				}
			}
			Some(b'+' | b'-') if state.data[NUMERIC_SIGN] == 0 => {
				state.data[NUMERIC_SIGN] =
					if input == Some(b'-') { 2 } else { 1 };
				advance(heap, &mut state);
			}
			_ if parse == PARSE_INT => {
				let radix = state.data[NUMERIC_RADIX];
				if radix == 1 {
					return NumericStep::Invalid;
				}
				begin_integer(heap, &mut state, input, radix);
			}
			Some(b'0'..=b'9' | b'.') => begin(&mut state, DECIMAL),
			Some(b'I') => begin(&mut state, NUMERIC_INFINITY),
			None if parse == 0 && state.data[NUMERIC_SIGN] == 0 => {
				return NumericStep::Done(0.0);
			}
			_ => return NumericStep::Invalid,
		},
		DECIMAL => match decimal_step(heap, &mut state, input) {
			NumericStep::Running => {
				if state.data[MODE] == RADIX_INTEGER
					&& state.data[NUMERIC_SIGN] != 0
				{
					return NumericStep::Invalid;
				}
			}
			NumericStep::Done(value) => {
				return finish_numeric(heap, id, state, value);
			}
			NumericStep::Invalid => return NumericStep::Invalid,
		},
		RADIX_INTEGER => {
			let radix = state.data[WORD];
			if let Some(digit) = input.and_then(|byte| radix_digit(byte, radix))
			{
				if radix.is_power_of_two() {
					push_radix_digit(&mut state, digit);
				} else {
					let value = f64::from_bits(state.number(NUMBER));
					state.set_number(
						NUMBER,
						(value * f64::from(radix) + f64::from(digit)).to_bits(),
					);
					state.data[RADIX_DIGIT] = 1;
				}
				advance(heap, &mut state);
			} else if state.data[RADIX_DIGIT] == 0 {
				return NumericStep::Invalid;
			} else {
				let value = if radix.is_power_of_two() {
					radix_value(&state)
				} else {
					f64::from_bits(state.number(NUMBER))
				};
				return finish_numeric(heap, id, state, value);
			}
		}
		NUMERIC_INFINITY => {
			let index = state.data[WORD] as usize;
			if input != Some(INFINITY_TEXT[index]) {
				return NumericStep::Invalid;
			}
			advance(heap, &mut state);
			if index + 1 == INFINITY_TEXT.len() {
				return finish_numeric(heap, id, state, f64::INFINITY);
			} else {
				state.data[WORD] += 1;
			}
		}
		NUMERIC_TRAILING => {
			if input.is_none() {
				return NumericStep::Done(f64::from_bits(state.number(NUMBER)));
			}
			if whitespace == 0 {
				return NumericStep::Invalid;
			}
			for _ in 0..whitespace {
				advance(heap, &mut state);
			}
		}
		_ => unreachable!(),
	}
	heap.write(id, state);
	NumericStep::Running
}

fn finish_numeric(
	heap: &mut Heap<'_>,
	id: Id,
	mut state: Record,
	magnitude: f64,
) -> NumericStep {
	let value = if state.data[NUMERIC_SIGN] == 2 {
		-magnitude
	} else {
		magnitude
	};
	if state.data[NUMERIC_PARSE] != 0 {
		return NumericStep::Done(value);
	}
	state.data[MODE] = NUMERIC_TRAILING;
	state.set_number(NUMBER, value.to_bits());
	state.edges[DECIMAL_FIRST] = Id::NONE;
	state.edges[START] = Id::NONE;
	heap.write(id, state);
	NumericStep::Running
}

fn active_delimiter(last: Id, token: Option<Record>) -> Id {
	token.map_or(Id::NONE, |token| {
		if Token::decode(token.data[0]).unwrap().opens_delimiter() {
			last
		} else {
			token.edges[ACTIVE_DELIMITER]
		}
	})
}

fn finish_token(
	heap: &mut Heap<'_>,
	state: &mut Record,
	token: Token,
) -> Result<(), MemoryError> {
	let last_id = state.edges[LAST];
	let last = heap.get(last_id);
	let opening = active_delimiter(last_id, last);
	let matched = heap
		.get(opening)
		.filter(|open| Token::decode(open.data[0]).unwrap().closed_by(token));
	let enclosing =
		matched.map_or(opening, |open| open.edges[ENCLOSING_DELIMITER]);
	let mut record = Record::new(Kind::Token);
	let name = identifier::token_name(heap, state);
	record.edges[1] = name.map_or(state.edges[START], |(name, _)| name.cursor);
	if token.opens_delimiter() {
		record.edges[ENCLOSING_DELIMITER] = enclosing;
	} else if token != Token::End {
		record.edges[ACTIVE_DELIMITER] = enclosing;
	}
	record.data[0] = token as u8;
	record.data[1] = state.data[LINE_BREAK];
	record.data[2] =
		name.map_or(state.data[START_OFFSET], |(name, _)| name.offset);
	record.data[3] = u8::from(name.is_some_and(|(_, escaped)| escaped));
	record.set_word(4, state.word(TOKEN_POSITION));
	record.set_word(8, name.map_or(length(state), |(name, _)| name.length));
	record.set_number(16, state.number(NUMBER));
	if state.data[JSON_LEXER] == 0 {
		regexp::mark_context(heap, &mut record, token, last, matched);
	}
	if token == Token::RegExp {
		regexp::finish(&mut record, state);
	}
	let id = heap.allocate(record)?;
	if let Some(mut last) = last {
		last.edges[0] = id;
		last.edges[ACTIVE_DELIMITER] = Id::NONE;
		heap.write(last_id, last);
	} else {
		state.edges[FIRST] = id;
	}
	if matched.is_some() {
		let mut open = heap.read(opening);
		open.edges[MATCHING_DELIMITER] = id;
		open.edges[ENCLOSING_DELIMITER] = Id::NONE;
		heap.write(opening, open);
	}
	state.edges[LAST] = id;
	state.data[MODE] = SCAN;
	state.data[LINE_BREAK] = 0;
	state.data[TEMPLATE_CONTINUATION] = 0;
	state.data[PRIVATE_IDENTIFIER] = 0;
	state.edges[START] = Id::NONE;
	state.edges[DECIMAL_FIRST] = Id::NONE;
	Ok(())
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<LexStep, MemoryError> {
	let mut state = heap.read(id);
	let input = peek(heap, &state);
	let json = state.data[JSON_LEXER] != 0;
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
			b'#' if !json => {
				begin(&mut state, IDENTIFIER);
				advance(heap, &mut state);
				if state.word(TOKEN_POSITION) == 0
					&& state.data[HASHBANG] != 0
					&& peek(heap, &state) == Some(b'!')
				{
					advance(heap, &mut state);
					state.data[MODE] = LINE_COMMENT;
				} else {
					state.data[PRIVATE_IDENTIFIER] = 1;
				}
			}
			b'0'..=b'9' => begin(&mut state, DECIMAL),
			b'.' if !json && {
				let (_, next, offset) =
					read_source(heap, state.edges[INPUT], state.data[OFFSET]);
				next != Id::NONE
					&& read_source(heap, next, offset).0.is_ascii_digit()
			} =>
			{
				begin(&mut state, DECIMAL);
				state.data[DECIMAL_PHASE] = FRACTION;
				advance(heap, &mut state);
			}
			b'.' if !json => {
				begin(&mut state, SCAN);
				advance(heap, &mut state);
				let mut lookahead = state;
				let ellipsis = if peek(heap, &lookahead) == Some(b'.') {
					advance(heap, &mut lookahead);
					peek(heap, &lookahead) == Some(b'.')
				} else {
					false
				};
				let token = if ellipsis {
					advance(heap, &mut lookahead);
					state = lookahead;
					Token::Ellipsis
				} else {
					Token::Dot
				};
				finish_token(heap, &mut state, token)?;
			}
			b'/' | b'\'' if json => {
				return Ok(LexStep::Syntax(state.word(POSITION)));
			}
			_ if !json && identifier::starts(heap, &state, ch) => {
				begin(&mut state, IDENTIFIER)
			}
			b'f' | b'n' | b't' if json => begin(&mut state, IDENTIFIER),
			b'/' | b'*' | b'<' | b'>' | b'=' | b'!' | b'&' | b'|' | b'?'
			| b'+' | b'-' | b'%' | b'^' => {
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
			b'`' if !json => {
				begin(&mut state, TEMPLATE);
				advance(heap, &mut state);
			}
			b'}' if !json
				&& heap
					.get(active_delimiter(
						state.edges[LAST],
						heap.get(state.edges[LAST]),
					))
					.is_some_and(|open| {
						Token::decode(open.data[0])
							.unwrap()
							.template_substitution()
					}) =>
			{
				begin(&mut state, TEMPLATE);
				state.data[TEMPLATE_CONTINUATION] = 1;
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
					b'~' => Token::BitNot,
					_ => {
						return Ok(LexStep::Syntax(state.word(POSITION)));
					}
				};
				begin(&mut state, SCAN);
				advance(heap, &mut state);
				finish_token(heap, &mut state, token)?;
			}
		},
		(IDENTIFIER | COPY_PREFIX..=ESCAPE_BRACED, _) => {
			if let result @ LexStep::Syntax(_) =
				identifier::step(heap, &mut state, input, json)?
			{
				return Ok(result);
			}
		}
		(mode @ (DECIMAL | RADIX_INTEGER), Some(b'n'))
			if !json
				&& (mode == DECIMAL
					&& state.data[DECIMAL_PHASE] == WHOLE
					&& state.data[DECIMAL_FLAGS] & LAST_DIGIT != 0
					|| mode == RADIX_INTEGER
						&& state.data[RADIX_DIGIT] != 0
						&& state.data[RADIX_SEPARATOR] == 0) =>
		{
			advance(heap, &mut state);
			if peek(heap, &state).is_some_and(|byte| {
				byte.is_ascii_digit() || identifier::starts(heap, &state, byte)
			}) {
				return Ok(LexStep::Syntax(state.word(TOKEN_POSITION)));
			}
			finish_token(heap, &mut state, Token::BigInt)?;
		}
		(DECIMAL, _) => match decimal_step(heap, &mut state, input) {
			NumericStep::Running => {}
			NumericStep::Done(value) => {
				state.set_number(NUMBER, value.to_bits());
				finish_token(heap, &mut state, Token::Number)?;
			}
			NumericStep::Invalid => {
				return Ok(LexStep::Syntax(state.word(TOKEN_POSITION)));
			}
		},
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
					byte.is_ascii_digit()
						|| identifier::starts(heap, &state, byte)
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
			if first == b'/'
				&& !matches!(input, Some(b'/' | b'*'))
				&& regexp::allowed(heap, &state)
			{
				state.data[MODE] = regexp::BODY;
				heap.write(id, state);
				return Ok(LexStep::Running);
			}
			if input == Some(b'=')
				&& let Some(token) = Token::compound_assignment(first, size)
			{
				advance(heap, &mut state);
				finish_token(heap, &mut state, token)?;
				heap.write(id, state);
				return Ok(LexStep::Running);
			}
			match (first, size, input) {
				(b'?', 1, Some(b'.')) => {
					let mut lookahead = state;
					advance(heap, &mut lookahead);
					let token = if peek(heap, &lookahead)
						.is_some_and(|byte| byte.is_ascii_digit())
					{
						Token::Question
					} else {
						state = lookahead;
						Token::OptionalChain
					};
					finish_token(heap, &mut state, token)?;
				}
				(b'/', _, Some(b'/')) => {
					advance(heap, &mut state);
					state.data[MODE] = LINE_COMMENT;
				}
				(b'/', _, Some(b'*')) => {
					advance(heap, &mut state);
					state.data[MODE] = BLOCK_COMMENT;
				}
				(b'*', 1, Some(b'*'))
				| (b'&', 1, Some(b'&'))
				| (b'|', 1, Some(b'|'))
				| (b'?', 1, Some(b'?')) => advance(heap, &mut state),
				(b'=', 1, Some(b'>')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::Arrow)?;
				}
				(b'=' | b'!', 1 | 2, Some(b'=')) => advance(heap, &mut state),
				(b'+', _, Some(b'+')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::Increment)?;
				}
				(b'-', _, Some(b'-')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::Decrement)?;
				}
				(b'<', 1, Some(b'<')) | (b'>', 1 | 2, Some(b'>')) => {
					advance(heap, &mut state);
				}
				(b'<', 1, Some(b'=')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::LessEqual)?;
				}
				(b'>', 1, Some(b'=')) => {
					advance(heap, &mut state);
					finish_token(heap, &mut state, Token::GreaterEqual)?;
				}
				_ => {
					let token = match (first, size) {
						(b'/', _) => Token::Divide,
						(b'*', 1) => Token::Multiply,
						(b'*', 2) => Token::Exponent,
						(b'%', 1) => Token::Remainder,
						(b'<', 1) => Token::Less,
						(b'>', 1) => Token::Greater,
						(b'<', 2) => Token::LeftShift,
						(b'>', 2) => Token::RightShift,
						(b'>', 3) => Token::UnsignedRightShift,
						(b'&', 1) => Token::BitAnd,
						(b'&', 2) => Token::LogicalAnd,
						(b'|', 1) => Token::BitOr,
						(b'|', 2) => Token::LogicalOr,
						(b'^', 1) => Token::BitXor,
						(b'+', _) => Token::Plus,
						(b'-', _) => Token::Minus,
						(b'=', 1) => Token::Assign,
						(b'!', 1) => Token::Not,
						(b'?', 1) => Token::Question,
						(b'?', 2) => Token::Coalesce,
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
			if !matches!(ch, b'\r' | b'\n') && (!json || ch >= 0x20) =>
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
		(TEMPLATE, Some(byte)) => {
			advance(heap, &mut state);
			let continuation = state.data[TEMPLATE_CONTINUATION] != 0;
			match byte {
				b'`' => finish_token(
					heap,
					&mut state,
					if continuation {
						Token::TemplateTail
					} else {
						Token::TemplateLiteral
					},
				)?,
				b'$' if peek(heap, &state) == Some(b'{') => {
					advance(heap, &mut state);
					finish_token(
						heap,
						&mut state,
						if continuation {
							Token::TemplateMiddle
						} else {
							Token::TemplateHead
						},
					)?;
				}
				b'\\' => state.data[MODE] = TEMPLATE_ESCAPE,
				_ => {}
			}
		}
		(TEMPLATE_ESCAPE, Some(_)) => {
			advance(heap, &mut state);
			state.data[MODE] = TEMPLATE;
		}
		(regexp::BODY..=regexp::FLAGS, _) => {
			let result = regexp::step(heap, &mut state, input)?;
			heap.write(id, state);
			return Ok(result);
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
		Kind::Lexer | Kind::NumericString => {
			let literal = record.kind == Kind::Lexer;
			let mode = record.data[MODE];
			let parse = if literal {
				0
			} else {
				record.data[NUMERIC_PARSE]
			};
			(if literal {
				(mode <= RADIX_INTEGER
					|| matches!(
						mode,
						TEMPLATE | TEMPLATE_ESCAPE | COPY_PREFIX..=ESCAPE_BRACED
							| regexp::BODY..=regexp::FLAGS
					) && record.data[JSON_LEXER] == 0)
					&& (!matches!(
						mode,
						IDENTIFIER | COPY_PREFIX..=ESCAPE_BRACED
					) || identifier::valid(heap, record))
					&& record.data[HASHBANG] <= 1
					&& record.data[JSON_LEXER] <= 1
					&& record.data[TEMPLATE_CONTINUATION]
						<= u8::from(matches!(mode, TEMPLATE | TEMPLATE_ESCAPE))
					&& record.data[PRIVATE_IDENTIFIER]
						<= u8::from(
							record.data[JSON_LEXER] == 0
								&& matches!(
									mode,
									IDENTIFIER | COPY_PREFIX..=ESCAPE_BRACED
								),
						)
					&& optional(record.edges[FIRST], Kind::Token)
					&& optional(record.edges[LAST], Kind::Token)
					&& (!matches!(mode, regexp::BODY..=regexp::FLAGS)
						|| regexp::valid_lexer(heap, record))
			} else {
				matches!(
					mode,
					SCAN | DECIMAL
						| RADIX_INTEGER
						| NUMERIC_INFINITY
						| NUMERIC_TRAILING
				) && record.data[NUMERIC_SIGN] <= 2
					&& parse <= PARSE_INT
					&& (if parse == PARSE_INT {
						record.data[NUMERIC_RADIX] <= 36
					} else {
						record.data[NUMERIC_RADIX] == 0
					})
					&& (parse != PARSE_INT || mode != NUMERIC_INFINITY)
					&& (parse == 0 || mode != NUMERIC_TRAILING)
					&& (mode != NUMERIC_INFINITY
						|| (record.data[WORD] as usize) < INFINITY_TEXT.len())
					&& record.edges[FIRST] == Id::NONE
					&& record.edges[LAST] == Id::NONE
			}) && record.word(TOKEN_POSITION) <= record.word(POSITION)
				&& (mode != DECIMAL
					|| (record.data[DECIMAL_PHASE] <= EXPONENT_VALUE
						&& record.data[DECIMAL_FLAGS]
							< if literal { 32 } else { 64 }
						&& record.number(NUMBER) <= EXPONENT_LIMIT
						&& record.word(DECIMAL_SIGNIFICANT) <= length(&record)
						&& record.word(DECIMAL_FRACTION) <= length(&record)
						&& (record.word(DECIMAL_SIGNIFICANT) == 0)
							== (record.edges[DECIMAL_FIRST] == Id::NONE)
						&& cursor(
							record.edges[DECIMAL_FIRST],
							record.data[DECIMAL_OFFSET],
						)))
				&& (mode != RADIX_INTEGER
					|| ((if parse == PARSE_INT {
						(2..=36).contains(&record.data[WORD])
					} else {
						matches!(record.data[WORD], 2 | 8 | 16)
					}) && record.data[RADIX_DIGIT] <= 1
						&& record.data[RADIX_SEPARATOR] <= 1
						&& record.data[RADIX_STICKY] <= 1
						&& record.word(RADIX_BITS) <= 1025))
				&& cursor(record.edges[INPUT], record.data[OFFSET])
				&& (record.edges[START] == Id::NONE
					|| cursor(record.edges[START], record.data[START_OFFSET]))
		}
		Kind::Token => {
			let token = Token::decode(record.data[0]);
			let length_valid = match token {
				Some(Token::End) => {
					record.word(8) == 0 && record.edges[1] == Id::NONE
				}
				Some(Token::BigInt) => record.word(8) >= 2,
				Some(Token::RegExp) => regexp::valid_token(heap, record),
				Some(Token::PrivateName) => {
					record.word(8) >= 2
						&& record.edges[1] != Id::NONE
						&& cursor(record.edges[1], record.data[2])
						&& read_source(heap, record.edges[1], record.data[2]).0
							== b'#'
				}
				Some(
					Token::String
					| Token::TemplateLiteral
					| Token::TemplateTail,
				) => record.word(8) >= 2,
				Some(Token::TemplateHead | Token::TemplateMiddle) => {
					record.word(8) >= 3
				}
				Some(Token::QuotedModuleName) => {
					record.edges[0] == Id::NONE && record.edges[1] != Id::NONE
				}
				Some(_) => record.word(8) != 0,
				None => false,
			};
			let opening = |id| {
				id == Id::NONE
					|| heap.get(id).is_some_and(|open| {
						open.kind == Kind::Token
							&& Token::decode(open.data[0])
								.is_some_and(Token::opens_delimiter)
					})
			};
			let matching = record.edges[MATCHING_DELIMITER];
			length_valid
				&& regexp::nominal_context(record)
				&& match token {
					Some(Token::Name | Token::PrivateName) => {
						record.data[3] <= 1
					}
					Some(Token::EscapedReserved) => record.data[3] == 1,
					_ => record.data[3] == 0,
				}
				&& optional(record.edges[0], Kind::Token)
				&& if let Some(opener) =
					token.filter(|token| token.opens_delimiter())
				{
					record.edges[ACTIVE_DELIMITER] == Id::NONE
						&& if matching == Id::NONE {
							opening(record.edges[ENCLOSING_DELIMITER])
						} else {
							record.edges[ENCLOSING_DELIMITER] == Id::NONE
								&& heap.get(matching).is_some_and(|close| {
									close.kind == Kind::Token
										&& Token::decode(close.data[0])
											.is_some_and(|close| {
												opener.closed_by(close)
											})
								})
						}
				} else {
					let active = record.edges[ACTIVE_DELIMITER];
					(matching == Id::NONE || token == Some(Token::RegExp))
						&& record.edges[ENCLOSING_DELIMITER] == Id::NONE
						&& (active == Id::NONE
							|| record.edges[0] == Id::NONE && opening(active))
				}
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
