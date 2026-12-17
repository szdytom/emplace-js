use crate::heap::{Heap, Id, Record};
use crate::{MemoryError, Value, error, math, object, syntax, text};

pub(crate) const PRIMITIVE: u8 = 0;
pub(crate) const NATIVE_FUNCTION: u8 = 1;
pub(crate) const NAMESPACE: u8 = 2;
pub(crate) const BUILTIN_FUNCTION: u8 = 3;
pub(crate) const SCRIPT_FUNCTION: u8 = 4;
pub(crate) const SCRIPT_RECEIVER: usize = 2;
pub(crate) const PROMISE: u8 = 5;
pub(crate) const MODULE_NAMESPACE: u8 = 6;
pub(crate) const ORDINARY_OBJECT: u8 = 7;
pub(crate) const TEXT: u8 = 8;
pub(crate) const WEAK_REFERENCE: u8 = 10;
pub(crate) const REGISTRY: u8 = 11;
pub(crate) const ARRAY_BUFFER: u8 = 12;
pub(crate) const TYPED_ARRAY: u8 = 13;
pub(crate) const ARRAY: u8 = 14;
pub(crate) const SPREAD_ARGUMENT: usize = 6;
pub(crate) const ERROR_OBJECT: u8 = 15;
pub(crate) const SYMBOL: u8 = 16;
pub(crate) const BIGINT: u8 = 17;
pub(crate) const PROXY: u8 = 18;

const BUILTIN_LOW: usize = 1;
const BUILTIN_HIGH: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub(crate) enum Builtin {
	Random = 1,
	Now,
	Max,
	Min,
	Eval,
	Function,
	Date,
	DateMethod,
	WeakRef,
	WeakDeref,
	FinalizationRegistry,
	Register,
	Unregister,
	ArrayBuffer,
	TypedArray,
	MathNumeric,
	Array,
	IsArray,
	ArrayPush,
	ArrayPop,
	PromiseResolve,
	PromiseReject,
	PromiseThen,
	PromiseCatch,
	PromiseConstructor,
	PromiseResolveFunction,
	PromiseRejectFunction,
	ErrorConstructor,
	PromiseFinally,
	PromiseWithResolvers,
	PromiseAll,
	PromiseRace,
	Object,
	Number,
	NumberIsFinite,
	NumberIsNaN,
	NumberIsInteger,
	NumberIsSafeInteger,
	PromiseTry,
	ObjectIs,
	PromiseAllSettled,
	PromiseAny,
	JsonParse,
	ObjectCreate,
	ObjectGetPrototypeOf,
	ObjectSetPrototypeOf,
	ReflectSetPrototypeOf,
	FunctionCall,
	ObjectHasOwn,
	ReflectHas,
	ObjectKeys,
	JsonStringify,
	ObjectGetOwnPropertyDescriptor,
	ReflectGetOwnPropertyDescriptor,
	ObjectDefineProperty,
	ReflectDefineProperty,
	ObjectPreventExtensions,
	ReflectPreventExtensions,
	ObjectIsExtensible,
	ReflectIsExtensible,
	HasOwnProperty,
	PropertyIsEnumerable,
	ReflectDeleteProperty,
	ObjectToString,
	ObjectValueOf,
	ObjectGetOwnPropertyNames,
	String,
	StringToString,
	StringValueOf,
	FunctionApply,
	ReflectApply,
	FunctionBind,
	BoundFunction,
	ReflectGetPrototypeOf,
	ObjectIsPrototypeOf,
	Hypot,
	ThrowTypeError,
	ArrayJoin,
	ObjectValues,
	ObjectEntries,
	Symbol,
	SymbolFor,
	SymbolKeyFor,
	SymbolToString,
	SymbolValueOf,
	SymbolDescription,
	ObjectGetOwnPropertySymbols,
	ReflectOwnKeys,
	SymbolToPrimitive,
	ArrayValues,
	ArrayKeys,
	ArrayEntries,
	StringIterator,
	ArrayIteratorNext,
	StringIteratorNext,
	IteratorIdentity,
	TypedArrayValues,
	ObjectDefineProperties,
	ObjectGetOwnPropertyDescriptors,
	ObjectAssign,
	ArrayToString,
	ArrayEvery,
	ArraySome,
	ArrayForEach,
	ArrayReduce,
	ArrayReduceRight,
	ArrayIncludes,
	ArrayIndexOf,
	ArrayLastIndexOf,
	ArrayFind,
	ArrayFindIndex,
	ArrayFindLast,
	ArrayFindLastIndex,
	StringAt,
	StringCharAt,
	StringCharCodeAt,
	StringCodePointAt,
	ArrayAt,
	ArrayMap,
	ArrayFilter,
	StringRaw,
	ObjectSeal,
	ObjectFreeze,
	ObjectIsSealed,
	ObjectIsFrozen,
	StringSlice,
	StringSubstring,
	StringConcat,
	StringRepeat,
	DataView,
	DataViewMethod,
	ArrayBufferIsView,
	ArrayBufferGetter,
	ArrayBufferResize,
	ArrayBufferTransfer,
	ArrayBufferTransferToFixed,
	ArrayBufferSlice,
	ArrayConcat,
	TypedArrayIntrinsic,
	Species,
	TypedArrayGetter,
	TypedArrayJoin,
	TypedArrayTraversal,
	TypedArrayKeys,
	TypedArrayEntries,
	TypedArraySet,
	TypedArrayFill,
	TypedArraySubarray,
	TypedArraySlice,
	TypedArrayCopyWithin,
	GeneratorNext,
	GeneratorReturn,
	GeneratorThrow,
	GeneratorFunction,
	AsyncFunction,
	AsyncGeneratorFunction,
	AsyncGeneratorNext,
	AsyncGeneratorReturn,
	AsyncGeneratorThrow,
	StringTrim,
	StringTrimStart,
	StringTrimEnd,
	StringStartsWith,
	StringEndsWith,
	StringIncludes,
	StringIndexOf,
	StringLastIndexOf,
	StringSplit,
	ArraySlice,
	Map,
	Set,
	CollectionMethod,
	CollectionNext,
	DateUtc,
	DateParse,
	DatePrimitive,
	DateSetter,
	DateToJson,
	NumberValueOf,
	NumberToString,
	NumberToLocaleString,
	NumberToFixed,
	NumberToExponential,
	NumberToPrecision,
	Iterator,
	IteratorFrom,
	IteratorWrapNext,
	IteratorWrapReturn,
	IteratorConstructorGetter,
	IteratorConstructorSetter,
	IteratorTagGetter,
	IteratorTagSetter,
	IteratorConsumer,
	IteratorCreateHelper,
	IteratorHelperNext,
	IteratorHelperReturn,
	ObjectGroupBy,
	MapGroupBy,
	SetOperation,
	ParseFloat,
	ParseInt,
	GlobalIsFinite,
	GlobalIsNaN,
	EncodeUri,
	EncodeUriComponent,
	DecodeUri,
	DecodeUriComponent,
	ObjectFromEntries,
	ArrayFrom,
	ArrayOf,
	ArrayFill,
	ArrayCopyWithin,
	BigInt,
	BigIntToLocaleString,
	BigIntToString,
	BigIntValueOf,
	BigIntAsIntN,
	BigIntAsUintN,
	ReflectConstruct,
	RegExp,
	RegExpExec,
	RegExpTest,
	RegExpFlag,
	RegExpFlags,
	RegExpSource,
	RegExpEscape,
	RegExpToString,
	StringFromCharCode,
	StringFromCodePoint,
	RegExpSearch,
	StringSearchRegExp,
	RegExpMatch,
	StringMatchRegExp,
	Boolean,
	BooleanToString,
	BooleanValueOf,
	ArrayReverse,
	ArrayToReversed,
	ArrayWith,
	ArrayToSpliced,
	ArraySplice,
	ArrayShift,
	ArrayUnshift,
	ArraySort,
	ArrayToSorted,
	TypedArraySort,
	TypedArrayToSorted,
	TypedArrayReorder,
	ArrayFlat,
	ArrayFlatMap,
	StringPadStart,
	StringPadEnd,
	StringIsWellFormed,
	StringToWellFormed,
	StringToLowerCase,
	StringToUpperCase,
	StringToLocaleLowerCase,
	StringToLocaleUpperCase,
	StringReplace,
	StringReplaceAll,
	RegExpReplace,
	RegExpSplit,
	RegExpMatchAll,
	RegExpIteratorNext,
	StringMatchAll,
	ErrorToString,
	PromiseCapabilityExecutor,
	PromiseElementResolve,
	PromiseElementReject,
	WeakMap,
	WeakSet,
	ReflectGet,
	ReflectSet,
	FunctionToString,
	PromiseFinallyFulfilled,
	PromiseFinallyRejected,
	PromiseFinallyValue,
	PromiseFinallyThrow,
	Proxy,
	ProxyRevocable,
	ProxyRevoke,
	TypedArrayOf,
	TypedArrayFrom,
	ArrayToLocaleString,
	ObjectToLocaleString,
	TypedArrayToLocaleString,
	FunctionHasInstance,
	StringNormalize,
	StringLocaleCompare,
	StringSubstr,
}

impl Builtin {
	pub(crate) fn closure_context(self) -> Option<crate::heap::Kind> {
		use crate::heap::Kind;
		Some(match self {
			Self::PromiseResolveFunction | Self::PromiseRejectFunction => {
				Kind::PromiseResolver
			}
			Self::PromiseCapabilityExecutor => Kind::PromiseCapability,
			Self::PromiseFinallyFulfilled | Self::PromiseFinallyRejected => {
				Kind::PromiseFinallyContext
			}
			Self::PromiseFinallyValue | Self::PromiseFinallyThrow => {
				Kind::Operand
			}
			Self::ProxyRevoke => Kind::ProxyRevoker,
			Self::PromiseElementResolve | Self::PromiseElementReject => {
				Kind::PromiseCombinatorElement
			}
			_ => return None,
		})
	}

	pub(crate) fn decode(code: impl Into<u16>) -> Option<Self> {
		Some(match code.into() {
			1 => Self::Random,
			2 => Self::Now,
			3 => Self::Max,
			4 => Self::Min,
			5 => Self::Eval,
			6 => Self::Function,
			7 => Self::Date,
			8 => Self::DateMethod,
			9 => Self::WeakRef,
			10 => Self::WeakDeref,
			11 => Self::FinalizationRegistry,
			12 => Self::Register,
			13 => Self::Unregister,
			14 => Self::ArrayBuffer,
			15 => Self::TypedArray,
			16 => Self::MathNumeric,
			17 => Self::Array,
			18 => Self::IsArray,
			19 => Self::ArrayPush,
			20 => Self::ArrayPop,
			21 => Self::PromiseResolve,
			22 => Self::PromiseReject,
			23 => Self::PromiseThen,
			24 => Self::PromiseCatch,
			25 => Self::PromiseConstructor,
			26 => Self::PromiseResolveFunction,
			27 => Self::PromiseRejectFunction,
			28 => Self::ErrorConstructor,
			29 => Self::PromiseFinally,
			30 => Self::PromiseWithResolvers,
			31 => Self::PromiseAll,
			32 => Self::PromiseRace,
			33 => Self::Object,
			34 => Self::Number,
			35 => Self::NumberIsFinite,
			36 => Self::NumberIsNaN,
			37 => Self::NumberIsInteger,
			38 => Self::NumberIsSafeInteger,
			39 => Self::PromiseTry,
			40 => Self::ObjectIs,
			41 => Self::PromiseAllSettled,
			42 => Self::PromiseAny,
			43 => Self::JsonParse,
			44 => Self::ObjectCreate,
			45 => Self::ObjectGetPrototypeOf,
			46 => Self::ObjectSetPrototypeOf,
			47 => Self::ReflectSetPrototypeOf,
			48 => Self::FunctionCall,
			49 => Self::ObjectHasOwn,
			50 => Self::ReflectHas,
			51 => Self::ObjectKeys,
			52 => Self::JsonStringify,
			53 => Self::ObjectGetOwnPropertyDescriptor,
			54 => Self::ReflectGetOwnPropertyDescriptor,
			55 => Self::ObjectDefineProperty,
			56 => Self::ReflectDefineProperty,
			57 => Self::ObjectPreventExtensions,
			58 => Self::ReflectPreventExtensions,
			59 => Self::ObjectIsExtensible,
			60 => Self::ReflectIsExtensible,
			61 => Self::HasOwnProperty,
			62 => Self::PropertyIsEnumerable,
			63 => Self::ReflectDeleteProperty,
			64 => Self::ObjectToString,
			65 => Self::ObjectValueOf,
			66 => Self::ObjectGetOwnPropertyNames,
			67 => Self::String,
			68 => Self::StringToString,
			69 => Self::StringValueOf,
			70 => Self::FunctionApply,
			71 => Self::ReflectApply,
			72 => Self::FunctionBind,
			73 => Self::BoundFunction,
			74 => Self::ReflectGetPrototypeOf,
			75 => Self::ObjectIsPrototypeOf,
			76 => Self::Hypot,
			77 => Self::ThrowTypeError,
			78 => Self::ArrayJoin,
			79 => Self::ObjectValues,
			80 => Self::ObjectEntries,
			81 => Self::Symbol,
			82 => Self::SymbolFor,
			83 => Self::SymbolKeyFor,
			84 => Self::SymbolToString,
			85 => Self::SymbolValueOf,
			86 => Self::SymbolDescription,
			87 => Self::ObjectGetOwnPropertySymbols,
			88 => Self::ReflectOwnKeys,
			89 => Self::SymbolToPrimitive,
			90 => Self::ArrayValues,
			91 => Self::ArrayKeys,
			92 => Self::ArrayEntries,
			93 => Self::StringIterator,
			94 => Self::ArrayIteratorNext,
			95 => Self::StringIteratorNext,
			96 => Self::IteratorIdentity,
			97 => Self::TypedArrayValues,
			98 => Self::ObjectDefineProperties,
			99 => Self::ObjectGetOwnPropertyDescriptors,
			100 => Self::ObjectAssign,
			101 => Self::ArrayToString,
			102 => Self::ArrayEvery,
			103 => Self::ArraySome,
			104 => Self::ArrayForEach,
			105 => Self::ArrayReduce,
			106 => Self::ArrayReduceRight,
			107 => Self::ArrayIncludes,
			108 => Self::ArrayIndexOf,
			109 => Self::ArrayLastIndexOf,
			110 => Self::ArrayFind,
			111 => Self::ArrayFindIndex,
			112 => Self::ArrayFindLast,
			113 => Self::ArrayFindLastIndex,
			114 => Self::StringAt,
			115 => Self::StringCharAt,
			116 => Self::StringCharCodeAt,
			117 => Self::StringCodePointAt,
			118 => Self::ArrayAt,
			119 => Self::ArrayMap,
			120 => Self::ArrayFilter,
			121 => Self::StringRaw,
			122 => Self::ObjectSeal,
			123 => Self::ObjectFreeze,
			124 => Self::ObjectIsSealed,
			125 => Self::ObjectIsFrozen,
			126 => Self::StringSlice,
			127 => Self::StringSubstring,
			128 => Self::StringConcat,
			129 => Self::StringRepeat,
			130 => Self::DataView,
			131 => Self::DataViewMethod,
			132 => Self::ArrayBufferIsView,
			133 => Self::ArrayBufferGetter,
			134 => Self::ArrayBufferResize,
			135 => Self::ArrayBufferTransfer,
			136 => Self::ArrayBufferTransferToFixed,
			137 => Self::ArrayBufferSlice,
			138 => Self::ArrayConcat,
			139 => Self::TypedArrayIntrinsic,
			140 => Self::Species,
			141 => Self::TypedArrayGetter,
			142 => Self::TypedArrayJoin,
			143 => Self::TypedArrayTraversal,
			144 => Self::TypedArrayKeys,
			145 => Self::TypedArrayEntries,
			146 => Self::TypedArraySet,
			147 => Self::TypedArrayFill,
			148 => Self::TypedArraySubarray,
			149 => Self::TypedArraySlice,
			150 => Self::TypedArrayCopyWithin,
			151 => Self::GeneratorNext,
			152 => Self::GeneratorReturn,
			153 => Self::GeneratorThrow,
			154 => Self::GeneratorFunction,
			155 => Self::AsyncFunction,
			156 => Self::AsyncGeneratorFunction,
			157 => Self::AsyncGeneratorNext,
			158 => Self::AsyncGeneratorReturn,
			159 => Self::AsyncGeneratorThrow,
			160 => Self::StringTrim,
			161 => Self::StringTrimStart,
			162 => Self::StringTrimEnd,
			163 => Self::StringStartsWith,
			164 => Self::StringEndsWith,
			165 => Self::StringIncludes,
			166 => Self::StringIndexOf,
			167 => Self::StringLastIndexOf,
			168 => Self::StringSplit,
			169 => Self::ArraySlice,
			170 => Self::Map,
			171 => Self::Set,
			172 => Self::CollectionMethod,
			173 => Self::CollectionNext,
			174 => Self::DateUtc,
			175 => Self::DateParse,
			176 => Self::DatePrimitive,
			177 => Self::DateSetter,
			178 => Self::DateToJson,
			179 => Self::NumberValueOf,
			180 => Self::NumberToString,
			181 => Self::NumberToLocaleString,
			182 => Self::NumberToFixed,
			183 => Self::NumberToExponential,
			184 => Self::NumberToPrecision,
			185 => Self::Iterator,
			186 => Self::IteratorFrom,
			187 => Self::IteratorWrapNext,
			188 => Self::IteratorWrapReturn,
			189 => Self::IteratorConstructorGetter,
			190 => Self::IteratorConstructorSetter,
			191 => Self::IteratorTagGetter,
			192 => Self::IteratorTagSetter,
			193 => Self::IteratorConsumer,
			194 => Self::IteratorCreateHelper,
			195 => Self::IteratorHelperNext,
			196 => Self::IteratorHelperReturn,
			197 => Self::ObjectGroupBy,
			198 => Self::MapGroupBy,
			199 => Self::SetOperation,
			200 => Self::ParseFloat,
			201 => Self::ParseInt,
			202 => Self::GlobalIsFinite,
			203 => Self::GlobalIsNaN,
			204 => Self::EncodeUri,
			205 => Self::EncodeUriComponent,
			206 => Self::DecodeUri,
			207 => Self::DecodeUriComponent,
			208 => Self::ObjectFromEntries,
			209 => Self::ArrayFrom,
			210 => Self::ArrayOf,
			211 => Self::ArrayFill,
			212 => Self::ArrayCopyWithin,
			213 => Self::BigInt,
			214 => Self::BigIntToLocaleString,
			215 => Self::BigIntToString,
			216 => Self::BigIntValueOf,
			217 => Self::BigIntAsIntN,
			218 => Self::BigIntAsUintN,
			219 => Self::ReflectConstruct,
			220 => Self::RegExp,
			221 => Self::RegExpExec,
			222 => Self::RegExpTest,
			223 => Self::RegExpFlag,
			224 => Self::RegExpFlags,
			225 => Self::RegExpSource,
			226 => Self::RegExpEscape,
			227 => Self::RegExpToString,
			228 => Self::StringFromCharCode,
			229 => Self::StringFromCodePoint,
			230 => Self::RegExpSearch,
			231 => Self::StringSearchRegExp,
			232 => Self::RegExpMatch,
			233 => Self::StringMatchRegExp,
			234 => Self::Boolean,
			235 => Self::BooleanToString,
			236 => Self::BooleanValueOf,
			237 => Self::ArrayReverse,
			238 => Self::ArrayToReversed,
			239 => Self::ArrayWith,
			240 => Self::ArrayToSpliced,
			241 => Self::ArraySplice,
			242 => Self::ArrayShift,
			243 => Self::ArrayUnshift,
			244 => Self::ArraySort,
			245 => Self::ArrayToSorted,
			246 => Self::TypedArraySort,
			247 => Self::TypedArrayToSorted,
			248 => Self::TypedArrayReorder,
			249 => Self::ArrayFlat,
			250 => Self::ArrayFlatMap,
			251 => Self::StringPadStart,
			252 => Self::StringPadEnd,
			253 => Self::StringIsWellFormed,
			254 => Self::StringToWellFormed,
			255 => Self::StringToLowerCase,
			256 => Self::StringToUpperCase,
			257 => Self::StringToLocaleLowerCase,
			258 => Self::StringToLocaleUpperCase,
			259 => Self::StringReplace,
			260 => Self::StringReplaceAll,
			261 => Self::RegExpReplace,
			262 => Self::RegExpSplit,
			263 => Self::RegExpMatchAll,
			264 => Self::RegExpIteratorNext,
			265 => Self::StringMatchAll,
			266 => Self::ErrorToString,
			267 => Self::PromiseCapabilityExecutor,
			268 => Self::PromiseElementResolve,
			269 => Self::PromiseElementReject,
			270 => Self::WeakMap,
			271 => Self::WeakSet,
			272 => Self::ReflectGet,
			273 => Self::ReflectSet,
			274 => Self::FunctionToString,
			275 => Self::PromiseFinallyFulfilled,
			276 => Self::PromiseFinallyRejected,
			277 => Self::PromiseFinallyValue,
			278 => Self::PromiseFinallyThrow,
			279 => Self::Proxy,
			280 => Self::ProxyRevocable,
			281 => Self::ProxyRevoke,
			282 => Self::TypedArrayOf,
			283 => Self::TypedArrayFrom,
			284 => Self::ArrayToLocaleString,
			285 => Self::ObjectToLocaleString,
			286 => Self::TypedArrayToLocaleString,
			287 => Self::FunctionHasInstance,
			288 => Self::StringNormalize,
			289 => Self::StringLocaleCompare,
			290 => Self::StringSubstr,
			_ => return None,
		})
	}

	pub(crate) fn from_operand(value: Record) -> Option<Self> {
		if value.data[0] != BUILTIN_FUNCTION {
			return None;
		}
		Self::decode(u16::from_le_bytes([
			value.data[BUILTIN_LOW],
			value.data[BUILTIN_HIGH],
		]))
	}

	pub(crate) fn uses_new_target(self) -> bool {
		matches!(
			self,
			Self::DataView
				| Self::Array
				| Self::ArrayBuffer
				| Self::TypedArray
				| Self::WeakRef
				| Self::FinalizationRegistry
				| Self::Map
				| Self::Set
				| Self::WeakMap
				| Self::WeakSet
				| Self::Date
				| Self::Number
				| Self::Boolean
				| Self::Iterator
				| Self::RegExp
				| Self::ErrorConstructor
				| Self::PromiseConstructor
				| Self::Proxy
		)
	}

	pub(crate) fn regexp(self) -> bool {
		matches!(
			self,
			Self::RegExp
				| Self::RegExpExec
				| Self::RegExpTest
				| Self::RegExpFlag
				| Self::RegExpFlags
				| Self::RegExpSource
				| Self::RegExpEscape
				| Self::RegExpToString
				| Self::RegExpSearch
				| Self::StringSearchRegExp
				| Self::RegExpMatch
				| Self::StringMatchRegExp
		)
	}

	pub(crate) fn object_receiver(self) -> bool {
		if self.array_traversal()
			|| self.string_index()
			|| self.string_assembly()
			|| self.string_search()
			|| matches!(self, Self::StringNormalize | Self::StringLocaleCompare)
		{
			return true;
		}
		matches!(
			self,
			Self::FunctionHasInstance
				| Self::HasOwnProperty
				| Self::PropertyIsEnumerable
				| Self::ObjectToString
				| Self::FunctionToString
				| Self::ObjectValueOf
				| Self::ObjectIsPrototypeOf
				| Self::PromiseThen
				| Self::PromiseCatch
				| Self::PromiseFinally
				| Self::PromiseResolve
				| Self::PromiseReject
				| Self::PromiseWithResolvers
				| Self::PromiseTry
				| Self::PromiseAll
				| Self::PromiseAllSettled
				| Self::PromiseAny
				| Self::PromiseRace
				| Self::ArrayJoin
				| Self::ArrayToString
				| Self::ArrayToLocaleString
				| Self::ObjectToLocaleString
				| Self::SymbolToString
				| Self::SymbolValueOf
				| Self::SymbolDescription
				| Self::SymbolToPrimitive
				| Self::StringToString
				| Self::StringValueOf
				| Self::StringSplit
				| Self::CollectionMethod
				| Self::SetOperation
				| Self::CollectionNext
				| Self::DateMethod
				| Self::DatePrimitive
				| Self::DateSetter
				| Self::DateToJson
				| Self::RegExpExec
				| Self::RegExpTest
				| Self::RegExpFlag
				| Self::RegExpFlags
				| Self::RegExpSource
				| Self::RegExpToString
				| Self::RegExpSearch
				| Self::StringSearchRegExp
				| Self::RegExpMatch
				| Self::StringMatchRegExp
				| Self::RegExpReplace
				| Self::RegExpSplit
				| Self::RegExpMatchAll
				| Self::RegExpIteratorNext
				| Self::StringMatchAll
				| Self::ErrorToString
				| Self::NumberValueOf
				| Self::BooleanToString
				| Self::BooleanValueOf
				| Self::NumberToString
				| Self::NumberToLocaleString
				| Self::NumberToFixed
				| Self::NumberToExponential
				| Self::NumberToPrecision
				| Self::BigIntValueOf
				| Self::BigIntToString
				| Self::BigIntToLocaleString
				| Self::ArrayValues
				| Self::ArrayKeys
				| Self::ArrayEntries
				| Self::ArrayPop
				| Self::StringIterator
				| Self::ArrayIteratorNext
				| Self::StringIteratorNext
				| Self::IteratorIdentity
				| Self::IteratorWrapNext
				| Self::IteratorWrapReturn
				| Self::IteratorConstructorSetter
				| Self::IteratorTagSetter
				| Self::IteratorConsumer
				| Self::IteratorCreateHelper
				| Self::IteratorHelperNext
				| Self::IteratorHelperReturn
				| Self::TypedArrayValues
				| Self::DataViewMethod
				| Self::ArrayBufferGetter
				| Self::ArrayBufferResize
				| Self::ArrayBufferTransfer
				| Self::ArrayBufferTransferToFixed
				| Self::ArrayBufferSlice
				| Self::ArrayConcat
				| Self::ArrayFrom
				| Self::ArrayOf
				| Self::ArrayFill
				| Self::ArrayCopyWithin
				| Self::ArrayReverse
				| Self::ArrayToReversed
				| Self::ArrayWith
				| Self::ArrayToSpliced
				| Self::ArraySplice
				| Self::ArrayShift
				| Self::ArrayUnshift
				| Self::ArraySort
				| Self::ArrayToSorted
				| Self::TypedArraySort
				| Self::TypedArrayToSorted
				| Self::TypedArrayReorder
				| Self::ArrayFlat
				| Self::ArrayFlatMap
				| Self::StringIsWellFormed
				| Self::StringToWellFormed
				| Self::StringToLowerCase
				| Self::StringToUpperCase
				| Self::StringToLocaleLowerCase
				| Self::StringToLocaleUpperCase
				| Self::StringReplace
				| Self::StringReplaceAll
				| Self::Species
				| Self::TypedArrayGetter
				| Self::TypedArrayJoin
				| Self::TypedArrayToLocaleString
				| Self::TypedArrayTraversal
				| Self::TypedArrayKeys
				| Self::TypedArrayEntries
				| Self::TypedArraySet
				| Self::TypedArrayFill
				| Self::TypedArraySubarray
				| Self::TypedArraySlice
				| Self::TypedArrayCopyWithin
				| Self::TypedArrayOf
				| Self::TypedArrayFrom
				| Self::GeneratorNext
				| Self::GeneratorReturn
				| Self::GeneratorThrow
				| Self::AsyncGeneratorNext
				| Self::AsyncGeneratorReturn
				| Self::AsyncGeneratorThrow
		)
	}

	pub(crate) fn string_index(self) -> bool {
		matches!(
			self,
			Self::StringAt
				| Self::StringCharAt
				| Self::StringCharCodeAt
				| Self::StringCodePointAt
				| Self::StringSlice
				| Self::StringSubstring
				| Self::StringSubstr
				| Self::StringTrim
				| Self::StringTrimStart
				| Self::StringTrimEnd
		)
	}

	pub(crate) fn string_assembly(self) -> bool {
		matches!(
			self,
			Self::StringConcat
				| Self::StringRepeat
				| Self::StringPadStart
				| Self::StringPadEnd
		)
	}

	pub(crate) fn string_search(self) -> bool {
		matches!(
			self,
			Self::StringStartsWith
				| Self::StringEndsWith
				| Self::StringIncludes
				| Self::StringIndexOf
				| Self::StringLastIndexOf
		)
	}

	pub(crate) fn array_traversal(self) -> bool {
		matches!(
			self,
			Self::ArrayEvery
				| Self::ArraySome
				| Self::ArrayForEach
				| Self::ArrayReduce
				| Self::ArrayReduceRight
				| Self::ArrayIncludes
				| Self::ArrayIndexOf
				| Self::ArrayLastIndexOf
				| Self::ArrayFind
				| Self::ArrayFindIndex
				| Self::ArrayFindLast
				| Self::ArrayFindLastIndex
				| Self::ArrayAt
				| Self::ArraySlice
				| Self::ArrayMap
				| Self::ArrayFilter
		)
	}

	pub(crate) fn math_aggregate(self) -> Option<math::Aggregate> {
		Some(match self {
			Self::Max => math::Aggregate::Max,
			Self::Min => math::Aggregate::Min,
			Self::Hypot => math::Aggregate::Hypot,
			_ => return None,
		})
	}

	pub(crate) fn signature(self, method: u8) -> Option<(&'static str, f64)> {
		Some(match self {
			Self::MathNumeric => {
				let (name, operation) = math::method(method)?;
				let length = if matches!(operation, math::Operation::Unary(_)) {
					1.0
				} else {
					2.0
				};
				(name, length)
			}
			Self::Max => ("max", 2.0),
			Self::Min => ("min", 2.0),
			Self::Hypot => ("hypot", 2.0),
			Self::Random => ("random", 0.0),
			Self::WeakRef => ("WeakRef", 1.0),
			Self::WeakDeref => ("deref", 0.0),
			Self::FinalizationRegistry => ("FinalizationRegistry", 1.0),
			Self::Register => ("register", 2.0),
			Self::Unregister => ("unregister", 1.0),
			Self::ArrayJoin | Self::TypedArrayJoin => ("join", 1.0),
			Self::ArrayToString => ("toString", 0.0),
			Self::ArrayToLocaleString
			| Self::TypedArrayToLocaleString
			| Self::ObjectToLocaleString => ("toLocaleString", 0.0),
			Self::ArrayEvery => ("every", 1.0),
			Self::ArraySome => ("some", 1.0),
			Self::ArrayForEach => ("forEach", 1.0),
			Self::ArrayReduce => ("reduce", 1.0),
			Self::ArrayReduceRight => ("reduceRight", 1.0),
			Self::ArrayIncludes => ("includes", 1.0),
			Self::ArrayIndexOf => ("indexOf", 1.0),
			Self::ArrayLastIndexOf => ("lastIndexOf", 1.0),
			Self::ArrayFind => ("find", 1.0),
			Self::ArrayFindIndex => ("findIndex", 1.0),
			Self::ArrayFindLast => ("findLast", 1.0),
			Self::ArrayFindLastIndex => ("findLastIndex", 1.0),
			Self::ArrayAt => ("at", 1.0),
			Self::ArraySlice => ("slice", 2.0),
			Self::ArrayPush => ("push", 1.0),
			Self::ArrayPop => ("pop", 0.0),
			Self::Object => ("Object", 1.0),
			Self::Array => ("Array", 1.0),
			Self::String => ("String", 1.0),
			Self::Map => ("Map", 0.0),
			Self::Set => ("Set", 0.0),
			Self::WeakMap => ("WeakMap", 0.0),
			Self::WeakSet => ("WeakSet", 0.0),
			Self::CollectionMethod => {
				crate::collection::Method::decode(method)?.signature()
			}
			Self::SetOperation => {
				crate::collection::set_operation::signature(method)?
			}
			Self::Date => ("Date", 7.0),
			Self::Now => ("now", 0.0),
			Self::DateMethod => crate::date::signature(method)?,
			Self::DatePrimitive => ("[Symbol.toPrimitive]", 1.0),
			Self::DateSetter => crate::date::setter::signature(method)?,
			Self::DateToJson => ("toJSON", 1.0),
			Self::Number => ("Number", 1.0),
			Self::Boolean => ("Boolean", 1.0),
			Self::BooleanToString => ("toString", 0.0),
			Self::BooleanValueOf => ("valueOf", 0.0),
			Self::BigInt => ("BigInt", 1.0),
			Self::BigIntToLocaleString => ("toLocaleString", 0.0),
			Self::BigIntToString => ("toString", 1.0),
			Self::BigIntValueOf => ("valueOf", 0.0),
			Self::BigIntAsIntN => ("asIntN", 2.0),
			Self::BigIntAsUintN => ("asUintN", 2.0),
			Self::ReflectConstruct => ("construct", 2.0),
			Self::ReflectApply => ("apply", 3.0),
			Self::ReflectDefineProperty => ("defineProperty", 3.0),
			Self::ReflectDeleteProperty => ("deleteProperty", 2.0),
			Self::ReflectGet => ("get", 2.0),
			Self::ReflectSet => ("set", 3.0),
			Self::ReflectGetOwnPropertyDescriptor => {
				("getOwnPropertyDescriptor", 2.0)
			}
			Self::ReflectGetPrototypeOf => ("getPrototypeOf", 1.0),
			Self::ReflectHas => ("has", 2.0),
			Self::ReflectIsExtensible => ("isExtensible", 1.0),
			Self::ReflectPreventExtensions => ("preventExtensions", 1.0),
			Self::ReflectSetPrototypeOf => ("setPrototypeOf", 2.0),
			Self::JsonParse => ("parse", 2.0),
			Self::JsonStringify => ("stringify", 3.0),
			Self::RegExp => ("RegExp", 2.0),
			Self::RegExpExec => ("exec", 1.0),
			Self::RegExpTest => ("test", 1.0),
			Self::RegExpFlag => (crate::regexp::flag_name(method)?, 0.0),
			Self::RegExpFlags => ("get flags", 0.0),
			Self::RegExpSource => ("get source", 0.0),
			Self::RegExpEscape => ("escape", 1.0),
			Self::RegExpToString => ("toString", 0.0),
			Self::StringFromCharCode => ("fromCharCode", 1.0),
			Self::StringFromCodePoint => ("fromCodePoint", 1.0),
			Self::RegExpSearch => ("[Symbol.search]", 1.0),
			Self::StringSearchRegExp => ("search", 1.0),
			Self::RegExpMatch => ("[Symbol.match]", 1.0),
			Self::StringMatchRegExp => ("match", 1.0),
			Self::NumberValueOf => ("valueOf", 0.0),
			Self::NumberToString => ("toString", 1.0),
			Self::NumberToLocaleString => ("toLocaleString", 0.0),
			Self::NumberToFixed => ("toFixed", 1.0),
			Self::NumberToExponential => ("toExponential", 1.0),
			Self::NumberToPrecision => ("toPrecision", 1.0),
			Self::Eval => ("eval", 1.0),
			Self::Iterator => ("Iterator", 0.0),
			Self::IteratorFrom => ("from", 1.0),
			Self::IteratorWrapNext => ("next", 0.0),
			Self::IteratorWrapReturn => ("return", 0.0),
			Self::IteratorConstructorGetter => ("get constructor", 0.0),
			Self::IteratorConstructorSetter => ("set constructor", 1.0),
			Self::IteratorTagGetter => ("get [Symbol.toStringTag]", 0.0),
			Self::IteratorTagSetter => ("set [Symbol.toStringTag]", 1.0),
			Self::IteratorConsumer => {
				crate::iterator_consumer::signature(method)?
			}
			Self::IteratorCreateHelper => {
				crate::iterator_helper::signature(method)?
			}
			Self::IteratorHelperNext => ("next", 0.0),
			Self::IteratorHelperReturn => ("return", 0.0),
			Self::NumberIsFinite => ("isFinite", 1.0),
			Self::GlobalIsFinite => ("isFinite", 1.0),
			Self::NumberIsInteger => ("isInteger", 1.0),
			Self::NumberIsNaN => ("isNaN", 1.0),
			Self::GlobalIsNaN => ("isNaN", 1.0),
			Self::ParseFloat => ("parseFloat", 1.0),
			Self::ParseInt => ("parseInt", 2.0),
			Self::EncodeUri => ("encodeURI", 1.0),
			Self::EncodeUriComponent => ("encodeURIComponent", 1.0),
			Self::DecodeUri => ("decodeURI", 1.0),
			Self::DecodeUriComponent => ("decodeURIComponent", 1.0),
			Self::NumberIsSafeInteger => ("isSafeInteger", 1.0),
			Self::DateUtc => ("UTC", 7.0),
			Self::DateParse => ("parse", 1.0),
			Self::CollectionNext => {
				crate::collection::Flavor::decode(method)
					.filter(|flavor| !flavor.weak())?;
				("next", 0.0)
			}
			Self::ArrayMap => ("map", 1.0),
			Self::ArrayFilter => ("filter", 1.0),
			Self::PromiseThen => ("then", 2.0),
			Self::PromiseCatch => ("catch", 1.0),
			Self::PromiseFinally => ("finally", 1.0),
			Self::PromiseAll => ("all", 1.0),
			Self::PromiseAllSettled => ("allSettled", 1.0),
			Self::PromiseAny => ("any", 1.0),
			Self::PromiseRace => ("race", 1.0),
			Self::PromiseReject => ("reject", 1.0),
			Self::PromiseResolve => ("resolve", 1.0),
			Self::PromiseTry => ("try", 1.0),
			Self::PromiseWithResolvers => ("withResolvers", 0.0),
			Self::PromiseCapabilityExecutor => ("", 2.0),
			Self::PromiseFinallyFulfilled | Self::PromiseFinallyRejected => {
				("", 1.0)
			}
			Self::PromiseFinallyValue | Self::PromiseFinallyThrow => ("", 0.0),
			Self::Proxy => ("Proxy", 2.0),
			Self::ProxyRevocable => ("revocable", 2.0),
			Self::ProxyRevoke => ("", 0.0),
			Self::FunctionHasInstance => ("[Symbol.hasInstance]", 1.0),
			Self::PromiseElementResolve
			| Self::PromiseElementReject
			| Self::PromiseResolveFunction
			| Self::PromiseRejectFunction => ("", 1.0),
			Self::ObjectKeys => ("keys", 1.0),
			Self::ObjectValues => ("values", 1.0),
			Self::ObjectEntries => ("entries", 1.0),
			Self::ObjectDefineProperty => ("defineProperty", 3.0),
			Self::ObjectDefineProperties => ("defineProperties", 2.0),
			Self::ObjectGetOwnPropertyNames => ("getOwnPropertyNames", 1.0),
			Self::ObjectGetOwnPropertyDescriptor => {
				("getOwnPropertyDescriptor", 2.0)
			}
			Self::ObjectGetPrototypeOf => ("getPrototypeOf", 1.0),
			Self::ObjectSetPrototypeOf => ("setPrototypeOf", 2.0),
			Self::ObjectHasOwn => ("hasOwn", 2.0),
			Self::ObjectIs => ("is", 2.0),
			Self::ObjectPreventExtensions => ("preventExtensions", 1.0),
			Self::ObjectIsExtensible => ("isExtensible", 1.0),
			Self::ObjectGetOwnPropertyDescriptors => {
				("getOwnPropertyDescriptors", 1.0)
			}
			Self::ObjectCreate => ("create", 2.0),
			Self::ObjectAssign => ("assign", 2.0),
			Self::ObjectFromEntries => ("fromEntries", 1.0),
			Self::ObjectGroupBy | Self::MapGroupBy => ("groupBy", 2.0),
			Self::ObjectSeal => ("seal", 1.0),
			Self::ObjectFreeze => ("freeze", 1.0),
			Self::ObjectIsSealed => ("isSealed", 1.0),
			Self::ObjectIsFrozen => ("isFrozen", 1.0),
			Self::ObjectToString | Self::FunctionToString => ("toString", 0.0),
			Self::FunctionCall => ("call", 1.0),
			Self::FunctionApply => ("apply", 2.0),
			Self::FunctionBind => ("bind", 1.0),
			Self::ObjectValueOf => ("valueOf", 0.0),
			Self::HasOwnProperty => ("hasOwnProperty", 1.0),
			Self::ObjectIsPrototypeOf => ("isPrototypeOf", 1.0),
			Self::PropertyIsEnumerable => ("propertyIsEnumerable", 1.0),
			Self::ObjectGetOwnPropertySymbols => ("getOwnPropertySymbols", 1.0),
			Self::ReflectOwnKeys => ("ownKeys", 1.0),
			Self::Symbol => ("Symbol", 0.0),
			Self::SymbolFor => ("for", 1.0),
			Self::SymbolKeyFor => ("keyFor", 1.0),
			Self::SymbolToString => ("toString", 0.0),
			Self::SymbolValueOf => ("valueOf", 0.0),
			Self::SymbolDescription => ("get description", 0.0),
			Self::SymbolToPrimitive => ("[Symbol.toPrimitive]", 1.0),
			Self::ArrayValues | Self::TypedArrayValues => ("values", 0.0),
			Self::ArrayKeys | Self::TypedArrayKeys => ("keys", 0.0),
			Self::ArrayEntries | Self::TypedArrayEntries => ("entries", 0.0),
			Self::TypedArraySet => ("set", 1.0),
			Self::TypedArrayFill => ("fill", 1.0),
			Self::TypedArraySubarray => ("subarray", 2.0),
			Self::TypedArraySlice => ("slice", 2.0),
			Self::TypedArrayCopyWithin => ("copyWithin", 2.0),
			Self::GeneratorNext | Self::AsyncGeneratorNext => ("next", 1.0),
			Self::GeneratorReturn | Self::AsyncGeneratorReturn => {
				("return", 1.0)
			}
			Self::GeneratorThrow | Self::AsyncGeneratorThrow => ("throw", 1.0),
			Self::StringIterator | Self::IteratorIdentity => {
				("[Symbol.iterator]", 0.0)
			}
			Self::ArrayIteratorNext | Self::StringIteratorNext => ("next", 0.0),
			Self::StringAt => ("at", 1.0),
			Self::StringCharAt => ("charAt", 1.0),
			Self::StringCharCodeAt => ("charCodeAt", 1.0),
			Self::StringCodePointAt => ("codePointAt", 1.0),
			Self::StringSlice => ("slice", 2.0),
			Self::StringSubstring => ("substring", 2.0),
			Self::StringSubstr => ("substr", 2.0),
			Self::StringConcat => ("concat", 1.0),
			Self::StringRepeat => ("repeat", 1.0),
			Self::StringPadStart => ("padStart", 1.0),
			Self::StringPadEnd => ("padEnd", 1.0),
			Self::StringIsWellFormed => ("isWellFormed", 0.0),
			Self::StringToWellFormed => ("toWellFormed", 0.0),
			Self::StringToLowerCase => ("toLowerCase", 0.0),
			Self::StringToUpperCase => ("toUpperCase", 0.0),
			Self::StringToLocaleLowerCase => ("toLocaleLowerCase", 0.0),
			Self::StringToLocaleUpperCase => ("toLocaleUpperCase", 0.0),
			Self::StringReplace => ("replace", 2.0),
			Self::StringReplaceAll => ("replaceAll", 2.0),
			Self::RegExpReplace => ("[Symbol.replace]", 2.0),
			Self::RegExpSplit => ("[Symbol.split]", 2.0),
			Self::RegExpMatchAll => ("[Symbol.matchAll]", 1.0),
			Self::RegExpIteratorNext => ("next", 0.0),
			Self::StringMatchAll => ("matchAll", 1.0),
			Self::ErrorToString => ("toString", 0.0),
			Self::StringTrim => ("trim", 0.0),
			Self::StringTrimStart => ("trimStart", 0.0),
			Self::StringTrimEnd => ("trimEnd", 0.0),
			Self::StringStartsWith => ("startsWith", 1.0),
			Self::StringEndsWith => ("endsWith", 1.0),
			Self::StringIncludes => ("includes", 1.0),
			Self::StringIndexOf => ("indexOf", 1.0),
			Self::StringLastIndexOf => ("lastIndexOf", 1.0),
			Self::StringNormalize => ("normalize", 0.0),
			Self::StringLocaleCompare => ("localeCompare", 1.0),
			Self::StringSplit => ("split", 2.0),
			Self::DataView => ("DataView", 1.0),
			Self::DataViewMethod => return crate::data_view::signature(method),
			Self::TypedArray => {
				(crate::buffer::Element::decode(method)?.name(), 3.0)
			}
			Self::ArrayBuffer => ("ArrayBuffer", 1.0),
			Self::ArrayBufferIsView => ("isView", 1.0),
			Self::ArrayBufferResize => ("resize", 1.0),
			Self::ArrayBufferTransfer => ("transfer", 0.0),
			Self::ArrayBufferTransferToFixed => ("transferToFixedLength", 0.0),
			Self::ArrayBufferSlice => ("slice", 2.0),
			Self::ArrayConcat => ("concat", 1.0),
			Self::IsArray => ("isArray", 1.0),
			Self::ArrayFrom => ("from", 1.0),
			Self::ArrayOf => ("of", 0.0),
			Self::TypedArrayOf => ("of", 0.0),
			Self::TypedArrayFrom => ("from", 1.0),
			Self::ArrayFill => ("fill", 1.0),
			Self::ArrayReverse => ("reverse", 0.0),
			Self::ArrayToReversed => ("toReversed", 0.0),
			Self::ArrayWith => ("with", 2.0),
			Self::ArrayToSpliced => ("toSpliced", 2.0),
			Self::ArraySplice => ("splice", 2.0),
			Self::ArrayShift => ("shift", 0.0),
			Self::ArrayUnshift => ("unshift", 1.0),
			Self::ArraySort | Self::TypedArraySort => ("sort", 1.0),
			Self::ArrayToSorted | Self::TypedArrayToSorted => ("toSorted", 1.0),
			Self::ArrayFlat => ("flat", 0.0),
			Self::ArrayFlatMap => ("flatMap", 1.0),
			Self::ArrayCopyWithin => ("copyWithin", 2.0),
			Self::TypedArrayIntrinsic => ("TypedArray", 0.0),
			Self::Species => ("get [Symbol.species]", 0.0),
			Self::TypedArrayGetter => {
				(crate::typed_array::getter_name(method)?, 0.0)
			}
			Self::TypedArrayTraversal => {
				return crate::typed_array::traversal(method)?.signature(0);
			}
			Self::TypedArrayReorder => {
				return crate::typed_array::reorder(method)?.signature(0);
			}
			Self::ArrayBufferGetter => {
				(crate::buffer::ACCESSORS.get(method as usize)?.1, 0.0)
			}
			Self::StringRaw => ("raw", 1.0),
			_ => return None,
		})
	}
}

pub(crate) fn read_name(
	heap: &Heap<'_>,
	instruction: Record,
) -> ([u8; 32], usize) {
	let mut word = [0; 32];
	let length = instruction.word(16) as usize;
	if length > word.len() {
		return (word, 0);
	}
	let mut chunk = instruction.edges[1];
	let mut offset = instruction.data[1];
	for letter in &mut word[..length] {
		(*letter, chunk, offset) = syntax::read_source(heap, chunk, offset);
	}
	(word, length)
}

pub(crate) fn global(heap: &Heap<'_>, instruction: Record) -> Option<Record> {
	let (name, length) = read_name(heap, instruction);
	global_name(&name[..length])
}

pub(crate) fn global_name(name: &[u8]) -> Option<Record> {
	use crate::builtin_namespace::Namespace;
	let mut operand = Record::new(crate::heap::Kind::Operand);
	match name {
		b"Math" => {
			operand.data[0] = NAMESPACE;
			operand.data[1] = Namespace::Math as u8;
		}
		b"Date" => return Some(callable_value(Builtin::Date)),
		b"Iterator" => return Some(callable_value(Builtin::Iterator)),
		b"Promise" => return Some(promise_constructor()),
		b"Proxy" => return Some(callable_value(Builtin::Proxy)),
		b"JSON" => {
			operand.data[0] = NAMESPACE;
			operand.data[1] = Namespace::Json as u8;
		}
		b"Reflect" => {
			operand.data[0] = NAMESPACE;
			operand.data[1] = Namespace::Reflect as u8;
		}
		b"eval" => {
			operand = callable_value(Builtin::Eval);
			operand.data[2] = 1;
		}
		b"Function" => operand = callable_value(Builtin::Function),
		b"WeakRef" => operand = callable_value(Builtin::WeakRef),
		b"FinalizationRegistry" => {
			operand = callable_value(Builtin::FinalizationRegistry)
		}
		b"Array" => operand = callable_value(Builtin::Array),
		b"Object" => operand = callable_value(Builtin::Object),
		b"Number" => operand = callable_value(Builtin::Number),
		b"String" => return Some(callable_value(Builtin::String)),
		b"Boolean" => return Some(callable_value(Builtin::Boolean)),
		b"BigInt" => return Some(callable_value(Builtin::BigInt)),
		b"RegExp" => return Some(callable_value(Builtin::RegExp)),
		b"Map" => return Some(callable_value(Builtin::Map)),
		b"Set" => return Some(callable_value(Builtin::Set)),
		b"WeakMap" => return Some(callable_value(Builtin::WeakMap)),
		b"WeakSet" => return Some(callable_value(Builtin::WeakSet)),
		b"DataView" => return Some(callable_value(Builtin::DataView)),
		b"Symbol" => return Some(callable_value(Builtin::Symbol)),
		b"parseFloat" => return Some(callable_value(Builtin::ParseFloat)),
		b"parseInt" => return Some(callable_value(Builtin::ParseInt)),
		b"isFinite" => return Some(callable_value(Builtin::GlobalIsFinite)),
		b"isNaN" => return Some(callable_value(Builtin::GlobalIsNaN)),
		b"encodeURI" => return Some(callable_value(Builtin::EncodeUri)),
		b"encodeURIComponent" => {
			return Some(callable_value(Builtin::EncodeUriComponent));
		}
		b"decodeURI" => return Some(callable_value(Builtin::DecodeUri)),
		b"decodeURIComponent" => {
			return Some(callable_value(Builtin::DecodeUriComponent));
		}
		b"undefined" => Value::Undefined.encode(&mut operand),
		b"Infinity" => Value::Number(f64::INFINITY).encode(&mut operand),
		b"NaN" => Value::Number(f64::NAN).encode(&mut operand),
		b"ArrayBuffer" => operand = callable_value(Builtin::ArrayBuffer),
		name => {
			if let Some(error) = error::Class::lookup(name) {
				return Some(error.constructor());
			}
			let element = crate::buffer::Element::lookup(name)?;
			operand = callable_value(Builtin::TypedArray);
			operand.data[3] = element as u8;
		}
	}
	Some(operand)
}

pub(crate) fn callable_value(builtin: Builtin) -> Record {
	let mut operand = Record::new(crate::heap::Kind::Operand);
	operand.data[0] = BUILTIN_FUNCTION;
	let [low, high] = (builtin as u16).to_le_bytes();
	operand.data[BUILTIN_LOW] = low;
	operand.data[BUILTIN_HIGH] = high;
	operand
}

pub(crate) fn method_metadata(
	heap: &Heap<'_>,
	builtin: Builtin,
	variant: u8,
) -> Option<(&'static str, f64)> {
	if matches!(builtin, Builtin::Symbol | Builtin::BoundFunction)
		|| builtin.closure_context().is_some()
		|| constructable(heap, callable_value(builtin))
	{
		return None;
	}
	builtin.signature(variant)
}

pub(crate) fn materialize(
	heap: &mut Heap<'_>,
	value: Record,
) -> Result<Record, MemoryError> {
	materialize_value(heap, value, false)
}

pub(crate) fn materialize_object(
	heap: &mut Heap<'_>,
	value: Record,
) -> Result<Record, MemoryError> {
	materialize_value(heap, value, true)
}

fn materialize_value(
	heap: &mut Heap<'_>,
	value: Record,
	full: bool,
) -> Result<Record, MemoryError> {
	if value.data[0] == NAMESPACE {
		let namespace =
			crate::builtin_namespace::Namespace::decode(value.data[1]).unwrap();
		let mut object = namespace.materialize(heap)?;
		object.edges[0] = value.edges[0];
		return Ok(object);
	}
	if value.data[0] != BUILTIN_FUNCTION || value.edges[1] != Id::NONE {
		return Ok(value);
	}
	let id = match Builtin::from_operand(value) {
		Some(Builtin::TypedArray) => {
			let element =
				crate::buffer::Element::decode(value.data[3]).unwrap();
			crate::typed_array::constructor(heap, Some(element))?
		}
		Some(Builtin::TypedArrayIntrinsic) if full => {
			crate::typed_array::constructor(heap, None)?
		}
		Some(Builtin::ArrayBuffer) => object::array_buffer_constructor(heap)?,
		Some(Builtin::WeakRef) => crate::weak::constructor(heap)?,
		Some(Builtin::FinalizationRegistry) => {
			crate::finalizer::constructor(heap)?
		}
		Some(Builtin::Proxy) => crate::proxy::constructor(heap)?,
		Some(Builtin::Date) => crate::date::constructor(heap)?,
		Some(Builtin::Array) => object::array_constructor(heap)?,
		Some(Builtin::Object) if full => object::object_constructor(heap)?,
		Some(Builtin::String) if full => object::string_constructor(heap)?,
		Some(Builtin::Symbol) if full => crate::symbol::constructor(heap)?,
		Some(Builtin::DataView) if full => object::data_view_constructor(heap)?,
		Some(Builtin::Iterator) => {
			crate::iterator_constructor::constructor(heap)?
		}
		Some(Builtin::Number) => crate::number::constructor(heap)?,
		Some(Builtin::Boolean) => crate::boolean::constructor(heap)?,
		Some(Builtin::BigInt) => crate::bigint::constructor(heap)?,
		Some(Builtin::RegExp) => crate::regexp::constructor(heap)?,
		Some(Builtin::PromiseConstructor) => object::promise_constructor(heap)?,
		Some(Builtin::ErrorConstructor) => error::constructor(
			heap,
			error::Class::decode(value.data[3]).unwrap(),
		)?,
		Some(
			builtin @ (Builtin::Map
			| Builtin::Set
			| Builtin::WeakMap
			| Builtin::WeakSet),
		) => crate::collection::constructor(
			heap,
			crate::collection::Flavor::from_builtin(builtin).unwrap(),
		)?,
		Some(Builtin::Function) => object::function_constructor(heap)?,
		Some(Builtin::GeneratorFunction) => {
			crate::generator::constructor(heap)?
		}
		Some(Builtin::AsyncFunction) => {
			object::async_function_constructor(heap)?
		}
		Some(Builtin::AsyncGeneratorFunction) => {
			crate::async_generator::constructor(heap)?
		}
		Some(builtin) => {
			let existing = object::find_builtin(heap, builtin, value.data[3]);
			if existing != Id::NONE {
				existing
			} else if full
				&& let Some((name, length)) =
					method_metadata(heap, builtin, value.data[3])
			{
				object::builtin_method(
					heap,
					builtin,
					value.data[3],
					name,
					length,
				)?
			} else {
				Id::NONE
			}
		}
		None => return Ok(value),
	};
	if id == Id::NONE {
		return Ok(value);
	}
	let mut result = object::from_id(heap, id).unwrap();
	result.data[2] = value.data[2];
	result.edges[0] = value.edges[0];
	result.edges[SCRIPT_RECEIVER] = value.edges[SCRIPT_RECEIVER];
	Ok(result)
}

pub(crate) fn materialize_method_owner(
	heap: &mut Heap<'_>,
	mut value: Record,
) -> Result<Record, MemoryError> {
	if value.kind == crate::heap::Kind::Operand
		&& let Some(builtin) = Builtin::from_operand(value)
	{
		if builtin.closure_context().is_some() {
			object::materialize_builtin_closure(heap, value.edges[1])?;
		} else if value.edges[1] == Id::NONE && builtin == Builtin::Object {
			let id = object::find_builtin(heap, builtin, 0);
			if id != Id::NONE {
				value.edges[1] = id;
			}
		} else if value.edges[1] == Id::NONE
			&& let Some((name, length)) =
				method_metadata(heap, builtin, value.data[3])
		{
			value.edges[1] = object::builtin_method(
				heap,
				builtin,
				value.data[3],
				name,
				length,
			)?;
		}
	}
	Ok(value)
}

pub(crate) fn property(
	heap: &mut Heap<'_>,
	owner: Record,
	instruction: Record,
) -> Result<Option<Record>, MemoryError> {
	let (name, length) = read_name(heap, instruction);
	let name = &name[..length];

	if callable(owner) {
		let method = match name {
			b"call" => Some(Builtin::FunctionCall),
			b"apply" => Some(Builtin::FunctionApply),
			b"bind" => Some(Builtin::FunctionBind),
			_ => None,
		};
		if let Some(method) = method {
			return Ok(Some(call_reference(heap, owner, method)?));
		}
	}
	if let Some(builtin) = Builtin::from_operand(owner) {
		if let Some((method, length)) = builtin.signature(owner.data[3]) {
			if name == b"name" {
				return Ok(Some(text::operand(text::ascii(heap, method)?)));
			}
			if name == b"length" {
				return Ok(Some(number_operand(length)));
			}
		}
		if builtin == Builtin::Object && name == b"prototype" {
			return Ok(Some(object::ordinary(object::object_prototype(heap)?)));
		}
		if builtin == Builtin::String && name == b"prototype" {
			return Ok(Some(object::ordinary(object::string_prototype(heap)?)));
		}
		if builtin == Builtin::DataView && name == b"prototype" {
			return Ok(Some(object::ordinary(object::data_view_prototype(
				heap,
			)?)));
		}
		if builtin == Builtin::TypedArray && name == b"BYTES_PER_ELEMENT" {
			let element =
				crate::buffer::Element::decode(owner.data[3]).unwrap();
			return Ok(Some(number_operand(f64::from(element.bytes()))));
		}
		if builtin == Builtin::ArrayBuffer {
			match name {
				b"isView" => {
					return Ok(Some(callable_value(
						Builtin::ArrayBufferIsView,
					)));
				}
				b"prototype" => {
					return Ok(Some(object::ordinary(
						object::array_buffer_prototype(heap)?,
					)));
				}
				_ => {}
			}
		}
		if builtin == Builtin::WeakRef && name == b"prototype" {
			return Ok(Some(object::ordinary(crate::weak::prototype(heap)?)));
		}
		if builtin == Builtin::FinalizationRegistry && name == b"prototype" {
			return Ok(Some(object::ordinary(crate::finalizer::prototype(
				heap,
			)?)));
		}
		if builtin == Builtin::Symbol {
			if name == b"prototype" {
				return Ok(Some(object::ordinary(crate::symbol::prototype(
					heap,
				)?)));
			}
			if let Some(index) = crate::symbol::well_known_index(name) {
				let id = crate::symbol::well_known(heap, index)?;
				return Ok(Some(crate::symbol::operand(id)));
			}
		}
		if builtin == Builtin::Function && name == b"prototype" {
			let id = object::function_prototype_intrinsic(heap)?;
			return Ok(object::from_id(heap, id));
		}
		if builtin == Builtin::Array && name == b"prototype" {
			let id = object::array_prototype(heap)?;
			return Ok(object::from_id(heap, id));
		}
	}
	Ok(property_method(heap, owner, instruction).map(callable_value))
}

pub(crate) fn promise_constructor() -> Record {
	callable_value(Builtin::PromiseConstructor)
}

pub(crate) fn is_promise_constructor(value: Record) -> bool {
	Builtin::from_operand(value) == Some(Builtin::PromiseConstructor)
}

pub(crate) fn is_fixed_constant(
	heap: &Heap<'_>,
	owner: Record,
	instruction: Record,
) -> bool {
	if is_symbol_constructor(owner) {
		let (name, length) = read_name(heap, instruction);
		return name[..length] == *b"prototype"
			|| crate::symbol::well_known_index(&name[..length]).is_some();
	}
	if Builtin::from_operand(owner) == Some(Builtin::TypedArray) {
		let (name, length) = read_name(heap, instruction);
		return &name[..length] == b"BYTES_PER_ELEMENT";
	}
	false
}

pub(crate) fn is_symbol_constructor(owner: Record) -> bool {
	Builtin::from_operand(owner) == Some(Builtin::Symbol)
}

pub(crate) fn number_operand(number: f64) -> Record {
	let mut operand = Record::new(crate::heap::Kind::Operand);
	Value::Number(number).encode(&mut operand);
	operand
}

fn property_method(
	heap: &Heap<'_>,
	object: Record,
	instruction: Record,
) -> Option<Builtin> {
	if Builtin::from_operand(object) == Some(Builtin::String) {
		let (name, length) = read_name(heap, instruction);
		return match &name[..length] {
			b"raw" => Some(Builtin::StringRaw),
			b"fromCharCode" => Some(Builtin::StringFromCharCode),
			b"fromCodePoint" => Some(Builtin::StringFromCodePoint),
			_ => None,
		};
	}
	if is_symbol_constructor(object) {
		let (name, length) = read_name(heap, instruction);
		return match &name[..length] {
			b"for" => Some(Builtin::SymbolFor),
			b"keyFor" => Some(Builtin::SymbolKeyFor),
			_ => None,
		};
	}
	if Builtin::from_operand(object) == Some(Builtin::Object) {
		let (name, length) = read_name(heap, instruction);
		return match &name[..length] {
			b"is" => Some(Builtin::ObjectIs),
			b"create" => Some(Builtin::ObjectCreate),
			b"assign" => Some(Builtin::ObjectAssign),
			b"groupBy" => Some(Builtin::ObjectGroupBy),
			b"fromEntries" => Some(Builtin::ObjectFromEntries),
			b"getPrototypeOf" => Some(Builtin::ObjectGetPrototypeOf),
			b"setPrototypeOf" => Some(Builtin::ObjectSetPrototypeOf),
			b"hasOwn" => Some(Builtin::ObjectHasOwn),
			b"keys" => Some(Builtin::ObjectKeys),
			b"values" => Some(Builtin::ObjectValues),
			b"entries" => Some(Builtin::ObjectEntries),
			b"getOwnPropertyNames" => Some(Builtin::ObjectGetOwnPropertyNames),
			b"getOwnPropertySymbols" => {
				Some(Builtin::ObjectGetOwnPropertySymbols)
			}
			b"defineProperty" => Some(Builtin::ObjectDefineProperty),
			b"defineProperties" => Some(Builtin::ObjectDefineProperties),
			b"preventExtensions" => Some(Builtin::ObjectPreventExtensions),
			b"isExtensible" => Some(Builtin::ObjectIsExtensible),
			b"seal" => Some(Builtin::ObjectSeal),
			b"freeze" => Some(Builtin::ObjectFreeze),
			b"isSealed" => Some(Builtin::ObjectIsSealed),
			b"isFrozen" => Some(Builtin::ObjectIsFrozen),
			b"getOwnPropertyDescriptor" => {
				Some(Builtin::ObjectGetOwnPropertyDescriptor)
			}
			b"getOwnPropertyDescriptors" => {
				Some(Builtin::ObjectGetOwnPropertyDescriptors)
			}
			_ => None,
		};
	}
	if Builtin::from_operand(object) == Some(Builtin::Array) {
		let (name, length) = read_name(heap, instruction);
		return match &name[..length] {
			b"isArray" => Some(Builtin::IsArray),
			b"from" => Some(Builtin::ArrayFrom),
			b"of" => Some(Builtin::ArrayOf),
			_ => None,
		};
	}
	None
}

pub(crate) fn callable(value: Record) -> bool {
	matches!(
		value.data[0],
		SCRIPT_FUNCTION | NATIVE_FUNCTION | BUILTIN_FUNCTION
	) || crate::proxy::callable(value)
}

pub(crate) fn is_bound(value: Record) -> bool {
	Builtin::from_operand(value) == Some(Builtin::BoundFunction)
}

pub(crate) fn constructable(heap: &Heap<'_>, value: Record) -> bool {
	match value.data[0] {
		PROXY => crate::proxy::constructable(value),
		SCRIPT_FUNCTION => {
			crate::lexical::is_constructor(heap.read(value.edges[1]))
		}
		BUILTIN_FUNCTION if is_bound(value) => {
			crate::bound::constructable(heap.read(value.edges[1]))
		}
		BUILTIN_FUNCTION => matches!(
			Builtin::from_operand(value),
			Some(
				Builtin::Function
					| Builtin::GeneratorFunction
					| Builtin::AsyncFunction
					| Builtin::AsyncGeneratorFunction
					| Builtin::WeakRef
					| Builtin::FinalizationRegistry
					| Builtin::ArrayBuffer
					| Builtin::DataView
					| Builtin::TypedArray
					| Builtin::TypedArrayIntrinsic
					| Builtin::Array
					| Builtin::Map
					| Builtin::Set
					| Builtin::WeakMap
					| Builtin::WeakSet
					| Builtin::Date
					| Builtin::Iterator
					| Builtin::Object
					| Builtin::Number
					| Builtin::Boolean
					| Builtin::BigInt
					| Builtin::RegExp
					| Builtin::Symbol
					| Builtin::String
					| Builtin::ErrorConstructor
					| Builtin::PromiseConstructor
					| Builtin::Proxy
			)
		),
		_ => false,
	}
}

pub(crate) fn object_tag(heap: &Heap<'_>, value: Record) -> &'static str {
	let value = object::boxed_value(heap, value).unwrap_or(value);
	match value.data[0] {
		ORDINARY_OBJECT if crate::date::backing(heap, value).is_some() => {
			"[object Date]"
		}
		ORDINARY_OBJECT if crate::regexp::backing(heap, value).is_some() => {
			"[object RegExp]"
		}
		ORDINARY_OBJECT if object::is_arguments(heap.read(value.edges[1])) => {
			"[object Arguments]"
		}
		PRIMITIVE => match Value::decode(&value).unwrap() {
			Value::Undefined => "[object Undefined]",
			Value::Null => "[object Null]",
			Value::Boolean(_) => "[object Boolean]",
			Value::Number(_) => "[object Number]",
		},
		TEXT => "[object String]",
		SYMBOL => "[object Symbol]",
		ARRAY => "[object Array]",
		SCRIPT_FUNCTION if heap.read(value.edges[1]).data[0] != 0 => {
			"[object AsyncFunction]"
		}
		ERROR_OBJECT => "[object Error]",
		MODULE_NAMESPACE => "[object Module]",
		_ if callable(value) => "[object Function]",
		_ => "[object Object]",
	}
}

pub(crate) fn detach_receiver(value: &mut Record) {
	if value.data[0] == SCRIPT_FUNCTION
		|| value.data[0] == PROXY
		|| explicit_call(*value).is_some()
		|| uses_object_receiver(*value)
		|| uses_array_receiver(*value)
		|| matches!(
			Builtin::from_operand(*value),
			Some(Builtin::WeakDeref | Builtin::Register | Builtin::Unregister)
		) {
		value.edges[SCRIPT_RECEIVER] = Id::NONE;
	}
}

pub(crate) fn uses_array_receiver(value: Record) -> bool {
	Builtin::from_operand(value) == Some(Builtin::ArrayPush)
}

pub(crate) fn uses_object_receiver(value: Record) -> bool {
	Builtin::from_operand(value).is_some_and(Builtin::object_receiver)
}

pub(crate) fn explicit_call(value: Record) -> Option<Builtin> {
	if value.data[0] != BUILTIN_FUNCTION {
		return None;
	}
	match Builtin::from_operand(value) {
		method @ Some(
			Builtin::FunctionCall
			| Builtin::FunctionApply
			| Builtin::FunctionBind,
		) => method,
		_ => None,
	}
}

pub(crate) fn call_reference(
	heap: &mut Heap<'_>,
	mut target: Record,
	method: Builtin,
) -> Result<Record, MemoryError> {
	target.edges[0] = Id::NONE;
	detach_receiver(&mut target);
	if Builtin::from_operand(target) == Some(Builtin::Eval) {
		target.data[2] = 0;
	}
	let mut method = callable_value(method);
	method.edges[SCRIPT_RECEIVER] = heap.allocate(target)?;
	Ok(method)
}

pub(crate) fn bind_explicit_receiver(
	heap: &Heap<'_>,
	target: &mut Record,
	receiver: Id,
) {
	if matches!(target.data[0], SCRIPT_FUNCTION | PROXY) {
		target.edges[SCRIPT_RECEIVER] = receiver;
		return;
	}
	if target.data[0] != BUILTIN_FUNCTION {
		return;
	}
	let value = heap
		.get(receiver)
		.unwrap_or_else(|| Record::new(crate::heap::Kind::Operand));
	let builtin = Builtin::from_operand(*target).unwrap();
	if builtin.object_receiver() {
		target.edges[SCRIPT_RECEIVER] = receiver;
		return;
	}
	if explicit_call(*target).is_some() {
		target.edges[SCRIPT_RECEIVER] =
			if callable(value) { receiver } else { Id::NONE };
		return;
	}
	if builtin == Builtin::ArrayPush {
		target.edges[SCRIPT_RECEIVER] = if value.data[0] == ARRAY {
			value.edges[1]
		} else {
			receiver
		};
		return;
	}
	let tag = match builtin {
		Builtin::WeakDeref => WEAK_REFERENCE,
		Builtin::Register | Builtin::Unregister => REGISTRY,
		Builtin::Eval => {
			target.data[2] = 0;
			return;
		}
		_ => return,
	};
	target.edges[SCRIPT_RECEIVER] = if value.data[0] == tag {
		value.edges[1]
	} else {
		Id::NONE
	};
}

pub(crate) fn initial_seed(seed: u64) -> [u64; 2] {
	fn mix(mut word: u64) -> u64 {
		word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
		word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
		word ^ (word >> 31)
	}
	const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;
	let state = seed.wrapping_add(GOLDEN);
	[mix(state), mix(state.wrapping_add(GOLDEN))]
}

pub(crate) fn random(heap: &mut Heap<'_>, root: Id) -> f64 {
	let mut state = heap.read(root);
	let first = state.number(0);
	let second = state.number(8);
	let result = first
		.wrapping_add(second)
		.rotate_left(17)
		.wrapping_add(first);
	let xor = first ^ second;
	state.set_number(0, first.rotate_left(49) ^ xor ^ (xor << 21));
	state.set_number(8, xor.rotate_left(28));
	heap.write(root, state);
	(result >> 11) as f64 * (1.0 / ((1u64 << 53) as f64))
}

pub(crate) const MATH_ARGUMENT_CHUNK: u64 = 1024;

pub(crate) fn math_argument_chunk(
	heap: &Heap<'_>,
	mut next: Id,
	state: &mut [f64; 2],
	operation: math::Aggregate,
) -> (Id, u64) {
	let mut work = 0;
	while work < MATH_ARGUMENT_CHUNK && next != Id::NONE {
		let argument = heap.read(next);
		let value = object::unbox_boolean(heap, argument);
		if matches!(value.data[0], TEXT | SYMBOL | BIGINT)
			|| crate::coercion::supports_object(value)
		{
			break;
		}
		next = argument.edges[0];
		work += 1;
		operation.add(
			state,
			Value::decode(&value).unwrap_or(Value::Undefined).numeric(),
		);
	}
	(next, work)
}

pub(crate) fn valid_operand(heap: &Heap<'_>, operand: Record) -> bool {
	if operand.data[0] == PROXY {
		return crate::proxy::valid_operand(heap, operand);
	}
	let backed = object::backed_builtin(operand);
	if backed && !object::valid_builtin_operand(heap, operand) {
		return false;
	}
	if operand.data[SPREAD_ARGUMENT] > u8::from(operand.data[0] == ARRAY) {
		return false;
	}
	let target_kind = match operand.data[0] {
		BIGINT => {
			return heap
				.get(operand.edges[1])
				.is_some_and(crate::bigint::ready);
		}
		SCRIPT_FUNCTION => Some(crate::heap::Kind::Function),
		PROMISE => Some(crate::heap::Kind::Promise),
		MODULE_NAMESPACE => Some(crate::heap::Kind::Evaluation),
		ORDINARY_OBJECT => Some(crate::heap::Kind::Object),
		TEXT => Some(crate::heap::Kind::Text),
		WEAK_REFERENCE => Some(crate::heap::Kind::Weak),
		REGISTRY => Some(crate::heap::Kind::Registry),
		ARRAY_BUFFER => Some(crate::heap::Kind::ArrayBuffer),
		TYPED_ARRAY => Some(crate::heap::Kind::TypedArray),
		ARRAY => Some(crate::heap::Kind::Array),
		ERROR_OBJECT => Some(crate::heap::Kind::ErrorObject),
		SYMBOL => Some(crate::heap::Kind::Symbol),
		BUILTIN_FUNCTION if is_bound(operand) => {
			Some(crate::heap::Kind::BoundFunction)
		}
		_ => None,
	};
	if let Some(kind) = target_kind {
		return heap
			.get(operand.edges[1])
			.is_some_and(|target| target.kind == kind)
			&& (operand.data[0] != SCRIPT_FUNCTION
				|| operand.edges[SCRIPT_RECEIVER] == Id::NONE
				|| heap.get(operand.edges[SCRIPT_RECEIVER]).is_some_and(
					|receiver| receiver.kind == crate::heap::Kind::Operand,
				));
	}
	(operand.edges[1] == Id::NONE || backed)
		&& match operand.data[0] {
			PRIMITIVE | NATIVE_FUNCTION => true,
			NAMESPACE => {
				crate::builtin_namespace::Namespace::decode(operand.data[1])
					.is_some()
			}
			BUILTIN_FUNCTION => match Builtin::from_operand(operand) {
				Some(
					Builtin::FunctionCall
					| Builtin::FunctionApply
					| Builtin::FunctionBind,
				) => {
					operand.edges[SCRIPT_RECEIVER] == Id::NONE
						|| heap.get(operand.edges[SCRIPT_RECEIVER]).is_some_and(
							|target| {
								target.kind == crate::heap::Kind::Operand
									&& callable(target)
							},
						)
				}
				Some(builtin) if builtin.object_receiver() => {
					(!matches!(
						builtin,
						Builtin::DataViewMethod
							| Builtin::ArrayBufferGetter
							| Builtin::TypedArrayGetter
							| Builtin::TypedArrayTraversal
							| Builtin::TypedArrayReorder
							| Builtin::CollectionMethod
							| Builtin::SetOperation
							| Builtin::CollectionNext
							| Builtin::DateMethod
							| Builtin::DateSetter
							| Builtin::IteratorConsumer
							| Builtin::IteratorCreateHelper
					) || builtin.signature(operand.data[3]).is_some())
						&& (operand.edges[SCRIPT_RECEIVER] == Id::NONE
							|| heap
								.get(operand.edges[SCRIPT_RECEIVER])
								.is_some_and(|owner| {
									owner.kind == crate::heap::Kind::Operand
								}))
				}
				Some(Builtin::WeakDeref) => {
					operand.edges[2] == Id::NONE
						|| heap.get(operand.edges[2]).is_some_and(|object| {
							object.kind == crate::heap::Kind::Weak
						})
				}
				Some(Builtin::Register | Builtin::Unregister) => {
					operand.edges[2] == Id::NONE
						|| heap.get(operand.edges[2]).is_some_and(|object| {
							object.kind == crate::heap::Kind::Registry
						})
				}
				Some(Builtin::TypedArray) => {
					operand.edges[2] == Id::NONE
						&& crate::buffer::Element::decode(operand.data[3])
							.is_some()
				}
				Some(Builtin::TypedArrayIntrinsic) => {
					backed && operand.edges[2] == Id::NONE
				}
				Some(builtin) if builtin.closure_context().is_some() => {
					backed && operand.edges[2] == Id::NONE
				}
				Some(Builtin::MathNumeric) => {
					operand.edges[2] == Id::NONE
						&& math::method(operand.data[3]).is_some()
				}
				Some(Builtin::ErrorConstructor) => {
					operand.edges[2] == Id::NONE
						&& error::Class::decode(operand.data[3]).is_some()
				}
				Some(Builtin::ArrayPush) => {
					operand.edges[2] == Id::NONE
						|| heap.get(operand.edges[2]).is_some_and(|target| {
							matches!(
								target.kind,
								crate::heap::Kind::Array
									| crate::heap::Kind::Operand
							)
						})
				}
				Some(_) => operand.edges[2] == Id::NONE,
				None => false,
			},
			_ => false,
		}
}

#[cfg(all(test, feature = "std"))]
mod tests {
	use super::*;
	use crate::heap::{Kind, SLOT_BYTES};

	#[test]
	fn builtin_operands_reject_unknown_high_bytes() {
		let mut operand = callable_value(Builtin::ArraySort);
		assert!(Builtin::from_operand(operand) == Some(Builtin::ArraySort));
		operand.data[BUILTIN_HIGH] = u8::MAX;
		assert!(Builtin::from_operand(operand).is_none());
	}

	fn arguments<'mem>(memory: &'mem mut [u8], count: u32) -> (Heap<'mem>, Id) {
		let mut heap = Heap::new(memory).unwrap();
		let mut head = Id::NONE;
		for number in (0..count).rev() {
			let mut record = Record::new(Kind::Operand);
			record.edges[0] = head;
			Value::Number(f64::from(number)).encode(&mut record);
			head = heap.allocate(record).unwrap();
		}
		(heap, head)
	}

	#[test]
	fn variadic_scan_reports_bounded_work_and_a_resumable_cursor() {
		let count = MATH_ARGUMENT_CHUNK as u32 * 2 + 3;
		let mut bytes = vec![0; count as usize * SLOT_BYTES];
		let (heap, head) = arguments(&mut bytes, count);
		let operation = math::Aggregate::Max;
		let mut state = operation.initial();
		let (next, work) =
			math_argument_chunk(&heap, head, &mut state, operation);
		assert_eq!(work, MATH_ARGUMENT_CHUNK);
		assert_eq!(operation.finish(state), (MATH_ARGUMENT_CHUNK - 1) as f64);
		let (next, work) =
			math_argument_chunk(&heap, next, &mut state, operation);
		assert_eq!(work, MATH_ARGUMENT_CHUNK);
		let (next, work) =
			math_argument_chunk(&heap, next, &mut state, operation);
		assert_eq!(next, Id::NONE);
		assert_eq!(work, 3);
		assert_eq!(operation.finish(state), f64::from(count - 1));
	}

	#[test]
	#[ignore = "native chunk calibration"]
	fn calibrate_variadic_chunk() {
		use std::hint::black_box;
		use std::time::Instant;

		let mut bytes = vec![0; MATH_ARGUMENT_CHUNK as usize * SLOT_BYTES];
		let (heap, head) = arguments(&mut bytes, MATH_ARGUMENT_CHUNK as u32);
		let repeats = 100_000;
		for (name, operation) in [
			("max", math::Aggregate::Max),
			("hypot", math::Aggregate::Hypot),
		] {
			let start = Instant::now();
			for _ in 0..repeats {
				let mut state = operation.initial();
				black_box(math_argument_chunk(
					black_box(&heap),
					black_box(head),
					&mut state,
					operation,
				));
				black_box(operation.finish(state));
			}
			eprintln!(
				"{name}: {MATH_ARGUMENT_CHUNK} arguments per chunk, {:?} per chunk",
				start.elapsed() / repeats
			);
		}
	}
}
