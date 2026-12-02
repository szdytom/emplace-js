use core::cmp::Ordering;

use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, bigint, evaluation, intrinsic, text};

#[derive(Clone, Copy)]
pub(crate) enum Mode {
	Strict,
	SameValue,
	SameValueZero,
}

pub(crate) fn compare(
	heap: &mut Heap<'_>,
	cursor: &mut Id,
	left: Record,
	right: Record,
	mode: Mode,
) -> Result<Option<bool>, MemoryError> {
	if *cursor != Id::NONE {
		return Ok(step(heap, *cursor));
	}
	if left.data[0] != right.data[0] {
		return Ok(Some(false));
	}
	match left.data[0] {
		intrinsic::TEXT | intrinsic::BIGINT
			if left.edges[1] == right.edges[1] =>
		{
			Ok(Some(true))
		}
		intrinsic::TEXT => {
			let left = heap.read(left.edges[1]);
			let right = heap.read(right.edges[1]);
			if left.word(4) != right.word(4) {
				return Ok(Some(false));
			}
			*cursor = text::compare_start(heap, left, right)?;
			Ok(None)
		}
		intrinsic::BIGINT => {
			let left = heap.read(left.edges[1]);
			let right = heap.read(right.edges[1]);
			if let Some(order) = bigint::simple_order(left, right) {
				return Ok(Some(order.is_eq()));
			}
			*cursor = bigint::compare_start(heap, left, right)?;
			Ok(None)
		}
		_ if matches!(mode, Mode::SameValue) => {
			Ok(Some(evaluation::same_value(&left, &right)))
		}
		_ => {
			let equal = evaluation::equal(&left, &right)
				|| matches!(mode, Mode::SameValueZero)
					&& left.data[0] == intrinsic::PRIMITIVE
					&& matches!(
						(Value::decode(&left), Value::decode(&right)),
						(Some(Value::Number(a)), Some(Value::Number(b))) if a.is_nan() && b.is_nan()
					);
			Ok(Some(equal))
		}
	}
}

pub(crate) fn step(heap: &mut Heap<'_>, cursor: Id) -> Option<bool> {
	match heap.read(cursor).kind {
		Kind::TextCompare => text::compare_step(heap, cursor),
		Kind::BigIntCompare => bigint::compare_step(heap, cursor),
		_ => unreachable!(),
	}
	.map(Ordering::is_eq)
}

pub(crate) fn valid_cursor(heap: &Heap<'_>, cursor: Id) -> bool {
	heap.get(cursor).is_some_and(|state| {
		matches!(state.kind, Kind::TextCompare | Kind::BigIntCompare)
	})
}
