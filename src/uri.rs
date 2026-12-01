use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, syntax, text};

const INPUT: usize = 0;
const OUTPUT: usize = 1;
const MODE: usize = 0;
const OFFSET: usize = 1;

const RESERVED: &[u8] = b";/?:@&=+$,#";
const UNESCAPED: &[u8] = b"-_.!~*'()";
const HEX: &[u8; 16] = b"0123456789ABCDEF";

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Mode {
	Encode,
	EncodeComponent,
	Decode,
	DecodeComponent,
}

impl Mode {
	fn decode(mode: u8) -> Option<Self> {
		Some(match mode {
			0 => Self::Encode,
			1 => Self::EncodeComponent,
			2 => Self::Decode,
			3 => Self::DecodeComponent,
			_ => return None,
		})
	}
}

struct Cursor {
	chunk: Id,
	offset: u8,
}

impl Cursor {
	fn byte(&mut self, heap: &Heap<'_>) -> Option<u8> {
		if self.chunk == Id::NONE {
			return None;
		}
		let (byte, chunk, offset) =
			syntax::read_source(heap, self.chunk, self.offset);
		self.chunk = chunk;
		self.offset = offset;
		Some(byte)
	}

	fn unit(&mut self, heap: &Heap<'_>) -> Option<u16> {
		let first = self.byte(heap)?;
		let (mut value, count) = match first {
			0..=0x7f => return Some(u16::from(first)),
			0xc2..=0xdf => (u16::from(first & 0x1f), 1),
			0xe0..=0xef => (u16::from(first & 0xf), 2),
			_ => return None,
		};
		for _ in 0..count {
			let next = self.byte(heap)?;
			if next & 0xc0 != 0x80 {
				return None;
			}
			value = (value << 6) | u16::from(next & 0x3f);
		}
		(count == 1 || value >= 0x800).then_some(value)
	}
}

enum Output {
	Point(u32),
	Escape([u8; 3]),
	Encoded { bytes: [u8; 12], length: usize },
}

fn encode(
	heap: &Heap<'_>,
	cursor: &mut Cursor,
	component: bool,
) -> Option<Output> {
	let unit = cursor.unit(heap)?;
	if let Ok(byte) = u8::try_from(unit)
		&& (byte.is_ascii_alphanumeric()
			|| UNESCAPED.contains(&byte)
			|| !component && RESERVED.contains(&byte))
	{
		return Some(Output::Point(u32::from(unit)));
	}
	let point = if (0xd800..=0xdbff).contains(&unit) {
		let low = cursor.unit(heap)?;
		if !(0xdc00..=0xdfff).contains(&low) {
			return None;
		}
		0x10000 + (u32::from(unit - 0xd800) << 10) + u32::from(low - 0xdc00)
	} else {
		u32::from(unit)
	};
	let mut utf8 = [0; 4];
	let utf8 = char::from_u32(point)?.encode_utf8(&mut utf8);
	let mut bytes = [0; 12];
	for (index, byte) in utf8.bytes().enumerate() {
		bytes[3 * index..3 * index + 3].copy_from_slice(&[
			b'%',
			HEX[usize::from(byte >> 4)],
			HEX[usize::from(byte & 15)],
		]);
	}
	Some(Output::Encoded {
		bytes,
		length: utf8.len() * 3,
	})
}

fn hex_digit(byte: u8) -> Option<u8> {
	Some(match byte {
		b'0'..=b'9' => byte - b'0',
		b'A'..=b'F' => byte - b'A' + 10,
		b'a'..=b'f' => byte - b'a' + 10,
		_ => return None,
	})
}

fn decode_escape(
	heap: &Heap<'_>,
	cursor: &mut Cursor,
) -> Option<(u8, [u8; 3])> {
	let high = cursor.byte(heap)?;
	let low = cursor.byte(heap)?;
	Some(((hex_digit(high)? << 4) | hex_digit(low)?, [b'%', high, low]))
}

fn decode(
	heap: &Heap<'_>,
	cursor: &mut Cursor,
	component: bool,
) -> Option<Output> {
	let unit = cursor.unit(heap)?;
	if unit != u16::from(b'%') {
		return Some(Output::Point(u32::from(unit)));
	}
	let (first, escape) = decode_escape(heap, cursor)?;
	if first.is_ascii() {
		return Some(if !component && RESERVED.contains(&first) {
			Output::Escape(escape)
		} else {
			Output::Point(u32::from(first))
		});
	}
	let length = first.leading_ones() as usize;
	if !(2..=4).contains(&length) {
		return None;
	}
	let mut bytes = [first, 0, 0, 0];
	for byte in &mut bytes[1..length] {
		if cursor.byte(heap)? != b'%' {
			return None;
		}
		*byte = decode_escape(heap, cursor)?.0;
	}
	let point = core::str::from_utf8(&bytes[..length])
		.ok()?
		.chars()
		.next()?;
	Some(Output::Point(u32::from(point)))
}

pub(crate) enum Step {
	Pending,
	Done(Record),
	Invalid,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	text: Id,
	mode: Mode,
) -> Result<Id, MemoryError> {
	heap.require(3)?;
	let mut state = Record::new(Kind::UriConversion);
	state.data[MODE] = mode as u8;
	state.edges[INPUT] = heap.read(text).edges[0];
	state.edges[OUTPUT] = text::start_output(heap)?;
	heap.allocate(state)
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> Result<Step, MemoryError> {
	let mut state = heap.read(id);
	let writer = state.edges[OUTPUT];
	let mut cursor = Cursor {
		chunk: state.edges[INPUT],
		offset: state.data[OFFSET],
	};
	if cursor.chunk == Id::NONE {
		return Ok(Step::Done(text::output(heap, writer)));
	}
	let output = match Mode::decode(state.data[MODE]).unwrap() {
		Mode::Encode => encode(heap, &mut cursor, false),
		Mode::EncodeComponent => encode(heap, &mut cursor, true),
		Mode::Decode => decode(heap, &mut cursor, false),
		Mode::DecodeComponent => decode(heap, &mut cursor, true),
	};
	match output {
		Some(Output::Point(point)) => text::write_point(heap, writer, point)?,
		Some(Output::Escape(escape)) => {
			text::write_ascii(heap, writer, &escape)?
		}
		Some(Output::Encoded { bytes, length }) => {
			text::write_ascii(heap, writer, &bytes[..length])?
		}
		None => return Ok(Step::Invalid),
	}
	state.edges[INPUT] = cursor.chunk;
	state.data[OFFSET] = cursor.offset;
	heap.write(id, state);
	Ok(Step::Pending)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	Mode::decode(state.data[MODE]).is_some()
		&& syntax::valid_cursor(heap, state.edges[INPUT], state.data[OFFSET])
		&& heap
			.get(state.edges[OUTPUT])
			.is_some_and(|writer| writer.kind == Kind::TextBuilder)
		&& state.edges[2..].iter().all(|&edge| edge == Id::NONE)
}

#[cfg(all(test, feature = "std"))]
mod tests {
	use super::*;
	use std::hint::black_box;
	use std::time::Instant;

	#[test]
	#[ignore = "release-mode atomic work calibration"]
	fn calibrate_uri_steps() {
		const COUNT: usize = 8192;
		let mut bytes = vec![0; 1024 * 1024];
		for (name, mode) in [("encode", Mode::Encode), ("decode", Mode::Decode)]
		{
			let mut heap = Heap::new(&mut bytes).unwrap();
			let input = text::start_output(&mut heap).unwrap();
			for _ in 0..COUNT {
				if matches!(mode, Mode::Encode) {
					text::write_point(&mut heap, input, 0x1f4a9).unwrap();
				} else {
					text::write_ascii(&mut heap, input, b"%F0%9F%92%A9")
						.unwrap();
				}
			}
			let source = text::output(&heap, input).edges[1];
			let conversion = start(&mut heap, source, mode).unwrap();
			let mut times = Vec::with_capacity(COUNT);
			for _ in 0..COUNT {
				let started = Instant::now();
				let step = black_box(step(&mut heap, conversion).unwrap());
				times.push(started.elapsed());
				assert!(matches!(step, Step::Pending));
			}
			assert!(matches!(
				step(&mut heap, conversion).unwrap(),
				Step::Done(_)
			));
			times.sort_unstable();
			eprintln!(
				"{name}: median {:?}, p99 {:?}",
				times[COUNT / 2],
				times[COUNT * 99 / 100]
			);
		}
	}
}
