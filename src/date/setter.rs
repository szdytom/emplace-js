use super::{CalendarStep, DAY, clip, make_day, parts, time};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value};

#[derive(Clone, Copy)]
enum Field {
	Date,
	FullYear,
	Hours,
	Milliseconds,
	Minutes,
	Month,
	Seconds,
	Time,
}

impl Field {
	fn arity(self) -> usize {
		match self {
			Self::Hours => 4,
			Self::FullYear | Self::Minutes => 3,
			Self::Month | Self::Seconds => 2,
			Self::Date | Self::Milliseconds | Self::Time => 1,
		}
	}
}

const METHODS: &[(&str, Field)] = &[
	("setDate", Field::Date),
	("setFullYear", Field::FullYear),
	("setHours", Field::Hours),
	("setMilliseconds", Field::Milliseconds),
	("setMinutes", Field::Minutes),
	("setMonth", Field::Month),
	("setSeconds", Field::Seconds),
	("setTime", Field::Time),
	("setUTCDate", Field::Date),
	("setUTCFullYear", Field::FullYear),
	("setUTCHours", Field::Hours),
	("setUTCMilliseconds", Field::Milliseconds),
	("setUTCMinutes", Field::Minutes),
	("setUTCMonth", Field::Month),
	("setUTCSeconds", Field::Seconds),
];

pub(crate) const COUNT: u32 = METHODS.len() as u32;

pub(crate) fn signature(tag: u8) -> Option<(&'static str, f64)> {
	METHODS
		.get(tag as usize)
		.map(|&(name, field)| (name, field.arity() as f64))
}

const DATE: usize = 0;
const ARGUMENT: usize = 1;
const LAST_VALUE: usize = 2;
const METHOD: usize = 0;
const INDEX: usize = 1;
const ORIGINAL_TIME: usize = 4;
const VALUES: usize = 12;

pub(crate) fn start(
	heap: &mut Heap<'_>,
	backing: Id,
	tag: u8,
	arguments: Id,
) -> Result<Id, MemoryError> {
	let mut state = Record::new(Kind::DateSetter);
	state.edges[DATE] = backing;
	state.edges[ARGUMENT] = arguments;
	state.data[METHOD] = tag;
	state.set_number(ORIGINAL_TIME, time(heap, backing).to_bits());
	heap.allocate(state)
}

pub(crate) fn receive(heap: &mut Heap<'_>, id: Id, value: Id) -> Id {
	let mut state = heap.read(id);
	let mut operand = heap.read(value);
	let rest = operand.edges[0];
	let index = state.data[INDEX];
	if index == 3 {
		operand.edges[0] = Id::NONE;
		heap.write(value, operand);
		state.edges[LAST_VALUE] = value;
	} else {
		let number = Value::decode(&operand).unwrap().numeric();
		state.set_number(VALUES + 8 * index as usize, number.to_bits());
	}
	state.data[INDEX] += 1;
	state.edges[ARGUMENT] = heap
		.get(state.edges[ARGUMENT])
		.map_or(Id::NONE, |argument| argument.edges[0]);
	heap.write(id, state);
	rest
}

pub(crate) fn step(heap: &mut Heap<'_>, id: Id) -> CalendarStep {
	let state = heap.read(id);
	let field = METHODS[state.data[METHOD] as usize].1;
	let count = state.data[INDEX] as usize;
	if count == 0 {
		return CalendarStep::Number(
			heap.get(state.edges[ARGUMENT])
				.unwrap_or_else(|| Record::new(Kind::Operand)),
		);
	}
	if count < field.arity()
		&& let Some(argument) = heap.get(state.edges[ARGUMENT])
	{
		return CalendarStep::Number(argument);
	}
	let original = f64::from_bits(state.number(ORIGINAL_TIME));
	let value = |index: usize| {
		if index < 3 {
			f64::from_bits(state.number(VALUES + 8 * index))
		} else {
			let operand = heap.read(state.edges[LAST_VALUE]);
			Value::decode(&operand).unwrap().numeric()
		}
	};
	let updated = match field {
		Field::Time => clip(value(0)),
		_ if original.is_nan() && !matches!(field, Field::FullYear) => {
			return CalendarStep::Done(f64::NAN);
		}
		_ => components(field, original as i64, count, value),
	};
	let mut date = heap.read(state.edges[DATE]);
	date.set_number(0, updated.to_bits());
	heap.write(state.edges[DATE], date);
	CalendarStep::Done(updated)
}

fn components(
	field: Field,
	original: i64,
	count: usize,
	value: impl Fn(usize) -> f64,
) -> f64 {
	let p = parts(original);
	let (day, within_day) = match field {
		Field::Date | Field::FullYear | Field::Month => {
			let mut date = [p.year as f64, (p.month - 1) as f64, p.date as f64];
			let start = 3 - field.arity();
			for (index, slot) in
				date[start..start + count].iter_mut().enumerate()
			{
				*slot = libm::trunc(value(index));
			}
			(
				make_day(date[0], date[1], date[2]),
				original.rem_euclid(DAY) as f64,
			)
		}
		_ => {
			let mut clock = [
				p.hours as f64,
				p.minutes as f64,
				p.seconds as f64,
				p.millis as f64,
			];
			let start = 4 - field.arity();
			for (index, slot) in
				clock[start..start + count].iter_mut().enumerate()
			{
				*slot = libm::trunc(value(index));
			}
			let [hours, minutes, seconds, millis] = clock;
			(
				original.div_euclid(DAY) as f64,
				hours * 3_600_000.0
					+ minutes * 60_000.0
					+ seconds * 1000.0
					+ millis,
			)
		}
	};
	clip(day * DAY as f64 + within_day)
}

pub(crate) fn valid(heap: &Heap<'_>, state: Record) -> bool {
	let Some((_, field)) = METHODS.get(state.data[METHOD] as usize) else {
		return false;
	};
	let index = state.data[INDEX] as usize;
	let original = f64::from_bits(state.number(ORIGINAL_TIME));
	index <= field.arity()
		&& (original.is_nan() || clip(original).to_bits() == original.to_bits())
		&& heap
			.get(state.edges[DATE])
			.is_some_and(|date| date.kind == Kind::DateObject)
		&& (state.edges[ARGUMENT] == Id::NONE
			|| heap
				.get(state.edges[ARGUMENT])
				.is_some_and(|value| value.kind == Kind::Operand))
		&& if index == 4 {
			heap.get(state.edges[LAST_VALUE]).is_some_and(|value| {
				value.kind == Kind::Operand
					&& value.edges[0] == Id::NONE
					&& matches!(Value::decode(&value), Some(Value::Number(_)))
			})
		} else {
			state.edges[LAST_VALUE] == Id::NONE
		}
		&& state.edges[3..].iter().all(|&id| id == Id::NONE)
}
