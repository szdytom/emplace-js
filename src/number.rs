mod decimal;

use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::{MemoryError, Value, object};

const CONSTANTS: &[(&str, f64)] = &[
	("EPSILON", f64::EPSILON),
	("MAX_VALUE", f64::MAX),
	("MIN_VALUE", f64::from_bits(1)),
	("MAX_SAFE_INTEGER", 9_007_199_254_740_991.0),
	("MIN_SAFE_INTEGER", -9_007_199_254_740_991.0),
	("POSITIVE_INFINITY", f64::INFINITY),
	("NEGATIVE_INFINITY", f64::NEG_INFINITY),
	("NaN", f64::NAN),
];

const STATICS: &[(&str, Builtin)] = &[
	("isFinite", Builtin::NumberIsFinite),
	("isInteger", Builtin::NumberIsInteger),
	("isNaN", Builtin::NumberIsNaN),
	("isSafeInteger", Builtin::NumberIsSafeInteger),
	("parseFloat", Builtin::ParseFloat),
	("parseInt", Builtin::ParseInt),
];

const METHODS: &[(&str, Builtin)] = &[
	("valueOf", Builtin::NumberValueOf),
	("toString", Builtin::NumberToString),
	("toLocaleString", Builtin::NumberToLocaleString),
	("toFixed", Builtin::NumberToFixed),
	("toExponential", Builtin::NumberToExponential),
	("toPrecision", Builtin::NumberToPrecision),
];

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
const PROPERTIES: u32 =
	11 + 2 * (CONSTANTS.len() + STATICS.len() + METHODS.len()) as u32;

pub(crate) fn slots(heap: &Heap<'_>) -> u32 {
	if object::find_builtin(heap, Builtin::Number, 0) != Id::NONE {
		0
	} else {
		object::function_prototype_slots(heap)
			+ object::builtin_slots(heap)
			+ PROPERTIES
	}
}

pub(crate) fn constructor(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let existing = object::find_builtin(heap, Builtin::Number, 0);
	if existing != Id::NONE {
		return Ok(existing);
	}
	let function = object::function_prototype_intrinsic(heap)?;
	let parent = object::object_prototype(heap)?;
	heap.require(object::builtin_slots(heap) + PROPERTIES)?;
	let prototype =
		object::boxed_scalar(heap, Value::Number(0.0), Some(parent))?.edges[1];
	let constructor = object::allocate_builtin(
		heap,
		Builtin::Number,
		0,
		function,
		prototype,
	)?;
	object::define_constructor_properties(
		heap,
		constructor,
		prototype,
		"Number",
		1.0,
	)?;
	for &(name, value) in CONSTANTS {
		let mut operand = Record::new(Kind::Operand);
		Value::Number(value).encode(&mut operand);
		object::add_intrinsic_property(heap, constructor, name, operand, 0)?;
	}
	for (owner, methods) in [(constructor, STATICS), (prototype, METHODS)] {
		for &(name, method) in methods {
			object::add_intrinsic_property(
				heap,
				owner,
				name,
				intrinsic::callable_value(method),
				object::WRITABLE | object::CONFIGURABLE,
			)?;
		}
	}
	object::publish_builtin(heap, constructor)?;
	Ok(constructor)
}

pub(crate) fn prototype(heap: &mut Heap<'_>) -> Result<Id, MemoryError> {
	let constructor = constructor(heap)?;
	Ok(object::builtin_instance_prototype(heap, constructor))
}

pub(crate) fn primitive(value: Record) -> Option<f64> {
	if value.data[0] == intrinsic::PRIMITIVE
		&& let Some(Value::Number(number)) = Value::decode(&value)
	{
		Some(number)
	} else {
		None
	}
}

pub(crate) fn value(heap: &Heap<'_>, receiver: Record) -> Option<f64> {
	primitive(object::boxed_value(heap, receiver).unwrap_or(receiver))
}

pub(crate) enum Format {
	Radix(u8),
	Fixed(u8),
	Exponential(Option<u8>),
	Precision(u8),
}

pub(crate) fn format(
	heap: &mut Heap<'_>,
	number: f64,
	format: Format,
) -> Result<Id, MemoryError> {
	match format {
		Format::Radix(radix) => text(heap, number, radix),
		_ => decimal::format(heap, number, format),
	}
}

fn text(
	heap: &mut Heap<'_>,
	number: f64,
	radix: u8,
) -> Result<Id, MemoryError> {
	if radix == 10 || number == 0.0 || !number.is_finite() {
		let mut operand = Record::new(Kind::Operand);
		Value::Number(number).encode(&mut operand);
		return Ok(crate::text::primitive_text(heap, operand)?.unwrap());
	}
	const POINT: usize = 1025;
	let mut bytes = [b'0'; POINT + 1 + 1074];
	let magnitude = number.abs();
	let mut integer = libm::trunc(magnitude);
	let mut fraction = magnitude - integer;
	let mut end = POINT;
	if fraction != 0.0 && radix.is_power_of_two() {
		bytes[POINT] = b'.';
		end += 1 + binary_fraction(fraction, radix, &mut bytes[POINT + 1..]);
	} else if fraction != 0.0 {
		let base = f64::from(radix);
		let next = f64::from_bits(magnitude.to_bits() + 1);
		let mut tolerance = ((next - magnitude) * 0.5).max(f64::from_bits(1));
		bytes[POINT] = b'.';
		end += 1;
		while end < bytes.len() {
			fraction *= base;
			tolerance *= base;
			let digit = fraction as usize;
			fraction -= digit as f64;
			bytes[end] = DIGITS[digit];
			end += 1;
			if (fraction > 0.5 || fraction == 0.5 && digit & 1 != 0)
				&& fraction + tolerance >= 1.0
			{
				while end > POINT + 1
					&& bytes[end - 1] == DIGITS[radix as usize - 1]
				{
					end -= 1;
				}
				if end == POINT + 1 {
					integer += 1.0;
					end = POINT;
				} else {
					let digit = DIGITS
						.iter()
						.position(|&digit| digit == bytes[end - 1])
						.unwrap();
					bytes[end - 1] = DIGITS[digit + 1];
				}
				break;
			}
			if fraction < tolerance {
				break;
			}
		}
	}
	let mut start = integer_digits(integer, radix, &mut bytes[..POINT]);
	if integer > 9_007_199_254_740_991.0 {
		start = round_integer(integer, radix, &mut bytes[..POINT], start);
	}
	let start = if number.is_sign_negative() {
		bytes[start - 1] = b'-';
		start - 1
	} else {
		start
	};
	crate::text::ascii(heap, core::str::from_utf8(&bytes[start..end]).unwrap())
}

fn binary_fraction(fraction: f64, radix: u8, output: &mut [u8]) -> usize {
	let bits = fraction.to_bits();
	let exponent = (bits >> 52) as u32;
	let mut significant = bits & ((1 << 52) - 1);
	let denominator = if exponent == 0 {
		1074
	} else {
		significant |= 1 << 52;
		1075 - exponent
	};
	let zeros = significant.trailing_zeros();
	let denominator = denominator - zeros;
	let width = radix.trailing_zeros();
	let digits = denominator.div_ceil(width);
	significant >>= zeros;
	significant <<= digits * width - denominator;
	for digit in output[..digits as usize].iter_mut().rev() {
		*digit = DIGITS[(significant & u64::from(radix - 1)) as usize];
		significant >>= width;
		if significant == 0 {
			break;
		}
	}
	digits as usize
}

fn integer_digits(integer: f64, radix: u8, output: &mut [u8]) -> usize {
	let mut offset = output.len();
	if integer < 1.0 {
		return offset - 1;
	}
	let bits = integer.to_bits();
	let shift = ((bits >> 52) as i32 - 1023) - 52;
	let significant = (bits & ((1 << 52) - 1)) | 1 << 52;
	let mut words = [0; 32];
	let word = (shift.max(0) / 32) as usize;
	let positioned = if shift < 0 {
		u128::from(significant >> -shift)
	} else {
		u128::from(significant) << (shift % 32)
	};
	for (index, slot) in words[word..].iter_mut().take(3).enumerate() {
		*slot = (positioned >> (index * 32)) as u32;
	}
	let mut used = words.iter().rposition(|&word| word != 0).unwrap() + 1;
	let radix = u32::from(radix);
	let mut divisor = radix;
	let mut digits = 1;
	while let Some(power) = divisor.checked_mul(radix) {
		divisor = power;
		digits += 1;
	}
	while used != 0 {
		let mut remainder = 0;
		for word in words[..used].iter_mut().rev() {
			let value = (remainder << 32) | u64::from(*word);
			*word = (value / u64::from(divisor)) as u32;
			remainder = value % u64::from(divisor);
		}
		used -= usize::from(words[used - 1] == 0);
		let mut remainder = remainder as u32;
		for _ in 0..digits {
			offset -= 1;
			output[offset] = DIGITS[(remainder % radix) as usize];
			remainder /= radix;
			if used == 0 && remainder == 0 {
				break;
			}
		}
	}
	offset
}

fn round_integer(
	integer: f64,
	radix: u8,
	output: &mut [u8],
	mut start: usize,
) -> usize {
	let bits = integer.to_bits();
	let lower = (integer - f64::from_bits(bits - 1)) * 0.5;
	let upper = if integer == f64::MAX {
		lower
	} else {
		(f64::from_bits(bits + 1) - integer) * 0.5
	};
	let inclusive = bits & 1 == 0;
	let base = f64::from(radix);
	let digit_at = |byte: u8| {
		if byte <= b'9' {
			byte - b'0'
		} else {
			byte - b'a' + 10
		}
	};
	let mut remainder = 0.0;
	let mut place = 1.0;
	let mut trim = output.len();
	let mut round_up = false;
	for index in (start..output.len()).rev() {
		remainder += f64::from(digit_at(output[index])) * place;
		place *= base;
		let deficit = place - remainder;
		let down = remainder < lower || inclusive && remainder == lower;
		let up = deficit < upper || inclusive && deficit == upper;
		if !down && !up {
			break;
		}
		trim = index;
		round_up = up && (!down || deficit < remainder);
	}
	output[trim..].fill(b'0');
	if round_up {
		while trim > start && output[trim - 1] == DIGITS[radix as usize - 1] {
			trim -= 1;
			output[trim] = b'0';
		}
		if trim == start {
			start -= 1;
			output[start] = b'1';
		} else {
			output[trim - 1] = DIGITS[digit_at(output[trim - 1]) as usize + 1];
		}
	}
	start
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	#[ignore = "native chunk calibration"]
	fn calibrate_radix_conversion() {
		use std::hint::black_box;
		use std::time::Instant;

		let mut bytes = [0; 4096];
		let repeats = 10_000;
		for (number, radix) in
			[(f64::MAX, 2), (f64::MAX, 3), (f64::from_bits(1), 2)]
		{
			let start = Instant::now();
			for _ in 0..repeats {
				let mut heap = Heap::new(&mut bytes).unwrap();
				black_box(
					text(&mut heap, black_box(number), black_box(radix))
						.unwrap(),
				);
			}
			eprintln!(
				"radix {radix}, number {number:e}: {:?} per conversion",
				start.elapsed() / repeats
			);
		}
	}
}
