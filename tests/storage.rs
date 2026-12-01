use emplace_js::{
	Collection, Interpreter, MemoryError, ObjectError, SnapshotError,
	SnapshotKey,
};

fn finish_collection(interpreter: &mut Interpreter<'_>) {
	for _ in 0..4096 {
		if interpreter.collect_step() == Collection::Complete {
			return;
		}
	}
	panic!("collection did not finish");
}

#[test]
fn replacement_releases_old_memory_and_preserves_handles() {
	let mut first = [0; 3 * 64];
	let mut second = [0; 12 * 64];
	let mut interpreter = Interpreter::new(&mut first).unwrap();
	let original = interpreter.create_object().unwrap();
	assert_eq!(
		interpreter.create_object(),
		Err(ObjectError::Memory(MemoryError::Exhausted))
	);

	let mut interpreter = interpreter.replace_memory(&mut second).unwrap();
	first.fill(0xff);

	let other = interpreter.create_object().unwrap();
	assert!(!interpreter.same_object(original, other).unwrap());
	interpreter.release(original).unwrap();
	finish_collection(&mut interpreter);

	let current = interpreter.create_object().unwrap();
	assert_eq!(
		interpreter.same_object(original, current),
		Err(ObjectError::InvalidHandle)
	);
}

#[test]
fn restoring_persistent_objects_reissues_instance_local_handles() {
	let mut memory = [0; 16 * 64];
	let mut other_memory = [0; 16 * 64];
	let mut original = Interpreter::new(&mut memory).unwrap();
	let object = original.create_object().unwrap();
	let first = SnapshotKey(0x0123_4567_89ab_cdef);
	let second = SnapshotKey(0);
	original.register_snapshot_object(first, object).unwrap();
	original.register_snapshot_object(second, object).unwrap();
	original.release(object).unwrap();
	finish_collection(&mut original);

	let mut snapshot = vec![0; original.snapshot_size()];
	original.capture(&mut snapshot).unwrap();
	assert!(
		snapshot
			.windows(8)
			.any(|bytes| bytes == first.0.to_le_bytes())
	);

	let mut restored =
		Interpreter::restore(&mut other_memory, &snapshot).unwrap();
	let left = restored.snapshot_object(first).unwrap().unwrap();
	let right = restored.snapshot_object(second).unwrap().unwrap();
	assert_eq!(
		original.same_object(left, left),
		Err(ObjectError::InvalidHandle)
	);
	assert!(restored.same_object(left, right).unwrap());
	assert!(restored.unregister_snapshot_object(first));
	assert_eq!(restored.snapshot_object(first).unwrap(), None);
}

#[test]
fn paused_collection_can_move_to_a_background_thread() {
	let mut memory = [0; 16 * 64];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let object = interpreter.create_object().unwrap();
	interpreter
		.register_snapshot_object(SnapshotKey(1), object)
		.unwrap();
	assert_eq!(interpreter.collect_step(), Collection::InProgress);

	let mut interpreter = std::thread::scope(|scope| {
		scope
			.spawn(move || {
				finish_collection(&mut interpreter);
				interpreter
			})
			.join()
			.unwrap()
	});

	let restored = interpreter
		.snapshot_object(SnapshotKey(1))
		.unwrap()
		.unwrap();
	assert!(interpreter.same_object(object, restored).unwrap());
}

#[test]
fn snapshot_rejects_truncation_unknown_version_and_dangling_references() {
	let mut memory = [0; 8 * 64];
	let mut other = [0; 8 * 64];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let key = SnapshotKey(11);
	let object = interpreter.create_object().unwrap();
	interpreter.register_snapshot_object(key, object).unwrap();
	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();

	for size in 0..snapshot.len() {
		assert!(matches!(
			Interpreter::restore(&mut other, &snapshot[..size]),
			Err(SnapshotError::Malformed)
		));
	}
	let version: [u8; 4] = snapshot[8..12].try_into().unwrap();
	let unsupported_version = u32::from_le_bytes(version) + 1;
	snapshot[8..12].copy_from_slice(&unsupported_version.to_le_bytes());
	assert!(matches!(
		Interpreter::restore(&mut other, &snapshot),
		Err(SnapshotError::UnsupportedVersion(actual)) if actual == unsupported_version
	));
	snapshot[8..12].copy_from_slice(&version);
	snapshot[24..28].copy_from_slice(&100u32.to_le_bytes());
	assert!(matches!(
		Interpreter::restore(&mut other, &snapshot),
		Err(SnapshotError::Malformed)
	));
}
