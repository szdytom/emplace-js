#![cfg_attr(not(feature = "std"), no_std)]

//! A caller-memory JavaScript interpreter for embedding in Rust.

use core::sync::atomic::{AtomicU64, Ordering};

mod apply_arguments;
mod array;
mod array_build;
mod array_concat;
mod array_flatten;
mod array_join;
mod array_length;
mod array_mutation;
mod array_output;
mod array_pop;
mod array_push;
mod array_reorder;
mod array_sort;
mod array_traversal;
mod async_generator;
mod bigint;
mod binding_object;
mod boolean;
mod bound;
mod buffer;
mod buffer_slice;
mod builtin_namespace;
mod bulk_definitions;
mod class;
mod coercion;
mod collection;
mod collection_input;
mod combinator;
mod compiler;
mod data_view;
mod date;
mod equality;
mod error;
mod evaluation;
mod export_resolution;
mod finalizer;
mod for_in;
mod generated;
mod generator;
mod generator_delegation;
mod heap;
mod import_options;
mod intrinsic;
mod iteration;
mod iterator_constructor;
mod iterator_consumer;
mod iterator_helper;
mod iterator_object;
mod iterator_protocol;
mod json_revive;
mod json_stringify;
mod lexical;
mod linking;
mod math;
mod module;
mod namespace_keys;
mod native;
mod number;
mod object;
mod object_assign;
mod object_tag;
mod own_values;
mod promise;
mod property_definition;
mod property_keys;
mod proxy;
mod proxy_integrity;
mod reaction;
mod regexp;
mod string_assembly;
mod string_code_units;
mod string_compare;
mod string_index;
mod string_normalize;
mod string_raw;
mod string_replace;
mod string_search;
mod string_split;
mod string_unicode;
mod symbol;
mod syntax;
mod template;
mod text;
mod text_match;
mod thenable;
mod typed_array;
mod typed_array_copy_within;
mod typed_array_fill;
mod typed_array_from;
mod typed_array_input;
mod typed_array_of;
mod typed_array_range;
mod typed_array_set;
mod uri;
mod weak;

use heap::{Heap, Id, Kind, Record, SLOT_BYTES};

pub use module::{
	ExportError, ModuleAttribute, ModuleId, ModuleLoad, ModuleLoadError,
	ModuleLoadMode, ModuleLoader, ModuleRequest, ModuleRequestId,
};
pub use native::{
	BindingId, DefineNativeError, NativeAction, NativeBinding, NativeFrame,
	NativeResume, NativeState, NativeStep,
};

pub use promise::{HostCompletionError, HostCompletionId};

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

/// Failure to schedule a module for evaluation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartError {
	/// A previous evaluation is still in progress.
	Busy,
	/// The source and its initial state could not fit in the region.
	Memory(MemoryError),
}

impl From<MemoryError> for StartError {
	fn from(error: MemoryError) -> Self {
		Self::Memory(error)
	}
}

/// A JavaScript primitive value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
	Undefined,
	Null,
	Boolean(bool),
	Number(f64),
}

impl Value {
	fn encode(self, record: &mut Record) {
		let (tag, bits) = match self {
			Self::Undefined => (0, 0),
			Self::Null => (1, 0),
			Self::Boolean(false) => (2, 0),
			Self::Boolean(true) => (3, 0),
			Self::Number(number) => (4, number.to_bits()),
		};
		record.data[7] = tag;
		record.set_number(8, bits);
	}

	fn decode(record: &Record) -> Option<Self> {
		Some(match record.data[7] {
			0 => Self::Undefined,
			1 => Self::Null,
			2 => Self::Boolean(false),
			3 => Self::Boolean(true),
			4 => Self::Number(f64::from_bits(record.number(8))),
			_ => return None,
		})
	}

	fn numeric(self) -> f64 {
		match self {
			Self::Undefined => f64::NAN,
			Self::Null | Self::Boolean(false) => 0.0,
			Self::Boolean(true) => 1.0,
			Self::Number(number) => number,
		}
	}

	fn truthy(self) -> bool {
		match self {
			Self::Undefined | Self::Null => false,
			Self::Boolean(value) => value,
			Self::Number(number) => number != 0.0 && !number.is_nan(),
		}
	}
}

fn truncated_modulo(value: f64, bits: u32) -> u32 {
	let modulus = 1i64 << bits;
	let reduced = if value.abs() < i64::MAX as f64 {
		value as i64
	} else {
		(value % modulus as f64) as i64
	};
	(reduced & (modulus - 1)) as u32
}

fn exponentiate(base: f64, exponent: f64) -> f64 {
	if exponent.is_nan() || (base.abs() == 1.0 && exponent.is_infinite()) {
		f64::NAN
	} else {
		libm::pow(base, exponent)
	}
}

/// A JavaScript parse failure or an uncaught exception.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScriptError {
	Syntax { offset: u32 },
	Reference { offset: u32 },
	ModuleLoad { offset: u32 },
	ModuleLink { offset: u32 },
	Type,
	Thrown(Value),
	NativeContinuation(BindingId),
	NativeWorkLimit(BindingId),
	NativeObject(BindingId),
	Range,
}

/// Result of advancing the interpreter for one host tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StepStatus {
	Idle,
	BudgetExhausted,
	MemoryExhausted,
	WaitingForModule(ModuleRequestId),
	WaitingForHost,
	Complete,
	Failed(ScriptError),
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

/// A JavaScript value crossing the interpreter's Rust API.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HostValue {
	Primitive(Value),
	Object(ObjectHandle),
}

impl ObjectHandle {
	pub(crate) fn resolve(self, heap: &Heap<'_>, instance: u64) -> Option<Id> {
		if self.instance != instance {
			return None;
		}
		let record = heap.get(self.slot)?;
		(record.kind == Kind::Handle && record.number(0) == self.serial)
			.then_some(record.edges[0])
	}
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
const VERSION: u32 = 293;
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
		Self::new_seeded(memory, 0)
	}

	/// Starts an interpreter with a host-supplied seed for `Math.random`.
	pub fn new_seeded(
		memory: &'mem mut [u8],
		seed: u64,
	) -> Result<Self, MemoryError> {
		let mut heap = Heap::new(memory)?;
		let mut state = Record::new(Kind::Root);
		let [first, second] = intrinsic::initial_seed(seed);
		state.set_number(0, first);
		state.set_number(8, second);
		let root = heap.allocate(state)?;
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
		handle
			.resolve(&self.heap, self.instance)
			.map(|_| self.heap.read(handle.slot))
			.ok_or(ObjectError::InvalidHandle)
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
		if record.kind != Kind::Root
			|| (record.number(0) | record.number(8)) == 0
			|| (record.edges[evaluation::JOB] != Id::NONE
				&& heap
					.get(record.edges[evaluation::JOB])
					.is_none_or(|job| job.kind != Kind::Evaluation))
		{
			return Err(SnapshotError::Malformed);
		}
		let graph = record.edges[module::GRAPH];
		let entry = record.edges[evaluation::JOB];
		if graph == Id::NONE {
			if entry != Id::NONE {
				return Err(SnapshotError::Malformed);
			}
		} else if entry == Id::NONE
			|| heap
				.get(graph)
				.is_none_or(|graph| graph.kind != Kind::ModuleGraph)
		{
			return Err(SnapshotError::Malformed);
		}
		if !promise::valid_pending(&heap, record) {
			return Err(SnapshotError::Malformed);
		}
		let mut remaining = count - 1;
		let mut next = record.edges[0];
		while next != Id::NONE {
			let entry = heap.read(next);
			if remaining == 0
				|| entry.kind != Kind::SnapshotKey
				|| object::from_id(&heap, entry.edges[0]).is_none()
			{
				return Err(SnapshotError::Malformed);
			}
			remaining -= 1;
			next = entry.edges[1];
		}
		remaining = count - 1;
		next = record.edges[native::GLOBALS];
		while next != Id::NONE {
			let entry = heap.read(next);
			if remaining == 0
				|| entry.kind != Kind::Global
				|| !native::valid(&heap, entry)
			{
				return Err(SnapshotError::Malformed);
			}
			remaining -= 1;
			next = entry.edges[0];
		}
		let mut has_registry = false;
		let mut has_reaction = false;
		let mut has_symbol_intern = false;
		let mut well_known_symbols = 0;
		for index in 2..=count {
			let id = Id::new(index);
			if let Some(record) = heap.get(id) {
				let valid = match record.kind {
					Kind::Root => false,
					Kind::Realm => object::valid_realm(&heap, record),
					Kind::ClassHeritage | Kind::ClassElement => {
						class::valid(&heap, record)
					}
					Kind::SuperReference
					| Kind::ClassElementState
					| Kind::TemplateFrame => evaluation::valid(&heap, record),
					Kind::HasInstance => {
						evaluation::valid_instance(&heap, record)
					}
					Kind::Completion | Kind::Branch => {
						evaluation::valid(&heap, record)
					}
					Kind::LexicalReceiver => {
						lexical::valid_receiver(&heap, record)
					}
					Kind::RealmExtras => {
						object::valid_realm_extras(&heap, record)
					}
					Kind::BuiltinRegistry => {
						object::valid_builtin_registry(&heap, record)
					}
					Kind::BuiltinObject => object::valid_builtin(&heap, record),
					Kind::PropertyKeys => property_keys::valid(&heap, record),
					Kind::Iteration => iteration::valid(&heap, record),
					Kind::IteratorPrototypes => {
						iterator_object::valid_prototypes(&heap, record)
					}
					Kind::IteratorHelperPrototypes => {
						iterator_constructor::valid_helper_prototypes(
							&heap, record,
						)
					}
					Kind::IteratorLimit => {
						iterator_helper::limit::valid(&heap, record)
					}
					Kind::IteratorHelper => {
						iterator_helper::valid(&heap, record)
					}
					Kind::IteratorConsumer => {
						iterator_consumer::valid(&heap, record)
					}
					Kind::IteratorFrom => {
						iterator_constructor::valid(&heap, record)
					}
					Kind::IteratorProtocol => {
						iterator_protocol::valid(&heap, record)
					}
					Kind::ArrayJoin => array_join::valid(&heap, record),
					Kind::ArrayTraversal => {
						array_traversal::valid(&heap, record)
					}
					Kind::ArrayOutput => array_output::valid(&heap, record),
					Kind::Coercion => coercion::valid(&heap, record),
					Kind::OwnValues => own_values::valid(&heap, record),
					Kind::ObjectTag => object_tag::valid(&heap, record),
					Kind::ObjectAssign => object_assign::valid(&heap, record),
					Kind::GroupBy => collection::group_by::valid(&heap, record),
					Kind::SetOperation => {
						collection::set_operation::valid(&heap, record)
					}
					Kind::SetLike => {
						collection::set_operation::valid_like(&heap, record)
					}
					Kind::UriConversion => uri::valid(&heap, record),
					Kind::ArrayBuild => array_build::valid(&heap, record),
					Kind::ArrayMutation => array_mutation::valid(&heap, record),
					Kind::ArrayPush => array_push::valid(&heap, record),
					Kind::ArrayReorder => array_reorder::valid(&heap, record),
					Kind::ArraySort | Kind::ArrayMerge => {
						array_sort::valid(&heap, record)
					}
					Kind::ArrayFlatten | Kind::ArrayFlattenSource => {
						array_flatten::valid(&heap, record)
					}
					Kind::BigInt
					| Kind::BigIntLimbs
					| Kind::BigIntParse
					| Kind::BigIntCompare => bigint::valid(&heap, record),
					Kind::BigIntSum => bigint::valid(&heap, record),
					Kind::BigIntFormat => bigint::format::valid(&heap, record),
					Kind::BigIntMultiply => {
						bigint::multiply::valid(&heap, record)
					}
					Kind::BigIntPower => bigint::power::valid(&heap, record),
					Kind::BigIntDivide => bigint::divide::valid(&heap, record),
					Kind::BigIntDivisionCursors => {
						bigint::divide::valid_cursors(&heap, record)
					}
					Kind::BigIntBitwise => {
						bigint::bitwise::valid(&heap, record)
					}
					Kind::BigIntShift => bigint::shift::valid(&heap, record),
					Kind::BigIntTruncate => {
						bigint::truncate::valid(&heap, record)
					}
					Kind::BindingObject => binding_object::valid(&heap, record),
					Kind::ParameterAccess => lexical::valid(&heap, record),
					Kind::ArrayLengthChange => {
						array_length::valid(&heap, record)
					}
					Kind::Symbol
					| Kind::SymbolRegistry
					| Kind::SymbolIntern
					| Kind::SymbolString => symbol::valid(&heap, record),
					Kind::ApplyArguments => {
						apply_arguments::valid(&heap, record)
					}
					Kind::BoundFunction | Kind::BoundCall => {
						bound::valid(&heap, record)
					}
					Kind::NamespaceKeys
					| Kind::NamespaceKeyFrame
					| Kind::NamespaceKey => namespace_keys::valid(&heap, record),
					Kind::PropertyDefinition => {
						property_definition::valid(&heap, record)
					}
					Kind::BulkDefinitions => {
						bulk_definitions::valid(&heap, record)
					}
					Kind::JsonKeys => {
						json_stringify::keys::valid(&heap, record)
					}
					Kind::JsonRevive | Kind::JsonReviveFrame => {
						json_revive::valid(&heap, record)
					}
					Kind::JsonStringify | Kind::JsonFrame => {
						json_stringify::valid(&heap, record)
					}
					Kind::Source
					| Kind::Lexer
					| Kind::Token
					| Kind::NumericString => syntax::valid(&heap, record),
					Kind::Compiler
					| Kind::Task
					| Kind::Instruction
					| Kind::CompilerContext
					| Kind::CompilerScope => compiler::valid(&heap, record),
					Kind::PrivateCompile
					| Kind::PrivateContext
					| Kind::PrivateCheck => compiler::valid_private(&heap, record),
					Kind::RegExpProgram
					| Kind::RegExpCompile
					| Kind::RegExpGroup
					| Kind::RegExpInstruction
					| Kind::RegExpRange
					| Kind::RegExpMatch
					| Kind::RegExpPosition
					| Kind::RegExpIteration
					| Kind::RegExpCapture
					| Kind::RegExpSetCompile
					| Kind::RegExpSetExpression
					| Kind::RegExpSetMatch
					| Kind::RegExpSetString
					| Kind::RegExpSetUnit
					| Kind::RegExpSetCandidate
					| Kind::RegExpSetEndpoint
					| Kind::RegExpResult
					| Kind::RegExpName
					| Kind::RegExpNameCompile
					| Kind::RegExpNameCheck
					| Kind::RegExpNameUpdate
					| Kind::RegExpOperation
					| Kind::RegExpInstance => regexp::valid(&heap, record),
					Kind::Global | Kind::Native => native::valid(&heap, record),
					Kind::ModuleGraph
					| Kind::Module
					| Kind::ModuleParent
					| Kind::ModuleTask
					| Kind::Import
					| Kind::ImportName
					| Kind::ImportAttributes
					| Kind::ImportAttribute
					| Kind::LoadQueue
					| Kind::LoadNode => module::valid(&heap, record),
					Kind::Promise
					| Kind::HostCompletion
					| Kind::PromiseResolver => promise::valid(&heap, record),
					Kind::PromiseCombinator => combinator::valid(&heap, record),
					Kind::PromiseCombinatorGroup => {
						combinator::valid_group(&heap, record)
					}
					Kind::PromiseCombinatorElement => {
						combinator::valid_element(&heap, record)
					}
					Kind::ThenableLookup => thenable::valid(&heap, record),
					Kind::ImportOptions => import_options::valid(&heap, record),
					Kind::ExportResolution
					| Kind::ExportFrame
					| Kind::ExportVisit => export_resolution::valid(&heap, record),
					Kind::Declaration
					| Kind::Environment
					| Kind::Binding
					| Kind::ScopeSetup => lexical::valid(&heap, record),
					Kind::ExportSearch
					| Kind::ExportAlias
					| Kind::ExportValidation => linking::valid(&heap, record),
					Kind::Reaction | Kind::ReactionQueue => {
						reaction::valid(&heap, record)
					}
					Kind::Array
					| Kind::ArrayItem
					| Kind::ArraySearch
					| Kind::ArraySpread => array::valid(&heap, record),
					Kind::ArrayBuffer
					| Kind::Bytes
					| Kind::TypedArray
					| Kind::BufferBuilder
					| Kind::BufferResize
					| Kind::BufferTransfer
					| Kind::ByteAccess => buffer::valid(&heap, record),
					Kind::BufferSlice => buffer_slice::valid(&heap, record),
					Kind::ArrayConcat => array_concat::valid(&heap, record),
					Kind::TypedArrayInput => {
						typed_array_input::valid(&heap, record)
					}
					Kind::TypedArrayOf => typed_array_of::valid(&heap, record),
					Kind::TypedArrayFrom => {
						typed_array_from::valid(&heap, record)
					}
					Kind::TypedArraySet => {
						typed_array_set::valid(&heap, record)
					}
					Kind::TypedArrayFill => {
						typed_array_fill::valid(&heap, record)
					}
					Kind::TypedArrayRange => {
						typed_array_range::valid(&heap, record)
					}
					Kind::TypedArrayCopyWithin => {
						typed_array_copy_within::valid(&heap, record)
					}
					Kind::GeneratorContext => generator::valid(&heap, record),
					Kind::GeneratorMethod => {
						generator::valid_method(&heap, record)
					}
					Kind::GeneratorDelegation => {
						generator_delegation::valid(&heap, record)
					}
					Kind::AsyncGenerator | Kind::AsyncGeneratorRequest => {
						async_generator::valid(&heap, record)
					}
					Kind::DateObject => date::valid(record),
					Kind::Object
					| Kind::Property
					| Kind::PropertySearch
					| Kind::Accessor => object::valid(&heap, record),
					Kind::Text
					| Kind::TextBuilder
					| Kind::TextCompare
					| Kind::TextAccess => text::valid(&heap, record),
					Kind::StringIndex => string_index::valid(&heap, record),
					Kind::StringUnicode => string_unicode::valid(&heap, record),
					Kind::StringNormalize => {
						string_normalize::valid(&heap, record)
					}
					Kind::StringNormalizeMark => {
						string_normalize::valid_mark(&heap, record)
					}
					Kind::StringCompare => string_compare::valid(&heap, record),
					Kind::StringReplace | Kind::StringReplaceLiteral => {
						string_replace::valid(&heap, record)
					}
					Kind::RegExpReplace
					| Kind::RegExpReplaceRender
					| Kind::RegExpReplaceMatch
					| Kind::RegExpReplaceTemplate => regexp::replace::valid(&heap, record),
					Kind::RegExpSpecies
					| Kind::RegExpSplit
					| Kind::RegExpSplitCursor
					| Kind::RegExpMatchAll
					| Kind::RegExpIterator
					| Kind::StringMatchAll => regexp::derived::valid(&heap, record),
					Kind::StringSearch => string_search::valid(&heap, record),
					Kind::TextMatch => text_match::valid(&heap, record),
					Kind::StringSplit => string_split::valid(&heap, record),
					Kind::Collection
					| Kind::CollectionEntry
					| Kind::CollectionOperation => collection::valid(&heap, id, record),
					Kind::WeakKeyBranch | Kind::WeakKeyEntry => {
						collection::weak_keys::valid(&heap, id, record)
					}
					Kind::CollectionCursor => {
						collection::iterator::valid(&heap, record)
					}
					Kind::DateCalendar => date::valid_calendar(&heap, record),
					Kind::DateSetter => date::setter::valid(&heap, record),
					Kind::CollectionInput => {
						collection_input::valid(&heap, record)
					}
					Kind::StringRaw => string_raw::valid(&heap, record),
					Kind::StringCodeUnits => {
						string_code_units::valid(&heap, record)
					}
					Kind::StringAssembly => {
						string_assembly::valid(&heap, record)
					}
					Kind::DataView | Kind::DataViewOperation => {
						data_view::valid(&heap, record)
					}
					Kind::TemplateSite | Kind::TemplateFragment => {
						template::valid(&heap, record)
					}
					Kind::Generated => generated::valid(&heap, record),
					Kind::Evaluation
					| Kind::Operand
					| Kind::Code
					| Kind::Activation
					| Kind::Function
					| Kind::Handler
					| Kind::ErrorObject => evaluation::valid(&heap, record),
					Kind::ErrorString => error::string::valid(&heap, record),
					Kind::ErrorInit => error::init::valid(&heap, record),
					Kind::PromiseCapability => {
						promise::capability::valid(&heap, record)
					}
					Kind::PromiseStatic => {
						promise::statics::valid(&heap, record)
					}
					Kind::PromiseSpecies => {
						promise::species::valid(&heap, record)
					}
					Kind::PromiseFinallyContext => {
						promise::finally::valid(&heap, record)
					}
					Kind::Proxy | Kind::ProxyRevoker => {
						proxy::valid(&heap, record)
					}
					Kind::ProxyGet => proxy::get::valid(&heap, record),
					Kind::ProxyCall => proxy::call::valid(&heap, record),
					Kind::ProxyPrototype => {
						proxy::prototype::valid(&heap, record)
					}
					Kind::ProxyDescriptor | Kind::ProxyDescriptorFields => {
						proxy::descriptor::valid(&heap, record)
					}
					Kind::ProxySet => proxy::set::valid(&heap, record),
					Kind::ProxyDefine => proxy::define::valid(&heap, record),
					Kind::ProxyKeys | Kind::ProxyKeysCursor => {
						proxy::keys::valid(&heap, record)
					}
					Kind::ProxyIntegrity => {
						proxy_integrity::valid(&heap, record)
					}
					Kind::Registry
					| Kind::Registration
					| Kind::RegistryLink
					| Kind::CleanupQueue => finalizer::valid(&heap, record),
					Kind::Weak | Kind::KeepAlive => weak::valid(&heap, record),
					Kind::Handle | Kind::SnapshotKey => true,
				};
				if !valid {
					return Err(SnapshotError::Malformed);
				}
				if record.kind == Kind::Handle {
					heap.write(id, Record::new(Kind::Handle));
				} else if record.kind == Kind::Import {
					module::reissue(&mut heap, id, record);
				}
				has_registry |= record.kind == Kind::Registry;
				has_reaction |= record.kind == Kind::Reaction;
				has_symbol_intern |= record.kind == Kind::SymbolIntern;
				well_known_symbols += u32::from(symbol::is_well_known(record));
				match record.kind {
					Kind::Realm => {
						if !heap.attach_realm(id) {
							return Err(SnapshotError::Malformed);
						}
					}
					Kind::SymbolRegistry => {
						if !heap.attach_symbol_registry(id) {
							return Err(SnapshotError::Malformed);
						}
					}
					Kind::CleanupQueue => {
						if !heap.attach_cleanup(id) {
							return Err(SnapshotError::Malformed);
						}
					}
					Kind::ReactionQueue => {
						if !heap.attach_reactions(id) {
							return Err(SnapshotError::Malformed);
						}
					}
					_ => heap.pin(id, false),
				}
			}
		}
		if has_registry && heap.cleanup() == Id::NONE {
			return Err(SnapshotError::Malformed);
		}
		if (has_symbol_intern && heap.symbol_registry() == Id::NONE)
			|| !symbol::valid_registry(&heap, well_known_symbols)
		{
			return Err(SnapshotError::Malformed);
		}
		let priority = reaction::priority(&heap);
		if (has_reaction && heap.reactions() == Id::NONE)
			|| heap
				.get(graph)
				.map_or(heap.reactions() != Id::NONE, |graph| {
					!module::valid_graph(&heap, graph, entry, priority)
				}) {
			return Err(SnapshotError::Malformed);
		}
		heap.pin(root, true);
		Ok(Self::from_heap(heap, root))
	}
}

#[test]
fn truncated_modulo_matches_floating_point_reduction() {
	let mut seed = 0x12345678_u64;
	for _ in 0..20_000 {
		seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
		let x = f64::from_bits(seed);
		for bits in [5, 8, 16, 32] {
			let modulus = 1_i64 << bits;
			assert_eq!(
				truncated_modulo(x, bits),
				((x % modulus as f64) as i64).rem_euclid(modulus) as u32
			);
		}
	}
}
