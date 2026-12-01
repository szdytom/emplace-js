#![cfg_attr(not(feature = "std"), no_std)]

//! A caller-memory JavaScript interpreter for embedding in Rust.

use core::sync::atomic::{AtomicU64, Ordering};

mod heap;

use heap::{Heap, Id, Kind, Record, SLOT_BYTES};

/// Failure to supply a memory region usable by the interpreter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryError {
	/// The region is outside the capacity limits supported by the interpreter.
	UnsupportedCapacity,
	/// The requested allocation does not fit in the current region.
	Exhausted,
	/// A replacement region must provide more usable capacity than the old one.
	ReplacementNotLarger,
}

/// Failure to decode or store a snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotError {
	/// The snapshot is truncated or its fields are inconsistent.
	Malformed,
	/// This interpreter does not support the encoded snapshot version.
	UnsupportedVersion(u32),
	/// The destination slice cannot hold the encoded snapshot.
	OutputTooSmall,
	/// The destination interpreter memory cannot hold the restored state.
	Memory(MemoryError),
}

/// Failure to access or retain an object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectError {
	/// The handle belongs to another interpreter, or it has been released.
	InvalidHandle,
	/// No more handles can be issued by this instance.
	HandleLimit,
	/// The object operation needs more interpreter memory.
	Memory(MemoryError),
}

impl From<MemoryError> for ObjectError {
	fn from(error: MemoryError) -> Self {
		Self::Memory(error)
	}
}

/// An object reference valid until explicitly released in its originating instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObjectHandle {
	instance: u64,
	slot: Id,
	serial: u64,
}

/// A caller-assigned identifier for an object in a portable snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnapshotKey(pub u64);

/// Completion status of a bounded collector step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Collection {
	InProgress,
	Complete,
}

/// An unsuccessful attempt to replace interpreter memory.
pub struct ReplaceMemoryError<'mem> {
	/// Reason the replacement failed.
	pub error: MemoryError,
	/// The original interpreter, which still owns its original memory region.
	pub interpreter: Interpreter<'mem>,
}

impl core::fmt::Debug for ReplaceMemoryError<'_> {
	fn fmt(
		&self,
		formatter: &mut core::fmt::Formatter<'_>,
	) -> core::fmt::Result {
		formatter
			.debug_struct("ReplaceMemoryError")
			.field("error", &self.error)
			.finish_non_exhaustive()
	}
}

const MAGIC: &[u8; 8] = b"EMPLJS\0\0";
const VERSION: u32 = 1;
const HEADER_BYTES: usize = 16;
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

/// Interpreter state exclusively backed by a host-owned memory region.
pub struct Interpreter<'mem> {
	heap: Heap<'mem>,
	root: Id,
	instance: u64,
	next_handle: u64,
}

impl<'mem> Interpreter<'mem> {
	/// Starts a new interpreter in a preallocated region.
	pub fn new(memory: &'mem mut [u8]) -> Result<Self, MemoryError> {
		let mut heap = Heap::new(memory)?;
		let root = heap.allocate(Record::new(Kind::Root))?;
		heap.pin(root, true);
		Ok(Self::from_heap(heap, root))
	}

	fn from_heap(heap: Heap<'mem>, root: Id) -> Self {
		let instance = NEXT_INSTANCE
			.try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
				next.checked_add(1)
			})
			.expect("interpreter instance identifiers exhausted");
		Self {
			heap,
			root,
			instance,
			next_handle: 1,
		}
	}

	/// Moves interpreter state to a larger region synchronously.
	///
	/// Upon success the returned interpreter borrows only the replacement
	/// region. The old region is immediately available to the caller.
	pub fn replace_memory<'new>(
		self,
		memory: &'new mut [u8],
	) -> Result<Interpreter<'new>, ReplaceMemoryError<'mem>> {
		let limit = match Heap::capacity(memory) {
			Ok(limit) if limit > self.heap.limit() => limit,
			Ok(_) => {
				return Err(ReplaceMemoryError {
					error: MemoryError::ReplacementNotLarger,
					interpreter: self,
				});
			}
			Err(error) => {
				return Err(ReplaceMemoryError {
					error,
					interpreter: self,
				});
			}
		};
		Ok(Interpreter {
			heap: self.heap.replace(memory, limit),
			root: self.root,
			instance: self.instance,
			next_handle: self.next_handle,
		})
	}

	/// Advances exactly one bounded step of the incremental collector.
	pub fn collect_step(&mut self) -> Collection {
		if self.heap.collect_step() {
			Collection::Complete
		} else {
			Collection::InProgress
		}
	}

	fn retain(&mut self, object: Id) -> Result<ObjectHandle, ObjectError> {
		let serial = self.next_handle;
		let next = serial.checked_add(1).ok_or(ObjectError::HandleLimit)?;
		let mut record = Record::new(Kind::Handle);
		record.edges[0] = object;
		record.set_number(0, serial);
		let slot = self.heap.allocate(record)?;
		self.heap.pin(slot, true);
		self.next_handle = next;
		Ok(ObjectHandle {
			instance: self.instance,
			slot,
			serial,
		})
	}

	fn handle_record(
		&self,
		handle: ObjectHandle,
	) -> Result<Record, ObjectError> {
		if handle.instance == self.instance
			&& let Some(record) = self.heap.get(handle.slot)
			&& record.kind == Kind::Handle
			&& record.number(0) == handle.serial
		{
			return Ok(record);
		}
		Err(ObjectError::InvalidHandle)
	}

	/// Creates an ordinary object and returns a handle that roots it.
	pub fn create_object(&mut self) -> Result<ObjectHandle, ObjectError> {
		self.heap.require(2)?;
		let object = self.heap.allocate(Record::new(Kind::Object))?;
		self.retain(object)
	}

	/// Releases a handle created by this interpreter.
	pub fn release(&mut self, handle: ObjectHandle) -> Result<(), ObjectError> {
		self.handle_record(handle)?;
		self.heap.write(handle.slot, Record::new(Kind::Handle));
		self.heap.pin(handle.slot, false);
		Ok(())
	}

	/// Determines whether two retained handles point to the same object.
	pub fn same_object(
		&self,
		left: ObjectHandle,
		right: ObjectHandle,
	) -> Result<bool, ObjectError> {
		Ok(self.handle_record(left)?.edges[0]
			== self.handle_record(right)?.edges[0])
	}

	fn key_record(&self, key: SnapshotKey) -> Option<(Id, Record)> {
		let mut id = self.heap.read(self.root).edges[0];
		while id != Id::NONE {
			let record = self.heap.read(id);
			if record.number(0) == key.0 {
				return Some((id, record));
			}
			id = record.edges[1];
		}
		None
	}

	/// Registers an object as a persistent root and associates it with the key.
	///
	/// An existing association for the same key is replaced.
	pub fn register_snapshot_object(
		&mut self,
		key: SnapshotKey,
		handle: ObjectHandle,
	) -> Result<(), ObjectError> {
		let object = self.handle_record(handle)?.edges[0];
		if let Some((id, mut record)) = self.key_record(key) {
			record.edges[0] = object;
			self.heap.write(id, record);
		} else {
			let mut root = self.heap.read(self.root);
			let mut record = Record::new(Kind::SnapshotKey);
			record.edges[0] = object;
			record.edges[1] = root.edges[0];
			record.set_number(0, key.0);
			root.edges[0] = self.heap.allocate(record)?;
			self.heap.write(self.root, root);
		}
		Ok(())
	}

	/// Removes an object's persistent snapshot registration, if present.
	pub fn unregister_snapshot_object(&mut self, key: SnapshotKey) -> bool {
		let mut predecessor = self.root;
		let mut edge = 0;
		let mut record = self.heap.read(predecessor);
		while record.edges[edge] != Id::NONE {
			let id = record.edges[edge];
			let entry = self.heap.read(id);
			if entry.number(0) == key.0 {
				record.edges[edge] = entry.edges[1];
				self.heap.write(predecessor, record);
				return true;
			}
			predecessor = id;
			edge = 1;
			record = entry;
		}
		false
	}

	/// Issues an instance-local handle for a persistently registered object.
	pub fn snapshot_object(
		&mut self,
		key: SnapshotKey,
	) -> Result<Option<ObjectHandle>, ObjectError> {
		self.key_record(key)
			.map(|(_, record)| self.retain(record.edges[0]))
			.transpose()
	}

	/// Returns the required length of the snapshot output slice in bytes.
	pub fn snapshot_size(&self) -> usize {
		HEADER_BYTES + self.heap.image_len()
	}

	/// Encodes the current logical state into a caller-provided output slice.
	pub fn capture(&self, output: &mut [u8]) -> Result<usize, SnapshotError> {
		let size = self.snapshot_size();
		let output = output
			.get_mut(..size)
			.ok_or(SnapshotError::OutputTooSmall)?;
		output[..8].copy_from_slice(MAGIC);
		output[8..12].copy_from_slice(&VERSION.to_le_bytes());
		output[12..16].copy_from_slice(&self.heap.end().to_le_bytes());
		self.heap.capture(&mut output[HEADER_BYTES..]);
		Ok(size)
	}

	/// Creates a new interpreter from a snapshot and a caller-owned region.
	pub fn restore(
		memory: &'mem mut [u8],
		snapshot: &[u8],
	) -> Result<Self, SnapshotError> {
		let (header, image) = snapshot
			.split_at_checked(HEADER_BYTES)
			.ok_or(SnapshotError::Malformed)?;
		if &header[..8] != MAGIC {
			return Err(SnapshotError::Malformed);
		}
		let version = u32::from_le_bytes(header[8..12].try_into().unwrap());
		if version != VERSION {
			return Err(SnapshotError::UnsupportedVersion(version));
		}
		let count = u32::from_le_bytes(header[12..16].try_into().unwrap());
		if count == 0
			|| (count as usize).checked_mul(SLOT_BYTES) != Some(image.len())
		{
			return Err(SnapshotError::Malformed);
		}
		let mut heap = Heap::restore(memory, image, count)?;
		let root = Id::new(1);
		let record = heap.get(root).ok_or(SnapshotError::Malformed)?;
		if record.kind != Kind::Root {
			return Err(SnapshotError::Malformed);
		}
		let mut remaining = count - 1;
		let mut next = record.edges[0];
		while next != Id::NONE {
			let entry = heap.read(next);
			if remaining == 0
				|| entry.kind != Kind::SnapshotKey
				|| heap
					.get(entry.edges[0])
					.is_none_or(|object| object.kind != Kind::Object)
			{
				return Err(SnapshotError::Malformed);
			}
			remaining -= 1;
			next = entry.edges[1];
		}
		for index in 2..=count {
			let id = Id::new(index);
			if let Some(record) = heap.get(id) {
				if record.kind == Kind::Handle {
					heap.write(id, Record::new(Kind::Handle));
				}
				heap.pin(id, false);
			}
		}
		heap.pin(root, true);
		Ok(Self::from_heap(heap, root))
	}
}
