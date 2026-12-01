use core::fmt::{self, Write};

use crate::heap::{Heap, Id};
use crate::{MemoryError, text};

use super::Format;

struct Buffer {
	bytes: [u8; 128],
	length: usize,
}

impl Buffer {
	fn new() -> Self {
		Self {
			bytes: [0; 128],
			length: 0,
		}
	}

	fn as_str(&self) -> &str {
		core::str::from_utf8(&self.bytes[..self.length]).unwrap()
	}
}

impl Write for Buffer {
	fn write_str(&mut self, string: &str) -> fmt::Result {
		let end = self.length + string.len();
		self.bytes
			.get_mut(self.length..end)
			.ok_or(fmt::Error)?
			.copy_from_slice(string.as_bytes());
		self.length = end;
		Ok(())
	}
}

pub(super) fn format(
	heap: &mut Heap<'_>,
	value: f64,
	format: Format,
) -> Result<Id, MemoryError> {
	let magnitude = value.abs();
	let mut output = Buffer::new();
	if value < 0.0 {
		output.write_char('-').unwrap();
	}
	let digits = match format {
		Format::Fixed(digits) => usize::from(digits),
		Format::Exponential(digits) => {
			let exponent = scientific(&mut output, magnitude, digits);
			write!(output, "e{exponent:+}").unwrap();
			return text::ascii(heap, output.as_str());
		}
		Format::Precision(digits) => {
			let exponent = scientific(&mut output, magnitude, Some(digits - 1));
			if exponent < -6 || exponent >= i32::from(digits) {
				write!(output, "e{exponent:+}").unwrap();
				return text::ascii(heap, output.as_str());
			}
			output.length = usize::from(value < 0.0);
			(i32::from(digits) - 1 - exponent) as usize
		}
		Format::Radix(_) => unreachable!(),
	};
	write!(output, "{magnitude:.digits$}").unwrap();
	if rounds_down(magnitude, digits as i32) {
		output.bytes[output.length - 1] += 1;
	}
	text::ascii(heap, output.as_str())
}

fn scientific(output: &mut Buffer, number: f64, digits: Option<u8>) -> i32 {
	if let Some(digits) = digits {
		let digits = usize::from(digits);
		write!(output, "{number:.digits$e}").unwrap();
	} else {
		write!(output, "{number:e}").unwrap();
	}
	let (mantissa, exponent) = output.as_str().split_once('e').unwrap();
	let exponent = exponent.parse::<i32>().unwrap();
	output.length = mantissa.len();
	if let Some(digits) = digits
		&& rounds_down(number, i32::from(digits) - exponent)
	{
		output.bytes[output.length - 1] += 1;
	}
	exponent
}

fn rounds_down(number: f64, scale: i32) -> bool {
	if number == 0.0 {
		return false;
	}
	let bits = number.to_bits();
	let exponent = (bits >> 52) as i32;
	let mut significant = bits & ((1 << 52) - 1);
	let binary_scale = if exponent == 0 {
		-1074
	} else {
		significant |= 1 << 52;
		exponent - 1075
	};
	let zeros = significant.trailing_zeros();
	if binary_scale + scale + zeros as i32 != -1 {
		return false;
	}
	significant >>= zeros;
	if scale < 0 {
		// The odd part must cancel every factor of five in the denominator.
		if -scale > 22 {
			return false;
		}
		let denominator = 5u64.pow(-scale as u32);
		if !significant.is_multiple_of(denominator) {
			return false;
		}
		significant /= denominator;
	}
	// Rust chooses the even digit at a midpoint. ECMAScript chooses the larger one.
	significant & 3 == 1
}
