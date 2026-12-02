use super::{
	DECIMAL_FIRST, INPUT, LAST, LexStep, MODE, OFFSET, POSITION,
	TOKEN_POSITION, Token, WORD, advance, finish_token, has_span, identifier,
	keyword, length, read_source, spacing, valid_cursor,
};
use crate::MemoryError;
use crate::heap::{Heap, Id, Record};
use crate::linking::Name;

pub(super) const BODY: u8 = 22;
const CLASS: u8 = 23;
const ESCAPE: u8 = 24;
const CLASS_ESCAPE: u8 = 25;
pub(super) const FLAGS: u8 = 26;

const PATTERN_LENGTH: usize = WORD;
const FLAGS_OFFSET: usize = WORD + 4;
const TOKEN_CONTEXT: usize = 12;
const TOKEN_FLAGS_OFFSET: usize = 13;
const TOKEN_PATTERN_LENGTH: usize = 24;
const PROPERTY: u8 = 1;
const CONTROL: u8 = 2;
const DECLARATION_HEADER: u8 = 3;
const EXPRESSION_HEADER: u8 = 4;
const DECLARATION_BODY: u8 = 5;
const EXPRESSION_BODY: u8 = 6;
const BLOCK: u8 = 7;
const ASYNC_DECLARATION: u8 = 8;
const CLASS_DECLARATION: u8 = 9;
const CLASS_EXPRESSION: u8 = 10;

fn declaration_start(last: Option<Record>) -> bool {
	last.is_none_or(|last| match Token::decode(last.data[0]).unwrap() {
		Token::Semicolon
		| Token::Else
		| Token::Do
		| Token::Export
		| Token::Default => true,
		Token::LeftBrace => matches!(
			last.data[TOKEN_CONTEXT],
			BLOCK | DECLARATION_BODY | EXPRESSION_BODY
		),
		Token::RightBrace => matches!(
			last.data[TOKEN_CONTEXT],
			BLOCK | DECLARATION_BODY | CLASS_DECLARATION
		),
		Token::RightParen => last.data[TOKEN_CONTEXT] == CONTROL,
		_ => false,
	})
}

pub(super) fn mark_context(
	heap: &Heap<'_>,
	record: &mut Record,
	token: Token,
	last: Option<Record>,
	opening: Option<Record>,
) {
	let previous = last.and_then(|record| Token::decode(record.data[0]));
	let context = last.map_or(0, |record| record.data[TOKEN_CONTEXT]);
	record.data[TOKEN_CONTEXT] = match token {
		_ if token.identifier_name()
			&& matches!(previous, Some(Token::Dot | Token::OptionalChain)) =>
		{
			PROPERTY
		}
		Token::Function
			if declaration_start(last) || context == ASYNC_DECLARATION =>
		{
			DECLARATION_HEADER
		}
		Token::Function => EXPRESSION_HEADER,
		Token::Class if declaration_start(last) => CLASS_DECLARATION,
		Token::Class => CLASS_EXPRESSION,
		Token::Name | Token::Multiply
			if matches!(context, DECLARATION_HEADER | EXPRESSION_HEADER) =>
		{
			context
		}
		Token::Name | Token::Reserved
			if matches!(context, CLASS_DECLARATION | CLASS_EXPRESSION) =>
		{
			context
		}
		Token::Name
			if declaration_start(last) && keyword(heap, *record, b"async") =>
		{
			ASYNC_DECLARATION
		}
		Token::Await if previous == Some(Token::For) && context != PROPERTY => {
			CONTROL
		}
		Token::LeftParen
			if previous == Some(Token::Await) && context == CONTROL
				|| context != PROPERTY
					&& matches!(
						previous,
						Some(
							Token::If
								| Token::While
								| Token::For
								| Token::With
								| Token::Catch
								| Token::Switch
						)
					) =>
		{
			CONTROL
		}
		Token::LeftParen
			if matches!(context, DECLARATION_HEADER | EXPRESSION_HEADER) =>
		{
			context
		}
		Token::LeftBrace => match (previous, context) {
			(_, CLASS_DECLARATION | CLASS_EXPRESSION) => context,
			(Some(Token::RightParen), DECLARATION_HEADER) => DECLARATION_BODY,
			(Some(Token::RightParen), EXPRESSION_HEADER)
			| (Some(Token::Arrow), _) => EXPRESSION_BODY,
			(Some(Token::Try | Token::Finally | Token::Catch), _) => BLOCK,
			(Some(Token::Return | Token::Break | Token::Continue), _)
				if record.data[1] != 0 =>
			{
				BLOCK
			}
			_ if declaration_start(last) => BLOCK,
			_ => 0,
		},
		Token::RightParen | Token::RightBrace => {
			opening.map_or(0, |open| open.data[TOKEN_CONTEXT])
		}
		_ => 0,
	};
}

pub(super) fn allowed(heap: &Heap<'_>, state: &Record) -> bool {
	let Some(last) = heap.get(state.edges[LAST]) else {
		return true;
	};
	if last.data[TOKEN_CONTEXT] == PROPERTY {
		return false;
	}
	match Token::decode(last.data[0]).unwrap() {
		Token::RightParen => last.data[TOKEN_CONTEXT] == CONTROL,
		Token::RightBrace => matches!(
			last.data[TOKEN_CONTEXT],
			BLOCK | DECLARATION_BODY | CLASS_DECLARATION
		),
		Token::Name
		| Token::Number
		| Token::String
		| Token::BigInt
		| Token::PrivateName
		| Token::RegExp
		| Token::RightBracket
		| Token::True
		| Token::False
		| Token::Null
		| Token::This
		| Token::TemplateLiteral
		| Token::TemplateTail
		| Token::Increment
		| Token::Decrement
		| Token::Dot
		| Token::OptionalChain => false,
		_ => true,
	}
}

pub(super) fn nominal_context(record: Record) -> bool {
	record.data[TOKEN_CONTEXT] <= CLASS_EXPRESSION
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	state: &mut Record,
	byte: Option<u8>,
) -> Result<LexStep, MemoryError> {
	let mode = state.data[MODE];
	if mode == FLAGS {
		if let Some(width) =
			byte.and_then(|byte| identifier::continue_width(heap, state, byte))
		{
			for _ in 0..width {
				advance(heap, state);
			}
		} else {
			finish_token(heap, state, Token::RegExp)?;
		}
		return Ok(LexStep::Running);
	}
	let Some(byte) = byte.filter(|&byte| !spacing(heap, state, byte).1) else {
		return Ok(LexStep::Syntax(state.word(TOKEN_POSITION)));
	};
	match (mode, byte) {
		(BODY, b'/') => {
			state.set_word(PATTERN_LENGTH, length(state) - 1);
			advance(heap, state);
			state.edges[DECIMAL_FIRST] = state.edges[INPUT];
			state.data[FLAGS_OFFSET] = state.data[OFFSET];
			state.data[MODE] = FLAGS;
			return Ok(LexStep::Running);
		}
		(BODY, b'[') => state.data[MODE] = CLASS,
		(CLASS, b']') | (ESCAPE, _) => state.data[MODE] = BODY,
		(CLASS_ESCAPE, _) => state.data[MODE] = CLASS,
		(BODY, b'\\') => state.data[MODE] = ESCAPE,
		(CLASS, b'\\') => state.data[MODE] = CLASS_ESCAPE,
		_ => {}
	}
	advance(heap, state);
	Ok(LexStep::Running)
}

pub(super) fn finish(record: &mut Record, state: &Record) {
	record.edges[2] = state.edges[DECIMAL_FIRST];
	record.data[TOKEN_FLAGS_OFFSET] = state.data[FLAGS_OFFSET];
	record.set_word(TOKEN_PATTERN_LENGTH, state.word(PATTERN_LENGTH));
}

pub(crate) fn spans(heap: &Heap<'_>, token: Record) -> (Name, Name) {
	let (_, cursor, offset) = read_source(heap, token.edges[1], token.data[2]);
	let length = token.word(TOKEN_PATTERN_LENGTH);
	(
		Name {
			cursor,
			offset,
			length,
		},
		Name {
			cursor: token.edges[2],
			offset: token.data[TOKEN_FLAGS_OFFSET],
			length: token.word(8) - length - 2,
		},
	)
}

pub(super) fn valid_token(heap: &Heap<'_>, token: Record) -> bool {
	let length = token.word(8);
	let pattern = token.word(TOKEN_PATTERN_LENGTH);
	length
		.checked_sub(2)
		.is_some_and(|length| pattern <= length)
		&& valid_cursor(heap, token.edges[2], token.data[TOKEN_FLAGS_OFFSET])
		&& has_span(
			heap,
			token.edges[2],
			token.data[TOKEN_FLAGS_OFFSET],
			length - pattern - 2,
		)
}

pub(super) fn valid_lexer(heap: &Heap<'_>, state: Record) -> bool {
	let mode = state.data[MODE];
	if mode == FLAGS {
		state.word(TOKEN_POSITION) <= state.word(POSITION)
			&& valid_cursor(
				heap,
				state.edges[DECIMAL_FIRST],
				state.data[FLAGS_OFFSET],
			)
			&& length(&state)
				.checked_sub(2)
				.is_some_and(|length| state.word(PATTERN_LENGTH) <= length)
	} else {
		state.edges[DECIMAL_FIRST] == Id::NONE
	}
}
