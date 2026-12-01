use crate::heap::{Heap, Id};
use crate::syntax;

use super::{DAY, MONTHS, WEEKDAYS, clip, make_day};

pub(crate) fn parse(heap: &Heap<'_>, id: Id) -> f64 {
	let text = heap.read(id);
	let mut buffer = [0; 96];
	let Some(bytes) = buffer.get_mut(..text.word(4) as usize) else {
		return f64::NAN;
	};
	let mut chunk = text.edges[0];
	let mut offset = 0;
	for byte in &mut *bytes {
		(*byte, chunk, offset) = syntax::read_source(heap, chunk, offset);
	}
	iso(bytes)
		.or_else(|| formatted(bytes))
		.map_or(f64::NAN, clip)
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
	fn take(&mut self, prefix: &[u8]) -> bool {
		if let Some(rest) = self.0.strip_prefix(prefix) {
			self.0 = rest;
			true
		} else {
			false
		}
	}

	fn digits(&mut self, width: usize) -> Option<i32> {
		let (digits, rest) = self.0.split_at_checked(width)?;
		let number = decimal(digits)?;
		self.0 = rest;
		Some(number)
	}

	fn field(&mut self) -> Option<&'a [u8]> {
		let end = self
			.0
			.iter()
			.position(|&byte| byte == b' ')
			.unwrap_or(self.0.len());
		let (field, rest) = self.0.split_at(end);
		self.0 = rest.strip_prefix(b" ").unwrap_or(rest);
		(!field.is_empty()).then_some(field)
	}

	fn sign(&mut self) -> Option<i32> {
		if self.take(b"-") {
			Some(-1)
		} else if self.take(b"+") {
			Some(1)
		} else {
			None
		}
	}

	fn clock(&mut self, iso: bool) -> Option<i32> {
		let hours = self.digits(2)?;
		if !self.take(b":") {
			return None;
		}
		let minutes = self.digits(2)?;
		let (seconds, millis) = if self.take(b":") {
			let seconds = self.digits(2)?;
			let millis = if iso && self.take(b".") {
				self.digits(3)?
			} else {
				0
			};
			(seconds, millis)
		} else if iso {
			(0, 0)
		} else {
			return None;
		};
		if hours > 24
			|| minutes > 59
			|| seconds > 59
			|| hours == 24
				&& (!iso || minutes != 0 || seconds != 0 || millis != 0)
		{
			return None;
		}
		Some(((hours * 60 + minutes) * 60 + seconds) * 1000 + millis)
	}

	fn utc_offset(&mut self) -> Option<i32> {
		if self.0.is_empty() || self.take(b"Z") {
			return Some(0);
		}
		let sign = self.sign()?;
		let hours = self.digits(2)?;
		if !self.take(b":") {
			return None;
		}
		let minutes = self.digits(2)?;
		(hours < 24 && minutes < 60)
			.then_some(sign * (hours * 60 + minutes) * 60_000)
	}
}

fn decimal(digits: &[u8]) -> Option<i32> {
	let mut number: i32 = 0;
	if digits.is_empty() {
		return None;
	}
	for &digit in digits {
		if !digit.is_ascii_digit() {
			return None;
		}
		number = number
			.checked_mul(10)?
			.checked_add(i32::from(digit - b'0'))?;
	}
	Some(number)
}

fn iso(bytes: &[u8]) -> Option<f64> {
	let mut input = Input(bytes);
	let year = if let Some(sign) = input.sign() {
		let year = input.digits(6)?;
		if sign < 0 && year == 0 {
			return None;
		}
		sign * year
	} else {
		input.digits(4)?
	};
	let (month, day) = if input.take(b"-") {
		let month = input.digits(2)?;
		let day = if input.take(b"-") {
			input.digits(2)?
		} else {
			1
		};
		(month, day)
	} else {
		(1, 1)
	};
	let time = if input.take(b"T") {
		let local = input.clock(true)?;
		local - input.utc_offset()?
	} else {
		0
	};
	if !input.0.is_empty() {
		return None;
	}
	timestamp(year, month, day, time)
}

fn formatted(bytes: &[u8]) -> Option<f64> {
	let mut input = Input(bytes);
	let weekday = input.field()?;
	let (utc, weekday) = weekday
		.strip_suffix(b",")
		.map_or((false, weekday), |day| (true, day));
	if !WEEKDAYS.iter().any(|day| day.as_bytes() == weekday) {
		return None;
	}
	let first = input.field()?;
	let second = input.field()?;
	let (month, day) = if utc {
		(second, first)
	} else {
		(first, second)
	};
	let month =
		MONTHS.iter().position(|item| item.as_bytes() == month)? as i32 + 1;
	let day = decimal(day)?;
	let year = input.field()?;
	let year = if let Some(digits) = year.strip_prefix(b"-") {
		-decimal(digits)?
	} else {
		decimal(year)?
	};
	let time = input.clock(false)?;
	let zone = if utc {
		b" GMT".as_slice()
	} else {
		b" GMT+0000 (Coordinated Universal Time)"
	};
	if !input.take(zone) || !input.0.is_empty() {
		return None;
	}
	timestamp(year, month, day, time)
}

fn timestamp(year: i32, month: i32, day: i32, time: i32) -> Option<f64> {
	if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
		return None;
	}
	let days = make_day(f64::from(year), f64::from(month - 1), f64::from(day));
	Some(days * DAY as f64 + f64::from(time))
}
