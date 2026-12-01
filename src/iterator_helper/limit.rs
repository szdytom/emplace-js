use crate::MemoryError;
use crate::heap::{Heap, Id, Kind, Record};

const WORDS: usize = 9;
const MAX_RECORDS: u32 = 4;

pub(super) fn start(
	heap: &mut Heap<'_>,
	number: f64,
) -> Result<Id, MemoryError> {
	let bits = number.to_bits();
	let exponent = ((bits >> 52) as usize) - 1023;
	let shift = exponent - 52;
	let word = shift / 32;
	let mantissa = (bits & ((1 << 52) - 1)) | 1 << 52;
	let parts = u128::from(mantissa) << (shift % 32);
	let records = exponent / (32 * WORDS) + 1;
	heap.require(records as u32)?;
	let mut next = Id::NONE;
	for node in (0..records).rev() {
		let mut limit = Record::new(Kind::IteratorLimit);
		limit.edges[0] = next;
		for index in 0..WORDS {
			let digit = WORDS * node + index;
			if digit >= word && digit < word + 3 {
				let value = (parts >> ((digit - word) * 32)) as u32;
				limit.set_word(4 * index, value);
			}
		}
		next = heap.allocate(limit)?;
	}
	Ok(next)
}

pub(super) fn decrement(heap: &mut Heap<'_>, mut current: Id) -> bool {
	let mut borrow = true;
	let mut nonzero = false;
	while let Some(mut node) = heap.get(current) {
		let editing = borrow;
		for index in 0..WORDS {
			let offset = 4 * index;
			let mut digit = node.word(offset);
			if borrow {
				(digit, borrow) = digit.overflowing_sub(1);
				node.set_word(offset, digit);
			}
			nonzero |= digit != 0;
		}
		if editing {
			heap.write(current, node);
		}
		if !borrow && nonzero {
			return false;
		}
		current = node.edges[0];
	}
	!nonzero
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	if record.edges[1..].iter().any(|&id| id != Id::NONE) {
		return false;
	}
	let mut next = record.edges[0];
	for _ in 1..MAX_RECORDS {
		if next == Id::NONE {
			return true;
		}
		let Some(record) = heap
			.get(next)
			.filter(|record| record.kind == Kind::IteratorLimit)
		else {
			return false;
		};
		next = record.edges[0];
	}
	next == Id::NONE
}
