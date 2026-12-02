use super::{
	ARGUMENTS, CANDIDATE, COLLECTION, COMPARISON, FLAVOR, Flavor, HEAD, Method,
	MethodStep, RECEIVER, REVISION, operand, scalar, slot, value_for_set,
};
use crate::heap::{Heap, Id, Kind, Record};
use crate::{MemoryError, Value, intrinsic, object, symbol};

pub(crate) const KEY: usize = 0;
pub(crate) const VALUE: usize = 1;
const PARENT: usize = 2;
const OWNER: usize = 4;

const INSERT: usize = 1;
const SPLIT_BIT: usize = 2;

fn direction(key: Id, bit: u8) -> usize {
	((key.get() >> bit) & 1) as usize
}

fn branch(heap: &Heap<'_>, node: Id) -> bool {
	heap.get(node)
		.is_some_and(|entry| entry.kind == Kind::WeakKeyBranch)
}

fn key_id(heap: &mut Heap<'_>, key: Record) -> Result<Option<Id>, MemoryError> {
	if key.data[0] == intrinsic::SYMBOL {
		return Ok(valid_key(heap, key.edges[1]).then_some(key.edges[1]));
	}
	if let Some(id) = object::operand_id(key) {
		return Ok(Some(id));
	}
	let key = if key.data[0] == intrinsic::BUILTIN_FUNCTION {
		let key = intrinsic::materialize(heap, key)?;
		intrinsic::materialize_method_owner(heap, key)?
	} else {
		key
	};
	Ok(object::operand_id(key))
}

fn replace(
	heap: &mut Heap<'_>,
	owner: &mut Record,
	parent: Id,
	old: Id,
	new: Id,
) {
	if parent == Id::NONE {
		owner.edges[HEAD] = new;
	} else {
		let mut link = heap.read(parent);
		let side = usize::from(link.edges[0] != old);
		link.edges[side] = new;
		heap.write(parent, link);
	}
	if new != Id::NONE {
		let mut link = heap.read(new);
		link.edges[PARENT] = parent;
		heap.write(new, link);
	}
}

fn changed(heap: &mut Heap<'_>, id: Id, mut owner: Record) {
	owner.set_number(REVISION, owner.number(REVISION).wrapping_add(1));
	heap.write(id, owner);
}

pub(crate) fn remove(heap: &mut Heap<'_>, id: Id, leaf: Record) {
	let owner_id = leaf.edges[OWNER];
	let mut owner = heap.read(owner_id);
	let parent_id = leaf.edges[PARENT];
	if parent_id == Id::NONE {
		owner.edges[HEAD] = Id::NONE;
	} else {
		let parent = heap.read(parent_id);
		let sibling = parent.edges[usize::from(parent.edges[0] == id)];
		replace(heap, &mut owner, parent.edges[PARENT], parent_id, sibling);
		heap.write(parent_id, Record::new(Kind::WeakKeyBranch));
	}
	heap.write(id, Record::new(Kind::WeakKeyEntry));
	changed(heap, owner_id, owner);
}

fn insert(
	heap: &mut Heap<'_>,
	operation: Record,
	mut owner: Record,
	key: Id,
	value: Option<Record>,
) -> Result<(), MemoryError> {
	let current = operation.edges[CANDIDATE];
	let owner_id = operation.edges[COLLECTION];
	let old = heap.get(current);
	heap.require(1 + u32::from(old.is_some()) + u32::from(value.is_some()))?;
	let mut entry = Record::new(Kind::WeakKeyEntry);
	entry.edges[OWNER] = owner_id;
	entry.edges[KEY] = key;
	if let Some(value) = value {
		entry.edges[VALUE] = slot(heap, value)?;
	}
	let entry = heap.allocate(entry)?;
	if let Some(mut old) = old {
		let mut node = Record::new(Kind::WeakKeyBranch);
		let bit = operation.data[SPLIT_BIT];
		let side = direction(key, bit);
		node.data[0] = bit;
		node.edges[OWNER] = owner_id;
		node.edges[side] = entry;
		node.edges[1 - side] = current;
		let node = heap.allocate(node)?;
		replace(heap, &mut owner, old.edges[PARENT], current, node);
		old.edges[PARENT] = node;
		heap.write(current, old);
		let mut leaf = heap.read(entry);
		leaf.edges[PARENT] = node;
		heap.write(entry, leaf);
	} else {
		owner.edges[HEAD] = entry;
	}
	changed(heap, owner_id, owner);
	Ok(())
}

pub(super) fn step(
	heap: &mut Heap<'_>,
	id: Id,
	mut operation: Record,
	method: Method,
) -> Result<MethodStep, MemoryError> {
	let setting = matches!(method, Method::WeakMapSet | Method::WeakSetAdd);
	let owner = heap.read(operation.edges[COLLECTION]);
	let revision = owner.number(REVISION);
	let mut key = operation.edges[COMPARISON];
	if key == Id::NONE {
		let argument = operand(heap, operation.edges[ARGUMENTS]);
		let Some(valid) = key_id(heap, argument)? else {
			return Ok(match method {
				Method::WeakMapGet => {
					MethodStep::Done(scalar(Value::Undefined))
				}
				_ if setting => MethodStep::Type,
				_ => MethodStep::Done(scalar(Value::Boolean(false))),
			});
		};
		key = valid;
		operation.edges[COMPARISON] = key;
	}
	if revision != operation.number(REVISION) {
		operation.data[INSERT] = 0;
		operation.data[SPLIT_BIT] = 0;
		operation.edges[CANDIDATE] = owner.edges[HEAD];
		operation.set_number(REVISION, revision);
	}
	let current = operation.edges[CANDIDATE];
	let candidate = heap.get(current);
	if let Some(node) =
		candidate.filter(|node| node.kind == Kind::WeakKeyBranch)
		&& (operation.data[INSERT] == 0
			|| node.data[0] > operation.data[SPLIT_BIT])
	{
		operation.edges[CANDIDATE] = node.edges[direction(key, node.data[0])];
		heap.write(id, operation);
		return Ok(MethodStep::Pending);
	}
	if let Some(mut leaf) = candidate.filter(|_| operation.data[INSERT] == 0) {
		if leaf.edges[KEY] == key {
			let value = match method {
				Method::WeakMapGet => operand(heap, leaf.edges[VALUE]),
				Method::WeakMapHas | Method::WeakSetHas => {
					scalar(Value::Boolean(true))
				}
				Method::WeakMapDelete | Method::WeakSetDelete => {
					remove(heap, current, leaf);
					scalar(Value::Boolean(true))
				}
				Method::WeakMapSet => {
					let value = value_for_set(heap, operation.edges[ARGUMENTS]);
					leaf.edges[VALUE] = slot(heap, value)?;
					heap.write(current, leaf);
					heap.read(operation.edges[RECEIVER])
				}
				Method::WeakSetAdd => heap.read(operation.edges[RECEIVER]),
				_ => unreachable!(),
			};
			return Ok(MethodStep::Done(value));
		}
		if setting {
			operation.data[INSERT] = 1;
			operation.data[SPLIT_BIT] = (31
				- (leaf.edges[KEY].get() ^ key.get()).leading_zeros())
				as u8;
			operation.edges[CANDIDATE] = owner.edges[HEAD];
			heap.write(id, operation);
			return Ok(MethodStep::Pending);
		}
	}
	if setting {
		let value = matches!(method, Method::WeakMapSet)
			.then(|| value_for_set(heap, operation.edges[ARGUMENTS]));
		insert(heap, operation, owner, key, value)?;
		Ok(MethodStep::Done(heap.read(operation.edges[RECEIVER])))
	} else {
		let value = if matches!(method, Method::WeakMapGet) {
			Value::Undefined
		} else {
			Value::Boolean(false)
		};
		Ok(MethodStep::Done(scalar(value)))
	}
}

fn valid_key(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(symbol::can_be_held_weakly)
		|| object::from_id(heap, id).is_some()
}

fn node(heap: &Heap<'_>, id: Id) -> Option<Record> {
	heap.get(id).filter(|node| {
		matches!(node.kind, Kind::WeakKeyBranch | Kind::WeakKeyEntry)
	})
}

pub(super) fn valid_collection(
	heap: &Heap<'_>,
	id: Id,
	record: Record,
) -> bool {
	let root = record.edges[HEAD];
	record.edges[1..] == [Id::NONE; 4]
		&& (root == Id::NONE
			|| node(heap, root).is_some_and(|root| {
				root.edges[OWNER] == id && root.edges[PARENT] == Id::NONE
			}))
}

pub(super) fn valid_operation(
	heap: &Heap<'_>,
	record: Record,
	method: Method,
) -> bool {
	let collection = record.edges[COLLECTION];
	let candidate = record.edges[CANDIDATE];
	let key = record.edges[COMPARISON];
	record.data[INSERT] <= 1
		&& record.data[SPLIT_BIT] < 32
		&& (record.data[INSERT] == 0
			|| key != Id::NONE
				&& matches!(method, Method::WeakMapSet | Method::WeakSetAdd))
		&& (key == Id::NONE || valid_key(heap, key))
		&& (candidate == Id::NONE
			|| node(heap, candidate).is_some_and(|node| {
				node.edges[OWNER] == collection
					|| record.number(REVISION)
						!= heap.read(collection).number(REVISION)
			}))
}

pub(crate) fn valid(heap: &Heap<'_>, id: Id, record: Record) -> bool {
	let owner_id = record.edges[OWNER];
	if owner_id == Id::NONE {
		return record.edges.iter().all(|&edge| edge == Id::NONE);
	}
	let Some(owner) = heap
		.get(owner_id)
		.filter(|owner| owner.kind == Kind::Collection)
	else {
		return false;
	};
	let Some(flavor) =
		Flavor::decode(owner.data[FLAVOR]).filter(|flavor| flavor.weak())
	else {
		return false;
	};
	let parent = record.edges[PARENT];
	record.edges[3] == Id::NONE
		&& (if parent == Id::NONE {
			owner.edges[HEAD] == id
		} else {
			branch(heap, parent) && {
				let parent = heap.read(parent);
				parent.edges[OWNER] == owner_id
					&& parent.edges[..2].contains(&id)
					&& (record.kind != Kind::WeakKeyBranch
						|| parent.data[0] > record.data[0])
			}
		})
		&& if record.kind == Kind::WeakKeyBranch {
			record.data[0] < 32
				&& record.edges[0] != record.edges[1]
				&& record.edges[..2].iter().all(|&child| {
					node(heap, child).is_some_and(|child| {
						child.edges[PARENT] == id
							&& child.edges[OWNER] == owner_id
					})
				})
		} else {
			valid_key(heap, record.edges[KEY])
				&& valid_path(heap, id, parent, record.edges[KEY])
				&& (if flavor.map() {
					heap.get(record.edges[VALUE])
						.is_some_and(|entry| entry.kind == Kind::Operand)
				} else {
					record.edges[VALUE] == Id::NONE
				})
		}
}

fn valid_path(heap: &Heap<'_>, mut child: Id, mut parent: Id, key: Id) -> bool {
	let mut previous = 0;
	while parent != Id::NONE {
		let Some(node) = heap.get(parent).filter(|node| {
			node.kind == Kind::WeakKeyBranch
				&& (previous..32).contains(&node.data[0])
		}) else {
			return false;
		};
		if node.edges[direction(key, node.data[0])] != child {
			return false;
		}
		previous = node.data[0] + 1;
		child = parent;
		parent = node.edges[PARENT];
	}
	true
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn insertion_restarts_if_collection_removes_its_search_path() {
		let mut bytes = [0; 16 * 1024];
		let mut heap = Heap::new(&mut bytes).unwrap();
		let instance =
			super::super::create(&mut heap, Flavor::WeakMap, None, 0).unwrap();
		let collection =
			super::super::backing(&heap, instance, Flavor::WeakMap).unwrap();
		let receiver = heap.allocate(instance).unwrap();
		for _ in 0..8 {
			let key = heap.allocate(Record::new(Kind::Object)).unwrap();
			let key = heap.allocate(object::ordinary(key)).unwrap();
			let insert = super::super::start(
				&mut heap,
				Method::WeakMapSet,
				receiver,
				collection,
				key,
			)
			.unwrap();
			loop {
				match super::super::step(&mut heap, insert).unwrap() {
					MethodStep::Pending => {}
					MethodStep::Done(result) => {
						assert_eq!(result.edges[1], instance.edges[1]);
						break;
					}
					MethodStep::Type => panic!("object rejected as a weak key"),
				}
			}
		}

		let key_id = heap.allocate(Record::new(Kind::Object)).unwrap();
		let mut key = object::ordinary(key_id);
		key.edges[0] = heap.allocate(scalar(Value::Number(42.0))).unwrap();
		let key = heap.allocate(key).unwrap();
		let insert = super::super::start(
			&mut heap,
			Method::WeakMapSet,
			receiver,
			collection,
			key,
		)
		.unwrap();
		while heap.read(insert).data[INSERT] == 0 {
			assert!(matches!(
				super::super::step(&mut heap, insert).unwrap(),
				MethodStep::Pending
			));
		}
		heap.pin(insert, true);
		while !heap.collect_step() {}
		assert_eq!(heap.read(collection).edges[HEAD], Id::NONE);
		assert!(matches!(
			super::super::step(&mut heap, insert).unwrap(),
			MethodStep::Done(_)
		));
		let leaf = heap.read(heap.read(collection).edges[HEAD]);
		assert_eq!(leaf.edges[KEY], key_id);
		assert_eq!(
			Value::decode(&heap.read(leaf.edges[VALUE])),
			Some(Value::Number(42.0))
		);
	}
}
