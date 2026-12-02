use super::{
	DECIMAL_FIRST, INPUT, LexStep, MODE, OFFSET, POSITION, PRIVATE_IDENTIFIER,
	START, START_OFFSET, TOKEN_POSITION, Token, WORD, WORD_BYTES, advance,
	finish_token, length, read_source,
};
use crate::heap::{Heap, Id, Kind, Record};
use crate::linking::Name;
use crate::{MemoryError, text};

const WRITER: usize = DECIMAL_FIRST;
const ESCAPED: usize = WORD;
const DIGITS: usize = WORD + 1;
const POINT: usize = WORD + 4;

pub(super) const SCAN: u8 = 1;
pub(super) const COPY_PREFIX: u8 = 17;
pub(super) const ESCAPE_U: u8 = 18;
pub(super) const ESCAPE_START: u8 = 19;
pub(super) const ESCAPE_FIXED: u8 = 20;
pub(super) const ESCAPE_BRACED: u8 = 21;

fn read_point(
	heap: &Heap<'_>,
	chunk: Id,
	offset: u8,
) -> Option<(u32, Id, u8, u32)> {
	if chunk == Id::NONE {
		return None;
	}
	let (first, mut chunk, mut offset) = read_source(heap, chunk, offset);
	let mut width = 1;
	let point = text::decode_point(first, || {
		if chunk == Id::NONE {
			return None;
		}
		let (byte, next, after) = read_source(heap, chunk, offset);
		chunk = next;
		offset = after;
		width += 1;
		Some(byte)
	})?;
	Some((point, chunk, offset, width))
}

fn character(heap: &Heap<'_>, state: &Record) -> Option<(char, u32)> {
	let (first, chunk, offset, width) =
		read_point(heap, state.edges[INPUT], state.data[OFFSET])?;
	let (point, width) = if (0xd800..=0xdbff).contains(&first) {
		let (second, _, _, size) = read_point(heap, chunk, offset)?;
		if !(0xdc00..=0xdfff).contains(&second) {
			return None;
		}
		(
			0x10000 + ((first - 0xd800) << 10) + second - 0xdc00,
			width + size,
		)
	} else {
		(first, width)
	};
	Some((char::from_u32(point)?, width))
}

pub(crate) fn accepts(character: char, first: bool) -> bool {
	matches!(character, '$' | '_')
		|| if first {
			unicode_id_start::is_id_start(character)
		} else {
			matches!(character, '\u{200c}' | '\u{200d}')
				|| unicode_id_start::is_id_continue(character)
		}
}

pub(super) fn starts(heap: &Heap<'_>, state: &Record, byte: u8) -> bool {
	match byte {
		b'\\' | b'$' | b'_' => true,
		0..=0x7f => byte.is_ascii_alphabetic(),
		_ => character(heap, state).is_some_and(|(ch, _)| accepts(ch, true)),
	}
}

pub(super) fn continue_width(
	heap: &Heap<'_>,
	state: &Record,
	byte: u8,
) -> Option<u32> {
	if byte.is_ascii() {
		(byte.is_ascii_alphanumeric() || matches!(byte, b'$' | b'_'))
			.then_some(1)
	} else {
		character(heap, state)
			.filter(|&(ch, _)| accepts(ch, false))
			.map(|(_, width)| width)
	}
}

fn name(heap: &Heap<'_>, state: &Record) -> Name {
	let writer = state.edges[WRITER];
	if writer == Id::NONE {
		Name {
			cursor: state.edges[START],
			offset: state.data[START_OFFSET],
			length: length(state),
		}
	} else {
		Name::from_text(heap, text::output(heap, writer)).unwrap()
	}
}

pub(super) fn token_name(
	heap: &Heap<'_>,
	state: &Record,
) -> Option<(Name, bool)> {
	(state.data[MODE] == SCAN)
		.then(|| (name(heap, state), state.data[ESCAPED] != 0))
}

fn finish(heap: &mut Heap<'_>, state: &mut Record) -> Result<(), MemoryError> {
	if state.data[PRIVATE_IDENTIFIER] != 0 {
		return finish_token(heap, state, Token::PrivateName);
	}
	let Name {
		mut cursor,
		mut offset,
		length,
	} = name(heap, state);
	let token = if length <= WORD_BYTES as u32 {
		let mut prefix = [0; WORD_BYTES];
		let bytes = &mut prefix[..length as usize];
		for byte in bytes.iter_mut() {
			(*byte, cursor, offset) = read_source(heap, cursor, offset);
		}
		match Token::identifier(bytes) {
			Token::Name => Token::Name,
			_ if state.data[ESCAPED] != 0 => Token::EscapedReserved,
			token => token,
		}
	} else {
		Token::Name
	};
	finish_token(heap, state, token)
}

fn start_copy(
	heap: &mut Heap<'_>,
	state: &mut Record,
) -> Result<(), MemoryError> {
	state.edges[WRITER] = text::copy_name(heap, name(heap, state))?;
	state.data[MODE] = COPY_PREFIX;
	Ok(())
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	state: &mut Record,
	input: Option<u8>,
	json: bool,
) -> Result<LexStep, MemoryError> {
	let mode = state.data[MODE];
	let writer = state.edges[WRITER];
	let invalid = LexStep::Syntax(state.word(TOKEN_POSITION));
	match mode {
		SCAN if !json && input == Some(b'\\') => {
			if writer == Id::NONE {
				start_copy(heap, state)?;
			} else {
				state.data[ESCAPED] = 1;
				state.data[MODE] = ESCAPE_U;
				advance(heap, state);
			}
		}
		SCAN => {
			let first = name(heap, state).length
				== u32::from(state.data[PRIVATE_IDENTIFIER]);
			let point = match input {
				Some(byte @ 0..=0x7f) => Some((char::from(byte), 1)),
				Some(_) if !json => character(heap, state),
				_ => None,
			}
			.filter(|&(ch, _)| accepts(ch, first));
			if let Some((ch, width)) = point {
				if width == 4 && writer == Id::NONE {
					start_copy(heap, state)?;
				} else {
					if writer != Id::NONE {
						text::write_point(heap, writer, u32::from(ch))?;
					}
					for _ in 0..width {
						advance(heap, state);
					}
				}
			} else if first {
				return Ok(invalid);
			} else {
				finish(heap, state)?;
			}
		}
		COPY_PREFIX => match text::step(heap, writer)? {
			text::Build::Running => {}
			text::Build::Done(_) => state.data[MODE] = SCAN,
			text::Build::Invalid => return Ok(invalid),
		},
		ESCAPE_U if input == Some(b'u') => {
			advance(heap, state);
			state.data[MODE] = ESCAPE_START;
			state.data[DIGITS] = 0;
			state.set_word(POINT, 0);
		}
		ESCAPE_START if input == Some(b'{') => {
			advance(heap, state);
			state.data[MODE] = ESCAPE_BRACED;
		}
		ESCAPE_BRACED if input == Some(b'}') && state.data[DIGITS] != 0 => {
			let point = state.word(POINT);
			if !write_escape(heap, state, point)? {
				return Ok(invalid);
			}
		}
		ESCAPE_START | ESCAPE_FIXED | ESCAPE_BRACED => {
			let Some(digit) =
				input.and_then(|byte| char::from(byte).to_digit(16))
			else {
				return Ok(invalid);
			};
			let point = (state.word(POINT) << 4) | digit;
			if point > 0x10ffff {
				return Ok(invalid);
			}
			if mode != ESCAPE_BRACED && state.data[DIGITS] == 3 {
				if !write_escape(heap, state, point)? {
					return Ok(invalid);
				}
			} else {
				advance(heap, state);
				state.set_word(POINT, point);
				if mode == ESCAPE_BRACED {
					state.data[DIGITS] = 1;
				} else {
					state.data[MODE] = ESCAPE_FIXED;
					state.data[DIGITS] += 1;
				}
			}
		}
		_ => return Ok(invalid),
	}
	Ok(LexStep::Running)
}

fn write_escape(
	heap: &mut Heap<'_>,
	state: &mut Record,
	point: u32,
) -> Result<bool, MemoryError> {
	let first =
		name(heap, state).length == u32::from(state.data[PRIVATE_IDENTIFIER]);
	if !char::from_u32(point).is_some_and(|ch| accepts(ch, first)) {
		return Ok(false);
	}
	text::write_point(heap, state.edges[WRITER], point)?;
	advance(heap, state);
	state.data[MODE] = SCAN;
	Ok(true)
}

pub(super) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let mode = state.data[MODE];
	let writer = state.edges[WRITER];
	state.edges[START] != Id::NONE
		&& state.word(TOKEN_POSITION) <= state.word(POSITION)
		&& state.data[ESCAPED] <= 1
		&& (mode == SCAN && writer == Id::NONE && state.data[ESCAPED] == 0
			|| heap
				.get(writer)
				.is_some_and(|entry| entry.kind == Kind::TextBuilder))
		&& match mode {
			ESCAPE_U | ESCAPE_START => state.data[ESCAPED] == 1,
			ESCAPE_FIXED | ESCAPE_BRACED => {
				let digits = state.data[DIGITS];
				let point = state.word(POINT);
				state.data[ESCAPED] == 1
					&& if mode == ESCAPE_FIXED {
						(1..=3).contains(&digits) && point < 1 << (4 * digits)
					} else {
						digits <= 1 && point <= 0x10ffff
					}
			}
			_ => true,
		}
}
