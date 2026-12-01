mod parse;

pub(crate) use parse::parse;

use core::fmt::{self, Write};

use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, text};

const DAY: i64 = 86_400_000;
const TIME_LIMIT: f64 = 8_640_000_000_000_000.0;
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
	"Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct",
	"Nov", "Dec",
];

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Method {
	Time = 0,
	Year,
	Month,
	Date,
	Day,
	Hours,
	Minutes,
	Seconds,
	Millis,
	TimezoneOffset,
	String,
	DateString,
	TimeString,
	IsoString,
	UtcString,
}

impl Method {
	pub(crate) fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			0 => Self::Time,
			1 => Self::Year,
			2 => Self::Month,
			3 => Self::Date,
			4 => Self::Day,
			5 => Self::Hours,
			6 => Self::Minutes,
			7 => Self::Seconds,
			8 => Self::Millis,
			9 => Self::TimezoneOffset,
			10 => Self::String,
			11 => Self::DateString,
			12 => Self::TimeString,
			13 => Self::IsoString,
			14 => Self::UtcString,
			_ => return None,
		})
	}

	pub(crate) fn lookup(name: &[u8]) -> Option<Self> {
		Some(match name {
			b"getTime" | b"valueOf" => Self::Time,
			b"getFullYear" | b"getUTCFullYear" => Self::Year,
			b"getMonth" | b"getUTCMonth" => Self::Month,
			b"getDate" | b"getUTCDate" => Self::Date,
			b"getDay" | b"getUTCDay" => Self::Day,
			b"getHours" | b"getUTCHours" => Self::Hours,
			b"getMinutes" | b"getUTCMinutes" => Self::Minutes,
			b"getSeconds" | b"getUTCSeconds" => Self::Seconds,
			b"getMilliseconds" | b"getUTCMilliseconds" => Self::Millis,
			b"getTimezoneOffset" => Self::TimezoneOffset,
			b"toString" => Self::String,
			b"toDateString" => Self::DateString,
			b"toTimeString" => Self::TimeString,
			b"toISOString" => Self::IsoString,
			b"toUTCString" => Self::UtcString,
			_ => return None,
		})
	}
}

pub(crate) fn clip(milliseconds: f64) -> f64 {
	if milliseconds.abs() <= TIME_LIMIT {
		milliseconds as i64 as f64
	} else {
		f64::NAN
	}
}

pub(crate) fn object(
	heap: &mut Heap<'_>,
	milliseconds: f64,
) -> Result<Id, MemoryError> {
	let mut object = Record::new(Kind::DateObject);
	object.set_number(0, clip(milliseconds).to_bits());
	heap.allocate(object)
}

pub(crate) fn valid(object: Record) -> bool {
	let time = f64::from_bits(object.number(0));
	time.is_nan() || clip(time).to_bits() == time.to_bits()
}

struct Parts {
	year: i64,
	month: usize,
	date: i64,
	day: usize,
	hours: i64,
	minutes: i64,
	seconds: i64,
	millis: i64,
}

fn parts(milliseconds: i64) -> Parts {
	let days = milliseconds.div_euclid(DAY);
	let within = milliseconds.rem_euclid(DAY);
	let shifted = days + 719_468;
	let era = shifted.div_euclid(146_097);
	let year_day = shifted.rem_euclid(146_097);
	let in_era = (year_day - year_day / 1460 + year_day / 36_524
		- year_day / 146_096)
		/ 365;
	let year = in_era + era * 400;
	let day_of_year = year_day - (365 * in_era + in_era / 4 - in_era / 100);
	let month = (5 * day_of_year + 2) / 153;
	let date = day_of_year - (153 * month + 2) / 5 + 1;
	let month = if month < 10 { month + 3 } else { month - 9 };
	Parts {
		year: year + i64::from(month <= 2),
		month: month as usize,
		date,
		day: (days + 4).rem_euclid(7) as usize,
		hours: within / 3_600_000,
		minutes: (within / 60_000) % 60,
		seconds: (within / 1000) % 60,
		millis: within % 1000,
	}
}

pub(crate) enum Outcome {
	Number(Value),
	Text(Id),
	Range,
}

struct Buffer {
	bytes: [u8; 96],
	length: usize,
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

pub(crate) fn evaluate(
	heap: &mut Heap<'_>,
	time: f64,
	method: Method,
) -> Result<Outcome, MemoryError> {
	if matches!(method, Method::Time) {
		return Ok(Outcome::Number(Value::Number(time)));
	}
	if !time.is_finite() {
		return match method {
			Method::IsoString => Ok(Outcome::Range),
			Method::String
			| Method::DateString
			| Method::TimeString
			| Method::UtcString => text::ascii(heap, "Invalid Date").map(Outcome::Text),
			_ => Ok(Outcome::Number(Value::Number(f64::NAN))),
		};
	}
	let p = parts(time as i64);
	let number = match method {
		Method::Year => p.year,
		Method::Month => p.month as i64 - 1,
		Method::Date => p.date,
		Method::Day => p.day as i64,
		Method::Hours => p.hours,
		Method::Minutes => p.minutes,
		Method::Seconds => p.seconds,
		Method::Millis => p.millis,
		Method::TimezoneOffset => 0,
		_ => {
			let mut output = Buffer {
				bytes: [0; 96],
				length: 0,
			};
			format(&mut output, p, method).unwrap();
			let string =
				core::str::from_utf8(&output.bytes[..output.length]).unwrap();
			return text::ascii(heap, string).map(Outcome::Text);
		}
	};
	Ok(Outcome::Number(Value::Number(number as f64)))
}

fn format(output: &mut Buffer, p: Parts, method: Method) -> fmt::Result {
	if matches!(method, Method::IsoString) {
		if (0..=9999).contains(&p.year) {
			write!(output, "{:04}", p.year)?;
		} else {
			write!(output, "{:+07}", p.year)?;
		}
		return write!(
			output,
			"-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
			p.month, p.date, p.hours, p.minutes, p.seconds, p.millis
		);
	}
	if matches!(method, Method::UtcString) {
		write!(
			output,
			"{}, {:02} {} ",
			WEEKDAYS[p.day],
			p.date,
			MONTHS[p.month - 1]
		)?;
		format_year(output, p.year)?;
		return write!(
			output,
			" {:02}:{:02}:{:02} GMT",
			p.hours, p.minutes, p.seconds
		);
	}
	if !matches!(method, Method::TimeString) {
		write!(
			output,
			"{} {} {:02} ",
			WEEKDAYS[p.day],
			MONTHS[p.month - 1],
			p.date
		)?;
		format_year(output, p.year)?;
		if matches!(method, Method::DateString) {
			return Ok(());
		}
		output.write_char(' ')?;
	}
	write!(
		output,
		"{:02}:{:02}:{:02} GMT+0000 (Coordinated Universal Time)",
		p.hours, p.minutes, p.seconds
	)
}

fn format_year(output: &mut Buffer, year: i64) -> fmt::Result {
	if year < 0 {
		write!(output, "-{:04}", -year)
	} else {
		write!(output, "{:04}", year)
	}
}

pub(crate) fn operand(object: Id) -> Record {
	let mut value = Record::new(Kind::Operand);
	value.data[0] = intrinsic::DATE_OBJECT;
	value.edges[1] = object;
	value
}

const CALENDAR_ARGUMENT: usize = 0;
const CALENDAR_INDEX: usize = 0;
const CALENDAR_YEAR_OR_DAY: usize = 8;
const CALENDAR_MONTH_OR_TIME: usize = 16;

pub(crate) fn start_calendar(
	heap: &mut Heap<'_>,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut calendar = Record::new(Kind::DateCalendar);
	calendar.edges[CALENDAR_ARGUMENT] = arguments;
	calendar.set_number(CALENDAR_YEAR_OR_DAY, f64::NAN.to_bits());
	heap.allocate(calendar)
}

pub(crate) enum CalendarStep {
	Number(Record),
	Done(f64),
}

pub(crate) fn calendar(heap: &Heap<'_>, id: Id) -> CalendarStep {
	let state = heap.read(id);
	let index = state.data[CALENDAR_INDEX];
	if index < 7
		&& let Some(value) = heap.get(state.edges[CALENDAR_ARGUMENT])
	{
		return CalendarStep::Number(value);
	}
	let first = f64::from_bits(state.number(CALENDAR_YEAR_OR_DAY));
	let second = f64::from_bits(state.number(CALENDAR_MONTH_OR_TIME));
	let (day, time) = if index < 3 {
		(make_day(first, second, 1.0), 0.0)
	} else {
		(first, second)
	};
	CalendarStep::Done(clip(day * DAY as f64 + time))
}

pub(crate) fn calendar_value(heap: &mut Heap<'_>, id: Id, number: f64) {
	let mut state = heap.read(id);
	let index = state.data[CALENDAR_INDEX];
	let first = f64::from_bits(state.number(CALENDAR_YEAR_OR_DAY));
	let second = f64::from_bits(state.number(CALENDAR_MONTH_OR_TIME));
	let value = libm::trunc(number);
	match index {
		0 => {
			let year = if (0.0..=99.0).contains(&value) {
				value + 1900.0
			} else {
				value
			};
			state.set_number(CALENDAR_YEAR_OR_DAY, year.to_bits());
		}
		1 => state.set_number(CALENDAR_MONTH_OR_TIME, value.to_bits()),
		2 => {
			state.set_number(
				CALENDAR_YEAR_OR_DAY,
				make_day(first, second, value).to_bits(),
			);
			state.set_number(CALENDAR_MONTH_OR_TIME, 0);
		}
		3..=6 => {
			let unit =
				[3_600_000.0, 60_000.0, 1_000.0, 1.0][(index - 3) as usize];
			state.set_number(
				CALENDAR_MONTH_OR_TIME,
				(second + value * unit).to_bits(),
			);
		}
		_ => unreachable!(),
	}
	state.data[CALENDAR_INDEX] = index + 1;
	state.edges[CALENDAR_ARGUMENT] =
		heap.read(state.edges[CALENDAR_ARGUMENT]).edges[0];
	heap.write(id, state);
}

fn make_day(year: f64, month: f64, date: f64) -> f64 {
	if !year.is_finite() || !month.is_finite() || !date.is_finite() {
		return f64::NAN;
	}
	let year = year + libm::floor(month / 12.0);
	let within_year = month % 12.0;
	let month = if within_year < 0.0 {
		within_year + 12.0
	} else {
		within_year
	};
	let late_year = month >= 2.0;
	let calendar_year = year - f64::from(!late_year);
	let calendar_month = if late_year { month - 2.0 } else { month + 10.0 };
	let era = libm::floor(calendar_year / 400.0);
	let year_in_era = calendar_year - era * 400.0;
	let day_in_year = libm::floor((153.0 * calendar_month + 2.0) / 5.0);
	let day_in_era = year_in_era * 365.0 + libm::floor(year_in_era / 4.0)
		- libm::floor(year_in_era / 100.0)
		+ day_in_year;
	let first = era * 146_097.0 + day_in_era - 719_468.0;
	first + date - 1.0
}

pub(crate) fn valid_calendar(heap: &Heap<'_>, state: Record) -> bool {
	state.data[CALENDAR_INDEX] <= 7
		&& state.edges[1..].iter().all(|&id| id == Id::NONE)
		&& (state.edges[CALENDAR_ARGUMENT] == Id::NONE
			|| heap
				.get(state.edges[CALENDAR_ARGUMENT])
				.is_some_and(|entry| entry.kind == Kind::Operand))
}
