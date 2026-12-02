use crate::MemoryError;
use crate::heap::{Heap, Id};
use crate::text;

const SYNTAX: &[u8] = b"^$\\.*+?()[]{}|/";
const PUNCTUATORS: &[u8] = b",-=<>#&!%:;@~'`\"";
const HEX: &[u8] = b"0123456789abcdef";

pub(super) fn whitespace(point: u32) -> bool {
	matches!(
		point,
		0x09..=0x0d | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a
			| 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
	)
}

pub(super) fn write(
	heap: &mut Heap<'_>,
	writer: Id,
	point: u32,
	first: bool,
) -> Result<(), MemoryError> {
	if let Ok(byte) = u8::try_from(point) {
		if SYNTAX.contains(&byte) {
			return text::write_ascii(heap, writer, &[b'\\', byte]);
		}
		let control = match byte {
			b'\t' => b't',
			b'\n' => b'n',
			0x0b => b'v',
			0x0c => b'f',
			b'\r' => b'r',
			_ => 0,
		};
		if control != 0 {
			return text::write_ascii(heap, writer, &[b'\\', control]);
		}
		if first && byte.is_ascii_alphanumeric()
			|| PUNCTUATORS.contains(&byte)
			|| whitespace(point)
		{
			return text::write_ascii(
				heap,
				writer,
				&[
					b'\\',
					b'x',
					HEX[usize::from(byte >> 4)],
					HEX[usize::from(byte & 15)],
				],
			);
		}
	} else if whitespace(point) || (0xd800..=0xdfff).contains(&point) {
		return text::write_ascii(
			heap,
			writer,
			&[
				b'\\',
				b'u',
				HEX[(point >> 12) as usize],
				HEX[((point >> 8) & 15) as usize],
				HEX[((point >> 4) & 15) as usize],
				HEX[(point & 15) as usize],
			],
		);
	}
	text::write_point(heap, writer, point)
}
