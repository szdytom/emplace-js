use crate::heap::{Heap, Id, Kind, Record};
use crate::linking::Name;
use crate::syntax::Token;
use crate::{MemoryError, Value, lexical, module, syntax, text};

mod private_names;
pub(crate) use private_names::valid as valid_private;

const TOKEN: usize = 0;
const FIRST: usize = 1;
const LAST: usize = 2;
const TOP: usize = 3;
const CONTEXT: usize = 4;
const OWNER: usize = 0;
const SCOPE: usize = 1;
const FUNCTION_TOKENS: usize = 2;
const DECLARATION_SCOPE: usize = 3;
const BLOCK_METADATA: usize = 4;
const OUTER_SCOPE: usize = 0;
const BLOCK_VARS: usize = 1;
const FUNCTION_BODY_SCOPE: usize = 0;
const FUNCTION_DEPTH: usize = 0;
const FINALLY_DEPTH: usize = 4;
const LOOP_DEPTH: usize = 8;
const ASYNC_CONTEXT: usize = 12;
const PARAMETER_CONTEXT: usize = 13;
const FUNCTION_CONTEXT: usize = 15;
const NO_RETURN: usize = 16;
const SWITCH_DEPTH: usize = 20;
const EXPONENT_PRECEDENCE: u8 = 20;
const UNARY_PRECEDENCE: u8 = 21;
const CONSTRUCTOR_HEAD: u8 = 23;
const GROUP_SEQUENCE: usize = 2;
const LOGICAL_KIND: usize = 35;
const EXPRESSION_NO_IN: usize = 25;
const PRIVATE_INDEX: usize = 3;
const FUNCTION_BODY: u8 = 3;
pub(crate) const OPTIONAL_NAME: usize = 2;
pub(crate) const UPDATE_REFERENCE_SLOTS: usize = 1;
pub(crate) const UPDATE_POSTFIX: usize = 2;
pub(crate) const IMPORT_OPTIONS: usize = 1;
pub(crate) const LEXICAL_THIS: usize = 3;
pub(crate) const METHOD: usize = 4;
pub(crate) const SUPER_CALL: usize = 1;
pub(crate) const FORWARD_SUPER_ARGUMENTS: usize = 2;
pub(crate) const POP_FIELD_RECEIVER: usize = 1;
pub(crate) const EVAL_CONTEXT: usize = 2;
pub(crate) const HAS_NEW_TARGET: u8 = 1;
pub(crate) const HAS_SUPER_CALL: u8 = 2;
pub(crate) const HAS_SUPER_PROPERTY: u8 = 4;
pub(crate) const IN_CLASS_INITIALIZER: u8 = 8;
const GENERATOR_CONTEXT: u8 = 16;
pub(crate) const GENERATOR_ENTRY: usize = 1;
pub(crate) const FUNCTION_LENGTH: usize = 20;
pub(crate) const MAX_EVAL_CONTEXT: u8 =
	HAS_NEW_TARGET | HAS_SUPER_CALL | HAS_SUPER_PROPERTY | IN_CLASS_INITIALIZER;
pub(crate) const STATIC_METHOD: usize = 2;
pub(crate) const ACCESSOR_MODE: usize = 3;
pub(crate) const SETTER: u8 = 2;
pub(crate) const ENUMERATE_KEYS: usize = 1;
pub(crate) const ASYNC_ITERATION: usize = 2;
pub(crate) const PARAMETER_REST: usize = 1;
pub(crate) const BINDING_TARGET_SLOTS: usize = 1;
pub(crate) const BINDING_SOURCE_SLOTS: usize = 2;
const GETTER: u8 = 1;
const ACCESSOR_METHOD: usize = 22;
const ARROW_FUNCTION: usize = 24;
const DEFAULT_EXPORT: usize = 12;
const FOR_HEADER: usize = 13;
const CHECKING_BLOCK_VARS: usize = 25;
const CHECKING_FORMALS: usize = 23;
const BINDING_ELEMENT: usize = 18;
const BINDING_CONTINUATION: usize = 19;
const BINDING_ASSIGNMENT: usize = 27;
const BINDING_SHORTHAND: usize = 28;
const VAR_STATEMENT: usize = 26;
const ASYNC_METHOD: usize = 27;
const OBJECT_GENERATOR: usize = 26;
const LOOP_CLONES: usize = 24;
const FOR_IN: usize = 25;
const FOR_PATTERN: usize = 26;
const FOR_AWAIT: usize = 27;
const FOR_TARGET_EXPRESSION: u8 = 2;
const ENCLOSING_LOOPS: usize = 28;
const ENCLOSING_ASYNC: usize = 32;
const FUNCTION_ASYNC: usize = 33;
const FUNCTION_METHOD: usize = 34;
const PARAMETER_DEFAULTS: usize = 35;
const ENCLOSING_PARAMETER_CONTEXT: usize = 14;
const ENCLOSING_FUNCTION_CONTEXT: usize = 16;
const ENCLOSING_NO_RETURN: usize = 17;
const ENCLOSING_SWITCHES: usize = 18;
const HAS_SWITCH_DEFAULT: usize = 3;
const SWITCH_ENTRY: usize = 2;
const SWITCH_MISS: usize = 3;
const SWITCH_CASE_GUARD: usize = 4;
const CLASS_DECLARATION: usize = 33;
const CLASS_HAS_CONSTRUCTOR: usize = 2;
const CLASS_STATIC: usize = 3;
const CLASS_CONSTRUCTOR_METHOD: usize = 4;
const CLASS_STACK_KEY: usize = 5;
const CLASS_METHOD_ASYNC: usize = 6;
const CLASS_DERIVED: usize = 7;
const CLASS_LENGTH: usize = 16;
const CLASS_HAS_STATIC_ELEMENTS: usize = 23;
const CLASS_GENERATOR: usize = 24;
const CLASS_INITIALIZER_BLOCK: usize = 3;
const FUNCTION_SUPER_CALL: usize = 7;
const FUNCTION_GENERATOR: usize = 27;
const CALL_SUPER: usize = 15;
const COMPUTED_SUPER: usize = 17;
const QUOTED_IMPORT_NAME: u8 = 0;
const QUOTED_EXPORT_SOURCE: u8 = 1;
const QUOTED_EXPORT_NAME: u8 = 2;
const QUOTED_EXPORT_NAMESPACE: u8 = 3;
const MODULE_NAME_SCANNING: usize = 2;
const MODULE_NAME_OFFSET: usize = 3;
const MODULE_NAME_HIGH_SURROGATE: usize = 4;
const FOR_ITERATION_EXISTING: u8 = 0;
const FOR_ITERATION_VAR: u8 = 1;
const FOR_ITERATION_LET: u8 = 2;
const FOR_ITERATION_CONST: u8 = 3;
const PARAMETER_NAME: u8 = 0;
const PARAMETER_SEPARATOR: u8 = 1;
const REST_NAME: u8 = 2;
const REST_END: u8 = 3;
const ARROW_DEFAULT_SCAN: u8 = 4;
const OBJECT_PROTO_STATE: usize = 3;
const OBJECT_SEEN_PROTO: u8 = 1;
const OBJECT_PROTO_KEY: u8 = 2;
const OBJECT_PROTO_COLON: u8 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Op {
	Nop = 0,
	Push,
	Drop,
	Throw,
	Jump,
	JumpFalse,
	Positive,
	Negative,
	Not,
	Add,
	Subtract,
	Multiply,
	Divide,
	Remainder,
	Less,
	LessEqual,
	Greater,
	GreaterEqual,
	StrictEqual,
	StrictNotEqual,
	Call,
	ResolveName,
	PushFunction,
	Return,
	ReturnUndefined,
	GetProperty,
	DynamicImport,
	Await,
	OpenScope,
	CloseScope,
	Initialize,
	SetName,
	CreateObject,
	DefineProperty,
	SetProperty,
	PushText,
	EvalValue,
	ReturnEval,
	Construct,
	LogicalGate,
	LooseEqual,
	LooseNotEqual,
	GetIndex,
	SetIndex,
	CreateArray,
	ArrayInsert,
	ArrayElision,
	EnterHandler,
	LeaveHandler,
	ReactionResult,
	TypeOf,
	Void,
	EnterFinally,
	BeginFinally,
	EndFinally,
	PromiseExecutorResult,
	DefineIndex,
	EnterLoop,
	LeaveLoop,
	BreakLoop,
	ContinueLoop,
	CloneLoopScope,
	UpdateValue,
	ImportMeta,
	BitAnd,
	BitOr,
	BitXor,
	BitNot,
	LeftShift,
	RightShift,
	UnsignedRightShift,
	Exponent,
	PromiseTryResult,
	This,
	GetValue,
	InstanceOf,
	SpreadArray,
	SpreadArgument,
	HasProperty,
	CreateClass,
	DefineClassMethod,
	SetClassConstructor,
	Duplicate,
	DeleteProperty,
	DeleteIndex,
	DeleteValue,
	DefineClassIndex,
	DuplicatePair,
	StartIteration,
	NextIteration,
	OptionalGate,
	OptionalEnd,
	BindParameter,
	AccessorResult,
	DescriptorField,
	CoercionResult,
	ToPropertyKey,
	OwnValueResult,
	ObjectTagResult,
	IteratorProtocolResult,
	CloseIteration,
	BulkDescriptorValue,
	AssignPropertyResult,
	SpreadObject,
	RequireBindingObject,
	BindingDefault,
	BindingReceiver,
	TrackBindingName,
	TrackBindingKey,
	BindingRestValue,
	StartBindingIteration,
	NextBindingValue,
	EndBindingIteration,
	SkipBindingValue,
	TakeBindingRest,
	ReadParameter,
	RotateBindingInputs,
	ArrayLengthValue,
	ArrayIteratorValue,
	ArrayPopContinue,
	ArrayLikeValue,
	ToString,
	ArrayJoinString,
	ArrayToStringMethod,
	ArrayIteratorLength,
	ArrayTraversalResult,
	ThenableGetterResult,
	FinishAsyncThenable,
	PromiseInvokeThen,
	ReadClassHeritage,
	SetClassHeritage,
	ReadSuperConstructor,
	BindSuperReceiver,
	NewTarget,
	OpenSuperProperty,
	ResolveSuperProperty,
	AddClassField,
	AddClassFieldIndex,
	InitializeStaticElements,
	ClassElementResult,
	AddClassStaticBlock,
	InitializeInstanceElements,
	StringIndexValue,
	StartTemplate,
	AppendTemplate,
	FinishTemplate,
	TemplateObject,
	StringRawValue,
	EnterSwitch,
	BeginSwitchCase,
	MatchSwitchCase,
	SwitchDefault,
	FinishSwitch,
	StringAssemblyValue,
	DataViewValue,
	BufferMaximumValue,
	BufferSliceValue,
	ArrayConcatValue,
	TypedArrayInputValue,
	TypedArrayWriteValue,
	TypedArrayDefinitionValue,
	TypedArraySetValue,
	TypedArrayFillValue,
	TypedArrayRangeValue,
	TypedArrayCopyWithinValue,
	StartGenerator,
	Yield,
	YieldDelegate,
	YieldDelegateResult,
	GeneratedArgument,
	AsyncGeneratorContinue,
	AsyncGeneratorResolve,
	YieldDelegateResume,
	StringSearchValue,
	StringSplitValue,
	CollectionInputValue,
	CollectionForEachValue,
	DateCalendarValue,
	BuiltinInputValue,
	ToDatePrimitive,
	DateSetterValue,
	JsonStringifyValue,
	JsonReviveValue,
	IteratorWrappedReturn,
	IteratorConsumerValue,
	IteratorHelperValue,
	IteratorLimitValue,
	GroupByKey,
	SetOperationValue,
	ParseIntRadix,
	ArrayBuildValue,
	ArrayMutationValue,
	BigIntLiteral,
	ToBigInt,
	RegExpValue,
	RegExpLiteral,
	StringCodeUnitValue,
	ArrayReorderValue,
	ArraySortValue,
	ArrayFlattenValue,
	StringUnicodeValue,
	StringReplaceValue,
	RegExpReplaceValue,
	RegExpDerivedValue,
	ErrorStringValue,
	ErrorInitValue,
	PromiseStaticValue,
	PromiseCombinatorValue,
	PromiseElementValue,
	ImportSpecifierValue,
	ImportWithValue,
	EnterLabel,
	PromiseSpeciesValue,
	PromiseFinallyCallbackResult,
	PromiseFinallyResolved,
	ProxyExtensibilityTrap,
	ProxyExtensibilityResult,
	ProxyExtensibilityInvariant,
	ProxyGetTrap,
	ProxyGetTrapResult,
	ProxyGetDescriptor,
	ProxyGetCompare,
	ProxyGetFinish,
	ProxyCallTrap,
	ProxyCallArguments,
	ProxyCallResult,
	ProxyConstructionPrototype,
	ProxyPrototypeTrap,
	ProxyPrototypeTrapResult,
	ProxyPrototypeExtensible,
	ProxyPrototypeInvariant,
	ProxyPrototypeForwarded,
	ProxyPrototypeWalk,
	ProxyPropertyTest,
	ProxyDescriptor,
	ProxySet,
	ProxyDefine,
	ProxyKeys,
	ForInProxyResult,
	ArrayPushValue,
	TypedArrayOfValue,
	TypedArrayFromValue,
	BindResult,
	ArrayJoinMethod,
	ObjectToLocaleStringMethod,
	InstanceOfValue,
	SetPrototype,
	StringNormalizeValue,
	StringCompareValue,
	PushCompletion,
	SetCompletionUndefined,
	MergeCompletion,
	PopCompletion,
	WeakRefConstruct,
	FinalizationRegistryConstruct,
	ProxyIntegrityResult,
}

impl Op {
	const ALL: [Self; 256] = [
		Self::Nop,
		Self::Push,
		Self::Drop,
		Self::Throw,
		Self::Jump,
		Self::JumpFalse,
		Self::Positive,
		Self::Negative,
		Self::Not,
		Self::Add,
		Self::Subtract,
		Self::Multiply,
		Self::Divide,
		Self::Remainder,
		Self::Less,
		Self::LessEqual,
		Self::Greater,
		Self::GreaterEqual,
		Self::StrictEqual,
		Self::StrictNotEqual,
		Self::Call,
		Self::ResolveName,
		Self::PushFunction,
		Self::Return,
		Self::ReturnUndefined,
		Self::GetProperty,
		Self::DynamicImport,
		Self::Await,
		Self::OpenScope,
		Self::CloseScope,
		Self::Initialize,
		Self::SetName,
		Self::CreateObject,
		Self::DefineProperty,
		Self::SetProperty,
		Self::PushText,
		Self::EvalValue,
		Self::ReturnEval,
		Self::Construct,
		Self::LogicalGate,
		Self::LooseEqual,
		Self::LooseNotEqual,
		Self::GetIndex,
		Self::SetIndex,
		Self::CreateArray,
		Self::ArrayInsert,
		Self::ArrayElision,
		Self::EnterHandler,
		Self::LeaveHandler,
		Self::ReactionResult,
		Self::TypeOf,
		Self::Void,
		Self::EnterFinally,
		Self::BeginFinally,
		Self::EndFinally,
		Self::PromiseExecutorResult,
		Self::DefineIndex,
		Self::EnterLoop,
		Self::LeaveLoop,
		Self::BreakLoop,
		Self::ContinueLoop,
		Self::CloneLoopScope,
		Self::UpdateValue,
		Self::ImportMeta,
		Self::BitAnd,
		Self::BitOr,
		Self::BitXor,
		Self::BitNot,
		Self::LeftShift,
		Self::RightShift,
		Self::UnsignedRightShift,
		Self::Exponent,
		Self::PromiseTryResult,
		Self::This,
		Self::GetValue,
		Self::InstanceOf,
		Self::SpreadArray,
		Self::SpreadArgument,
		Self::HasProperty,
		Self::CreateClass,
		Self::DefineClassMethod,
		Self::SetClassConstructor,
		Self::Duplicate,
		Self::DeleteProperty,
		Self::DeleteIndex,
		Self::DeleteValue,
		Self::DefineClassIndex,
		Self::DuplicatePair,
		Self::StartIteration,
		Self::NextIteration,
		Self::OptionalGate,
		Self::OptionalEnd,
		Self::BindParameter,
		Self::AccessorResult,
		Self::DescriptorField,
		Self::CoercionResult,
		Self::ToPropertyKey,
		Self::OwnValueResult,
		Self::ObjectTagResult,
		Self::IteratorProtocolResult,
		Self::CloseIteration,
		Self::BulkDescriptorValue,
		Self::AssignPropertyResult,
		Self::SpreadObject,
		Self::RequireBindingObject,
		Self::BindingDefault,
		Self::BindingReceiver,
		Self::TrackBindingName,
		Self::TrackBindingKey,
		Self::BindingRestValue,
		Self::StartBindingIteration,
		Self::NextBindingValue,
		Self::EndBindingIteration,
		Self::SkipBindingValue,
		Self::TakeBindingRest,
		Self::ReadParameter,
		Self::RotateBindingInputs,
		Self::ArrayLengthValue,
		Self::ArrayIteratorValue,
		Self::ArrayPopContinue,
		Self::ArrayLikeValue,
		Self::ToString,
		Self::ArrayJoinString,
		Self::ArrayToStringMethod,
		Self::ArrayIteratorLength,
		Self::ArrayTraversalResult,
		Self::ThenableGetterResult,
		Self::FinishAsyncThenable,
		Self::PromiseInvokeThen,
		Self::ReadClassHeritage,
		Self::SetClassHeritage,
		Self::ReadSuperConstructor,
		Self::BindSuperReceiver,
		Self::NewTarget,
		Self::OpenSuperProperty,
		Self::ResolveSuperProperty,
		Self::AddClassField,
		Self::AddClassFieldIndex,
		Self::InitializeStaticElements,
		Self::ClassElementResult,
		Self::AddClassStaticBlock,
		Self::InitializeInstanceElements,
		Self::StringIndexValue,
		Self::StartTemplate,
		Self::AppendTemplate,
		Self::FinishTemplate,
		Self::TemplateObject,
		Self::StringRawValue,
		Self::EnterSwitch,
		Self::BeginSwitchCase,
		Self::MatchSwitchCase,
		Self::SwitchDefault,
		Self::FinishSwitch,
		Self::StringAssemblyValue,
		Self::DataViewValue,
		Self::BufferMaximumValue,
		Self::BufferSliceValue,
		Self::ArrayConcatValue,
		Self::TypedArrayInputValue,
		Self::TypedArrayWriteValue,
		Self::TypedArrayDefinitionValue,
		Self::TypedArraySetValue,
		Self::TypedArrayFillValue,
		Self::TypedArrayRangeValue,
		Self::TypedArrayCopyWithinValue,
		Self::StartGenerator,
		Self::Yield,
		Self::YieldDelegate,
		Self::YieldDelegateResult,
		Self::GeneratedArgument,
		Self::AsyncGeneratorContinue,
		Self::AsyncGeneratorResolve,
		Self::YieldDelegateResume,
		Self::StringSearchValue,
		Self::StringSplitValue,
		Self::CollectionInputValue,
		Self::CollectionForEachValue,
		Self::DateCalendarValue,
		Self::BuiltinInputValue,
		Self::ToDatePrimitive,
		Self::DateSetterValue,
		Self::JsonStringifyValue,
		Self::JsonReviveValue,
		Self::IteratorWrappedReturn,
		Self::IteratorConsumerValue,
		Self::IteratorHelperValue,
		Self::IteratorLimitValue,
		Self::GroupByKey,
		Self::SetOperationValue,
		Self::ParseIntRadix,
		Self::ArrayBuildValue,
		Self::ArrayMutationValue,
		Self::BigIntLiteral,
		Self::ToBigInt,
		Self::RegExpValue,
		Self::RegExpLiteral,
		Self::StringCodeUnitValue,
		Self::ArrayReorderValue,
		Self::ArraySortValue,
		Self::ArrayFlattenValue,
		Self::StringUnicodeValue,
		Self::StringReplaceValue,
		Self::RegExpReplaceValue,
		Self::RegExpDerivedValue,
		Self::ErrorStringValue,
		Self::ErrorInitValue,
		Self::PromiseStaticValue,
		Self::PromiseCombinatorValue,
		Self::PromiseElementValue,
		Self::ImportSpecifierValue,
		Self::ImportWithValue,
		Self::EnterLabel,
		Self::PromiseSpeciesValue,
		Self::PromiseFinallyCallbackResult,
		Self::PromiseFinallyResolved,
		Self::ProxyExtensibilityTrap,
		Self::ProxyExtensibilityResult,
		Self::ProxyExtensibilityInvariant,
		Self::ProxyGetTrap,
		Self::ProxyGetTrapResult,
		Self::ProxyGetDescriptor,
		Self::ProxyGetCompare,
		Self::ProxyGetFinish,
		Self::ProxyCallTrap,
		Self::ProxyCallArguments,
		Self::ProxyCallResult,
		Self::ProxyConstructionPrototype,
		Self::ProxyPrototypeTrap,
		Self::ProxyPrototypeTrapResult,
		Self::ProxyPrototypeExtensible,
		Self::ProxyPrototypeInvariant,
		Self::ProxyPrototypeForwarded,
		Self::ProxyPrototypeWalk,
		Self::ProxyPropertyTest,
		Self::ProxyDescriptor,
		Self::ProxySet,
		Self::ProxyDefine,
		Self::ProxyKeys,
		Self::ForInProxyResult,
		Self::ArrayPushValue,
		Self::TypedArrayOfValue,
		Self::TypedArrayFromValue,
		Self::BindResult,
		Self::ArrayJoinMethod,
		Self::ObjectToLocaleStringMethod,
		Self::InstanceOfValue,
		Self::SetPrototype,
		Self::StringNormalizeValue,
		Self::StringCompareValue,
		Self::PushCompletion,
		Self::SetCompletionUndefined,
		Self::MergeCompletion,
		Self::PopCompletion,
		Self::WeakRefConstruct,
		Self::FinalizationRegistryConstruct,
		Self::ProxyIntegrityResult,
	];

	pub(crate) fn decode(byte: u8) -> Option<Self> {
		Self::ALL.get(byte as usize).copied()
	}
}

pub(crate) fn branch_target(heap: &Heap<'_>, id: Id) -> Option<Op> {
	let entry = heap.get(id)?;
	if entry.kind != Kind::Instruction {
		return None;
	}
	Op::decode(entry.data[0])
		.filter(|op| matches!(op, Op::EnterLabel | Op::EnterLoop))
}

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Task {
	Statements = 0,
	Statement,
	ControlStart,
	ControlTest,
	ControlBody,
	Alternate,
	Expression,
	Infix,
	Group,
	Emit,
	Terminator,
	Property,
	CallArgument,
	FunctionStart,
	FunctionBody,
	ModuleImport,
	ModuleExport,
	DynamicImport,
	DeclarationName,
	DeclarationCheck,
	DeclarationCompare,
	DeclarationValue,
	DeclarationEnd,
	Name,
	Assignment,
	ImportList,
	ImportFrom,
	ObjectKey,
	ObjectValue,
	PropertyAssignment,
	StringLiteral,
	Constructor,
	FunctionParameters,
	LogicalEnd,
	ConditionalThen,
	ConditionalElse,
	Index,
	IndexAssignment,
	ArrayValue,
	ArrayEnd,
	TryBody,
	CatchStart,
	CatchBinding,
	CatchBody,
	TypeOf,
	ImportNamespace,
	FinallyBody,
	ArrowLookahead,
	ArrowBody,
	ArrowExpression,
	ImportAfterDefault,
	ObjectComputedKey,
	ObjectComputedValue,
	ImportSpecifier,
	DynamicImportEnd,
	DoWhileTest,
	DoWhileEnd,
	ForStart,
	ForInitializer,
	ForCondition,
	ForUpdate,
	ForBodyStart,
	ForBodyEnd,
	ForDeclarationHeader,
	ForLexicalExit,
	PrefixUpdate,
	Updated,
	ExportList,
	ExportFinish,
	ExportFrom,
	AsyncArrowLookahead,
	ImportAttribute,
	ImportAttributeKey,
	ImportAttributeValue,
	ImportAttributeCheck,
	DynamicImportOptions,
	ObjectStringKey,
	JsonModule,
	JsonModuleEnd,
	JsonValue,
	JsonNegative,
	JsonString,
	JsonArrayValue,
	JsonArrayNext,
	JsonObjectKey,
	JsonObjectString,
	JsonObjectNext,
	JsonParse,
	JsonParseEnd,
	CheckFunctionDirectives,
	ClassStart,
	ClassHeritage,
	ClassBody,
	ClassMethod,
	Delete,
	ClassComputed,
	ClassString,
	QuotedModuleName,
	IterationHead,
	IterationSource,
	IterationBody,
	OptionalFinish,
	ParameterDefault,
	ObjectSpreadValue,
	ObjectBindingKey,
	ObjectBindingString,
	ObjectBindingComputed,
	ObjectBindingAfter,
	BindingPatternSource,
	BindingDefaultEnd,
	ObjectBindingRestEnd,
	NestedBindingInitializer,
	NestedBindingDefault,
	ArrayBindingValue,
	ArrayBindingAfter,
	ArrayBindingRestEnd,
	ParameterBinding,
	ParameterBindingEnd,
	AssignmentBindingName,
	AssignmentBindingDefault,
	AssignmentBindingReference,
	ClassFieldStart,
	ClassInitializer,
	ClassField,
	ClassStaticBlock,
	TemplateSegment,
	TemplateSubstitution,
	TaggedTemplateCooked,
	TaggedTemplateRaw,
	TaggedTemplateSubstitution,
	SwitchHead,
	SwitchSelector,
	SwitchClause,
	SwitchCaseTest,
	SwitchBody,
	FunctionName,
	InferFunctionName,
	RegExpLiteral,
	LabelStart,
	LabelBody,
	LabelJump,
	IterationTarget,
}

impl Task {
	const ALL: [Self; 142] = [
		Self::Statements,
		Self::Statement,
		Self::ControlStart,
		Self::ControlTest,
		Self::ControlBody,
		Self::Alternate,
		Self::Expression,
		Self::Infix,
		Self::Group,
		Self::Emit,
		Self::Terminator,
		Self::Property,
		Self::CallArgument,
		Self::FunctionStart,
		Self::FunctionBody,
		Self::ModuleImport,
		Self::ModuleExport,
		Self::DynamicImport,
		Self::DeclarationName,
		Self::DeclarationCheck,
		Self::DeclarationCompare,
		Self::DeclarationValue,
		Self::DeclarationEnd,
		Self::Name,
		Self::Assignment,
		Self::ImportList,
		Self::ImportFrom,
		Self::ObjectKey,
		Self::ObjectValue,
		Self::PropertyAssignment,
		Self::StringLiteral,
		Self::Constructor,
		Self::FunctionParameters,
		Self::LogicalEnd,
		Self::ConditionalThen,
		Self::ConditionalElse,
		Self::Index,
		Self::IndexAssignment,
		Self::ArrayValue,
		Self::ArrayEnd,
		Self::TryBody,
		Self::CatchStart,
		Self::CatchBinding,
		Self::CatchBody,
		Self::TypeOf,
		Self::ImportNamespace,
		Self::FinallyBody,
		Self::ArrowLookahead,
		Self::ArrowBody,
		Self::ArrowExpression,
		Self::ImportAfterDefault,
		Self::ObjectComputedKey,
		Self::ObjectComputedValue,
		Self::ImportSpecifier,
		Self::DynamicImportEnd,
		Self::DoWhileTest,
		Self::DoWhileEnd,
		Self::ForStart,
		Self::ForInitializer,
		Self::ForCondition,
		Self::ForUpdate,
		Self::ForBodyStart,
		Self::ForBodyEnd,
		Self::ForDeclarationHeader,
		Self::ForLexicalExit,
		Self::PrefixUpdate,
		Self::Updated,
		Self::ExportList,
		Self::ExportFinish,
		Self::ExportFrom,
		Self::AsyncArrowLookahead,
		Self::ImportAttribute,
		Self::ImportAttributeKey,
		Self::ImportAttributeValue,
		Self::ImportAttributeCheck,
		Self::DynamicImportOptions,
		Self::ObjectStringKey,
		Self::JsonModule,
		Self::JsonModuleEnd,
		Self::JsonValue,
		Self::JsonNegative,
		Self::JsonString,
		Self::JsonArrayValue,
		Self::JsonArrayNext,
		Self::JsonObjectKey,
		Self::JsonObjectString,
		Self::JsonObjectNext,
		Self::JsonParse,
		Self::JsonParseEnd,
		Self::CheckFunctionDirectives,
		Self::ClassStart,
		Self::ClassHeritage,
		Self::ClassBody,
		Self::ClassMethod,
		Self::Delete,
		Self::ClassComputed,
		Self::ClassString,
		Self::QuotedModuleName,
		Self::IterationHead,
		Self::IterationSource,
		Self::IterationBody,
		Self::OptionalFinish,
		Self::ParameterDefault,
		Self::ObjectSpreadValue,
		Self::ObjectBindingKey,
		Self::ObjectBindingString,
		Self::ObjectBindingComputed,
		Self::ObjectBindingAfter,
		Self::BindingPatternSource,
		Self::BindingDefaultEnd,
		Self::ObjectBindingRestEnd,
		Self::NestedBindingInitializer,
		Self::NestedBindingDefault,
		Self::ArrayBindingValue,
		Self::ArrayBindingAfter,
		Self::ArrayBindingRestEnd,
		Self::ParameterBinding,
		Self::ParameterBindingEnd,
		Self::AssignmentBindingName,
		Self::AssignmentBindingDefault,
		Self::AssignmentBindingReference,
		Self::ClassFieldStart,
		Self::ClassInitializer,
		Self::ClassField,
		Self::ClassStaticBlock,
		Self::TemplateSegment,
		Self::TemplateSubstitution,
		Self::TaggedTemplateCooked,
		Self::TaggedTemplateRaw,
		Self::TaggedTemplateSubstitution,
		Self::SwitchHead,
		Self::SwitchSelector,
		Self::SwitchClause,
		Self::SwitchCaseTest,
		Self::SwitchBody,
		Self::FunctionName,
		Self::InferFunctionName,
		Self::RegExpLiteral,
		Self::LabelStart,
		Self::LabelBody,
		Self::LabelJump,
		Self::IterationTarget,
	];

	fn decode(byte: u8) -> Option<Self> {
		Self::ALL.get(byte as usize).copied()
	}
}

pub(crate) enum CompileStep {
	Running,
	Finished(Id),
	Syntax(u32, syntax::Failure),
}

enum CompileError {
	Syntax(u32),
	Expected(u32, Token),
	Memory(MemoryError),
}

impl From<MemoryError> for CompileError {
	fn from(value: MemoryError) -> Self {
		Self::Memory(value)
	}
}

#[derive(Clone, Copy, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Mode {
	Module,
	Eval,
	Function,
	Json,
	JsonParse,
}

impl Mode {
	fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			0 => Self::Module,
			1 => Self::Eval,
			2 => Self::Function,
			3 => Self::Json,
			4 => Self::JsonParse,
			_ => return None,
		})
	}
}

pub(crate) fn start(
	heap: &mut Heap<'_>,
	tokens: Id,
	owner: Id,
) -> Result<Id, MemoryError> {
	start_mode(heap, tokens, owner, Mode::Module)
}

pub(crate) fn start_mode(
	heap: &mut Heap<'_>,
	tokens: Id,
	owner: Id,
	mode: Mode,
) -> Result<Id, MemoryError> {
	start_compilation(heap, tokens, owner, mode, Id::NONE)
}

pub(crate) fn start_function(
	heap: &mut Heap<'_>,
	tokens: Id,
	parameters: Id,
	owner: Id,
	kind: crate::generated::FunctionKind,
) -> Result<Id, MemoryError> {
	let id =
		start_compilation(heap, tokens, owner, Mode::Function, parameters)?;
	let mut compiler = heap.read(id);
	compiler.data[ASYNC_CONTEXT] = u8::from(kind.asynchronous());
	if kind.generator() {
		compiler.data[FUNCTION_CONTEXT] |= GENERATOR_CONTEXT;
		let mut entry = heap.read(compiler.edges[FIRST]);
		entry.data[GENERATOR_ENTRY] = 1;
		heap.write(compiler.edges[FIRST], entry);
		let mut task = heap.read(compiler.edges[TOP]);
		task.data[FUNCTION_GENERATOR] = 1;
		heap.write(compiler.edges[TOP], task);
	}
	heap.write(id, compiler);
	Ok(id)
}

pub(crate) fn start_eval(
	heap: &mut Heap<'_>,
	tokens: Id,
	owner: Id,
	context: u8,
	scope: Id,
) -> Result<Id, MemoryError> {
	heap.require(4 + u32::from(scope != Id::NONE))?;
	let id = start_mode(heap, tokens, owner, Mode::Eval)?;
	let mut compiler = heap.read(id);
	compiler.data[FUNCTION_CONTEXT] = context;
	if scope != Id::NONE {
		private_names::inherit_eval_scope(
			heap,
			compiler.edges[CONTEXT],
			scope,
		)?;
	}
	heap.write(id, compiler);
	Ok(id)
}

fn start_compilation(
	heap: &mut Heap<'_>,
	tokens: Id,
	owner: Id,
	mode: Mode,
	parameters: Id,
) -> Result<Id, MemoryError> {
	heap.require(
		4 + 2 * u32::from(mode == Mode::Function)
			+ u32::from(mode == Mode::Eval),
	)?;
	let mut compiler = Record::new(Kind::Compiler);
	let mut context = Record::new(Kind::CompilerContext);
	let mut open = Record::new(Kind::Instruction);
	open.data[0] = Op::OpenScope as u8;
	if mode == Mode::Function {
		open.edges[1] = lexical::arguments_declaration(heap)?;
	}
	let scope = heap.allocate(open)?;
	let last = if mode == Mode::Eval {
		let mut push = Record::new(Kind::Instruction);
		push.data[0] = Op::PushCompletion as u8;
		let push = heap.allocate(push)?;
		let mut first = heap.read(scope);
		first.edges[0] = push;
		heap.write(scope, first);
		push
	} else {
		scope
	};
	context.edges[OWNER] = owner;
	context.data[0] = mode as u8;
	compiler.set_word(FUNCTION_DEPTH, u32::from(mode == Mode::Function));
	compiler.data[FUNCTION_CONTEXT] =
		HAS_NEW_TARGET * u8::from(mode == Mode::Function);
	context.edges[SCOPE] = scope;
	let mut task = Record::new(Kind::Task);
	if parameters != Id::NONE {
		context.edges[FUNCTION_TOKENS] = tokens;
		compiler.edges[TOKEN] = parameters;
		task.data[0] = Task::FunctionParameters as u8;
		compiler.data[PARAMETER_CONTEXT] = 1;
	} else {
		compiler.edges[TOKEN] = tokens;
		task.data[0] = match mode {
			Mode::Json => Task::JsonModule,
			Mode::JsonParse => Task::JsonParse,
			_ => Task::Statements,
		} as u8;
	}
	compiler.edges[FIRST] = scope;
	compiler.edges[LAST] = last;
	compiler.edges[CONTEXT] = heap.allocate(context)?;
	compiler.edges[TOP] = heap.allocate(task)?;
	heap.allocate(compiler)
}

pub(crate) fn step(
	heap: &mut Heap<'_>,
	id: Id,
) -> Result<CompileStep, MemoryError> {
	let state = heap.read(id);
	if state.edges[TOP] == Id::NONE {
		let private =
			heap.read(state.edges[CONTEXT]).edges[private_names::STATE];
		if private != Id::NONE {
			match private_names::validate_step(heap, private)? {
				private_names::Check::Pending => {
					return Ok(CompileStep::Running);
				}
				private_names::Check::Invalid(offset) => {
					return Ok(CompileStep::Syntax(
						offset,
						syntax::Failure::NONE,
					));
				}
				private_names::Check::Done => {}
			}
		}
		return Ok(CompileStep::Finished(state.edges[FIRST]));
	}
	let mut compiler = Compiler { heap, state };
	match compiler.advance() {
		Ok(()) => {
			compiler.heap.write(id, compiler.state);
			Ok(CompileStep::Running)
		}
		Err(CompileError::Syntax(offset)) => {
			let failure = compiler.failure(offset, None);
			Ok(CompileStep::Syntax(offset, failure))
		}
		Err(CompileError::Expected(offset, expected)) => {
			let failure = compiler.failure(offset, Some(expected));
			Ok(CompileStep::Syntax(offset, failure))
		}
		Err(CompileError::Memory(error)) => Err(error),
	}
}

struct Compiler<'a, 'mem> {
	heap: &'a mut Heap<'mem>,
	state: Record,
}

impl Compiler<'_, '_> {
	fn token(&self) -> Record {
		self.heap.read(self.state.edges[TOKEN])
	}

	fn consume(&mut self, token: Record) {
		self.state.edges[TOKEN] = token.edges[0];
	}

	fn expect(&mut self, expected: Token) -> Result<(), CompileError> {
		let token = self.token();
		if token.data[0] != expected as u8 {
			return Err(CompileError::Expected(token.word(4), expected));
		}
		self.consume(token);
		Ok(())
	}

	fn failure(&self, offset: u32, expected: Option<Token>) -> syntax::Failure {
		use syntax::Failure;
		let token = self.token();
		let kind = Token::decode(token.data[0]);
		if let Some(expected) = expected {
			return Failure::new(syntax::EXPECTED, expected as u8);
		}
		let same_token = offset == token.word(4);
		let top = self.heap.get(self.state.edges[TOP]);
		let task = top.and_then(|record| {
			Task::decode(record.data[0]).map(|task| (task, record.data[1]))
		});
		if let Some((task, _)) = task
			&& matches!(task, Task::StringLiteral | Task::TemplateSegment)
		{
			return Failure::new(syntax::INVALID_STRING, 0);
		}
		if !same_token {
			return Failure::NONE;
		}
		let closing = matches!(
			kind,
			Some(Token::RightParen | Token::RightBrace | Token::RightBracket)
		);
		let starts_statement = task
			.is_some_and(|(task, _)| task != Task::Expression)
			|| top.is_some_and(|record| {
				self.heap.get(record.edges[0]).is_some_and(|record| {
					Task::decode(record.data[0]) == Some(Task::Terminator)
				})
			});
		if closing && starts_statement {
			return Failure::new(
				syntax::UNEXPECTED_CLOSING,
				kind.map_or(0, |kind| kind as u8),
			);
		}
		if let Some((task, arg)) = task {
			if task == Task::DeclarationValue
				&& arg & lexical::CONSTANT != 0
				&& kind != Some(Token::Assign)
			{
				return Failure::new(syntax::CONST_INITIALIZER, 0);
			}
			if task == Task::DeclarationName
				&& !kind.is_some_and(|kind| kind.identifier_name())
			{
				return Failure::new(syntax::MISSING_BINDING, 0);
			}
			if task == Task::Expression && kind == Some(Token::End) {
				let parent = top
					.and_then(|record| self.heap.get(record.edges[0]))
					.and_then(|record| Task::decode(record.data[0]));
				if matches!(
					parent,
					Some(
						Task::Infix
							| Task::DeclarationEnd
							| Task::Assignment
							| Task::Emit
							| Task::ConditionalThen
							| Task::ConditionalElse
					)
				) {
					return Failure::new(syntax::MISSING_EXPRESSION, 0);
				}
				return Failure::new(syntax::UNEXPECTED_END, 0);
			}
			if task == Task::Expression
				&& matches!(
					kind,
					Some(
						Token::Semicolon
							| Token::Comma
							| Token::Colon
							| Token::RightParen
							| Token::RightBrace
							| Token::RightBracket
					)
				) {
				return Failure::new(syntax::MISSING_EXPRESSION, 0);
			}
		}
		if closing {
			return Failure::new(
				syntax::UNEXPECTED_CLOSING,
				kind.map_or(0, |kind| kind as u8),
			);
		}
		if kind == Some(Token::End) {
			return Failure::new(syntax::UNEXPECTED_END, 0);
		}
		if let Some(kind) = kind
			&& !kind.spelling().is_empty()
			&& !matches!(
				kind,
				Token::Name
					| Token::Number
					| Token::String
					| Token::PrivateName
			) {
			return Failure::new(syntax::UNEXPECTED_TOKEN, kind as u8);
		}
		Failure::NONE
	}

	fn push(&mut self, task: Task, arg: u8) -> Result<(), MemoryError> {
		self.push_task(Record::new(Kind::Task), task, arg)
	}

	fn push_expression(
		&mut self,
		precedence: u8,
		no_in: bool,
	) -> Result<(), MemoryError> {
		let mut record = Record::new(Kind::Task);
		record.data[EXPRESSION_NO_IN] = u8::from(no_in);
		self.push_task(record, Task::Expression, precedence)
	}

	fn push_task(
		&mut self,
		mut record: Record,
		task: Task,
		arg: u8,
	) -> Result<(), MemoryError> {
		record.edges[0] = self.state.edges[TOP];
		record.data[0] = task as u8;
		record.data[1] = arg;
		self.state.edges[TOP] = self.heap.allocate(record)?;
		Ok(())
	}

	fn pop(&mut self, record: Record) {
		self.state.edges[TOP] = record.edges[0];
	}

	fn replace(&mut self, id: Id, mut record: Record, task: Task, arg: u8) {
		record.data[0] = task as u8;
		record.data[1] = arg;
		self.heap.write(id, record);
	}

	fn emit(
		&mut self,
		op: Op,
		argument: Id,
		value: Value,
	) -> Result<Id, MemoryError> {
		let mut instruction = Record::new(Kind::Instruction);
		instruction.edges[1] = argument;
		instruction.data[0] = op as u8;
		value.encode(&mut instruction);
		self.emit_instruction(instruction)
	}

	fn emit_instruction(
		&mut self,
		mut instruction: Record,
	) -> Result<Id, MemoryError> {
		instruction.edges[0] = Id::NONE;
		let id = self.heap.allocate(instruction)?;
		if self.state.edges[LAST] == Id::NONE {
			self.state.edges[FIRST] = id;
		} else {
			let mut previous = self.heap.read(self.state.edges[LAST]);
			previous.edges[0] = id;
			self.heap.write(self.state.edges[LAST], previous);
		}
		self.state.edges[LAST] = id;
		Ok(id)
	}

	fn append(&mut self, op: Op) -> Result<Id, MemoryError> {
		self.emit(op, Id::NONE, Value::Undefined)
	}

	fn patch(&mut self, branch: Id, target: Id) {
		let mut instruction = self.heap.read(branch);
		instruction.edges[1] = target;
		self.heap.write(branch, instruction);
	}

	fn disable(&mut self, slot: Id) {
		let mut instruction = self.heap.read(slot);
		instruction.data[0] = Op::Nop as u8;
		instruction.edges[1] = Id::NONE;
		self.heap.write(slot, instruction);
	}

	fn link_labelled_body(&mut self, parent: Id, target: Id) {
		let Some(mut parent) = self.heap.get(parent) else {
			return;
		};
		if parent.data[0] == Task::ForLexicalExit as u8
			&& let Some(outer) = self.heap.get(parent.edges[0])
		{
			parent = outer;
		}
		if parent.data[0] == Task::LabelBody as u8 {
			let entry = parent.edges[2];
			let mut label = self.heap.read(entry);
			label.edges[2] = target;
			self.heap.write(entry, label);
		}
	}

	fn emit_label_jump(
		&mut self,
		task: Record,
		target: Id,
	) -> Result<(), CompileError> {
		self.heap.require(1)?;
		self.statement_end()?;
		let operation = if task.data[1] == 0 {
			Op::BreakLoop
		} else {
			Op::ContinueLoop
		};
		self.emit(operation, target, Value::Undefined)?;
		self.pop(task);
		Ok(())
	}

	fn open_loop(
		&mut self,
		task: &mut Record,
		reserve: u32,
	) -> Result<(), MemoryError> {
		let clones = task.data[LOOP_CLONES] != 0;
		let tracks = self.tracks_completion();
		self.heap
			.require(2 + reserve + u32::from(clones) + u32::from(tracks))?;
		if tracks {
			self.emit_push_completion(true)?;
		}
		task.edges[3] = self.append(Op::EnterLoop)?;
		self.link_labelled_body(task.edges[0], task.edges[3]);
		if clones {
			self.append(Op::CloneLoopScope)?;
		}
		task.edges[2] = self.append(Op::Nop)?;
		self.state
			.set_word(LOOP_DEPTH, self.state.word(LOOP_DEPTH) + 1);
		Ok(())
	}

	fn set_continue_target(&mut self, enter: Id, target: Id) {
		let mut instruction = self.heap.read(enter);
		instruction.edges[2] = target;
		self.heap.write(enter, instruction);
	}

	fn close_loop(
		&mut self,
		task: Record,
		back: Id,
	) -> Result<(), MemoryError> {
		let tracks = self.tracks_completion();
		self.heap.require(3 + u32::from(tracks))?;
		self.emit(Op::Jump, back, Value::Undefined)?;
		let leave = self.append(Op::LeaveLoop)?;
		let end = self.append(Op::Nop)?;
		self.patch(task.edges[1], leave);
		self.patch(task.edges[3], end);
		if tracks {
			self.append(Op::MergeCompletion)?;
		}
		self.state
			.set_word(LOOP_DEPTH, self.state.word(LOOP_DEPTH) - 1);
		self.pop(task);
		Ok(())
	}

	fn iteration_separator(&self, token: Record) -> bool {
		token.data[0] == Token::In as u8
			|| token.data[0] == Token::Name as u8
				&& syntax::keyword(self.heap, token, b"of")
	}

	fn allows_await(&self) -> bool {
		self.state.data[PARAMETER_CONTEXT] == 0
			&& (self.state.data[ASYNC_CONTEXT] != 0
				|| self.mode() == Mode::Module
					&& self.state.word(FUNCTION_DEPTH) == 0)
	}

	fn async_generator(&self) -> bool {
		self.state.data[ASYNC_CONTEXT] != 0
			&& self.state.data[FUNCTION_CONTEXT] & GENERATOR_CONTEXT != 0
	}

	fn iteration_target(&self, first: Record) -> Option<(Id, bool)> {
		let binding = if matches!(
			Token::decode(first.data[0]),
			Some(Token::Let | Token::Const | Token::Var)
		) {
			first.edges[0]
		} else {
			self.state.edges[TOKEN]
		};
		let target = self.heap.read(binding);
		let following = match Token::decode(target.data[0]).unwrap() {
			Token::Name => self.heap.get(target.edges[0]),
			Token::LeftBrace | Token::LeftBracket => {
				syntax::after_delimiter(self.heap, target)
			}
			_ => None,
		}?;
		self.iteration_separator(following)
			.then_some((binding, following.data[0] == Token::In as u8))
	}

	fn expression_iteration_target(&self) -> Option<(Id, bool)> {
		let mut id = self.state.edges[TOKEN];
		let mut depth = 0u32;
		let mut started = false;
		let mut previous_dot = false;
		let mut target_prefix = true;
		while id != Id::NONE {
			let token = self.heap.read(id);
			let kind = Token::decode(token.data[0])?;
			if depth == 0 {
				if matches!(kind, Token::Semicolon | Token::End) {
					return None;
				}
				if started
					&& target_prefix
					&& !previous_dot
					&& (kind == Token::In
						|| kind == Token::Name
							&& syntax::keyword(self.heap, token, b"of"))
				{
					return Some((id, kind == Token::In));
				}
				if !previous_dot
					&& !matches!(
						kind,
						Token::Name
							| Token::PrivateName
							| Token::This
							| Token::New
							| Token::String
							| Token::Number
							| Token::BigInt
							| Token::True
							| Token::False
							| Token::Null
							| Token::Function
							| Token::Class
							| Token::Import
							| Token::TemplateLiteral
							| Token::TemplateHead
							| Token::TemplateMiddle
							| Token::TemplateTail
							| Token::RegExp
							| Token::Dot
							| Token::OptionalChain
							| Token::LeftParen
							| Token::LeftBracket
							| Token::LeftBrace
					)
					&& !(kind == Token::Reserved
						&& syntax::keyword(self.heap, token, b"super"))
				{
					target_prefix = false;
				}
			}
			match kind {
				Token::LeftParen | Token::LeftBracket | Token::LeftBrace => {
					depth += 1;
				}
				Token::RightParen | Token::RightBracket | Token::RightBrace => {
					depth = depth.saturating_sub(1);
				}
				_ => {}
			}
			if depth == 0 {
				started = true;
				previous_dot =
					matches!(kind, Token::Dot | Token::OptionalChain);
			}
			id = token.edges[0];
		}
		None
	}

	fn start_expression_iteration_header(
		&mut self,
		id: Id,
		mut task: Record,
		head: Id,
		enumeration: bool,
	) -> Result<(), MemoryError> {
		self.heap.require(1)?;
		task.data[FOR_PATTERN] = FOR_TARGET_EXPRESSION;
		task.data[FOR_IN] = u8::from(enumeration);
		task.edges[3] = head;
		self.replace(id, task, Task::IterationHead, FOR_ITERATION_EXISTING);
		Ok(())
	}

	fn start_iteration_header(
		&mut self,
		id: Id,
		mut task: Record,
		first: Record,
		binding: Id,
		enumeration: bool,
	) -> Result<(), CompileError> {
		let kind = match Token::decode(first.data[0]).unwrap() {
			Token::Let => FOR_ITERATION_LET,
			Token::Const => FOR_ITERATION_CONST,
			Token::Var => FOR_ITERATION_VAR,
			_ => FOR_ITERATION_EXISTING,
		};
		let name = self.heap.read(binding);
		let pattern = name.data[0] != Token::Name as u8;
		let existing = kind == FOR_ITERATION_EXISTING && !pattern;
		let tracks = self.tracks_completion();
		let reserve = if existing {
			0
		} else {
			1 + 2 * u32::from(pattern)
				+ 2 * u32::from(kind >= FOR_ITERATION_LET)
		};
		self.heap.require(reserve + u32::from(tracks))?;
		if tracks {
			self.emit_push_completion(true)?;
		}
		task.data[FOR_PATTERN] = u8::from(pattern);
		task.edges[3] = binding;
		if existing {
			if [b"arguments".as_slice(), b"eval"].iter().any(|name_text| {
				syntax::matches_text(self.heap, name, name_text)
			}) || !enumeration
				&& task.data[FOR_AWAIT] == 0
				&& syntax::keyword(self.heap, name, b"async")
			{
				return Err(CompileError::Syntax(name.word(4)));
			}
			self.consume(name);
		} else {
			if kind >= FOR_ITERATION_LET {
				task.edges[2] = self.enter_scope(&mut task)?;
			}
			if kind != FOR_ITERATION_EXISTING {
				self.consume(first);
			}
			let flags = if kind == FOR_ITERATION_CONST {
				lexical::CONSTANT
			} else {
				0
			};
			if pattern {
				task.edges[3] = self.append(Op::Jump)?;
				self.direct_binding_pattern(name, flags)?;
			} else {
				self.push(Task::DeclarationName, flags)?;
			}
			let child = self.state.edges[TOP];
			let mut declaration = self.heap.read(child);
			declaration.data[FOR_HEADER] = if pattern { 0 } else { 2 };
			declaration.data[BINDING_ASSIGNMENT] =
				u8::from(kind == FOR_ITERATION_EXISTING);
			declaration.data[VAR_STATEMENT] =
				u8::from(kind == FOR_ITERATION_VAR);
			self.heap.write(child, declaration);
		}
		task.data[FOR_IN] = u8::from(enumeration);
		self.replace(id, task, Task::IterationHead, kind);
		Ok(())
	}

	fn start_for_declaration(
		&mut self,
		id: Id,
		mut task: Record,
		token: Record,
	) -> Result<(), MemoryError> {
		let variable = token.data[0] == Token::Var as u8;
		self.heap.require(if variable { 1 } else { 4 })?;
		self.consume(token);
		let after = if variable {
			Task::ForDeclarationHeader
		} else {
			task.edges[2] = self.enter_scope(&mut task)?;
			self.push(
				Task::ForDeclarationHeader,
				u8::from(token.data[0] == Token::Let as u8),
			)?;
			Task::ForLexicalExit
		};
		let flags = if token.data[0] == Token::Const as u8 {
			lexical::CONSTANT
		} else {
			0
		};
		self.push(Task::DeclarationName, flags)?;
		let child = self.state.edges[TOP];
		let mut declaration = self.heap.read(child);
		declaration.data[FOR_HEADER] = 1;
		declaration.data[VAR_STATEMENT] = u8::from(variable);
		self.heap.write(child, declaration);
		task.edges[3] = Id::NONE;
		self.replace(id, task, after, 0);
		Ok(())
	}

	fn start_iteration_body(
		&mut self,
		id: Id,
		mut task: Record,
		kind: u8,
	) -> Result<(), CompileError> {
		self.expect(Token::RightParen)?;
		let lexical = kind >= FOR_ITERATION_LET;
		let expression = task.data[FOR_PATTERN] == FOR_TARGET_EXPRESSION;
		let pattern = task.data[FOR_PATTERN] == 1;
		let tracks = self.tracks_completion();
		self.heap.require(
			6 + 2 * u32::from(lexical)
				+ u32::from(lexical && pattern)
				+ u32::from(tracks),
		)?;
		let target = task.edges[4];
		let outer = task.edges[1];
		let name = task.edges[3];
		if lexical {
			self.emit(Op::CloseScope, task.edges[2], Value::Undefined)?;
			self.leave_scope(outer);
		}
		let start = self.append(Op::StartIteration)?;
		let mut iterator = self.heap.read(start);
		iterator.data[ENUMERATE_KEYS] = task.data[FOR_IN];
		iterator.data[ASYNC_ITERATION] = task.data[FOR_AWAIT];
		self.heap.write(start, iterator);
		let handler = self.append(Op::EnterLoop)?;
		self.link_labelled_body(task.edges[0], handler);
		let next = self.append(Op::NextIteration)?;
		self.set_continue_target(handler, next);
		if expression {
			let body_start = self.state.edges[TOKEN];
			task.edges[1] = next;
			task.edges[2] = handler;
			task.edges[3] = name;
			task.edges[4] = body_start;
			self.state
				.set_word(LOOP_DEPTH, self.state.word(LOOP_DEPTH) + 1);
			self.replace(id, task, Task::IterationTarget, kind);
			self.state.edges[TOKEN] = name;
			self.push_expression(0, true)?;
			return Ok(());
		}
		task.edges[2] = if lexical {
			let scope = self.enter_scope(&mut task)?;
			let mut open = self.heap.read(scope);
			open.edges[1] = if pattern {
				self.heap.read(task.edges[2]).edges[1]
			} else {
				target
			};
			self.heap.write(scope, open);
			scope
		} else {
			Id::NONE
		};
		if pattern {
			self.emit(Op::Jump, name, Value::Undefined)?;
			let body = self.append(Op::Nop)?;
			self.patch(target, body);
		} else if lexical {
			self.emit(Op::Initialize, target, Value::Undefined)?;
		} else {
			self.emit_name(Op::SetName, self.heap.read(name))?;
			self.append(Op::Drop)?;
		}
		task.edges[1] = next;
		task.edges[3] = handler;
		task.edges[4] = outer;
		self.state
			.set_word(LOOP_DEPTH, self.state.word(LOOP_DEPTH) + 1);
		if tracks {
			self.emit_push_completion(false)?;
		}
		self.push(Task::Statement, 2)?;
		self.replace(id, task, Task::IterationBody, kind);
		Ok(())
	}

	fn finish_iteration_target(
		&mut self,
		id: Id,
		mut task: Record,
	) -> Result<(), CompileError> {
		let terminal = self.state.edges[LAST];
		let reference = self.heap.read(terminal);
		let offset = self.token().word(4);
		let tracks = self.tracks_completion();
		self.heap.require(5 + u32::from(tracks))?;
		match Op::decode(reference.data[0]) {
			Some(Op::ResolveName) => {
				if Self::forbidden_assignment_name(self.heap, reference) {
					return Err(CompileError::Syntax(offset));
				}
				let mut setter = reference;
				setter.data[0] = Op::SetName as u8;
				setter.data[OPTIONAL_NAME] = 0;
				self.heap.write(terminal, setter);
			}
			Some(Op::GetProperty) => {
				self.disable(terminal);
				let rotate = self.append(Op::RotateBindingInputs)?;
				let mut instruction = self.heap.read(rotate);
				instruction.data[BINDING_TARGET_SLOTS] = 1;
				instruction.data[BINDING_SOURCE_SLOTS] = 1;
				self.heap.write(rotate, instruction);
				let mut setter = reference;
				setter.data[0] = Op::SetProperty as u8;
				setter.edges[0] = Id::NONE;
				self.emit_instruction(setter)?;
			}
			Some(Op::GetIndex) => {
				self.disable(terminal);
				let rotate = self.append(Op::RotateBindingInputs)?;
				let mut instruction = self.heap.read(rotate);
				instruction.data[BINDING_TARGET_SLOTS] = 2;
				instruction.data[BINDING_SOURCE_SLOTS] = 1;
				self.heap.write(rotate, instruction);
				let mut setter = Record::new(Kind::Instruction);
				setter.data[0] = Op::SetIndex as u8;
				self.emit_instruction(setter)?;
			}
			_ => return Err(CompileError::Syntax(offset)),
		}
		self.append(Op::Drop)?;
		let next = task.edges[1];
		let handler = task.edges[2];
		let body_start = task.edges[4];
		self.state.edges[TOKEN] = body_start;
		task.edges[1] = next;
		task.edges[2] = Id::NONE;
		task.edges[3] = handler;
		task.edges[4] = Id::NONE;
		if tracks {
			self.emit_push_completion(false)?;
		}
		self.push(Task::Statement, 2)?;
		self.replace(id, task, Task::IterationBody, FOR_ITERATION_EXISTING);
		Ok(())
	}

	fn finish_iteration(&mut self, task: Record) -> Result<(), MemoryError> {
		let scope = task.edges[2];
		let tracks = self.tracks_completion();
		self.heap.require(
			3 + u32::from(scope != Id::NONE) + 2 * u32::from(tracks),
		)?;
		if scope != Id::NONE {
			self.emit(Op::CloseScope, scope, Value::Undefined)?;
			self.leave_scope(task.edges[4]);
		}
		if tracks {
			self.append(Op::MergeCompletion)?;
		}
		self.emit(Op::Jump, task.edges[1], Value::Undefined)?;
		let leave = self.append(Op::LeaveLoop)?;
		let drop = self.append(Op::Drop)?;
		self.patch(task.edges[1], leave);
		self.patch(task.edges[3], drop);
		if tracks {
			self.append(Op::MergeCompletion)?;
		}
		self.state
			.set_word(LOOP_DEPTH, self.state.word(LOOP_DEPTH) - 1);
		self.pop(task);
		Ok(())
	}

	fn start_finally(
		&mut self,
		id: Id,
		task: Record,
	) -> Result<(), CompileError> {
		self.expect(Token::Finally)?;
		let token = self.token();
		if token.data[0] != Token::LeftBrace as u8 {
			return Err(CompileError::Syntax(token.word(4)));
		}
		let tracks = self.tracks_completion();
		self.heap.require(3 + u32::from(tracks))?;
		let normal = self.append(Op::BeginFinally)?;
		let body = self.append(Op::Nop)?;
		self.patch(task.edges[3], body);
		if task.edges[2] != Id::NONE {
			self.patch(task.edges[2], normal);
		} else {
			self.disable(task.edges[1]);
		}
		if tracks {
			self.emit_push_completion(false)?;
		}
		self.state
			.set_word(FINALLY_DEPTH, self.state.word(FINALLY_DEPTH) + 1);
		self.push(Task::Statement, 2)?;
		self.replace(id, task, Task::FinallyBody, 0);
		Ok(())
	}

	fn records_eval_value(&self) -> bool {
		self.mode() == Mode::Eval && self.state.word(FUNCTION_DEPTH) == 0
	}

	fn tracks_completion(&self) -> bool {
		self.records_eval_value()
	}

	fn emit_push_completion(
		&mut self,
		undefined: bool,
	) -> Result<(), MemoryError> {
		let id = self.append(Op::PushCompletion)?;
		let mut instruction = self.heap.read(id);
		instruction.data[1] = u8::from(undefined);
		self.heap.write(id, instruction);
		Ok(())
	}

	fn scope_context(&self) -> Record {
		self.heap.read(self.state.edges[CONTEXT])
	}

	fn mode(&self) -> Mode {
		Mode::decode(self.scope_context().data[0]).unwrap()
	}

	fn current_scope(&self) -> Id {
		self.scope_context().edges[SCOPE]
	}

	fn set_scope(&mut self, scope: Id) {
		let mut context = self.scope_context();
		context.edges[SCOPE] = scope;
		self.heap.write(self.state.edges[CONTEXT], context);
	}

	fn enter_scope(&mut self, task: &mut Record) -> Result<Id, MemoryError> {
		self.heap.require(2)?;
		let previous = self.current_scope();
		let mut metadata = Record::new(Kind::CompilerScope);
		metadata.edges[OUTER_SCOPE] = previous;
		let metadata = self.heap.allocate(metadata)?;
		let entry = self.append(Op::OpenScope)?;
		let mut scope = self.heap.read(entry);
		scope.edges[BLOCK_METADATA] = metadata;
		self.heap.write(entry, scope);
		task.edges[1] = previous;
		self.set_scope(entry);
		Ok(entry)
	}

	fn leave_scope(&mut self, outer: Id) {
		let id = self.current_scope();
		let mut scope = self.heap.read(id);
		scope.edges[BLOCK_METADATA] = Id::NONE;
		self.heap.write(id, scope);
		self.set_scope(outer);
	}

	fn begin_function(
		&mut self,
		task: &mut Record,
		arrow: bool,
	) -> Result<(), MemoryError> {
		self.heap.require(2 + 2 * u32::from(!arrow))?;
		let jump = self.append(Op::Jump)?;
		task.edges[3] = self.current_scope();
		task.edges[2] = self.append(Op::OpenScope)?;
		if !arrow {
			let mut scope = self.heap.read(task.edges[2]);
			scope.edges[1] = lexical::arguments_declaration(self.heap)?;
			scope.data[GENERATOR_ENTRY] = task.data[FUNCTION_GENERATOR];
			self.heap.write(task.edges[2], scope);
		}
		self.set_scope(task.edges[2]);
		task.edges[1] = jump;
		task.data[3] = 0;
		task.set_word(8, 0);
		task.set_word(ENCLOSING_LOOPS, self.state.word(LOOP_DEPTH));
		self.state.set_word(LOOP_DEPTH, 0);
		task.set_word(ENCLOSING_SWITCHES, self.state.word(SWITCH_DEPTH));
		self.state.set_word(SWITCH_DEPTH, 0);
		task.data[ENCLOSING_NO_RETURN] = self.state.data[NO_RETURN];
		self.state.data[NO_RETURN] = 0;
		task.data[ENCLOSING_ASYNC] = self.state.data[ASYNC_CONTEXT];
		self.state.data[ASYNC_CONTEXT] = task.data[FUNCTION_ASYNC];
		task.data[ENCLOSING_FUNCTION_CONTEXT] =
			self.state.data[FUNCTION_CONTEXT];
		self.state.data[FUNCTION_CONTEXT] &= !GENERATOR_CONTEXT;
		if !arrow {
			self.state.data[FUNCTION_CONTEXT] = HAS_NEW_TARGET;
			if task.data[FUNCTION_METHOD] != 0 {
				self.state.data[FUNCTION_CONTEXT] |= HAS_SUPER_PROPERTY;
			}
			if task.data[FUNCTION_SUPER_CALL] != 0 {
				self.state.data[FUNCTION_CONTEXT] |= HAS_SUPER_CALL;
			}
			if task.data[FUNCTION_GENERATOR] != 0 {
				self.state.data[FUNCTION_CONTEXT] |= GENERATOR_CONTEXT;
			}
		}
		task.data[ENCLOSING_PARAMETER_CONTEXT] =
			self.state.data[PARAMETER_CONTEXT];
		self.state.data[PARAMETER_CONTEXT] = 1;
		Ok(())
	}

	fn infer_name(&mut self, name: Name) -> Result<bool, MemoryError> {
		let terminal = self.state.edges[LAST];
		let instruction = self.heap.read(terminal);
		let target = match Op::decode(instruction.data[0]).unwrap() {
			Op::PushFunction
				if instruction.edges[2] == Id::NONE
					&& instruction.data[METHOD] == 0 =>
			{
				terminal
			}
			Op::CloseScope => instruction.edges[2],
			_ => Id::NONE,
		};
		if self
			.heap
			.get(target)
			.is_some_and(|entry| entry.edges[3] == Id::NONE)
		{
			self.schedule_function_name(target, name, b"")?;
			Ok(true)
		} else {
			Ok(false)
		}
	}

	fn schedule_function_name(
		&mut self,
		function: Id,
		name: Name,
		prefix: &[u8],
	) -> Result<(), MemoryError> {
		self.heap.require(3 + u32::from(!prefix.is_empty()))?;
		let mut task = Record::new(Kind::Task);
		task.edges[1] = function;
		let builder = text::copy_name(self.heap, name)?;
		if !prefix.is_empty() {
			text::write_ascii(self.heap, builder, prefix)?;
		}
		task.edges[2] = builder;
		self.push_task(task, Task::InferFunctionName, 0)
	}

	fn infer_declaration_name(
		&mut self,
		declaration: Id,
	) -> Result<bool, MemoryError> {
		self.infer_name(Name::from_declaration(self.heap.read(declaration)))
	}

	fn begin_class(
		&mut self,
		id: Id,
		mut task: Record,
		arg: u8,
		name: Option<crate::linking::Name>,
	) -> Result<(), CompileError> {
		let token = self.token();
		let derived = token.data[0] == Token::Reserved as u8
			&& syntax::keyword(self.heap, token, b"extends");
		if !derived {
			self.expect(Token::LeftBrace)?;
		}
		let inferred_name = if task.data[CLASS_DECLARATION] != 0
			&& task.data[DEFAULT_EXPORT] != 0
		{
			Some(Name::from_declaration(self.heap.read(task.edges[1])))
		} else {
			name
		};
		self.heap.require(
			7 + u32::from(name.is_some())
				+ 3 * u32::from(inferred_name.is_some())
				+ u32::from(derived),
		)?;
		let mut exit = Record::new(Kind::Instruction);
		exit.data[0] = Op::ReturnUndefined as u8;
		let exit = self.heap.allocate(exit)?;
		let body = if derived {
			let mut bind = Record::new(Kind::Instruction);
			bind.data[0] = Op::BindSuperReceiver as u8;
			bind.edges[0] = exit;
			let mut construct = Record::new(Kind::Instruction);
			construct.data[0] = Op::Construct as u8;
			construct.data[SUPER_CALL] = 1;
			construct.data[FORWARD_SUPER_ARGUMENTS] = 1;
			construct.edges[0] = self.heap.allocate(bind)?;
			let mut read = Record::new(Kind::Instruction);
			read.data[0] = Op::ReadSuperConstructor as u8;
			read.edges[0] = self.heap.allocate(construct)?;
			self.heap.allocate(read)?
		} else {
			exit
		};
		let mut entry = Record::new(Kind::Instruction);
		entry.data[0] = Op::OpenScope as u8;
		entry.edges[0] = body;
		let entry = self.heap.allocate(entry)?;
		task.edges[2] = self.current_scope();
		let scope = self.append(Op::OpenScope)?;
		self.set_scope(scope);
		let creation = self.emit(Op::CreateClass, entry, Value::Undefined)?;
		task.edges[4] = creation;
		if let Some(name) = name {
			let mut declaration = Record::new(Kind::Declaration);
			declaration.data[0] = lexical::CONSTANT;
			declaration.data[1] = name.offset;
			declaration.edges[1] = name.cursor;
			declaration.set_word(4, name.length);
			let declaration = self.heap.allocate(declaration)?;
			let mut open = self.heap.read(scope);
			open.edges[1] = declaration;
			self.heap.write(scope, open);
			task.edges[4] = declaration;
		}
		task.data[CLASS_HAS_CONSTRUCTOR] = 0;
		task.data[CLASS_HAS_STATIC_ELEMENTS] = 0;
		task.data[CLASS_DERIVED] = u8::from(derived);
		if derived {
			self.consume(token);
			let base = self.token();
			if matches!(
				Token::decode(base.data[0]),
				Some(
					Token::Await
						| Token::Not
						| Token::BitNot
						| Token::Plus
						| Token::Minus
						| Token::TypeOf
						| Token::Void
						| Token::Delete
						| Token::Increment
						| Token::Decrement
				)
			) {
				return Err(CompileError::Syntax(base.word(4)));
			}
			self.push(Task::Expression, CONSTRUCTOR_HEAD - 1)?;
			self.replace(id, task, Task::ClassHeritage, arg);
		} else {
			self.enter_private_scope()?;
			self.replace(id, task, Task::ClassBody, arg);
		}
		if let Some(name) = inferred_name {
			self.schedule_function_name(creation, name, b"")?;
		}
		Ok(())
	}

	fn class_method(
		&mut self,
		id: Id,
		mut task: Record,
		arg: u8,
		token: Record,
	) -> Result<(), CompileError> {
		let next = self.heap.read(token.edges[0]);
		let static_method = syntax::keyword(self.heap, token, b"static")
			&& !matches!(
				Token::decode(next.data[0]),
				Some(
					Token::LeftParen
						| Token::Assign
						| Token::Semicolon
						| Token::RightBrace
				)
			);
		let name_id = if static_method {
			token.edges[0]
		} else {
			self.state.edges[TOKEN]
		};
		let mut name = self.heap.read(name_id);
		let asynchronous = self.async_method_prefix(name);
		let name_id = if asynchronous { name.edges[0] } else { name_id };
		if asynchronous {
			name = self.heap.read(name_id);
		}
		let generator = name.data[0] == Token::Multiply as u8;
		let accessor = if generator || asynchronous {
			0
		} else {
			self.accessor_prefix(name)
		};
		let name_id = if generator || accessor != 0 {
			name.edges[0]
		} else {
			name_id
		};
		if generator || accessor != 0 {
			name = self.heap.read(name_id);
		}
		let symbol = Token::decode(name.data[0]).unwrap();
		task.data[CLASS_STATIC] = u8::from(static_method);
		task.data[CLASS_METHOD_ASYNC] = u8::from(asynchronous);
		task.data[CLASS_GENERATOR] = u8::from(generator);
		task.data[ACCESSOR_METHOD] = accessor;
		task.data[CLASS_CONSTRUCTOR_METHOD] = 0;
		task.data[CLASS_STACK_KEY] = 1;
		self.consume(name);
		match symbol {
			Token::PrivateName => {
				let method = self.token().data[0] == Token::LeftParen as u8;
				if !method && (asynchronous || accessor != 0 || generator) {
					return Err(CompileError::Syntax(name.word(4)));
				}
				self.heap.require(3 + u32::from(method))?;
				self.declare_private_name(name_id, accessor, static_method)?;
				task.edges[3] = name_id;
				self.finish_class_name(id, task, arg)?;
			}
			Token::LeftBracket => {
				self.push(Task::Expression, 0)?;
				self.replace(id, task, Task::ClassComputed, arg);
			}
			Token::String => {
				task.edges[3] = text::literal(self.heap, name)?;
				task.set_word(8, name.word(4));
				self.replace(id, task, Task::ClassString, arg);
			}
			Token::Number => {
				self.heap.require(3)?;
				let number = Value::Number(f64::from_bits(name.number(16)));
				self.emit(Op::Push, Id::NONE, number)?;
				self.append(Op::ToPropertyKey)?;
				self.finish_class_name(id, task, arg)?;
			}
			symbol if symbol.identifier_name() => {
				self.class_literal_name(
					&mut task,
					crate::linking::Name::from_token(name),
					name.word(4),
				)?;
				task.data[CLASS_STACK_KEY] = 0;
				if task.data[CLASS_CONSTRUCTOR_METHOD] == 0 {
					task.edges[3] = name_id;
				}
				self.finish_class_name(id, task, arg)?;
			}
			_ => return Err(CompileError::Syntax(name.word(4))),
		}
		Ok(())
	}

	fn finish_class_name(
		&mut self,
		id: Id,
		task: Record,
		arg: u8,
	) -> Result<(), CompileError> {
		let token = self.token();
		if token.data[0] == Token::LeftParen as u8 {
			self.start_class_method(id, task, arg)?;
		} else if task.data[CLASS_METHOD_ASYNC] == 0
			&& task.data[ACCESSOR_METHOD] == 0
			&& task.data[CLASS_GENERATOR] == 0
		{
			self.replace(id, task, Task::ClassFieldStart, arg);
		} else {
			return Err(CompileError::Syntax(token.word(4)));
		}
		Ok(())
	}

	fn class_literal_name(
		&self,
		task: &mut Record,
		name: crate::linking::Name,
		offset: u32,
	) -> Result<(), CompileError> {
		let matches = |expected: &[u8]| {
			syntax::span_matches(
				self.heap,
				name.cursor,
				name.offset,
				name.length,
				expected,
			)
		};
		if self.token().data[0] != Token::LeftParen as u8
			&& matches(b"constructor")
		{
			return Err(CompileError::Syntax(offset));
		}
		if task.data[CLASS_STATIC] != 0 {
			if matches(b"prototype") {
				return Err(CompileError::Syntax(offset));
			}
		} else if matches(b"constructor") {
			if task.data[CLASS_METHOD_ASYNC] != 0
				|| task.data[CLASS_HAS_CONSTRUCTOR] != 0
				|| task.data[ACCESSOR_METHOD] != 0
				|| task.data[CLASS_GENERATOR] != 0
			{
				return Err(CompileError::Syntax(offset));
			}
			task.data[CLASS_HAS_CONSTRUCTOR] = 1;
			task.data[CLASS_CONSTRUCTOR_METHOD] = 1;
			task.data[CLASS_STACK_KEY] = 0;
		}
		Ok(())
	}

	fn check_initializer_reference(
		&self,
		token: Record,
	) -> Result<(), CompileError> {
		if self.state.data[FUNCTION_CONTEXT] & IN_CLASS_INITIALIZER != 0
			&& syntax::matches_text(self.heap, token, b"arguments")
		{
			return Err(CompileError::Syntax(token.word(4)));
		}
		Ok(())
	}

	fn begin_class_initializer(
		&mut self,
		parent: Id,
		block: bool,
	) -> Result<(), MemoryError> {
		self.heap.require(4)?;
		self.consume(self.token());
		let mut initializer = Record::new(Kind::Task);
		initializer.data[0] = Task::ClassInitializer as u8;
		initializer.data[CLASS_INITIALIZER_BLOCK] = u8::from(block);
		if !block {
			let name = self.heap.read(parent).edges[3];
			if self.heap.get(name).is_some_and(|token| {
				token.kind == Kind::Token
					&& matches!(
						Token::decode(token.data[0]),
						Some(Token::Name | Token::PrivateName)
					)
			}) {
				initializer.edges[4] = name;
			}
		}
		initializer.edges[0] = parent;
		initializer.edges[1] = self.append(Op::Jump)?;
		initializer.edges[2] = self.append(Op::OpenScope)?;
		let outer = self.current_scope();
		initializer.edges[3] = outer;
		self.set_scope(initializer.edges[2]);
		initializer.data[ENCLOSING_ASYNC] = self.state.data[ASYNC_CONTEXT];
		initializer.data[ENCLOSING_PARAMETER_CONTEXT] =
			self.state.data[PARAMETER_CONTEXT];
		initializer.data[ENCLOSING_FUNCTION_CONTEXT] =
			self.state.data[FUNCTION_CONTEXT];
		initializer.data[ENCLOSING_NO_RETURN] = self.state.data[NO_RETURN];
		initializer.set_word(ENCLOSING_LOOPS, self.state.word(LOOP_DEPTH));
		initializer.set_word(ENCLOSING_SWITCHES, self.state.word(SWITCH_DEPTH));
		self.state.data[ASYNC_CONTEXT] = 0;
		self.state.data[PARAMETER_CONTEXT] = 0;
		self.state.data[NO_RETURN] = u8::from(block);
		self.state.set_word(LOOP_DEPTH, 0);
		self.state.set_word(SWITCH_DEPTH, 0);
		self.state.data[FUNCTION_CONTEXT] =
			HAS_NEW_TARGET | HAS_SUPER_PROPERTY | IN_CLASS_INITIALIZER;
		self.next_function_depth(true);
		self.state.edges[TOP] = self.heap.allocate(initializer)?;
		if block {
			self.push(Task::Statements, FUNCTION_BODY)?;
			let body = self.state.edges[TOP];
			let mut record = self.heap.read(body);
			record.edges[1] = outer;
			self.heap.write(body, record);
		} else {
			self.push(Task::Expression, 0)?;
		}
		Ok(())
	}

	fn start_class_method(
		&mut self,
		id: Id,
		task: Record,
		arg: u8,
	) -> Result<(), MemoryError> {
		self.start_method(
			task.data[CLASS_METHOD_ASYNC],
			task.data[ACCESSOR_METHOD],
			task.data[CLASS_GENERATOR],
		)?;
		if task.data[CLASS_DERIVED] != 0
			&& task.data[CLASS_CONSTRUCTOR_METHOD] != 0
		{
			let child = self.state.edges[TOP];
			let mut function = self.heap.read(child);
			function.data[FUNCTION_SUPER_CALL] = 1;
			self.heap.write(child, function);
		}
		self.replace(id, task, Task::ClassMethod, arg);
		Ok(())
	}

	fn start_method(
		&mut self,
		asynchronous: u8,
		accessor: u8,
		generator: u8,
	) -> Result<(), MemoryError> {
		self.push(Task::FunctionStart, 0)?;
		let id = self.state.edges[TOP];
		let mut function = self.heap.read(id);
		function.data[FUNCTION_ASYNC] = asynchronous;
		function.data[FUNCTION_METHOD] = 1;
		function.data[FUNCTION_GENERATOR] = generator;
		function.data[ACCESSOR_METHOD] = accessor;
		self.heap.write(id, function);
		Ok(())
	}

	fn start_assignment(
		&mut self,
		id: Id,
		mut task: Record,
		target: Task,
		operator: Record,
		name: Option<Record>,
	) -> Result<(), MemoryError> {
		let assignment =
			assignment(Token::decode(operator.data[0]).unwrap()).unwrap();
		let compound = !matches!(assignment, Assignment::Plain);
		self.heap.require(assignment.start_slots(target))?;
		if compound {
			match target {
				Task::Assignment => {
					self.emit_name(Op::ResolveName, name.unwrap())?
				}
				Task::PropertyAssignment => {
					self.append(Op::Duplicate)?;
					self.emit_name(Op::GetProperty, name.unwrap())?;
				}
				Task::IndexAssignment => {
					self.append(Op::DuplicatePair)?;
					self.append(Op::GetIndex)?;
				}
				_ => unreachable!(),
			}
		}
		if let Assignment::Logical(kind) = assignment {
			let gate = self.append(Op::LogicalGate)?;
			let mut instruction = self.heap.read(gate);
			instruction.data[1] = kind;
			instruction.data[2] = match target {
				Task::Assignment => 0,
				Task::PropertyAssignment => 1,
				Task::IndexAssignment => 2,
				_ => unreachable!(),
			};
			self.heap.write(gate, instruction);
			task.edges[1] = gate;
		}
		task.data[2] = operator.data[0];
		self.push_expression(0, task.data[EXPRESSION_NO_IN] != 0)?;
		self.consume(operator);
		self.replace(id, task, target, 0);
		Ok(())
	}

	fn grouped_assignment(
		&mut self,
		id: Id,
		mut task: Record,
		operator: Record,
		assignment: Assignment,
	) -> Result<(), CompileError> {
		let terminal = self.state.edges[LAST];
		let reference = self.heap.read(terminal);
		let target = match Op::decode(reference.data[0]) {
			Some(Op::ResolveName) => Task::Assignment,
			Some(Op::GetProperty) => Task::PropertyAssignment,
			Some(Op::GetIndex) => Task::IndexAssignment,
			_ => return Err(CompileError::Syntax(operator.word(4))),
		};
		let named = target != Task::IndexAssignment;
		self.heap
			.require(assignment.start_slots(target) + u32::from(named))?;
		let name = if named {
			let name = crate::linking::Name::from_instruction(reference);
			let mut token = Record::new(Kind::Token);
			token.data[0] = Token::Name as u8;
			token.data[2] = name.offset;
			token.edges[1] = name.cursor;
			token.set_word(4, reference.word(24));
			token.set_word(8, name.length);
			if target == Task::Assignment
				&& (syntax::matches_text(self.heap, token, b"eval")
					|| syntax::matches_text(self.heap, token, b"arguments"))
			{
				return Err(CompileError::Syntax(token.word(4)));
			}
			task.edges[3] = self.heap.allocate(token)?;
			Some(token)
		} else {
			None
		};
		self.start_assignment(id, task, target, operator, name)?;
		self.disable(terminal);
		Ok(())
	}

	fn finish_assignment(
		&mut self,
		task: Record,
		target: Task,
	) -> Result<(), MemoryError> {
		let assignment =
			assignment(Token::decode(task.data[2]).unwrap()).unwrap();
		if target == Task::Assignment
			&& matches!(assignment, Assignment::Plain | Assignment::Logical(_))
			&& self
				.infer_name(Name::from_token(self.heap.read(task.edges[3])))?
		{
			return Ok(());
		}
		self.heap
			.require(1 + u32::from(!matches!(assignment, Assignment::Plain)))?;
		if let Assignment::Binary(op) = assignment {
			self.append(op)?;
		}
		match target {
			Task::Assignment => {
				self.emit_name(Op::SetName, self.heap.read(task.edges[3]))?
			}
			Task::PropertyAssignment => {
				self.emit_name(Op::SetProperty, self.heap.read(task.edges[3]))?
			}
			Task::IndexAssignment => {
				self.append(Op::SetIndex)?;
			}
			_ => unreachable!(),
		}
		if let Assignment::Logical(_) = assignment {
			let end = self.append(Op::GetValue)?;
			self.patch(task.edges[1], end);
		}
		self.pop(task);
		Ok(())
	}

	fn async_function_after(&self, token: Record) -> Option<Record> {
		if !syntax::keyword(self.heap, token, b"async") {
			return None;
		}
		let next = self.heap.read(token.edges[0]);
		(next.data[0] == Token::Function as u8 && next.data[1] == 0)
			.then_some(next)
	}

	fn function_declaration_flags(&self, block: u8) -> u8 {
		lexical::HOISTED_FUNCTION
			| if block == FUNCTION_BODY
				|| block == 0 && self.mode() != Mode::Module
			{
				lexical::FUNCTION_VAR
			} else {
				0
			}
	}

	fn advance_parameter(&mut self, task: &mut Record, default: bool) {
		let index = task.word(8);
		let rest = task.data[3] == REST_NAME;
		let entry = self.current_scope();
		let mut scope = self.heap.read(entry);
		// Only the leading parameters without defaults contribute to `length`.
		if !rest && !default && scope.word(FUNCTION_LENGTH) == index {
			scope.set_word(FUNCTION_LENGTH, index + 1);
			self.heap.write(entry, scope);
		}
		task.set_word(8, index + 1);
		task.data[3] = if rest { REST_END } else { PARAMETER_SEPARATOR };
	}

	fn add_parameter(
		&mut self,
		task: &mut Record,
		token: Record,
	) -> Result<(), CompileError> {
		self.heap.require(2)?;
		self.push(Task::DeclarationName, lexical::PARAMETER)?;
		let parameter = self.state.edges[TOP];
		let mut declaration = self.heap.read(parameter);
		let index = task.word(8);
		let rest = task.data[3] == REST_NAME;
		declaration.set_word(8, index);
		declaration.data[lexical::REST_PARAMETER] = u8::from(rest);
		self.declare_name(parameter, declaration, token, lexical::PARAMETER)?;
		self.advance_parameter(
			task,
			self.token().data[0] == Token::Assign as u8,
		);
		Ok(())
	}

	fn declare_import_local(
		&mut self,
		import: Id,
		remote: Id,
		local: Record,
	) -> Result<(), CompileError> {
		self.heap.require(2)?;
		let flags = lexical::CONSTANT | lexical::IMPORTED;
		self.push(Task::DeclarationName, flags)?;
		let id = self.state.edges[TOP];
		let mut declaration = self.heap.read(id);
		declaration.edges[3] = remote;
		declaration.edges[4] = import;
		self.declare_name(id, declaration, local, flags)
	}

	fn start_quoted_module_name(
		&mut self,
		action: u8,
		token: Record,
	) -> Result<(), MemoryError> {
		self.heap.require(3)?;
		let builder = text::literal(self.heap, token)?;
		self.push(Task::QuotedModuleName, action)?;
		let id = self.state.edges[TOP];
		let mut task = self.heap.read(id);
		task.edges[1] = self.state.edges[TOKEN];
		task.edges[2] = builder;
		self.heap.write(id, task);
		self.consume(token);
		Ok(())
	}

	fn quoted_module_name(
		&mut self,
		id: Id,
		mut task: Record,
		action: u8,
	) -> Result<(), CompileError> {
		let token = self.heap.read(task.edges[1]);
		if task.data[MODULE_NAME_SCANNING] == 0 {
			if let Some(text) =
				self.decode_text_step(task.edges[2], token.word(4))?
			{
				let string = self.heap.read(text);
				task.data[MODULE_NAME_SCANNING] = 1;
				task.edges[2] = text;
				task.edges[3] = string.edges[0];
				task.set_word(8, string.word(0));
				self.heap.write(id, task);
			}
			return Ok(());
		}
		if task.word(8) != 0 {
			// Module export names require well-formed UTF-16.
			let (unit, next, offset) = text::read_unit(
				self.heap,
				task.edges[3],
				task.data[MODULE_NAME_OFFSET],
			);
			let low = (0xdc00..=0xdfff).contains(&unit);
			if low != (task.data[MODULE_NAME_HIGH_SURROGATE] != 0) {
				return Err(CompileError::Syntax(token.word(4)));
			}
			task.data[MODULE_NAME_HIGH_SURROGATE] =
				u8::from((0xd800..=0xdbff).contains(&unit));
			task.edges[3] = next;
			task.data[MODULE_NAME_OFFSET] = offset;
			task.set_word(8, task.word(8) - 1);
			self.heap.write(id, task);
			return Ok(());
		}
		if task.data[MODULE_NAME_HIGH_SURROGATE] != 0 {
			return Err(CompileError::Syntax(token.word(4)));
		}
		self.heap
			.require(1 + u32::from(action >= QUOTED_EXPORT_NAME))?;
		let text = self.heap.read(task.edges[2]);
		let mut decoded = Record::new(Kind::Token);
		decoded.data[0] = Token::QuotedModuleName as u8;
		decoded.edges[1] = text.edges[0];
		if decoded.edges[1] == Id::NONE {
			// An empty named import still has a source cursor.
			decoded.edges[1] = token.edges[1];
			decoded.data[2] = token.data[2];
		}
		decoded.set_word(4, token.word(4));
		decoded.set_word(8, text.word(4));
		let name = self.heap.allocate(decoded)?;
		let parent_id = task.edges[0];
		let mut parent = self.heap.read(parent_id);
		match action {
			QUOTED_IMPORT_NAME => {
				parent.edges[3] = name;
				self.replace(parent_id, parent, Task::ImportList, 1);
			}
			QUOTED_EXPORT_SOURCE => {
				parent.edges[3] = name;
				self.replace(parent_id, parent, Task::ExportList, 1);
			}
			QUOTED_EXPORT_NAME => {
				self.queue_export(&mut parent, name)?;
				self.replace(parent_id, parent, Task::ExportList, 3);
			}
			QUOTED_EXPORT_NAMESPACE => {
				self.export_namespace_alias(parent_id, parent, name)?;
			}
			_ => unreachable!(),
		}
		self.pop(task);
		Ok(())
	}

	fn export_namespace_alias(
		&mut self,
		id: Id,
		mut task: Record,
		name: Id,
	) -> Result<(), MemoryError> {
		task.edges[3] = name;
		self.queue_export(&mut task, name)?;
		let id_alias = task.edges[2];
		let mut alias = self.heap.read(id_alias);
		alias.data[0] = 1;
		self.heap.write(id_alias, alias);
		self.replace(id, task, Task::ExportFinish, 1);
		Ok(())
	}

	fn import_clause(
		&mut self,
		id: Id,
		task: Record,
	) -> Result<(), CompileError> {
		let token = self.token();
		let instruction = match Token::decode(token.data[0]).unwrap() {
			Token::LeftBrace => Task::ImportList,
			Token::Multiply => Task::ImportNamespace,
			_ => return Err(CompileError::Syntax(token.word(4))),
		};
		self.consume(token);
		self.replace(id, task, instruction, 0);
		Ok(())
	}

	fn start_import_specifier(
		&mut self,
		id: Id,
		mut task: Record,
	) -> Result<(), CompileError> {
		let token = self.token();
		self.expect(Token::String)?;
		task.edges[4] = crate::text::literal(self.heap, token)?;
		task.set_word(4, token.word(4));
		self.replace(id, task, Task::ImportSpecifier, 0);
		Ok(())
	}

	fn finish_import(
		&mut self,
		task: Record,
		payload: Id,
	) -> Result<(), CompileError> {
		self.module_terminator()?;
		module::finish_import(self.heap, task.edges[2], payload, task.word(4));
		self.pop(task);
		Ok(())
	}

	fn finish_dynamic_import(
		&mut self,
		id: Id,
		task: Record,
		arg: u8,
		options: bool,
	) -> Result<(), CompileError> {
		self.expect(Token::RightParen)?;
		let call = self.append(Op::DynamicImport)?;
		let mut instruction = self.heap.read(call);
		instruction.data[IMPORT_OPTIONS] = u8::from(options);
		instruction.edges[2] = self.scope_context().edges[OWNER];
		instruction.set_word(24, task.word(4));
		self.heap.write(call, instruction);
		self.replace(id, task, Task::Infix, arg);
		Ok(())
	}

	fn decode_text_step(
		&mut self,
		builder: Id,
		offset: u32,
	) -> Result<Option<Id>, CompileError> {
		match text::step(self.heap, builder)? {
			text::Build::Running => Ok(None),
			text::Build::Invalid => Err(CompileError::Syntax(offset)),
			text::Build::Done(value) => Ok(Some(value)),
		}
	}

	fn start_template_segment(
		&mut self,
		id: Id,
		mut task: Record,
		arg: u8,
		token: Record,
		continued: bool,
	) -> Result<(), MemoryError> {
		let kind = Token::decode(token.data[0]).unwrap();
		task.edges[4] = text::template_segment(
			self.heap,
			token,
			kind.template_substitution(),
			false,
		)?;
		task.data[2] = kind as u8;
		task.data[3] = u8::from(continued);
		task.set_word(4, token.word(4));
		self.consume(token);
		self.replace(id, task, Task::TemplateSegment, arg);
		Ok(())
	}

	fn start_tagged_segment(
		&mut self,
		id: Id,
		mut task: Record,
		arg: u8,
		token: Record,
	) -> Result<(), MemoryError> {
		let kind = Token::decode(token.data[0]).unwrap();
		task.edges[4] = text::template_segment(
			self.heap,
			token,
			kind.template_substitution(),
			false,
		)?;
		task.edges[3] = self.state.edges[TOKEN];
		task.data[2] = kind as u8;
		self.consume(token);
		self.replace(id, task, Task::TaggedTemplateCooked, arg);
		Ok(())
	}

	fn object_property_value(
		&mut self,
		task: &mut Record,
	) -> Result<(), CompileError> {
		let token = self.token();
		let asynchronous = task.data[ASYNC_METHOD];
		let accessor = task.data[ACCESSOR_METHOD];
		let generator = task.data[OBJECT_GENERATOR];
		if token.data[0] == Token::LeftParen as u8 {
			task.data[OBJECT_PROTO_STATE] &=
				!(OBJECT_PROTO_KEY | OBJECT_PROTO_COLON);
			self.start_method(asynchronous, accessor, generator)?;
		} else if asynchronous != 0 || accessor != 0 || generator != 0 {
			return Err(CompileError::Syntax(token.word(4)));
		} else {
			self.expect(Token::Colon)?;
			if task.data[OBJECT_PROTO_STATE] & OBJECT_PROTO_KEY != 0
				&& task.data[2] == 0
			{
				if task.data[OBJECT_PROTO_STATE] & OBJECT_SEEN_PROTO != 0 {
					return Err(CompileError::Syntax(token.word(4)));
				}
				task.data[OBJECT_PROTO_STATE] |=
					OBJECT_SEEN_PROTO | OBJECT_PROTO_COLON;
				if task.data[0] == Task::ObjectComputedKey as u8 {
					self.append(Op::Drop)?;
				}
			}
			self.push(Task::Expression, 0)?;
		}
		Ok(())
	}

	fn async_method_prefix(&self, token: Record) -> bool {
		if !syntax::keyword(self.heap, token, b"async") {
			return false;
		}
		let next = self.heap.read(token.edges[0]);
		next.data[1] == 0
			&& (Self::property_name_token(next)
				|| next.data[0] == Token::Multiply as u8)
	}

	fn accessor_prefix(&self, token: Record) -> u8 {
		if !Self::property_name_token(self.heap.read(token.edges[0])) {
			return 0;
		}
		if syntax::keyword(self.heap, token, b"get") {
			GETTER
		} else if syntax::keyword(self.heap, token, b"set") {
			SETTER
		} else {
			0
		}
	}

	fn property_name_token(token: Record) -> bool {
		let symbol = Token::decode(token.data[0]).unwrap();
		symbol.identifier_name()
			|| matches!(
				symbol,
				Token::String
					| Token::Number
					| Token::LeftBracket
					| Token::PrivateName
			)
	}

	fn check_import_attribute(
		&mut self,
		id: Id,
		mut task: Record,
	) -> Result<(), CompileError> {
		let entry = task.edges[3];
		let mut attribute = self.heap.read(entry);
		if let Some(previous) =
			self.heap.get(attribute.edges[module::NEXT_ATTRIBUTE])
		{
			let comparison = task.edges[4];
			if comparison == Id::NONE {
				let key =
					self.heap.read(attribute.edges[module::ATTRIBUTE_KEY]);
				let other =
					self.heap.read(previous.edges[module::ATTRIBUTE_KEY]);
				if key.word(4) == other.word(4) {
					task.edges[4] = text::compare_start(self.heap, key, other)?;
					self.heap.write(id, task);
					return Ok(());
				}
			} else {
				match text::compare_step(self.heap, comparison) {
					None => return Ok(()),
					Some(core::cmp::Ordering::Equal) => {
						return Err(CompileError::Syntax(task.word(8)));
					}
					Some(_) => task.edges[4] = Id::NONE,
				}
			}
			attribute.edges[module::NEXT_ATTRIBUTE] =
				previous.edges[module::NEXT_ATTRIBUTE];
			self.heap.write(entry, attribute);
			self.heap.write(id, task);
		} else {
			if self.token().data[0] != Token::RightBrace as u8 {
				self.expect(Token::Comma)?;
			}
			module::append_attribute(self.heap, task.edges[1], entry);
			task.edges[3] = Id::NONE;
			self.replace(id, task, Task::ImportAttribute, 0);
		}
		Ok(())
	}

	fn add_export_alias(
		&mut self,
		local: Id,
		exported: Id,
	) -> Result<(), MemoryError> {
		let scope = self.current_scope();
		let mut entry = self.heap.read(scope);
		entry.edges[2] = self.export_alias(entry.edges[2], local, exported)?;
		self.heap.write(scope, entry);
		Ok(())
	}

	fn export_alias(
		&mut self,
		next: Id,
		local: Id,
		exported: Id,
	) -> Result<Id, MemoryError> {
		let mut alias = Record::new(Kind::ExportAlias);
		alias.edges[0] = next;
		alias.edges[1] = local;
		alias.edges[2] = exported;
		self.heap.allocate(alias)
	}

	fn queue_export(
		&mut self,
		task: &mut Record,
		exported: Id,
	) -> Result<(), MemoryError> {
		let alias =
			self.export_alias(task.edges[2], task.edges[3], exported)?;
		task.edges[2] = alias;
		if task.edges[4] == Id::NONE {
			task.edges[4] = alias;
		}
		task.edges[3] = Id::NONE;
		Ok(())
	}

	fn attach_exports(&mut self, head: Id, tail: Id) {
		if head != Id::NONE {
			let scope = self.current_scope();
			let mut entry = self.heap.read(scope);
			let mut last = self.heap.read(tail);
			last.edges[0] = entry.edges[2];
			entry.edges[2] = head;
			self.heap.write(tail, last);
			self.heap.write(scope, entry);
		}
	}

	fn declare_reexport(
		&mut self,
		import: Id,
		alias_id: Id,
	) -> Result<Id, MemoryError> {
		let mut alias = self.heap.read(alias_id);
		let namespace = alias.data[0] != 0;
		self.heap.require(1 + u32::from(!namespace))?;
		let scope = self.current_scope();
		let mut entry = self.heap.read(scope);
		let remote = self.heap.read(alias.edges[1]);
		let mut declaration = Record::new(Kind::Declaration);
		declaration.data[0] = lexical::CONSTANT | lexical::IMPORTED;
		declaration.data[lexical::HIDDEN_EXPORT] = 1;
		declaration.data[1] = remote.data[2];
		declaration.edges[0] = entry.edges[1];
		declaration.edges[1] = remote.edges[1];
		declaration.edges[2] = import;
		declaration.set_word(4, remote.word(8));
		declaration.set_word(8, remote.word(4));
		if !namespace {
			declaration.edges[3] = remote.edges[1];
			declaration.data[2] = remote.data[2];
			declaration.set_word(12, remote.word(8));
			declaration.set_word(16, remote.word(4));
		}
		let declaration = self.heap.allocate(declaration)?;
		if !namespace {
			crate::module::add_binding(self.heap, import, declaration)?;
		}
		entry.edges[1] = declaration;
		alias.edges[4] = declaration;
		self.heap.write(scope, entry);
		self.heap.write(alias_id, alias);
		Ok(alias.edges[0])
	}

	fn next_function_depth(&mut self, increase: bool) {
		let depth = self.state.word(FUNCTION_DEPTH);
		self.state.set_word(
			FUNCTION_DEPTH,
			if increase { depth + 1 } else { depth - 1 },
		);
	}

	fn function_block(
		&mut self,
		task: &mut Record,
	) -> Result<(), CompileError> {
		self.expect(Token::LeftBrace)?;
		let defaults = task.data[PARAMETER_DEFAULTS] != 0;
		let non_simple = task.data[3] == REST_END || defaults;
		let generator = task.data[FUNCTION_GENERATOR] != 0;
		self.heap.require(
			1 + u32::from(non_simple)
				+ 2 * u32::from(defaults)
				+ u32::from(generator),
		)?;
		let mut outer = task.edges[3];
		if defaults {
			let mut body = Record::new(Kind::Task);
			let scope = self.enter_scope(&mut body)?;
			outer = body.edges[1];
			let metadata = self.heap.read(scope).edges[BLOCK_METADATA];
			let mut record = self.heap.read(metadata);
			record.data[FUNCTION_BODY_SCOPE] = 1;
			self.heap.write(metadata, record);
		} else {
			task.edges[3] = Id::NONE;
		}
		if generator {
			self.append(Op::StartGenerator)?;
		}
		self.push(Task::Statements, FUNCTION_BODY)?;
		let top = self.state.edges[TOP];
		let mut body = self.heap.read(top);
		body.edges[1] = outer;
		self.heap.write(top, body);
		if non_simple {
			self.push(Task::CheckFunctionDirectives, 0)?;
			let check = self.state.edges[TOP];
			let mut scan = self.heap.read(check);
			scan.edges[3] = self.state.edges[TOKEN];
			self.heap.write(check, scan);
		}
		self.next_function_depth(true);
		self.state.data[PARAMETER_CONTEXT] = 0;
		Ok(())
	}

	fn arrow_follows(token: Record) -> bool {
		token.data[0] == Token::Arrow as u8 && token.data[1] == 0
	}

	fn arrow_lookahead(
		&mut self,
		id: Id,
		mut task: Record,
	) -> Result<(), MemoryError> {
		let asynchronous = task.data[0] == Task::AsyncArrowLookahead as u8;
		let token = self.heap.read(task.edges[3]);
		match (task.data[3], Token::decode(token.data[0]).unwrap()) {
			(_, Token::RightParen)
				if task.word(8) == 0
					&& Self::arrow_follows(self.heap.read(token.edges[0])) =>
			{
				if asynchronous {
					self.consume(self.token());
					task.edges[4] = Id::NONE;
					task.data[FUNCTION_ASYNC] = 1;
				}
				self.begin_function(&mut task, true)?;
				task.data[ARROW_FUNCTION] = 1;
				self.replace(id, task, Task::FunctionParameters, 0);
			}
			(PARAMETER_SEPARATOR, Token::Assign) => {
				task.data[3] = ARROW_DEFAULT_SCAN;
				task.edges[3] = token.edges[0];
				self.heap.write(id, task);
			}
			(
				PARAMETER_NAME | REST_NAME,
				Token::LeftBrace | Token::LeftBracket,
			) => {
				task.data[3] = ARROW_DEFAULT_SCAN;
				task.set_word(8, 1);
				task.edges[3] = token.edges[0];
				self.heap.write(id, task);
			}
			(ARROW_DEFAULT_SCAN, symbol)
				if symbol != Token::End
					&& !(symbol == Token::RightParen && task.word(8) == 0) =>
			{
				let depth = task.word(8);
				let depth = match symbol {
					Token::LeftParen
					| Token::LeftBracket
					| Token::LeftBrace => depth + 1,
					Token::RightParen
					| Token::RightBracket
					| Token::RightBrace => depth.saturating_sub(1),
					_ => depth,
				};
				task.set_word(8, depth);
				task.edges[3] = token.edges[0];
				self.heap.write(id, task);
			}
			(0, Token::Name) | (1, Token::Comma) => {
				task.data[3] ^= 1;
				task.edges[3] = token.edges[0];
				self.heap.write(id, task);
			}
			(PARAMETER_NAME, Token::Ellipsis) | (REST_NAME, Token::Name) => {
				task.data[3] = if task.data[3] == PARAMETER_NAME {
					REST_NAME
				} else {
					REST_END
				};
				task.edges[3] = token.edges[0];
				self.heap.write(id, task);
			}
			_ if asynchronous => {
				task.edges[3] = task.edges[4];
				task.edges[4] = Id::NONE;
				self.replace(id, task, Task::Name, 0);
			}
			_ => {
				self.push(Task::Expression, 0)?;
				task.edges[3] = Id::NONE;
				self.replace(id, task, Task::Group, 0);
			}
		}
		Ok(())
	}

	fn declare_name(
		&mut self,
		id: Id,
		mut task: Record,
		token: Record,
		flags: u8,
	) -> Result<(), CompileError> {
		let symbol = Token::decode(token.data[0]).unwrap();
		let default =
			symbol == Token::Default && task.data[DEFAULT_EXPORT] != 0;
		if (symbol != Token::Name && !default)
			|| syntax::matches_text(self.heap, token, b"eval")
			|| syntax::matches_text(self.heap, token, b"arguments")
		{
			return Err(CompileError::Syntax(token.word(4)));
		}
		let mut declaration = Record::new(Kind::Declaration);
		declaration.data[0] = flags;
		declaration.data[lexical::VAR_DECLARATION] = task.data[VAR_STATEMENT];
		declaration.edges[1] = token.edges[1];
		declaration.data[1] = token.data[2];
		declaration.set_word(4, token.word(8));
		declaration.set_word(8, token.word(4));
		if flags & lexical::IMPORTED != 0 {
			declaration.edges[2] = task.edges[4];
			if let Some(remote) = self.heap.get(task.edges[3]) {
				declaration.edges[3] = remote.edges[1];
				declaration.data[2] = remote.data[2];
				declaration.set_word(12, remote.word(8));
				declaration.set_word(16, remote.word(4));
			}
			task.edges[3] = Id::NONE;
			task.edges[4] = Id::NONE;
		}
		if flags & lexical::PARAMETER != 0 {
			if task.data[BINDING_ELEMENT] != 0 {
				declaration.data[lexical::PATTERN_PARAMETER] = 1;
			} else {
				declaration.set_word(20, task.word(8));
				declaration.data[lexical::REST_PARAMETER] =
					task.data[lexical::REST_PARAMETER];
			}
		}
		task.edges[1] = self.heap.allocate(declaration)?;
		let scope = self.current_scope();
		self.set_declaration_scope(scope);
		task.edges[2] = self.heap.read(scope).edges[1];
		task.data[CHECKING_BLOCK_VARS] = 0;
		task.data[CHECKING_FORMALS] = 0;
		self.consume(token);
		self.replace(id, task, Task::DeclarationCheck, flags);
		Ok(())
	}

	fn set_declaration_scope(&mut self, scope: Id) {
		let mut context = self.scope_context();
		context.edges[DECLARATION_SCOPE] = scope;
		self.heap.write(self.state.edges[CONTEXT], context);
	}

	fn check_declaration(
		&mut self,
		id: Id,
		mut task: Record,
		flags: u8,
	) -> Result<(), MemoryError> {
		let declaration = self.heap.read(task.edges[1]);
		if let Some(candidate) = self.heap.get(task.edges[2]) {
			let len = declaration.word(4);
			if candidate.data[lexical::HIDDEN_EXPORT] == 0
				&& len == candidate.word(4)
			{
				task.edges[3] = declaration.edges[1];
				task.edges[4] = candidate.edges[1];
				task.data[2] = declaration.data[1];
				task.data[3] = candidate.data[1];
				task.set_word(4, len);
				self.replace(id, task, Task::DeclarationCompare, flags);
			} else {
				task.edges[2] = candidate.edges[0];
				self.heap.write(id, task);
			}
		} else {
			let scope = self.scope_context().edges[DECLARATION_SCOPE];
			let mut entry = self.heap.read(scope);
			let metadata_id = entry.edges[BLOCK_METADATA];
			if let Some(mut metadata) = self.heap.get(metadata_id) {
				if metadata.data[FUNCTION_BODY_SCOPE] != 0 {
					if task.data[CHECKING_FORMALS] == 0
						&& flags & lexical::FUNCTION_VAR == 0
					{
						let formals =
							self.heap.read(metadata.edges[OUTER_SCOPE]);
						task.edges[2] = formals.edges[1];
						task.data[CHECKING_FORMALS] = 1;
						self.heap.write(id, task);
						return Ok(());
					}
				} else if task.data[VAR_STATEMENT] != 0 {
					// A lexical declaration later in this block must see the var.
					let mut occurrence = declaration;
					occurrence.edges[0] = metadata.edges[BLOCK_VARS];
					metadata.edges[BLOCK_VARS] =
						self.heap.allocate(occurrence)?;
					self.heap.write(metadata_id, metadata);
					let outer = metadata.edges[OUTER_SCOPE];
					self.set_declaration_scope(outer);
					task.edges[2] = self.heap.read(outer).edges[1];
					self.heap.write(id, task);
					return Ok(());
				}
				if task.data[CHECKING_BLOCK_VARS] == 0
					&& metadata.edges[BLOCK_VARS] != Id::NONE
				{
					task.edges[2] = metadata.edges[BLOCK_VARS];
					task.data[CHECKING_BLOCK_VARS] = 1;
					self.heap.write(id, task);
					return Ok(());
				}
			}
			if flags & lexical::IMPORTED != 0
				&& declaration.edges[3] != Id::NONE
			{
				crate::module::add_binding(
					self.heap,
					declaration.edges[2],
					task.edges[1],
				)?;
			}
			let mut declaration = declaration;
			declaration.edges[0] = entry.edges[1];
			self.heap.write(task.edges[1], declaration);
			entry.edges[1] = task.edges[1];
			self.heap.write(scope, entry);
			self.set_declaration_scope(Id::NONE);
			self.replace(id, task, Task::DeclarationValue, flags);
		}
		Ok(())
	}

	fn compare_declaration(
		&mut self,
		id: Id,
		mut task: Record,
		flags: u8,
	) -> Result<(), CompileError> {
		let (left, next_left, left_offset) =
			syntax::read_source(self.heap, task.edges[3], task.data[2]);
		let (right, next_right, right_offset) =
			syntax::read_source(self.heap, task.edges[4], task.data[3]);
		let remaining = task.word(4);
		if left != right {
			task.edges[2] = self.heap.read(task.edges[2]).edges[0];
			task.edges[3] = Id::NONE;
			task.edges[4] = Id::NONE;
			self.replace(id, task, Task::DeclarationCheck, flags);
		} else if remaining == 1 {
			let mut previous = self.heap.read(task.edges[2]);
			let variable = task.data[VAR_STATEMENT] != 0;
			if task.data[CHECKING_FORMALS] != 0 {
				let mut declaration = self.heap.read(task.edges[1]);
				if !variable {
					return Err(CompileError::Syntax(declaration.word(8)));
				}
				declaration.edges[4] = task.edges[2];
				self.heap.write(task.edges[1], declaration);
				task.edges[2..].fill(Id::NONE);
				self.replace(id, task, Task::DeclarationCheck, flags);
				return Ok(());
			}
			let function = flags & lexical::FUNCTION_VAR != 0;
			let previous_var = previous.data[lexical::VAR_DECLARATION] != 0
				|| previous.data[0]
					& (lexical::FUNCTION_VAR | lexical::PARAMETER)
					!= 0;
			let duplicate_export =
				flags & previous.data[0] & lexical::EXPORTED != 0;
			if !(variable || function)
				|| !previous_var
				|| duplicate_export
				|| task.data[CHECKING_BLOCK_VARS] != 0
			{
				return Err(CompileError::Syntax(
					self.heap.read(task.edges[1]).word(8),
				));
			}
			if function {
				previous.data[0] = flags;
				previous.data[lexical::VAR_DECLARATION] = 0;
				previous.data[lexical::REST_PARAMETER] = 0;
				previous.edges[4] = Id::NONE;
			} else {
				previous.data[0] |= flags;
			}
			self.heap.write(task.edges[2], previous);
			self.set_declaration_scope(Id::NONE);
			task.edges[1] = task.edges[2];
			task.edges[2..].fill(Id::NONE);
			self.replace(id, task, Task::DeclarationValue, flags);
		} else {
			task.edges[3] = next_left;
			task.edges[4] = next_right;
			task.data[2] = left_offset;
			task.data[3] = right_offset;
			task.set_word(4, remaining - 1);
			self.heap.write(id, task);
		}
		Ok(())
	}

	fn finish_declaration(
		&mut self,
		id: Id,
		mut task: Record,
		flags: u8,
		initialize: bool,
	) -> Result<(), CompileError> {
		let token = self.token();
		let more = token.data[0] == Token::Comma as u8
			&& task.data[DEFAULT_EXPORT] == 0;
		if more {
			self.consume(token);
		} else if task.data[FOR_HEADER] != 0 {
			self.expect(Token::Semicolon)?;
		} else {
			self.statement_end()?;
		}
		if initialize {
			self.emit(Op::Initialize, task.edges[1], Value::Undefined)?;
		}
		if more {
			task.edges[1] = Id::NONE;
			self.replace(id, task, Task::DeclarationName, flags);
		} else {
			self.pop(task);
		}
		Ok(())
	}

	fn binding_value(
		&mut self,
		id: Id,
		mut task: Record,
		flags: u8,
		after: Task,
	) -> Result<(), CompileError> {
		let token = self.token();
		let assignment = task.data[BINDING_ASSIGNMENT] != 0;
		let literal_target = assignment
			&& syntax::after_delimiter(self.heap, token).is_some_and(|next| {
				matches!(
					Token::decode(next.data[0]),
					Some(
						Token::Dot
							| Token::LeftBracket
							| Token::LeftParen
							| Token::OptionalChain
					)
				)
			});
		let pattern = match (literal_target, Token::decode(token.data[0])) {
			(false, Some(Token::LeftBrace)) => {
				Some((Op::RequireBindingObject, Task::ObjectBindingKey))
			}
			(false, Some(Token::LeftBracket)) => {
				Some((Op::StartBindingIteration, Task::ArrayBindingValue))
			}
			_ => None,
		};
		let extraction = self.state.edges[LAST];
		let (require, binding_task, continuation) =
			if let Some((operation, binding_task)) = pattern {
				task.edges[3] = self.append(Op::Jump)?;
				let require = self.append(operation)?;
				task.edges[4] = require;
				task.data[BINDING_CONTINUATION] = after as u8;
				self.consume(token);
				(require, binding_task, Task::NestedBindingInitializer)
			} else {
				(Id::NONE, Self::binding_name_task(task), after)
			};
		self.push(binding_task, flags)?;
		let child = self.state.edges[TOP];
		let mut binding = self.heap.read(child);
		binding.edges[2] = require;
		binding.data[VAR_STATEMENT] = task.data[VAR_STATEMENT];
		binding.data[BINDING_ASSIGNMENT] = task.data[BINDING_ASSIGNMENT];
		if assignment && pattern.is_none() {
			binding.edges[4] = extraction;
			binding.data[BINDING_SHORTHAND] = task.data[BINDING_SHORTHAND];
		}
		task.data[BINDING_SHORTHAND] = 0;
		binding.data[BINDING_ELEMENT] = if pattern.is_some() {
			0
		} else if after == Task::ArrayBindingRestEnd {
			2
		} else {
			1
		};
		self.heap.write(child, binding);
		self.replace(id, task, continuation, flags);
		Ok(())
	}

	fn binding_name_task(task: Record) -> Task {
		if task.data[BINDING_ASSIGNMENT] != 0 {
			Task::AssignmentBindingName
		} else {
			Task::DeclarationName
		}
	}

	fn start_binding_pattern(
		&mut self,
		id: Id,
		mut task: Record,
		token: Record,
		flags: u8,
	) -> Result<(), MemoryError> {
		self.heap.require(2)?;
		task.edges[1] = self.append(Op::Jump)?;
		let (operation, pattern) = if token.data[0] == Token::LeftBrace as u8 {
			(Op::RequireBindingObject, Task::ObjectBindingKey)
		} else {
			(Op::StartBindingIteration, Task::ArrayBindingValue)
		};
		task.edges[2] = self.append(operation)?;
		self.consume(token);
		self.replace(id, task, pattern, flags);
		Ok(())
	}

	fn finish_binding_assignment(
		&mut self,
		task: Record,
		setter: Record,
	) -> Result<(), MemoryError> {
		self.heap.require(2)?;
		let write = self.emit_instruction(setter)?;
		if task.edges[2] != Id::NONE {
			self.patch(task.edges[2], write);
		}
		self.append(Op::Drop)?;
		self.pop(task);
		Ok(())
	}

	fn write_binding_assignment(
		&mut self,
		id: Id,
		mut task: Record,
		setter: Record,
		initializer: Record,
	) -> Result<(), CompileError> {
		if initializer.data[0] != Token::Assign as u8 {
			self.finish_binding_assignment(task, setter)?;
		} else {
			if task.data[BINDING_ELEMENT] == 2 {
				return Err(CompileError::Syntax(initializer.word(4)));
			}
			self.heap.require(3)?;
			task.edges[1] = self.heap.allocate(setter)?;
			task.edges[2] = self.append(Op::BindingDefault)?;
			task.edges[4] = Id::NONE;
			self.consume(initializer);
			self.push(Task::Expression, 0)?;
			self.replace(id, task, Task::AssignmentBindingDefault, 0);
		}
		Ok(())
	}

	fn binding_reference(
		&mut self,
		id: Id,
		task: Record,
		token: Record,
	) -> Result<(), CompileError> {
		let terminal = self.state.edges[LAST];
		let mut setter = self.heap.read(terminal);
		let (op, target_slots) = match Op::decode(setter.data[0]) {
			Some(Op::ResolveName) => {
				if Self::forbidden_assignment_name(self.heap, setter) {
					return Err(CompileError::Syntax(setter.word(24)));
				}
				(Op::SetName, 0)
			}
			Some(Op::GetProperty) => (Op::SetProperty, 1),
			Some(Op::GetIndex) => (Op::SetIndex, 2),
			_ => return Err(CompileError::Syntax(token.word(4))),
		};
		setter.data[0] = op as u8;
		setter.edges[0] = Id::NONE;
		let mut extraction = self.heap.read(task.edges[4]);
		let source_slots = binding_source_slots(extraction).unwrap();
		let rotate = source_slots != 0 && target_slots != 0;
		self.heap.require(
			3 + u32::from(rotate)
				+ u32::from(token.data[0] == Token::Assign as u8),
		)?;
		self.disable(terminal);
		if rotate {
			let rotate = self.append(Op::RotateBindingInputs)?;
			let mut instruction = self.heap.read(rotate);
			instruction.data[BINDING_TARGET_SLOTS] = target_slots;
			instruction.data[BINDING_SOURCE_SLOTS] = source_slots;
			self.heap.write(rotate, instruction);
		} else if source_slots == 0 {
			extraction.data[BINDING_TARGET_SLOTS] = target_slots;
		}
		self.emit_instruction(extraction)?;
		self.write_binding_assignment(id, task, setter, token)
	}

	fn direct_binding_pattern(
		&mut self,
		token: Record,
		flags: u8,
	) -> Result<(), MemoryError> {
		let (operation, pattern) = if token.data[0] == Token::LeftBrace as u8 {
			(Op::RequireBindingObject, Task::ObjectBindingKey)
		} else {
			(Op::StartBindingIteration, Task::ArrayBindingValue)
		};
		let entry = self.append(operation)?;
		self.consume(token);
		self.push(pattern, flags)?;
		let child = self.state.edges[TOP];
		let mut binding = self.heap.read(child);
		binding.edges[2] = entry;
		self.heap.write(child, binding);
		Ok(())
	}

	fn finish_binding_pattern(
		&mut self,
		id: Id,
		mut task: Record,
		flags: u8,
		array: bool,
	) -> Result<(), CompileError> {
		let entry = task.edges[1];
		self.heap.require(if entry == Id::NONE { 1 } else { 4 })?;
		self.expect(if array {
			Token::RightBracket
		} else {
			Token::RightBrace
		})?;
		self.append(if array {
			Op::EndBindingIteration
		} else {
			Op::Drop
		})?;
		if entry == Id::NONE {
			self.pop(task);
		} else {
			self.expect(Token::Assign)?;
			task.edges[3] = self.append(Op::Jump)?;
			let source = self.append(Op::Nop)?;
			self.patch(entry, source);
			self.push_expression(
				0,
				task.data[EXPRESSION_NO_IN] != 0 || task.data[FOR_HEADER] == 1,
			)?;
			self.replace(id, task, Task::BindingPatternSource, flags);
		}
		Ok(())
	}

	fn statement_end(&mut self) -> Result<(), CompileError> {
		let token = self.token();
		match Token::decode(token.data[0]).unwrap() {
			Token::Semicolon => self.consume(token),
			Token::RightBrace | Token::End => {}
			_ if token.data[1] != 0 => {}
			_ => return Err(CompileError::Syntax(token.word(4))),
		}
		Ok(())
	}

	fn continue_sequence(&mut self, comma: Record) -> Result<(), MemoryError> {
		self.heap.require(2)?;
		self.append(Op::Drop)?;
		self.consume(comma);
		self.push(Task::Expression, 0)
	}

	fn module_terminator(&mut self) -> Result<(), CompileError> {
		let token = self.token();
		match Token::decode(token.data[0]).unwrap() {
			Token::Semicolon => self.consume(token),
			Token::End => {}
			_ if token.data[1] != 0 => {}
			_ => return Err(CompileError::Syntax(token.word(4))),
		}
		Ok(())
	}

	fn named_instruction(op: Op, token: Record) -> Record {
		let mut instruction = Record::new(Kind::Instruction);
		instruction.data[0] = op as u8;
		instruction.edges[1] = token.edges[1];
		instruction.data[1] = token.data[2];
		instruction.set_word(16, token.word(8));
		instruction.set_word(24, token.word(4));
		instruction
	}

	fn emit_name(&mut self, op: Op, token: Record) -> Result<(), MemoryError> {
		self.emit_instruction(Self::named_instruction(op, token))?;
		Ok(())
	}

	fn forbidden_assignment_name(heap: &Heap<'_>, instruction: Record) -> bool {
		let name = crate::linking::Name::from_instruction(instruction);
		[b"eval".as_slice(), b"arguments"]
			.into_iter()
			.any(|reserved| {
				syntax::span_matches(
					heap,
					name.cursor,
					name.offset,
					name.length,
					reserved,
				)
			})
	}

	fn update_reference(
		&mut self,
		decrement: bool,
		postfix: bool,
		offset: u32,
	) -> Result<(), CompileError> {
		let terminal = self.state.edges[LAST];
		let reference = self.heap.read(terminal);
		let (slots, duplicate, setter) = match Op::decode(reference.data[0]) {
			Some(Op::ResolveName)
				if !Self::forbidden_assignment_name(self.heap, reference) =>
			{
				(0, Op::Nop, Op::SetName)
			}
			Some(Op::GetProperty) => (1, Op::Duplicate, Op::SetProperty),
			Some(Op::GetIndex) => (2, Op::DuplicatePair, Op::SetIndex),
			_ => return Err(CompileError::Syntax(offset)),
		};
		self.heap
			.require(3 + u32::from(postfix) + u32::from(slots != 0))?;
		if slots != 0 {
			let mut copy = Record::new(Kind::Instruction);
			copy.data[0] = duplicate as u8;
			self.heap.write(terminal, copy);
			self.emit_instruction(reference)?;
		}
		let mut update = Record::new(Kind::Instruction);
		update.data[0] = Op::UpdateValue as u8;
		update.data[UPDATE_REFERENCE_SLOTS] = slots;
		update.data[UPDATE_POSTFIX] = u8::from(postfix);
		self.emit_instruction(update)?;
		self.append(if decrement { Op::Subtract } else { Op::Add })?;
		let mut assignment = reference;
		assignment.data[0] = setter as u8;
		self.emit_instruction(assignment)?;
		if postfix {
			self.append(Op::Drop)?;
		}
		Ok(())
	}

	fn finish_call(
		&mut self,
		id: Id,
		mut task: Record,
		arg: u8,
		count: u32,
	) -> Result<(), CompileError> {
		self.expect(Token::RightParen)?;
		self.heap
			.require(1 + u32::from(task.data[CALL_SUPER] != 0))?;
		let call = self.append(if task.data[3] != 0 {
			Op::Construct
		} else {
			Op::Call
		})?;
		let mut instruction = self.heap.read(call);
		instruction.edges[2] = self.scope_context().edges[OWNER];
		instruction.set_word(20, count);
		instruction.data[SUPER_CALL] = task.data[CALL_SUPER];
		if task.data[3] == 0 {
			instruction.data[EVAL_CONTEXT] =
				self.state.data[FUNCTION_CONTEXT] & MAX_EVAL_CONTEXT;
		}
		self.heap.write(call, instruction);
		if task.data[CALL_SUPER] != 0 {
			self.append(Op::BindSuperReceiver)?;
			task.data[CALL_SUPER] = 0;
		}
		task.data[3] = 0;
		self.replace(id, task, Task::Infix, arg);
		Ok(())
	}

	fn start_optional_chain(
		&mut self,
		id: Id,
		mut task: Record,
		arg: u8,
		token: Record,
	) -> Result<(), CompileError> {
		if arg >= CONSTRUCTOR_HEAD {
			return Err(CompileError::Syntax(token.word(4)));
		}
		let suffix = self.heap.read(token.edges[0]);
		let symbol = Token::decode(suffix.data[0]).unwrap();
		let private = symbol == Token::PrivateName;
		let property = symbol.identifier_name() || private;
		if !property && !matches!(symbol, Token::LeftBracket | Token::LeftParen)
		{
			return Err(CompileError::Syntax(suffix.word(4)));
		}
		self.heap
			.require(1 + u32::from(property) + 2 * u32::from(private))?;
		let gate = self.append(Op::OptionalGate)?;
		let mut instruction = self.heap.read(gate);
		instruction.data[1] = u8::from(symbol == Token::LeftParen);
		instruction.edges[1] = task.edges[4];
		self.heap.write(gate, instruction);
		task.edges[4] = gate;
		self.consume(token);
		if private {
			self.private_index(token.edges[0], suffix.word(4))?;
			self.consume(suffix);
		} else if property {
			self.emit_name(Op::GetProperty, suffix)?;
			self.consume(suffix);
		}
		self.replace(id, task, Task::Infix, arg);
		Ok(())
	}

	fn private_index(
		&mut self,
		name: Id,
		offset: u32,
	) -> Result<(), CompileError> {
		self.use_private_name(name)?;
		let mut instruction = Record::new(Kind::Instruction);
		instruction.data[0] = Op::GetIndex as u8;
		instruction.data[PRIVATE_INDEX] = 1;
		instruction.set_word(24, offset);
		self.emit_instruction(instruction)?;
		Ok(())
	}

	fn start_element(&mut self, task: &mut Record) -> Result<(), MemoryError> {
		self.push(Task::Expression, 0)?;
		let token = self.token();
		task.data[2] = u8::from(token.data[0] == Token::Ellipsis as u8);
		if task.data[2] != 0 {
			self.consume(token);
		}
		Ok(())
	}

	fn finish_json_member(
		&mut self,
		id: Id,
		task: Record,
		token: Record,
		array: bool,
	) -> Result<(), CompileError> {
		let (operation, end, next) = if array {
			(Op::ArrayInsert, Token::RightBracket, Task::JsonArrayValue)
		} else {
			(Op::DefineIndex, Token::RightBrace, Task::JsonObjectKey)
		};
		if token.data[0] != end as u8 && token.data[0] != Token::Comma as u8 {
			return Err(CompileError::Syntax(token.word(4)));
		}
		self.append(operation)?;
		self.consume(token);
		if token.data[0] == end as u8 {
			self.pop(task);
		} else {
			self.replace(id, task, next, 1);
		}
		Ok(())
	}

	fn advance(&mut self) -> Result<(), CompileError> {
		let id = self.state.edges[TOP];
		let mut task = self.heap.read(id);
		let token = self.token();
		let symbol = Token::decode(token.data[0]).unwrap();
		let arg = task.data[1];

		match Task::decode(task.data[0]).unwrap() {
			Task::JsonModule => {
				let mut declaration = Record::new(Kind::Declaration);
				declaration.data[0] = lexical::EXPORTED | lexical::CONSTANT;
				declaration.edges[1] =
					syntax::store_source(self.heap, "default", 2)?;
				declaration.set_word(4, 7);
				task.edges[1] = self.heap.allocate(declaration)?;
				let scope = self.current_scope();
				let mut open = self.heap.read(scope);
				open.edges[1] = task.edges[1];
				self.heap.write(scope, open);
				self.push(Task::JsonValue, 0)?;
				self.replace(id, task, Task::JsonModuleEnd, 0);
			}
			Task::JsonParse => {
				self.push(Task::JsonValue, 0)?;
				self.replace(id, task, Task::JsonParseEnd, 0);
			}
			Task::JsonModuleEnd | Task::JsonParseEnd => {
				if symbol != Token::End {
					return Err(CompileError::Syntax(token.word(4)));
				}
				if task.edges[1] == Id::NONE {
					self.append(Op::Return)?;
				} else {
					self.emit(Op::Initialize, task.edges[1], Value::Undefined)?;
				}
				self.pop(task);
			}
			Task::JsonValue => {
				match symbol {
					Token::LeftBrace => {
						self.append(Op::CreateObject)?;
						self.replace(id, task, Task::JsonObjectKey, 0);
					}
					Token::LeftBracket => {
						self.append(Op::CreateArray)?;
						self.replace(id, task, Task::JsonArrayValue, 0);
					}
					Token::String => {
						task.edges[4] = text::json_literal(self.heap, token)?;
						task.set_word(4, token.word(4));
						self.replace(id, task, Task::JsonString, 0);
					}
					Token::Minus => {
						task.set_word(4, token.word(4) + 1);
						self.replace(id, task, Task::JsonNegative, 0);
					}
					_ => {
						let value = match symbol {
							Token::Number => {
								Value::Number(f64::from_bits(token.number(16)))
							}
							Token::Null => Value::Null,
							Token::True => Value::Boolean(true),
							Token::False => Value::Boolean(false),
							_ => {
								return Err(CompileError::Syntax(
									token.word(4),
								));
							}
						};
						self.emit(Op::Push, Id::NONE, value)?;
						self.pop(task);
					}
				}
				self.consume(token);
			}
			Task::JsonNegative => {
				if symbol != Token::Number || token.word(4) != task.word(4) {
					return Err(CompileError::Syntax(token.word(4)));
				}
				let number = -f64::from_bits(token.number(16));
				self.emit(Op::Push, Id::NONE, Value::Number(number))?;
				self.consume(token);
				self.pop(task);
			}
			Task::JsonString | Task::JsonObjectString => {
				if let Some(text) =
					self.decode_text_step(task.edges[4], task.word(4))?
				{
					if task.data[0] == Task::JsonObjectString as u8 {
						self.expect(Token::Colon)?;
						self.heap.require(2)?;
						self.emit(Op::PushText, text, Value::Undefined)?;
						self.push(Task::JsonValue, 0)?;
						task.edges[4] = Id::NONE;
						self.replace(id, task, Task::JsonObjectNext, 0);
					} else {
						self.emit(Op::PushText, text, Value::Undefined)?;
						self.pop(task);
					}
				}
			}
			Task::JsonArrayValue
				if arg == 0 && symbol == Token::RightBracket =>
			{
				self.consume(token);
				self.pop(task);
			}
			Task::JsonArrayValue => {
				self.push(Task::JsonValue, 0)?;
				self.replace(id, task, Task::JsonArrayNext, 0);
			}
			Task::JsonObjectKey if arg == 0 && symbol == Token::RightBrace => {
				self.consume(token);
				self.pop(task);
			}
			Task::JsonObjectKey => {
				self.expect(Token::String)?;
				task.edges[4] = text::json_literal(self.heap, token)?;
				task.set_word(4, token.word(4));
				self.replace(id, task, Task::JsonObjectString, 0);
			}
			Task::JsonArrayNext | Task::JsonObjectNext => {
				self.finish_json_member(
					id,
					task,
					token,
					task.data[0] == Task::JsonArrayNext as u8,
				)?;
			}
			Task::Statements if arg == 0 && symbol == Token::End => {
				match self.mode() {
					Mode::Module => {}
					Mode::Eval => {
						self.append(Op::ReturnEval)?;
					}
					Mode::Function => {
						self.append(Op::ReturnUndefined)?;
					}
					Mode::Json | Mode::JsonParse => unreachable!(),
				}
				self.pop(task);
			}
			Task::Statements if arg != 0 && symbol == Token::RightBrace => {
				self.emit(
					Op::CloseScope,
					self.current_scope(),
					Value::Undefined,
				)?;
				self.leave_scope(task.edges[1]);
				self.consume(token);
				self.pop(task);
			}
			Task::Statements => self.push(Task::Statement, arg)?,
			Task::Statement => match symbol {
				Token::Name
					if self.heap.read(token.edges[0]).data[0]
						== Token::Colon as u8 =>
				{
					task.edges[3] = self.state.edges[TOKEN];
					task.edges[4] = task.edges[0];
					task.set_word(8, self.state.word(FUNCTION_DEPTH));
					self.consume(self.heap.read(token.edges[0]));
					self.replace(id, task, Task::LabelStart, 0);
				}
				Token::Import
					if arg == 0
						&& self.mode() == Mode::Module
						&& !matches!(
							Token::decode(
								self.heap.read(token.edges[0]).data[0]
							),
							Some(Token::LeftParen | Token::Dot)
						) =>
				{
					self.consume(token);
					self.replace(id, task, Task::ModuleImport, 0);
				}
				Token::Export if arg == 0 && self.mode() == Mode::Module => {
					self.consume(token);
					self.replace(id, task, Task::ModuleExport, 0);
				}
				Token::Let | Token::Const if arg != 2 => {
					self.consume(token);
					let flags = if symbol == Token::Const {
						lexical::CONSTANT
					} else {
						0
					};
					self.replace(id, task, Task::DeclarationName, flags);
				}
				Token::Class => {
					if arg == 2 {
						return Err(CompileError::Syntax(token.word(4)));
					}
					self.consume(token);
					task.data[CLASS_DECLARATION] = 1;
					self.replace(id, task, Task::DeclarationName, 0);
				}
				Token::Var => {
					self.consume(token);
					task.data[VAR_STATEMENT] = 1;
					self.replace(id, task, Task::DeclarationName, 0);
				}
				Token::Name
					if let Some(function) =
						self.async_function_after(token) =>
				{
					if arg == 2 {
						return Err(CompileError::Syntax(token.word(4)));
					}
					self.consume(function);
					let flags = self.function_declaration_flags(arg)
						| lexical::ASYNC_FUNCTION;
					self.replace(id, task, Task::DeclarationName, flags);
				}
				Token::Function if arg != 2 => {
					self.consume(token);
					let flags = self.function_declaration_flags(arg);
					self.replace(id, task, Task::DeclarationName, flags);
				}
				Token::Function => {
					return Err(CompileError::Syntax(token.word(4)));
				}
				Token::Semicolon => {
					self.consume(token);
					self.pop(task);
				}
				Token::Try => {
					self.consume(token);
					let next = self.token();
					if next.data[0] != Token::LeftBrace as u8 {
						return Err(CompileError::Syntax(next.word(4)));
					}
					let tracks = self.tracks_completion();
					self.heap.require(if tracks { 4 } else { 3 })?;
					if tracks {
						self.emit_push_completion(true)?;
					}
					task.edges[3] = self.append(Op::EnterFinally)?;
					task.edges[1] = self.append(Op::EnterHandler)?;
					self.push(Task::Statement, 2)?;
					self.replace(id, task, Task::TryBody, 0);
				}
				Token::LeftBrace => {
					self.enter_scope(&mut task)?;
					self.consume(token);
					self.replace(id, task, Task::Statements, 1);
				}
				Token::While | Token::If => {
					if symbol == Token::While {
						self.open_loop(&mut task, 0)?;
						self.set_continue_target(task.edges[3], task.edges[2]);
					}
					self.consume(token);
					self.replace(id, task, Task::ControlStart, 0);
				}
				Token::Switch => {
					if self.tracks_completion() {
						self.heap.require(1)?;
						self.emit_push_completion(true)?;
					}
					self.consume(token);
					self.replace(id, task, Task::SwitchHead, 0);
				}
				Token::Do => {
					self.consume(token);
					let tracks = self.tracks_completion();
					self.open_loop(&mut task, 1 + u32::from(tracks))?;
					if tracks {
						self.emit_push_completion(false)?;
					}
					self.push(Task::Statement, 2)?;
					self.replace(id, task, Task::DoWhileTest, 0);
				}
				Token::For => {
					self.consume(token);
					let after_for = self.token();
					if after_for.data[0] == Token::Await as u8 {
						if !self.allows_await() {
							return Err(CompileError::Syntax(
								after_for.word(4),
							));
						}
						task.data[FOR_AWAIT] = 1;
						self.consume(after_for);
					}
					self.expect(Token::LeftParen)?;
					self.replace(id, task, Task::ForStart, 0);
				}
				Token::Break | Token::Continue => {
					self.consume(token);
					let label = self.token();
					let continuing = u8::from(symbol == Token::Continue);
					if label.data[0] == Token::Name as u8 && label.data[1] == 0
					{
						task.edges[3] = self.state.edges[TOKEN];
						task.edges[4] = task.edges[0];
						task.set_word(8, self.state.word(FUNCTION_DEPTH));
						self.consume(label);
						self.replace(id, task, Task::LabelJump, continuing);
						return Ok(());
					}
					if self.state.word(LOOP_DEPTH) == 0
						&& (symbol == Token::Continue
							|| self.state.word(SWITCH_DEPTH) == 0)
					{
						return Err(CompileError::Syntax(token.word(4)));
					}
					task.data[1] = continuing;
					self.emit_label_jump(task, Id::NONE)?;
				}
				_ => {
					match symbol {
						Token::Return => {
							if self.state.word(FUNCTION_DEPTH) == 0
								|| self.state.data[NO_RETURN] != 0
							{
								return Err(CompileError::Syntax(
									token.word(4),
								));
							}
							self.consume(token);
							let next = self.token();
							if next.data[1] != 0
								|| matches!(
									Token::decode(next.data[0]),
									Some(
										Token::RightBrace
											| Token::Semicolon
											| Token::End
									)
								) {
								self.append(Op::ReturnUndefined)?;
								if next.data[0] == Token::Semicolon as u8 {
									self.consume(next);
								}
								self.pop(task);
								return Ok(());
							}
						}
						Token::Throw => {
							self.consume(token);
							let next = self.token();
							if next.data[1] != 0 {
								return Err(CompileError::Syntax(next.word(4)));
							}
						}
						_ => {}
					}
					let op = match symbol {
						Token::Return => Op::Return,
						Token::Throw => Op::Throw,
						_ if self.records_eval_value() => Op::EvalValue,
						_ => Op::Drop,
					};
					self.push(Task::Expression, 0)?;
					self.replace(id, task, Task::Terminator, op as u8);
				}
			},
			Task::LabelJump if task.edges[2] != Id::NONE => {
				let link = self.heap.read(task.edges[2]);
				if link.data[0] == Op::EnterLoop as u8 {
					self.emit_label_jump(task, task.edges[2])?;
				} else if link.edges[2] != Id::NONE {
					task.edges[2] = link.edges[2];
					self.heap.write(id, task);
				} else {
					return Err(CompileError::Syntax(
						self.heap.read(task.edges[3]).word(4),
					));
				}
			}
			kind @ (Task::LabelStart | Task::LabelJump) => {
				if let Some(parent) = self.heap.get(task.edges[4]) {
					if parent.data[0] == Task::LabelBody as u8
						&& parent.word(8) == task.word(8)
					{
						let compare = task.edges[1];
						if compare == Id::NONE {
							let name =
								Name::from_token(self.heap.read(task.edges[3]));
							let outer = Name::from_token(
								self.heap.read(parent.edges[3]),
							);
							task.edges[1] =
								text::compare_names(self.heap, name, outer)?;
							self.heap.write(id, task);
							return Ok(());
						}
						match text::compare_step(self.heap, compare) {
							None => return Ok(()),
							Some(core::cmp::Ordering::Equal) => {
								if kind == Task::LabelStart {
									return Err(CompileError::Syntax(
										self.heap.read(task.edges[3]).word(4),
									));
								}
								if arg == 0 {
									self.emit_label_jump(
										task,
										parent.edges[2],
									)?;
								} else {
									task.edges[1] = Id::NONE;
									task.edges[2] = parent.edges[2];
									task.edges[4] = Id::NONE;
									self.heap.write(id, task);
								}
								return Ok(());
							}
							Some(_) => task.edges[1] = Id::NONE,
						}
					}
					task.edges[4] = parent.edges[0];
					self.heap.write(id, task);
				} else {
					if kind == Task::LabelJump {
						return Err(CompileError::Syntax(
							self.heap.read(task.edges[3]).word(4),
						));
					}
					self.heap.require(2)?;
					task.edges[2] = self.append(Op::EnterLabel)?;
					self.link_labelled_body(task.edges[0], task.edges[2]);
					self.push(Task::Statement, 2)?;
					self.replace(id, task, Task::LabelBody, 0);
				}
			}
			Task::LabelBody => {
				self.heap.require(2)?;
				self.append(Op::LeaveHandler)?;
				let end = self.append(Op::Nop)?;
				self.patch(task.edges[2], end);
				self.pop(task);
			}
			Task::TryBody if symbol == Token::Finally => {
				self.start_finally(id, task)?
			}
			Task::TryBody => {
				self.expect(Token::Catch)?;
				self.heap.require(3)?;
				self.append(Op::LeaveHandler)?;
				task.edges[2] = self.append(Op::Jump)?;
				let target = self.append(Op::Nop)?;
				self.patch(task.edges[1], target);
				task.edges[1] = Id::NONE;
				self.replace(id, task, Task::CatchStart, 0);
			}
			Task::CatchStart if symbol == Token::LeftBrace => {
				let tracks = self.tracks_completion();
				self.heap.require(if tracks { 2 } else { 1 })?;
				if tracks {
					self.append(Op::SetCompletionUndefined)?;
				}
				self.append(Op::Drop)?;
				self.push(Task::Statement, 2)?;
				self.replace(id, task, Task::CatchBody, 0);
			}
			Task::CatchStart => {
				self.expect(Token::LeftParen)?;
				let tracks = self.tracks_completion();
				self.heap.require(if tracks { 5 } else { 4 })?;
				if tracks {
					self.append(Op::SetCompletionUndefined)?;
				}
				self.enter_scope(&mut task)?;
				let token = self.token();
				if matches!(
					Token::decode(token.data[0]),
					Some(Token::LeftBrace | Token::LeftBracket)
				) {
					self.direct_binding_pattern(token, lexical::CATCH)?;
				} else {
					self.push(Task::DeclarationName, lexical::CATCH)?;
					let binding = self.state.edges[TOP];
					self.declare_name(
						binding,
						self.heap.read(binding),
						token,
						lexical::CATCH,
					)?;
				}
				self.replace(id, task, Task::CatchBinding, 0);
			}
			Task::CatchBinding => {
				self.expect(Token::RightParen)?;
				self.expect(Token::LeftBrace)?;
				self.push(Task::Statements, 1)?;
				let top = self.state.edges[TOP];
				let mut body = self.heap.read(top);
				body.edges[1] = task.edges[1];
				self.heap.write(top, body);
				self.replace(id, task, Task::CatchBody, 0);
			}
			Task::CatchBody if symbol == Token::Finally => {
				self.start_finally(id, task)?
			}
			Task::CatchBody => {
				let tracks = self.tracks_completion();
				self.heap.require(1 + u32::from(tracks))?;
				let end = self.append(Op::Nop)?;
				self.patch(task.edges[2], end);
				self.disable(task.edges[3]);
				if tracks {
					self.append(Op::MergeCompletion)?;
				}
				self.pop(task);
			}
			Task::FinallyBody => {
				let tracks = self.tracks_completion();
				self.heap.require(1 + 2 * u32::from(tracks))?;
				if tracks {
					self.append(Op::PopCompletion)?;
				}
				self.append(Op::EndFinally)?;
				if tracks {
					self.append(Op::MergeCompletion)?;
				}
				self.state.set_word(
					FINALLY_DEPTH,
					self.state.word(FINALLY_DEPTH) - 1,
				);
				self.pop(task);
			}
			Task::ControlStart => {
				self.expect(Token::LeftParen)?;
				self.push(Task::Expression, 0)?;
				self.replace(id, task, Task::ControlTest, 0);
			}
			Task::ControlTest
			| Task::SwitchSelector
			| Task::SwitchCaseTest
			| Task::DoWhileEnd
			| Task::ForInitializer
			| Task::ForUpdate
			| Task::ForBodyStart
			| Task::Index
			| Task::Terminator
				if symbol == Token::Comma =>
			{
				self.continue_sequence(token)?;
			}
			Task::ControlTest => {
				self.expect(Token::RightParen)?;
				let tracks = self.tracks_completion();
				self.heap.require(2 + u32::from(tracks))?;
				task.edges[1] = self.append(Op::JumpFalse)?;
				if tracks {
					self.emit_push_completion(task.edges[2] == Id::NONE)?;
				}
				self.push(Task::Statement, 2)?;
				self.replace(id, task, Task::ControlBody, 0);
			}
			Task::ControlBody if task.edges[2] != Id::NONE => {
				let tracks = self.tracks_completion();
				self.heap.require(4 + u32::from(tracks))?;
				if tracks {
					self.append(Op::MergeCompletion)?;
				}
				self.close_loop(task, task.edges[2])?;
			}
			Task::ControlBody if symbol == Token::Else => {
				let tracks = self.tracks_completion();
				self.heap.require(3 + 2 * u32::from(tracks))?;
				if tracks {
					self.append(Op::MergeCompletion)?;
				}
				let jump = self.append(Op::Jump)?;
				let start = self.append(Op::Nop)?;
				self.patch(task.edges[1], start);
				if tracks {
					self.emit_push_completion(true)?;
				}
				task.edges[1] = jump;
				self.consume(token);
				self.push(Task::Statement, 2)?;
				self.replace(id, task, Task::Alternate, 0);
			}
			Task::ControlBody => {
				let tracks = self.tracks_completion();
				if tracks {
					self.heap.require(4)?;
					self.append(Op::MergeCompletion)?;
					let jump = self.append(Op::Jump)?;
					let missing = self.append(Op::SetCompletionUndefined)?;
					let end = self.append(Op::Nop)?;
					self.patch(task.edges[1], missing);
					self.patch(jump, end);
				} else {
					self.heap.require(1)?;
					let end = self.append(Op::Nop)?;
					self.patch(task.edges[1], end);
				}
				self.pop(task);
			}
			Task::Alternate => {
				let tracks = self.tracks_completion();
				self.heap.require(1 + u32::from(tracks))?;
				if tracks {
					self.append(Op::MergeCompletion)?;
				}
				let end = self.append(Op::Nop)?;
				self.patch(task.edges[1], end);
				self.pop(task);
			}
			Task::SwitchHead => {
				self.expect(Token::LeftParen)?;
				self.push(Task::Expression, 0)?;
				self.replace(id, task, Task::SwitchSelector, 0);
			}
			Task::SwitchSelector => {
				self.expect(Token::RightParen)?;
				self.expect(Token::LeftBrace)?;
				self.heap.require(3)?;
				self.enter_scope(&mut task)?;
				task.edges[SWITCH_ENTRY] = self.append(Op::EnterSwitch)?;
				self.state
					.set_word(SWITCH_DEPTH, self.state.word(SWITCH_DEPTH) + 1);
				self.replace(id, task, Task::SwitchClause, 0);
			}
			Task::SwitchClause => {
				let previous_miss = task.edges[SWITCH_MISS];
				let next_clause = match symbol {
					Token::Case => {
						self.heap.require(2)?;
						let guard = self.append(Op::BeginSwitchCase)?;
						task.edges[SWITCH_CASE_GUARD] = guard;
						self.consume(token);
						self.push(Task::Expression, 0)?;
						self.replace(id, task, Task::SwitchCaseTest, 0);
						guard
					}
					Token::Default if task.data[HAS_SWITCH_DEFAULT] == 0 => {
						self.consume(token);
						self.expect(Token::Colon)?;
						let default = self.append(Op::SwitchDefault)?;
						task.edges[SWITCH_MISS] = default;
						task.data[HAS_SWITCH_DEFAULT] = 1;
						self.replace(id, task, Task::SwitchBody, 0);
						default
					}
					Token::RightBrace => {
						let tracks = self.tracks_completion();
						self.heap.require(2 + u32::from(tracks))?;
						let finish = self.append(Op::FinishSwitch)?;
						let exit = self.emit(
							Op::CloseScope,
							self.current_scope(),
							Value::Undefined,
						)?;
						self.patch(task.edges[SWITCH_ENTRY], exit);
						if tracks {
							self.append(Op::MergeCompletion)?;
						}
						self.leave_scope(task.edges[1]);
						self.state.set_word(
							SWITCH_DEPTH,
							self.state.word(SWITCH_DEPTH) - 1,
						);
						self.consume(token);
						self.pop(task);
						finish
					}
					_ => return Err(CompileError::Syntax(token.word(4))),
				};
				if previous_miss != Id::NONE {
					self.patch(previous_miss, next_clause);
				}
			}
			Task::SwitchCaseTest => {
				self.expect(Token::Colon)?;
				self.heap.require(3)?;
				self.append(Op::StrictEqual)?;
				task.edges[SWITCH_MISS] = self.append(Op::MatchSwitchCase)?;
				let body = self.append(Op::Nop)?;
				self.patch(task.edges[SWITCH_CASE_GUARD], body);
				task.edges[SWITCH_CASE_GUARD] = Id::NONE;
				self.replace(id, task, Task::SwitchBody, 0);
			}
			Task::SwitchBody => {
				if matches!(
					symbol,
					Token::Case | Token::Default | Token::RightBrace
				) {
					self.replace(id, task, Task::SwitchClause, 0);
				} else {
					self.push(Task::Statement, 1)?;
				}
			}
			Task::DoWhileTest => {
				self.expect(Token::While)?;
				self.expect(Token::LeftParen)?;
				let tracks = self.tracks_completion();
				self.heap.require(2 + u32::from(tracks))?;
				if tracks {
					self.append(Op::MergeCompletion)?;
				}
				let test = self.append(Op::Nop)?;
				self.set_continue_target(task.edges[3], test);
				self.push(Task::Expression, 0)?;
				self.replace(id, task, Task::DoWhileEnd, 0);
			}
			Task::DoWhileEnd => {
				self.expect(Token::RightParen)?;
				if self.token().data[0] == Token::Semicolon as u8 {
					self.consume(self.token());
				}
				self.heap.require(4)?;
				task.edges[1] = self.append(Op::JumpFalse)?;
				self.close_loop(task, task.edges[2])?;
			}
			Task::ForStart
				if let Some((name, enumeration)) =
					self.iteration_target(token) =>
			{
				if task.data[FOR_AWAIT] != 0 && enumeration {
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.start_iteration_header(
					id,
					task,
					token,
					name,
					enumeration,
				)?;
			}
			Task::ForStart
				if let Some((separator, enumeration)) =
					self.expression_iteration_target() =>
			{
				if task.data[FOR_AWAIT] != 0 && enumeration {
					return Err(CompileError::Syntax(token.word(4)));
				}
				let head = self.state.edges[TOKEN];
				self.state.edges[TOKEN] = separator;
				self.start_expression_iteration_header(
					id,
					task,
					head,
					enumeration,
				)?;
			}
			Task::ForStart if task.data[FOR_AWAIT] != 0 => {
				return Err(CompileError::Syntax(token.word(4)));
			}
			Task::IterationHead => {
				let pattern = task.data[FOR_PATTERN] == 1;
				self.heap.require(1 + 2 * u32::from(pattern))?;
				if !self.iteration_separator(token) {
					return Err(CompileError::Syntax(token.word(4)));
				}
				if pattern {
					let skip = task.edges[3];
					task.edges[3] = self.heap.read(skip).edges[0];
					task.edges[4] = self.append(Op::Jump)?;
					let source = self.append(Op::Nop)?;
					self.patch(skip, source);
				}
				self.consume(token);
				self.push(Task::Expression, 0)?;
				self.replace(id, task, Task::IterationSource, arg);
			}
			Task::IterationTarget => self.finish_iteration_target(id, task)?,
			Task::IterationSource => {
				if symbol == Token::Comma && task.data[FOR_IN] != 0 {
					self.continue_sequence(token)?;
				} else {
					self.start_iteration_body(id, task, arg)?;
				}
			}
			Task::IterationBody => self.finish_iteration(task)?,
			Task::ForStart if symbol == Token::Semicolon => {
				self.consume(token);
				self.open_loop(&mut task, 0)?;
				self.replace(id, task, Task::ForCondition, 0);
			}
			Task::ForStart
				if matches!(symbol, Token::Let | Token::Const | Token::Var) =>
			{
				self.start_for_declaration(id, task, token)?;
			}
			Task::ForDeclarationHeader => {
				task.data[LOOP_CLONES] = arg;
				self.open_loop(&mut task, 0)?;
				self.replace(id, task, Task::ForCondition, 0);
			}
			Task::ForLexicalExit => {
				self.emit(Op::CloseScope, task.edges[2], Value::Undefined)?;
				self.leave_scope(task.edges[1]);
				self.pop(task);
			}
			Task::ForStart => {
				self.push_expression(0, true)?;
				self.replace(id, task, Task::ForInitializer, 0);
			}
			Task::ForInitializer => {
				self.expect(Token::Semicolon)?;
				self.heap.require(3)?;
				self.append(Op::Drop)?;
				self.open_loop(&mut task, 0)?;
				self.replace(id, task, Task::ForCondition, 0);
			}
			Task::ForCondition => {
				if symbol == Token::Semicolon {
					self.emit(Op::Push, Id::NONE, Value::Boolean(true))?;
				} else {
					self.push(Task::Expression, 0)?;
				}
				self.replace(id, task, Task::ForUpdate, 0);
			}
			Task::ForUpdate => {
				self.expect(Token::Semicolon)?;
				let update = self.token().data[0] != Token::RightParen as u8;
				self.heap.require(3 + u32::from(update))?;
				task.edges[1] = self.append(Op::JumpFalse)?;
				task.edges[4] = self.append(Op::Jump)?;
				let start = self.append(if task.data[LOOP_CLONES] != 0 {
					Op::CloneLoopScope
				} else {
					Op::Nop
				})?;
				self.set_continue_target(task.edges[3], start);
				if update {
					self.push(Task::Expression, 0)?;
				}
				self.replace(id, task, Task::ForBodyStart, u8::from(update));
			}
			Task::ForBodyStart => {
				self.expect(Token::RightParen)?;
				let tracks = self.tracks_completion();
				self.heap
					.require(3 + u32::from(arg != 0) + u32::from(tracks))?;
				if arg != 0 {
					self.append(Op::Drop)?;
				}
				self.emit(Op::Jump, task.edges[2], Value::Undefined)?;
				let body = self.append(Op::Nop)?;
				self.patch(task.edges[4], body);
				if tracks {
					self.emit_push_completion(false)?;
				}
				self.push(Task::Statement, 2)?;
				self.replace(id, task, Task::ForBodyEnd, 0);
			}
			Task::ForBodyEnd => {
				let update = self.heap.read(task.edges[3]).edges[2];
				let tracks = self.tracks_completion();
				self.heap.require(4 + u32::from(tracks))?;
				if tracks {
					self.append(Op::MergeCompletion)?;
				}
				self.close_loop(task, update)?;
			}
			Task::ModuleImport if symbol == Token::Name => {
				self.heap.require(5)?;
				task.edges[2] = crate::module::prepare_import(
					self.heap,
					self.scope_context().edges[OWNER],
				)?;
				let mut remote = Record::new(Kind::Token);
				remote.data[0] = Token::Default as u8;
				remote.edges[1] =
					syntax::store_source(self.heap, "default", 0)?;
				remote.set_word(8, 7);
				remote.set_word(4, token.word(4));
				let remote = self.heap.allocate(remote)?;
				self.declare_import_local(task.edges[2], remote, token)?;
				self.replace(id, task, Task::ImportAfterDefault, 0);
			}
			Task::ModuleImport
				if matches!(symbol, Token::LeftBrace | Token::Multiply) =>
			{
				task.edges[2] = crate::module::prepare_import(
					self.heap,
					self.scope_context().edges[OWNER],
				)?;
				self.import_clause(id, task)?;
			}
			Task::ImportAfterDefault if symbol == Token::Comma => {
				self.consume(token);
				self.import_clause(id, task)?;
			}
			Task::ImportAfterDefault => {
				self.replace(id, task, Task::ImportFrom, 0);
			}
			Task::ImportNamespace => {
				if !syntax::keyword(self.heap, token, b"as") {
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.consume(token);
				self.declare_import_local(
					task.edges[2],
					Id::NONE,
					self.token(),
				)?;
				self.replace(id, task, Task::ImportFrom, 0);
			}
			Task::ModuleImport => {
				self.heap.require(3)?;
				task.edges[2] = crate::module::prepare_import(
					self.heap,
					self.scope_context().edges[OWNER],
				)?;
				self.start_import_specifier(id, task)?;
			}
			Task::ImportList => match arg {
				0 if symbol == Token::RightBrace => {
					self.consume(token);
					self.replace(id, task, Task::ImportFrom, 0);
				}
				0 if symbol.identifier_name() => {
					task.edges[3] = self.state.edges[TOKEN];
					self.consume(token);
					self.replace(id, task, Task::ImportList, 1);
				}
				0 if symbol == Token::String => {
					self.start_quoted_module_name(QUOTED_IMPORT_NAME, token)?;
				}
				1 if symbol == Token::Name
					&& syntax::keyword(self.heap, token, b"as") =>
				{
					self.consume(token);
					self.replace(id, task, Task::ImportList, 2);
				}
				1 | 2 => {
					let local = if arg == 1 {
						self.heap.read(task.edges[3])
					} else {
						token
					};
					self.declare_import_local(
						task.edges[2],
						task.edges[3],
						local,
					)?;
					task.edges[3] = Id::NONE;
					self.replace(id, task, Task::ImportList, 3);
				}
				3 if symbol == Token::Comma => {
					self.consume(token);
					self.replace(id, task, Task::ImportList, 0);
				}
				3 if symbol == Token::RightBrace => {
					self.consume(token);
					self.replace(id, task, Task::ImportFrom, 0);
				}
				_ => return Err(CompileError::Syntax(token.word(4))),
			},
			Task::ImportFrom => {
				if symbol != Token::Name
					|| !syntax::keyword(self.heap, token, b"from")
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.consume(token);
				self.start_import_specifier(id, task)?;
			}
			Task::QuotedModuleName => self.quoted_module_name(id, task, arg)?,
			Task::ImportSpecifier => {
				if let Some(specifier) =
					self.decode_text_step(task.edges[4], task.word(4))?
				{
					if symbol == Token::With {
						self.consume(token);
						self.expect(Token::LeftBrace)?;
						task.edges[1] =
							module::prepare_attributes(self.heap, specifier)?;
						task.edges[4] = Id::NONE;
						self.replace(id, task, Task::ImportAttribute, 0);
					} else {
						self.finish_import(task, specifier)?;
					}
				}
			}
			Task::ImportAttribute if symbol == Token::RightBrace => {
				self.consume(token);
				self.finish_import(task, task.edges[1])?;
			}
			Task::ImportAttribute => {
				task.edges[4] = if symbol == Token::String {
					text::literal(self.heap, token)?
				} else if symbol.identifier_name() {
					text::identifier(self.heap, token)?
				} else {
					return Err(CompileError::Syntax(token.word(4)));
				};
				self.consume(token);
				self.expect(Token::Colon)?;
				task.set_word(8, token.word(4));
				self.replace(id, task, Task::ImportAttributeKey, 0);
			}
			Task::ImportAttributeKey => {
				if let Some(key) =
					self.decode_text_step(task.edges[4], task.word(8))?
				{
					self.expect(Token::String)?;
					task.edges[3] = key;
					task.edges[4] = text::literal(self.heap, token)?;
					task.set_word(12, token.word(4));
					self.replace(id, task, Task::ImportAttributeValue, 0);
				}
			}
			Task::ImportAttributeValue => {
				if let Some(value) =
					self.decode_text_step(task.edges[4], task.word(12))?
				{
					let mut attribute = Record::new(Kind::ImportAttribute);
					attribute.edges[module::NEXT_ATTRIBUTE] =
						self.heap.read(task.edges[1]).edges
							[module::FIRST_ATTRIBUTE];
					attribute.edges[module::ATTRIBUTE_KEY] = task.edges[3];
					attribute.edges[module::ATTRIBUTE_VALUE] = value;
					task.edges[3] = self.heap.allocate(attribute)?;
					task.edges[4] = Id::NONE;
					self.replace(id, task, Task::ImportAttributeCheck, 0);
				}
			}
			Task::ImportAttributeCheck => {
				self.check_import_attribute(id, task)?
			}
			Task::ModuleExport
				if matches!(
					symbol,
					Token::Let | Token::Const | Token::Var | Token::Function
				) =>
			{
				self.consume(token);
				task.data[VAR_STATEMENT] = u8::from(symbol == Token::Var);
				let flags = lexical::EXPORTED
					| match symbol {
						Token::Const => lexical::CONSTANT,
						Token::Function => lexical::HOISTED_FUNCTION,
						_ => 0,
					};
				self.replace(id, task, Task::DeclarationName, flags);
			}
			Task::ModuleExport
				if symbol == Token::Name
					&& let Some(function) =
						self.async_function_after(token) =>
			{
				self.consume(function);
				self.replace(
					id,
					task,
					Task::DeclarationName,
					lexical::EXPORTED
						| lexical::HOISTED_FUNCTION
						| lexical::ASYNC_FUNCTION,
				);
			}
			Task::ModuleExport if symbol == Token::Default => {
				task.data[DEFAULT_EXPORT] = 1;
				let following = self.heap.read(token.edges[0]);
				let class = following.data[0] == Token::Class as u8;
				let declaration = if class {
					task.data[CLASS_DECLARATION] = 1;
					Some((following, 0))
				} else if following.data[0] == Token::Function as u8 {
					Some((following, lexical::HOISTED_FUNCTION))
				} else {
					self.async_function_after(following).map(|function| {
						(
							function,
							lexical::HOISTED_FUNCTION | lexical::ASYNC_FUNCTION,
						)
					})
				};
				if let Some((keyword, flags)) = declaration
					&& let first = self.heap.read(keyword.edges[0])
					&& let name =
						if !class && first.data[0] == Token::Multiply as u8 {
							first.edges[0]
						} else {
							keyword.edges[0]
						}
					&& self.heap.read(name).data[0] == Token::Name as u8
				{
					let exported = self.state.edges[TOKEN];
					self.add_export_alias(name, exported)?;
					self.consume(keyword);
					task.data[DEFAULT_EXPORT] = 0;
					self.replace(id, task, Task::DeclarationName, flags);
					return Ok(());
				}
				let flags = lexical::EXPORTED
					| declaration
						.filter(|_| !class)
						.map_or(lexical::CONSTANT, |(_, flags)| flags);
				self.declare_name(id, task, token, flags)?;
				if let Some((keyword, _)) = declaration {
					self.consume(keyword);
				}
			}
			Task::ModuleExport if symbol == Token::Multiply => {
				self.consume(token);
				let alias = self.token();
				if syntax::keyword(self.heap, alias, b"from") {
					self.heap.require(3)?;
					let import = module::prepare_import(
						self.heap,
						self.scope_context().edges[OWNER],
					)?;
					let mut record = self.heap.read(import);
					record.data[module::EXPORT_STAR] = 1;
					self.heap.write(import, record);
					task.edges[2] = import;
					self.consume(alias);
					self.start_import_specifier(id, task)?;
					return Ok(());
				}
				if !syntax::keyword(self.heap, alias, b"as") {
					return Err(CompileError::Syntax(alias.word(4)));
				}
				self.consume(alias);
				let name = self.token();
				let symbol = Token::decode(name.data[0]).unwrap();
				if symbol == Token::String {
					self.start_quoted_module_name(
						QUOTED_EXPORT_NAMESPACE,
						name,
					)?;
					return Ok(());
				}
				if !symbol.identifier_name() {
					return Err(CompileError::Syntax(name.word(4)));
				}
				let name_id = self.state.edges[TOKEN];
				self.export_namespace_alias(id, task, name_id)?;
				self.consume(name);
			}
			Task::ModuleExport if symbol == Token::Class => {
				self.consume(token);
				task.data[CLASS_DECLARATION] = 1;
				self.replace(
					id,
					task,
					Task::DeclarationName,
					lexical::EXPORTED,
				);
			}
			Task::ModuleExport => {
				self.expect(Token::LeftBrace)?;
				self.replace(id, task, Task::ExportList, 0);
			}
			Task::ExportList => match (arg, symbol) {
				(0 | 3, Token::RightBrace) => {
					self.consume(token);
					self.replace(id, task, Task::ExportFinish, 0);
				}
				(0, symbol) if symbol.identifier_name() => {
					task.edges[3] = self.state.edges[TOKEN];
					self.consume(token);
					self.replace(id, task, Task::ExportList, 1);
				}
				(0, Token::String) => {
					self.start_quoted_module_name(QUOTED_EXPORT_SOURCE, token)?;
				}
				(1, Token::Name)
					if syntax::keyword(self.heap, token, b"as") =>
				{
					self.consume(token);
					self.replace(id, task, Task::ExportList, 2);
				}
				(1, _) => {
					let exported = task.edges[3];
					self.queue_export(&mut task, exported)?;
					self.replace(id, task, Task::ExportList, 3);
				}
				(2, symbol) if symbol.identifier_name() => {
					self.queue_export(&mut task, self.state.edges[TOKEN])?;
					self.consume(token);
					self.replace(id, task, Task::ExportList, 3);
				}
				(2, Token::String) => {
					self.start_quoted_module_name(QUOTED_EXPORT_NAME, token)?;
				}
				(3, Token::Comma) => {
					self.consume(token);
					self.replace(id, task, Task::ExportList, 0);
				}
				_ => return Err(CompileError::Syntax(token.word(4))),
			},
			Task::ExportFinish
				if symbol == Token::Name
					&& syntax::keyword(self.heap, token, b"from") =>
			{
				task.edges[1] = task.edges[2];
				task.edges[3] = crate::module::prepare_import(
					self.heap,
					self.scope_context().edges[OWNER],
				)?;
				self.consume(token);
				self.replace(id, task, Task::ExportFrom, 0);
			}
			Task::ExportFinish => {
				if arg != 0 {
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.module_terminator()?;
				self.attach_exports(task.edges[2], task.edges[4]);
				self.pop(task);
			}
			Task::ExportFrom if task.edges[1] != Id::NONE => {
				task.edges[1] =
					self.declare_reexport(task.edges[3], task.edges[1])?;
				self.heap.write(id, task);
			}
			Task::ExportFrom => {
				self.heap.require(2)?;
				self.attach_exports(task.edges[2], task.edges[4]);
				task.edges[2] = task.edges[3];
				task.edges[3] = Id::NONE;
				self.start_import_specifier(id, task)?;
			}
			Task::DeclarationName
				if symbol == Token::Multiply
					&& arg & lexical::HOISTED_FUNCTION != 0
					&& task.data[FUNCTION_GENERATOR] == 0 =>
			{
				self.consume(token);
				task.data[FUNCTION_GENERATOR] = 1;
				self.heap.write(id, task);
			}
			Task::DeclarationName
				if matches!(symbol, Token::LeftBrace | Token::LeftBracket)
					&& arg
						& (lexical::IMPORTED
							| lexical::PARAMETER
							| lexical::CATCH
							| lexical::HOISTED_FUNCTION)
						== 0
					&& task.data[CLASS_DECLARATION] == 0
					&& task.data[DEFAULT_EXPORT] == 0
					&& task.data[FOR_HEADER] != 2 =>
			{
				self.start_binding_pattern(id, task, token, arg)?;
			}
			Task::DeclarationName => self.declare_name(id, task, token, arg)?,
			Task::AssignmentBindingName => {
				let Some(next) = self.heap.get(token.edges[0]) else {
					return Err(CompileError::Syntax(token.word(4)));
				};
				let simple = symbol == Token::Name
					&& matches!(
						Token::decode(next.data[0]),
						Some(
							Token::Assign
								| Token::Comma
								| Token::RightBrace
								| Token::RightBracket
						)
					);
				if task.data[BINDING_SHORTHAND] == 0 && !simple {
					self.heap.require(2)?;
					let extraction = task.edges[4];
					let mut delayed = self.heap.read(extraction);
					delayed.edges[0] = Id::NONE;
					task.edges[4] = self.heap.allocate(delayed)?;
					self.disable(extraction);
					self.push(Task::Expression, UNARY_PRECEDENCE + 1)?;
					self.replace(id, task, Task::AssignmentBindingReference, 0);
					return Ok(());
				}
				if symbol != Token::Name
					|| syntax::matches_text(self.heap, token, b"eval")
					|| syntax::matches_text(self.heap, token, b"arguments")
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				let setter = Self::named_instruction(Op::SetName, token);
				self.consume(token);
				self.write_binding_assignment(id, task, setter, next)?;
			}
			Task::AssignmentBindingReference => {
				self.binding_reference(id, task, token)?;
			}
			Task::AssignmentBindingDefault => {
				let setter = self.heap.read(task.edges[1]);
				if setter.data[0] != Op::SetName as u8
					|| !self.infer_name(Name::from_instruction(setter))?
				{
					self.finish_binding_assignment(task, setter)?;
				}
			}
			Task::ObjectBindingKey => match symbol {
				Token::RightBrace => {
					self.finish_binding_pattern(id, task, arg, false)?
				}
				Token::Ellipsis => {
					self.heap.require(2)?;
					self.consume(token);
					let name = self.token();
					let assignment = task.data[BINDING_ASSIGNMENT] != 0;
					if !assignment && name.data[0] != Token::Name as u8 {
						return Err(CompileError::Syntax(name.word(4)));
					}
					let mut require = self.heap.read(task.edges[2]);
					require.data[1] = 1;
					self.heap.write(task.edges[2], require);
					let extract = self.append(Op::BindingRestValue)?;
					self.push(Self::binding_name_task(task), arg)?;
					let child = self.state.edges[TOP];
					let mut binding = self.heap.read(child);
					binding.data[VAR_STATEMENT] = task.data[VAR_STATEMENT];
					binding.data[BINDING_ELEMENT] = 2;
					if assignment {
						binding.edges[4] = extract;
					}
					self.heap.write(child, binding);
					self.replace(id, task, Task::ObjectBindingRestEnd, arg);
				}
				Token::LeftBracket => {
					self.heap.require(2)?;
					self.append(Op::BindingReceiver)?;
					self.consume(token);
					self.push(Task::Expression, 0)?;
					self.replace(id, task, Task::ObjectBindingComputed, arg);
				}
				Token::String => {
					task.edges[4] = text::literal(self.heap, token)?;
					task.set_word(4, token.word(4));
					self.consume(token);
					self.replace(id, task, Task::ObjectBindingString, arg);
				}
				Token::Number => {
					self.heap.require(8)?;
					self.consume(token);
					self.expect(Token::Colon)?;
					self.append(Op::BindingReceiver)?;
					let number =
						Value::Number(f64::from_bits(token.number(16)));
					self.emit(Op::Push, Id::NONE, number)?;
					self.append(Op::ToPropertyKey)?;
					self.append(Op::TrackBindingKey)?;
					self.append(Op::GetIndex)?;
					self.binding_value(
						id,
						task,
						arg,
						Task::ObjectBindingAfter,
					)?;
				}
				_ if symbol.identifier_name() => {
					self.heap.require(6)?;
					let colon = self.heap.read(token.edges[0]);
					task.data[BINDING_SHORTHAND] =
						u8::from(colon.data[0] != Token::Colon as u8);
					if colon.data[0] == Token::Colon as u8 {
						self.consume(colon);
					} else if symbol != Token::Name {
						return Err(CompileError::Syntax(token.word(4)));
					}
					self.append(Op::BindingReceiver)?;
					self.emit_name(Op::TrackBindingName, token)?;
					self.emit_name(Op::GetProperty, token)?;
					self.binding_value(
						id,
						task,
						arg,
						Task::ObjectBindingAfter,
					)?;
				}
				_ => return Err(CompileError::Syntax(token.word(4))),
			},
			Task::ObjectBindingComputed => {
				self.heap.require(6)?;
				self.expect(Token::RightBracket)?;
				self.expect(Token::Colon)?;
				self.append(Op::ToPropertyKey)?;
				self.append(Op::TrackBindingKey)?;
				self.append(Op::GetIndex)?;
				self.binding_value(id, task, arg, Task::ObjectBindingAfter)?;
			}
			Task::ObjectBindingString => {
				let Some(key) =
					self.decode_text_step(task.edges[4], task.word(4))?
				else {
					return Ok(());
				};
				self.heap.require(7)?;
				self.expect(Token::Colon)?;
				self.append(Op::BindingReceiver)?;
				self.emit(Op::PushText, key, Value::Undefined)?;
				self.append(Op::TrackBindingKey)?;
				self.append(Op::GetIndex)?;
				task.edges[4] = Id::NONE;
				self.binding_value(id, task, arg, Task::ObjectBindingAfter)?;
			}
			Task::ObjectBindingAfter => match symbol {
				Token::RightBrace => {
					self.finish_binding_pattern(id, task, arg, false)?
				}
				Token::Comma => {
					self.consume(token);
					self.replace(id, task, Task::ObjectBindingKey, arg);
				}
				_ => return Err(CompileError::Syntax(token.word(4))),
			},
			Task::ObjectBindingRestEnd => {
				self.finish_binding_pattern(id, task, arg, false)?
			}

			Task::ArrayBindingValue if symbol == Token::RightBracket => {
				self.finish_binding_pattern(id, task, arg, true)?;
			}
			Task::ArrayBindingValue if symbol == Token::Comma => {
				self.append(Op::SkipBindingValue)?;
				self.consume(token);
			}
			Task::ArrayBindingValue if symbol == Token::Ellipsis => {
				self.heap.require(4)?;
				self.append(Op::TakeBindingRest)?;
				self.consume(token);
				self.binding_value(id, task, arg, Task::ArrayBindingRestEnd)?;
			}
			Task::ArrayBindingValue => {
				self.heap.require(4)?;
				self.append(Op::NextBindingValue)?;
				self.binding_value(id, task, arg, Task::ArrayBindingAfter)?;
			}
			Task::ArrayBindingAfter => match symbol {
				Token::RightBracket => {
					self.finish_binding_pattern(id, task, arg, true)?
				}
				Token::Comma => {
					self.consume(token);
					self.replace(id, task, Task::ArrayBindingValue, arg);
				}
				_ => return Err(CompileError::Syntax(token.word(4))),
			},
			Task::ArrayBindingRestEnd => {
				self.finish_binding_pattern(id, task, arg, true)?
			}
			Task::NestedBindingInitializer => {
				let start = task.edges[3];
				if symbol == Token::Assign {
					if task.data[BINDING_CONTINUATION]
						== Task::ArrayBindingRestEnd as u8
					{
						return Err(CompileError::Syntax(token.word(4)));
					}
					self.heap.require(3)?;
					task.edges[3] = self.append(Op::Jump)?;
					let gate = self.emit(
						Op::BindingDefault,
						task.edges[4],
						Value::Undefined,
					)?;
					self.patch(start, gate);
					self.consume(token);
					self.push(Task::Expression, 0)?;
					self.replace(id, task, Task::NestedBindingDefault, arg);
				} else {
					self.disable(start);
					task.edges[3..].fill(Id::NONE);
					let after =
						Task::decode(task.data[BINDING_CONTINUATION]).unwrap();
					self.replace(id, task, after, arg);
				}
			}
			Task::NestedBindingDefault => {
				self.heap.require(2)?;
				self.emit(Op::Jump, task.edges[4], Value::Undefined)?;
				let after = self.append(Op::Nop)?;
				self.patch(task.edges[3], after);
				task.edges[3..].fill(Id::NONE);
				let after =
					Task::decode(task.data[BINDING_CONTINUATION]).unwrap();
				self.replace(id, task, after, arg);
			}
			Task::BindingPatternSource => {
				let assignment = task.data[BINDING_ASSIGNMENT] != 0;
				self.heap.require(2 + 2 * u32::from(assignment))?;
				if assignment {
					self.append(Op::GetValue)?;
					self.append(Op::Duplicate)?;
				}
				self.emit(Op::Jump, task.edges[2], Value::Undefined)?;
				let end = self.append(Op::Nop)?;
				self.patch(task.edges[3], end);
				if assignment {
					self.pop(task);
				} else {
					task.edges[1..].fill(Id::NONE);
					self.finish_declaration(id, task, arg, false)?;
				}
			}
			Task::DeclarationCheck => self.check_declaration(id, task, arg)?,
			Task::DeclarationCompare => {
				self.compare_declaration(id, task, arg)?
			}
			Task::DeclarationValue if task.data[FOR_HEADER] == 2 => {
				let parent_id = task.edges[0];
				let mut parent = self.heap.read(parent_id);
				if parent.data[1] >= FOR_ITERATION_LET {
					parent.edges[4] = task.edges[1];
					self.heap.write(parent_id, parent);
				}
				self.pop(task);
			}
			Task::DeclarationValue if task.data[BINDING_ELEMENT] != 0 => {
				if symbol == Token::Assign {
					if task.data[BINDING_ELEMENT] == 2 {
						return Err(CompileError::Syntax(token.word(4)));
					}
					self.heap.require(2)?;
					task.edges[2] = self.append(Op::BindingDefault)?;
					self.consume(token);
					self.push(Task::Expression, 0)?;
					self.replace(id, task, Task::BindingDefaultEnd, arg);
				} else {
					self.emit(Op::Initialize, task.edges[1], Value::Undefined)?;
					self.pop(task);
				}
			}
			Task::BindingDefaultEnd => {
				if self.infer_declaration_name(task.edges[1])? {
					return Ok(());
				}
				let binding =
					self.emit(Op::Initialize, task.edges[1], Value::Undefined)?;
				self.patch(task.edges[2], binding);
				self.pop(task);
			}
			Task::DeclarationValue if arg & lexical::CATCH != 0 => {
				self.emit(Op::Initialize, task.edges[1], Value::Undefined)?;
				self.pop(task);
			}
			Task::DeclarationValue if arg & lexical::HOISTED_FUNCTION != 0 => {
				self.heap.require(3)?;
				let declaration = task.edges[1];
				task.edges[4] = declaration;
				task.edges[1] = Id::NONE;
				task.data[FUNCTION_ASYNC] =
					u8::from(arg & lexical::ASYNC_FUNCTION != 0);
				self.replace(id, task, Task::FunctionStart, 0);
				self.schedule_function_name(
					declaration,
					Name::from_declaration(self.heap.read(declaration)),
					b"",
				)?;
			}
			Task::DeclarationValue if task.data[CLASS_DECLARATION] != 0 => {
				let name = (task.data[DEFAULT_EXPORT] == 0).then(|| {
					Name::from_declaration(self.heap.read(task.edges[1]))
				});
				self.begin_class(id, task, 0, name)?;
			}
			Task::DeclarationValue if task.data[DEFAULT_EXPORT] != 0 => {
				self.push(Task::Expression, 0)?;
				self.replace(id, task, Task::DeclarationEnd, arg);
			}
			Task::DeclarationValue if arg & lexical::PARAMETER != 0 => {
				let parent = task.edges[0];
				let mut function = self.heap.read(parent);
				let default = symbol == Token::Assign;
				if default
					&& (function.data[3] == REST_END
						|| function.edges[1] == Id::NONE)
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.heap.require(1 + u32::from(default))?;
				let bind = self.emit(
					Op::BindParameter,
					task.edges[1],
					Value::Undefined,
				)?;
				if default {
					function.data[PARAMETER_DEFAULTS] = 1;
					self.heap.write(parent, function);
					self.consume(token);
					self.push(Task::Expression, 0)?;
					task.edges[2] = bind;
					self.replace(id, task, Task::ParameterDefault, arg);
				} else {
					self.pop(task);
				}
			}
			Task::DeclarationValue if arg & lexical::IMPORTED != 0 => {
				self.pop(task)
			}
			Task::ParameterDefault => {
				if self.infer_declaration_name(task.edges[1])? {
					return Ok(());
				}
				self.heap.require(2)?;
				self.emit(Op::Initialize, task.edges[1], Value::Undefined)?;
				let end = self.append(Op::Nop)?;
				let mut bind = self.heap.read(task.edges[2]);
				bind.edges[2] = end;
				self.heap.write(task.edges[2], bind);
				self.pop(task);
			}
			Task::DeclarationValue => {
				if symbol == Token::Assign {
					self.push_expression(0, task.data[FOR_HEADER] == 1)?;
					self.consume(token);
					self.replace(id, task, Task::DeclarationEnd, arg);
				} else if arg & lexical::CONSTANT == 0 {
					let initialize = task.data[VAR_STATEMENT] == 0;
					if initialize {
						self.heap.require(2)?;
						self.emit(Op::Push, Id::NONE, Value::Undefined)?;
					}
					self.finish_declaration(id, task, arg, initialize)?;
				} else {
					return Err(CompileError::Syntax(token.word(4)));
				}
			}
			Task::DeclarationEnd => {
				if !self.infer_declaration_name(task.edges[1])? {
					self.finish_declaration(id, task, arg, true)?;
				}
			}
			Task::Terminator => {
				if symbol != Token::Semicolon
					&& !matches!(symbol, Token::End | Token::RightBrace)
					&& token.data[1] == 0
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				let op = Op::decode(arg).unwrap();
				if op == Op::Return && self.async_generator() {
					self.heap.require(2)?;
					self.append(Op::Await)?;
				}
				self.append(op)?;
				if symbol == Token::Semicolon {
					self.consume(token);
				}
				self.pop(task);
			}
			Task::Expression => {
				match symbol {
					Token::PrivateName => {
						if arg > 13
							|| task.data[EXPRESSION_NO_IN] != 0
							|| self.heap.read(token.edges[0]).data[0]
								!= Token::In as u8
						{
							return Err(CompileError::Syntax(token.word(4)));
						}
						self.use_private_name(self.state.edges[TOKEN])?;
						self.consume(token);
						self.replace(id, task, Task::Infix, arg);
					}
					Token::LeftParen if arg == 0 => {
						task.edges[3] = token.edges[0];
						self.replace(id, task, Task::ArrowLookahead, arg);
					}
					Token::LeftParen => {
						self.push(Task::Expression, 0)?;
						self.replace(id, task, Task::Group, arg);
					}
					Token::New
						if self.heap.read(token.edges[0]).data[0]
							== Token::Dot as u8 =>
					{
						let name = self
							.heap
							.read(self.heap.read(token.edges[0]).edges[0]);
						if self.state.data[FUNCTION_CONTEXT] & HAS_NEW_TARGET
							== 0
							|| !syntax::keyword(self.heap, name, b"target")
						{
							return Err(CompileError::Syntax(token.word(4)));
						}
						self.append(Op::NewTarget)?;
						self.consume(name);
						self.replace(id, task, Task::Infix, arg);
						return Ok(());
					}
					Token::New => {
						self.push(Task::Expression, CONSTRUCTOR_HEAD)?;
						self.replace(id, task, Task::Constructor, arg);
					}
					Token::Reserved
						if self.state.data[FUNCTION_CONTEXT]
							& HAS_SUPER_PROPERTY
							!= 0
							&& syntax::keyword(self.heap, token, b"super")
							&& matches!(
								Token::decode(
									self.heap.read(token.edges[0]).data[0]
								),
								Some(Token::Dot | Token::LeftBracket),
							) =>
					{
						self.consume(token);
						let delimiter = self.token();
						let computed =
							delimiter.data[0] == Token::LeftBracket as u8;
						self.heap.require(1 + u32::from(computed))?;
						let open = self.append(Op::OpenSuperProperty)?;
						let mut instruction = self.heap.read(open);
						instruction.data[1] = u8::from(computed);
						self.heap.write(open, instruction);
						self.consume(delimiter);
						let next = if computed {
							task.data[COMPUTED_SUPER] = 1;
							self.push(Task::Expression, 0)?;
							Task::Index
						} else {
							Task::Property
						};
						self.replace(id, task, next, arg);
						return Ok(());
					}
					Token::Reserved
						if arg < CONSTRUCTOR_HEAD
							&& self.state.data[FUNCTION_CONTEXT]
								& HAS_SUPER_CALL
								!= 0
							&& syntax::keyword(self.heap, token, b"super") =>
					{
						self.consume(token);
						self.expect(Token::LeftParen)?;
						let empty =
							self.token().data[0] == Token::RightParen as u8;
						self.heap.require(if empty { 3 } else { 2 })?;
						self.append(Op::ReadSuperConstructor)?;
						task.data[CALL_SUPER] = 1;
						task.data[3] = 1;
						if empty {
							self.finish_call(id, task, arg, 0)?;
						} else {
							self.start_element(&mut task)?;
							task.set_word(8, 1);
							self.replace(id, task, Task::CallArgument, arg);
						}
						return Ok(());
					}
					Token::String => {
						task.edges[4] = crate::text::literal(self.heap, token)?;
						task.set_word(4, token.word(4));
						self.replace(id, task, Task::StringLiteral, arg);
					}
					Token::TemplateLiteral | Token::TemplateHead => {
						self.start_template_segment(
							id, task, arg, token, false,
						)?;
						return Ok(());
					}
					Token::This => {
						self.append(Op::This)?;
						self.replace(id, task, Task::Infix, arg);
					}
					Token::LeftBracket | Token::LeftBrace
						if arg == 0
							&& syntax::after_delimiter(self.heap, token)
								.is_some_and(|after| {
									after.data[0] == Token::Assign as u8
								}) =>
					{
						task.data[BINDING_ASSIGNMENT] = 1;
						self.start_binding_pattern(id, task, token, arg)?;
						return Ok(());
					}
					Token::LeftBracket => {
						self.append(Op::CreateArray)?;
						self.replace(id, task, Task::ArrayValue, arg);
					}
					Token::LeftBrace => {
						self.append(Op::CreateObject)?;
						task.data[OBJECT_PROTO_STATE] = 0;
						self.replace(id, task, Task::ObjectKey, arg);
					}
					Token::Function => {
						self.replace(id, task, Task::FunctionStart, arg);
					}
					Token::Class => {
						self.replace(id, task, Task::ClassStart, arg)
					}
					Token::Import => {
						self.replace(id, task, Task::DynamicImport, arg);
					}
					Token::Await if self.allows_await() => {
						self.push(Task::Expression, UNARY_PRECEDENCE)?;
						task.data[2] = Op::Await as u8;
						self.replace(id, task, Task::Emit, arg);
					}
					Token::Yield
						if arg == 0
							&& self.state.data[FUNCTION_CONTEXT]
								& GENERATOR_CONTEXT
								!= 0
							&& self.state.data[PARAMETER_CONTEXT] == 0 =>
					{
						let next = self.heap.read(token.edges[0]);
						if next.data[0] == Token::Multiply as u8
							&& next.data[1] == 0
						{
							self.push_expression(
								0,
								task.data[EXPRESSION_NO_IN] != 0,
							)?;
							task.data[2] = Op::YieldDelegate as u8;
							self.replace(id, task, Task::Emit, arg);
							self.consume(next);
							return Ok(());
						} else if next.data[1] != 0
							|| matches!(
								Token::decode(next.data[0]),
								Some(
									Token::End
										| Token::RightBrace
										| Token::RightParen
										| Token::RightBracket
										| Token::Semicolon
										| Token::Comma
										| Token::Colon
								)
							) {
							let asynchronous = self.async_generator();
							self.heap.require(2 + u32::from(asynchronous))?;
							self.append(Op::Push)?;
							if asynchronous {
								self.append(Op::Await)?;
							}
							self.append(Op::Yield)?;
							self.pop(task);
						} else {
							self.push_expression(
								0,
								task.data[EXPRESSION_NO_IN] != 0,
							)?;
							task.data[2] = Op::Yield as u8;
							self.replace(id, task, Task::Emit, arg);
						}
					}
					Token::Name
						if let Some(function) =
							self.async_function_after(token) =>
					{
						task.data[FUNCTION_ASYNC] = 1;
						self.consume(function);
						self.replace(id, task, Task::FunctionStart, arg);
						return Ok(());
					}
					Token::Name => {
						self.check_initializer_reference(token)?;
						let name = self.state.edges[TOKEN];
						let next = self.heap.read(token.edges[0]);
						let async_arrow = arg == 0
							&& next.data[1] == 0
							&& syntax::keyword(self.heap, token, b"async");
						if async_arrow && next.data[0] == Token::LeftParen as u8
						{
							task.edges[3] = next.edges[0];
							task.edges[4] = name;
							self.replace(
								id,
								task,
								Task::AsyncArrowLookahead,
								0,
							);
						} else if async_arrow
							&& next.data[0] == Token::Name as u8
							&& Self::arrow_follows(
								self.heap.read(next.edges[0]),
							) {
							task.edges[3] = token.edges[0];
							task.data[FUNCTION_ASYNC] = 1;
							self.consume(next);
							self.replace(id, task, Task::Name, arg);
							return Ok(());
						} else {
							task.edges[3] = name;
							self.replace(id, task, Task::Name, arg);
						}
					}
					Token::TypeOf => {
						task.edges[1] = self.state.edges[LAST];
						self.push(Task::Expression, UNARY_PRECEDENCE)?;
						self.replace(id, task, Task::TypeOf, arg);
					}
					Token::Delete => {
						self.push(Task::Expression, UNARY_PRECEDENCE)?;
						self.replace(id, task, Task::Delete, arg);
					}
					Token::Increment | Token::Decrement => {
						self.push(Task::Expression, UNARY_PRECEDENCE + 1)?;
						task.data[2] = u8::from(symbol == Token::Decrement);
						task.set_word(8, token.word(4));
						self.replace(id, task, Task::PrefixUpdate, arg);
					}
					Token::Plus
					| Token::Minus
					| Token::Not
					| Token::BitNot
					| Token::Void => {
						let op = match symbol {
							Token::Plus => Op::Positive,
							Token::Minus => Op::Negative,
							Token::Void => Op::Void,
							Token::BitNot => Op::BitNot,
							_ => Op::Not,
						};
						self.push(Task::Expression, UNARY_PRECEDENCE)?;
						task.data[2] = op as u8;
						self.replace(id, task, Task::Emit, arg);
					}
					Token::BigInt => {
						let mut literal = token;
						literal.set_word(8, token.word(8) - 1);
						self.emit_name(Op::BigIntLiteral, literal)?;
						self.replace(id, task, Task::Infix, arg);
					}
					Token::RegExp => {
						let (pattern, _) =
							syntax::regexp_spans(self.heap, token);
						task.edges[3] = self.state.edges[TOKEN];
						task.edges[4] = text::copy_name(self.heap, pattern)?;
						task.data[2] = 0;
						self.replace(id, task, Task::RegExpLiteral, arg);
					}
					_ => {
						let value = match symbol {
							Token::Number => {
								Value::Number(f64::from_bits(token.number(16)))
							}
							Token::True => Value::Boolean(true),
							Token::False => Value::Boolean(false),
							Token::Null => Value::Null,
							_ => {
								return Err(CompileError::Syntax(
									token.word(4),
								));
							}
						};
						self.emit(Op::Push, Id::NONE, value)?;
						self.replace(id, task, Task::Infix, arg);
					}
				}
				self.consume(token);
			}
			Task::StringLiteral => {
				match crate::text::step(self.heap, task.edges[4])? {
					crate::text::Build::Running => {}
					crate::text::Build::Invalid => {
						return Err(CompileError::Syntax(task.word(4)));
					}
					crate::text::Build::Done(text) => {
						self.emit(Op::PushText, text, Value::Undefined)?;
						task.edges[4] = Id::NONE;
						self.replace(id, task, Task::Infix, arg);
					}
				}
			}
			Task::RegExpLiteral => {
				use crate::regexp::{self, CompileStep};
				let literal = self.heap.read(task.edges[3]);
				let offset = literal.word(4);
				match task.data[2] {
					0 => {
						if let Some(pattern) =
							self.decode_text_step(task.edges[4], offset)?
						{
							let (_, flags) =
								syntax::regexp_spans(self.heap, literal);
							task.edges[1] = pattern;
							task.edges[4] = text::copy_name(self.heap, flags)?;
							task.data[2] = 1;
							self.heap.write(id, task);
						}
					}
					1 => {
						if let Some(flags) =
							self.decode_text_step(task.edges[4], offset)?
						{
							task.edges[4] = regexp::compile_start(
								self.heap,
								task.edges[1],
								flags,
							)?;
							task.data[2] = 2;
							self.heap.write(id, task);
						}
					}
					_ => {
						match regexp::compile_step(self.heap, task.edges[4])? {
							CompileStep::Pending => {}
							CompileStep::Invalid => {
								return Err(CompileError::Syntax(offset));
							}
							CompileStep::Done(program) => {
								self.emit(
									Op::RegExpLiteral,
									program,
									Value::Undefined,
								)?;
								task.edges[1] = Id::NONE;
								task.edges[3] = Id::NONE;
								task.edges[4] = Id::NONE;
								self.replace(id, task, Task::Infix, arg);
							}
						}
					}
				}
			}
			Task::TemplateSegment => {
				let Some(segment) =
					self.decode_text_step(task.edges[4], task.word(4))?
				else {
					return Ok(());
				};
				let more = Token::decode(task.data[2])
					.unwrap()
					.template_substitution();
				let continued = task.data[3] != 0;
				self.heap.require(if continued {
					5
				} else if more {
					4
				} else {
					1
				})?;
				if continued {
					self.append(Op::ToString)?;
					self.append(Op::AppendTemplate)?;
				} else if more {
					self.append(Op::StartTemplate)?;
				}
				self.emit(Op::PushText, segment, Value::Undefined)?;
				if continued || more {
					self.append(Op::AppendTemplate)?;
				}
				task.edges[4] = Id::NONE;
				task.data[3] = 0;
				if more {
					self.push(Task::Expression, 0)?;
					self.replace(id, task, Task::TemplateSubstitution, arg);
				} else {
					if continued {
						self.append(Op::FinishTemplate)?;
					}
					self.replace(id, task, Task::Infix, arg);
				}
			}
			target @ (Task::TemplateSubstitution
			| Task::TaggedTemplateSubstitution) => match symbol {
				Token::TemplateMiddle | Token::TemplateTail => {
					if target == Task::TaggedTemplateSubstitution {
						self.start_tagged_segment(id, task, arg, token)?;
					} else {
						self.start_template_segment(
							id, task, arg, token, true,
						)?;
					}
				}
				Token::Comma => {
					self.heap.require(2)?;
					self.append(Op::Drop)?;
					self.consume(token);
					self.push(Task::Expression, 0)?;
				}
				_ => return Err(CompileError::Syntax(token.word(4))),
			},
			Task::TaggedTemplateCooked => {
				task.edges[2] = match text::step(self.heap, task.edges[4])? {
					text::Build::Running => return Ok(()),
					text::Build::Invalid => Id::NONE,
					text::Build::Done(cooked) => cooked,
				};
				let token = self.heap.read(task.edges[3]);
				let kind = Token::decode(task.data[2]).unwrap();
				task.edges[4] = text::template_segment(
					self.heap,
					token,
					kind.template_substitution(),
					true,
				)?;
				task.edges[3] = Id::NONE;
				self.replace(id, task, Task::TaggedTemplateRaw, arg);
			}
			Task::TaggedTemplateRaw => {
				let raw = match text::step(self.heap, task.edges[4])? {
					text::Build::Running => return Ok(()),
					text::Build::Invalid => unreachable!(),
					text::Build::Done(raw) => raw,
				};
				let more = Token::decode(task.data[2])
					.unwrap()
					.template_substitution();
				self.heap.require(2)?;
				crate::template::append_fragment(
					self.heap,
					task.edges[1],
					task.edges[2],
					raw,
				)?;
				task.edges[2] = Id::NONE;
				task.edges[4] = Id::NONE;
				if more {
					task.set_word(8, task.word(8) + 1);
					self.push(Task::Expression, 0)?;
					self.replace(
						id,
						task,
						Task::TaggedTemplateSubstitution,
						arg,
					);
				} else {
					let call = self.append(Op::Call)?;
					let mut instruction = self.heap.read(call);
					instruction.set_word(20, task.word(8));
					instruction.edges[2] = self.scope_context().edges[OWNER];
					self.heap.write(call, instruction);
					task.edges[1] = Id::NONE;
					self.replace(id, task, Task::Infix, arg);
				}
			}
			Task::ArrowLookahead | Task::AsyncArrowLookahead => {
				self.arrow_lookahead(id, task)?
			}
			Task::PrefixUpdate => {
				self.update_reference(task.data[2] != 0, false, task.word(8))?;
				self.replace(id, task, Task::Updated, arg);
			}
			Task::Updated => {
				if matches!(
					symbol,
					Token::Dot
						| Token::LeftBracket
						| Token::LeftParen
						| Token::OptionalChain
						| Token::TemplateLiteral
						| Token::TemplateHead
				) {
					if token.data[1] == 0 {
						return Err(CompileError::Syntax(token.word(4)));
					}
					self.pop(task);
				} else {
					self.replace(id, task, Task::Infix, arg);
				}
			}
			Task::Name => {
				let name = self.heap.read(task.edges[3]);
				if arg == 0 && Self::arrow_follows(token) {
					self.heap.require(4)?;
					self.begin_function(&mut task, true)?;
					task.data[ARROW_FUNCTION] = 1;
					self.add_parameter(&mut task, name)?;
					self.replace(id, task, Task::ArrowBody, arg);
				} else if arg == 0 && assignment(symbol).is_some() {
					if syntax::matches_text(self.heap, name, b"eval")
						|| syntax::matches_text(self.heap, name, b"arguments")
					{
						return Err(CompileError::Syntax(name.word(4)));
					}
					self.start_assignment(
						id,
						task,
						Task::Assignment,
						token,
						Some(name),
					)?;
				} else {
					self.emit_name(Op::ResolveName, name)?;
					task.edges[3] = Id::NONE;
					self.replace(id, task, Task::Infix, arg);
				}
			}
			target @ (Task::Assignment
			| Task::PropertyAssignment
			| Task::IndexAssignment) => {
				self.finish_assignment(task, target)?;
			}
			Task::DynamicImport if symbol == Token::Dot => {
				self.consume(token);
				let name = self.token();
				if self.mode() != Mode::Module
					|| name.data[0] != Token::Name as u8
					|| !syntax::keyword(self.heap, name, b"meta")
				{
					return Err(CompileError::Syntax(name.word(4)));
				}
				self.consume(name);
				let id_meta = self.append(Op::ImportMeta)?;
				let mut instruction = self.heap.read(id_meta);
				instruction.edges[2] = self.scope_context().edges[OWNER];
				self.heap.write(id_meta, instruction);
				self.replace(id, task, Task::Infix, arg);
			}
			Task::DynamicImport => {
				if arg == CONSTRUCTOR_HEAD {
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.expect(Token::LeftParen)?;
				task.set_word(4, self.token().word(4));
				self.push(Task::Expression, 0)?;
				self.replace(id, task, Task::DynamicImportEnd, arg);
			}
			Task::DynamicImportEnd => {
				if symbol == Token::Comma {
					self.consume(token);
					if self.token().data[0] != Token::RightParen as u8 {
						self.push(Task::Expression, 0)?;
						self.replace(id, task, Task::DynamicImportOptions, arg);
						return Ok(());
					}
				}
				self.finish_dynamic_import(id, task, arg, false)?;
			}
			Task::DynamicImportOptions => {
				if symbol == Token::Comma {
					self.consume(token);
				}
				self.finish_dynamic_import(id, task, arg, true)?;
			}
			Task::FunctionStart
				if symbol == Token::Multiply
					&& task.data[FUNCTION_METHOD] == 0
					&& task.data[FUNCTION_GENERATOR] == 0 =>
			{
				self.consume(token);
				task.data[FUNCTION_GENERATOR] = 1;
				self.heap.write(id, task);
			}
			Task::FunctionStart
				if symbol == Token::Name
					&& task.edges[4] == Id::NONE
					&& task.data[FUNCTION_METHOD] == 0 =>
			{
				if syntax::matches_text(self.heap, token, b"eval")
					|| syntax::matches_text(self.heap, token, b"arguments")
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				task.edges[3] = self.state.edges[TOKEN];
				task.edges[4] = text::copy_name(
					self.heap,
					crate::linking::Name::from_token(token),
				)?;
				self.consume(token);
				self.replace(id, task, Task::FunctionName, arg);
			}
			Task::InferFunctionName => {
				if let Some(name) =
					self.decode_text_step(task.edges[2], token.word(4))?
				{
					let mut creation = self.heap.read(task.edges[1]);
					creation.edges[3] = name;
					self.heap.write(task.edges[1], creation);
					self.pop(task);
				}
			}
			Task::FunctionName => {
				let Some(name) =
					self.decode_text_step(task.edges[4], token.word(4))?
				else {
					return Ok(());
				};
				self.expect(Token::LeftParen)?;
				self.heap.require(6)?;
				let token = self.heap.read(task.edges[3]);
				let mut binding = Record::new(Kind::Declaration);
				binding.data[0] = lexical::CONSTANT;
				binding.data[1] = token.data[2];
				binding.edges[1] = token.edges[1];
				binding.set_word(4, token.word(8));
				binding.set_word(8, token.word(4));
				let mut function = Record::new(Kind::Instruction);
				function.data[0] = Op::PushFunction as u8;
				function.edges[2] = self.heap.allocate(binding)?;
				function.edges[3] = name;
				task.edges[4] = self.heap.allocate(function)?;
				self.begin_function(&mut task, false)?;
				self.replace(id, task, Task::FunctionParameters, arg);
			}
			Task::FunctionStart => {
				self.expect(Token::LeftParen)?;
				self.begin_function(&mut task, false)?;
				self.replace(id, task, Task::FunctionParameters, arg);
			}
			Task::FunctionParameters => match (task.data[3], symbol) {
				_ if task.data[ACCESSOR_METHOD] == GETTER
					&& symbol != Token::RightParen =>
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				_ if task.data[ACCESSOR_METHOD] == SETTER
					&& (matches!(symbol, Token::Comma | Token::Ellipsis)
						|| symbol == Token::RightParen
							&& task.word(8) != 1) =>
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				(REST_NAME, Token::Name) => {
					self.add_parameter(&mut task, token)?;
					self.heap.write(id, task);
				}
				(
					PARAMETER_NAME | REST_NAME,
					Token::LeftBrace | Token::LeftBracket,
				) if task.edges[1] != Id::NONE => {
					let rest = task.data[3] == REST_NAME;
					self.heap.require(2 + u32::from(rest))?;
					let index = task.word(8);
					let read = self.append(Op::ReadParameter)?;
					let mut instruction = self.heap.read(read);
					instruction.data[PARAMETER_REST] = u8::from(rest);
					instruction.set_word(20, index);
					self.heap.write(read, instruction);
					let default = syntax::after_delimiter(self.heap, token)
						.is_some_and(|next| {
							next.data[0] == Token::Assign as u8
						});
					self.advance_parameter(&mut task, default);
					task.data[PARAMETER_DEFAULTS] = 1;
					if rest {
						self.direct_binding_pattern(token, lexical::PARAMETER)?;
					} else {
						self.push(Task::ParameterBinding, lexical::PARAMETER)?;
					}
					self.heap.write(id, task);
				}
				(REST_NAME, _) => {
					return Err(CompileError::Syntax(token.word(4)));
				}
				(_, Token::End) if task.edges[1] == Id::NONE => {
					if task.data[FUNCTION_GENERATOR] != 0 {
						self.append(Op::StartGenerator)?;
					}
					let mut context = self.scope_context();
					self.state.edges[TOKEN] = context.edges[FUNCTION_TOKENS];
					context.edges[FUNCTION_TOKENS] = Id::NONE;
					self.heap.write(self.state.edges[CONTEXT], context);
					self.state.data[PARAMETER_CONTEXT] = 0;
					self.replace(id, task, Task::Statements, 0);
				}
				(_, Token::RightParen) if task.edges[1] == Id::NONE => {
					return Err(CompileError::Syntax(token.word(4)));
				}
				(_, Token::RightParen) if task.data[ARROW_FUNCTION] != 0 => {
					self.consume(token);
					self.replace(id, task, Task::ArrowBody, arg);
				}
				(_, Token::RightParen) => {
					self.consume(token);
					self.function_block(&mut task)?;
					self.replace(id, task, Task::FunctionBody, arg);
				}
				(PARAMETER_SEPARATOR, Token::Comma) => {
					self.consume(token);
					task.data[3] = PARAMETER_NAME;
					self.heap.write(id, task);
				}
				(PARAMETER_NAME, Token::Ellipsis)
					if task.edges[1] != Id::NONE =>
				{
					self.consume(token);
					task.data[3] = REST_NAME;
					self.heap.write(id, task);
				}
				(PARAMETER_NAME, Token::Name) => {
					self.add_parameter(&mut task, token)?;
					self.heap.write(id, task);
				}
				_ => return Err(CompileError::Syntax(token.word(4))),
			},
			Task::ParameterBinding => {
				self.heap.require(3)?;
				self.binding_value(id, task, arg, Task::ParameterBindingEnd)?;
			}
			Task::ParameterBindingEnd => self.pop(task),
			Task::CheckFunctionDirectives => {
				let literal = self.heap.read(task.edges[3]);
				if literal.data[0] != Token::String as u8 {
					self.pop(task);
					return Ok(());
				}
				let next = self.heap.read(literal.edges[0]);
				if !directive_terminator(next) {
					self.pop(task);
				} else if strict_directive(self.heap, literal) {
					return Err(CompileError::Syntax(literal.word(4)));
				} else {
					task.edges[3] = if next.data[0] == Token::Semicolon as u8 {
						next.edges[0]
					} else {
						literal.edges[0]
					};
					self.heap.write(id, task);
				}
			}
			Task::ArrowBody => {
				self.expect(Token::Arrow)?;
				if self.token().data[0] == Token::LeftBrace as u8 {
					self.function_block(&mut task)?;
					self.replace(id, task, Task::FunctionBody, arg);
				} else {
					self.push_expression(0, task.data[EXPRESSION_NO_IN] != 0)?;
					self.next_function_depth(true);
					self.state.data[PARAMETER_CONTEXT] = 0;
					self.replace(id, task, Task::ArrowExpression, arg);
				}
			}
			Task::ArrowExpression => {
				self.append(Op::Return)?;
				self.set_scope(task.edges[3]);
				task.edges[3] = Id::NONE;
				task.data[ARROW_FUNCTION] = 2;
				self.replace(id, task, Task::FunctionBody, arg);
			}
			Task::FunctionBody => {
				let block = task.data[ARROW_FUNCTION] != 2;
				self.heap.require(1 + u32::from(block))?;
				if block {
					self.append(Op::ReturnUndefined)?;
				}
				self.next_function_depth(false);
				self.state.set_word(LOOP_DEPTH, task.word(ENCLOSING_LOOPS));
				self.state
					.set_word(SWITCH_DEPTH, task.word(ENCLOSING_SWITCHES));
				self.state.data[NO_RETURN] = task.data[ENCLOSING_NO_RETURN];
				self.state.data[ASYNC_CONTEXT] = task.data[ENCLOSING_ASYNC];
				self.state.data[FUNCTION_CONTEXT] =
					task.data[ENCLOSING_FUNCTION_CONTEXT];
				self.state.data[PARAMETER_CONTEXT] =
					task.data[ENCLOSING_PARAMETER_CONTEXT];
				if task.edges[3] != Id::NONE {
					self.set_scope(task.edges[3]);
					task.edges[3] = Id::NONE;
				}
				let definition = self.heap.get(task.edges[4]);
				if let Some(mut declaration) =
					definition.filter(|record| record.kind == Kind::Declaration)
				{
					let skip = self.append(Op::Nop)?;
					declaration.edges[2] = task.edges[2];
					self.heap.write(task.edges[4], declaration);
					self.patch(task.edges[1], skip);
					self.pop(task);
				} else {
					let mut entry = definition.unwrap_or_else(|| {
						let mut entry = Record::new(Kind::Instruction);
						entry.data[0] = Op::PushFunction as u8;
						entry
					});
					entry.edges[1] = task.edges[2];
					entry.data[2] = task.data[FUNCTION_ASYNC];
					entry.data[LEXICAL_THIS] =
						u8::from(task.data[ARROW_FUNCTION] != 0);
					entry.data[METHOD] = task.data[FUNCTION_METHOD];
					let function = self.emit_instruction(entry)?;
					self.patch(task.edges[1], function);
					if task.data[FUNCTION_METHOD] != 0 {
						self.pop(task);
					} else {
						task.edges[1..].fill(Id::NONE);
						self.replace(id, task, Task::Infix, arg);
					}
				}
			}
			Task::ClassStart => {
				let name = if symbol == Token::Name {
					if syntax::matches_text(self.heap, token, b"eval")
						|| syntax::matches_text(self.heap, token, b"arguments")
					{
						return Err(CompileError::Syntax(token.word(4)));
					}
					self.consume(token);
					Some(crate::linking::Name {
						cursor: token.edges[1],
						offset: token.data[2],
						length: token.word(8),
					})
				} else {
					None
				};
				self.begin_class(id, task, arg, name)?;
			}
			Task::ClassHeritage => {
				self.expect(Token::LeftBrace)?;
				self.heap.require(4)?;
				self.append(Op::ReadClassHeritage)?;
				self.enter_private_scope()?;
				self.replace(id, task, Task::ClassBody, arg);
			}
			Task::ClassBody => match symbol {
				Token::RightBrace => {
					let metadata = self.heap.read(task.edges[4]);
					let named = metadata.kind == Kind::Declaration;
					self.heap.require(
						2 + u32::from(task.edges[1] != Id::NONE)
							+ 2 * u32::from(named)
							+ u32::from(
								task.data[CLASS_HAS_STATIC_ELEMENTS] != 0,
							),
					)?;
					self.leave_private_scope()?;
					if task.data[CLASS_HAS_CONSTRUCTOR] != 0 {
						let open = self.heap.read(self.current_scope());
						let creation = self.heap.read(open.edges[0]);
						let mut entry = self.heap.read(creation.edges[1]);
						entry
							.set_word(FUNCTION_LENGTH, task.word(CLASS_LENGTH));
						self.heap.write(creation.edges[1], entry);
					}
					if named {
						self.append(Op::Duplicate)?;
						self.emit(
							Op::Initialize,
							task.edges[4],
							Value::Undefined,
						)?;
					}
					if task.data[CLASS_HAS_STATIC_ELEMENTS] != 0 {
						self.append(Op::InitializeStaticElements)?;
					}
					let close = self.emit(
						Op::CloseScope,
						self.current_scope(),
						Value::Undefined,
					)?;
					if !named {
						let mut instruction = self.heap.read(close);
						instruction.edges[2] = task.edges[4];
						self.heap.write(close, instruction);
					}
					task.edges[4] = Id::NONE;
					self.leave_scope(task.edges[2]);
					self.consume(token);
					if task.edges[1] == Id::NONE {
						task.edges[2] = Id::NONE;
						self.replace(id, task, Task::Infix, arg);
					} else {
						self.emit(
							Op::Initialize,
							task.edges[1],
							Value::Undefined,
						)?;
						self.pop(task);
					}
				}
				Token::Semicolon => self.consume(token),
				_ if syntax::keyword(self.heap, token, b"static")
					&& self.heap.read(token.edges[0]).data[0]
						== Token::LeftBrace as u8 =>
				{
					self.consume(token);
					self.begin_class_initializer(id, true)?;
					self.replace(id, task, Task::ClassStaticBlock, arg);
				}
				symbol
					if symbol.identifier_name()
						|| matches!(
							symbol,
							Token::LeftBracket
								| Token::String
								| Token::PrivateName
								| Token::Number
								| Token::Multiply
						) =>
				{
					self.class_method(id, task, arg, token)?
				}
				_ => return Err(CompileError::Syntax(token.word(4))),
			},
			Task::ClassComputed => {
				self.expect(Token::RightBracket)?;
				self.heap.require(2)?;
				self.append(Op::ToPropertyKey)?;
				self.finish_class_name(id, task, arg)?;
			}
			Task::ClassString => {
				let Some(text) =
					self.decode_text_step(task.edges[3], task.word(8))?
				else {
					return Ok(());
				};
				let name = crate::linking::Name::from_text(
					self.heap,
					text::operand(text),
				)
				.unwrap();
				let offset = task.word(8);
				self.class_literal_name(&mut task, name, offset)?;
				self.heap
					.require(1 + u32::from(task.data[CLASS_STACK_KEY] != 0))?;
				if task.data[CLASS_STACK_KEY] != 0 {
					self.emit(Op::PushText, text, Value::Undefined)?;
				}
				task.edges[3] = Id::NONE;
				self.finish_class_name(id, task, arg)?;
			}
			Task::ClassFieldStart => {
				if symbol == Token::Assign {
					self.begin_class_initializer(id, false)?;
				} else {
					self.append(Op::Push)?;
				}
				self.replace(id, task, Task::ClassField, arg);
			}
			Task::ClassInitializer => {
				if task.edges[4] != Id::NONE
					&& self.infer_name(Name::from_token(
						self.heap.read(task.edges[4]),
					))? {
					return Ok(());
				}
				self.heap.require(2)?;
				self.append(if task.data[CLASS_INITIALIZER_BLOCK] != 0 {
					Op::ReturnUndefined
				} else {
					Op::Return
				})?;
				self.next_function_depth(false);
				self.set_scope(task.edges[3]);
				self.state.set_word(LOOP_DEPTH, task.word(ENCLOSING_LOOPS));
				self.state
					.set_word(SWITCH_DEPTH, task.word(ENCLOSING_SWITCHES));
				self.state.data[NO_RETURN] = task.data[ENCLOSING_NO_RETURN];
				self.state.data[ASYNC_CONTEXT] = task.data[ENCLOSING_ASYNC];
				self.state.data[PARAMETER_CONTEXT] =
					task.data[ENCLOSING_PARAMETER_CONTEXT];
				self.state.data[FUNCTION_CONTEXT] =
					task.data[ENCLOSING_FUNCTION_CONTEXT];
				let function = self.emit(
					Op::PushFunction,
					task.edges[2],
					Value::Undefined,
				)?;
				let mut entry = self.heap.read(function);
				entry.data[METHOD] = 1;
				self.heap.write(function, entry);
				self.patch(task.edges[1], function);
				self.pop(task);
			}
			Task::ClassStaticBlock => {
				self.append(Op::AddClassStaticBlock)?;
				task.data[CLASS_HAS_STATIC_ELEMENTS] = 1;
				self.replace(id, task, Task::ClassBody, arg);
			}
			Task::ClassField => {
				if !matches!(symbol, Token::Semicolon | Token::RightBrace)
					&& token.data[1] == 0
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				let entry = if task.data[CLASS_STACK_KEY] != 0 {
					self.append(Op::AddClassFieldIndex)?
				} else {
					self.emit_name(
						Op::AddClassField,
						self.heap.read(task.edges[3]),
					)?;
					self.state.edges[LAST]
				};
				let mut field = self.heap.read(entry);
				field.data[STATIC_METHOD] = task.data[CLASS_STATIC];
				self.heap.write(entry, field);
				if symbol == Token::Semicolon {
					self.consume(token);
				}
				task.edges[3] = Id::NONE;
				task.data[CLASS_HAS_STATIC_ELEMENTS] |= task.data[CLASS_STATIC];
				self.replace(id, task, Task::ClassBody, arg);
			}
			Task::ClassMethod => {
				if is_private_token(self.heap, task.edges[3]) {
					let creation = self.state.edges[LAST];
					if self.heap.read(creation).edges[3] == Id::NONE {
						let prefix = match task.data[ACCESSOR_METHOD] {
							GETTER => b"get ".as_slice(),
							SETTER => b"set ".as_slice(),
							_ => b"",
						};
						let name =
							Name::from_token(self.heap.read(task.edges[3]));
						self.schedule_function_name(creation, name, prefix)?;
						return Ok(());
					}
				}
				if task.data[CLASS_CONSTRUCTOR_METHOD] != 0 {
					let method = self.heap.read(self.state.edges[LAST]);
					let constructor = self.heap.read(method.edges[1]);
					task.set_word(
						CLASS_LENGTH,
						constructor.word(FUNCTION_LENGTH),
					);
					self.append(Op::SetClassConstructor)?;
				} else {
					if task.data[CLASS_STACK_KEY] != 0 {
						self.append(Op::DefineClassIndex)?;
					} else {
						self.emit_name(
							Op::DefineClassMethod,
							self.heap.read(task.edges[3]),
						)?;
					}
					let id = self.state.edges[LAST];
					let mut method = self.heap.read(id);
					method.data[STATIC_METHOD] = task.data[CLASS_STATIC];
					method.data[ACCESSOR_MODE] = task.data[ACCESSOR_METHOD];
					self.heap.write(id, method);
				}
				task.edges[3] = Id::NONE;
				self.replace(id, task, Task::ClassBody, arg);
			}
			Task::ArrayValue => match symbol {
				Token::RightBracket => {
					self.consume(token);
					self.replace(id, task, Task::Infix, arg);
				}
				Token::Comma => {
					self.append(Op::ArrayElision)?;
					self.consume(token);
				}
				_ => {
					self.start_element(&mut task)?;
					self.replace(id, task, Task::ArrayEnd, arg);
				}
			},
			Task::ArrayEnd => {
				if !matches!(symbol, Token::Comma | Token::RightBracket) {
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.append(if task.data[2] == 0 {
					Op::ArrayInsert
				} else {
					Op::SpreadArray
				})?;
				self.consume(token);
				let next = if symbol == Token::Comma {
					Task::ArrayValue
				} else {
					Task::Infix
				};
				self.replace(id, task, next, arg);
			}
			Task::ObjectKey
				if symbol == Token::Multiply
					&& task.data[ACCESSOR_METHOD] == 0
					&& task.data[OBJECT_GENERATOR] == 0 =>
			{
				self.consume(token);
				task.data[OBJECT_GENERATOR] = 1;
				self.heap.write(id, task);
			}
			Task::ObjectKey
				if symbol == Token::RightBrace
					&& task.data[ASYNC_METHOD] == 0
					&& task.data[OBJECT_GENERATOR] == 0
					&& task.data[ACCESSOR_METHOD] == 0 =>
			{
				self.consume(token);
				task.data[OBJECT_PROTO_STATE] = 0;
				self.replace(id, task, Task::Infix, arg);
			}
			Task::ObjectKey
				if symbol == Token::Name
					&& task.data[ASYNC_METHOD] == 0
					&& task.data[OBJECT_GENERATOR] == 0
					&& task.data[ACCESSOR_METHOD] == 0
					&& self.async_method_prefix(token) =>
			{
				self.consume(token);
				task.data[ASYNC_METHOD] = 1;
				self.heap.write(id, task);
			}
			Task::ObjectKey
				if symbol == Token::Name
					&& task.data[ACCESSOR_METHOD] == 0
					&& task.data[OBJECT_GENERATOR] == 0
					&& task.data[ASYNC_METHOD] == 0
					&& self.accessor_prefix(token) != 0 =>
			{
				task.data[ACCESSOR_METHOD] = self.accessor_prefix(token);
				self.consume(token);
				self.heap.write(id, task);
			}
			Task::ObjectKey if symbol == Token::String => {
				task.data[OBJECT_PROTO_STATE] &= OBJECT_SEEN_PROTO;
				task.edges[4] = text::literal(self.heap, token)?;
				task.set_word(4, token.word(4));
				task.data[2] = 0;
				self.consume(token);
				self.replace(id, task, Task::ObjectStringKey, arg);
			}
			Task::ObjectKey if symbol == Token::Number => {
				let value = Value::Number(f64::from_bits(token.number(16)));
				self.emit(Op::Push, Id::NONE, value)?;
				task.data[OBJECT_PROTO_STATE] &= OBJECT_SEEN_PROTO;
				task.data[2] = 0;
				self.consume(token);
				self.replace(id, task, Task::ObjectComputedKey, arg);
			}
			Task::ObjectKey if symbol == Token::LeftBracket => {
				self.push(Task::Expression, 0)?;
				task.data[OBJECT_PROTO_STATE] &= OBJECT_SEEN_PROTO;
				task.data[2] = 1;
				self.consume(token);
				self.replace(id, task, Task::ObjectComputedKey, arg);
			}
			Task::ObjectKey
				if symbol == Token::Ellipsis
					&& task.data[ASYNC_METHOD] == 0
					&& task.data[OBJECT_GENERATOR] == 0
					&& task.data[ACCESSOR_METHOD] == 0 =>
			{
				self.push(Task::Expression, 0)?;
				task.data[OBJECT_PROTO_STATE] &= OBJECT_SEEN_PROTO;
				self.consume(token);
				self.replace(id, task, Task::ObjectSpreadValue, arg);
			}
			Task::ObjectStringKey => {
				if let Some(text) =
					self.decode_text_step(task.edges[4], task.word(4))?
				{
					self.emit(Op::PushText, text, Value::Undefined)?;
					task.edges[4] = Id::NONE;
					let key = self.heap.read(text);
					if syntax::span_matches(
						self.heap,
						key.edges[0],
						0,
						key.word(4),
						b"__proto__",
					) {
						task.data[OBJECT_PROTO_STATE] |= OBJECT_PROTO_KEY;
					}
					self.replace(id, task, Task::ObjectComputedKey, arg);
				}
			}
			Task::ObjectComputedKey => {
				if task.data[2] != 0 {
					self.expect(Token::RightBracket)?;
					self.heap.require(2)?;
					self.append(Op::ToPropertyKey)?;
				}
				self.object_property_value(&mut task)?;
				self.replace(id, task, Task::ObjectComputedValue, arg);
			}
			Task::ObjectKey => {
				if !symbol.identifier_name() {
					return Err(CompileError::Syntax(token.word(4)));
				}
				task.data[OBJECT_PROTO_STATE] &= OBJECT_SEEN_PROTO;
				if syntax::matches_text(self.heap, token, b"__proto__") {
					task.data[OBJECT_PROTO_STATE] |= OBJECT_PROTO_KEY;
				}
				task.data[2] = 0;
				task.edges[3] = self.state.edges[TOKEN];
				self.consume(token);
				let next = Token::decode(self.token().data[0]).unwrap();
				if symbol == Token::Name
					&& task.data[ASYNC_METHOD] == 0
					&& task.data[OBJECT_GENERATOR] == 0
					&& task.data[ACCESSOR_METHOD] == 0
					&& matches!(next, Token::Comma | Token::RightBrace)
				{
					task.data[OBJECT_PROTO_STATE] &=
						!(OBJECT_PROTO_KEY | OBJECT_PROTO_COLON);
					self.check_initializer_reference(token)?;
					self.emit_name(Op::ResolveName, token)?;
				} else {
					self.object_property_value(&mut task)?;
				}
				self.replace(id, task, Task::ObjectValue, arg);
			}
			Task::ObjectValue
			| Task::ObjectComputedValue
			| Task::ObjectSpreadValue => {
				if !matches!(symbol, Token::Comma | Token::RightBrace) {
					return Err(CompileError::Syntax(token.word(4)));
				}
				let proto_setter = task.data[OBJECT_PROTO_STATE]
					& (OBJECT_PROTO_KEY | OBJECT_PROTO_COLON)
					== OBJECT_PROTO_KEY | OBJECT_PROTO_COLON;
				if proto_setter {
					self.append(Op::SetPrototype)?;
				} else {
					match Task::decode(task.data[0]).unwrap() {
						Task::ObjectValue => {
							let key = self.heap.read(task.edges[3]);
							if !syntax::matches_text(
								self.heap,
								key,
								b"__proto__",
							) && self.infer_name(Name::from_token(key))?
							{
								return Ok(());
							}
							self.emit_name(Op::DefineProperty, key)?;
						}
						Task::ObjectComputedValue => {
							self.append(Op::DefineIndex)?;
						}
						_ => {
							self.append(Op::SpreadObject)?;
						}
					}
				}
				let instruction_id = self.state.edges[LAST];
				let mut instruction = self.heap.read(instruction_id);
				instruction.data[ACCESSOR_MODE] = task.data[ACCESSOR_METHOD];
				self.heap.write(instruction_id, instruction);
				task.edges[3] = Id::NONE;
				task.data[ASYNC_METHOD] = 0;
				task.data[OBJECT_GENERATOR] = 0;
				task.data[ACCESSOR_METHOD] = 0;
				self.consume(token);
				let next = if symbol == Token::Comma {
					task.data[OBJECT_PROTO_STATE] &= OBJECT_SEEN_PROTO;
					Task::ObjectKey
				} else {
					task.data[OBJECT_PROTO_STATE] = 0;
					Task::Infix
				};
				self.replace(id, task, next, arg);
			}
			Task::Property if symbol == Token::PrivateName => {
				let previous = self.heap.read(self.state.edges[LAST]);
				if previous.data[0] == Op::OpenSuperProperty as u8 {
					return Err(CompileError::Syntax(token.word(4)));
				}
				let name = self.state.edges[TOKEN];
				let operator = self.heap.read(token.edges[0]);
				if arg == 0
					&& let Some(op) =
						assignment(Token::decode(operator.data[0]).unwrap())
				{
					if task.edges[4] != Id::NONE {
						return Err(CompileError::Syntax(operator.word(4)));
					}
					self.heap
						.require(2 + op.start_slots(Task::IndexAssignment))?;
					self.use_private_name(name)?;
					self.start_assignment(
						id,
						task,
						Task::IndexAssignment,
						operator,
						None,
					)?;
				} else {
					self.heap.require(3)?;
					self.private_index(name, token.word(4))?;
					self.consume(token);
					self.replace(id, task, Task::Infix, arg);
				}
			}
			Task::Property => {
				if !symbol.identifier_name() {
					return Err(CompileError::Syntax(token.word(4)));
				}
				let name = self.state.edges[TOKEN];
				self.consume(token);
				let operator = self.token();
				if arg == 0
					&& assignment(Token::decode(operator.data[0]).unwrap())
						.is_some()
				{
					if task.edges[4] != Id::NONE {
						return Err(CompileError::Syntax(operator.word(4)));
					}
					task.edges[3] = name;
					self.start_assignment(
						id,
						task,
						Task::PropertyAssignment,
						operator,
						Some(token),
					)?;
				} else {
					self.emit_name(Op::GetProperty, token)?;
					self.replace(id, task, Task::Infix, arg);
				}
			}
			Task::CallArgument if task.data[2] != 0 => {
				self.append(Op::SpreadArgument)?;
				task.data[2] = 0;
				self.heap.write(id, task);
			}
			Task::CallArgument if symbol == Token::Comma => {
				self.consume(token);
				let count = task.word(8);
				if self.token().data[0] == Token::RightParen as u8 {
					self.finish_call(id, task, arg, count)?;
				} else {
					self.start_element(&mut task)?;
					task.set_word(8, count + 1);
					self.heap.write(id, task);
				}
			}
			Task::CallArgument => {
				self.finish_call(id, task, arg, task.word(8))?;
			}
			Task::Group if symbol == Token::Comma => {
				self.continue_sequence(token)?;
				task.data[GROUP_SEQUENCE] = 1;
				self.heap.write(id, task);
			}
			Task::Group => {
				self.expect(Token::RightParen)?;
				let operator = self.token();
				if task.data[GROUP_SEQUENCE] != 0 {
					if assignment(Token::decode(operator.data[0]).unwrap())
						.is_some()
					{
						return Err(CompileError::Syntax(operator.word(4)));
					}
					self.append(Op::GetValue)?;
					self.replace(id, task, Task::Infix, arg);
				} else if arg == 0
					&& let Some(assignment) =
						assignment(Token::decode(operator.data[0]).unwrap())
				{
					self.grouped_assignment(id, task, operator, assignment)?;
				} else {
					self.replace(id, task, Task::Infix, arg);
				}
			}
			Task::Infix if symbol == Token::OptionalChain => {
				self.start_optional_chain(id, task, arg, token)?;
			}
			Task::Infix
				if arg <= UNARY_PRECEDENCE
					&& token.data[1] == 0
					&& matches!(
						symbol,
						Token::Increment | Token::Decrement
					) =>
			{
				if task.edges[4] != Id::NONE {
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.update_reference(
					symbol == Token::Decrement,
					true,
					token.word(4),
				)?;
				self.consume(token);
				self.replace(id, task, Task::Updated, arg);
			}
			Task::Infix
				if matches!(
					symbol,
					Token::TemplateLiteral | Token::TemplateHead
				) =>
			{
				if task.edges[4] != Id::NONE {
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.heap.require(4)?;
				let site =
					self.heap.allocate(Record::new(Kind::TemplateSite))?;
				self.emit(Op::TemplateObject, site, Value::Undefined)?;
				task.edges[1] = site;
				task.set_word(8, 1);
				self.start_tagged_segment(id, task, arg, token)?;
			}
			Task::Infix
				if task.edges[4] != Id::NONE
					&& !matches!(
						symbol,
						Token::Dot | Token::LeftBracket | Token::LeftParen
					) =>
			{
				if assignment(symbol).is_some() {
					return Err(CompileError::Syntax(token.word(4)));
				}
				task.edges[1] = self.emit(
					Op::OptionalEnd,
					self.state.edges[LAST],
					Value::Undefined,
				)?;
				self.replace(id, task, Task::OptionalFinish, arg);
			}
			Task::OptionalFinish => {
				let gate = task.edges[4];
				task.edges[4] = self.heap.read(gate).edges[1];
				self.patch(gate, task.edges[1]);
				if task.edges[4] == Id::NONE {
					task.edges[1] = Id::NONE;
					self.replace(id, task, Task::Infix, arg);
				} else {
					self.heap.write(id, task);
				}
			}
			Task::Infix if symbol == Token::LeftBracket => {
				self.push(Task::Expression, 0)?;
				self.consume(token);
				self.replace(id, task, Task::Index, arg);
			}
			Task::Index => {
				self.expect(Token::RightBracket)?;
				let operator = self.token();
				let assignment = (arg == 0)
					.then(|| {
						assignment(Token::decode(operator.data[0]).unwrap())
					})
					.flatten();
				if task.data[COMPUTED_SUPER] != 0 {
					self.heap.require(
						1 + assignment.as_ref().map_or(1, |op| {
							op.start_slots(Task::IndexAssignment)
						}),
					)?;
					self.append(Op::ResolveSuperProperty)?;
					task.data[COMPUTED_SUPER] = 0;
				}
				if assignment.is_some() {
					if task.edges[4] != Id::NONE {
						return Err(CompileError::Syntax(operator.word(4)));
					}
					self.start_assignment(
						id,
						task,
						Task::IndexAssignment,
						operator,
						None,
					)?;
				} else {
					self.append(Op::GetIndex)?;
					self.replace(id, task, Task::Infix, arg);
				}
			}
			Task::Infix if symbol == Token::Dot => {
				self.consume(token);
				self.replace(id, task, Task::Property, arg);
			}
			Task::Infix | Task::Constructor
				if symbol == Token::LeftParen
					&& (arg < CONSTRUCTOR_HEAD
						|| task.data[0] == Task::Constructor as u8) =>
			{
				task.data[3] =
					u8::from(task.data[0] == Task::Constructor as u8);
				self.consume(token);
				if self.token().data[0] == Token::RightParen as u8 {
					self.finish_call(id, task, arg, 0)?;
				} else {
					self.start_element(&mut task)?;
					task.set_word(8, 1);
					self.replace(id, task, Task::CallArgument, arg);
				}
			}
			Task::Constructor => {
				self.append(Op::Construct)?;
				self.replace(id, task, Task::Infix, arg);
			}
			Task::Infix if symbol == Token::Question && arg == 0 => {
				self.heap.require(2)?;
				task.edges[1] = self.append(Op::JumpFalse)?;
				self.consume(token);
				self.push(Task::Expression, 0)?;
				self.replace(id, task, Task::ConditionalThen, arg);
			}
			Task::ConditionalThen => {
				self.expect(Token::Colon)?;
				self.heap.require(3)?;
				let branch = self.append(Op::Jump)?;
				let target = self.append(Op::Nop)?;
				self.patch(task.edges[1], target);
				task.edges[1] = branch;
				self.push_expression(0, task.data[EXPRESSION_NO_IN] != 0)?;
				self.replace(id, task, Task::ConditionalElse, arg);
			}
			Task::Infix
				if logical(symbol)
					.is_some_and(|(_, precedence)| precedence >= arg) =>
			{
				let (kind, precedence) = logical(symbol).unwrap();
				let mode = if kind == 2 { 2 } else { 1 };
				if task.data[LOGICAL_KIND] != 0
					&& task.data[LOGICAL_KIND] != mode
				{
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.heap.require(2)?;
				let branch = self.append(Op::LogicalGate)?;
				let mut instruction = self.heap.read(branch);
				instruction.data[1] = kind;
				self.heap.write(branch, instruction);
				task.edges[1] = branch;
				task.data[LOGICAL_KIND] = mode;
				self.consume(token);
				self.push_expression(
					precedence + 1,
					task.data[EXPRESSION_NO_IN] != 0,
				)?;
				let top = self.state.edges[TOP];
				let mut rhs = self.heap.read(top);
				rhs.data[LOGICAL_KIND] = mode;
				self.heap.write(top, rhs);
				self.replace(id, task, Task::LogicalEnd, arg);
			}
			Task::LogicalEnd | Task::ConditionalElse => {
				let end = self.append(Op::GetValue)?;
				self.patch(task.edges[1], end);
				task.edges[1] = Id::NONE;
				self.replace(id, task, Task::Infix, arg);
			}
			Task::Infix => {
				if let Some((op, precedence)) = infix(symbol)
					&& precedence >= arg
					&& (symbol != Token::In || task.data[EXPRESSION_NO_IN] == 0)
				{
					let right = precedence + u8::from(op != Op::Exponent);
					self.push_expression(
						right,
						task.data[EXPRESSION_NO_IN] != 0,
					)?;
					self.consume(token);
					task.data[2] = op as u8;
					self.replace(id, task, Task::Emit, arg);
				} else {
					self.pop(task);
				}
			}
			Task::Emit => {
				let op = Op::decode(task.data[2]).unwrap();
				if matches!(op, Op::Yield | Op::YieldDelegate) {
					if op == Op::Yield && self.async_generator() {
						self.heap.require(2)?;
						self.append(Op::Await)?;
					}
					self.append(op)?;
					self.pop(task);
					return Ok(());
				}
				if symbol == Token::Exponent
					&& matches!(
						op,
						Op::Positive
							| Op::Negative
							| Op::Not
							| Op::BitNot
							| Op::Void
							| Op::Await
					) {
					return Err(CompileError::Syntax(token.word(4)));
				}
				self.append(op)?;
				self.replace(id, task, Task::Infix, arg);
			}
			Task::TypeOf => {
				if symbol == Token::Exponent {
					return Err(CompileError::Syntax(token.word(4)));
				}
				let end = self.state.edges[LAST];
				let first = self.heap.read(task.edges[1]).edges[0];
				self.append(Op::TypeOf)?;
				let mut operand = self.heap.read(end);
				if first == end && operand.data[0] == Op::ResolveName as u8 {
					operand.data[OPTIONAL_NAME] = 1;
					self.heap.write(end, operand);
				}
				task.edges[1] = Id::NONE;
				self.replace(id, task, Task::Infix, arg);
			}
			Task::Delete => {
				if symbol == Token::Exponent {
					return Err(CompileError::Syntax(token.word(4)));
				}
				let mut last = self.state.edges[LAST];
				let mut operand = self.heap.read(last);
				let optional = operand.data[0] == Op::OptionalEnd as u8;
				if optional {
					self.heap.require(1)?;
					last = operand.edges[1];
					operand = self.heap.read(last);
				}
				let op = Op::decode(operand.data[0]).unwrap();
				match op {
					Op::ResolveName => {
						return Err(CompileError::Syntax(operand.word(24)));
					}
					Op::GetIndex | Op::GetProperty => {
						if op == Op::GetIndex
							&& operand.data[PRIVATE_INDEX] != 0
						{
							return Err(CompileError::Syntax(operand.word(24)));
						}
						operand.data[0] = if op == Op::GetIndex {
							Op::DeleteIndex
						} else {
							Op::DeleteProperty
						} as u8;
						self.heap.write(last, operand);
					}
					_ => {}
				}
				if optional || !matches!(op, Op::GetIndex | Op::GetProperty) {
					self.append(Op::DeleteValue)?;
				}
				self.replace(id, task, Task::Infix, arg);
			}
		}
		Ok(())
	}
}

fn is_private_token(heap: &Heap<'_>, id: Id) -> bool {
	heap.get(id).is_some_and(|token| {
		token.kind == Kind::Token && token.data[0] == Token::PrivateName as u8
	})
}

fn logical(token: Token) -> Option<(u8, u8)> {
	Some(match token {
		Token::LogicalAnd => (0, 3),
		Token::LogicalOr => (1, 1),
		Token::Coalesce => (2, 1),
		_ => return None,
	})
}

fn infix(token: Token) -> Option<(Op, u8)> {
	Some(match token {
		Token::BitOr => (Op::BitOr, 5),
		Token::BitXor => (Op::BitXor, 7),
		Token::BitAnd => (Op::BitAnd, 9),
		Token::StrictEqual => (Op::StrictEqual, 11),
		Token::StrictNotEqual => (Op::StrictNotEqual, 11),
		Token::LooseEqual => (Op::LooseEqual, 11),
		Token::LooseNotEqual => (Op::LooseNotEqual, 11),
		Token::Less => (Op::Less, 13),
		Token::LessEqual => (Op::LessEqual, 13),
		Token::Greater => (Op::Greater, 13),
		Token::GreaterEqual => (Op::GreaterEqual, 13),
		Token::InstanceOf => (Op::InstanceOf, 13),
		Token::In => (Op::HasProperty, 13),
		Token::LeftShift => (Op::LeftShift, 15),
		Token::RightShift => (Op::RightShift, 15),
		Token::UnsignedRightShift => (Op::UnsignedRightShift, 15),
		Token::Plus => (Op::Add, 17),
		Token::Minus => (Op::Subtract, 17),
		Token::Multiply => (Op::Multiply, 19),
		Token::Divide => (Op::Divide, 19),
		Token::Remainder => (Op::Remainder, 19),
		Token::Exponent => (Op::Exponent, EXPONENT_PRECEDENCE),
		_ => return None,
	})
}

enum Assignment {
	Plain,
	Binary(Op),
	Logical(u8),
}

impl Assignment {
	fn start_slots(&self, target: Task) -> u32 {
		let reference = if matches!(self, Assignment::Plain) {
			0
		} else {
			1 + u32::from(target != Task::Assignment)
		};
		1 + reference + u32::from(matches!(self, Assignment::Logical(_)))
	}
}

fn binding_source_slots(extract: Record) -> Option<u8> {
	if extract.kind != Kind::Instruction {
		return None;
	}
	Some(match Op::decode(extract.data[0])? {
		Op::GetProperty => 1,
		Op::GetIndex => 2,
		Op::BindingRestValue | Op::NextBindingValue | Op::TakeBindingRest => 0,
		_ => return None,
	})
}

fn assignment(token: Token) -> Option<Assignment> {
	Some(match token {
		Token::Assign => Assignment::Plain,
		Token::AddAssign => Assignment::Binary(Op::Add),
		Token::SubtractAssign => Assignment::Binary(Op::Subtract),
		Token::MultiplyAssign => Assignment::Binary(Op::Multiply),
		Token::DivideAssign => Assignment::Binary(Op::Divide),
		Token::RemainderAssign => Assignment::Binary(Op::Remainder),
		Token::ExponentAssign => Assignment::Binary(Op::Exponent),
		Token::LeftShiftAssign => Assignment::Binary(Op::LeftShift),
		Token::RightShiftAssign => Assignment::Binary(Op::RightShift),
		Token::UnsignedRightShiftAssign => {
			Assignment::Binary(Op::UnsignedRightShift)
		}
		Token::BitAndAssign => Assignment::Binary(Op::BitAnd),
		Token::BitOrAssign => Assignment::Binary(Op::BitOr),
		Token::BitXorAssign => Assignment::Binary(Op::BitXor),
		Token::LogicalAndAssign => Assignment::Logical(0),
		Token::LogicalOrAssign => Assignment::Logical(1),
		Token::CoalesceAssign => Assignment::Logical(2),
		_ => return None,
	})
}

pub(crate) fn directive_terminator(token: Record) -> bool {
	let kind = Token::decode(token.data[0]).unwrap();
	matches!(kind, Token::End | Token::Semicolon | Token::RightBrace)
		|| token.data[1] != 0
			&& infix(kind).is_none()
			&& !matches!(
				kind,
				Token::LeftParen
					| Token::LeftBracket
					| Token::Dot
					| Token::LogicalAnd
					| Token::LogicalOr
					| Token::Coalesce
					| Token::Question
			)
}

pub(crate) fn strict_directive(heap: &Heap<'_>, token: Record) -> bool {
	syntax::matches_text(heap, token, b"'use strict'")
		|| syntax::matches_text(heap, token, b"\"use strict\"")
}

pub(crate) fn valid(heap: &Heap<'_>, record: Record) -> bool {
	let is = |id, kind| heap.get(id).is_some_and(|entry| entry.kind == kind);
	let optional = |id, kind| id == Id::NONE || is(id, kind);
	match record.kind {
		Kind::Compiler => {
			is(record.edges[TOKEN], Kind::Token)
				&& record.data[ASYNC_CONTEXT] <= 1
				&& record.data[PARAMETER_CONTEXT] <= 1
				&& record.data[FUNCTION_CONTEXT]
					<= MAX_EVAL_CONTEXT | GENERATOR_CONTEXT
				&& record.data[NO_RETURN] <= 1
				&& is(record.edges[CONTEXT], Kind::CompilerContext)
				&& optional(record.edges[FIRST], Kind::Instruction)
				&& optional(record.edges[LAST], Kind::Instruction)
				&& optional(record.edges[TOP], Kind::Task)
		}
		Kind::CompilerContext => {
			is(record.edges[OWNER], Kind::Code)
				&& is(record.edges[SCOPE], Kind::Instruction)
				&& optional(record.edges[FUNCTION_TOKENS], Kind::Token)
				&& optional(record.edges[DECLARATION_SCOPE], Kind::Instruction)
				&& optional(
					record.edges[private_names::STATE],
					Kind::PrivateCompile,
				)
				&& Mode::decode(record.data[0]).is_some()
		}
		Kind::CompilerScope => {
			heap.get(record.edges[OUTER_SCOPE]).is_some_and(|entry| {
				entry.kind == Kind::Instruction
					&& entry.data[0] == Op::OpenScope as u8
			}) && optional(record.edges[BLOCK_VARS], Kind::Declaration)
				&& record.data[FUNCTION_BODY_SCOPE] <= 1
		}
		Kind::Task => {
			let Some(task) = Task::decode(record.data[0]) else {
				return false;
			};
			match task {
				Task::Emit if Op::decode(record.data[2]).is_none() => {
					return false;
				}
				Task::Terminator
					if !matches!(
						Op::decode(record.data[1]),
						Some(Op::Drop | Op::Throw | Op::Return | Op::EvalValue)
					) =>
				{
					return false;
				}
				Task::ControlBody | Task::Alternate | Task::TypeOf
					if !is(record.edges[1], Kind::Instruction) =>
				{
					return false;
				}
				_ => {}
			}
			let shape = match task {
				Task::DeclarationName
				| Task::DeclarationCheck
				| Task::DeclarationValue
				| Task::DeclarationEnd => {
					optional(record.edges[1], Kind::Declaration)
						&& optional(record.edges[2], Kind::Declaration)
						&& record.data[VAR_STATEMENT] <= 1
						&& record.data[CHECKING_BLOCK_VARS] <= 1
						&& record.data[CHECKING_FORMALS] <= 1
						&& record.data[BINDING_ELEMENT] <= 2
				}
				Task::DeclarationCompare => {
					is(record.edges[1], Kind::Declaration)
						&& is(record.edges[2], Kind::Declaration)
						&& record.data[VAR_STATEMENT] <= 1
						&& record.data[CHECKING_BLOCK_VARS] <= 1
						&& record.data[CHECKING_FORMALS] <= 1
						&& record.data[BINDING_ELEMENT] <= 2
						&& syntax::has_span(
							heap,
							record.edges[3],
							record.data[2],
							record.word(4),
						)
						&& syntax::has_span(
							heap,
							record.edges[4],
							record.data[3],
							record.word(4),
						)
						&& record.word(4) != 0
				}
				Task::Name | Task::ArrowLookahead | Task::ObjectValue => {
					is(record.edges[3], Kind::Token)
				}
				Task::ParameterDefault => {
					is(record.edges[1], Kind::Declaration)
						&& heap.get(record.edges[2]).is_some_and(|bind| {
							bind.kind == Kind::Instruction
								&& bind.data[0] == Op::BindParameter as u8
						})
				}
				Task::ObjectBindingKey
				| Task::ObjectBindingString
				| Task::ObjectBindingComputed
				| Task::ObjectBindingAfter
				| Task::ObjectBindingRestEnd => {
					optional(record.edges[1], Kind::Instruction)
						&& is(record.edges[2], Kind::Instruction)
						&& if task == Task::ObjectBindingString {
							is(record.edges[4], Kind::TextBuilder)
						} else {
							record.edges[4] == Id::NONE
						}
				}
				Task::ArrayBindingValue
				| Task::ArrayBindingAfter
				| Task::ArrayBindingRestEnd => {
					optional(record.edges[1], Kind::Instruction)
						&& is(record.edges[2], Kind::Instruction)
				}
				Task::NestedBindingInitializer | Task::NestedBindingDefault => {
					matches!(
						Task::decode(record.data[BINDING_CONTINUATION]),
						Some(
							Task::ObjectBindingAfter
								| Task::ArrayBindingAfter
								| Task::ArrayBindingRestEnd
								| Task::ParameterBindingEnd
						)
					) && optional(record.edges[1], Kind::Instruction)
						&& (is(record.edges[2], Kind::Instruction)
							|| record.edges[2] == Id::NONE
								&& record.data[BINDING_CONTINUATION]
									== Task::ParameterBindingEnd as u8)
						&& record.edges[3..]
							.iter()
							.all(|&edge| is(edge, Kind::Instruction))
				}
				Task::BindingPatternSource => record.edges[1..4]
					.iter()
					.all(|&edge| is(edge, Kind::Instruction)),
				Task::BindingDefaultEnd | Task::AssignmentBindingDefault => {
					let target = if task == Task::BindingDefaultEnd {
						is(record.edges[1], Kind::Declaration)
					} else {
						heap.get(record.edges[1]).is_some_and(|setter| {
							setter.kind == Kind::Instruction
								&& setter.edges[0] == Id::NONE
								&& matches!(
									Op::decode(setter.data[0]),
									Some(
										Op::SetName
											| Op::SetProperty
											| Op::SetIndex
									)
								)
						})
					};
					target
						&& heap.get(record.edges[2]).is_some_and(|gate| {
							gate.kind == Kind::Instruction
								&& gate.data[0] == Op::BindingDefault as u8
						})
				}
				Task::AssignmentBindingName
				| Task::AssignmentBindingReference => {
					record.data[BINDING_SHORTHAND] <= 1
						&& heap
							.get(record.edges[4])
							.and_then(binding_source_slots)
							.is_some()
				}
				Task::Assignment
				| Task::PropertyAssignment
				| Task::IndexAssignment => {
					(task == Task::IndexAssignment
						|| is(record.edges[3], Kind::Token))
						&& match Token::decode(record.data[2])
							.and_then(assignment)
						{
							Some(Assignment::Logical(_)) => {
								is(record.edges[1], Kind::Instruction)
							}
							Some(_) => record.edges[1] == Id::NONE,
							None => false,
						}
				}
				Task::StringLiteral
				| Task::ObjectStringKey
				| Task::JsonString
				| Task::JsonObjectString => is(record.edges[4], Kind::TextBuilder),
				Task::TemplateSegment => {
					is(record.edges[4], Kind::TextBuilder)
						&& record.data[3] <= 1
						&& if record.data[3] == 0 {
							matches!(
								Token::decode(record.data[2]),
								Some(
									Token::TemplateLiteral
										| Token::TemplateHead
								)
							)
						} else {
							matches!(
								Token::decode(record.data[2]),
								Some(
									Token::TemplateMiddle | Token::TemplateTail
								)
							)
						}
				}
				Task::TaggedTemplateCooked
				| Task::TaggedTemplateRaw
				| Task::TaggedTemplateSubstitution => {
					is(record.edges[1], Kind::TemplateSite)
						&& record.word(8) > 0
						&& matches!(
							Token::decode(record.data[2]),
							Some(
								Token::TemplateLiteral
									| Token::TemplateHead
									| Token::TemplateMiddle
									| Token::TemplateTail
							)
						)
						&& optional(record.edges[2], Kind::Text)
						&& (task != Task::TaggedTemplateCooked
							|| record.edges[2] == Id::NONE)
						&& (if task == Task::TaggedTemplateCooked {
							is(record.edges[3], Kind::Token)
						} else {
							record.edges[3] == Id::NONE
						})
						&& (if task == Task::TaggedTemplateSubstitution {
							record.edges[4] == Id::NONE
						} else {
							is(record.edges[4], Kind::TextBuilder)
						})
				}
				Task::JsonModuleEnd => is(record.edges[1], Kind::Declaration),
				Task::JsonParseEnd => record.edges[1] == Id::NONE,
				Task::CheckFunctionDirectives => {
					is(record.edges[3], Kind::Token)
				}
				Task::AsyncArrowLookahead => {
					is(record.edges[3], Kind::Token)
						&& is(record.edges[4], Kind::Token)
				}
				Task::ImportSpecifier => {
					is(record.edges[2], Kind::Import)
						&& is(record.edges[4], Kind::TextBuilder)
				}
				Task::ImportAttribute
				| Task::ImportAttributeKey
				| Task::ImportAttributeValue
				| Task::ImportAttributeCheck => {
					is(record.edges[1], Kind::ImportAttributes)
						&& is(record.edges[2], Kind::Import)
						&& match task {
							Task::ImportAttribute => {
								record.edges[3] == Id::NONE
									&& record.edges[4] == Id::NONE
							}
							Task::ImportAttributeKey => {
								record.edges[3] == Id::NONE
									&& is(record.edges[4], Kind::TextBuilder)
							}
							Task::ImportAttributeValue => {
								is(record.edges[3], Kind::Text)
									&& is(record.edges[4], Kind::TextBuilder)
							}
							Task::ImportAttributeCheck => {
								is(record.edges[3], Kind::ImportAttribute)
									&& optional(
										record.edges[4],
										Kind::TextCompare,
									)
							}
							_ => unreachable!(),
						}
				}
				Task::ExportList | Task::ExportFinish | Task::ExportFrom => {
					optional(record.edges[2], Kind::ExportAlias)
						&& optional(record.edges[4], Kind::ExportAlias)
						&& match task {
							Task::ExportList => match record.data[1] {
								0 | 3 => record.edges[3] == Id::NONE,
								1 | 2 => is(record.edges[3], Kind::Token),
								_ => false,
							},
							Task::ExportFrom => {
								optional(record.edges[1], Kind::ExportAlias)
									&& is(record.edges[3], Kind::Import)
							}
							_ => true,
						}
				}
				Task::FunctionStart
				| Task::FunctionParameters
				| Task::FunctionBody => {
					optional(record.edges[1], Kind::Instruction)
						&& optional(record.edges[2], Kind::Instruction)
						&& (optional(record.edges[4], Kind::Declaration)
							|| is(record.edges[4], Kind::Instruction))
						&& record.data[ACCESSOR_METHOD] <= SETTER
				}
				Task::FunctionName => {
					is(record.edges[3], Kind::Token)
						&& is(record.edges[4], Kind::TextBuilder)
				}
				Task::InferFunctionName => {
					heap.get(record.edges[1]).is_some_and(|entry| {
						entry.kind == Kind::Instruction
							&& matches!(
								Op::decode(entry.data[0]),
								Some(Op::PushFunction | Op::CreateClass)
							)
							|| entry.kind == Kind::Declaration
								&& entry.data[0] & lexical::HOISTED_FUNCTION
									!= 0
					}) && is(record.edges[2], Kind::TextBuilder)
				}
				Task::RegExpLiteral => {
					heap.get(record.edges[3]).is_some_and(|token| {
						token.kind == Kind::Token
							&& token.data[0] == Token::RegExp as u8
					}) && match record.data[2] {
						0 => {
							record.edges[1] == Id::NONE
								&& is(record.edges[4], Kind::TextBuilder)
						}
						1 => {
							is(record.edges[1], Kind::Text)
								&& is(record.edges[4], Kind::TextBuilder)
						}
						2 => {
							is(record.edges[1], Kind::Text)
								&& is(record.edges[4], Kind::RegExpCompile)
						}
						_ => false,
					}
				}
				Task::ClassBody
				| Task::ClassHeritage
				| Task::ClassMethod
				| Task::ClassComputed
				| Task::ClassString
				| Task::ClassStaticBlock
				| Task::ClassFieldStart
				| Task::ClassField => {
					optional(record.edges[1], Kind::Declaration)
						&& is(record.edges[2], Kind::Instruction)
						&& (is(record.edges[4], Kind::Declaration)
							|| heap.get(record.edges[4]).is_some_and(|entry| {
								entry.kind == Kind::Instruction
									&& entry.data[0] == Op::CreateClass as u8
							}))
						&& record.data[CLASS_STACK_KEY] <= 1
						&& record.data[CLASS_METHOD_ASYNC] <= 1
						&& record.data[CLASS_HAS_STATIC_ELEMENTS] <= 1
						&& record.data[ACCESSOR_METHOD] <= SETTER
						&& if task == Task::ClassString {
							is(record.edges[3], Kind::TextBuilder)
						} else if matches!(
							task,
							Task::ClassMethod
								| Task::ClassFieldStart
								| Task::ClassField
						) && record.data[CLASS_STACK_KEY] == 0
							&& record.data[CLASS_CONSTRUCTOR_METHOD] == 0
						{
							is(record.edges[3], Kind::Token)
						} else if matches!(
							task,
							Task::ClassMethod
								| Task::ClassFieldStart
								| Task::ClassField
						) {
							record.edges[3] == Id::NONE
								|| is_private_token(heap, record.edges[3])
						} else {
							record.edges[3] == Id::NONE
						}
				}
				Task::ClassInitializer => {
					is(record.edges[1], Kind::Instruction)
						&& is(record.edges[2], Kind::Instruction)
						&& is(record.edges[3], Kind::Instruction)
						&& (record.edges[4] == Id::NONE
							|| record.data[CLASS_INITIALIZER_BLOCK] == 0
								&& heap.get(record.edges[4]).is_some_and(
									|token| {
										token.kind == Kind::Token
											&& matches!(
												Token::decode(token.data[0]),
												Some(
													Token::Name
														| Token::PrivateName
												)
											)
									},
								))
						&& record.data[CLASS_INITIALIZER_BLOCK] <= 1
						&& record.data[ENCLOSING_NO_RETURN] <= 1
				}
				Task::LabelStart | Task::LabelBody | Task::LabelJump => {
					is(record.edges[3], Kind::Token)
						&& optional(record.edges[1], Kind::TextCompare)
						&& optional(record.edges[4], Kind::Task)
						&& match task {
							Task::LabelStart => record.edges[2] == Id::NONE,
							Task::LabelBody => {
								is(record.edges[2], Kind::Instruction)
							}
							_ => {
								record.data[1] <= 1
									&& optional(
										record.edges[2],
										Kind::Instruction,
									)
							}
						}
				}
				Task::SwitchClause
				| Task::SwitchCaseTest
				| Task::SwitchBody => {
					record.data[HAS_SWITCH_DEFAULT] <= 1
						&& is(record.edges[1], Kind::Instruction)
						&& is(record.edges[SWITCH_ENTRY], Kind::Instruction)
						&& optional(
							record.edges[SWITCH_MISS],
							Kind::Instruction,
						)
						&& if task == Task::SwitchCaseTest {
							is(
								record.edges[SWITCH_CASE_GUARD],
								Kind::Instruction,
							)
						} else {
							record.edges[SWITCH_CASE_GUARD] == Id::NONE
						}
				}
				Task::QuotedModuleName => {
					record.data[1] <= QUOTED_EXPORT_NAMESPACE
						&& is(record.edges[1], Kind::Token)
						&& record.data[MODULE_NAME_HIGH_SURROGATE] <= 1
						&& record.edges[4] == Id::NONE
						&& match record.data[MODULE_NAME_SCANNING] {
							0 => {
								is(record.edges[2], Kind::TextBuilder)
									&& record.edges[3] == Id::NONE
							}
							1 => {
								is(record.edges[2], Kind::Text)
									&& (record.word(8) == 0
										|| record.edges[3] != Id::NONE)
									&& syntax::valid_cursor(
										heap,
										record.edges[3],
										record.data[MODULE_NAME_OFFSET],
									)
							}
							_ => false,
						}
				}
				Task::IterationHead | Task::IterationSource => {
					record.data[1] <= FOR_ITERATION_CONST
						&& u16::from(record.data[FOR_IN])
							+ u16::from(record.data[FOR_AWAIT])
							<= 1
						&& optional(record.edges[1], Kind::Instruction)
						&& optional(record.edges[2], Kind::Instruction)
						&& match record.data[FOR_PATTERN] {
							0 => {
								is(record.edges[3], Kind::Token)
									&& optional(
										record.edges[4],
										Kind::Declaration,
									)
							}
							1 => {
								is(record.edges[3], Kind::Instruction)
									&& if task == Task::IterationSource {
										is(record.edges[4], Kind::Instruction)
									} else {
										record.edges[4] == Id::NONE
									}
							}
							FOR_TARGET_EXPRESSION => {
								is(record.edges[3], Kind::Token)
									&& record.edges[4] == Id::NONE
							}
							_ => false,
						}
				}
				Task::IterationTarget => {
					record.data[1] <= FOR_ITERATION_CONST
						&& is(record.edges[1], Kind::Instruction)
						&& is(record.edges[2], Kind::Instruction)
						&& is(record.edges[3], Kind::Token)
						&& is(record.edges[4], Kind::Token)
				}
				Task::IterationBody => {
					record.data[1] <= FOR_ITERATION_CONST
						&& is(record.edges[1], Kind::Instruction)
						&& optional(record.edges[2], Kind::Instruction)
						&& is(record.edges[3], Kind::Instruction)
						&& optional(record.edges[4], Kind::Instruction)
				}
				Task::OptionalFinish => {
					is(record.edges[1], Kind::Instruction)
						&& is(record.edges[4], Kind::Instruction)
				}
				Task::ImportList
				| Task::ImportFrom
				| Task::ImportNamespace
				| Task::ImportAfterDefault => {
					is(record.edges[2], Kind::Import)
						&& optional(record.edges[3], Kind::Token)
				}
				_ => {
					optional(record.edges[1], Kind::Instruction)
						&& optional(record.edges[2], Kind::Instruction)
				}
			};
			shape && optional(record.edges[0], Kind::Task)
		}
		Kind::Instruction => {
			Op::decode(record.data[0]).is_some()
				&& Value::decode(&record).is_some()
				&& (record.data[0] != Op::LogicalGate as u8
					|| record.data[1] <= 2 && record.data[2] <= 2)
				&& (record.data[0] != Op::PushCompletion as u8
					|| record.data[1] <= 1)
				&& optional(record.edges[0], Kind::Instruction)
				&& match Op::decode(record.data[0]) {
					Some(Op::DynamicImport) => {
						is(record.edges[2], Kind::Code)
							&& record.data[IMPORT_OPTIONS] <= 1
					}
					Some(
						op @ (Op::ImportSpecifierValue | Op::ImportWithValue),
					) => {
						heap.get(record.edges[0]).is_some_and(|next| {
							next.kind == Kind::Instruction
								&& next.data[0] == Op::DynamicImport as u8
						}) && if op == Op::ImportWithValue {
							is(record.edges[2], Kind::ImportOptions)
						} else {
							record.edges[2] == Id::NONE
						}
					}
					Some(Op::ImportMeta) => is(record.edges[2], Kind::Code),
					Some(Op::OpenSuperProperty) => record.data[1] <= 1,
					Some(Op::GetIndex) => record.data[PRIVATE_INDEX] <= 1,
					Some(Op::StringIndexValue) => {
						is(record.edges[2], Kind::StringIndex)
					}
					Some(Op::IteratorLimitValue) => {
						is(record.edges[2], Kind::IteratorProtocol)
							&& crate::iterator_helper::Method::decode(
								record.data[1],
							)
							.is_some_and(|method| !method.has_callback())
					}
					Some(Op::IteratorHelperValue) => {
						is(record.edges[2], Kind::IteratorHelper)
					}
					Some(Op::GroupByKey) => {
						record.data[1] <= 1
							&& is(record.edges[2], Kind::GroupBy)
					}
					Some(Op::SetOperationValue) => {
						record.data[1] <= 1
							&& is(record.edges[2], Kind::SetOperation)
					}
					Some(Op::ParseIntRadix) => is(record.edges[2], Kind::Text),
					Some(Op::ArrayBuildValue) => {
						is(record.edges[2], Kind::ArrayBuild)
					}
					Some(Op::ArrayMutationValue) => {
						is(record.edges[2], Kind::ArrayMutation)
					}
					Some(Op::ArrayPushValue) => {
						is(record.edges[2], Kind::ArrayPush)
					}
					Some(Op::ArrayReorderValue) => {
						is(record.edges[2], Kind::ArrayReorder)
					}
					Some(Op::ArraySortValue) => {
						is(record.edges[2], Kind::ArraySort)
					}
					Some(Op::ArrayFlattenValue) => {
						is(record.edges[2], Kind::ArrayFlatten)
					}
					Some(Op::StringUnicodeValue) => {
						is(record.edges[2], Kind::StringUnicode)
					}
					Some(Op::StringNormalizeValue) => {
						is(record.edges[2], Kind::StringNormalize)
					}
					Some(Op::StringCompareValue) => {
						is(record.edges[2], Kind::StringCompare)
					}
					Some(Op::StringReplaceValue) => {
						is(record.edges[2], Kind::StringReplace)
					}
					Some(Op::RegExpReplaceValue) => {
						is(record.edges[2], Kind::RegExpReplace)
					}
					Some(Op::ErrorStringValue) => {
						is(record.edges[2], Kind::ErrorString)
					}
					Some(Op::ErrorInitValue) => {
						is(record.edges[2], Kind::ErrorInit)
					}
					Some(Op::PromiseStaticValue | Op::PromiseTryResult) => {
						is(record.edges[2], Kind::PromiseStatic)
					}
					Some(Op::PromiseSpeciesValue) => {
						is(record.edges[2], Kind::PromiseSpecies)
					}
					Some(
						Op::ProxyGetTrap
						| Op::ProxyGetTrapResult
						| Op::ProxyGetDescriptor
						| Op::ProxyGetCompare
						| Op::ProxyGetFinish,
					) => is(record.edges[2], Kind::ProxyGet),
					Some(op @ (Op::ProxyCallTrap | Op::ProxyCallArguments)) => {
						record.data[1] <= 1
							&& crate::proxy::call::valid_stage(
								heap,
								record.edges[2],
								record.data[1],
								op == Op::ProxyCallArguments,
							)
					}
					Some(Op::ProxyConstructionPrototype) => {
						record.data[1] <= 1
							&& (record.edges[2] == Id::NONE
								|| crate::object::valid_constructor_reference(
									heap,
									record.edges[2],
								))
					}
					Some(Op::ProxyPropertyTest) => {
						crate::proxy::property::valid(heap, record)
					}
					Some(Op::ProxyDescriptor) => {
						crate::proxy::descriptor::valid_resume(heap, record)
					}
					Some(Op::ProxyKeys) => {
						crate::proxy::keys::valid_resume(heap, record)
					}
					Some(Op::ProxyIntegrityResult) => {
						is(record.edges[1], Kind::Native)
							&& is(record.edges[2], Kind::ProxyIntegrity)
					}
					Some(Op::ProxyDefine) => {
						crate::proxy::define::valid_resume(heap, record)
					}
					Some(Op::ProxySet) => {
						crate::proxy::set::Phase::decode(record.data[1])
							.is_some()
							&& is(record.edges[2], Kind::ProxySet)
					}
					Some(
						op @ (Op::ProxyPrototypeTrap
						| Op::ProxyPrototypeTrapResult
						| Op::ProxyPrototypeExtensible
						| Op::ProxyPrototypeInvariant
						| Op::ProxyPrototypeForwarded),
					) => {
						is(record.edges[2], Kind::ProxyPrototype)
							&& (!matches!(
								op,
								Op::ProxyPrototypeExtensible
									| Op::ProxyPrototypeInvariant
							) || crate::proxy::prototype::parent(
								heap,
								record.edges[2],
							)
							.is_some())
					}
					Some(
						op @ (Op::ProxyExtensibilityTrap
						| Op::ProxyExtensibilityResult
						| Op::ProxyExtensibilityInvariant),
					) => {
						crate::proxy::Extensibility::decode(record.data[1])
							.is_some()
							&& record.data[2] <= 1
							&& if op == Op::ProxyExtensibilityInvariant {
								record.edges[2] == Id::NONE
							} else {
								is(record.edges[2], Kind::Operand)
							}
					}
					Some(
						Op::PromiseInvokeThen
						| Op::PromiseFinallyCallbackResult
						| Op::PromiseFinallyResolved,
					) => {
						record.data[1] <= 1
							&& optional(record.edges[2], Kind::Operand)
					}
					Some(Op::PromiseCombinatorValue) => {
						is(record.edges[2], Kind::PromiseCombinator)
					}
					Some(Op::RegExpDerivedValue) => {
						heap.get(record.edges[2]).is_some_and(|state| {
							matches!(
								state.kind,
								Kind::RegExpSplit
									| Kind::RegExpMatchAll
									| Kind::RegExpIterator
									| Kind::StringMatchAll
							)
						})
					}
					Some(Op::IteratorConsumerValue) => {
						is(record.edges[2], Kind::IteratorConsumer)
					}
					Some(Op::JsonReviveValue) => {
						is(record.edges[2], Kind::JsonRevive)
					}
					Some(Op::JsonStringifyValue) => {
						is(record.edges[2], Kind::JsonStringify)
					}
					Some(Op::DateSetterValue) => {
						is(record.edges[2], Kind::DateSetter)
					}
					Some(Op::DateCalendarValue) => {
						is(record.edges[2], Kind::DateCalendar)
					}
					Some(Op::CollectionInputValue) => {
						is(record.edges[2], Kind::CollectionInput)
					}
					Some(Op::StringSplitValue) => {
						is(record.edges[2], Kind::StringSplit)
					}
					Some(Op::StringSearchValue) => {
						is(record.edges[2], Kind::StringSearch)
					}
					Some(Op::StringRawValue) => {
						is(record.edges[2], Kind::StringRaw)
					}
					Some(Op::StringAssemblyValue) => {
						is(record.edges[2], Kind::StringAssembly)
					}
					Some(Op::DataViewValue) => {
						is(record.edges[2], Kind::DataViewOperation)
					}
					Some(Op::RegExpValue) => {
						is(record.edges[2], Kind::RegExpOperation)
					}
					Some(Op::StringCodeUnitValue) => {
						is(record.edges[2], Kind::StringCodeUnits)
					}
					Some(Op::BufferMaximumValue) => {
						record.edges[1] == record.edges[2]
					}
					Some(Op::BufferSliceValue) => {
						is(record.edges[2], Kind::BufferSlice)
					}
					Some(Op::ArrayConcatValue) => {
						is(record.edges[2], Kind::ArrayConcat)
					}
					Some(Op::TypedArrayInputValue) => {
						is(record.edges[2], Kind::TypedArrayInput)
					}
					Some(Op::TypedArrayDefinitionValue) => {
						is(record.edges[2], Kind::PropertyDefinition)
					}
					Some(Op::TypedArraySetValue) => {
						is(record.edges[2], Kind::TypedArraySet)
					}
					Some(Op::TypedArrayFillValue) => {
						is(record.edges[2], Kind::TypedArrayFill)
					}
					Some(Op::TypedArrayRangeValue) => {
						is(record.edges[2], Kind::TypedArrayRange)
					}
					Some(Op::TypedArrayCopyWithinValue) => {
						is(record.edges[2], Kind::TypedArrayCopyWithin)
					}
					Some(Op::TypedArrayOfValue) => {
						is(record.edges[2], Kind::TypedArrayOf)
					}
					Some(Op::TypedArrayFromValue) => {
						is(record.edges[2], Kind::TypedArrayFrom)
					}
					Some(Op::YieldDelegateResult) => {
						is(record.edges[2], Kind::GeneratorDelegation)
							&& record.data[1] <= 1
					}
					Some(Op::YieldDelegateResume) => {
						is(record.edges[2], Kind::GeneratorDelegation)
							&& matches!(
								crate::generator::Resume::decode(
									record.data[1]
								),
								Some(
									crate::generator::Resume::Return
										| crate::generator::Resume::Throw
								)
							)
					}
					Some(Op::GeneratedArgument) => {
						is(record.edges[2], Kind::Generated)
					}
					Some(Op::TypedArrayWriteValue) => {
						heap.get(record.edges[0]).is_some_and(|origin| {
							origin.kind == Kind::Instruction
								&& match Op::decode(origin.data[0]) {
									Some(Op::SetProperty) => {
										record.data[1] == 0
									}
									Some(Op::SetIndex | Op::DefineIndex) => {
										record.data[1] == 1
									}
									_ => false,
								}
						}) && record.edges[2..]
							.iter()
							.all(|&edge| edge == Id::NONE)
					}
					Some(Op::Call | Op::Construct) => {
						optional(record.edges[2], Kind::Code)
							&& record.data[SUPER_CALL]
								<= u8::from(
									record.data[0] == Op::Construct as u8,
								)
							&& if record.data[0] == Op::Call as u8 {
								record.data[EVAL_CONTEXT] <= MAX_EVAL_CONTEXT
							} else {
								record.data[FORWARD_SUPER_ARGUMENTS]
									<= record.data[SUPER_CALL]
							}
					}
					Some(Op::ResolveName) => record.data[OPTIONAL_NAME] <= 1,
					Some(Op::UpdateValue) => {
						record.data[UPDATE_REFERENCE_SLOTS] <= 2
							&& record.data[UPDATE_POSTFIX] <= 1
							&& heap.get(record.edges[0]).is_some_and(|next| {
								next.kind == Kind::Instruction
									&& matches!(
										Op::decode(next.data[0]),
										Some(Op::Add | Op::Subtract)
									)
							})
					}
					Some(Op::EnterLoop) => {
						optional(record.edges[2], Kind::Instruction)
					}
					Some(Op::EnterLabel) => {
						record.edges[2] == Id::NONE
							|| branch_target(heap, record.edges[2]).is_some()
					}
					Some(Op::BreakLoop | Op::ContinueLoop) => {
						record.edges[1] == Id::NONE
							|| branch_target(heap, record.edges[1]).is_some_and(
								|target| {
									target
										== if record.data[0]
											== Op::BreakLoop as u8
										{
											Op::EnterLabel
										} else {
											Op::EnterLoop
										}
								},
							)
					}
					Some(Op::NextIteration) => {
						optional(record.edges[1], Kind::Instruction)
					}
					Some(Op::StartIteration) => {
						u16::from(record.data[ENUMERATE_KEYS])
							+ u16::from(record.data[ASYNC_ITERATION])
							<= 1
					}
					Some(Op::RequireBindingObject) => {
						record.data[ENUMERATE_KEYS] <= 1
					}
					Some(Op::StartBindingIteration) => {
						record.data[ENUMERATE_KEYS] == 0
							&& record.data[ASYNC_ITERATION] == 0
					}
					Some(Op::ReadParameter) => record.data[PARAMETER_REST] <= 1,
					Some(Op::ArrayPopContinue) => {
						crate::array_pop::valid(heap, record)
					}
					Some(Op::ArrayLikeValue) => {
						is(record.edges[2], Kind::ApplyArguments)
					}
					Some(Op::ArrayJoinString | Op::ArrayJoinMethod) => {
						is(record.edges[2], Kind::ArrayJoin)
					}
					Some(Op::ArrayTraversalResult) => {
						is(record.edges[2], Kind::ArrayTraversal)
					}
					Some(Op::FinishAsyncThenable) => {
						record.edges[0] == Id::NONE
							&& is(record.edges[2], Kind::ThenableLookup)
					}
					Some(Op::RotateBindingInputs) => {
						(1..=2).contains(&record.data[BINDING_SOURCE_SLOTS])
							&& (1..=2)
								.contains(&record.data[BINDING_TARGET_SLOTS])
					}
					Some(
						Op::NextBindingValue
						| Op::TakeBindingRest
						| Op::BindingRestValue,
					) => record.data[BINDING_TARGET_SLOTS] <= 2,
					Some(Op::OptionalGate) => {
						record.data[1] <= 1
							&& optional(record.edges[1], Kind::Instruction)
					}
					Some(Op::BindParameter) => {
						optional(record.edges[2], Kind::Instruction)
					}
					Some(Op::DescriptorField) => {
						record.data[1] <= 1
							&& is(record.edges[2], Kind::PropertyDefinition)
					}
					Some(Op::ArrayLengthValue) => {
						is(record.edges[2], Kind::ArrayLengthChange)
					}
					Some(Op::OwnValueResult) => {
						is(record.edges[2], Kind::OwnValues)
					}
					Some(Op::ObjectTagResult) => {
						is(record.edges[2], Kind::ObjectTag)
					}
					Some(Op::IteratorProtocolResult | Op::CloseIteration) => {
						record.data[1] <= 1
							&& record.data[2] <= 1
							&& is(record.edges[2], Kind::IteratorProtocol)
					}
					Some(Op::BulkDescriptorValue) => {
						is(record.edges[2], Kind::BulkDefinitions)
					}
					Some(Op::AssignPropertyResult) => {
						record.data[1] <= 1
							&& is(record.edges[2], Kind::ObjectAssign)
					}
					Some(Op::CoercionResult) => {
						record.data[1] <= 1
							&& is(record.edges[2], Kind::Coercion)
					}
					Some(Op::DefineProperty | Op::DefineIndex) => {
						record.data[ACCESSOR_MODE] <= SETTER
					}
					Some(Op::OptionalEnd) => {
						is(record.edges[1], Kind::Instruction)
					}
					Some(Op::PushFunction) => {
						record.data[2] <= 1
							&& record.data[LEXICAL_THIS] <= 1
							&& record.data[METHOD] <= 1
							&& if record.edges[2] == Id::NONE {
								optional(record.edges[3], Kind::Text)
							} else {
								is(record.edges[2], Kind::Declaration)
									&& is(record.edges[3], Kind::Text)
									&& record.data[LEXICAL_THIS] == 0
									&& record.data[METHOD] == 0
							}
					}
					Some(Op::CreateClass) => {
						is(record.edges[1], Kind::Instruction)
							&& optional(record.edges[3], Kind::Text)
					}
					Some(Op::CloseScope) => {
						record.edges[2] == Id::NONE
							|| heap.get(record.edges[2]).is_some_and(|entry| {
								entry.kind == Kind::Instruction
									&& entry.data[0] == Op::CreateClass as u8
							})
					}
					Some(Op::DefineClassMethod | Op::DefineClassIndex) => {
						record.data[STATIC_METHOD] <= 1
							&& record.data[ACCESSOR_MODE] <= SETTER
					}
					Some(Op::AddClassField | Op::AddClassFieldIndex) => {
						record.data[STATIC_METHOD] <= 1
					}
					Some(Op::InitializeInstanceElements) => {
						record.data[POP_FIELD_RECEIVER] <= 1
					}
					_ => true,
				}
				&& if matches!(
					Op::decode(record.data[0]),
					Some(
						Op::ResolveName
							| Op::GetProperty
							| Op::TrackBindingName
							| Op::SetName
							| Op::DefineProperty
							| Op::DefineClassMethod
							| Op::AddClassField
							| Op::DeleteProperty
							| Op::SetProperty
							| Op::BigIntLiteral
					)
				) {
					record.word(16) != 0
						&& record.edges[1] != Id::NONE
						&& crate::syntax::has_span(
							heap,
							record.edges[1],
							record.data[1],
							record.word(16),
						)
				} else if record.data[0] == Op::OpenScope as u8 {
					record.data[GENERATOR_ENTRY] <= 1
						&& optional(record.edges[1], Kind::Declaration)
						&& crate::linking::valid_aliases(heap, record.edges[2])
						&& optional(record.edges[3], Kind::Environment)
						&& (optional(
							record.edges[BLOCK_METADATA],
							Kind::CompilerScope,
						) || is(
							record.edges[crate::module::IMPORT_META],
							Kind::Object,
						))
				} else if matches!(
					Op::decode(record.data[0]),
					Some(Op::Initialize | Op::BindParameter)
				) {
					is(record.edges[1], Kind::Declaration)
				} else if record.data[0] == Op::AccessorResult as u8 {
					is(record.edges[1], Kind::Operand)
				} else if record.data[0] == Op::ClassElementResult as u8 {
					record.data[1] <= 1
						&& is(record.edges[1], Kind::ClassElementState)
						&& if record.data[1] == 0 {
							record.edges[2] == Id::NONE
						} else {
							crate::evaluation::valid_stack_slot(
								heap,
								record.edges[2],
							)
						}
				} else if record.data[0] == Op::TypedArrayWriteValue as u8 {
					is(record.edges[1], Kind::TypedArray)
				} else if record.data[0] == Op::TypedArrayDefinitionValue as u8
				{
					is(record.edges[1], Kind::Native)
						|| is(record.edges[1], Kind::ClassElementState)
				} else if record.data[0] == Op::OwnValueResult as u8 {
					is(record.edges[1], Kind::Native)
						|| is(record.edges[1], Kind::ImportOptions)
				} else if matches!(
					Op::decode(record.data[0]),
					Some(
						Op::DescriptorField
							| Op::ArrayIteratorValue
							| Op::ArrayIteratorLength
							| Op::ArrayPopContinue
							| Op::ArrayLikeValue
							| Op::ArrayJoinString
							| Op::ArrayJoinMethod
							| Op::ArrayTraversalResult
							| Op::StringIndexValue
							| Op::StringSearchValue
							| Op::StringSplitValue
							| Op::CollectionInputValue
							| Op::CollectionForEachValue
							| Op::DateCalendarValue
							| Op::DateSetterValue
							| Op::JsonStringifyValue
							| Op::JsonReviveValue
							| Op::IteratorConsumerValue
							| Op::IteratorHelperValue
							| Op::IteratorLimitValue
							| Op::GroupByKey
							| Op::SetOperationValue
							| Op::ParseIntRadix
							| Op::ArrayBuildValue
							| Op::ArrayMutationValue
							| Op::ArrayPushValue
							| Op::ArrayReorderValue
							| Op::ArraySortValue
							| Op::ArrayFlattenValue
							| Op::StringUnicodeValue
							| Op::StringNormalizeValue
							| Op::StringCompareValue
							| Op::StringReplaceValue
							| Op::RegExpReplaceValue
							| Op::RegExpDerivedValue
							| Op::ErrorStringValue
							| Op::ErrorInitValue
							| Op::PromiseStaticValue
							| Op::PromiseSpeciesValue
							| Op::PromiseTryResult
							| Op::PromiseCombinatorValue
							| Op::PromiseElementValue
							| Op::BuiltinInputValue
							| Op::StringRawValue
							| Op::StringAssemblyValue
							| Op::DataViewValue
							| Op::RegExpValue
							| Op::StringCodeUnitValue
							| Op::BufferMaximumValue
							| Op::BufferSliceValue
							| Op::ArrayConcatValue
							| Op::TypedArrayInputValue
							| Op::TypedArraySetValue
							| Op::TypedArrayFillValue
							| Op::TypedArrayRangeValue
							| Op::TypedArrayCopyWithinValue
							| Op::TypedArrayOfValue
							| Op::TypedArrayFromValue
							| Op::GeneratedArgument
							| Op::ObjectTagResult
							| Op::BulkDescriptorValue
					)
				) {
					is(record.edges[1], Kind::Native)
				} else if matches!(
					Op::decode(record.data[0]),
					Some(
						Op::CoercionResult
							| Op::AssignPropertyResult
							| Op::ProxyIntegrityResult
							| Op::ArrayLengthValue
							| Op::BindResult
					)
				) {
					is(record.edges[1], Kind::Native)
						|| record.data[0] == Op::ArrayLengthValue as u8
							&& is(record.edges[1], Kind::ClassElementState)
						|| record.edges[1] == record.edges[2]
				} else if matches!(
					Op::decode(record.data[0]),
					Some(
						Op::ProxyCallTrap
							| Op::ProxyCallArguments
							| Op::ProxyConstructionPrototype
					)
				) {
					is(record.edges[1], Kind::Native)
				} else if record.data[0] == Op::ForInProxyResult as u8 {
					crate::for_in::Read::decode(record.data[1]).is_some()
						&& heap.get(record.edges[1]).is_some_and(|entry| {
							entry.kind == Kind::Iteration
								&& entry.data[crate::for_in::MODE] == 1
						})
				} else if record.data[0] == Op::ProxyPrototypeWalk as u8 {
					crate::object::from_id(heap, record.edges[1]).is_some()
				} else if record.data[0] == Op::InstanceOfValue as u8 {
					is(record.edges[1], Kind::HasInstance)
						&& record.edges[2..]
							.iter()
							.all(|&edge| edge == Id::NONE)
				} else if record.data[0] == Op::WeakRefConstruct as u8 {
					let phase = record.data[1];
					phase <= 1
						&& record.data[2..].iter().all(|&byte| byte == 0)
						&& record.edges[1] == Id::NONE
						&& crate::weak::valid_target(heap, record.edges[2])
						&& (if phase == 0 {
							record.edges[3] == Id::NONE
								&& record.edges[4] == Id::NONE
						} else {
							optional(record.edges[3], Kind::KeepAlive)
								&& crate::object::valid_prototype(
									heap,
									record.edges[4],
								)
						})
				} else if record.data[0]
					== Op::FinalizationRegistryConstruct as u8
				{
					record.data[1..].iter().all(|&byte| byte == 0)
						&& record.edges[1] == Id::NONE
						&& is(record.edges[2], Kind::Operand)
						&& crate::intrinsic::callable(
							heap.read(record.edges[2]),
						)
						&& record.edges[3] == Id::NONE
						&& record.edges[4] == Id::NONE
				} else if record.data[0] == Op::ProxyPropertyTest as u8 {
					heap.get(record.edges[1]).is_some_and(|target| {
						target.kind == Kind::Operand
							&& !crate::coercion::is_primitive(target)
					})
				} else if record.data[0] == Op::PromiseInvokeThen as u8 {
					is(record.edges[1], Kind::Operand)
				} else if matches!(
					Op::decode(record.data[0]),
					Some(
						Op::ProxyExtensibilityTrap
							| Op::ProxyExtensibilityResult
							| Op::ProxyExtensibilityInvariant
					)
				) {
					heap.get(record.edges[1]).is_some_and(|input| {
						input.kind == Kind::Operand
							&& input.data[0] == crate::intrinsic::PROXY
					})
				} else if record.data[0]
					== Op::PromiseFinallyCallbackResult as u8
				{
					is(record.edges[1], Kind::PromiseFinallyContext)
				} else if record.data[0] == Op::PromiseFinallyResolved as u8 {
					record.edges[1] == Id::NONE
				} else if record.data[0] == Op::IteratorProtocolResult as u8 {
					record.edges[1] == Id::NONE
						|| record.edges[1] == record.edges[2]
						|| is(record.edges[1], Kind::Native)
						|| heap.get(record.edges[1]).is_some_and(|frame| {
							frame.kind == Kind::ArraySpread
								&& crate::array::spread_state(frame).0
									== record.edges[2]
						})
				} else if record.data[0] == Op::PushText as u8 {
					is(record.edges[1], Kind::Text)
				} else if record.data[0] == Op::RegExpLiteral as u8 {
					crate::regexp::ready(heap, record.edges[1])
				} else if record.data[0] == Op::TemplateObject as u8 {
					is(record.edges[1], Kind::TemplateSite)
				} else {
					optional(record.edges[1], Kind::Instruction)
				}
		}
		_ => unreachable!(),
	}
}
