use core::num::NonZeroU64;

use crate::heap::{Heap, Id, Kind, Record};
use crate::intrinsic::{self, Builtin};
use crate::iterator_object;
use crate::lexical;
use crate::own_values;
use crate::{
	HostCompletionId, HostValue, Interpreter, MemoryError, ObjectHandle, Value,
	object, promise, syntax,
};
use crate::{ScriptError, evaluation};
use crate::{array, buffer, compiler::Op, date};
use crate::{finalizer, generated, math, property_keys, weak};

pub(crate) const GLOBALS: usize = 2;
const ARGUMENTS: usize = 0;
const GLOBAL: usize = 1;
const NAME_CURSOR: usize = 2;
const GLOBAL_CURSOR: usize = 3;
const RESULT: usize = 4;

const PHASE: usize = 0;
const NAME_OFFSET: usize = 1;
const GLOBAL_OFFSET: usize = 2;
const RESUME: usize = 3;
const LEFT: usize = 4;
pub(crate) const BINDING: usize = 8;
const STATE: usize = 16;
const BUILTIN: usize = 32;
const BUILTIN_DIRECT: usize = NAME_OFFSET;
const LOOKUP_GLOBALS: usize = 34;
const CONSTRUCT: usize = 35;

const GATHER: u8 = 0;
const FIND: u8 = 1;
const COMPARE: u8 = 2;
const INVOKE: u8 = 3;
const SEEK_CALLBACK: u8 = 4;
const INVOKE_BUILTIN: u8 = 5;
const INVOKE_SCRIPT: u8 = 6;
const SCRIPT_RETURNED: u8 = 7;
const RESERVE_COMPLETION: u8 = 8;
const GENERATING: u8 = 9;
const FOLLOW_BINDING: u8 = 10;
const CREATE_SCRIPT_RECEIVER: u8 = 11;
const GATHER_SPREAD: u8 = 12;
const GLOBAL_PROPERTY: u8 = 13;
const CALL_WITH_THIS: u8 = 14;
const APPLY_ARGUMENTS: u8 = 15;
const BIND_FUNCTION: u8 = 16;
const CALL_BOUND: u8 = 17;
const CREATE_OBJECT_RECEIVER: u8 = 18;
const APPLY_CONSTRUCT: u8 = 19;

const BIND_INIT: u8 = 0;
const BIND_COUNT: u8 = 1;
const BIND_CHECK_LENGTH: u8 = 2;
const BIND_WAIT_HAS_LENGTH: u8 = 3;
const BIND_READ_LENGTH: u8 = 4;
const BIND_WAIT_LENGTH: u8 = 5;
const BIND_READ_NAME: u8 = 6;
const BIND_WAIT_NAME: u8 = 7;
const BIND_BUILD_NAME: u8 = 8;

const INTEGRITY_INDICES: u8 = 1;
const INTEGRITY_PROPERTIES: u8 = 2;
const READ_BUFFER_MAXIMUM: u8 = 1;
const CONVERT_BUFFER_MAXIMUM: u8 = 2;

fn frame_builtin(frame: Record) -> Option<Builtin> {
	Builtin::decode(u16::from_le_bytes(
		frame.data[BUILTIN..BUILTIN + 2].try_into().unwrap(),
	))
}

fn set_frame_builtin(frame: &mut Record, builtin: Builtin) {
	frame.data[BUILTIN..BUILTIN + 2]
		.copy_from_slice(&(builtin as u16).to_le_bytes());
}

pub(crate) fn prepare_property_target(
	heap: &mut Heap<'_>,
	frame: Id,
) -> Result<bool, MemoryError> {
	let frame = heap.read(frame);
	if frame.data[PHASE] != INVOKE_BUILTIN {
		return Ok(false);
	}
	let builtin = frame_builtin(frame);
	let target = match builtin {
		Some(
			Builtin::HasOwnProperty
			| Builtin::PropertyIsEnumerable
			| Builtin::ObjectIsPrototypeOf
			| Builtin::ObjectToString
			| Builtin::ObjectValueOf,
		) => frame.edges[GLOBAL],
		Some(
			Builtin::ObjectCreate
			| Builtin::ObjectAssign
			| Builtin::ObjectGetPrototypeOf
			| Builtin::ReflectGetPrototypeOf
			| Builtin::ObjectSetPrototypeOf
			| Builtin::ReflectSetPrototypeOf
			| Builtin::ObjectHasOwn
			| Builtin::ReflectHas
			| Builtin::ObjectKeys
			| Builtin::ObjectValues
			| Builtin::ObjectEntries
			| Builtin::ObjectGetOwnPropertyNames
			| Builtin::ObjectGetOwnPropertySymbols
			| Builtin::ReflectOwnKeys
			| Builtin::ObjectGetOwnPropertyDescriptor
			| Builtin::ReflectGetOwnPropertyDescriptor
			| Builtin::ObjectGetOwnPropertyDescriptors
			| Builtin::ObjectDefineProperty
			| Builtin::ReflectDefineProperty
			| Builtin::ObjectDefineProperties
			| Builtin::ReflectDeleteProperty
			| Builtin::ObjectPreventExtensions
			| Builtin::ReflectPreventExtensions
			| Builtin::ObjectIsExtensible
			| Builtin::ReflectIsExtensible
			| Builtin::ObjectSeal
			| Builtin::ObjectFreeze
			| Builtin::ObjectIsSealed
			| Builtin::ObjectIsFrozen,
		) => frame.edges[ARGUMENTS],
		_ => return Ok(false),
	};
	if materialize_target(heap, target)? {
		return Ok(true);
	}
	let extra = match builtin {
		Some(
			Builtin::ObjectSetPrototypeOf | Builtin::ReflectSetPrototypeOf,
		) => heap.get(target).map_or(Id::NONE, |value| value.edges[0]),
		Some(Builtin::ObjectIsPrototypeOf) => frame.edges[ARGUMENTS],
		_ => Id::NONE,
	};
	materialize_target(heap, extra)
}

fn materialize_target(
	heap: &mut Heap<'_>,
	target: Id,
) -> Result<bool, MemoryError> {
	let Some(value) = heap.get(target) else {
		return Ok(false);
	};
	if value.data[0] == intrinsic::ORDINARY_OBJECT {
		crate::builtin_namespace::populate(heap, value.edges[1])?;
	}
	if Builtin::from_operand(value) == Some(Builtin::Object)
		&& value.edges[1] == Id::NONE
	{
		let id = object::object_constructor(heap)?;
		let mut resolved = object::from_id(heap, id).unwrap();
		resolved.edges[0] = value.edges[0];
		heap.write(target, resolved);
		return Ok(true);
	}
	let resolved = intrinsic::materialize_method_owner(heap, value)?;
	if resolved.edges[1] == value.edges[1] {
		return Ok(false);
	}
	heap.write(target, resolved);
	Ok(true)
}

/// Stable identifier of a native implementation.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct BindingId(pub u64);

/// Native continuation state, encoded by the binding in portable bytes.
pub type NativeState = [u8; 16];

/// A guest-visible name could not be installed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DefineNativeError {
	InvalidName,
	InvalidHandle,
	Memory(MemoryError),
}

impl From<MemoryError> for DefineNativeError {
	fn from(error: MemoryError) -> Self {
		Self::Memory(error)
	}
}

/// The action taken by a completed native step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NativeAction {
	Continue(NativeState),
	/// Calls a JavaScript function argument and resumes with its completion.
	CallArgument {
		index: u32,
		state: NativeState,
	},
	Return(Value),
	ReturnObject(ObjectHandle),
	/// Returns a promise to be resolved through the frame's completion ID.
	ReturnPromise,
	Throw(Value),
	PropagateException,
	IncompatibleContinuation,
}

/// Result and logical cost of one atomic native step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NativeStep {
	pub action: NativeAction,
	pub work: NonZeroU64,
}

/// A bounded native function implementation.
///
/// `max_step_work` declares the largest logical cost reported in one step.
/// The implementation must also bound the actual work it performs per step.
/// Continuations must use the binding's portable encoding across all targets
/// it supports. The first invocation receives zero-filled continuation bytes.
pub struct NativeBinding<C> {
	pub id: BindingId,
	pub max_step_work: NonZeroU64,
	pub step: fn(&mut C, NativeFrame<'_, '_>) -> NativeStep,
}

/// Completion delivered after a native frame calls back into JavaScript.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NativeResume {
	Return(Value),
	Throw(Value),
	Error(ScriptError),
	NotCallable,
}

/// The arguments and saved continuation of a native invocation.
pub struct NativeFrame<'view, 'mem> {
	heap: &'view Heap<'mem>,
	record: Record,
	instance: u64,
}

impl NativeFrame<'_, '_> {
	pub fn state(&self) -> NativeState {
		self.record.data[STATE..STATE + 16].try_into().unwrap()
	}

	/// Identifies a promise returned by this invocation.
	///
	/// The ID becomes pending when a step returns [`NativeAction::ReturnPromise`].
	pub fn completion_id(&self) -> HostCompletionId {
		promise::completion_id(&self.heap.read(self.record.edges[GLOBAL]))
	}

	/// Returns the completion delivered by the preceding JavaScript call.
	pub fn resume(&self) -> Option<NativeResume> {
		let result = || self.heap.read(self.record.edges[RESULT]);
		match self.record.data[RESUME] {
			0 => None,
			1 => Some(NativeResume::Return(Value::decode(&result()).unwrap())),
			2 => Some(
				evaluation::error_operand(self.heap, result()).map_or_else(
					|| NativeResume::Throw(Value::decode(&result()).unwrap()),
					NativeResume::Error,
				),
			),
			3 => Some(NativeResume::NotCallable),
			_ => unreachable!(),
		}
	}

	/// Reads one argument per iterator advance, in source order.
	pub fn arguments(&self) -> impl Iterator<Item = Value> + '_ {
		let mut next = self.record.edges[ARGUMENTS];
		core::iter::from_fn(move || {
			let record = self.heap.get(next)?;
			next = record.edges[0];
			Value::decode(&record)
		})
	}

	/// Borrows the UTF-16 units of a string argument without coercion.
	pub fn argument_utf16(
		&self,
		index: usize,
	) -> Option<impl Iterator<Item = u16> + '_> {
		let mut argument = self.heap.get(self.record.edges[ARGUMENTS])?;
		for _ in 0..index {
			argument = self.heap.get(argument.edges[0])?;
		}
		(argument.data[0] == intrinsic::TEXT).then(|| {
			crate::text::units(self.heap, self.heap.read(argument.edges[1]))
		})
	}

	/// Checks argument identity against a handle retained by this interpreter.
	pub fn argument_is_object(
		&self,
		index: usize,
		handle: ObjectHandle,
	) -> bool {
		let Some(object) = handle.resolve(self.heap, self.instance) else {
			return false;
		};
		let mut next = self.record.edges[ARGUMENTS];
		for _ in 0..index {
			let Some(operand) = self.heap.get(next) else {
				return false;
			};
			next = operand.edges[0];
		}
		self.heap.get(next).and_then(object::operand_id) == Some(object)
	}
}

impl Interpreter<'_> {
	/// Installs a guest-visible name for a native binding.
	///
	/// Implementations are lent to each evaluation tick via
	/// [`Self::step_with`]. The guest name and binding ID survive snapshots.
	pub fn define_native(
		&mut self,
		name: &str,
		binding: BindingId,
	) -> Result<(), DefineNativeError> {
		let mut global = Record::new(Kind::Global);
		global.set_number(BINDING, binding.0);
		self.install_global(name, global)
	}

	/// Exposes a primitive or retained object under a guest-visible name.
	pub fn define_global(
		&mut self,
		name: &str,
		value: HostValue,
	) -> Result<(), DefineNativeError> {
		let mut global = Record::new(Kind::Global);
		global.data[0] = 1;
		match value {
			HostValue::Primitive(value) => {
				let mut operand = Record::new(Kind::Operand);
				value.encode(&mut operand);
				global.data[24] = operand.data[7];
				global.set_number(16, operand.number(8));
			}
			HostValue::Object(handle) => {
				global.edges[2] = handle
					.resolve(&self.heap, self.instance)
					.ok_or(DefineNativeError::InvalidHandle)?;
			}
		}
		self.install_global(name, global)
	}

	fn install_global(
		&mut self,
		name: &str,
		mut global: Record,
	) -> Result<(), DefineNativeError> {
		if !identifier_name(name) {
			return Err(DefineNativeError::InvalidName);
		}
		let mut root = self.heap.read(self.root);
		let mut next = root.edges[GLOBALS];
		while let Some(current) = self.heap.get(next) {
			if same_name(&self.heap, &current, name) {
				global.edges[0] = current.edges[0];
				global.edges[1] = current.edges[1];
				global.set_word(LEFT, current.word(LEFT));
				self.heap.write(next, global);
				return Ok(());
			}
			next = current.edges[0];
		}
		let source = syntax::store_source(&mut self.heap, name, 1)?;
		global.edges[0] = root.edges[GLOBALS];
		global.edges[1] = source;
		global.set_word(LEFT, name.len() as u32);
		root.edges[GLOBALS] = self.heap.allocate(global)?;
		self.heap.write(self.root, root);
		Ok(())
	}
}

fn global_operand(heap: &Heap<'_>, global: Record) -> Option<Record> {
	if global.edges[2] != Id::NONE {
		return object::from_id(heap, global.edges[2]);
	}
	let mut operand = Record::new(Kind::Operand);
	match global.data[0] {
		0 => {
			operand.data[0] = intrinsic::NATIVE_FUNCTION;
			operand.set_number(16, global.number(BINDING));
		}
		1 => {
			operand.data[7] = global.data[24];
			operand.set_number(8, global.number(16));
			Value::decode(&operand)?;
		}
		_ => return None,
	}
	Some(operand)
}

fn identifier_name(name: &str) -> bool {
	fn start(byte: u8) -> bool {
		byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'$')
	}
	let mut bytes = name.bytes();
	bytes.next().is_some_and(start)
		&& bytes.all(|byte| start(byte) || byte.is_ascii_digit())
}

fn same_name(heap: &Heap<'_>, global: &Record, name: &str) -> bool {
	syntax::span_matches(
		heap,
		global.edges[1],
		0,
		global.word(LEFT),
		name.as_bytes(),
	)
}

#[derive(Clone, Copy)]
pub(crate) enum StringTarget {
	String,
	Wrapper,
	Symbol,
	RegisteredSymbol,
}

pub(crate) enum Outcome {
	Pending,
	GatherSpread,
	BindExplicitCall,
	ApplyArguments {
		source: Id,
		cursor: Id,
		reflect: bool,
	},
	StepBoundCall,
	StartGlobalProperty,
	FindGlobalProperty {
		object: Id,
		search: Id,
	},
	Resolved(Record),
	StaticText(&'static str),
	ReserveCompletion,
	BindHasOwnLength {
		target: Record,
	},
	BindReadLength {
		target: Record,
	},
	BindReadName {
		target: Record,
	},
	BindBuildName,
	StartGenerated(generated::Input),
	AdvanceGenerated(Id),
	CreateScriptReceiver {
		derived: bool,
	},
	InstanceCall {
		constructor: Record,
		value: Record,
	},
	StartProxyCall {
		function: Record,
		arguments: Id,
		new_target: Id,
		construct: bool,
	},
	ConstructFromPrototype(Id),
	Date {
		time: f64,
		method: Option<date::Method>,
	},
	ConvertBuiltinInput(Record, Op),
	AbstractIterator,
	IteratorConstructor,
	IteratorSetProperty {
		receiver: Record,
		value: Record,
		property: crate::iterator_constructor::Property,
		cursor: Id,
	},
	StartIteratorFrom(Id),
	InvalidIteratorCallback(Id),
	StartIteratorConsumer {
		method: crate::iterator_consumer::Method,
		receiver: Id,
		arguments: Id,
	},
	StepIteratorConsumer(Id),
	StartIteratorHelper {
		method: crate::iterator_helper::Method,
		receiver: Id,
		callback: Id,
	},
	ConvertIteratorLimit {
		method: crate::iterator_helper::Method,
		receiver: Id,
		limit: Record,
	},
	EnterIteratorHelper {
		state: Id,
		close: bool,
	},
	DoneIterator,
	StepIteratorHelper(Id),
	StepIteratorFrom(Id),
	IteratorWrappedNext {
		receiver: Record,
		method: Record,
	},
	IteratorWrappedReturn(Record),
	StartJsonRevive {
		value: Record,
		callback: Id,
	},
	StepJsonRevive(Id),
	DateInput {
		value: Record,
		construct: bool,
	},
	StartDatePrimitive {
		receiver: Record,
		hint: crate::coercion::Hint,
	},
	StepDatePrimitive(Id),
	StartDateSetter {
		backing: Id,
		method: u8,
		arguments: Id,
	},
	StepDateSetter(Id),
	DateToJson {
		receiver: Record,
		cursor: Id,
	},
	StartDateCalendar(Id),
	StartRegExp {
		operation: Builtin,
		variant: u8,
		arguments: Id,
		receiver: Id,
		constructing: bool,
	},
	StepRegExp(Id),
	StepDateCalendar {
		state: Id,
		utc: bool,
	},
	Weak {
		target: Id,
		keep: bool,
		construct: bool,
	},
	WeakRefConstruct {
		target: Id,
		custom: bool,
	},
	FinalizationRegistry(Record),
	FinalizationRegistryPrototype(Id),
	Register {
		registry: Id,
		target: Id,
		held: Record,
		token: Id,
	},
	Buffer(buffer::Request),
	BufferStep(Id),
	StartTypedArrayInput {
		source: Id,
		element: buffer::Element,
	},
	StepTypedArrayInput(Id),
	StartTypedArrayOf {
		constructor: Id,
		arguments: Id,
	},
	StepTypedArrayOf(Id),
	StartTypedArrayFrom {
		constructor: Id,
		arguments: Id,
	},
	StepTypedArrayFrom(Id),
	StartTypedArraySet {
		target: Id,
		source: Id,
	},
	StepTypedArraySet(Id),
	StartTypedArrayFill {
		target: Id,
		arguments: Id,
	},
	StepTypedArrayFill(Id),
	StartTypedArrayRange {
		target: Id,
		arguments: Id,
		slice: bool,
	},
	StepTypedArrayRange(Id),
	StartTypedArrayCopyWithin {
		view: Id,
		arguments: Id,
	},
	StepTypedArrayCopyWithin(Id),
	ResumeGenerator {
		context: Id,
		resume: crate::generator::Resume,
		value: Record,
	},
	ResumeAsyncGenerator {
		generator: Option<Id>,
		resume: crate::generator::Resume,
		value: Record,
	},
	StartBufferResize {
		target: Id,
		length: u32,
	},
	StepBufferResize(Id),
	StartBufferTransfer {
		source: Id,
		length: u32,
		maximum: Option<u32>,
	},
	StepBufferTransfer(Id),
	StartBufferSlice {
		source: Id,
		arguments: Id,
	},
	StepBufferSlice(Id),
	ReadBufferMaximum(Record),
	StartDataView {
		target: Id,
		arguments: Id,
		method: Option<u8>,
	},
	StepDataView(Id),
	WrapObject(Option<Record>),
	ConvertString {
		input: Option<Record>,
		target: StringTarget,
		coercion: Id,
	},
	StartSymbolString(Id),
	StepSymbolString(Id),
	StepSymbolIntern(Id),
	CreateWithPrototype {
		prototype: Id,
		properties: Option<Record>,
	},
	GetPrototypeOf {
		input: Record,
		box_strings: bool,
	},
	StartProxyPrototype {
		input: Id,
		prototype: Id,
		operation: crate::proxy::prototype::Operation,
	},
	IsPrototypeOf {
		receiver: Record,
		candidate: Record,
		cursor: Id,
	},
	HasProperty {
		owner: Id,
		key: Id,
		cursor: Id,
		own: bool,
		describe: bool,
		box_primitives: bool,
		enumerable: bool,
		key_first: bool,
	},
	ReflectGet {
		target: Id,
		key: Id,
		receiver: Id,
		cursor: Id,
	},
	ReflectSet {
		target: Id,
		key: Id,
		receiver: Id,
		value: Id,
		cursor: Id,
		check_receiver: bool,
	},
	StartPropertyKeys {
		input: Record,
		mode: property_keys::Mode,
	},
	DeleteProperty {
		owner: Id,
		key: Id,
		cursor: Id,
	},
	StepPropertyKeys(Id),
	NamespaceIntegrity {
		module: Id,
		cursor: Id,
		operation: Builtin,
	},
	StartPropertyValues {
		input: Record,
		mode: own_values::Mode,
	},
	StepPropertyValues(Id),
	StartBuiltinIterator {
		mode: iterator_object::Mode,
		input: Record,
	},
	AdvanceBuiltinIterator {
		input: Record,
		string: bool,
	},
	ObjectTag {
		input: Record,
		cursor: Id,
	},
	FunctionSource(Record),
	StartStringify(Id),
	StartArrayJoin {
		receiver: Record,
		separator: Record,
		typed: bool,
	},
	StepArrayJoin(Id),
	ArrayPop(Record),
	ArrayToString(Record),
	ObjectToLocaleString(Record),
	StartArrayToLocaleString {
		receiver: Record,
		typed: bool,
	},
	StartArrayTraversal {
		method: Builtin,
		receiver: Record,
		arguments: Id,
		typed: bool,
		prepared_slice: bool,
	},
	StepArrayTraversal(Id),
	StartArrayConcat {
		receiver: Record,
		arguments: Id,
	},
	StepArrayConcat(Id),
	StartArrayFlatten {
		receiver: Record,
		arguments: Id,
		mapped: bool,
	},
	StepArrayFlatten(Id),
	StartArrayBuild {
		constructor: Id,
		arguments: Id,
		variadic: bool,
	},
	StepArrayBuild(Id),
	StartArrayMutation {
		method: crate::array_mutation::Method,
		receiver: Record,
		arguments: Id,
		prepared_copy: bool,
	},
	StepArrayMutation(Id),
	StartArrayPush {
		receiver: Record,
		arguments: Id,
	},
	StepArrayPush(Id),
	StartArrayReorder {
		method: Builtin,
		receiver: Record,
		arguments: Id,
		typed: bool,
	},
	StepArrayReorder(Id),
	StartArraySort {
		receiver: Record,
		comparator: Id,
		copy: bool,
		typed: bool,
	},
	StepArraySort(Id),
	StartCollection {
		flavor: crate::collection::Flavor,
		input: Id,
	},
	StartObjectFromEntries(Id),
	StartGroupBy {
		input: Id,
		callback: Id,
		object_keys: bool,
	},
	StepGroupBy(Id),
	StartSetOperation {
		method: crate::collection::set_operation::Method,
		source: Id,
		other: Id,
	},
	StepSetOperation(Id),
	StepCollectionInput(Id),
	StartCollectionMethod {
		method: crate::collection::Method,
		receiver: Id,
		collection: Id,
		arguments: Id,
	},
	StepCollectionMethod(Id),
	CreateCollectionIterator {
		receiver: Id,
		collection: Id,
		flavor: crate::collection::Flavor,
		projection: crate::collection::iterator::Projection,
	},
	StepCollectionIterator(Id),
	StartCollectionForEach {
		receiver: Id,
		collection: Id,
		flavor: crate::collection::Flavor,
		callback: Id,
	},
	StepCollectionForEach(Id),
	StartStringIndex {
		method: Builtin,
		receiver: Id,
		argument: Id,
	},
	StepStringIndex(Id),
	StartStringSearch {
		method: Builtin,
		receiver: Id,
		argument: Id,
	},
	StepStringSearch(Id),
	StartStringSplit {
		receiver: Id,
		arguments: Id,
	},
	StepStringSplit(Id),
	StartStringAssembly {
		method: Builtin,
		receiver: Id,
		arguments: Id,
	},
	StepStringAssembly(Id),
	StartStringUnicode {
		receiver: Id,
		mode: crate::string_unicode::Mode,
	},
	StepStringUnicode(Id),
	StartStringNormalize {
		receiver: Id,
		arguments: Id,
	},
	StepStringNormalize(Id),
	StartStringCompare {
		receiver: Id,
		arguments: Id,
	},
	StepStringCompare(Id),
	StartStringReplace {
		receiver: Id,
		arguments: Id,
		all: bool,
	},
	StepStringReplace(Id),
	StartRegExpReplace {
		receiver: Id,
		arguments: Id,
	},
	StepRegExpReplace(Id),
	StartRegExpDerived {
		method: Builtin,
		receiver: Id,
		arguments: Id,
	},
	EnterRegExpIterator(Id),
	StepRegExpDerived(Id),
	StartErrorString(Id),
	StepErrorString(Id),
	StartStringRaw(Id),
	StepStringRaw(Id),
	StartStringCodeUnits {
		arguments: Id,
		code_points: bool,
	},
	StepStringCodeUnits(Id),
	StepStringify(Id),
	StartPropertyDefinition {
		arguments: Id,
		cursor: Id,
		reflect: bool,
	},
	StartBulkDefinitions {
		target: Id,
		source: Record,
	},
	StepBulkDefinitions(Id),
	StartObjectAssign(Record),
	StepObjectAssign(Id),
	StartProxyIntegrity {
		input: Record,
		operation: Builtin,
	},
	StepProxyIntegrity(Id),
	StepPropertyDefinition {
		state: Id,
		reflect: bool,
	},
	BoxedScalar(Value),
	NumberText {
		value: f64,
		format: crate::number::Format,
	},
	StartNumberConversion(Id),
	StartParseFloat(Id),
	StartUriConversion {
		text: Id,
		mode: crate::uri::Mode,
	},
	StepUriConversion(Id),
	ConvertParseIntRadix {
		text: Id,
		radix: Id,
	},
	StartNumberCoercion(Record),
	StepNumberCoercion(Id),
	StartTextComparison {
		left: Id,
		right: Id,
	},
	StartBigIntComparison {
		left: Id,
		right: Id,
	},
	ConvertBigInt {
		input: Record,
		cursor: Id,
		width: Option<(u64, bool)>,
	},
	StartBigIntFormat {
		value: Id,
		radix: u8,
	},
	StepBigIntFormat(Id),
	ArrayRange,
	ArrayBegin {
		length: u32,
		items: Id,
	},
	ArrayAppend {
		target: Id,
		value: Record,
	},
	StartPromiseStatic {
		method: crate::promise::statics::Method,
		constructor: Id,
		input: Id,
	},
	StepPromiseStatic(Id),
	StartPromiseSpecies {
		receiver: Id,
		finally: bool,
	},
	StepPromiseSpecies {
		state: Id,
		receiver: Record,
		arguments: Id,
	},
	PromiseFinallyCallback {
		context: Id,
		value: Id,
		reject: bool,
	},
	PromiseDefaultResult {
		value: Record,
		reject: bool,
	},
	ContinueThenable {
		lookup: Id,
		return_promise: bool,
	},
	PromiseReaction {
		origin: Id,
		arguments: Id,
	},
	PromiseCatch {
		receiver: Record,
		callback: Record,
	},
	PromiseExecutor(Record),
	CreateProxy {
		target: Record,
		handler: Record,
		revocable: bool,
	},
	StartProxyExtensibility {
		input: Id,
		method: crate::proxy::Extensibility,
	},
	StartCombinator {
		constructor: Id,
		input: Id,
		mode: crate::combinator::Mode,
	},
	AdvanceCombinator(Id),
	SettleCombinatorElement {
		element: Id,
		value: Record,
		reject: bool,
	},
	PromiseSettlement {
		resolver: Id,
		value: Record,
		reject: bool,
	},
	StartErrorInit {
		class: crate::error::Class,
		arguments: Id,
	},
	StepErrorInit(Id),
	Binding(Id),
	Call {
		code: Id,
		scope: Id,
		asynchronous: bool,
	},
	Return(Value),
	Throw(Record),
	Incompatible(BindingId),
	WorkLimit(BindingId),
	InvalidObject(BindingId),
	UnknownName,
	UninitializedReceiver,
	NotCallable,
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	instruction: Record,
	scope: Option<Id>,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut frame = Record::new(Kind::Native);
	frame.edges[RESULT] = heap.allocate(Record::new(Kind::Operand))?;
	if let Some(scope) = scope {
		frame.edges[ARGUMENTS] = scope;
		frame.data[PHASE] = FIND;
	} else {
		frame.set_word(LEFT, instruction.word(20));
		frame.data[CONSTRUCT] =
			u8::from(instruction.data[0] == Op::Construct as u8);
	}
	heap.allocate(frame)
}

pub(crate) fn start_with_arguments(
	heap: &mut Heap<'_>,
	arguments: Id,
) -> Result<Id, MemoryError> {
	heap.require(2)?;
	let mut frame = Record::new(Kind::Native);
	frame.edges[ARGUMENTS] = arguments;
	frame.edges[RESULT] = heap.allocate(Record::new(Kind::Operand))?;
	heap.allocate(frame)
}

pub(crate) struct HostTick<'tick, C> {
	pub(crate) root: Id,
	pub(crate) instance: u64,
	pub(crate) context: &'tick mut C,
	pub(crate) bindings: &'tick [NativeBinding<C>],
	pub(crate) clock: &'tick mut dyn FnMut() -> i64,
}

pub(crate) fn step<C>(
	heap: &mut Heap<'_>,
	frame_id: Id,
	stack: &mut Id,
	instruction: Record,
	kept: Id,
	host: &mut HostTick<'_, C>,
) -> (Outcome, u64) {
	let mut frame = heap.read(frame_id);
	match frame.data[PHASE] {
		GATHER if frame.word(LEFT) != 0 => {
			let mut operand = heap.read(*stack);
			let next = operand.edges[0];
			if operand.data[intrinsic::SPREAD_ARGUMENT] == 0 {
				intrinsic::detach_receiver(&mut operand);
				operand.edges[0] = frame.edges[ARGUMENTS];
				heap.write(*stack, operand);
				frame.edges[ARGUMENTS] = *stack;
			} else {
				let tail = array::last_item(heap.read(operand.edges[1]));
				if tail != Id::NONE {
					frame.edges[NAME_CURSOR] = tail;
					frame.data[PHASE] = GATHER_SPREAD;
				}
			}
			*stack = next;
			frame.set_word(LEFT, frame.word(LEFT) - 1);
		}
		GATHER => {
			let function = heap.read(*stack);
			*stack = function.edges[0];
			if function.data[0] == intrinsic::PROXY {
				let construct = frame.data[CONSTRUCT] != 0;
				let supported = if construct {
					intrinsic::constructable(heap, function)
				} else {
					intrinsic::callable(function)
				};
				return (
					if supported {
						Outcome::StartProxyCall {
							function,
							arguments: frame.edges[ARGUMENTS],
							new_target: frame.edges[GLOBAL],
							construct,
						}
					} else {
						Outcome::NotCallable
					},
					1,
				);
			}
			if frame.data[CONSTRUCT] != 0 && frame.edges[GLOBAL] != Id::NONE {
				if Builtin::from_operand(function) == Some(Builtin::Object) {
					frame.data[PHASE] = CREATE_OBJECT_RECEIVER;
					heap.write(frame_id, frame);
					return (Outcome::Pending, 1);
				}
				if function.data[0] != intrinsic::SCRIPT_FUNCTION
					&& !intrinsic::is_bound(function)
					&& !Builtin::from_operand(function)
						.is_some_and(Builtin::uses_new_target)
				{
					return (Outcome::NotCallable, 1);
				}
			}
			match function.data[0] {
				intrinsic::NATIVE_FUNCTION if frame.data[CONSTRUCT] == 0 => {
					frame.set_number(BINDING, function.number(16));
					frame.data[PHASE] = RESERVE_COMPLETION;
				}
				intrinsic::BUILTIN_FUNCTION
					if intrinsic::explicit_call(function).is_some()
						&& frame.data[CONSTRUCT] == 0 =>
				{
					let target_id = function.edges[intrinsic::SCRIPT_RECEIVER];
					if target_id == Id::NONE {
						return (Outcome::NotCallable, 1);
					}
					frame.edges[NAME_CURSOR] = target_id;
					frame.data[PHASE] =
						match intrinsic::explicit_call(function).unwrap() {
							Builtin::FunctionApply => APPLY_ARGUMENTS,
							Builtin::FunctionBind => BIND_FUNCTION,
							_ => CALL_WITH_THIS,
						};
				}
				intrinsic::BUILTIN_FUNCTION
					if intrinsic::is_bound(function) =>
				{
					if frame.data[CONSTRUCT] != 0
						&& !intrinsic::constructable(heap, function)
					{
						return (Outcome::NotCallable, 1);
					}
					if frame.data[CONSTRUCT] != 0
						&& frame.edges[GLOBAL] != Id::NONE
						&& heap.get(frame.edges[GLOBAL]).is_some_and(
							|new_target| {
								evaluation::equal(&function, &new_target)
							},
						) {
						let target =
							crate::bound::target(heap.read(function.edges[1]));
						frame.edges[GLOBAL] =
							if heap.get(target).is_some_and(|target| {
								target.data[0] == intrinsic::SCRIPT_FUNCTION
							}) {
								heap.read(target).edges[1]
							} else {
								target
							};
					}
					frame.edges[NAME_CURSOR] = function.edges[1];
					frame.data[PHASE] = CALL_BOUND;
				}
				intrinsic::BUILTIN_FUNCTION => {
					let method = Builtin::from_operand(function).unwrap();
					if frame.data[CONSTRUCT] != 0
						&& (!intrinsic::constructable(heap, function)
							|| matches!(
								method,
								Builtin::BigInt | Builtin::Symbol
							)) {
						return (Outcome::NotCallable, 1);
					}
					if matches!(
						method,
						Builtin::DateMethod
							| Builtin::DateSetter
							| Builtin::RegExpFlag
							| Builtin::RegExpExec
							| Builtin::RegExpMatch
							| Builtin::ArraySlice
							| Builtin::ArrayCopyWithin
							| Builtin::IteratorConsumer
							| Builtin::IteratorCreateHelper
							| Builtin::DataViewMethod
							| Builtin::ArrayBufferGetter
							| Builtin::TypedArrayGetter
							| Builtin::TypedArrayTraversal
							| Builtin::TypedArrayReorder
							| Builtin::CollectionMethod
							| Builtin::SetOperation
							| Builtin::CollectionNext
					) {
						frame.edges[GLOBAL] = function.edges[2];
						frame.data[BUILTIN_DIRECT] = function.data[3];
					} else if matches!(
						method,
						Builtin::TypedArray
							| Builtin::ErrorConstructor
							| Builtin::MathNumeric
							| Builtin::RegExp
					) {
						frame.data[BUILTIN_DIRECT] = function.data[3];
					} else if method.closure_context().is_some() {
						frame.edges[GLOBAL] = heap
							.read(function.edges[1])
							.edges[object::INTERNAL];
					} else if method.object_receiver()
						|| matches!(
							method,
							Builtin::WeakDeref
								| Builtin::Register
								| Builtin::Unregister
								| Builtin::ArrayPush
						) {
						frame.edges[GLOBAL] = function.edges[2];
					} else {
						frame.data[BUILTIN_DIRECT] = function.data[2];
					}
					set_frame_builtin(&mut frame, method);
					frame.data[PHASE] = INVOKE_BUILTIN;
					if let Some(operation) = method.math_aggregate() {
						frame.edges[NAME_CURSOR] = frame.edges[ARGUMENTS];
						store_math_state(&mut frame, operation.initial());
					}
				}
				intrinsic::SCRIPT_FUNCTION => {
					let target = heap.read(function.edges[1]);
					if frame.data[CONSTRUCT] != 0 {
						if !lexical::is_constructor(target) {
							return (Outcome::NotCallable, 1);
						}
						frame.edges[NAME_CURSOR] = function.edges[1];
						if frame.edges[GLOBAL] == Id::NONE {
							frame.edges[GLOBAL] = function.edges[1];
						}
						frame.data[PHASE] = CREATE_SCRIPT_RECEIVER;
						heap.write(frame_id, frame);
						return (Outcome::Pending, 1);
					}
					if target.data[lexical::CLASS_CLOSURE] != 0 {
						return (Outcome::NotCallable, 1);
					}
					prepare_script_call(
						&mut frame,
						function.edges[1],
						target,
						function.edges[intrinsic::SCRIPT_RECEIVER],
					);
				}
				_ => return (Outcome::NotCallable, 1),
			}
		}
		FIND => {
			if let Some(candidate) = heap.get(frame.edges[GLOBAL]) {
				let name = if candidate.kind == Kind::Binding {
					heap.read(candidate.edges[lexical::DEFINITION])
				} else {
					candidate
				};
				if (candidate.kind != Kind::Binding
					|| name.data[lexical::HIDDEN_EXPORT] == 0)
					&& name.word(LEFT) == instruction.word(16)
				{
					frame.edges[NAME_CURSOR] = instruction.edges[1];
					frame.edges[GLOBAL_CURSOR] = name.edges[1];
					frame.data[NAME_OFFSET] = instruction.data[1];
					frame.data[GLOBAL_OFFSET] =
						if candidate.kind == Kind::Binding {
							name.data[1]
						} else {
							0
						};
					frame.set_word(LEFT, instruction.word(16));
					frame.data[PHASE] = COMPARE;
				} else {
					frame.edges[GLOBAL] = candidate.edges[0];
				}
			} else if let Some(env) = heap.get(frame.edges[ARGUMENTS]) {
				frame.edges[ARGUMENTS] = env.edges[lexical::PARENT_SCOPE];
				frame.edges[GLOBAL] = env.edges[lexical::BINDINGS];
			} else if frame.data[LOOKUP_GLOBALS] == 0 {
				frame.edges[GLOBAL] = heap.read(host.root).edges[GLOBALS];
				frame.data[LOOKUP_GLOBALS] = 1;
			} else {
				if object::existing_global(heap) != Id::NONE
					|| instruction.data[0] == Op::SetName as u8
					|| syntax::span_matches(
						heap,
						instruction.edges[1],
						instruction.data[1],
						instruction.word(16),
						b"globalThis",
					) {
					return (Outcome::StartGlobalProperty, 1);
				}
				let value = intrinsic::global(heap, instruction);
				return (
					value.map_or(Outcome::UnknownName, Outcome::Resolved),
					1,
				);
			}
		}
		COMPARE => {
			let (name_byte, name_next, name_offset) = syntax::read_source(
				heap,
				frame.edges[NAME_CURSOR],
				frame.data[NAME_OFFSET],
			);
			let (global_byte, global_next, global_offset) = syntax::read_source(
				heap,
				frame.edges[GLOBAL_CURSOR],
				frame.data[GLOBAL_OFFSET],
			);
			if name_byte != global_byte {
				frame.edges[GLOBAL] = heap.read(frame.edges[GLOBAL]).edges[0];
				frame.data[PHASE] = FIND;
			} else if frame.word(LEFT) == 1 {
				let target = frame.edges[GLOBAL];
				let candidate = heap.read(target);
				if candidate.kind == Kind::Binding {
					return (Outcome::Binding(target), 1);
				}
				return (
					Outcome::Resolved(global_operand(heap, candidate).unwrap()),
					1,
				);
			} else {
				frame.edges[NAME_CURSOR] = name_next;
				frame.edges[GLOBAL_CURSOR] = global_next;
				frame.data[NAME_OFFSET] = name_offset;
				frame.data[GLOBAL_OFFSET] = global_offset;
				frame.set_word(LEFT, frame.word(LEFT) - 1);
			}
		}
		FOLLOW_BINDING => {
			return (Outcome::Binding(frame.edges[NAME_CURSOR]), 1);
		}
		SEEK_CALLBACK => {
			let cursor = frame.edges[NAME_CURSOR];
			let argument = heap.get(cursor);
			match argument {
				Some(argument) if frame.word(LEFT) != 0 => {
					frame.edges[NAME_CURSOR] = argument.edges[0];
					frame.set_word(LEFT, frame.word(LEFT) - 1);
				}
				Some(argument)
					if argument.data[0] == intrinsic::SCRIPT_FUNCTION =>
				{
					let function = heap.read(argument.edges[1]);
					return (
						Outcome::Call {
							code: function.edges[0],
							scope: function.edges[1],
							asynchronous: function.data[0] != 0,
						},
						1,
					);
				}
				_ => {
					frame.data[RESUME] = 3;
					frame.data[PHASE] = INVOKE;
					frame.edges[NAME_CURSOR] = Id::NONE;
				}
			}
		}
		INVOKE_BUILTIN => match frame_builtin(frame).unwrap() {
			Builtin::ThrowTypeError => return (Outcome::NotCallable, 1),
			builtin @ (Builtin::Proxy | Builtin::ProxyRevocable) => {
				let revocable = builtin == Builtin::ProxyRevocable;
				let pair =
					heap.get(frame.edges[ARGUMENTS]).and_then(|target| {
						heap.get(target.edges[0])
							.map(|handler| (target, handler))
					});
				return (
					match pair {
						Some((target, handler))
							if (revocable || frame.data[CONSTRUCT] != 0)
								&& !crate::coercion::is_primitive(target)
								&& !crate::coercion::is_primitive(handler) =>
						{
							Outcome::CreateProxy {
								target,
								handler,
								revocable,
							}
						}
						_ => Outcome::NotCallable,
					},
					1,
				);
			}
			Builtin::ProxyRevoke => {
				crate::proxy::revoke(heap, frame.edges[GLOBAL]);
				return (Outcome::Return(Value::Undefined), 1);
			}
			Builtin::ErrorToString => {
				let receiver = frame.edges[GLOBAL];
				let cursor = frame.edges[NAME_CURSOR];
				let outcome = if cursor != Id::NONE {
					Outcome::StepErrorString(cursor)
				} else if heap
					.get(receiver)
					.is_none_or(crate::coercion::is_primitive)
				{
					Outcome::NotCallable
				} else {
					Outcome::StartErrorString(receiver)
				};
				return (outcome, 1);
			}
			Builtin::ErrorConstructor => {
				let cursor = frame.edges[NAME_CURSOR];
				let outcome = if cursor == Id::NONE {
					Outcome::StartErrorInit {
						class: crate::error::Class::decode(
							frame.data[BUILTIN_DIRECT],
						)
						.unwrap(),
						arguments: frame.edges[ARGUMENTS],
					}
				} else {
					Outcome::StepErrorInit(cursor)
				};
				return (outcome, 1);
			}
			Builtin::PromiseConstructor => {
				if frame.data[CONSTRUCT] == 0 {
					return (Outcome::NotCallable, 1);
				}
				let result = heap
					.get(frame.edges[ARGUMENTS])
					.filter(|&value| intrinsic::callable(value));
				return (
					result
						.map_or(Outcome::NotCallable, Outcome::PromiseExecutor),
					1,
				);
			}
			method @ (Builtin::PromiseAll
			| Builtin::PromiseRace
			| Builtin::PromiseAllSettled
			| Builtin::PromiseAny) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::AdvanceCombinator(cursor), 1);
				}
				let constructor = frame.edges[GLOBAL];
				if constructor == Id::NONE {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartCombinator {
						constructor,
						input: frame.edges[ARGUMENTS],
						mode: match method {
							Builtin::PromiseAll => crate::combinator::Mode::All,
							Builtin::PromiseRace => {
								crate::combinator::Mode::Race
							}
							Builtin::PromiseAllSettled => {
								crate::combinator::Mode::AllSettled
							}
							Builtin::PromiseAny => crate::combinator::Mode::Any,
							_ => unreachable!(),
						},
					},
					1,
				);
			}
			method @ (Builtin::PromiseElementResolve
			| Builtin::PromiseElementReject) => {
				let outcome = if frame.edges[NAME_CURSOR] == Id::NONE {
					Outcome::SettleCombinatorElement {
						element: frame.edges[GLOBAL],
						value: heap
							.get(frame.edges[ARGUMENTS])
							.unwrap_or_else(|| Record::new(Kind::Operand)),
						reject: method == Builtin::PromiseElementReject,
					}
				} else {
					Outcome::Return(Value::Undefined)
				};
				return (outcome, 1);
			}
			method @ (Builtin::PromiseResolveFunction
			| Builtin::PromiseRejectFunction) => {
				if frame.edges[NAME_CURSOR] != Id::NONE {
					return (
						Outcome::ContinueThenable {
							lookup: frame.edges[NAME_CURSOR],
							return_promise: false,
						},
						1,
					);
				}
				let value = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (
					Outcome::PromiseSettlement {
						resolver: frame.edges[GLOBAL],
						value,
						reject: matches!(
							method,
							Builtin::PromiseRejectFunction
						),
					},
					1,
				);
			}
			method @ (Builtin::PromiseResolve
			| Builtin::PromiseReject
			| Builtin::PromiseWithResolvers
			| Builtin::PromiseTry) => {
				use crate::promise::statics::Method;
				let constructor = frame.edges[GLOBAL];
				let cursor = frame.edges[NAME_CURSOR];
				let input = frame.edges[ARGUMENTS];
				let value = heap
					.get(input)
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let outcome = if cursor != Id::NONE {
					if heap.read(cursor).kind == Kind::ThenableLookup {
						Outcome::ContinueThenable {
							lookup: cursor,
							return_promise: true,
						}
					} else {
						Outcome::StepPromiseStatic(cursor)
					}
				} else if heap
					.get(constructor)
					.is_none_or(crate::coercion::is_primitive)
				{
					Outcome::NotCallable
				} else if intrinsic::is_promise_constructor(
					heap.read(constructor),
				) && (method == Builtin::PromiseReject
					|| method == Builtin::PromiseResolve
						&& value.data[0] != intrinsic::PROMISE)
				{
					Outcome::PromiseDefaultResult {
						value,
						reject: method == Builtin::PromiseReject,
					}
				} else {
					Outcome::StartPromiseStatic {
						method: match method {
							Builtin::PromiseResolve => Method::Resolve,
							Builtin::PromiseReject => Method::Reject,
							Builtin::PromiseWithResolvers => {
								Method::WithResolvers
							}
							_ => Method::Try,
						},
						constructor,
						input,
					}
				};
				return (outcome, 1);
			}
			Builtin::PromiseCapabilityExecutor => {
				let outcome = if crate::promise::capability::assign(
					heap,
					frame.edges[GLOBAL],
					frame.edges[ARGUMENTS],
				) {
					Outcome::Return(Value::Undefined)
				} else {
					Outcome::NotCallable
				};
				return (outcome, 1);
			}
			Builtin::PromiseCatch => {
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let callback = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (Outcome::PromiseCatch { receiver, callback }, 1);
			}
			method @ (Builtin::PromiseThen | Builtin::PromiseFinally) => {
				let finally = method == Builtin::PromiseFinally;
				let this = frame.edges[GLOBAL];
				let Some(receiver) = heap.get(this).filter(|receiver| {
					if finally {
						!crate::coercion::is_primitive(*receiver)
					} else {
						receiver.data[0] == intrinsic::PROMISE
					}
				}) else {
					return (Outcome::NotCallable, 1);
				};
				let state = frame.edges[NAME_CURSOR];
				return (
					if state == Id::NONE {
						if !finally
							&& object::promise_uses_default_species(
								heap,
								heap.read(receiver.edges[1]),
							) {
							Outcome::PromiseReaction {
								origin: receiver.edges[1],
								arguments: frame.edges[ARGUMENTS],
							}
						} else {
							Outcome::StartPromiseSpecies {
								receiver: this,
								finally,
							}
						}
					} else {
						Outcome::StepPromiseSpecies {
							state,
							receiver,
							arguments: frame.edges[ARGUMENTS],
						}
					},
					1,
				);
			}
			method @ (Builtin::PromiseFinallyFulfilled
			| Builtin::PromiseFinallyRejected) => {
				return (
					Outcome::PromiseFinallyCallback {
						context: frame.edges[GLOBAL],
						value: frame.edges[ARGUMENTS],
						reject: method == Builtin::PromiseFinallyRejected,
					},
					1,
				);
			}
			method @ (Builtin::PromiseFinallyValue
			| Builtin::PromiseFinallyThrow) => {
				let value = heap.read(frame.edges[GLOBAL]);
				return (
					if method == Builtin::PromiseFinallyThrow {
						Outcome::Throw(value)
					} else {
						Outcome::Resolved(value)
					},
					1,
				);
			}
			Builtin::Random => {
				return (
					Outcome::Return(Value::Number(intrinsic::random(
						heap, host.root,
					))),
					1,
				);
			}
			Builtin::Now => {
				return (
					Outcome::Return(Value::Number((host.clock)() as f64)),
					1,
				);
			}
			Builtin::IsArray => {
				let current = if frame.edges[NAME_CURSOR] == Id::NONE {
					frame.edges[ARGUMENTS]
				} else {
					frame.edges[NAME_CURSOR]
				};
				let Some(value) = heap.get(current) else {
					return (Outcome::Return(Value::Boolean(false)), 1);
				};
				if value.data[0] == intrinsic::PROXY {
					let Some((target, _handler)) =
						crate::proxy::parts(heap, value)
					else {
						return (Outcome::NotCallable, 1);
					};
					frame.edges[NAME_CURSOR] = target;
				} else {
					return (
						Outcome::Return(Value::Boolean(
							value.data[0] == intrinsic::ARRAY,
						)),
						1,
					);
				}
			}
			Builtin::Object => {
				let arg = heap.get(frame.edges[ARGUMENTS]);
				let result = match arg {
					None => Outcome::WrapObject(None),
					Some(value) if value.data[0] == intrinsic::PRIMITIVE => {
						let primitive = matches!(
							Value::decode(&value),
							Some(Value::Boolean(_) | Value::Number(_))
						);
						Outcome::WrapObject(primitive.then_some(value))
					}
					Some(value)
						if matches!(
							value.data[0],
							intrinsic::TEXT
								| intrinsic::SYMBOL
								| intrinsic::BIGINT
						) =>
					{
						Outcome::WrapObject(Some(value))
					}
					Some(value) => Outcome::Resolved(value),
				};
				return (result, 1);
			}
			Builtin::ObjectAssign => {
				let cursor = frame.edges[NAME_CURSOR];
				let outcome = if cursor == Id::NONE {
					let target = heap
						.get(frame.edges[ARGUMENTS])
						.unwrap_or_else(|| Record::new(Kind::Operand));
					Outcome::StartObjectAssign(target)
				} else {
					Outcome::StepObjectAssign(cursor)
				};
				return (outcome, 1);
			}
			Builtin::ObjectFromEntries => {
				let cursor = frame.edges[NAME_CURSOR];
				let input = frame.edges[ARGUMENTS];
				let outcome = if cursor != Id::NONE {
					Outcome::StepCollectionInput(cursor)
				} else if heap.get(input).is_none_or(object::is_nullish) {
					Outcome::NotCallable
				} else {
					Outcome::StartObjectFromEntries(input)
				};
				return (outcome, 1);
			}
			Builtin::ObjectCreate => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepBulkDefinitions(cursor), 1);
				}
				let (prototype, argument) = match heap
					.get(frame.edges[ARGUMENTS])
				{
					Some(value) if object::can_be_prototype(value) => {
						(value.edges[1], value.edges[0])
					}
					Some(value)
						if value.data[0] == intrinsic::PRIMITIVE
							&& Value::decode(&value) == Some(Value::Null) =>
					{
						(Id::NONE, value.edges[0])
					}
					_ => return (Outcome::NotCallable, 1),
				};
				let properties = heap.get(argument).filter(|value| {
					value.data[0] != intrinsic::PRIMITIVE
						|| Value::decode(value) != Some(Value::Undefined)
				});
				if properties.is_some_and(|value| {
					value.data[0] == intrinsic::PRIMITIVE
						&& Value::decode(&value) == Some(Value::Null)
				}) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::CreateWithPrototype {
						prototype,
						properties,
					},
					1,
				);
			}
			method @ (Builtin::ObjectGetPrototypeOf
			| Builtin::ReflectGetPrototypeOf) => {
				let input = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				if input.data[0] == intrinsic::PROXY {
					return (
						Outcome::StartProxyPrototype {
							input: frame.edges[ARGUMENTS],
							prototype: Id::NONE,
							operation: crate::proxy::prototype::Operation::Get,
						},
						1,
					);
				}
				return (
					Outcome::GetPrototypeOf {
						input,
						box_strings: matches!(
							method,
							Builtin::ObjectGetPrototypeOf
						),
					},
					1,
				);
			}
			Builtin::ObjectIsPrototypeOf => {
				let value = |id| {
					heap.get(id).unwrap_or_else(|| Record::new(Kind::Operand))
				};
				return (
					Outcome::IsPrototypeOf {
						receiver: value(frame.edges[GLOBAL]),
						candidate: value(frame.edges[ARGUMENTS]),
						cursor: frame.edges[NAME_CURSOR],
					},
					1,
				);
			}
			builtin @ (Builtin::String
			| Builtin::Symbol
			| Builtin::SymbolFor) => {
				let cursor = frame.edges[NAME_CURSOR];
				match heap.get(cursor).map(|record| record.kind) {
					Some(Kind::SymbolString) => {
						return (Outcome::StepSymbolString(cursor), 1);
					}
					Some(Kind::SymbolIntern) => {
						return (Outcome::StepSymbolIntern(cursor), 1);
					}
					_ => {}
				}
				let input = heap.get(frame.edges[ARGUMENTS]);
				let (input, target) = match builtin {
					Builtin::Symbol => (
						input.filter(|value| {
							value.data[0] != intrinsic::PRIMITIVE
								|| Value::decode(value)
									!= Some(Value::Undefined)
						}),
						StringTarget::Symbol,
					),
					Builtin::SymbolFor => (
						Some(
							input.unwrap_or_else(|| Record::new(Kind::Operand)),
						),
						StringTarget::RegisteredSymbol,
					),
					_ if frame.data[CONSTRUCT] != 0 => {
						(input, StringTarget::Wrapper)
					}
					_ => (input, StringTarget::String),
				};
				return (
					Outcome::ConvertString {
						input,
						target,
						coercion: cursor,
					},
					1,
				);
			}
			Builtin::SymbolKeyFor => {
				let symbol = heap
					.get(frame.edges[ARGUMENTS])
					.filter(|value| value.data[0] == intrinsic::SYMBOL);
				return (
					symbol.map_or(Outcome::NotCallable, |value| {
						Outcome::Resolved(crate::symbol::registry_key(
							heap,
							value.edges[1],
						))
					}),
					1,
				);
			}
			builtin @ (Builtin::SymbolValueOf
			| Builtin::SymbolToPrimitive
			| Builtin::SymbolDescription
			| Builtin::SymbolToString) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepSymbolString(cursor), 1);
				}
				let Some(value) = heap
					.get(frame.edges[GLOBAL])
					.map(|value| {
						object::boxed_value(heap, value).unwrap_or(value)
					})
					.filter(|value| value.data[0] == intrinsic::SYMBOL)
				else {
					return (Outcome::NotCallable, 1);
				};
				let outcome = match builtin {
					Builtin::SymbolValueOf | Builtin::SymbolToPrimitive => {
						Outcome::Resolved(value)
					}
					Builtin::SymbolDescription => Outcome::Resolved(
						crate::symbol::description(heap, value.edges[1]),
					),
					_ => Outcome::StartSymbolString(value.edges[1]),
				};
				return (outcome, 1);
			}
			Builtin::StringToString | Builtin::StringValueOf => {
				let outcome = heap
					.get(frame.edges[GLOBAL])
					.map(|value| {
						object::boxed_value(heap, value).unwrap_or(value)
					})
					.filter(|value| value.data[0] == intrinsic::TEXT)
					.map_or(Outcome::NotCallable, Outcome::Resolved);
				return (outcome, 1);
			}
			Builtin::StringRaw => {
				return (
					if frame.edges[NAME_CURSOR] == Id::NONE {
						Outcome::StartStringRaw(frame.edges[ARGUMENTS])
					} else {
						Outcome::StepStringRaw(frame.edges[NAME_CURSOR])
					},
					1,
				);
			}
			builtin @ (Builtin::StringFromCharCode
			| Builtin::StringFromCodePoint) => {
				let cursor = frame.edges[NAME_CURSOR];
				let outcome = if cursor == Id::NONE {
					Outcome::StartStringCodeUnits {
						arguments: frame.edges[ARGUMENTS],
						code_points: builtin == Builtin::StringFromCodePoint,
					}
				} else {
					Outcome::StepStringCodeUnits(cursor)
				};
				return (outcome, 1);
			}
			method @ (Builtin::StringAt
			| Builtin::StringCharAt
			| Builtin::StringCharCodeAt
			| Builtin::StringCodePointAt
			| Builtin::StringSlice
			| Builtin::StringSubstring
			| Builtin::StringSubstr
			| Builtin::StringTrim
			| Builtin::StringTrimStart
			| Builtin::StringTrimEnd
			| Builtin::StringConcat
			| Builtin::StringRepeat
			| Builtin::StringPadStart
			| Builtin::StringPadEnd) => {
				let assembly = method.string_assembly();
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (
						if assembly {
							Outcome::StepStringAssembly(cursor)
						} else {
							Outcome::StepStringIndex(cursor)
						},
						1,
					);
				}
				let receiver = frame.edges[GLOBAL];
				if heap.get(receiver).is_none_or(object::is_nullish) {
					return (Outcome::NotCallable, 1);
				}
				let arguments = frame.edges[ARGUMENTS];
				return (
					if assembly {
						Outcome::StartStringAssembly {
							method,
							receiver,
							arguments,
						}
					} else {
						Outcome::StartStringIndex {
							method,
							receiver,
							argument: arguments,
						}
					},
					1,
				);
			}
			method @ (Builtin::StringIsWellFormed
			| Builtin::StringToWellFormed
			| Builtin::StringToLowerCase
			| Builtin::StringToUpperCase
			| Builtin::StringToLocaleLowerCase
			| Builtin::StringToLocaleUpperCase) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepStringUnicode(cursor), 1);
				}
				let receiver = frame.edges[GLOBAL];
				if heap.get(receiver).is_none_or(object::is_nullish) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartStringUnicode {
						receiver,
						mode: crate::string_unicode::Mode::for_builtin(method)
							.unwrap(),
					},
					1,
				);
			}
			Builtin::StringNormalize => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepStringNormalize(cursor), 1);
				}
				let receiver = frame.edges[GLOBAL];
				if heap.get(receiver).is_none_or(object::is_nullish) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartStringNormalize {
						receiver,
						arguments: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			Builtin::StringLocaleCompare => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepStringCompare(cursor), 1);
				}
				let receiver = frame.edges[GLOBAL];
				if heap.get(receiver).is_none_or(object::is_nullish) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartStringCompare {
						receiver,
						arguments: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			method @ (Builtin::StringReplace | Builtin::StringReplaceAll) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepStringReplace(cursor), 1);
				}
				let receiver = frame.edges[GLOBAL];
				if heap.get(receiver).is_none_or(object::is_nullish) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartStringReplace {
						receiver,
						arguments: frame.edges[ARGUMENTS],
						all: method == Builtin::StringReplaceAll,
					},
					1,
				);
			}
			Builtin::StringSplit => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepStringSplit(cursor), 1);
				}
				let receiver = frame.edges[GLOBAL];
				if heap.get(receiver).is_none_or(object::is_nullish) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartStringSplit {
						receiver,
						arguments: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			method @ (Builtin::StringStartsWith
			| Builtin::StringEndsWith
			| Builtin::StringIncludes
			| Builtin::StringIndexOf
			| Builtin::StringLastIndexOf) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepStringSearch(cursor), 1);
				}
				let receiver = frame.edges[GLOBAL];
				if heap.get(receiver).is_none_or(object::is_nullish) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartStringSearch {
						method,
						receiver,
						argument: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			builtin @ (Builtin::ArrayValues
			| Builtin::ArrayKeys
			| Builtin::ArrayEntries
			| Builtin::TypedArrayValues
			| Builtin::TypedArrayKeys
			| Builtin::TypedArrayEntries
			| Builtin::StringIterator) => {
				let mode = match builtin {
					Builtin::ArrayValues | Builtin::TypedArrayValues => {
						iterator_object::Mode::Values
					}
					Builtin::ArrayKeys | Builtin::TypedArrayKeys => {
						iterator_object::Mode::Keys
					}
					Builtin::ArrayEntries | Builtin::TypedArrayEntries => {
						iterator_object::Mode::Entries
					}
					_ => iterator_object::Mode::String,
				};
				let input = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				if matches!(
					builtin,
					Builtin::TypedArrayValues
						| Builtin::TypedArrayKeys
						| Builtin::TypedArrayEntries
				) && !crate::typed_array::in_bounds_receiver(heap, input)
				{
					return (Outcome::NotCallable, 1);
				}
				return (Outcome::StartBuiltinIterator { mode, input }, 1);
			}
			builtin @ (Builtin::ArrayIteratorNext
			| Builtin::StringIteratorNext) => {
				let input = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let string = matches!(builtin, Builtin::StringIteratorNext);
				return (Outcome::AdvanceBuiltinIterator { input, string }, 1);
			}
			Builtin::IteratorIdentity => {
				let input = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (Outcome::Resolved(input), 1);
			}
			builtin @ (Builtin::Map
			| Builtin::Set
			| Builtin::WeakMap
			| Builtin::WeakSet) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepCollectionInput(cursor), 1);
				}
				let flavor =
					crate::collection::Flavor::from_builtin(builtin).unwrap();
				if frame.data[CONSTRUCT] == 0 {
					return (Outcome::NotCallable, 1);
				}
				let input = frame.edges[ARGUMENTS];
				let input = if heap.get(input).is_none_or(object::is_nullish) {
					Id::NONE
				} else {
					input
				};
				return (Outcome::StartCollection { flavor, input }, 1);
			}
			Builtin::CollectionNext => {
				let flavor = crate::collection::Flavor::decode(
					frame.data[BUILTIN_DIRECT],
				)
				.unwrap();
				let cursor =
					heap.get(frame.edges[GLOBAL]).and_then(|receiver| {
						crate::collection::iterator::cursor(
							heap, receiver, flavor,
						)
					});
				return (
					cursor.map_or(
						Outcome::NotCallable,
						Outcome::StepCollectionIterator,
					),
					1,
				);
			}
			builtin @ (Builtin::ObjectGroupBy | Builtin::MapGroupBy) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepGroupBy(cursor), 1);
				}
				let input = frame.edges[ARGUMENTS];
				let Some(value) =
					heap.get(input).filter(|&value| !object::is_nullish(value))
				else {
					return (Outcome::NotCallable, 1);
				};
				let callback = value.edges[0];
				if !heap.get(callback).is_some_and(intrinsic::callable) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartGroupBy {
						input,
						callback,
						object_keys: matches!(builtin, Builtin::ObjectGroupBy),
					},
					1,
				);
			}
			Builtin::CollectionMethod => {
				let method = crate::collection::Method::decode(
					frame.data[BUILTIN_DIRECT],
				)
				.unwrap();
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (
						if method.for_each() {
							Outcome::StepCollectionForEach(cursor)
						} else {
							Outcome::StepCollectionMethod(cursor)
						},
						1,
					);
				}
				let receiver = frame.edges[GLOBAL];
				let collection = heap.get(receiver).and_then(|input| {
					crate::collection::backing(heap, input, method.flavor())
				});
				let Some(collection) = collection else {
					return (Outcome::NotCallable, 1);
				};
				if method.size() {
					return (
						Outcome::Return(Value::Number(f64::from(
							crate::collection::size(heap, collection),
						))),
						1,
					);
				}
				if let Some(projection) = method.projection() {
					return (
						Outcome::CreateCollectionIterator {
							receiver,
							collection,
							flavor: method.flavor(),
							projection,
						},
						1,
					);
				}
				if method.for_each() {
					let callback = frame.edges[ARGUMENTS];
					if !heap.get(callback).is_some_and(intrinsic::callable) {
						return (Outcome::NotCallable, 1);
					}
					return (
						Outcome::StartCollectionForEach {
							receiver,
							collection,
							flavor: method.flavor(),
							callback,
						},
						1,
					);
				}
				return (
					Outcome::StartCollectionMethod {
						method,
						receiver,
						collection,
						arguments: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			Builtin::SetOperation => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepSetOperation(cursor), 1);
				}
				let source = frame.edges[GLOBAL];
				let other = frame.edges[ARGUMENTS];
				if !heap.get(source).is_some_and(|source| {
					crate::collection::backing(
						heap,
						source,
						crate::collection::Flavor::Set,
					)
					.is_some()
				}) || heap
					.get(other)
					.is_none_or(crate::coercion::is_primitive)
				{
					return (Outcome::NotCallable, 1);
				}
				let method = crate::collection::set_operation::Method::decode(
					frame.data[BUILTIN_DIRECT],
				)
				.unwrap();
				return (
					Outcome::StartSetOperation {
						method,
						source,
						other,
					},
					1,
				);
			}
			Builtin::ObjectSetPrototypeOf | Builtin::ReflectSetPrototypeOf => {
				return (set_prototype_step(heap, frame_id, frame), 1);
			}
			operation @ (Builtin::ObjectPreventExtensions
			| Builtin::ReflectPreventExtensions
			| Builtin::ObjectIsExtensible
			| Builtin::ReflectIsExtensible) => {
				let input = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				if input.data[0] == intrinsic::PROXY {
					return (
						Outcome::StartProxyExtensibility {
							input: frame.edges[ARGUMENTS],
							method: crate::proxy::Extensibility::from_builtin(
								operation,
							),
						},
						1,
					);
				}
				return (extensibility(heap, operation, input), 1);
			}
			operation @ (Builtin::ObjectSeal
			| Builtin::ObjectFreeze
			| Builtin::ObjectIsSealed
			| Builtin::ObjectIsFrozen) => {
				let cursor = frame.edges[NAME_CURSOR];
				if heap
					.get(cursor)
					.is_some_and(|record| record.kind == Kind::ProxyIntegrity)
				{
					return (Outcome::StepProxyIntegrity(cursor), 1);
				}
				let input = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				if input.data[0] == intrinsic::PROXY {
					return (
						Outcome::StartProxyIntegrity { input, operation },
						1,
					);
				}
				return (integrity_level(heap, frame_id, frame, operation), 1);
			}
			Builtin::ObjectDefineProperties => {
				let state = frame.edges[NAME_CURSOR];
				if state != Id::NONE {
					return (Outcome::StepBulkDefinitions(state), 1);
				}
				let Some(target) =
					heap.get(frame.edges[ARGUMENTS]).filter(|target| {
						object::stores_properties(*target)
							|| target.data[0] == intrinsic::MODULE_NAMESPACE
					})
				else {
					return (Outcome::NotCallable, 1);
				};
				let Some(source) = heap.get(target.edges[0]).filter(|source| {
					source.data[0] != intrinsic::PRIMITIVE
						|| !matches!(
							Value::decode(source),
							Some(Value::Undefined | Value::Null)
						)
				}) else {
					return (Outcome::NotCallable, 1);
				};
				return (
					Outcome::StartBulkDefinitions {
						target: target.edges[1],
						source,
					},
					1,
				);
			}
			definition @ (Builtin::ObjectDefineProperty
			| Builtin::ReflectDefineProperty) => {
				let state = frame.edges[NAME_CURSOR];
				let reflect = definition == Builtin::ReflectDefineProperty;
				let outcome = if heap.get(state).is_none_or(|cursor| {
					matches!(cursor.kind, Kind::Coercion | Kind::BigIntFormat)
				}) {
					Outcome::StartPropertyDefinition {
						arguments: frame.edges[ARGUMENTS],
						cursor: state,
						reflect,
					}
				} else {
					Outcome::StepPropertyDefinition { state, reflect }
				};
				return (outcome, 1);
			}
			property @ (Builtin::ObjectHasOwn
			| Builtin::ReflectHas
			| Builtin::ObjectGetOwnPropertyDescriptor
			| Builtin::ReflectGetOwnPropertyDescriptor
			| Builtin::HasOwnProperty
			| Builtin::PropertyIsEnumerable) => {
				let arguments = frame.edges[ARGUMENTS];
				let method = property.object_receiver();
				let owner = if method {
					frame.edges[GLOBAL]
				} else {
					arguments
				};
				let key = if frame.edges[GLOBAL_CURSOR] != Id::NONE {
					frame.edges[GLOBAL_CURSOR]
				} else if method {
					arguments
				} else {
					heap.get(arguments).map_or(Id::NONE, |value| value.edges[0])
				};
				return (
					Outcome::HasProperty {
						owner,
						key,
						cursor: frame.edges[NAME_CURSOR],
						own: !matches!(property, Builtin::ReflectHas),
						describe: matches!(
							property,
							Builtin::ObjectGetOwnPropertyDescriptor
								| Builtin::ReflectGetOwnPropertyDescriptor
						),
						box_primitives: method
							|| matches!(
								property,
								Builtin::ObjectHasOwn
									| Builtin::ObjectGetOwnPropertyDescriptor
							),
						enumerable: matches!(
							property,
							Builtin::PropertyIsEnumerable
						),
						key_first: method
							&& matches!(
								property,
								Builtin::HasOwnProperty
									| Builtin::PropertyIsEnumerable
							),
					},
					1,
				);
			}
			Builtin::ReflectGet => {
				let target = frame.edges[ARGUMENTS];
				let argument =
					heap.get(target).map_or(Id::NONE, |value| value.edges[0]);
				let receiver =
					heap.get(argument).map_or(Id::NONE, |value| value.edges[0]);
				let key = if frame.edges[GLOBAL_CURSOR] == Id::NONE {
					argument
				} else {
					frame.edges[GLOBAL_CURSOR]
				};
				return (
					Outcome::ReflectGet {
						target,
						key,
						receiver: if receiver == Id::NONE {
							target
						} else {
							receiver
						},
						cursor: frame.edges[NAME_CURSOR],
					},
					1,
				);
			}
			Builtin::ReflectSet => {
				let cursor = frame.edges[NAME_CURSOR];
				if heap
					.get(cursor)
					.is_some_and(|state| state.kind == Kind::PropertyDefinition)
				{
					return (
						Outcome::StepPropertyDefinition {
							state: cursor,
							reflect: true,
						},
						1,
					);
				}
				let target = frame.edges[ARGUMENTS];
				let argument =
					heap.get(target).map_or(Id::NONE, |value| value.edges[0]);
				let value =
					heap.get(argument).map_or(Id::NONE, |value| value.edges[0]);
				let receiver =
					heap.get(value).map_or(Id::NONE, |value| value.edges[0]);
				let key = if frame.edges[GLOBAL_CURSOR] == Id::NONE {
					argument
				} else {
					frame.edges[GLOBAL_CURSOR]
				};
				return (
					Outcome::ReflectSet {
						target,
						key,
						receiver: if receiver == Id::NONE {
							target
						} else {
							receiver
						},
						value,
						cursor,
						check_receiver: frame.data[LOOKUP_GLOBALS] != 0,
					},
					1,
				);
			}
			Builtin::ReflectDeleteProperty => {
				let owner = frame.edges[ARGUMENTS];
				let key = if frame.edges[GLOBAL_CURSOR] != Id::NONE {
					frame.edges[GLOBAL_CURSOR]
				} else {
					heap.get(owner).map_or(Id::NONE, |value| value.edges[0])
				};
				return (
					Outcome::DeleteProperty {
						owner,
						key,
						cursor: frame.edges[NAME_CURSOR],
					},
					1,
				);
			}
			Builtin::ReflectApply => {
				let target_id = frame.edges[ARGUMENTS];
				let Some(target) = heap
					.get(target_id)
					.filter(|target| intrinsic::callable(*target))
				else {
					return (Outcome::NotCallable, 1);
				};
				frame.edges[NAME_CURSOR] = target_id;
				frame.edges[ARGUMENTS] = target.edges[0];
				frame.data[PHASE] = APPLY_ARGUMENTS;
				frame.data[BUILTIN_DIRECT] = 1;
			}
			Builtin::ReflectConstruct => {
				let target_id = frame.edges[ARGUMENTS];
				let Some(target) = heap
					.get(target_id)
					.filter(|&target| intrinsic::constructable(heap, target))
				else {
					return (Outcome::NotCallable, 1);
				};
				let arguments = target.edges[0];
				let new_target = heap
					.get(arguments)
					.map_or(Id::NONE, |value| value.edges[0]);
				if let Some(new_target_value) = heap.get(new_target) {
					if !intrinsic::constructable(heap, new_target_value) {
						return (Outcome::NotCallable, 1);
					}
					if !evaluation::equal(&target, &new_target_value) {
						frame.edges[GLOBAL] = if new_target_value.data[0]
							== intrinsic::SCRIPT_FUNCTION
						{
							new_target_value.edges[1]
						} else {
							new_target
						};
					}
				}
				frame.edges[NAME_CURSOR] = target_id;
				frame.edges[ARGUMENTS] = arguments;
				frame.data[PHASE] = APPLY_CONSTRUCT;
			}
			Builtin::FunctionToString => {
				let outcome = heap
					.get(frame.edges[GLOBAL])
					.filter(|value| intrinsic::callable(*value))
					.map_or(Outcome::NotCallable, Outcome::FunctionSource);
				return (outcome, 1);
			}
			method @ (Builtin::ObjectToString | Builtin::ObjectValueOf) => {
				let mut value = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let outcome = match method {
					Builtin::ObjectToString => Outcome::ObjectTag {
						input: value,
						cursor: frame.edges[NAME_CURSOR],
					},
					_ if value.data[0] == intrinsic::PRIMITIVE
						&& matches!(
							Value::decode(&value),
							Some(Value::Undefined | Value::Null)
						) =>
					{
						Outcome::NotCallable
					}
					_ if matches!(
						value.data[0],
						intrinsic::PRIMITIVE
							| intrinsic::TEXT
							| intrinsic::SYMBOL
							| intrinsic::BIGINT
					) =>
					{
						Outcome::WrapObject(Some(value))
					}
					_ => {
						intrinsic::detach_receiver(&mut value);
						Outcome::Resolved(value)
					}
				};
				return (outcome, 1);
			}
			keys @ (Builtin::ObjectKeys
			| Builtin::ObjectGetOwnPropertyNames
			| Builtin::ObjectGetOwnPropertySymbols
			| Builtin::ReflectOwnKeys
			| Builtin::ObjectValues
			| Builtin::ObjectGetOwnPropertyDescriptors
			| Builtin::ObjectEntries) => {
				let values = match keys {
					Builtin::ObjectValues => Some(own_values::Mode::Values),
					Builtin::ObjectEntries => Some(own_values::Mode::Entries),
					Builtin::ObjectGetOwnPropertyDescriptors => {
						Some(own_values::Mode::Descriptors)
					}
					_ => None,
				};
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					let outcome = if values.is_some() {
						Outcome::StepPropertyValues(cursor)
					} else {
						Outcome::StepPropertyKeys(cursor)
					};
					return (outcome, 1);
				}
				let Some(input) = heap.get(frame.edges[ARGUMENTS]) else {
					return (Outcome::NotCallable, 1);
				};
				if (matches!(keys, Builtin::ReflectOwnKeys)
					&& crate::coercion::is_primitive(input))
					|| (input.data[0] == intrinsic::PRIMITIVE
						&& matches!(
							Value::decode(&input),
							Some(Value::Null | Value::Undefined)
						)) {
					return (Outcome::NotCallable, 1);
				}
				return (
					if let Some(mode) = values {
						Outcome::StartPropertyValues { input, mode }
					} else {
						Outcome::StartPropertyKeys {
							input,
							mode: match keys {
								Builtin::ObjectGetOwnPropertyNames => {
									property_keys::Mode::Names
								}
								Builtin::ObjectGetOwnPropertySymbols => {
									property_keys::Mode::Symbols
								}
								Builtin::ReflectOwnKeys => {
									property_keys::Mode::All
								}
								_ => property_keys::Mode::Enumerable,
							},
						}
					},
					1,
				);
			}
			Builtin::ObjectIs => {
				let left = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let right = heap
					.get(left.edges[0])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let result = if left.data[0] == intrinsic::BIGINT
					&& right.data[0] == intrinsic::BIGINT
				{
					let a = heap.read(left.edges[1]);
					let b = heap.read(right.edges[1]);
					let cursor = frame.edges[NAME_CURSOR];
					if let Some(order) = crate::bigint::simple_order(a, b) {
						order.is_eq()
					} else if cursor == Id::NONE {
						return (
							Outcome::StartBigIntComparison {
								left: left.edges[1],
								right: right.edges[1],
							},
							1,
						);
					} else if let Some(order) =
						crate::bigint::compare_step(heap, cursor)
					{
						order.is_eq()
					} else {
						return (Outcome::Pending, 1);
					}
				} else if left.data[0] == intrinsic::TEXT
					&& right.data[0] == intrinsic::TEXT
					&& left.edges[1] != right.edges[1]
					&& heap.read(left.edges[1]).word(4)
						== heap.read(right.edges[1]).word(4)
				{
					if frame.edges[NAME_CURSOR] == Id::NONE {
						return (
							Outcome::StartTextComparison {
								left: left.edges[1],
								right: right.edges[1],
							},
							1,
						);
					}
					let Some(order) = crate::text::compare_step(
						heap,
						frame.edges[NAME_CURSOR],
					) else {
						return (Outcome::Pending, 1);
					};
					order.is_eq()
				} else {
					evaluation::same_value(&left, &right)
				};
				return (Outcome::Return(Value::Boolean(result)), 1);
			}
			Builtin::BigInt => {
				let input = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (
					Outcome::ConvertBigInt {
						input,
						cursor: frame.edges[NAME_CURSOR],
						width: None,
					},
					1,
				);
			}
			builtin @ (Builtin::BigIntAsIntN | Builtin::BigIntAsUintN) => {
				let cursor = frame.edges[NAME_CURSOR];
				let width = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				if frame.data[LOOKUP_GLOBALS] == 0 {
					let number = match to_number(heap, cursor, width) {
						Ok(number) => number,
						Err(outcome) => return (outcome, 1),
					};
					let Some(bits) = crate::coercion::to_index(number) else {
						return (Outcome::ArrayRange, 1);
					};
					frame.set_number(STATE, bits);
					frame.data[LOOKUP_GLOBALS] = 1;
					frame.edges[NAME_CURSOR] = Id::NONE;
					heap.write(frame_id, frame);
					return (Outcome::Pending, 1);
				}
				let input = heap
					.get(width.edges[0])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (
					Outcome::ConvertBigInt {
						input,
						cursor,
						width: Some((
							frame.number(STATE),
							matches!(builtin, Builtin::BigIntAsIntN),
						)),
					},
					1,
				);
			}
			builtin @ (Builtin::BigIntValueOf
			| Builtin::BigIntToString
			| Builtin::BigIntToLocaleString) => {
				let cursor = frame.edges[NAME_CURSOR];
				if heap
					.get(cursor)
					.is_some_and(|entry| entry.kind == Kind::BigIntFormat)
				{
					return (Outcome::StepBigIntFormat(cursor), 1);
				}
				let Some(value) = heap
					.get(frame.edges[GLOBAL])
					.and_then(|receiver| crate::bigint::value(heap, receiver))
				else {
					return (Outcome::NotCallable, 1);
				};
				if matches!(builtin, Builtin::BigIntValueOf) {
					return (
						Outcome::Resolved(crate::bigint::operand(value)),
						1,
					);
				}
				let radix = if matches!(builtin, Builtin::BigIntToString)
					&& let Some(argument) = heap.get(frame.edges[ARGUMENTS])
					&& !(argument.data[0] == intrinsic::PRIMITIVE
						&& Value::decode(&argument) == Some(Value::Undefined))
				{
					let radix = match to_number(heap, cursor, argument) {
						Ok(number) => libm::trunc(number),
						Err(outcome) => return (outcome, 1),
					};
					if !(2.0..=36.0).contains(&radix) {
						return (Outcome::ArrayRange, 1);
					}
					radix as u8
				} else {
					10
				};
				return (Outcome::StartBigIntFormat { value, radix }, 1);
			}
			Builtin::Number => {
				let number = match heap.get(frame.edges[ARGUMENTS]) {
					None => 0.0,
					Some(value) => {
						match convert_number(
							heap,
							frame.edges[NAME_CURSOR],
							value,
							true,
						) {
							Ok(number) => number,
							Err(outcome) => return (outcome, 1),
						}
					}
				};
				let value = Value::Number(number);
				if frame.data[CONSTRUCT] == 0 {
					return (Outcome::Return(value), 1);
				}
				return (Outcome::BoxedScalar(value), 1);
			}
			Builtin::Boolean => {
				let truthy =
					heap.get(frame.edges[ARGUMENTS]).is_some_and(|value| {
						crate::evaluation::truthy(heap, &value)
					});
				let value = Value::Boolean(truthy);
				let outcome = if frame.data[CONSTRUCT] != 0 {
					Outcome::BoxedScalar(value)
				} else {
					Outcome::Return(value)
				};
				return (outcome, 1);
			}
			builtin @ (Builtin::BooleanToString | Builtin::BooleanValueOf) => {
				let Some(value) = heap
					.get(frame.edges[GLOBAL])
					.and_then(|receiver| crate::boolean::value(heap, receiver))
				else {
					return (Outcome::NotCallable, 1);
				};
				let outcome = if builtin == Builtin::BooleanValueOf {
					Outcome::Return(Value::Boolean(value))
				} else {
					Outcome::StaticText(if value { "true" } else { "false" })
				};
				return (outcome, 1);
			}
			builtin @ (Builtin::NumberValueOf
			| Builtin::NumberToString
			| Builtin::NumberToLocaleString
			| Builtin::NumberToFixed
			| Builtin::NumberToExponential
			| Builtin::NumberToPrecision) => {
				let receiver = heap.get(frame.edges[GLOBAL]);
				let Some(value) = receiver
					.and_then(|receiver| crate::number::value(heap, receiver))
				else {
					return (Outcome::NotCallable, 1);
				};
				if matches!(builtin, Builtin::NumberValueOf) {
					return (Outcome::Return(Value::Number(value)), 1);
				}
				let format = match number_format(heap, frame, builtin, value) {
					Ok(format) => format,
					Err(outcome) => return (outcome, 1),
				};
				return (Outcome::NumberText { value, format }, 1);
			}
			builtin @ (Builtin::ParseFloat | Builtin::ParseInt) => {
				let cursor = frame.edges[NAME_CURSOR];
				if heap
					.get(cursor)
					.is_some_and(|record| record.kind == Kind::NumericString)
				{
					use syntax::NumericStep;
					let outcome = match syntax::step_numeric(heap, cursor) {
						NumericStep::Running => Outcome::Pending,
						NumericStep::Done(value) => {
							Outcome::Return(Value::Number(value))
						}
						NumericStep::Invalid => {
							Outcome::Return(Value::Number(f64::NAN))
						}
					};
					return (outcome, 1);
				}
				let argument = frame.edges[ARGUMENTS];
				let input = heap
					.get(cursor)
					.or_else(|| heap.get(argument))
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let outcome = if input.data[0] != intrinsic::TEXT {
					Outcome::ConvertBuiltinInput(input, Op::ToString)
				} else if matches!(builtin, Builtin::ParseFloat) {
					Outcome::StartParseFloat(input.edges[1])
				} else {
					Outcome::ConvertParseIntRadix {
						text: input.edges[1],
						radix: heap
							.get(argument)
							.map_or(Id::NONE, |value| value.edges[0]),
					}
				};
				return (outcome, 1);
			}
			builtin @ (Builtin::EncodeUri
			| Builtin::EncodeUriComponent
			| Builtin::DecodeUri
			| Builtin::DecodeUriComponent) => {
				let cursor = frame.edges[NAME_CURSOR];
				if heap
					.get(cursor)
					.is_some_and(|record| record.kind == Kind::UriConversion)
				{
					return (Outcome::StepUriConversion(cursor), 1);
				}
				let input = heap
					.get(cursor)
					.or_else(|| heap.get(frame.edges[ARGUMENTS]))
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let outcome = if input.data[0] == intrinsic::TEXT {
					use crate::uri::Mode;
					let mode = match builtin {
						Builtin::EncodeUri => Mode::Encode,
						Builtin::EncodeUriComponent => Mode::EncodeComponent,
						Builtin::DecodeUri => Mode::Decode,
						Builtin::DecodeUriComponent => Mode::DecodeComponent,
						_ => unreachable!(),
					};
					Outcome::StartUriConversion {
						text: input.edges[1],
						mode,
					}
				} else {
					Outcome::ConvertBuiltinInput(input, Op::ToString)
				};
				return (outcome, 1);
			}
			builtin @ (Builtin::GlobalIsFinite | Builtin::GlobalIsNaN) => {
				let input = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (
					match to_number(heap, frame.edges[NAME_CURSOR], input) {
						Ok(value) => Outcome::Return(Value::Boolean(
							if matches!(builtin, Builtin::GlobalIsFinite) {
								value.is_finite()
							} else {
								value.is_nan()
							},
						)),
						Err(outcome) => outcome,
					},
					1,
				);
			}
			method @ (Builtin::NumberIsFinite
			| Builtin::NumberIsNaN
			| Builtin::NumberIsInteger
			| Builtin::NumberIsSafeInteger) => {
				let number =
					heap.get(frame.edges[ARGUMENTS]).and_then(|value| {
						(value.data[0] == intrinsic::PRIMITIVE)
							.then(|| Value::decode(&value).unwrap())
					});
				let result = match number {
					Some(Value::Number(number)) => match method {
						Builtin::NumberIsFinite => number.is_finite(),
						Builtin::NumberIsNaN => number.is_nan(),
						Builtin::NumberIsInteger => number % 1.0 == 0.0,
						Builtin::NumberIsSafeInteger => {
							number.abs() <= 9_007_199_254_740_991.0
								&& number % 1.0 == 0.0
						}
						_ => unreachable!(),
					},
					_ => false,
				};
				return (Outcome::Return(Value::Boolean(result)), 1);
			}
			Builtin::Iterator => {
				return (
					if frame.data[CONSTRUCT] != 0
						&& frame.edges[GLOBAL] != Id::NONE
					{
						Outcome::AbstractIterator
					} else {
						Outcome::NotCallable
					},
					1,
				);
			}
			Builtin::IteratorConstructorGetter => {
				return (Outcome::IteratorConstructor, 1);
			}
			Builtin::IteratorTagGetter => {
				return (Outcome::StaticText("Iterator"), 1);
			}
			builtin @ (Builtin::IteratorConstructorSetter
			| Builtin::IteratorTagSetter) => {
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let value = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let property =
					if matches!(builtin, Builtin::IteratorConstructorSetter) {
						crate::iterator_constructor::Property::Constructor
					} else {
						crate::iterator_constructor::Property::Tag
					};
				return (
					Outcome::IteratorSetProperty {
						receiver,
						value,
						property,
						cursor: frame.edges[NAME_CURSOR],
					},
					1,
				);
			}
			Builtin::IteratorCreateHelper => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepIteratorHelper(cursor), 1);
				}
				let receiver = frame.edges[GLOBAL];
				if heap.get(receiver).is_none_or(crate::coercion::is_primitive)
				{
					return (Outcome::NotCallable, 1);
				}
				let callback = frame.edges[ARGUMENTS];
				let method = crate::iterator_helper::Method::decode(
					frame.data[BUILTIN_DIRECT],
				)
				.unwrap();
				let outcome = if !method.has_callback() {
					Outcome::ConvertIteratorLimit {
						method,
						receiver,
						limit: heap
							.get(callback)
							.unwrap_or_else(|| Record::new(Kind::Operand)),
					}
				} else if heap.get(callback).is_some_and(intrinsic::callable) {
					Outcome::StartIteratorHelper {
						method,
						receiver,
						callback,
					}
				} else {
					Outcome::InvalidIteratorCallback(receiver)
				};
				return (outcome, 1);
			}
			builtin @ (Builtin::IteratorHelperNext
			| Builtin::IteratorHelperReturn) => {
				use crate::iterator_helper::{self, Status};
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepIteratorHelper(cursor), 1);
				}
				let Some(state) = heap
					.get(frame.edges[GLOBAL])
					.and_then(|value| iterator_helper::backing(heap, value))
				else {
					return (Outcome::NotCallable, 1);
				};
				let outcome = match iterator_helper::status(heap, state) {
					Status::Idle => Outcome::EnterIteratorHelper {
						state,
						close: matches!(builtin, Builtin::IteratorHelperReturn),
					},
					Status::Done => Outcome::DoneIterator,
					Status::Running => Outcome::NotCallable,
				};
				return (outcome, 1);
			}
			Builtin::IteratorConsumer => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepIteratorConsumer(cursor), 1);
				}
				let receiver = frame.edges[GLOBAL];
				if heap.get(receiver).is_none_or(crate::coercion::is_primitive)
				{
					return (Outcome::NotCallable, 1);
				}
				let method = crate::iterator_consumer::Method::decode(
					frame.data[BUILTIN_DIRECT],
				)
				.unwrap();
				let arguments = frame.edges[ARGUMENTS];
				let outcome = if method.callback()
					&& !heap.get(arguments).is_some_and(intrinsic::callable)
				{
					Outcome::InvalidIteratorCallback(receiver)
				} else {
					Outcome::StartIteratorConsumer {
						method,
						receiver,
						arguments,
					}
				};
				return (outcome, 1);
			}
			Builtin::IteratorFrom => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepIteratorFrom(cursor), 1);
				}
				let arguments = frame.edges[ARGUMENTS];
				return (
					if heap.get(arguments).is_some_and(|input| {
						input.data[0] == intrinsic::TEXT
							|| !crate::coercion::is_primitive(input)
					}) {
						Outcome::StartIteratorFrom(arguments)
					} else {
						Outcome::NotCallable
					},
					1,
				);
			}
			builtin @ (Builtin::IteratorWrapNext
			| Builtin::IteratorWrapReturn) => {
				let Some(state) =
					heap.get(frame.edges[GLOBAL]).and_then(|receiver| {
						crate::iterator_constructor::backing(heap, receiver)
					})
				else {
					return (Outcome::NotCallable, 1);
				};
				let (receiver, method) =
					crate::iterator_protocol::acquired(heap, state);
				return (
					if matches!(builtin, Builtin::IteratorWrapNext) {
						Outcome::IteratorWrappedNext { receiver, method }
					} else {
						Outcome::IteratorWrappedReturn(receiver)
					},
					1,
				);
			}
			Builtin::ArrayPop => {
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (Outcome::ArrayPop(receiver), 1);
			}
			Builtin::ArrayToString => {
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (Outcome::ArrayToString(receiver), 1);
			}
			Builtin::ObjectToLocaleString => {
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (Outcome::ObjectToLocaleString(receiver), 1);
			}
			builtin @ (Builtin::ArrayFlat | Builtin::ArrayFlatMap) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepArrayFlatten(cursor), 1);
				}
				let Some(receiver) = heap
					.get(frame.edges[GLOBAL])
					.filter(|&value| !object::is_nullish(value))
				else {
					return (Outcome::NotCallable, 1);
				};
				return (
					Outcome::StartArrayFlatten {
						receiver,
						arguments: frame.edges[ARGUMENTS],
						mapped: builtin == Builtin::ArrayFlatMap,
					},
					1,
				);
			}
			Builtin::ArrayConcat => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepArrayConcat(cursor), 1);
				}
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				if object::is_nullish(receiver) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartArrayConcat {
						receiver,
						arguments: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			builtin @ (Builtin::ArrayFrom | Builtin::ArrayOf) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepArrayBuild(cursor), 1);
				}
				let arguments = frame.edges[ARGUMENTS];
				let variadic = matches!(builtin, Builtin::ArrayOf);
				let outcome = if !variadic
					&& (heap.get(arguments).is_none_or(object::is_nullish)
						|| !crate::array_build::valid_mapper(heap, arguments))
				{
					Outcome::NotCallable
				} else {
					Outcome::StartArrayBuild {
						constructor: frame.edges[GLOBAL],
						arguments,
						variadic,
					}
				};
				return (outcome, 1);
			}
			builtin @ (Builtin::ArrayReverse
			| Builtin::ArrayToReversed
			| Builtin::ArrayWith
			| Builtin::ArrayToSpliced
			| Builtin::ArraySplice
			| Builtin::ArrayShift
			| Builtin::ArrayUnshift
			| Builtin::TypedArrayReorder) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepArrayReorder(cursor), 1);
				}
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let typed = builtin == Builtin::TypedArrayReorder;
				let method = if typed {
					if !crate::typed_array::in_bounds_receiver(heap, receiver) {
						return (Outcome::NotCallable, 1);
					}
					crate::typed_array::reorder(frame.data[BUILTIN_DIRECT])
						.unwrap()
				} else {
					if object::is_nullish(receiver) {
						return (Outcome::NotCallable, 1);
					}
					builtin
				};
				return (
					Outcome::StartArrayReorder {
						method,
						receiver,
						arguments: frame.edges[ARGUMENTS],
						typed,
					},
					1,
				);
			}
			builtin @ (Builtin::ArrayFill | Builtin::ArrayCopyWithin) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepArrayMutation(cursor), 1);
				}
				let Some(receiver) = heap
					.get(frame.edges[GLOBAL])
					.filter(|&value| !object::is_nullish(value))
				else {
					return (Outcome::NotCallable, 1);
				};
				let method = if matches!(builtin, Builtin::ArrayFill) {
					crate::array_mutation::Method::Fill
				} else {
					crate::array_mutation::Method::CopyWithin
				};
				return (
					Outcome::StartArrayMutation {
						method,
						receiver,
						arguments: frame.edges[ARGUMENTS],
						prepared_copy: frame.data[BUILTIN_DIRECT] != 0,
					},
					1,
				);
			}
			builtin @ (Builtin::ArraySort
			| Builtin::ArrayToSorted
			| Builtin::TypedArraySort
			| Builtin::TypedArrayToSorted) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepArraySort(cursor), 1);
				}
				let comparator = frame.edges[ARGUMENTS];
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let typed = matches!(
					builtin,
					Builtin::TypedArraySort | Builtin::TypedArrayToSorted
				);
				if !crate::array_sort::valid_comparator(heap, comparator)
					|| if typed {
						!crate::typed_array::in_bounds_receiver(heap, receiver)
					} else {
						object::is_nullish(receiver)
					} {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartArraySort {
						receiver,
						comparator,
						copy: matches!(
							builtin,
							Builtin::ArrayToSorted
								| Builtin::TypedArrayToSorted
						),
						typed,
					},
					1,
				);
			}
			method @ (Builtin::ArrayEvery
			| Builtin::ArraySome
			| Builtin::ArrayForEach
			| Builtin::ArrayReduce
			| Builtin::ArrayReduceRight
			| Builtin::ArrayIncludes
			| Builtin::ArrayIndexOf
			| Builtin::ArrayLastIndexOf
			| Builtin::ArrayFind
			| Builtin::ArrayFindIndex
			| Builtin::ArrayFindLast
			| Builtin::ArrayFindLastIndex
			| Builtin::ArrayAt
			| Builtin::ArraySlice
			| Builtin::ArrayMap
			| Builtin::ArrayFilter
			| Builtin::TypedArrayTraversal) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepArrayTraversal(cursor), 1);
				}
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let typed = matches!(method, Builtin::TypedArrayTraversal);
				if object::is_nullish(receiver)
					|| typed
						&& !crate::typed_array::in_bounds_receiver(
							heap, receiver,
						) {
					return (Outcome::NotCallable, 1);
				}
				let method = if typed {
					crate::typed_array::traversal(frame.data[BUILTIN_DIRECT])
						.unwrap()
				} else {
					method
				};
				return (
					Outcome::StartArrayTraversal {
						method,
						receiver,
						arguments: frame.edges[ARGUMENTS],
						typed,
						prepared_slice: method == Builtin::ArraySlice
							&& frame.data[BUILTIN_DIRECT] != 0,
					},
					1,
				);
			}
			builtin @ (Builtin::ArrayJoin
			| Builtin::TypedArrayJoin
			| Builtin::TypedArrayToLocaleString
			| Builtin::ArrayToLocaleString) => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepArrayJoin(cursor), 1);
				}
				let Some(receiver) = heap.get(frame.edges[GLOBAL]) else {
					return (Outcome::NotCallable, 1);
				};
				let typed = matches!(
					builtin,
					Builtin::TypedArrayJoin | Builtin::TypedArrayToLocaleString
				);
				if object::is_nullish(receiver)
					|| typed
						&& !crate::typed_array::in_bounds_receiver(
							heap, receiver,
						) {
					return (Outcome::NotCallable, 1);
				}
				if matches!(
					builtin,
					Builtin::ArrayToLocaleString
						| Builtin::TypedArrayToLocaleString
				) {
					return (
						Outcome::StartArrayToLocaleString { receiver, typed },
						1,
					);
				}
				let separator = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (
					Outcome::StartArrayJoin {
						receiver,
						separator,
						typed,
					},
					1,
				);
			}
			Builtin::Array | Builtin::ArrayPush => {
				let constructor = frame_builtin(frame) == Some(Builtin::Array);
				if !constructor
					&& heap
						.get(frame.edges[NAME_CURSOR])
						.is_some_and(|cursor| cursor.kind == Kind::ArrayPush)
				{
					return (
						Outcome::StepArrayPush(frame.edges[NAME_CURSOR]),
						1,
					);
				}
				if frame.data[LOOKUP_GLOBALS] == 0 {
					if constructor {
						let args = frame.edges[ARGUMENTS];
						if let Some(arg) = heap.get(args)
							&& arg.edges[0] == Id::NONE
							&& let Some(Value::Number(number)) =
								Value::decode(&arg)
						{
							return (
								array::array_length(number).map_or(
									Outcome::ArrayRange,
									|length| Outcome::ArrayBegin {
										length,
										items: Id::NONE,
									},
								),
								1,
							);
						}
						return (
							Outcome::ArrayBegin {
								length: 0,
								items: args,
							},
							1,
						);
					}
					let Some(target) = heap.get(frame.edges[GLOBAL]) else {
						return (Outcome::NotCallable, 1);
					};
					if target.kind != Kind::Array {
						if object::is_nullish(target) {
							return (Outcome::NotCallable, 1);
						}
						return (
							Outcome::StartArrayPush {
								receiver: target,
								arguments: frame.edges[ARGUMENTS],
							},
							1,
						);
					}
					let arguments = frame.edges[ARGUMENTS];
					if !array::length_writable(target)
						|| !object::is_extensible(target)
						|| array::length(heap, frame.edges[GLOBAL]) == u32::MAX
						|| arguments != Id::NONE
							&& !object::array_index_prototype_clear(
								heap, target,
							) {
						let receiver =
							object::from_id(heap, frame.edges[GLOBAL]).unwrap();
						return (
							Outcome::StartArrayPush {
								receiver,
								arguments,
							},
							1,
						);
					}
					frame.edges[NAME_CURSOR] = arguments;
					frame.data[LOOKUP_GLOBALS] = 1;
				} else if let Some(value) = heap.get(frame.edges[NAME_CURSOR]) {
					let target = frame.edges[GLOBAL];
					if !object::is_extensible(heap.read(target)) {
						return (Outcome::NotCallable, 1);
					}
					if array::length(heap, target) == u32::MAX {
						let receiver = object::from_id(heap, target).unwrap();
						return (
							Outcome::StartArrayPush {
								receiver,
								arguments: frame.edges[NAME_CURSOR],
							},
							1,
						);
					}
					return (Outcome::ArrayAppend { target, value }, 1);
				} else if constructor {
					let result =
						object::from_id(heap, frame.edges[GLOBAL]).unwrap();
					return (Outcome::Resolved(result), 1);
				} else {
					let length =
						f64::from(array::length(heap, frame.edges[GLOBAL]));
					return (Outcome::Return(Value::Number(length)), 1);
				}
			}
			Builtin::MathNumeric => {
				let (_, operation) =
					math::method(frame.data[BUILTIN_DIRECT]).unwrap();
				let second = frame.data[LOOKUP_GLOBALS] != 0;
				let mut argument = heap.get(frame.edges[ARGUMENTS]);
				if second {
					argument = argument.and_then(|arg| heap.get(arg.edges[0]));
				}
				let value =
					argument.unwrap_or_else(|| Record::new(Kind::Operand));
				let number =
					match to_number(heap, frame.edges[NAME_CURSOR], value) {
						Ok(number) => number,
						Err(outcome) => return (outcome, 1),
					};
				let result = match operation {
					math::Operation::Unary(apply) => apply(number),
					math::Operation::Binary(apply) if second => {
						apply(f64::from_bits(frame.number(STATE)), number)
					}
					math::Operation::Binary(_) => {
						frame.set_number(STATE, number.to_bits());
						frame.data[LOOKUP_GLOBALS] = 1;
						frame.edges[NAME_CURSOR] = Id::NONE;
						heap.write(frame_id, frame);
						return (Outcome::Pending, 1);
					}
				};
				return (Outcome::Return(Value::Number(result)), 1);
			}
			Builtin::ArrayBuffer => {
				return (array_buffer_step(heap, frame_id, frame), 1);
			}
			Builtin::TypedArray => {
				return (typed_array_step(heap, frame_id, frame), 1);
			}
			Builtin::TypedArrayIntrinsic => return (Outcome::NotCallable, 1),
			Builtin::TypedArraySet => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepTypedArraySet(cursor), 1);
				}
				let Some(target) = heap
					.get(frame.edges[GLOBAL])
					.filter(|value| value.data[0] == intrinsic::TYPED_ARRAY)
				else {
					return (Outcome::NotCallable, 1);
				};
				return (
					Outcome::StartTypedArraySet {
						target: target.edges[1],
						source: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			Builtin::TypedArrayOf => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepTypedArrayOf(cursor), 1);
				}
				return (
					Outcome::StartTypedArrayOf {
						constructor: frame.edges[GLOBAL],
						arguments: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			Builtin::TypedArrayFrom => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepTypedArrayFrom(cursor), 1);
				}
				return (
					Outcome::StartTypedArrayFrom {
						constructor: frame.edges[GLOBAL],
						arguments: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			Builtin::TypedArrayFill | Builtin::TypedArrayCopyWithin => {
				let cursor = frame.edges[NAME_CURSOR];
				let copy =
					frame_builtin(frame) == Some(Builtin::TypedArrayCopyWithin);
				if cursor != Id::NONE {
					let outcome = if copy {
						Outcome::StepTypedArrayCopyWithin(cursor)
					} else {
						Outcome::StepTypedArrayFill(cursor)
					};
					return (outcome, 1);
				}
				let Some(target) =
					heap.get(frame.edges[GLOBAL]).filter(|value| {
						crate::typed_array::in_bounds_receiver(heap, *value)
					})
				else {
					return (Outcome::NotCallable, 1);
				};
				let arguments = frame.edges[ARGUMENTS];
				let outcome = if copy {
					Outcome::StartTypedArrayCopyWithin {
						view: target.edges[1],
						arguments,
					}
				} else {
					Outcome::StartTypedArrayFill {
						target: target.edges[1],
						arguments,
					}
				};
				return (outcome, 1);
			}
			Builtin::TypedArraySubarray | Builtin::TypedArraySlice => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepTypedArrayRange(cursor), 1);
				}
				let Some(target) = heap
					.get(frame.edges[GLOBAL])
					.filter(|target| target.data[0] == intrinsic::TYPED_ARRAY)
				else {
					return (Outcome::NotCallable, 1);
				};
				let slice =
					frame_builtin(frame) == Some(Builtin::TypedArraySlice);
				if slice
					&& !crate::typed_array::in_bounds_receiver(heap, target)
				{
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartTypedArrayRange {
						target: target.edges[1],
						arguments: frame.edges[ARGUMENTS],
						slice,
					},
					1,
				);
			}
			Builtin::GeneratorNext
			| Builtin::GeneratorReturn
			| Builtin::GeneratorThrow => {
				use crate::generator::Resume;
				let Some(context) = generator_context(heap, frame) else {
					return (Outcome::NotCallable, 1);
				};
				let resume = match frame_builtin(frame).unwrap() {
					Builtin::GeneratorNext => Resume::Next,
					Builtin::GeneratorReturn => Resume::Return,
					Builtin::GeneratorThrow => Resume::Throw,
					_ => unreachable!(),
				};
				let value = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (
					Outcome::ResumeGenerator {
						context,
						resume,
						value,
					},
					1,
				);
			}
			builtin @ (Builtin::AsyncGeneratorNext
			| Builtin::AsyncGeneratorReturn
			| Builtin::AsyncGeneratorThrow) => {
				use crate::generator::Resume;
				let resume = match builtin {
					Builtin::AsyncGeneratorNext => Resume::Next,
					Builtin::AsyncGeneratorReturn => Resume::Return,
					Builtin::AsyncGeneratorThrow => Resume::Throw,
					_ => unreachable!(),
				};
				let generator =
					heap.get(frame.edges[GLOBAL]).and_then(|receiver| {
						crate::async_generator::state(heap, receiver)
					});
				let value = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (
					Outcome::ResumeAsyncGenerator {
						generator,
						resume,
						value,
					},
					1,
				);
			}
			Builtin::Species => {
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (Outcome::Resolved(receiver), 1);
			}
			Builtin::TypedArrayGetter => {
				let view = heap
					.get(frame.edges[GLOBAL])
					.filter(|input| input.data[0] == intrinsic::TYPED_ARRAY);
				let getter = frame.data[BUILTIN_DIRECT];
				let result = match view {
					Some(view) if getter == crate::typed_array::TAG => {
						Outcome::StaticText(
							buffer::element_type(heap.read(view.edges[1]))
								.name(),
						)
					}
					Some(view) => {
						Outcome::Resolved(crate::typed_array::access(
							heap,
							heap.read(view.edges[1]),
							getter,
						))
					}
					None if getter == crate::typed_array::TAG => {
						Outcome::Return(Value::Undefined)
					}
					None => Outcome::NotCallable,
				};
				return (result, 1);
			}
			Builtin::DataView | Builtin::DataViewMethod => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepDataView(cursor), 1);
				}
				let arguments = frame.edges[ARGUMENTS];
				let result = if frame_builtin(frame) == Some(Builtin::DataView)
				{
					if frame.data[CONSTRUCT] == 0 {
						return (Outcome::NotCallable, 1);
					}
					let Some(buffer) = heap.get(arguments).filter(|value| {
						value.data[0] == intrinsic::ARRAY_BUFFER
					}) else {
						return (Outcome::NotCallable, 1);
					};
					Outcome::StartDataView {
						target: buffer.edges[1],
						arguments: buffer.edges[0],
						method: None,
					}
				} else {
					let Some(view) = heap
						.get(frame.edges[GLOBAL])
						.and_then(|value| crate::data_view::view(heap, value))
					else {
						return (Outcome::NotCallable, 1);
					};
					Outcome::StartDataView {
						target: view,
						arguments,
						method: Some(frame.data[BUILTIN_DIRECT]),
					}
				};
				return (result, 1);
			}
			Builtin::ArrayBufferIsView => {
				let view =
					heap.get(frame.edges[ARGUMENTS]).is_some_and(|input| {
						input.data[0] == intrinsic::TYPED_ARRAY
							|| crate::data_view::view(heap, input).is_some()
					});
				return (Outcome::Return(Value::Boolean(view)), 1);
			}
			Builtin::ArrayBufferGetter => {
				let Some((_, backing)) = array_buffer_receiver(heap, frame)
				else {
					return (Outcome::NotCallable, 1);
				};
				let value =
					buffer::accessor(backing, frame.data[BUILTIN_DIRECT]);
				return (Outcome::Return(value), 1);
			}
			Builtin::ArrayBufferResize => {
				let cursor = frame.edges[NAME_CURSOR];
				if heap
					.get(cursor)
					.is_some_and(|state| state.kind == Kind::BufferResize)
				{
					return (Outcome::StepBufferResize(cursor), 1);
				}
				let Some((target, backing)) =
					array_buffer_receiver(heap, frame)
						.filter(|&(_, backing)| buffer::resizable(backing))
				else {
					return (Outcome::NotCallable, 1);
				};
				let argument = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let length = match to_number(heap, cursor, argument) {
					Ok(value) => crate::coercion::to_index(value),
					Err(outcome) => return (outcome, 1),
				};
				let Some(length) = length else {
					return (Outcome::ArrayRange, 1);
				};
				if buffer::detached(backing) {
					return (Outcome::NotCallable, 1);
				}
				if length > u64::from(buffer::maximum(backing)) {
					return (Outcome::ArrayRange, 1);
				}
				return (
					Outcome::StartBufferResize {
						target,
						length: length as u32,
					},
					1,
				);
			}
			Builtin::ArrayBufferSlice => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepBufferSlice(cursor), 1);
				}
				let Some((source, backing)) =
					array_buffer_receiver(heap, frame)
				else {
					return (Outcome::NotCallable, 1);
				};
				if buffer::detached(backing) {
					return (Outcome::NotCallable, 1);
				}
				return (
					Outcome::StartBufferSlice {
						source,
						arguments: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			method @ (Builtin::ArrayBufferTransfer
			| Builtin::ArrayBufferTransferToFixed) => {
				let cursor = frame.edges[NAME_CURSOR];
				if heap
					.get(cursor)
					.is_some_and(|state| state.kind == Kind::BufferTransfer)
				{
					return (Outcome::StepBufferTransfer(cursor), 1);
				}
				let Some((source, backing)) =
					array_buffer_receiver(heap, frame)
				else {
					return (Outcome::NotCallable, 1);
				};
				let argument = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let length = if argument.data[0] == intrinsic::PRIMITIVE
					&& Value::decode(&argument) == Some(Value::Undefined)
				{
					u64::from(buffer::byte_length(backing))
				} else {
					let length = match to_number(heap, cursor, argument) {
						Ok(value) => crate::coercion::to_index(value),
						Err(outcome) => return (outcome, 1),
					};
					let Some(length) = length else {
						return (Outcome::ArrayRange, 1);
					};
					length
				};
				if buffer::detached(backing) {
					return (Outcome::NotCallable, 1);
				}
				let maximum = (matches!(method, Builtin::ArrayBufferTransfer)
					&& buffer::resizable(backing))
				.then(|| buffer::maximum(backing));
				if length > u64::from(maximum.unwrap_or(u32::MAX)) {
					return (Outcome::ArrayRange, 1);
				}
				return (
					Outcome::StartBufferTransfer {
						source,
						length: length as u32,
						maximum,
					},
					1,
				);
			}
			Builtin::FinalizationRegistry => {
				if frame.data[CONSTRUCT] == 0 {
					return (Outcome::NotCallable, 1);
				}
				let Some(callback) = heap
					.get(frame.edges[ARGUMENTS])
					.filter(|&callback| intrinsic::callable(callback))
				else {
					return (Outcome::NotCallable, 1);
				};
				return if frame.edges[GLOBAL] == Id::NONE {
					(Outcome::FinalizationRegistry(callback), 1)
				} else {
					(
						Outcome::FinalizationRegistryPrototype(
							frame.edges[ARGUMENTS],
						),
						1,
					)
				};
			}
			Builtin::Register => {
				let registry = frame.edges[GLOBAL];
				if registry == Id::NONE
					|| heap
						.get(registry)
						.is_none_or(|record| record.kind != Kind::Registry)
				{
					return (Outcome::NotCallable, 1);
				}
				let Some(argument) = heap.get(frame.edges[ARGUMENTS]) else {
					return (Outcome::NotCallable, 1);
				};
				let Some(target) = weak::can_be_held_weakly(heap, argument)
				else {
					return (Outcome::NotCallable, 1);
				};
				let held = heap
					.get(argument.edges[0])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				if weak::identity(held) == Some(target) {
					return (Outcome::NotCallable, 1);
				}
				let token = if let Some(argument) = heap.get(held.edges[0]) {
					if argument.data[0] == intrinsic::PRIMITIVE
						&& Value::decode(&argument) == Some(Value::Undefined)
					{
						Id::NONE
					} else if let Some(token) =
						weak::can_be_held_weakly(heap, argument)
					{
						token
					} else {
						return (Outcome::NotCallable, 1);
					}
				} else {
					Id::NONE
				};
				return (
					Outcome::Register {
						registry,
						target,
						held,
						token,
					},
					1,
				);
			}
			Builtin::Unregister => {
				let registry_id = frame.edges[GLOBAL];
				let Some(registry) = heap
					.get(registry_id)
					.filter(|record| record.kind == Kind::Registry)
				else {
					return (Outcome::NotCallable, 1);
				};
				let Some(argument) = heap.get(frame.edges[ARGUMENTS]) else {
					return (Outcome::NotCallable, 1);
				};
				let Some(token) = weak::can_be_held_weakly(heap, argument)
				else {
					return (Outcome::NotCallable, 1);
				};
				if frame.data[LOOKUP_GLOBALS] == 0 {
					frame.edges[NAME_CURSOR] =
						registry.edges[finalizer::REGISTRY_HEAD];
					frame.data[LOOKUP_GLOBALS] = 1;
				} else if let Some(link) = heap.get(frame.edges[NAME_CURSOR]) {
					let id = link.edges[finalizer::REGISTRATION];
					let registration = heap.read(id);
					frame.edges[NAME_CURSOR] = link.edges[finalizer::LINK_NEXT];
					if registration.edges[finalizer::TOKEN] == token {
						finalizer::unregister(heap, registry_id, id);
						frame.data[BUILTIN_DIRECT] = 1;
					}
				} else {
					return (
						Outcome::Return(Value::Boolean(
							frame.data[BUILTIN_DIRECT] != 0,
						)),
						1,
					);
				}
			}
			Builtin::WeakRef => {
				if frame.data[CONSTRUCT] == 0 {
					return (Outcome::NotCallable, 1);
				}
				let Some(argument) = heap.get(frame.edges[ARGUMENTS]) else {
					return (Outcome::NotCallable, 1);
				};
				let Some(target) = weak::can_be_held_weakly(heap, argument)
				else {
					return (Outcome::NotCallable, 1);
				};
				return (
					Outcome::WeakRefConstruct {
						target,
						custom: frame.edges[GLOBAL] != Id::NONE,
					},
					1,
				);
			}
			Builtin::WeakDeref => {
				if frame.data[LOOKUP_GLOBALS] == 0 {
					let Some(reference) = heap
						.get(frame.edges[GLOBAL])
						.filter(|record| record.kind == Kind::Weak)
					else {
						return (Outcome::NotCallable, 1);
					};
					let target = reference.edges[0];
					if target == Id::NONE || !heap.weak_target_live(target) {
						return (Outcome::Return(Value::Undefined), 1);
					}
					frame.edges[GLOBAL_CURSOR] = target;
					frame.edges[NAME_CURSOR] = kept;
					frame.data[LOOKUP_GLOBALS] = 1;
				} else if let Some(entry) = heap.get(frame.edges[NAME_CURSOR]) {
					if entry.edges[1] == frame.edges[GLOBAL_CURSOR] {
						return (
							Outcome::Weak {
								target: entry.edges[1],
								keep: false,
								construct: false,
							},
							1,
						);
					}
					frame.edges[NAME_CURSOR] = entry.edges[0];
				} else {
					return (
						Outcome::Weak {
							target: frame.edges[GLOBAL_CURSOR],
							keep: true,
							construct: false,
						},
						1,
					);
				}
			}
			Builtin::DateUtc => return (date_calendar(frame, true), 1),
			Builtin::RegExpReplace => {
				let receiver = frame.edges[GLOBAL];
				let cursor = frame.edges[NAME_CURSOR];
				let outcome = if cursor != Id::NONE {
					Outcome::StepRegExpReplace(cursor)
				} else if heap
					.get(receiver)
					.is_none_or(crate::coercion::is_primitive)
				{
					Outcome::NotCallable
				} else {
					Outcome::StartRegExpReplace {
						receiver,
						arguments: frame.edges[ARGUMENTS],
					}
				};
				return (outcome, 1);
			}
			method @ (Builtin::RegExpSplit
			| Builtin::RegExpMatchAll
			| Builtin::StringMatchAll) => {
				let receiver = frame.edges[GLOBAL];
				let cursor = frame.edges[NAME_CURSOR];
				let outcome = if cursor != Id::NONE {
					Outcome::StepRegExpDerived(cursor)
				} else if heap.get(receiver).is_none_or(|value| {
					if method == Builtin::StringMatchAll {
						object::is_nullish(value)
					} else {
						crate::coercion::is_primitive(value)
					}
				}) {
					Outcome::NotCallable
				} else {
					Outcome::StartRegExpDerived {
						method,
						receiver,
						arguments: frame.edges[ARGUMENTS],
					}
				};
				return (outcome, 1);
			}
			Builtin::RegExpIteratorNext => {
				use crate::regexp::derived::iterator::{self, Entry};
				let cursor = frame.edges[NAME_CURSOR];
				let outcome = if cursor != Id::NONE {
					Outcome::StepRegExpDerived(cursor)
				} else {
					match iterator::entry(heap, frame.edges[GLOBAL]) {
						Entry::Ready(iterator) => {
							Outcome::EnterRegExpIterator(iterator)
						}
						Entry::Done => Outcome::DoneIterator,
						Entry::Invalid => Outcome::NotCallable,
					}
				};
				return (outcome, 1);
			}
			builtin @ (Builtin::RegExp
			| Builtin::RegExpExec
			| Builtin::RegExpTest
			| Builtin::RegExpFlag
			| Builtin::RegExpFlags
			| Builtin::RegExpSource
			| Builtin::RegExpEscape
			| Builtin::RegExpToString
			| Builtin::RegExpSearch
			| Builtin::StringSearchRegExp
			| Builtin::RegExpMatch
			| Builtin::StringMatchRegExp) => {
				let cursor = frame.edges[NAME_CURSOR];
				let outcome = if cursor == Id::NONE {
					Outcome::StartRegExp {
						operation: builtin,
						variant: frame.data[BUILTIN_DIRECT],
						arguments: frame.edges[ARGUMENTS],
						receiver: frame.edges[GLOBAL],
						constructing: frame.data[CONSTRUCT] != 0,
					}
				} else {
					Outcome::StepRegExp(cursor)
				};
				return (outcome, 1);
			}
			Builtin::DateParse => {
				let cursor = heap.get(frame.edges[NAME_CURSOR]);
				let value = cursor
					.or_else(|| heap.get(frame.edges[ARGUMENTS]))
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let outcome = if value.data[0] == intrinsic::TEXT {
					Outcome::DateInput {
						value,
						construct: false,
					}
				} else {
					Outcome::ConvertBuiltinInput(value, Op::ToString)
				};
				return (outcome, 1);
			}
			Builtin::Date => {
				let constructor = frame.data[CONSTRUCT] != 0;
				if constructor
					&& let Some(input) = heap.get(frame.edges[ARGUMENTS])
				{
					if input.edges[0] != Id::NONE {
						return (date_calendar(frame, false), 1);
					}
					if let Some(backing) = date::backing(heap, input) {
						let time = date::time(heap, backing);
						return (Outcome::Date { time, method: None }, 1);
					}
					let value =
						heap.get(frame.edges[NAME_CURSOR]).unwrap_or(input);
					let outcome = if crate::coercion::is_primitive(value) {
						Outcome::DateInput {
							value,
							construct: true,
						}
					} else {
						Outcome::ConvertBuiltinInput(value, Op::ToDatePrimitive)
					};
					return (outcome, 1);
				}
				if frame.data[LOOKUP_GLOBALS] == 0 {
					let time = (host.clock)() as f64;
					frame.set_number(STATE, date::clip(time).to_bits());
					frame.data[LOOKUP_GLOBALS] = 1;
					heap.write(frame_id, frame);
					return (Outcome::Pending, 1);
				}
				let time = f64::from_bits(frame.number(STATE));
				return (
					Outcome::Date {
						time,
						method: (!constructor).then_some(date::Method::String),
					},
					1,
				);
			}
			Builtin::DateMethod => {
				let backing = heap
					.get(frame.edges[GLOBAL])
					.and_then(|receiver| date::backing(heap, receiver));
				let Some(backing) = backing else {
					return (Outcome::NotCallable, 1);
				};
				let time = date::time(heap, backing);
				let method = date::method(frame.data[BUILTIN_DIRECT]);
				return (Outcome::Date { time, method }, 1);
			}
			Builtin::DateSetter => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepDateSetter(cursor), 1);
				}
				let backing = heap
					.get(frame.edges[GLOBAL])
					.and_then(|receiver| date::backing(heap, receiver));
				let Some(backing) = backing else {
					return (Outcome::NotCallable, 1);
				};
				return (
					Outcome::StartDateSetter {
						backing,
						method: frame.data[BUILTIN_DIRECT],
						arguments: frame.edges[ARGUMENTS],
					},
					1,
				);
			}
			Builtin::DateToJson => {
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (
					Outcome::DateToJson {
						receiver,
						cursor: frame.edges[NAME_CURSOR],
					},
					1,
				);
			}
			Builtin::DatePrimitive => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepDatePrimitive(cursor), 1);
				}
				let receiver = heap
					.get(frame.edges[GLOBAL])
					.filter(|value| object::stores_properties(*value));
				let hint = heap
					.get(frame.edges[ARGUMENTS])
					.and_then(|value| date::conversion_hint(heap, value));
				let outcome = match (receiver, hint) {
					(Some(receiver), Some(hint)) => {
						Outcome::StartDatePrimitive { receiver, hint }
					}
					_ => Outcome::NotCallable,
				};
				return (outcome, 1);
			}
			Builtin::FunctionHasInstance => {
				let constructor = heap
					.get(frame.edges[GLOBAL])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let value = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				return (Outcome::InstanceCall { constructor, value }, 1);
			}
			builtin @ (Builtin::Function
			| Builtin::GeneratorFunction
			| Builtin::AsyncFunction
			| Builtin::AsyncGeneratorFunction) => {
				use generated::FunctionKind;
				let kind = match builtin {
					Builtin::Function => FunctionKind::Normal,
					Builtin::GeneratorFunction => FunctionKind::Generator,
					Builtin::AsyncFunction => FunctionKind::Async,
					Builtin::AsyncGeneratorFunction => {
						FunctionKind::AsyncGenerator
					}
					_ => unreachable!(),
				};
				return (
					Outcome::StartGenerated(generated::Input::Function {
						arguments: frame.edges[ARGUMENTS],
						kind,
					}),
					1,
				);
			}
			Builtin::Eval => {
				let mut argument = heap
					.get(frame.edges[ARGUMENTS])
					.unwrap_or_else(|| Record::new(Kind::Operand));
				if argument.data[0] != intrinsic::TEXT {
					argument.data[2] = 0;
					return (Outcome::Resolved(argument), 1);
				}
				let source = heap.read(argument.edges[1]).edges[0];
				let direct = frame.data[BUILTIN_DIRECT] != 0;
				return (
					Outcome::StartGenerated(generated::Input::Eval {
						source,
						direct,
					}),
					1,
				);
			}
			Builtin::FunctionCall
			| Builtin::FunctionApply
			| Builtin::FunctionBind
			| Builtin::BoundFunction => unreachable!(),
			Builtin::JsonStringify => {
				let cursor = frame.edges[NAME_CURSOR];
				if cursor != Id::NONE {
					return (Outcome::StepStringify(cursor), 1);
				}
				return (Outcome::StartStringify(frame.edges[ARGUMENTS]), 1);
			}
			Builtin::JsonParse => {
				let converted = frame.edges[NAME_CURSOR];
				if let Some(cursor) = heap.get(converted)
					&& cursor.kind == Kind::JsonRevive
				{
					return (Outcome::StepJsonRevive(converted), 1);
				}
				let argument = heap
					.get(converted)
					.or_else(|| heap.get(frame.edges[ARGUMENTS]))
					.unwrap_or_else(|| Record::new(Kind::Operand));
				let outcome = if argument.data[0] == intrinsic::TEXT {
					let source = heap.read(argument.edges[1]).edges[0];
					Outcome::StartGenerated(generated::Input::JsonParse(source))
				} else {
					Outcome::ConvertBuiltinInput(argument, Op::ToString)
				};
				return (outcome, 1);
			}
			builtin @ (Builtin::Max | Builtin::Min | Builtin::Hypot) => {
				return math_arguments(
					heap,
					frame_id,
					frame,
					builtin.math_aggregate().unwrap(),
				);
			}
		},
		GENERATING => {
			return (Outcome::AdvanceGenerated(frame.edges[NAME_CURSOR]), 1);
		}
		CREATE_SCRIPT_RECEIVER => {
			let function = heap.read(frame.edges[NAME_CURSOR]);
			if let Some(heritage) = crate::class::heritage(heap, function) {
				if crate::class::uses_derived_body(heritage) {
					return (
						Outcome::CreateScriptReceiver { derived: true },
						1,
					);
				}
				let parent = crate::class::superclass(heap, heritage);
				if parent.data[0] == intrinsic::PROXY {
					return (
						Outcome::StartProxyCall {
							function: parent,
							arguments: frame.edges[ARGUMENTS],
							new_target: frame.edges[GLOBAL],
							construct: true,
						},
						1,
					);
				}
				if parent.data[0] == intrinsic::SCRIPT_FUNCTION {
					frame.edges[NAME_CURSOR] = parent.edges[1];
					heap.write(frame_id, frame);
					return (Outcome::Pending, 1);
				}
				if intrinsic::is_bound(parent) {
					frame.edges[NAME_CURSOR] = parent.edges[1];
					frame.data[PHASE] = CALL_BOUND;
					heap.write(frame_id, frame);
					return (Outcome::Pending, 1);
				}
				let builtin = Builtin::from_operand(parent);
				if builtin == Some(Builtin::Object) {
					return (
						Outcome::ConstructFromPrototype(frame.edges[GLOBAL]),
						1,
					);
				}
				if let Some(builtin) =
					builtin.filter(|builtin| builtin.uses_new_target())
				{
					set_frame_builtin(&mut frame, builtin);
					frame.data[BUILTIN_DIRECT] = parent.data[3];
					frame.edges[NAME_CURSOR] = Id::NONE;
					frame.data[PHASE] = INVOKE_BUILTIN;
					heap.write(frame_id, frame);
					return (Outcome::Pending, 1);
				}
				return (Outcome::NotCallable, 1);
			}
			return (Outcome::CreateScriptReceiver { derived: false }, 1);
		}
		CREATE_OBJECT_RECEIVER => {
			return (Outcome::ConstructFromPrototype(frame.edges[GLOBAL]), 1);
		}
		GATHER_SPREAD => return (Outcome::GatherSpread, 1),
		CALL_WITH_THIS => return (Outcome::BindExplicitCall, 1),
		phase @ (APPLY_ARGUMENTS | APPLY_CONSTRUCT) => {
			let source = if phase == APPLY_CONSTRUCT {
				frame.edges[ARGUMENTS]
			} else {
				heap.get(frame.edges[ARGUMENTS])
					.map_or(Id::NONE, |receiver| receiver.edges[0])
			};
			return (
				Outcome::ApplyArguments {
					source,
					cursor: frame.edges[GLOBAL_CURSOR],
					reflect: phase == APPLY_CONSTRUCT
						|| frame.data[BUILTIN_DIRECT] != 0,
				},
				1,
			);
		}
		BIND_FUNCTION => match frame.data[LOOKUP_GLOBALS] {
			BIND_INIT => {
				let target = heap.read(frame.edges[NAME_CURSOR]);
				if !intrinsic::callable(target) {
					return (Outcome::NotCallable, 1);
				}
				let prefix = heap
					.get(frame.edges[ARGUMENTS])
					.map_or(Id::NONE, |value| value.edges[0]);
				frame.set_number(STATE, u64::from(prefix.get()));
				frame.set_number(BINDING, 0);
				frame.data[LOOKUP_GLOBALS] = BIND_COUNT;
				heap.write(frame_id, frame);
				return (Outcome::Pending, 1);
			}
			BIND_COUNT => {
				let cursor = frame.number(STATE) as u32;
				if cursor == 0 {
					frame.data[LOOKUP_GLOBALS] = BIND_CHECK_LENGTH;
				} else {
					let operand = heap.read(Id::new(cursor));
					frame.set_number(STATE, u64::from(operand.edges[0].get()));
					frame.set_number(BINDING, frame.number(BINDING) + 1);
				}
				heap.write(frame_id, frame);
				return (Outcome::Pending, 1);
			}
			BIND_CHECK_LENGTH => {
				frame.data[LOOKUP_GLOBALS] = BIND_WAIT_HAS_LENGTH;
				let target = heap.read(frame.edges[NAME_CURSOR]);
				heap.write(frame_id, frame);
				return (Outcome::BindHasOwnLength { target }, 1);
			}
			BIND_READ_LENGTH => {
				frame.data[LOOKUP_GLOBALS] = BIND_WAIT_LENGTH;
				let target = heap.read(frame.edges[NAME_CURSOR]);
				heap.write(frame_id, frame);
				return (Outcome::BindReadLength { target }, 1);
			}
			BIND_READ_NAME => {
				frame.data[LOOKUP_GLOBALS] = BIND_WAIT_NAME;
				let target = heap.read(frame.edges[NAME_CURSOR]);
				heap.write(frame_id, frame);
				return (Outcome::BindReadName { target }, 1);
			}
			BIND_BUILD_NAME => return (Outcome::BindBuildName, 1),
			_ => unreachable!(),
		},
		CALL_BOUND => return (Outcome::StepBoundCall, 1),
		GLOBAL_PROPERTY => {
			return (
				Outcome::FindGlobalProperty {
					object: frame.edges[GLOBAL],
					search: frame.edges[NAME_CURSOR],
				},
				1,
			);
		}
		INVOKE_SCRIPT => {
			let function = heap.read(frame.edges[NAME_CURSOR]);
			return (
				Outcome::Call {
					code: function.edges[0],
					scope: function.edges[1],
					asynchronous: function.data[0] != 0
						&& function.data[lexical::GENERATOR_CLOSURE] == 0,
				},
				1,
			);
		}
		SCRIPT_RETURNED => {
			let value = heap.read(frame.edges[RESULT]);
			let result = match frame.data[RESUME] {
				0 => Outcome::NotCallable,
				1 if frame_builtin(frame) == Some(Builtin::JsonParse) => {
					let callback = heap
						.get(frame.edges[ARGUMENTS])
						.map_or(Id::NONE, |input| input.edges[0]);
					if heap.get(callback).is_some_and(intrinsic::callable) {
						Outcome::StartJsonRevive { value, callback }
					} else {
						Outcome::Resolved(value)
					}
				}
				1 => Outcome::Resolved(value),
				2 => Outcome::Throw(value),
				_ => Outcome::UninitializedReceiver,
			};
			return (result, 1);
		}
		RESERVE_COMPLETION => {
			let id = BindingId(frame.number(BINDING));
			if binding_for(host.bindings, id).is_some() {
				return (Outcome::ReserveCompletion, 1);
			}
			return (Outcome::Return(Value::Undefined), 1);
		}
		INVOKE => {
			let id = BindingId(frame.number(BINDING));
			let Some(binding) = binding_for(host.bindings, id) else {
				return (Outcome::Return(Value::Undefined), 1);
			};
			let input = NativeFrame {
				heap,
				record: frame,
				instance: host.instance,
			};
			let result = (binding.step)(host.context, input);
			let work = result.work.get();
			if result.work > binding.max_step_work {
				return (Outcome::WorkLimit(id), work);
			}
			let outcome = match result.action {
				NativeAction::Continue(saved) => {
					frame.data[STATE..STATE + 16].copy_from_slice(&saved);
					frame.data[RESUME] = 0;
					heap.write(frame_id, frame);
					Outcome::Pending
				}
				NativeAction::CallArgument { index, state } => {
					frame.data[STATE..STATE + 16].copy_from_slice(&state);
					frame.data[RESUME] = 0;
					frame.data[PHASE] = SEEK_CALLBACK;
					frame.edges[NAME_CURSOR] = frame.edges[ARGUMENTS];
					frame.set_word(LEFT, index);
					heap.write(frame_id, frame);
					Outcome::Pending
				}
				NativeAction::Return(value) => Outcome::Return(value),
				NativeAction::ReturnObject(handle) => handle
					.resolve(heap, host.instance)
					.and_then(|object| object::from_id(heap, object))
					.map_or(Outcome::InvalidObject(id), Outcome::Resolved),
				NativeAction::ReturnPromise => {
					let mut operand = Record::new(Kind::Operand);
					operand.data[0] = intrinsic::PROMISE;
					operand.edges[1] =
						promise::publish(heap, host.root, frame.edges[GLOBAL]);
					Outcome::Resolved(operand)
				}
				NativeAction::Throw(value) => {
					let mut operand = Record::new(Kind::Operand);
					value.encode(&mut operand);
					Outcome::Throw(operand)
				}
				NativeAction::PropagateException if frame.data[RESUME] == 2 => {
					Outcome::Throw(heap.read(frame.edges[RESULT]))
				}
				NativeAction::PropagateException => Outcome::Incompatible(id),
				NativeAction::IncompatibleContinuation => {
					Outcome::Incompatible(id)
				}
			};
			return (outcome, work);
		}
		_ => unreachable!(),
	}
	heap.write(frame_id, frame);
	(Outcome::Pending, 1)
}

fn math_arguments(
	heap: &mut Heap<'_>,
	id: Id,
	mut frame: Record,
	operation: math::Aggregate,
) -> (Outcome, u64) {
	let next = frame.edges[NAME_CURSOR];
	let mut state = [
		f64::from_bits(frame.number(STATE)),
		f64::from_bits(frame.number(STATE + 8)),
	];
	let (next, work) =
		intrinsic::math_argument_chunk(heap, next, &mut state, operation);
	let (next, work) = if next != Id::NONE && work == 0 {
		let argument = heap.read(next);
		let value = match to_number(heap, frame.edges[GLOBAL_CURSOR], argument)
		{
			Ok(value) => value,
			Err(outcome) => return (outcome, 1),
		};
		operation.add(&mut state, value);
		frame.edges[GLOBAL_CURSOR] = Id::NONE;
		(argument.edges[0], 1)
	} else {
		(next, work.max(1))
	};
	if next == Id::NONE {
		return (
			Outcome::Return(Value::Number(operation.finish(state))),
			work,
		);
	}
	frame.edges[NAME_CURSOR] = next;
	store_math_state(&mut frame, state);
	heap.write(id, frame);
	(Outcome::Pending, work)
}

fn store_math_state(frame: &mut Record, [first, second]: [f64; 2]) {
	frame.set_number(STATE, first.to_bits());
	frame.set_number(STATE + 8, second.to_bits());
}

fn date_calendar(frame: Record, utc: bool) -> Outcome {
	let state = frame.edges[NAME_CURSOR];
	if state == Id::NONE {
		Outcome::StartDateCalendar(frame.edges[ARGUMENTS])
	} else {
		Outcome::StepDateCalendar { state, utc }
	}
}

fn number_format(
	heap: &mut Heap<'_>,
	frame: Record,
	builtin: Builtin,
	value: f64,
) -> Result<crate::number::Format, Outcome> {
	use crate::number::Format;
	if matches!(builtin, Builtin::NumberToLocaleString) {
		return Ok(Format::Radix(10));
	}
	let argument = heap.get(frame.edges[ARGUMENTS]).filter(|argument| {
		argument.data[0] != intrinsic::PRIMITIVE
			|| Value::decode(argument) != Some(Value::Undefined)
	});
	let number = match argument {
		Some(argument) => crate::coercion::integer_or_infinity(to_number(
			heap,
			frame.edges[NAME_CURSOR],
			argument,
		)?),
		None => 0.0,
	};
	let format = match builtin {
		Builtin::NumberToString => {
			let radix = if argument.is_none() { 10.0 } else { number };
			if !(2.0..=36.0).contains(&radix) {
				return Err(Outcome::ArrayRange);
			}
			Format::Radix(radix as u8)
		}
		Builtin::NumberToFixed => {
			if !(0.0..=100.0).contains(&number) {
				return Err(Outcome::ArrayRange);
			}
			if value.is_finite() && value.abs() < 1e21 {
				Format::Fixed(number as u8)
			} else {
				Format::Radix(10)
			}
		}
		Builtin::NumberToExponential if value.is_finite() => {
			if !(0.0..=100.0).contains(&number) {
				return Err(Outcome::ArrayRange);
			}
			Format::Exponential(argument.map(|_| number as u8))
		}
		Builtin::NumberToPrecision
			if argument.is_some() && value.is_finite() =>
		{
			if !(1.0..=100.0).contains(&number) {
				return Err(Outcome::ArrayRange);
			}
			Format::Precision(number as u8)
		}
		_ => Format::Radix(10),
	};
	Ok(format)
}

fn to_number(
	heap: &mut Heap<'_>,
	cursor: Id,
	value: Record,
) -> Result<f64, Outcome> {
	convert_number(heap, cursor, value, false)
}

fn convert_number(
	heap: &mut Heap<'_>,
	cursor: Id,
	value: Record,
	allow_bigint: bool,
) -> Result<f64, Outcome> {
	let value = match heap.get(cursor) {
		Some(state) if state.kind == Kind::Coercion => {
			crate::coercion::result(heap, state)
				.ok_or(Outcome::StepNumberCoercion(cursor))?
		}
		Some(_) => {
			return match syntax::step_numeric(heap, cursor) {
				syntax::NumericStep::Running => Err(Outcome::Pending),
				syntax::NumericStep::Done(number) => Ok(number),
				syntax::NumericStep::Invalid => Ok(f64::NAN),
			};
		}
		None => value,
	};
	if crate::coercion::supports_object(value) {
		return Err(Outcome::StartNumberCoercion(value));
	}
	if value.data[0] == intrinsic::SYMBOL {
		return Err(Outcome::NotCallable);
	}
	if value.data[0] == intrinsic::BIGINT {
		return if allow_bigint {
			Ok(crate::bigint::to_number(heap, heap.read(value.edges[1])))
		} else {
			Err(Outcome::NotCallable)
		};
	}
	if value.data[0] != intrinsic::TEXT {
		return Ok(Value::decode(&value).unwrap_or(Value::Undefined).numeric());
	}
	Err(Outcome::StartNumberConversion(value.edges[1]))
}

fn array_buffer_receiver(
	heap: &Heap<'_>,
	frame: Record,
) -> Option<(Id, Record)> {
	let input = heap.get(frame.edges[GLOBAL])?;
	if input.data[0] != intrinsic::ARRAY_BUFFER {
		return None;
	}
	let id = input.edges[1];
	Some((id, heap.read(id)))
}

fn typed_array_step(
	heap: &mut Heap<'_>,
	frame_id: Id,
	mut frame: Record,
) -> Outcome {
	if frame.data[CONSTRUCT] == 0 {
		return Outcome::NotCallable;
	}
	let cursor = frame.edges[NAME_CURSOR];
	match heap.get(cursor).map(|state| state.kind) {
		Some(Kind::BufferBuilder) => return Outcome::BufferStep(cursor),
		Some(Kind::TypedArrayInput) => {
			return Outcome::StepTypedArrayInput(cursor);
		}
		_ => {}
	}
	let element = buffer::Element::decode(frame.data[BUILTIN_DIRECT]).unwrap();
	let first = heap
		.get(frame.edges[ARGUMENTS])
		.unwrap_or_else(|| Record::new(Kind::Operand));
	if first.data[0] == intrinsic::ARRAY_BUFFER {
		let offset = heap.get(first.edges[0]);
		if frame.data[LOOKUP_GLOBALS] == 0 {
			let index = match to_number(
				heap,
				cursor,
				offset.unwrap_or_else(|| Record::new(Kind::Operand)),
			) {
				Ok(number) => crate::coercion::to_index(number),
				Err(outcome) => return outcome,
			};
			let Some(index) = index.filter(|index| {
				index.is_multiple_of(u64::from(element.bytes()))
			}) else {
				return Outcome::ArrayRange;
			};
			frame.data[LOOKUP_GLOBALS] = 1;
			frame.set_number(STATE, index);
			frame.edges[NAME_CURSOR] = Id::NONE;
			heap.write(frame_id, frame);
			return Outcome::Pending;
		}
		let length = offset
			.and_then(|offset| heap.get(offset.edges[0]))
			.filter(|value| {
				value.data[0] != intrinsic::PRIMITIVE
					|| Value::decode(value) != Some(Value::Undefined)
			});
		let length = if let Some(length) = length {
			let number = match to_number(heap, cursor, length) {
				Ok(number) => number,
				Err(outcome) => return outcome,
			};
			let Some(index) = crate::coercion::to_index(number) else {
				return Outcome::ArrayRange;
			};
			Some(index)
		} else {
			None
		};
		return Outcome::Buffer(buffer::request_view(
			heap,
			first.edges[1],
			element,
			frame.number(STATE),
			length,
		));
	}
	if !crate::coercion::is_primitive(first) {
		return Outcome::StartTypedArrayInput {
			source: frame.edges[ARGUMENTS],
			element,
		};
	}
	let number = match to_number(heap, cursor, first) {
		Ok(number) => number,
		Err(outcome) => return outcome,
	};
	let length = crate::coercion::to_index(number).and_then(|index| {
		u32::try_from(index * u64::from(element.bytes())).ok()
	});
	match length {
		Some(length) => Outcome::Buffer(buffer::Request::Allocate {
			length,
			element: Some(element),
			maximum: None,
		}),
		None => Outcome::ArrayRange,
	}
}

fn array_buffer_step(
	heap: &mut Heap<'_>,
	frame_id: Id,
	mut frame: Record,
) -> Outcome {
	if frame.data[CONSTRUCT] == 0 {
		return Outcome::NotCallable;
	}
	let cursor = frame.edges[NAME_CURSOR];
	if heap
		.get(cursor)
		.is_some_and(|state| state.kind == Kind::BufferBuilder)
	{
		return Outcome::BufferStep(cursor);
	}
	let initial = heap.get(frame.edges[ARGUMENTS]);
	let options = initial.and_then(|argument| heap.get(argument.edges[0]));
	match frame.data[LOOKUP_GLOBALS] {
		0 => {
			let argument =
				initial.unwrap_or_else(|| Record::new(Kind::Operand));
			let length = match to_number(heap, cursor, argument) {
				Ok(value) => crate::coercion::to_index(value),
				Err(outcome) => return outcome,
			};
			let Some(length) = length else {
				return Outcome::ArrayRange;
			};
			if options.is_none_or(crate::coercion::is_primitive) {
				return allocate_buffer(length, None);
			}
			frame.set_number(STATE, length);
			frame.data[LOOKUP_GLOBALS] = READ_BUFFER_MAXIMUM;
			frame.edges[NAME_CURSOR] = Id::NONE;
			heap.write(frame_id, frame);
			Outcome::Pending
		}
		READ_BUFFER_MAXIMUM => Outcome::ReadBufferMaximum(options.unwrap()),
		CONVERT_BUFFER_MAXIMUM => {
			let input = heap.read(frame.edges[GLOBAL_CURSOR]);
			let length = frame.number(STATE);
			if input.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&input) == Some(Value::Undefined)
			{
				return allocate_buffer(length, None);
			}
			let maximum = match to_number(heap, cursor, input) {
				Ok(value) => crate::coercion::to_index(value),
				Err(outcome) => return outcome,
			};
			maximum.map_or(Outcome::ArrayRange, |max| {
				allocate_buffer(length, Some(max))
			})
		}
		_ => unreachable!(),
	}
}

fn allocate_buffer(length: u64, maximum: Option<u64>) -> Outcome {
	let limit = u64::from(u32::MAX);
	if length > limit || maximum.is_some_and(|max| max < length || max > limit)
	{
		return Outcome::ArrayRange;
	}
	Outcome::Buffer(buffer::Request::Allocate {
		length: length as u32,
		element: None,
		maximum: maximum.map(|max| max as u32),
	})
}

fn prepare_script_call(
	frame: &mut Record,
	target_id: Id,
	target: Record,
	receiver: Id,
) {
	frame.edges[NAME_CURSOR] = target_id;
	frame.edges[GLOBAL_CURSOR] = if target.data[lexical::ARROW_CLOSURE] != 0 {
		target.edges[lexical::CAPTURED_THIS]
	} else {
		receiver
	};
	frame.data[PHASE] = INVOKE_SCRIPT;
}

fn binding_for<C>(
	bindings: &[NativeBinding<C>],
	id: BindingId,
) -> Option<&NativeBinding<C>> {
	let index = bindings
		.binary_search_by_key(&id, |binding| binding.id)
		.ok()?;
	Some(&bindings[index])
}

fn set_prototype_step(
	heap: &mut Heap<'_>,
	frame_id: Id,
	mut frame: Record,
) -> Outcome {
	let Some(target) = heap.get(frame.edges[ARGUMENTS]) else {
		return Outcome::NotCallable;
	};
	let Some(prototype) = heap.get(target.edges[0]) else {
		return Outcome::NotCallable;
	};
	let null = prototype.data[0] == intrinsic::PRIMITIVE
		&& Value::decode(&prototype) == Some(Value::Null);
	if !null && crate::coercion::is_primitive(prototype) {
		return Outcome::NotCallable;
	}
	let reflect = frame_builtin(frame) == Some(Builtin::ReflectSetPrototypeOf);
	if target.data[0] == intrinsic::PROXY {
		use crate::proxy::prototype::Operation;
		return Outcome::StartProxyPrototype {
			input: frame.edges[ARGUMENTS],
			prototype: target.edges[0],
			operation: if reflect {
				Operation::ReflectSet
			} else {
				Operation::ObjectSet
			},
		};
	}
	let finish = |accepted| {
		if reflect {
			Outcome::Return(Value::Boolean(accepted))
		} else if accepted {
			Outcome::Resolved(target)
		} else {
			Outcome::NotCallable
		}
	};
	match target.data[0] {
		intrinsic::MODULE_NAMESPACE => return finish(null),
		intrinsic::TEXT | intrinsic::SYMBOL | intrinsic::BIGINT if !reflect => {
			return finish(true);
		}
		intrinsic::PRIMITIVE if !reflect => {
			return finish(!matches!(
				Value::decode(&target),
				Some(Value::Null | Value::Undefined)
			));
		}
		intrinsic::ORDINARY_OBJECT
		| intrinsic::ARRAY
		| intrinsic::PROMISE
		| intrinsic::WEAK_REFERENCE
		| intrinsic::REGISTRY
		| intrinsic::ERROR_OBJECT
		| intrinsic::ARRAY_BUFFER
		| intrinsic::TYPED_ARRAY => {}
		_ => return Outcome::NotCallable,
	}
	if !null && !object::can_be_prototype(prototype) {
		return Outcome::NotCallable;
	}
	let owner = target.edges[1];
	let parent = prototype.edges[1];
	let current = heap.read(owner);
	if object::has_prototype(heap, current, parent) {
		return finish(true);
	}
	if !object::is_extensible(current) {
		return finish(false);
	}
	if object::is_object_prototype(heap, owner) {
		return finish(null);
	}
	let cursor = if frame.edges[NAME_CURSOR] == Id::NONE {
		parent
	} else {
		frame.edges[NAME_CURSOR]
	};
	if cursor == owner {
		return finish(false);
	}
	if let Some(candidate) = heap.get(cursor) {
		let next = object::known_prototype(heap, candidate);
		if next != Id::NONE {
			frame.edges[NAME_CURSOR] = next;
			heap.write(frame_id, frame);
			return Outcome::Pending;
		}
	}
	object::set_prototype(heap, owner, parent);
	finish(true)
}

fn extensibility(
	heap: &mut Heap<'_>,
	operation: Builtin,
	input: Record,
) -> Outcome {
	let reflect = matches!(
		operation,
		Builtin::ReflectIsExtensible | Builtin::ReflectPreventExtensions
	);
	let check = matches!(
		operation,
		Builtin::ObjectIsExtensible | Builtin::ReflectIsExtensible
	);
	if crate::coercion::is_primitive(input) {
		if reflect {
			return Outcome::NotCallable;
		}
		return if check {
			Outcome::Return(Value::Boolean(false))
		} else {
			Outcome::Resolved(input)
		};
	}
	let target = object::operand_id(input);
	if check {
		return Outcome::Return(Value::Boolean(
			target.is_none_or(|id| object::is_extensible(heap.read(id))),
		));
	}
	if !target.is_some_and(|id| object::prevent_extensions(heap, id)) {
		return Outcome::NotCallable;
	}
	if reflect {
		Outcome::Return(Value::Boolean(true))
	} else {
		Outcome::Resolved(input)
	}
}

fn integrity_level(
	heap: &mut Heap<'_>,
	frame_id: Id,
	mut frame: Record,
	operation: Builtin,
) -> Outcome {
	let checking =
		matches!(operation, Builtin::ObjectIsSealed | Builtin::ObjectIsFrozen);
	let frozen =
		matches!(operation, Builtin::ObjectFreeze | Builtin::ObjectIsFrozen);
	let input = heap
		.get(frame.edges[ARGUMENTS])
		.unwrap_or_else(|| Record::new(Kind::Operand));
	let result = || {
		if checking {
			Outcome::Return(Value::Boolean(true))
		} else {
			Outcome::Resolved(input)
		}
	};
	let rejected = Outcome::Return(Value::Boolean(false));
	if crate::coercion::is_primitive(input) {
		return result();
	}
	let Some(target) = object::operand_id(input) else {
		return if checking {
			rejected
		} else {
			Outcome::NotCallable
		};
	};
	let owner = heap.read(target);
	if owner.kind == Kind::Evaluation {
		return Outcome::NamespaceIntegrity {
			module: target,
			cursor: frame.edges[NAME_CURSOR],
			operation,
		};
	}
	match frame.data[LOOKUP_GLOBALS] {
		0 => {
			if checking {
				if object::is_extensible(owner) {
					return rejected;
				}
			} else if !object::prevent_extensions(heap, target) {
				return Outcome::NotCallable;
			}
			if owner.kind == Kind::Array {
				if frozen && array::length_writable(owner) {
					if checking {
						return rejected;
					}
					array::make_length_readonly(heap, target);
				}
				frame.data[LOOKUP_GLOBALS] = INTEGRITY_INDICES;
				frame.edges[NAME_CURSOR] = array::first_item(owner);
			} else {
				if frozen
					&& owner.kind == Kind::Function
					&& lexical::has_own_prototype(owner)
					&& lexical::prototype_writable(owner)
				{
					if checking {
						return rejected;
					}
					let mut function = heap.read(target);
					function.data[lexical::PROTOTYPE_READONLY] = 1;
					heap.write(target, function);
				}
				frame.data[LOOKUP_GLOBALS] = INTEGRITY_PROPERTIES;
				frame.edges[NAME_CURSOR] = object::first_property(owner);
			}
		}
		phase => {
			let cursor = frame.edges[NAME_CURSOR];
			if let Some(property) = heap.get(cursor) {
				let mut restricted = object::CONFIGURABLE;
				if frozen && object::accessor(property).is_none() {
					restricted |= object::WRITABLE;
				}
				let flags = object::attributes(property);
				if flags & restricted != 0
					&& !object::property_key(property).is_private(heap)
				{
					if checking {
						return rejected;
					}
					object::set_attributes(heap, cursor, flags & !restricted);
				}
				frame.edges[NAME_CURSOR] = object::next_property(property);
			} else if phase == INTEGRITY_INDICES {
				frame.data[LOOKUP_GLOBALS] = INTEGRITY_PROPERTIES;
				frame.edges[NAME_CURSOR] = object::first_property(owner);
			} else {
				return result();
			}
		}
	}
	heap.write(frame_id, frame);
	Outcome::Pending
}

pub(crate) fn reserve_completion(
	heap: &mut Heap<'_>,
	id: Id,
	root: Id,
) -> Result<(), MemoryError> {
	let mut frame = heap.read(id);
	frame.edges[GLOBAL] = promise::reserve(heap, root)?;
	frame.data[PHASE] = INVOKE;
	heap.write(id, frame);
	Ok(())
}

pub(crate) fn begin_generated(
	heap: &mut Heap<'_>,
	frame: Id,
	input: generated::Input,
	scope: Id,
	referrer: Record,
	eval_context: u8,
) -> Result<(), MemoryError> {
	let mut native = heap.read(frame);
	native.edges[NAME_CURSOR] =
		generated::start(heap, input, scope, referrer, eval_context)?;
	native.data[PHASE] = GENERATING;
	heap.write(frame, native);
	Ok(())
}

pub(crate) fn invoke_generated(
	heap: &mut Heap<'_>,
	frame: Id,
	function: Id,
	receiver: Id,
) {
	let mut native = heap.read(frame);
	native.edges[NAME_CURSOR] = function;
	native.edges[GLOBAL_CURSOR] = receiver;
	native.data[PHASE] = INVOKE_SCRIPT;
	heap.write(frame, native);
}

pub(crate) fn start_global_property(
	heap: &mut Heap<'_>,
	id: Id,
	owner: Id,
) -> Result<(), MemoryError> {
	let mut frame = heap.read(id);
	frame.edges[NAME_CURSOR] = object::prepare_search(heap, owner, false)?;
	frame.edges[GLOBAL] = owner;
	frame.data[PHASE] = GLOBAL_PROPERTY;
	heap.write(id, frame);
	Ok(())
}

pub(crate) fn gather_spread(
	heap: &mut Heap<'_>,
	frame_id: Id,
) -> Result<(), MemoryError> {
	let mut frame = heap.read(frame_id);
	let item = heap.read(frame.edges[NAME_CURSOR]);
	let mut argument = array::operand(item);
	argument.edges[0] = frame.edges[ARGUMENTS];
	frame.edges[ARGUMENTS] = heap.allocate(argument)?;
	let previous = array::previous_item(item);
	frame.edges[NAME_CURSOR] = previous;
	if previous == Id::NONE {
		frame.data[PHASE] = GATHER;
	}
	heap.write(frame_id, frame);
	Ok(())
}

pub(crate) fn bind_call(
	heap: &mut Heap<'_>,
	frame_id: Id,
	stack: &mut Id,
	arguments: Option<Id>,
) -> Result<(), MemoryError> {
	let mut frame = heap.read(frame_id);
	let mut target = heap.read(frame.edges[NAME_CURSOR]);
	let receiver = frame.edges[ARGUMENTS];
	if frame.data[PHASE] == APPLY_CONSTRUCT {
		frame.data[CONSTRUCT] = 1;
		intrinsic::detach_receiver(&mut target);
	} else {
		intrinsic::bind_explicit_receiver(heap, &mut target, receiver);
	}
	let arguments = arguments.unwrap_or_else(|| {
		heap.get(receiver).map_or(Id::NONE, |value| value.edges[0])
	});
	dispatch_callable(heap, frame_id, frame, stack, target, arguments)
}

fn dispatch_callable(
	heap: &mut Heap<'_>,
	frame_id: Id,
	mut frame: Record,
	stack: &mut Id,
	mut target: Record,
	arguments: Id,
) -> Result<(), MemoryError> {
	target.edges[0] = *stack;
	*stack = heap.allocate(target)?;
	frame.edges[ARGUMENTS] = arguments;
	frame.edges[NAME_CURSOR] = Id::NONE;
	frame.edges[GLOBAL_CURSOR] = Id::NONE;
	frame.data[PHASE] = GATHER;
	frame.data[BUILTIN_DIRECT] = 0;
	heap.write(frame_id, frame);
	Ok(())
}

pub(crate) fn forward_proxy_call(
	heap: &mut Heap<'_>,
	frame_id: Id,
	stack: &mut Id,
	mut target: Record,
	receiver: Id,
	arguments: Id,
) -> Result<(), MemoryError> {
	let mut frame = heap.read(frame_id);
	if frame.data[CONSTRUCT] != 0 {
		frame.edges[GLOBAL] = receiver;
	} else {
		intrinsic::bind_explicit_receiver(heap, &mut target, receiver);
	}
	dispatch_callable(heap, frame_id, frame, stack, target, arguments)
}

pub(crate) fn step_bound_call(
	heap: &mut Heap<'_>,
	frame_id: Id,
	stack: &mut Id,
) -> Result<(), MemoryError> {
	let frame = heap.read(frame_id);
	let cursor = frame.edges[GLOBAL_CURSOR];
	if cursor == Id::NONE {
		let cursor = crate::bound::start_call(heap, frame.edges[NAME_CURSOR])?;
		let mut frame = frame;
		frame.edges[GLOBAL_CURSOR] = cursor;
		heap.write(frame_id, frame);
	} else if let Some((target, arguments)) = crate::bound::call_step(
		heap,
		cursor,
		frame.edges[ARGUMENTS],
		frame.data[CONSTRUCT] != 0,
	)? {
		dispatch_callable(heap, frame_id, frame, stack, target, arguments)?;
	}
	Ok(())
}

pub(crate) fn create_script_receiver(
	heap: &mut Heap<'_>,
	id: Id,
	derived: bool,
) -> Result<(), MemoryError> {
	let mut frame = heap.read(id);
	let target = frame.edges[GLOBAL];
	let receiver = if derived {
		let class = frame.edges[NAME_CURSOR];
		let home = lexical::method_home(heap, heap.read(class));
		lexical::lexical_receiver(Id::NONE, target, class, home)
	} else {
		construct_receiver(heap, target, 1)?
	};
	frame.edges[GLOBAL_CURSOR] = heap.allocate(receiver)?;
	frame.data[PHASE] = INVOKE_SCRIPT;
	heap.write(id, frame);
	Ok(())
}

pub(crate) fn create_script_receiver_with_prototype(
	heap: &mut Heap<'_>,
	id: Id,
	prototype: Record,
) -> Result<(), MemoryError> {
	heap.require(2)?;
	let receiver = receiver_with_prototype(heap, prototype)?;
	let mut frame = heap.read(id);
	frame.edges[GLOBAL_CURSOR] = heap.allocate(receiver)?;
	frame.data[PHASE] = INVOKE_SCRIPT;
	heap.write(id, frame);
	Ok(())
}

pub(crate) fn construct_receiver(
	heap: &mut Heap<'_>,
	target: Id,
	reserve: u32,
) -> Result<Record, MemoryError> {
	let prototype = object::constructor_prototype(heap, target)?;
	heap.require(1 + reserve)?;
	receiver_with_prototype(heap, prototype)
}

pub(crate) fn receiver_with_prototype(
	heap: &mut Heap<'_>,
	prototype: Record,
) -> Result<Record, MemoryError> {
	if object::can_be_prototype(prototype) {
		Ok(object::ordinary(object::with_prototype(
			heap,
			prototype.edges[1],
		)?))
	} else {
		object::wrap(heap, None)
	}
}

pub(crate) fn array_begin(
	heap: &mut Heap<'_>,
	frame: Id,
	array: Id,
	items: Id,
) {
	let mut record = heap.read(frame);
	record.edges[GLOBAL] = array;
	record.edges[NAME_CURSOR] = items;
	record.data[LOOKUP_GLOBALS] = 1;
	heap.write(frame, record);
}

pub(crate) fn array_next(heap: &mut Heap<'_>, frame: Id, next: Id) {
	let mut record = heap.read(frame);
	record.edges[NAME_CURSOR] = next;
	heap.write(frame, record);
}

pub(crate) fn store_buffer_builder(
	heap: &mut Heap<'_>,
	frame: Id,
	builder: Id,
) {
	let mut record = heap.read(frame);
	record.edges[NAME_CURSOR] = builder;
	heap.write(frame, record);
}

pub(crate) fn receive_buffer_maximum(
	heap: &mut Heap<'_>,
	frame: Id,
	value: Id,
) -> Id {
	let mut result = heap.read(value);
	let rest = result.edges[0];
	result.edges[0] = Id::NONE;
	intrinsic::detach_receiver(&mut result);
	heap.write(value, result);
	let mut record = heap.read(frame);
	record.edges[GLOBAL_CURSOR] = value;
	record.data[LOOKUP_GLOBALS] = CONVERT_BUFFER_MAXIMUM;
	heap.write(frame, record);
	rest
}

pub(crate) fn js_arguments(heap: &Heap<'_>, frame: Id) -> Id {
	heap.get(frame)
		.filter(|record| record.data[PHASE] == INVOKE_SCRIPT)
		.map_or(Id::NONE, |record| record.edges[ARGUMENTS])
}

pub(crate) fn js_receiver(heap: &Heap<'_>, frame: Id) -> Id {
	heap.read(frame).edges[GLOBAL_CURSOR]
}

pub(crate) fn script_function(heap: &Heap<'_>, frame: Id) -> Id {
	heap.read(frame).edges[NAME_CURSOR]
}

pub(crate) fn generator_context(heap: &Heap<'_>, frame: Record) -> Option<Id> {
	if frame.kind != Kind::Native
		|| frame.data[PHASE] != INVOKE_BUILTIN
		|| !matches!(
			frame_builtin(frame),
			Some(
				Builtin::GeneratorNext
					| Builtin::GeneratorReturn
					| Builtin::GeneratorThrow
			)
		) {
		return None;
	}
	let receiver = heap.get(frame.edges[GLOBAL])?;
	crate::generator::context(heap, receiver)
}

pub(crate) fn active_generator(heap: &Heap<'_>, frame: Id) -> Id {
	generator_context(heap, heap.read(frame)).unwrap()
}

pub(crate) fn base_instance_elements(heap: &Heap<'_>, frame: Id) -> (Id, Id) {
	let frame = heap.read(frame);
	if frame.data[CONSTRUCT] == 0
		|| lexical::derived_class(heap, frame.edges[GLOBAL_CURSOR]) != Id::NONE
	{
		return (Id::NONE, Id::NONE);
	}
	crate::class::instance_elements(heap, heap.read(frame.edges[NAME_CURSOR]))
}

pub(crate) fn forward_arguments(heap: &mut Heap<'_>, frame: Id, caller: Id) {
	let mut record = heap.read(frame);
	record.edges[ARGUMENTS] = js_arguments(heap, caller);
	heap.write(frame, record);
}

pub(crate) fn method_home(heap: &Heap<'_>, frame: Id) -> Id {
	lexical::method_home(heap, heap.read(heap.read(frame).edges[NAME_CURSOR]))
}

pub(crate) fn construction_target(heap: &Heap<'_>, id: Id) -> Id {
	heap.read(id).edges[GLOBAL]
}

pub(crate) fn set_construction_target(heap: &mut Heap<'_>, id: Id, target: Id) {
	let mut frame = heap.read(id);
	frame.edges[GLOBAL] = target;
	heap.write(id, frame);
}

pub(crate) fn begin_json_revive(heap: &mut Heap<'_>, frame: Id, state: Id) {
	let mut record = heap.read(frame);
	record.data[PHASE] = INVOKE_BUILTIN;
	record.data[RESUME] = 0;
	record.edges[NAME_CURSOR] = state;
	heap.write(frame, record);
}

pub(crate) fn set_builtin_cursor(heap: &mut Heap<'_>, frame: Id, cursor: Id) {
	let mut record = heap.read(frame);
	record.edges[NAME_CURSOR] = cursor;
	heap.write(frame, record);
}

pub(crate) fn begin_reflect_receiver_lookup(heap: &mut Heap<'_>, frame: Id) {
	let mut native = heap.read(frame);
	native.edges[NAME_CURSOR] = Id::NONE;
	native.data[LOOKUP_GLOBALS] = 1;
	heap.write(frame, native);
}

pub(crate) fn set_number_cursor(heap: &mut Heap<'_>, frame: Id, cursor: Id) {
	let mut record = heap.read(frame);
	let slot = if frame_builtin(record)
		.and_then(Builtin::math_aggregate)
		.is_some()
	{
		GLOBAL_CURSOR
	} else {
		NAME_CURSOR
	};
	record.edges[slot] = cursor;
	heap.write(frame, record);
}

pub(crate) fn set_apply_cursor(heap: &mut Heap<'_>, frame: Id, cursor: Id) {
	let mut record = heap.read(frame);
	record.edges[GLOBAL_CURSOR] = cursor;
	heap.write(frame, record);
}

pub(crate) fn set_property_key(heap: &mut Heap<'_>, frame: Id, key: Id) {
	let mut record = heap.read(frame);
	record.edges[GLOBAL_CURSOR] = key;
	heap.write(frame, record);
}

pub(crate) fn follow_binding(heap: &mut Heap<'_>, id: Id, target: Id) {
	let mut frame = heap.read(id);
	frame.data[PHASE] = FOLLOW_BINDING;
	frame.data[NAME_OFFSET] = 0;
	frame.data[GLOBAL_OFFSET] = 0;
	frame.edges[ARGUMENTS] = Id::NONE;
	frame.edges[GLOBAL] = Id::NONE;
	frame.edges[GLOBAL_CURSOR] = Id::NONE;
	frame.edges[NAME_CURSOR] = target;
	heap.write(id, frame);
}

pub(crate) fn bind_builder(heap: &Heap<'_>, frame: Id) -> Id {
	heap.read(frame).edges[GLOBAL]
}

pub(crate) fn take_bind_inputs(
	heap: &mut Heap<'_>,
	frame: Id,
) -> (Id, Id, f64) {
	let mut state = heap.read(frame);
	let target = state.edges[NAME_CURSOR];
	let receiver = state.edges[ARGUMENTS];
	let length = f64::from_bits(state.number(BINDING));
	state.edges[GLOBAL] = Id::NONE;
	heap.write(frame, state);
	(target, receiver, length)
}

pub(crate) fn receive_bind(
	heap: &mut Heap<'_>,
	frame_id: Id,
	value: Record,
) -> Result<(), MemoryError> {
	let mut frame = heap.read(frame_id);
	match frame.data[LOOKUP_GLOBALS] {
		BIND_WAIT_HAS_LENGTH => {
			if evaluation::truthy(heap, &value) {
				frame.data[LOOKUP_GLOBALS] = BIND_READ_LENGTH;
			} else {
				frame.set_number(BINDING, 0.0f64.to_bits());
				frame.data[LOOKUP_GLOBALS] = BIND_READ_NAME;
			}
		}
		BIND_WAIT_LENGTH => {
			let arg_count = frame.number(BINDING) as f64;
			let length = crate::bound::length(value, arg_count);
			frame.set_number(BINDING, length.to_bits());
			frame.data[LOOKUP_GLOBALS] = BIND_READ_NAME;
		}
		BIND_WAIT_NAME => {
			let name = if value.data[0] == intrinsic::TEXT {
				value.edges[1]
			} else {
				crate::text::ascii(heap, "")?
			};
			let prefix = crate::text::ascii(heap, "bound ")?;
			let builder = crate::text::concat(heap, prefix, name)?;
			frame.edges[GLOBAL] = builder;
			frame.data[LOOKUP_GLOBALS] = BIND_BUILD_NAME;
		}
		_ => unreachable!(),
	}
	heap.write(frame_id, frame);
	Ok(())
}

pub(crate) fn deliver(
	heap: &mut Heap<'_>,
	id: Id,
	result: Result<Record, Record>,
) {
	let mut frame = heap.read(id);
	let generator = generator_context(heap, frame).is_some();
	let derived = frame.data[PHASE] == INVOKE_SCRIPT
		&& frame.data[CONSTRUCT] != 0
		&& lexical::derived_class(heap, frame.edges[GLOBAL_CURSOR]) != Id::NONE;
	let (resume, mut value) = match result {
		Ok(value) if derived && crate::coercion::is_primitive(value) => {
			let undefined = value.data[0] == intrinsic::PRIMITIVE
				&& Value::decode(&value) == Some(Value::Undefined);
			let receiver =
				lexical::receiver_value(heap, frame.edges[GLOBAL_CURSOR]);
			match (undefined, heap.get(receiver)) {
				(false, _) => (0, value),
				(true, None) => (3, value),
				(true, Some(receiver)) => (1, receiver),
			}
		}
		Ok(value)
			if frame.data[PHASE] == INVOKE_SCRIPT
				&& frame.data[CONSTRUCT] != 0
				&& crate::coercion::is_primitive(value) =>
		{
			(1, heap.read(frame.edges[GLOBAL_CURSOR]))
		}
		Ok(value) => (1, value),
		Err(value) => (2, value),
	};
	value.edges[0] = Id::NONE;
	value.edges[2] = Id::NONE;
	value.data[2] = 0;
	heap.write(frame.edges[RESULT], value);
	frame.data[RESUME] = resume;
	frame.data[PHASE] = if frame.data[PHASE] == INVOKE_SCRIPT || generator {
		SCRIPT_RETURNED
	} else {
		INVOKE
	};
	frame.edges[NAME_CURSOR] = Id::NONE;
	frame.edges[GLOBAL_CURSOR] = Id::NONE;
	if frame.data[PHASE] == SCRIPT_RETURNED {
		frame.edges[GLOBAL] = Id::NONE;
	}
	heap.write(id, frame);
}

pub(crate) fn push_operand(
	heap: &mut Heap<'_>,
	frame: Id,
	stack: Id,
	mut operand: Record,
) -> Id {
	let id = heap.read(frame).edges[RESULT];
	operand.edges[0] = stack;
	heap.write(id, operand);
	id
}

pub(crate) fn push_result(
	heap: &mut Heap<'_>,
	frame: Id,
	stack: Id,
	value: Value,
) -> Id {
	let mut operand = Record::new(Kind::Operand);
	value.encode(&mut operand);
	push_operand(heap, frame, stack, operand)
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	let number_cursor =
		|id| optional(id, Kind::NumericString) || is(id, Kind::Coercion);
	match record.kind {
		Kind::Global => {
			record.word(LEFT) != 0
				&& optional(record.edges[0], Kind::Global)
				&& syntax::has_span(heap, record.edges[1], 0, record.word(LEFT))
				&& record.data[0] <= 1
				&& (record.data[0] != 0 || record.edges[2] == Id::NONE)
				&& global_operand(heap, record).is_some()
		}
		Kind::Native => {
			let phase = record.data[PHASE];
			let resolving = matches!(phase, FIND | COMPARE);
			let builtin = frame_builtin(record);
			let math_aggregate = phase == INVOKE_BUILTIN
				&& builtin.and_then(Builtin::math_aggregate).is_some();
			let object_method = phase == INVOKE_BUILTIN
				&& builtin.is_some_and(Builtin::object_receiver);
			let property_query = object_method
				|| phase == INVOKE_BUILTIN
					&& matches!(
						builtin,
						Some(
							Builtin::ObjectHasOwn
								| Builtin::ReflectHas
								| Builtin::ReflectGet
								| Builtin::ReflectSet
								| Builtin::ObjectGetOwnPropertyDescriptor
								| Builtin::ReflectGetOwnPropertyDescriptor
								| Builtin::ReflectDeleteProperty
						)
					);
			let weak_reference = phase == INVOKE_BUILTIN
				&& matches!(
					builtin,
					Some(Builtin::WeakRef | Builtin::WeakDeref)
				);
			let buffer_constructor = phase == INVOKE_BUILTIN
				&& matches!(builtin, Some(Builtin::ArrayBuffer));
			record.data[PHASE] <= APPLY_CONSTRUCT
				&& record.data[RESUME] <= 3
				&& if resolving {
					optional(record.edges[ARGUMENTS], Kind::Environment)
						&& (optional(record.edges[GLOBAL], Kind::Global)
							|| is(record.edges[GLOBAL], Kind::Binding))
				} else {
					optional(record.edges[ARGUMENTS], Kind::Operand)
						&& if matches!(phase, INVOKE | SEEK_CALLBACK) {
							is(record.edges[GLOBAL], Kind::HostCompletion)
						} else if phase == GLOBAL_PROPERTY {
							is(record.edges[GLOBAL], Kind::Object)
						} else if matches!(
							phase,
							CREATE_SCRIPT_RECEIVER
								| CREATE_OBJECT_RECEIVER
								| INVOKE_SCRIPT
						) && record.data[CONSTRUCT] == 1
						{
							object::valid_constructor_reference(heap, record.edges[GLOBAL])
						} else if phase == APPLY_CONSTRUCT || matches!(
							phase,
							GATHER | GATHER_SPREAD | CALL_BOUND
						) && record.data[CONSTRUCT] == 1
						{
							record.edges[GLOBAL] == Id::NONE
								|| object::valid_constructor_reference(heap, record.edges[GLOBAL])
						} else if object_method {
							optional(record.edges[GLOBAL], Kind::Operand)
						} else if phase == INVOKE_BUILTIN && matches!(builtin, Some(Builtin::ArrayPush)) {
							record.edges[GLOBAL] == Id::NONE
								|| is(record.edges[GLOBAL], Kind::Array)
								|| optional(record.edges[GLOBAL], Kind::Operand)
						} else if phase == INVOKE_BUILTIN && matches!(builtin, Some(Builtin::Array)) && record.data[LOOKUP_GLOBALS] != 0 {
							is(record.edges[GLOBAL], Kind::Array)
						} else if phase == INVOKE_BUILTIN
							&& builtin.is_some_and(Builtin::uses_new_target)
						{
							record.edges[GLOBAL] == Id::NONE
								|| record.data[CONSTRUCT] == 1
									&& object::valid_constructor_reference(heap, record.edges[GLOBAL])
						} else if phase == INVOKE_BUILTIN
							&& let Some(context) = builtin.and_then(Builtin::closure_context)
						{
							is(record.edges[GLOBAL], context)
						} else if phase == INVOKE_BUILTIN {
							record.edges[GLOBAL] == Id::NONE
								|| is(record.edges[GLOBAL], Kind::Weak)
								|| is(record.edges[GLOBAL], Kind::Registry)
								|| is(record.edges[GLOBAL], Kind::Array)
								|| is(record.edges[GLOBAL], Kind::Promise)
								|| is(
									record.edges[GLOBAL],
									Kind::PromiseResolver,
								)
						} else if phase == BIND_FUNCTION {
							record.edges[GLOBAL] == Id::NONE
								|| is(record.edges[GLOBAL], Kind::TextBuilder)
						} else {
							record.edges[GLOBAL] == Id::NONE
						}
				}
				&& match record.data[PHASE] {
					SEEK_CALLBACK => {
						optional(record.edges[NAME_CURSOR], Kind::Operand)
					}
					INVOKE_BUILTIN if weak_reference => {
						optional(record.edges[NAME_CURSOR], Kind::KeepAlive)
							&& (record.data[LOOKUP_GLOBALS] == 0
								|| weak::valid_target(
									heap,
									record.edges[GLOBAL_CURSOR],
								))
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ObjectSeal
									| Builtin::ObjectFreeze
									| Builtin::ObjectIsSealed
									| Builtin::ObjectIsFrozen
							)
						) =>
					{
						let cursor = record.edges[NAME_CURSOR];
						if cursor != Id::NONE
							&& is(cursor, Kind::ProxyIntegrity)
						{
							crate::proxy_integrity::valid(
								heap,
								heap.read(cursor),
							)
						} else {
							match record.data[LOOKUP_GLOBALS] {
								0 => optional(cursor, Kind::NamespaceKeys),
								INTEGRITY_INDICES => {
									optional(cursor, Kind::ArrayItem)
								}
								INTEGRITY_PROPERTIES => {
									optional(cursor, Kind::Property)
								}
								_ => false,
							}
						}
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::Unregister)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::RegistryLink)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::PromiseAll
									| Builtin::PromiseRace
									| Builtin::PromiseAllSettled
									| Builtin::PromiseAny
							)
						) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::PromiseCombinator,
						)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::PromiseElementResolve | Builtin::PromiseElementReject),
						) =>
					{
						record.edges[NAME_CURSOR] == Id::NONE
							|| record.edges[NAME_CURSOR] == record.edges[GLOBAL]
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::MathNumeric)) =>
					{
						number_cursor(record.edges[NAME_CURSOR])
							&& math::method(record.data[BUILTIN_DIRECT])
								.is_some_and(|(_, operation)| {
									record.data[LOOKUP_GLOBALS] == 0
										|| record.data[LOOKUP_GLOBALS] == 1
											&& matches!(
												operation,
												math::Operation::Binary(_)
											)
								})
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ArrayJoin
									| Builtin::TypedArrayJoin
| Builtin::TypedArrayToLocaleString
									| Builtin::ArrayToLocaleString
							)
						) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::ArrayJoin)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::DateSetter)) => {
						date::setter::signature(record.data[BUILTIN_DIRECT]).is_some()
							&& optional(record.edges[NAME_CURSOR], Kind::DateSetter)
					}
					INVOKE_BUILTIN if builtin.is_some_and(Builtin::regexp) => {
						optional(record.edges[NAME_CURSOR], Kind::RegExpOperation)
							&& (builtin != Some(Builtin::RegExpFlag)
								|| crate::regexp::flag_name(record.data[BUILTIN_DIRECT]).is_some())
							&& (builtin != Some(Builtin::RegExpMatch)
								|| record.data[BUILTIN_DIRECT] <= 1)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::RegExpReplace) => {
						optional(record.edges[NAME_CURSOR], Kind::RegExpReplace)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::RegExpSplit) => {
						optional(record.edges[NAME_CURSOR], Kind::RegExpSplit)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::RegExpMatchAll) => {
						optional(record.edges[NAME_CURSOR], Kind::RegExpMatchAll)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::RegExpIteratorNext) => {
						optional(record.edges[NAME_CURSOR], Kind::RegExpIterator)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::StringMatchAll) => {
						optional(record.edges[NAME_CURSOR], Kind::StringMatchAll)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::ErrorToString) => {
						optional(record.edges[NAME_CURSOR], Kind::ErrorString)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::DatePrimitive | Builtin::DateToJson)) => {
						optional(record.edges[NAME_CURSOR], Kind::Coercion)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::Date | Builtin::DateUtc | Builtin::DateParse)
						) =>
					{
						let cursor = record.edges[NAME_CURSOR];
						cursor == Id::NONE || heap.get(cursor).is_some_and(|entry| {
							match builtin.unwrap() {
								Builtin::DateParse => entry.kind == Kind::Operand && entry.data[0] == intrinsic::TEXT,
								Builtin::DateUtc => entry.kind == Kind::DateCalendar,
								_ => entry.kind == Kind::DateCalendar
									|| entry.kind == Kind::Operand && crate::coercion::is_primitive(entry),
							}
						})
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::Map | Builtin::Set | Builtin::WeakMap | Builtin::WeakSet)
						) =>
					{
						(record.data[CONSTRUCT] == 1
							|| record.edges[NAME_CURSOR] == Id::NONE)
							&& optional(
								record.edges[NAME_CURSOR],
								Kind::CollectionInput,
							)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::ObjectFromEntries)) => {
						optional(record.edges[NAME_CURSOR], Kind::CollectionInput)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::CollectionNext)) =>
					{
						record.edges[NAME_CURSOR] == Id::NONE
							&& crate::collection::Flavor::decode(
								record.data[BUILTIN_DIRECT],
							)
								.is_some_and(|flavor| !flavor.weak())
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::ObjectGroupBy | Builtin::MapGroupBy)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::GroupBy)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::SetOperation)) => {
						crate::collection::set_operation::Method::decode(record.data[BUILTIN_DIRECT]).is_some()
							&& optional(record.edges[NAME_CURSOR], Kind::SetOperation)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::CollectionMethod)
						) =>
					{
						crate::collection::Method::decode(
							record.data[BUILTIN_DIRECT],
						)
						.is_some_and(|method| {
							let cursor = record.edges[NAME_CURSOR];
							cursor == Id::NONE
								|| if method.for_each() {
									heap.get(cursor).is_some_and(crate::collection::iterator::is_callback_cursor)
								} else {
									is(cursor, Kind::CollectionOperation)
								}
						})
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::ArrayConcat)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::ArrayConcat)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::ArrayFlat | Builtin::ArrayFlatMap)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::ArrayFlatten)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::ArrayPush)) => {
						let cursor = record.edges[NAME_CURSOR];
						cursor == Id::NONE
							|| is(cursor, Kind::ArrayPush)
							|| optional(cursor, Kind::Operand)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::ArrayFrom | Builtin::ArrayOf)) => {
						optional(record.edges[NAME_CURSOR], Kind::ArrayBuild)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::ArrayFill | Builtin::ArrayCopyWithin)) => {
						optional(record.edges[NAME_CURSOR], Kind::ArrayMutation)
					}
					INVOKE_BUILTIN if builtin.is_some_and(crate::array_reorder::supports) => {
						optional(record.edges[NAME_CURSOR], Kind::ArrayReorder)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::TypedArrayReorder)) => {
						optional(record.edges[NAME_CURSOR], Kind::ArrayReorder)
							&& crate::typed_array::reorder(record.data[BUILTIN_DIRECT]).is_some()
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::ArraySort | Builtin::ArrayToSorted | Builtin::TypedArraySort | Builtin::TypedArrayToSorted)) => {
						optional(record.edges[NAME_CURSOR], Kind::ArraySort)
					}
					INVOKE_BUILTIN
						if builtin.is_some_and(Builtin::array_traversal) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::ArrayTraversal,
						)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::TypedArrayTraversal)
						) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::ArrayTraversal,
						) && crate::typed_array::traversal(
							record.data[BUILTIN_DIRECT],
						)
						.is_some()
					}
					INVOKE_BUILTIN
						if builtin.is_some_and(Builtin::string_index) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::StringIndex)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::StringSplit)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::StringSplit)
					}
					INVOKE_BUILTIN
						if builtin.is_some_and(Builtin::string_search) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::StringSearch)
					}
					INVOKE_BUILTIN
						if builtin.is_some_and(Builtin::string_assembly) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::StringAssembly,
						)
					}
					INVOKE_BUILTIN if builtin.and_then(crate::string_unicode::Mode::for_builtin).is_some() => {
						optional(record.edges[NAME_CURSOR], Kind::StringUnicode)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::StringNormalize) => {
						optional(record.edges[NAME_CURSOR], Kind::StringNormalize)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::StringLocaleCompare) => {
						optional(record.edges[NAME_CURSOR], Kind::StringCompare)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::StringReplace | Builtin::StringReplaceAll)) => {
						optional(record.edges[NAME_CURSOR], Kind::StringReplace)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::DataView | Builtin::DataViewMethod)
						) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::DataViewOperation,
						) && (!matches!(builtin, Some(Builtin::DataViewMethod))
							|| crate::data_view::signature(
								record.data[BUILTIN_DIRECT],
							)
							.is_some())
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::StringRaw)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::StringRaw)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::StringFromCharCode | Builtin::StringFromCodePoint)) => {
						optional(record.edges[NAME_CURSOR], Kind::StringCodeUnits)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::String
									| Builtin::Symbol
									| Builtin::SymbolFor
									| Builtin::SymbolToString
							)
						) =>
					{
						let cursor = record.edges[NAME_CURSOR];
						match builtin.unwrap() {
							Builtin::String => {
								optional(cursor, Kind::Coercion)
									|| is(cursor, Kind::SymbolString)
									|| is(cursor, Kind::BigIntFormat)
							}
							Builtin::SymbolFor => {
								optional(cursor, Kind::Coercion)
									|| is(cursor, Kind::SymbolIntern)
									|| is(cursor, Kind::BigIntFormat)
							}
							Builtin::Symbol => optional(cursor, Kind::Coercion) || is(cursor, Kind::BigIntFormat),
							_ => optional(cursor, Kind::SymbolString),
						}
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::BigIntToString | Builtin::BigIntToLocaleString)) =>
						{
							let cursor = record.edges[NAME_CURSOR];
							number_cursor(cursor) || is(cursor, Kind::BigIntFormat)
						}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::BigIntAsIntN | Builtin::BigIntAsUintN)) =>
						{
							let cursor = record.edges[NAME_CURSOR];
							match record.data[LOOKUP_GLOBALS] {
								0 => number_cursor(cursor),
								1 => record.number(STATE) <= 9_007_199_254_740_991
									&& (optional(cursor, Kind::Coercion)
										|| is(cursor, Kind::BigIntParse)
										|| is(cursor, Kind::BigIntTruncate)
										|| heap.get(cursor).is_some_and(crate::bigint::ready)),
								_ => false,
							}
						}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::BigInt)) =>
						{
							let cursor = record.edges[NAME_CURSOR];
							optional(cursor, Kind::Coercion) || is(cursor, Kind::BigIntParse)
						}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::Number | Builtin::NumberToString | Builtin::NumberToFixed | Builtin::NumberToExponential | Builtin::NumberToPrecision | Builtin::GlobalIsFinite | Builtin::GlobalIsNaN)) =>
					{
						number_cursor(record.edges[NAME_CURSOR])
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::ParseFloat | Builtin::ParseInt)) => {
						let cursor = record.edges[NAME_CURSOR];
						cursor == Id::NONE || heap.get(cursor).is_some_and(|value| {
							value.kind == Kind::NumericString || value.kind == Kind::Operand && value.data[0] == intrinsic::TEXT
						})
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::EncodeUri | Builtin::EncodeUriComponent | Builtin::DecodeUri | Builtin::DecodeUriComponent)) => {
						let cursor = record.edges[NAME_CURSOR];
						cursor == Id::NONE || heap.get(cursor).is_some_and(|value| {
							value.kind == Kind::UriConversion || value.kind == Kind::Operand && value.data[0] == intrinsic::TEXT
						})
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ObjectValues
									| Builtin::ObjectEntries
									| Builtin::ObjectGetOwnPropertyDescriptors
							)
						) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::OwnValues)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::ObjectToString)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::ObjectTag)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::PromiseThen | Builtin::PromiseFinally)) => {
						optional(record.edges[NAME_CURSOR], Kind::PromiseSpecies)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::ObjectAssign)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::ObjectAssign)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ObjectDefineProperties
									| Builtin::ObjectCreate
							)
						) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::BulkDefinitions,
						)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::ObjectIs)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::TextCompare)
							|| is(record.edges[NAME_CURSOR], Kind::BigIntCompare)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ObjectKeys
									| Builtin::ObjectGetOwnPropertyNames
									| Builtin::ObjectGetOwnPropertySymbols
									| Builtin::ReflectOwnKeys
							)
						) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::PropertyKeys)
							|| is(
								record.edges[NAME_CURSOR],
								Kind::NamespaceKeys,
							)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ObjectDefineProperty
									| Builtin::ReflectDefineProperty
							)
						) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::PropertyDefinition,
						) || is(record.edges[NAME_CURSOR], Kind::Coercion)
							|| is(record.edges[NAME_CURSOR], Kind::BigIntFormat)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::JsonParse)) => {
						let cursor = record.edges[NAME_CURSOR];
						cursor == Id::NONE || heap.get(cursor).is_some_and(|entry| {
							entry.kind == Kind::JsonRevive || entry.kind == Kind::Operand && entry.data[0] == intrinsic::TEXT
						})
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::IteratorCreateHelper | Builtin::IteratorHelperNext | Builtin::IteratorHelperReturn)) => {
						(!matches!(builtin, Some(Builtin::IteratorCreateHelper))
							|| crate::iterator_helper::signature(record.data[BUILTIN_DIRECT]).is_some())
							&& optional(record.edges[NAME_CURSOR], Kind::IteratorHelper)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::IteratorConsumer)) => {
						crate::iterator_consumer::signature(record.data[BUILTIN_DIRECT]).is_some()
							&& optional(record.edges[NAME_CURSOR], Kind::IteratorConsumer)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::IteratorFrom)) => {
						optional(record.edges[NAME_CURSOR], Kind::IteratorFrom)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::IteratorConstructorSetter | Builtin::IteratorTagSetter)) => {
						optional(record.edges[NAME_CURSOR], Kind::PropertySearch)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::JsonStringify)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::JsonStringify)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ObjectHasOwn
									| Builtin::ReflectHas
									| Builtin::HasOwnProperty
									| Builtin::PropertyIsEnumerable
									| Builtin::ReflectDeleteProperty
							)
						) =>
					{
						record.edges[NAME_CURSOR] == Id::NONE
							|| evaluation::valid_property_cursor(
								heap,
								record.edges[NAME_CURSOR],
							)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ObjectGetOwnPropertyDescriptor
									| Builtin::ReflectGetOwnPropertyDescriptor
									| Builtin::ReflectGet
							)
						) =>
					{
						record.edges[NAME_CURSOR] == Id::NONE
							|| evaluation::valid_property_cursor(
								heap,
								record.edges[NAME_CURSOR],
							)
							|| is(record.edges[NAME_CURSOR], Kind::TextAccess)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::ReflectSet)) => {
						record.data[LOOKUP_GLOBALS] <= 1
							&& (record.edges[NAME_CURSOR] == Id::NONE
								|| evaluation::valid_property_cursor(heap, record.edges[NAME_CURSOR])
								|| is(record.edges[NAME_CURSOR], Kind::TextAccess)
								|| is(record.edges[NAME_CURSOR], Kind::PropertyDefinition))
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ObjectSetPrototypeOf
									| Builtin::ReflectSetPrototypeOf
									| Builtin::ObjectIsPrototypeOf
							)
						) =>
					{
						record.edges[NAME_CURSOR] == Id::NONE
							|| object::valid_prototype(
								heap,
								record.edges[NAME_CURSOR],
							)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::ErrorConstructor) => {
						crate::error::Class::decode(record.data[BUILTIN_DIRECT]).is_some()
							&& optional(record.edges[NAME_CURSOR], Kind::ErrorInit)
					}
					INVOKE_BUILTIN if builtin == Some(Builtin::PromiseResolveFunction) => {
						optional(record.edges[NAME_CURSOR], Kind::ThenableLookup)
					}
					INVOKE_BUILTIN if matches!(builtin, Some(Builtin::PromiseResolve | Builtin::PromiseReject | Builtin::PromiseWithResolvers | Builtin::PromiseTry)) => {
						optional(record.edges[NAME_CURSOR], Kind::PromiseStatic)
							|| builtin == Some(Builtin::PromiseResolve)
								&& is(record.edges[NAME_CURSOR], Kind::ThenableLookup)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::TypedArray)) =>
					{
						(is(record.edges[NAME_CURSOR], Kind::BufferBuilder)
							|| is(
								record.edges[NAME_CURSOR],
								Kind::TypedArrayInput,
							)
							|| number_cursor(record.edges[NAME_CURSOR]))
							&& record.data[LOOKUP_GLOBALS] <= 1
							&& (record.data[LOOKUP_GLOBALS] == 0
								|| record.number(STATE)
									<= 9_007_199_254_740_991
									&& heap
										.get(record.edges[ARGUMENTS])
										.is_some_and(|argument| {
											argument.kind == Kind::Operand
												&& argument.data[0]
													== intrinsic::ARRAY_BUFFER
										}))
							&& buffer::Element::decode(
								record.data[BUILTIN_DIRECT],
							)
							.is_some()
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::TypedArrayOf)) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::TypedArrayOf,
						)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::TypedArrayFrom)) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::TypedArrayFrom,
						)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::TypedArraySet)) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::TypedArraySet)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::TypedArrayFill)) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::TypedArrayFill,
						)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::TypedArrayCopyWithin)
						) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::TypedArrayCopyWithin,
						)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::TypedArraySubarray
									| Builtin::TypedArraySlice
							)
						) =>
					{
						optional(
							record.edges[NAME_CURSOR],
							Kind::TypedArrayRange,
						)
					}
					INVOKE_BUILTIN
						if matches!(builtin, Some(Builtin::ArrayBuffer)) =>
					{
						record.data[LOOKUP_GLOBALS] <= CONVERT_BUFFER_MAXIMUM
							&& (is(
								record.edges[NAME_CURSOR],
								Kind::BufferBuilder,
							) || number_cursor(record.edges[NAME_CURSOR]))
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::ArrayBufferGetter)
						) =>
					{
						record.edges[NAME_CURSOR] == Id::NONE
							&& usize::from(record.data[BUILTIN_DIRECT])
								< buffer::ACCESSORS.len()
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::TypedArrayGetter)
						) =>
					{
						record.edges[NAME_CURSOR] == Id::NONE
							&& crate::typed_array::getter_name(
								record.data[BUILTIN_DIRECT],
							)
							.is_some()
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::ArrayBufferResize)
						) =>
					{
						is(record.edges[NAME_CURSOR], Kind::BufferResize)
							|| number_cursor(record.edges[NAME_CURSOR])
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(Builtin::ArrayBufferSlice)
						) =>
					{
						optional(record.edges[NAME_CURSOR], Kind::BufferSlice)
					}
					INVOKE_BUILTIN
						if matches!(
							builtin,
							Some(
								Builtin::ArrayBufferTransfer
									| Builtin::ArrayBufferTransferToFixed
							)
						) =>
					{
						is(record.edges[NAME_CURSOR], Kind::BufferTransfer)
							|| number_cursor(record.edges[NAME_CURSOR])
					}
					INVOKE_BUILTIN => {
						builtin.is_some()
							&& builtin != Some(Builtin::FunctionCall)
							&& builtin != Some(Builtin::FunctionApply)
							&& builtin != Some(Builtin::FunctionBind)
							&& builtin != Some(Builtin::BoundFunction)
							&& (builtin != Some(Builtin::DateMethod)
								|| date::method(
									record.data[BUILTIN_DIRECT],
								)
								.is_some())
							&& optional(
								record.edges[NAME_CURSOR],
								Kind::Operand,
							)
					}
					GENERATING => {
						is(record.edges[NAME_CURSOR], Kind::Generated)
					}
					FOLLOW_BINDING => {
						is(record.edges[NAME_CURSOR], Kind::Binding)
					}
					INVOKE_SCRIPT => {
						is(record.edges[NAME_CURSOR], Kind::Function)
							&& lexical::is_receiver(
								heap,
								record.edges[GLOBAL_CURSOR],
							)
					}
					CREATE_SCRIPT_RECEIVER => {
						record.data[CONSTRUCT] == 1
							&& heap.get(record.edges[NAME_CURSOR]).is_some_and(
								|function| {
									function.kind == Kind::Function
										&& lexical::is_constructor(function)
								},
							)
					}
					CREATE_OBJECT_RECEIVER => {
						record.data[CONSTRUCT] == 1
							&& record.edges[NAME_CURSOR] == Id::NONE
					}
					GATHER_SPREAD => {
						is(record.edges[NAME_CURSOR], Kind::ArrayItem)
					}
					GLOBAL_PROPERTY => {
						is(record.edges[NAME_CURSOR], Kind::PropertySearch)
					}
					CALL_WITH_THIS | APPLY_ARGUMENTS | BIND_FUNCTION => {
						record.data[CONSTRUCT] == 0
							&& record.data[BUILTIN_DIRECT] <= 1
							&& record.word(LEFT) == 0
							&& heap.get(record.edges[NAME_CURSOR]).is_some_and(
								|target| {
									target.kind == Kind::Operand
										&& intrinsic::callable(target)
								},
							)
					}
					APPLY_CONSTRUCT => {
						record.data[CONSTRUCT] == 0
							&& record.word(LEFT) == 0
							&& is(record.edges[NAME_CURSOR], Kind::Operand)
							&& object::valid_constructor_reference(heap, record.edges[NAME_CURSOR])
					}
					CALL_BOUND => {
						record.data[CONSTRUCT] <= 1
							&& is(
								record.edges[NAME_CURSOR],
								Kind::BoundFunction,
							)
					}
					SCRIPT_RETURNED => record.edges[NAME_CURSOR] == Id::NONE,
					_ => syntax::valid_cursor(
						heap,
						record.edges[NAME_CURSOR],
						record.data[NAME_OFFSET],
					),
				}
				&& if math_aggregate {
					record.edges[GLOBAL_CURSOR] == Id::NONE
						|| is(record.edges[NAME_CURSOR], Kind::Operand)
							&& number_cursor(record.edges[GLOBAL_CURSOR])
				} else if buffer_constructor {
					if record.data[LOOKUP_GLOBALS] == CONVERT_BUFFER_MAXIMUM {
						is(record.edges[GLOBAL_CURSOR], Kind::Operand)
					} else {
						record.edges[GLOBAL_CURSOR] == Id::NONE
					}
				} else {
					weak_reference
						|| phase == INVOKE_SCRIPT
						|| matches!(phase, APPLY_ARGUMENTS | APPLY_CONSTRUCT)
							&& optional(
								record.edges[GLOBAL_CURSOR],
								Kind::ApplyArguments,
							)
						|| phase == CALL_BOUND
							&& optional(
								record.edges[GLOBAL_CURSOR],
								Kind::BoundCall,
							)
						|| property_query
							&& optional(
								record.edges[GLOBAL_CURSOR],
								Kind::Operand,
							)
						|| syntax::valid_cursor(
							heap,
							record.edges[GLOBAL_CURSOR],
							record.data[GLOBAL_OFFSET],
						)
				}
				&& (record.data[PHASE] != COMPARE
					|| (record.word(LEFT) != 0
						&& record.edges[GLOBAL] != Id::NONE
						&& record.edges[NAME_CURSOR] != Id::NONE
						&& record.edges[GLOBAL_CURSOR] != Id::NONE))
				&& is(record.edges[RESULT], Kind::Operand)
		}
		_ => unreachable!(),
	}
}

#[cfg(all(test, feature = "std"))]
mod tests {
	use super::*;
	use crate::{ScriptError, StepStatus, evaluation};

	#[test]
	fn variadic_builtin_yields_inside_its_frame_and_resumes_from_a_snapshot() {
		use core::fmt::Write;

		let mut source = String::from("throw Math.max(");
		let count = 2 * intrinsic::MATH_ARGUMENT_CHUNK;
		for base in 0..count {
			write!(&mut source, "{base},").unwrap();
		}
		source.push_str(");");

		let mut memory = vec![0; 2 * 1024 * 1024];
		let mut restored_memory = vec![0; memory.len()];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(&source).unwrap();

		let current_frame = |interpreter: &Interpreter<'_>| {
			let root = interpreter.heap.read(interpreter.root);
			let job = interpreter.heap.read(root.edges[evaluation::JOB]);
			job.edges.into_iter().find_map(|edge| {
				interpreter
					.heap
					.get(edge)
					.filter(|record| record.kind == Kind::Native)
			})
		};

		for _ in 0..100_000 {
			assert_eq!(interpreter.step(1), StepStatus::BudgetExhausted);
			if current_frame(&interpreter)
				.is_some_and(|frame| frame.data[PHASE] == INVOKE_BUILTIN)
			{
				assert_eq!(interpreter.step(1), StepStatus::BudgetExhausted);
				let frame = current_frame(&interpreter).unwrap();
				assert_eq!(frame.data[PHASE], INVOKE_BUILTIN);
				assert_eq!(
					f64::from_bits(frame.number(STATE)),
					(intrinsic::MATH_ARGUMENT_CHUNK - 1) as f64
				);

				let mut image = vec![0; interpreter.snapshot_size()];
				interpreter.capture(&mut image).unwrap();
				let mut restored =
					Interpreter::restore(&mut restored_memory, &image).unwrap();
				assert_eq!(restored.step(1), StepStatus::BudgetExhausted);
				assert_eq!(
					restored.step(2),
					StepStatus::Failed(ScriptError::Thrown(Value::Number(
						(count - 1) as f64
					)))
				);
				return;
			}
		}
		panic!("built-in was never invoked");
	}
}
