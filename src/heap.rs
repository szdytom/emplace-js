use crate::{MemoryError, SnapshotError};

pub(crate) const SLOT_BYTES: usize = 64;
pub(crate) const EDGE_COUNT: usize = 5;
pub(crate) const DATA_BYTES: usize = SLOT_BYTES - 8 - 4 * EDGE_COUNT;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Id(u32);

impl Id {
	pub(crate) const NONE: Self = Self(0);

	pub(crate) fn new(index: u32) -> Self {
		Self(index)
	}

	pub(crate) fn get(self) -> u32 {
		self.0
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Kind {
	Root = 1,
	Handle = 2,
	SnapshotKey = 3,
	Object = 4,
	Weak = 5,
	Source = 6,
	Lexer = 7,
	Token = 8,
	Compiler = 9,
	Task = 10,
	Instruction = 11,
	Evaluation = 12,
	Operand = 13,
	Global = 14,
	Native = 15,
	Code = 16,
	Activation = 17,
	ModuleGraph = 18,
	Module = 19,
	ModuleParent = 20,
	Import = 21,
	LoadQueue = 22,
	LoadNode = 23,
	Promise = 24,
	ModuleTask = 25,
	HostCompletion = 26,
	CompilerContext = 27,
	Declaration = 28,
	Environment = 29,
	Binding = 30,
	ScopeSetup = 31,
	Function = 32,
	ImportName = 33,
	ExportSearch = 34,
	Property = 35,
	PropertySearch = 36,
	Text = 37,
	TextBuilder = 38,
	TextCompare = 39,
	Generated = 40,
	DateObject = 41,
	KeepAlive = 42,
	Registry = 43,
	Registration = 44,
	RegistryLink = 45,
	CleanupQueue = 46,
	ArrayBuffer = 47,
	Bytes = 48,
	TypedArray = 49,
	BufferBuilder = 50,
	ByteAccess = 51,
	Array = 52,
	ArrayItem = 53,
	ArraySearch = 54,
	Handler = 55,
	ErrorObject = 56,
	Reaction = 57,
	ReactionQueue = 58,
	TextAccess = 59,
	ExportAlias = 60,
	ExportValidation = 61,
	PromiseCombinator = 62,
	CompilerScope = 63,
	NumericString = 64,
	ImportAttributes = 65,
	ImportAttribute = 66,
	ImportOptions = 67,
	ExportResolution = 68,
	ExportFrame = 69,
	ExportVisit = 70,
	PromiseResolver = 71,
	ThenableLookup = 72,
	Realm = 73,
	ArraySpread = 74,
	PropertyKeys = 75,
	JsonStringify = 76,
	JsonFrame = 77,
	PropertyDefinition = 78,
	NamespaceKeys = 79,
	NamespaceKeyFrame = 80,
	NamespaceKey = 81,
	Iteration = 82,
	ApplyArguments = 83,
	BoundFunction = 84,
	BoundCall = 85,
	Accessor = 86,
	ArrayJoin = 87,
	Coercion = 88,
	OwnValues = 89,
	Symbol = 90,
	SymbolRegistry = 91,
	SymbolIntern = 92,
	SymbolString = 93,
	ObjectTag = 94,
	IteratorPrototypes = 95,
	IteratorProtocol = 96,
	BulkDefinitions = 97,
	ObjectAssign = 98,
	BindingObject = 99,
	ParameterAccess = 100,
	ArrayLengthChange = 101,
	ArrayTraversal = 102,
	RealmExtras = 103,
	ClassHeritage = 104,
	LexicalReceiver = 105,
	SuperReference = 106,
	ClassElement = 107,
	ClassElementState = 108,
	StringIndex = 109,
	ArrayOutput = 110,
	TemplateFrame = 111,
	TemplateSite = 112,
	TemplateFragment = 113,
	StringRaw = 114,
	StringAssembly = 115,
	DataView = 116,
	DataViewOperation = 117,
	BufferResize = 118,
	BufferTransfer = 119,
	BufferSlice = 120,
	ArrayConcat = 121,
	BuiltinObject = 122,
	TypedArrayInput = 123,
	TypedArraySet = 124,
	TypedArrayFill = 125,
	TypedArrayRange = 126,
	TypedArrayCopyWithin = 127,
	GeneratorContext = 128,
	GeneratorMethod = 129,
	GeneratorDelegation = 130,
	AsyncGenerator = 131,
	AsyncGeneratorRequest = 132,
	StringSearch = 133,
	TextMatch = 134,
	StringSplit = 135,
	Collection = 136,
	CollectionEntry = 137,
	CollectionOperation = 138,
	CollectionInput = 139,
	CollectionCursor = 140,
	DateCalendar = 141,
	DateSetter = 142,
	JsonKeys = 143,
	JsonRevive = 144,
	JsonReviveFrame = 145,
	IteratorFrom = 146,
	IteratorConsumer = 147,
	IteratorHelperPrototypes = 148,
	IteratorHelper = 149,
	IteratorLimit = 150,
	GroupBy = 151,
	SetOperation = 152,
	SetLike = 153,
	UriConversion = 154,
	ArrayBuild = 155,
	ArrayMutation = 156,
	BigInt = 157,
	BigIntLimbs = 158,
	BigIntParse = 159,
	BigIntCompare = 160,
	BigIntSum = 161,
	BigIntFormat = 162,
	BigIntMultiply = 163,
	BigIntPower = 164,
	BigIntDivide = 165,
	BigIntDivisionCursors = 166,
	BigIntBitwise = 167,
	BigIntShift = 168,
	BigIntTruncate = 169,
	PrivateCompile = 170,
	PrivateContext = 171,
	PrivateCheck = 172,
	RegExpProgram = 173,
	RegExpCompile = 174,
	RegExpGroup = 175,
	RegExpInstruction = 176,
	RegExpRange = 177,
	RegExpMatch = 178,
	RegExpPosition = 179,
	RegExpIteration = 180,
	RegExpCapture = 181,
	RegExpResult = 182,
	RegExpOperation = 183,
	RegExpInstance = 184,
	StringCodeUnits = 185,
	ArrayReorder = 186,
	ArraySort = 187,
	ArrayMerge = 188,
	ArrayFlatten = 189,
	ArrayFlattenSource = 190,
	StringUnicode = 191,
	StringReplace = 192,
	StringReplaceLiteral = 193,
	RegExpReplace = 194,
	RegExpReplaceRender = 195,
	RegExpReplaceMatch = 196,
	RegExpReplaceTemplate = 197,
	RegExpName = 198,
	RegExpNameCompile = 199,
	RegExpNameCheck = 200,
	RegExpNameUpdate = 201,
	RegExpSpecies = 202,
	RegExpSplit = 203,
	RegExpSplitCursor = 204,
	RegExpMatchAll = 205,
	RegExpIterator = 206,
	StringMatchAll = 207,
	ErrorString = 208,
	ErrorInit = 209,
	PromiseCapability = 210,
	PromiseStatic = 211,
	PromiseCombinatorGroup = 212,
	PromiseCombinatorElement = 213,
	WeakKeyBranch = 214,
	WeakKeyEntry = 215,
	BuiltinRegistry = 216,
	PromiseSpecies = 217,
	PromiseFinallyContext = 218,
	RegExpSetCompile = 219,
	RegExpSetExpression = 220,
	RegExpSetMatch = 221,
	RegExpSetString = 222,
	RegExpSetUnit = 223,
	RegExpSetCandidate = 224,
	RegExpSetEndpoint = 225,
	Proxy = 226,
	ProxyRevoker = 227,
	ProxyGet = 228,
	ProxyCall = 229,
	ProxyPrototype = 230,
	ProxyDescriptor = 231,
	ProxyDescriptorFields = 232,
	ProxySet = 233,
	ProxyDefine = 234,
	ProxyKeys = 235,
	ProxyKeysCursor = 236,
	ArrayPush = 237,
	TypedArrayOf = 238,
	TypedArrayFrom = 239,
	HasInstance = 240,
	StringNormalize = 241,
	StringNormalizeMark = 242,
	StringCompare = 243,
	Completion = 244,
	Branch = 245,
	ProxyIntegrity = 246,
}

impl Kind {
	#[inline]
	fn decode(byte: u8) -> Option<Self> {
		Some(match byte {
			1 => Self::Root,
			2 => Self::Handle,
			3 => Self::SnapshotKey,
			4 => Self::Object,
			5 => Self::Weak,
			6 => Self::Source,
			7 => Self::Lexer,
			8 => Self::Token,
			9 => Self::Compiler,
			10 => Self::Task,
			11 => Self::Instruction,
			12 => Self::Evaluation,
			13 => Self::Operand,
			14 => Self::Global,
			15 => Self::Native,
			16 => Self::Code,
			17 => Self::Activation,
			18 => Self::ModuleGraph,
			19 => Self::Module,
			20 => Self::ModuleParent,
			21 => Self::Import,
			22 => Self::LoadQueue,
			23 => Self::LoadNode,
			24 => Self::Promise,
			25 => Self::ModuleTask,
			26 => Self::HostCompletion,
			27 => Self::CompilerContext,
			28 => Self::Declaration,
			29 => Self::Environment,
			30 => Self::Binding,
			31 => Self::ScopeSetup,
			32 => Self::Function,
			33 => Self::ImportName,
			34 => Self::ExportSearch,
			35 => Self::Property,
			36 => Self::PropertySearch,
			37 => Self::Text,
			38 => Self::TextBuilder,
			39 => Self::TextCompare,
			40 => Self::Generated,
			41 => Self::DateObject,
			42 => Self::KeepAlive,
			43 => Self::Registry,
			44 => Self::Registration,
			45 => Self::RegistryLink,
			46 => Self::CleanupQueue,
			47 => Self::ArrayBuffer,
			48 => Self::Bytes,
			49 => Self::TypedArray,
			50 => Self::BufferBuilder,
			51 => Self::ByteAccess,
			52 => Self::Array,
			53 => Self::ArrayItem,
			54 => Self::ArraySearch,
			55 => Self::Handler,
			56 => Self::ErrorObject,
			57 => Self::Reaction,
			58 => Self::ReactionQueue,
			59 => Self::TextAccess,
			60 => Self::ExportAlias,
			61 => Self::ExportValidation,
			62 => Self::PromiseCombinator,
			63 => Self::CompilerScope,
			64 => Self::NumericString,
			65 => Self::ImportAttributes,
			66 => Self::ImportAttribute,
			67 => Self::ImportOptions,
			68 => Self::ExportResolution,
			69 => Self::ExportFrame,
			70 => Self::ExportVisit,
			71 => Self::PromiseResolver,
			72 => Self::ThenableLookup,
			73 => Self::Realm,
			74 => Self::ArraySpread,
			75 => Self::PropertyKeys,
			76 => Self::JsonStringify,
			77 => Self::JsonFrame,
			78 => Self::PropertyDefinition,
			79 => Self::NamespaceKeys,
			80 => Self::NamespaceKeyFrame,
			81 => Self::NamespaceKey,
			82 => Self::Iteration,
			83 => Self::ApplyArguments,
			84 => Self::BoundFunction,
			85 => Self::BoundCall,
			86 => Self::Accessor,
			87 => Self::ArrayJoin,
			88 => Self::Coercion,
			89 => Self::OwnValues,
			90 => Self::Symbol,
			91 => Self::SymbolRegistry,
			92 => Self::SymbolIntern,
			93 => Self::SymbolString,
			94 => Self::ObjectTag,
			95 => Self::IteratorPrototypes,
			96 => Self::IteratorProtocol,
			97 => Self::BulkDefinitions,
			98 => Self::ObjectAssign,
			99 => Self::BindingObject,
			100 => Self::ParameterAccess,
			101 => Self::ArrayLengthChange,
			102 => Self::ArrayTraversal,
			103 => Self::RealmExtras,
			104 => Self::ClassHeritage,
			105 => Self::LexicalReceiver,
			106 => Self::SuperReference,
			107 => Self::ClassElement,
			108 => Self::ClassElementState,
			109 => Self::StringIndex,
			110 => Self::ArrayOutput,
			111 => Self::TemplateFrame,
			112 => Self::TemplateSite,
			113 => Self::TemplateFragment,
			114 => Self::StringRaw,
			115 => Self::StringAssembly,
			116 => Self::DataView,
			117 => Self::DataViewOperation,
			118 => Self::BufferResize,
			119 => Self::BufferTransfer,
			120 => Self::BufferSlice,
			121 => Self::ArrayConcat,
			122 => Self::BuiltinObject,
			123 => Self::TypedArrayInput,
			124 => Self::TypedArraySet,
			125 => Self::TypedArrayFill,
			126 => Self::TypedArrayRange,
			127 => Self::TypedArrayCopyWithin,
			128 => Self::GeneratorContext,
			129 => Self::GeneratorMethod,
			130 => Self::GeneratorDelegation,
			131 => Self::AsyncGenerator,
			132 => Self::AsyncGeneratorRequest,
			133 => Self::StringSearch,
			134 => Self::TextMatch,
			135 => Self::StringSplit,
			136 => Self::Collection,
			137 => Self::CollectionEntry,
			138 => Self::CollectionOperation,
			139 => Self::CollectionInput,
			140 => Self::CollectionCursor,
			141 => Self::DateCalendar,
			142 => Self::DateSetter,
			143 => Self::JsonKeys,
			144 => Self::JsonRevive,
			145 => Self::JsonReviveFrame,
			146 => Self::IteratorFrom,
			147 => Self::IteratorConsumer,
			148 => Self::IteratorHelperPrototypes,
			149 => Self::IteratorHelper,
			150 => Self::IteratorLimit,
			151 => Self::GroupBy,
			152 => Self::SetOperation,
			153 => Self::SetLike,
			154 => Self::UriConversion,
			155 => Self::ArrayBuild,
			156 => Self::ArrayMutation,
			157 => Self::BigInt,
			158 => Self::BigIntLimbs,
			159 => Self::BigIntParse,
			160 => Self::BigIntCompare,
			161 => Self::BigIntSum,
			162 => Self::BigIntFormat,
			163 => Self::BigIntMultiply,
			164 => Self::BigIntPower,
			165 => Self::BigIntDivide,
			166 => Self::BigIntDivisionCursors,
			167 => Self::BigIntBitwise,
			168 => Self::BigIntShift,
			169 => Self::BigIntTruncate,
			170 => Self::PrivateCompile,
			171 => Self::PrivateContext,
			172 => Self::PrivateCheck,
			173 => Self::RegExpProgram,
			174 => Self::RegExpCompile,
			175 => Self::RegExpGroup,
			176 => Self::RegExpInstruction,
			177 => Self::RegExpRange,
			178 => Self::RegExpMatch,
			179 => Self::RegExpPosition,
			180 => Self::RegExpIteration,
			181 => Self::RegExpCapture,
			182 => Self::RegExpResult,
			183 => Self::RegExpOperation,
			184 => Self::RegExpInstance,
			185 => Self::StringCodeUnits,
			186 => Self::ArrayReorder,
			187 => Self::ArraySort,
			188 => Self::ArrayMerge,
			189 => Self::ArrayFlatten,
			190 => Self::ArrayFlattenSource,
			191 => Self::StringUnicode,
			192 => Self::StringReplace,
			193 => Self::StringReplaceLiteral,
			194 => Self::RegExpReplace,
			195 => Self::RegExpReplaceRender,
			196 => Self::RegExpReplaceMatch,
			197 => Self::RegExpReplaceTemplate,
			198 => Self::RegExpName,
			199 => Self::RegExpNameCompile,
			200 => Self::RegExpNameCheck,
			201 => Self::RegExpNameUpdate,
			202 => Self::RegExpSpecies,
			203 => Self::RegExpSplit,
			204 => Self::RegExpSplitCursor,
			205 => Self::RegExpMatchAll,
			206 => Self::RegExpIterator,
			207 => Self::StringMatchAll,
			208 => Self::ErrorString,
			209 => Self::ErrorInit,
			210 => Self::PromiseCapability,
			211 => Self::PromiseStatic,
			212 => Self::PromiseCombinatorGroup,
			213 => Self::PromiseCombinatorElement,
			214 => Self::WeakKeyBranch,
			215 => Self::WeakKeyEntry,
			216 => Self::BuiltinRegistry,
			217 => Self::PromiseSpecies,
			218 => Self::PromiseFinallyContext,
			219 => Self::RegExpSetCompile,
			220 => Self::RegExpSetExpression,
			221 => Self::RegExpSetMatch,
			222 => Self::RegExpSetString,
			223 => Self::RegExpSetUnit,
			224 => Self::RegExpSetCandidate,
			225 => Self::RegExpSetEndpoint,
			226 => Self::Proxy,
			227 => Self::ProxyRevoker,
			228 => Self::ProxyGet,
			229 => Self::ProxyCall,
			230 => Self::ProxyPrototype,
			231 => Self::ProxyDescriptor,
			232 => Self::ProxyDescriptorFields,
			233 => Self::ProxySet,
			234 => Self::ProxyDefine,
			235 => Self::ProxyKeys,
			236 => Self::ProxyKeysCursor,
			237 => Self::ArrayPush,
			238 => Self::TypedArrayOf,
			239 => Self::TypedArrayFrom,
			240 => Self::HasInstance,
			241 => Self::StringNormalize,
			242 => Self::StringNormalizeMark,
			243 => Self::StringCompare,
			244 => Self::Completion,
			245 => Self::Branch,
			246 => Self::ProxyIntegrity,
			_ => return None,
		})
	}
}

#[derive(Clone, Copy)]
pub(crate) struct Record {
	pub(crate) kind: Kind,
	pub(crate) edges: [Id; EDGE_COUNT],
	pub(crate) data: [u8; DATA_BYTES],
}

impl Record {
	pub(crate) fn new(kind: Kind) -> Self {
		Self {
			kind,
			edges: [Id::NONE; EDGE_COUNT],
			data: [0; DATA_BYTES],
		}
	}

	fn is_strong(&self, edge: usize) -> bool {
		match self.kind {
			Kind::Weak => edge != 0,
			Kind::WeakKeyEntry => {
				use crate::collection::weak_keys::{KEY, VALUE};
				edge != KEY && edge != VALUE
			}
			Kind::Registration => {
				edge != 1
					&& (edge != 0
						|| self.data[0] != crate::finalizer::REGISTERED)
			}
			_ => true,
		}
	}

	pub(crate) fn word(&self, offset: usize) -> u32 {
		read_word(&self.data, offset)
	}

	pub(crate) fn set_word(&mut self, offset: usize, word: u32) {
		write_word(&mut self.data, offset, word);
	}

	pub(crate) fn number(&self, offset: usize) -> u64 {
		u64::from_le_bytes(self.data[offset..offset + 8].try_into().unwrap())
	}

	pub(crate) fn set_number(&mut self, offset: usize, number: u64) {
		self.data[offset..offset + 8].copy_from_slice(&number.to_le_bytes());
	}

	#[inline(always)]
	fn decode(slot: &[u8]) -> Option<Self> {
		let kind = Kind::decode(slot[0])?;
		let edges = [
			Id(read_word(slot, 8)),
			Id(read_word(slot, 12)),
			Id(read_word(slot, 16)),
			Id(read_word(slot, 20)),
			Id(read_word(slot, 24)),
		];
		let data = slot[SLOT_BYTES - DATA_BYTES..].try_into().unwrap();
		Some(Self { kind, edges, data })
	}

	#[inline(always)]
	fn encode(&self, slot: &mut [u8]) {
		slot[0] = self.kind as u8;
		for (index, edge) in self.edges.iter().enumerate() {
			write_word(slot, 8 + index * 4, edge.0);
		}
		slot[SLOT_BYTES - DATA_BYTES..].copy_from_slice(&self.data);
	}
}

#[inline]
fn read_word(bytes: &[u8], offset: usize) -> u32 {
	u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[inline]
fn write_word(bytes: &mut [u8], offset: usize, value: u32) {
	bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Phase {
	Idle,
	Roots,
	Mark,
	Ephemeron,
	Weak,
	Sweep,
}

pub(crate) struct Heap<'mem> {
	memory: &'mem mut [u8],
	limit: u32,
	end: u32,
	used: u32,
	free: Id,
	gray: Id,
	cleanup: Id,
	reactions: Id,
	realm: Id,
	symbol_registry: Id,
	color: u8,
	cursor: u32,
	phase: Phase,
	weak_entries: u32,
	ephemeron_changed: bool,
	syntax_failure: Option<(u32, u8, u8)>,
}

impl<'mem> Heap<'mem> {
	pub(crate) fn capacity(memory: &[u8]) -> Result<u32, MemoryError> {
		let limit = u32::try_from(memory.len() / SLOT_BYTES)
			.map_err(|_| MemoryError::UnsupportedCapacity)?;
		if limit == 0 || limit == u32::MAX {
			return Err(MemoryError::UnsupportedCapacity);
		}
		Ok(limit)
	}

	pub(crate) fn new(memory: &'mem mut [u8]) -> Result<Self, MemoryError> {
		Ok(Self {
			limit: Self::capacity(memory)?,
			memory,
			end: 0,
			used: 0,
			free: Id::NONE,
			gray: Id::NONE,
			cleanup: Id::NONE,
			reactions: Id::NONE,
			realm: Id::NONE,
			symbol_registry: Id::NONE,
			color: 0,
			cursor: 0,
			phase: Phase::Idle,
			weak_entries: 0,
			ephemeron_changed: false,
			syntax_failure: None,
		})
	}

	pub(crate) fn replace<'new>(
		self,
		memory: &'new mut [u8],
		limit: u32,
	) -> Heap<'new> {
		let length = self.image_len();
		memory[..length].copy_from_slice(&self.memory[..length]);
		Heap {
			memory,
			limit,
			end: self.end,
			used: self.used,
			free: self.free,
			gray: self.gray,
			cleanup: self.cleanup,
			reactions: self.reactions,
			realm: self.realm,
			symbol_registry: self.symbol_registry,
			color: self.color,
			cursor: self.cursor,
			phase: self.phase,
			weak_entries: self.weak_entries,
			ephemeron_changed: self.ephemeron_changed,
			syntax_failure: self.syntax_failure,
		}
	}

	pub(crate) fn limit(&self) -> u32 {
		self.limit
	}
	pub(crate) fn set_syntax_failure(
		&mut self,
		offset: u32,
		reason: u8,
		detail: u8,
	) {
		self.syntax_failure = Some((offset, reason, detail));
	}

	pub(crate) fn clear_syntax_failure(&mut self) {
		self.syntax_failure = None;
	}

	#[cfg(feature = "std")]
	pub(crate) fn syntax_failure(&self) -> Option<(u32, u8, u8)> {
		self.syntax_failure
	}

	pub(crate) fn end(&self) -> u32 {
		self.end
	}

	#[inline]
	fn slot(&self, id: Id) -> &[u8; SLOT_BYTES] {
		&self.memory.as_chunks::<SLOT_BYTES>().0[id.0 as usize - 1]
	}

	#[inline]
	fn slot_mut(&mut self, id: Id) -> &mut [u8; SLOT_BYTES] {
		&mut self.memory.as_chunks_mut::<SLOT_BYTES>().0[id.0 as usize - 1]
	}

	pub(crate) fn require(&self, count: u32) -> Result<(), MemoryError> {
		if count <= self.limit - self.used {
			Ok(())
		} else {
			Err(MemoryError::Exhausted)
		}
	}

	#[inline]
	pub(crate) fn allocate(
		&mut self,
		record: Record,
	) -> Result<Id, MemoryError> {
		let id = if self.free != Id::NONE {
			let id = self.free;
			self.free = Id(read_word(self.slot(id), 4));
			id
		} else if self.end < self.limit {
			self.end += 1;
			Id(self.end)
		} else {
			return Err(MemoryError::Exhausted);
		};
		self.used += 1;
		self.weak_entries += u32::from(record.kind == Kind::WeakKeyEntry);
		let color = self.color;
		let slot = self.slot_mut(id);
		slot[2..8].fill(0);
		slot[1] = color;
		self.write(id, record);
		Ok(id)
	}

	#[inline(always)]
	pub(crate) fn read(&self, id: Id) -> Record {
		Record::decode(self.slot(id)).unwrap()
	}

	#[inline(always)]
	pub(crate) fn get(&self, id: Id) -> Option<Record> {
		if id == Id::NONE || id.0 > self.end {
			return None;
		}
		Record::decode(self.slot(id))
	}

	#[inline(always)]
	pub(crate) fn write(&mut self, id: Id, record: Record) {
		record.encode(self.slot_mut(id));
		if self.phase != Phase::Idle && self.slot(id)[1] == self.color {
			self.trace_edges(record);
		}
	}

	fn trace_edges(&mut self, record: Record) {
		for (index, edge) in record.edges.into_iter().enumerate() {
			if record.is_strong(index) {
				self.shade(edge);
			}
		}
		self.trace_ephemeron(record);
	}

	pub(crate) fn pin(&mut self, id: Id, pinned: bool) {
		self.slot_mut(id)[2] = u8::from(pinned);
		if pinned && self.phase != Phase::Idle {
			self.shade(id);
		}
	}

	fn white(&self, id: Id) -> bool {
		let slot = self.slot(id);
		slot[0] != 0 && slot[1] != self.color
	}

	fn shade(&mut self, id: Id) {
		if id == Id::NONE || !self.white(id) {
			return;
		}
		let previous = self.gray;
		let color = self.color;
		let slot = self.slot_mut(id);
		slot[1] = color;
		write_word(slot, 4, previous.0);
		self.gray = id;
		if self.weak_entries != 0
			&& matches!(self.phase, Phase::Ephemeron | Phase::Weak)
		{
			self.ephemeron_changed = true;
		}
	}

	fn trace(&mut self) {
		let id = self.gray;
		self.gray = Id(read_word(self.slot(id), 4));
		let record = self.read(id);
		for (index, edge) in record.edges.into_iter().enumerate() {
			if record.is_strong(index) {
				self.shade(edge);
			}
		}
	}

	fn reclaim(&mut self, id: Id) {
		self.used -= 1;
		self.weak_entries -=
			u32::from(self.slot(id)[0] == Kind::WeakKeyEntry as u8);
		let previous = self.free;
		let slot = self.slot_mut(id);
		slot.fill(0);
		write_word(slot, 4, previous.0);
		self.free = id;
	}

	pub(crate) fn reactions(&self) -> Id {
		self.reactions
	}

	pub(crate) fn attach_reactions(&mut self, queue: Id) -> bool {
		if self.reactions != Id::NONE {
			return false;
		}
		self.reactions = queue;
		self.pin(queue, true);
		true
	}

	pub(crate) fn cleanup(&self) -> Id {
		self.cleanup
	}

	pub(crate) fn realm(&self) -> Id {
		self.realm
	}

	pub(crate) fn attach_realm(&mut self, realm: Id) -> bool {
		if self.realm != Id::NONE {
			return false;
		}
		self.realm = realm;
		self.pin(realm, true);
		true
	}

	pub(crate) fn symbol_registry(&self) -> Id {
		self.symbol_registry
	}

	pub(crate) fn attach_symbol_registry(&mut self, registry: Id) -> bool {
		if self.symbol_registry != Id::NONE {
			return false;
		}
		self.symbol_registry = registry;
		self.pin(registry, true);
		true
	}

	pub(crate) fn attach_cleanup(&mut self, queue: Id) -> bool {
		if self.cleanup != Id::NONE {
			return false;
		}
		self.cleanup = queue;
		self.pin(queue, true);
		true
	}

	fn queue_cleanup(&mut self, target: Id, mut record: Record) {
		let queue_id = self.cleanup;
		let mut queue = self.read(queue_id);
		record.data[0] = crate::finalizer::QUEUED;
		record.edges[0] = Id::NONE;
		self.write(target, record);
		let last = queue.edges[1];
		if last == Id::NONE {
			queue.edges[0] = target;
		} else {
			let mut previous = self.read(last);
			previous.edges[0] = target;
			self.write(last, previous);
		}
		queue.edges[1] = target;
		self.write(queue_id, queue);
	}

	fn process_weak(&mut self, id: Id) {
		let Some(mut record) = self.get(id) else {
			return;
		};
		if record.kind == Kind::WeakKeyEntry {
			let key = record.edges[crate::collection::weak_keys::KEY];
			if key != Id::NONE && self.white(key) {
				crate::collection::weak_keys::remove(self, id, record);
			}
		} else if record.kind == Kind::Weak
			&& record.edges[0] != Id::NONE
			&& self.white(record.edges[0])
		{
			record.edges[0] = Id::NONE;
			self.write(id, record);
		} else if record.kind == Kind::Registration {
			let token = record.edges[1];
			if token != Id::NONE && self.white(token) {
				record.edges[1] = Id::NONE;
				self.write(id, record);
			}
			let target = record.edges[0];
			if record.data[0] == crate::finalizer::REGISTERED
				&& target != Id::NONE
				&& self.white(target)
			{
				if self.white(id) {
					record.edges[0] = Id::NONE;
					self.write(id, record);
				} else {
					self.queue_cleanup(id, record);
				}
			}
		}
	}

	pub(crate) fn is_collecting(&self) -> bool {
		self.phase != Phase::Idle
	}

	pub(crate) fn weak_target_live(&self, target: Id) -> bool {
		target != Id::NONE
			&& (!matches!(self.phase, Phase::Weak | Phase::Sweep)
				|| !self.white(target))
	}

	fn trace_ephemeron(&mut self, record: Record) {
		use crate::collection::weak_keys::{KEY, VALUE};
		if record.kind == Kind::WeakKeyEntry
			&& record.edges[VALUE] != Id::NONE
			&& !self.white(record.edges[KEY])
		{
			self.shade(record.edges[VALUE]);
		}
	}

	fn start_weak_scan(&mut self) {
		self.phase = if self.weak_entries == 0 {
			Phase::Weak
		} else {
			Phase::Ephemeron
		};
		self.cursor = 1;
		self.ephemeron_changed = false;
	}

	/// Inspects at most one slot and its fixed set of edges.
	pub(crate) fn collect_step(&mut self) -> bool {
		if self.phase != Phase::Roots && self.gray != Id::NONE {
			self.trace();
			return false;
		}
		match self.phase {
			Phase::Idle => {
				self.color ^= 1;
				self.phase = Phase::Roots;
				self.cursor = 1;
			}
			Phase::Roots if self.cursor > self.end => {
				self.phase = Phase::Mark;
			}
			Phase::Roots => {
				let id = Id(self.cursor);
				if self.slot(id)[2] != 0 {
					self.shade(id);
				}
				self.cursor += 1;
			}
			Phase::Mark => self.start_weak_scan(),
			Phase::Ephemeron
				if self.cursor > self.end && self.ephemeron_changed =>
			{
				self.start_weak_scan();
			}
			Phase::Ephemeron if self.cursor > self.end => {
				self.phase = Phase::Weak;
				self.cursor = 1;
			}
			Phase::Ephemeron => {
				let id = Id(self.cursor);
				if !self.white(id)
					&& let Some(record) = self.get(id)
				{
					self.trace_ephemeron(record);
				}
				self.cursor += 1;
			}
			Phase::Weak if self.ephemeron_changed => self.start_weak_scan(),
			Phase::Weak if self.cursor > self.end => {
				self.phase = Phase::Sweep;
				self.cursor = 1;
			}
			Phase::Weak => {
				self.process_weak(Id(self.cursor));
				self.cursor += 1;
			}
			Phase::Sweep if self.cursor > self.end => {
				self.phase = Phase::Idle;
				return true;
			}
			Phase::Sweep => {
				let id = Id(self.cursor);
				if self.white(id) {
					self.reclaim(id);
				}
				self.cursor += 1;
			}
		}
		false
	}

	pub(crate) fn image_len(&self) -> usize {
		self.end as usize * SLOT_BYTES
	}

	pub(crate) fn capture(&self, output: &mut [u8]) {
		for (index, slot) in output
			.as_chunks_mut::<SLOT_BYTES>()
			.0
			.iter_mut()
			.enumerate()
		{
			let id = Id(index as u32 + 1);
			slot.fill(0);
			if self.phase == Phase::Sweep
				&& self.white(id)
				&& self.gray == Id::NONE
			{
				continue;
			}
			if let Some(mut record) = self.get(id) {
				if record.kind == Kind::Weak
					&& !self.weak_target_live(record.edges[0])
				{
					record.edges[0] = Id::NONE;
				}
				if matches!(record.kind, Kind::Text | Kind::TextAccess) {
					crate::text::clear_cursor(&mut record);
				}
				if record.kind == Kind::ArrayBuffer {
					crate::buffer::clear_cursor(&mut record);
				}
				if record.kind == Kind::Array {
					record.edges[crate::array::CURSOR] = Id::NONE;
				}
				record.encode(slot);
				slot[2] = self.slot(id)[2];
			}
		}
	}

	pub(crate) fn restore(
		memory: &'mem mut [u8],
		image: &[u8],
		count: u32,
	) -> Result<Self, SnapshotError> {
		let mut heap = Self::new(memory).map_err(SnapshotError::Memory)?;
		if count > heap.limit {
			return Err(SnapshotError::Memory(MemoryError::Exhausted));
		}
		heap.end = count;
		heap.used = count;
		heap.memory[..image.len()].copy_from_slice(image);
		for index in (1..=count).rev() {
			let id = Id(index);
			let slot = heap.slot(id);
			if slot[0] == 0 {
				if slot.iter().any(|&byte| byte != 0) {
					return Err(SnapshotError::Malformed);
				}
				heap.reclaim(id);
				continue;
			}
			let record =
				Record::decode(slot).ok_or(SnapshotError::Malformed)?;
			if slot[1] != 0
				|| slot[2] > 1
				|| slot[3..8] != [0; 5]
				|| record
					.edges
					.iter()
					.any(|&edge| edge != Id::NONE && heap.get(edge).is_none())
			{
				return Err(SnapshotError::Malformed);
			}
			heap.weak_entries += u32::from(record.kind == Kind::WeakKeyEntry);
		}
		Ok(heap)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn ephemeron_marking_restarts_when_a_host_root_changes_during_weak_scan() {
		use crate::collection::{Flavor, weak_keys};
		let mut memory = [0; SLOT_BYTES * 8];
		let mut heap = Heap::new(&mut memory).unwrap();
		let key = heap.allocate(Record::new(Kind::Object)).unwrap();
		let value = heap.allocate(Record::new(Kind::Operand)).unwrap();
		let mut collection = Record::new(Kind::Collection);
		collection.data[0] = Flavor::WeakMap as u8;
		let owner = heap.allocate(collection).unwrap();
		let mut leaf = Record::new(Kind::WeakKeyEntry);
		leaf.edges[weak_keys::KEY] = key;
		leaf.edges[weak_keys::VALUE] = value;
		leaf.edges[4] = owner;
		let leaf = heap.allocate(leaf).unwrap();
		collection.edges[0] = leaf;
		heap.write(owner, collection);
		heap.pin(owner, true);
		while heap.phase != Phase::Weak {
			assert!(!heap.collect_step());
		}
		assert!(heap.white(key));
		assert!(heap.white(value));
		heap.pin(key, true);
		while !heap.collect_step() {}
		assert_eq!(heap.read(leaf).edges[weak_keys::VALUE], value);
		assert!(heap.get(value).is_some());

		heap.pin(key, false);
		while !heap.collect_step() {}
		assert_eq!(heap.read(owner).edges[0], Id::NONE);
		assert!(heap.get(key).is_none());
		assert!(heap.get(value).is_none());
	}

	#[test]
	fn weak_targets_become_inaccessible_before_the_slot_is_cleared() {
		let mut bytes = [0; SLOT_BYTES * 4];
		let mut other = [0; SLOT_BYTES * 4];
		let mut snapshot = [0; SLOT_BYTES * 2];
		let mut heap = Heap::new(&mut bytes).unwrap();
		let target = heap.allocate(Record::new(Kind::Object)).unwrap();
		let mut weak = Record::new(Kind::Weak);
		weak.edges[0] = target;
		let reference = heap.allocate(weak).unwrap();
		heap.pin(reference, true);
		while heap.phase != Phase::Weak {
			assert!(!heap.collect_step());
		}
		assert_eq!(heap.read(reference).edges[0], target);
		assert!(!heap.weak_target_live(target));
		heap.capture(&mut snapshot);
		let restored =
			Heap::restore(&mut other, &snapshot, heap.end()).unwrap();
		assert_eq!(restored.read(reference).edges[0], Id::NONE);
	}

	#[test]
	fn marking_tracks_variable_graphs_and_a_mutated_root() {
		const N: usize = 31;
		for seed in 1..64u32 {
			let mut memory = [0; SLOT_BYTES * N];
			let mut heap = Heap::new(&mut memory).unwrap();
			for _ in 0..N {
				heap.allocate(Record::new(Kind::Object)).unwrap();
			}

			let mut state = seed;
			let mut links = [[0; EDGE_COUNT]; N];
			for (index, outgoing) in links.iter_mut().enumerate() {
				let id = Id::new(index as u32 + 1);
				let mut record = heap.read(id);
				for (edge, target) in outgoing.iter_mut().enumerate().take(2) {
					state =
						state.wrapping_mul(1664525).wrapping_add(1013904223);
					if state & 0x3000 != 0 {
						*target = (state >> 15) % N as u32 + 1;
					}
					record.edges[edge] = Id::new(*target);
				}
				heap.write(id, record);
			}

			heap.pin(Id::new(1), true);
			while heap.phase != Phase::Mark {
				assert!(!heap.collect_step());
			}
			heap.collect_step();
			let target = seed % N as u32 + 1;
			let mut root = heap.read(Id::new(1));
			root.edges[2] = Id::new(target);
			links[0][2] = target;
			heap.write(Id::new(1), root);
			while !heap.collect_step() {}

			let mut reachable = [false; N];
			reachable[0] = true;
			for _ in 0..N {
				for (index, outgoing) in links.iter().enumerate() {
					if reachable[index] {
						for &target in
							outgoing.iter().filter(|&&target| target != 0)
						{
							reachable[target as usize - 1] = true;
						}
					}
				}
			}
			for (index, expected) in reachable.into_iter().enumerate() {
				assert_eq!(
					heap.get(Id::new(index as u32 + 1)).is_some(),
					expected,
					"seed {seed}, node {index}"
				);
			}
		}
	}

	#[test]
	fn snapshots_during_collection_preserve_cleared_weak_edges() {
		let mut memory = [0; SLOT_BYTES * 4];
		let mut restored_memory = [0; SLOT_BYTES * 4];
		let mut image = [0; SLOT_BYTES * 4];
		let mut heap = Heap::new(&mut memory).unwrap();

		let first = heap.allocate(Record::new(Kind::Object)).unwrap();
		let second = heap.allocate(Record::new(Kind::Object)).unwrap();
		let mut weak = Record::new(Kind::Weak);
		weak.edges[0] = first;
		let weak_id = heap.allocate(weak).unwrap();
		heap.pin(weak_id, true);

		let mut garbage = heap.read(second);
		garbage.edges[0] = first;
		heap.write(second, garbage);
		while heap.phase != Phase::Sweep || heap.cursor == 1 {
			assert!(!heap.collect_step());
		}
		assert_eq!(heap.read(weak_id).edges[0], Id::NONE);

		let length = heap.image_len();
		heap.capture(&mut image[..length]);
		let mut restored =
			Heap::restore(&mut restored_memory, &image[..length], heap.end())
				.unwrap();
		assert_eq!(restored.read(weak_id).edges[0], Id::NONE);
		while !restored.collect_step() {}
		assert!(restored.get(weak_id).is_some());
		assert!(restored.get(first).is_none());
		assert!(restored.get(second).is_none());
	}
}
