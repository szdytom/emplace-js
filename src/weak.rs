use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, module, object};

pub(crate) fn complete(
	heap: &mut Heap<'_>,
	task: &mut Record,
	target: Id,
	keep: bool,
	construct: bool,
) -> Result<Record, MemoryError> {
	heap.require(u32::from(keep) + u32::from(construct))?;
	if keep {
		let mut entry = Record::new(Kind::KeepAlive);
		entry.edges[0] = task.edges[module::KEPT_OBJECTS];
		entry.edges[1] = target;
		task.edges[module::KEPT_OBJECTS] = heap.allocate(entry)?;
	}
	if construct {
		let mut reference = Record::new(Kind::Weak);
		reference.edges[0] = target;
		let id = heap.allocate(reference)?;
		Ok(object::from_id(heap, id).unwrap())
	} else {
		Ok(object::from_id(heap, target).unwrap())
	}
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	match record.kind {
		Kind::Weak => {
			record.edges[0] == Id::NONE
				|| object::from_id(heap, record.edges[0]).is_some()
		}
		Kind::KeepAlive => {
			(record.edges[0] == Id::NONE
				|| heap
					.get(record.edges[0])
					.is_some_and(|entry| entry.kind == Kind::KeepAlive))
				&& object::from_id(heap, record.edges[1]).is_some()
		}
		_ => unreachable!(),
	}
}
