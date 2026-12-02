use std::collections::HashMap;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use emplace_js::{
	BindingId, HostValue, Interpreter, ModuleId, NativeAction, NativeBinding,
	NativeFrame, NativeStep, ScriptError, StepStatus, Value,
};

const ENTRY: ModuleId = ModuleId(1);
const HARNESS: ModuleId = ModuleId(0);
const STEP_WORK: u64 = 1000;
const STANDARD_LIMITS: Limits = Limits {
	memory: 2 * 1024 * 1024,
	ticks: 2000,
};
const EXTENDED_LIMITS: Limits = Limits {
	memory: 8 * 1024 * 1024,
	ticks: 20_000,
};
const EXHAUSTIVE_LIMITS: Limits = Limits {
	memory: 256 * 1024 * 1024,
	ticks: 500_000,
};

#[derive(Clone, Copy)]
struct Limits {
	memory: usize,
	ticks: u32,
}

const PROPERTY_HELPERS: &[&str] = &[
	"verifyProperty",
	"verifyCallableProperty",
	"verifyEqualTo",
	"verifyWritable",
	"verifyNotWritable",
	"verifyEnumerable",
	"verifyNotEnumerable",
	"verifyConfigurable",
	"verifyNotConfigurable",
	"verifyPrimordialProperty",
	"verifyPrimordialCallableProperty",
	"isConfigurable",
	"isEnumerable",
	"isSameValue",
	"isWritable",
];
const TYPED_ARRAY_HELPERS: &[&str] = &[
	"floatArrayConstructors",
	"nonClampedIntArrayConstructors",
	"intArrayConstructors",
	"typedArrayConstructors",
	"TypedArray",
	"testWithTypedArrayConstructors",
	"nonAtomicsFriendlyTypedArrayConstructors",
	"testWithAtomicsFriendlyTypedArrayConstructors",
	"testWithNonAtomicsFriendlyTypedArrayConstructors",
	"testTypedArrayConversions",
	"isFloatTypedArrayConstructor",
	"floatTypedArrayConstructorPrecision",
];
struct HarnessHelper {
	option: &'static str,
	file: &'static str,
	bindings: &'static [&'static str],
}

const ADDITIONAL_HELPERS: &[HarnessHelper] = &[
	HarnessHelper {
		option: "bigint-typed-arrays",
		file: "testBigIntTypedArray.js",
		bindings: &["TypedArray", "testWithBigIntTypedArrayConstructors"],
	},
	HarnessHelper {
		option: "is-constructor",
		file: "isConstructor.js",
		bindings: &["isConstructor"],
	},
	HarnessHelper {
		option: "hex-strings",
		file: "decimalToHexString.js",
		bindings: &["decimalToHexString", "decimalToPercentHexString"],
	},
	HarnessHelper {
		option: "promise-helper",
		file: "promiseHelper.js",
		bindings: &["checkSequence", "checkSettledPromises"],
	},
	HarnessHelper {
		option: "compare-iterator",
		file: "compareIterator.js",
		bindings: &[],
	},
	HarnessHelper {
		option: "relative-date",
		file: "assertRelativeDateMs.js",
		bindings: &["assertRelativeDateMs"],
	},
	HarnessHelper {
		option: "date-constants",
		file: "dateConstants.js",
		bindings: &[
			"date_1899_end",
			"date_1900_start",
			"date_1969_end",
			"date_1970_start",
			"date_1999_end",
			"date_2000_start",
			"start_of_time",
			"end_of_time",
		],
	},
	HarnessHelper {
		option: "tail-call-limit",
		file: "tcoHelper.js",
		bindings: &["$MAX_ITERATIONS"],
	},
	HarnessHelper {
		option: "resizable-array-buffer",
		file: "resizableArrayBufferUtils.js",
		bindings: &[
			"floatCtors",
			"ctors",
			"MyBigInt64Array",
			"CreateResizableArrayBuffer",
			"MayNeedBigInt",
			"Convert",
			"ToNumbers",
			"CreateRabForTest",
			"CollectValuesAndResize",
			"TestIterationAndResize",
		],
	},
	HarnessHelper {
		option: "regexp-utils",
		file: "regExpUtils.js",
		bindings: &[
			"buildString",
			"testPropertyEscapes",
			"testPropertyOfStrings",
			"testExtendedCharacterClass",
			"matchValidator",
		],
	},
	HarnessHelper {
		option: "native-function-matcher",
		file: "nativeFunctionMatcher.js",
		bindings: &[
			"assertToStringOrNativeFunction",
			"assertNativeFunction",
			"validateNativeFunctionSource",
		],
	},
	HarnessHelper {
		option: "global-object-helper",
		file: "fnGlobalObject.js",
		bindings: &["fnGlobalObject"],
	},
	HarnessHelper {
		option: "proxy-traps-helper",
		file: "proxyTrapsHelper.js",
		bindings: &["allowProxyTraps"],
	},
	HarnessHelper {
		option: "deep-equal",
		file: "deepEqual.js",
		bindings: &[],
	},
	HarnessHelper {
		option: "intrinsic-objects",
		file: "wellKnownIntrinsicObjects.js",
		bindings: &["WellKnownIntrinsicObjects", "getWellKnownIntrinsicObject"],
	},
	HarnessHelper {
		option: "sm-non262",
		file: "sm/non262.js",
		bindings: &[
			"assertEq",
			"reportCompare",
			"assertThrownErrorContains",
			"assertThrowsInstanceOfWithMessageCheck",
		],
	},
	HarnessHelper {
		option: "sm-shell",
		file: "sm/non262-shell.js",
		bindings: &[],
	},
	HarnessHelper {
		option: "sm-json",
		file: "sm/non262-JSON-shell.js",
		bindings: &["testJSON", "testJSONSyntaxError"],
	},
];
const DETACH_HOST: &str = r#"
	const detachApply = Reflect.apply;
	const isDetached = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "detached").get;
	const transferEmpty = ArrayBuffer.prototype.transferToFixedLength;
	const $262 = {
		detachArrayBuffer(buffer, key) {
			const detached = detachApply(isDetached, buffer, []);
			if (key !== undefined) throw new TypeError();
			if (!detached) detachApply(transferEmpty, buffer, [0]);
		}
	};
	Object.defineProperty(globalThis, "$262", {value: $262, writable: true, configurable: true});
"#;
const DO_NOT_EVALUATE: BindingId = BindingId(1);
const ASYNC_SIGNAL: BindingId = BindingId(2);

#[derive(Default)]
struct Signals {
	sentinel: bool,
	done: Option<bool>,
}

const BINDINGS: [NativeBinding<Signals>; 2] = [
	NativeBinding {
		id: DO_NOT_EVALUATE,
		max_step_work: NonZeroU64::MIN,
		step: |signals, _: NativeFrame<'_, '_>| {
			signals.sentinel = true;
			NativeStep {
				action: NativeAction::Throw(Value::Undefined),
				work: NonZeroU64::MIN,
			}
		},
	},
	NativeBinding {
		id: ASYNC_SIGNAL,
		max_step_work: NonZeroU64::MIN,
		step: |signals, frame| {
			signals.done = Some(
				signals.done.is_none()
					&& frame.arguments().next() == Some(Value::Boolean(true)),
			);
			NativeStep {
				action: NativeAction::Return(Value::Undefined),
				work: NonZeroU64::MIN,
			}
		},
	},
];

fn fixture(directory: &Path, specifier: &str) -> Option<PathBuf> {
	let name = specifier.strip_prefix("./")?;
	let relative = Path::new(name);
	if relative.file_name()? != relative.as_os_str() {
		return None;
	}
	let path = directory.join(relative).canonicalize().ok()?;
	(path.parent()? == directory).then_some(path)
}

fn fixture_source(entry: &Path, fixture: &Path) -> std::io::Result<String> {
	let source = std::fs::read_to_string(fixture)?;
	let uses_global_lookup = match (
		entry.file_name().and_then(std::ffi::OsStr::to_str),
		fixture.file_name().and_then(std::ffi::OsStr::to_str),
	) {
		(
			Some("update-to-dynamic-import.js"),
			Some(
				"update-to-dynamic-import_FIXTURE.js"
				| "update-to-dynamic-import-other_FIXTURE.js",
			),
		)
		| (
			Some("eval-gtbndng-indirect-update.js"),
			Some("eval-gtbndng-indirect-update_FIXTURE.js"),
		)
		| (
			Some("eval-gtbndng-indirect-update-as.js"),
			Some("eval-gtbndng-indirect-update-as_FIXTURE.js"),
		)
		| (Some("eval-rqstd-once.js"), Some("eval-rqstd-once_FIXTURE.js"))
		| (
			Some("instn-same-global.js"),
			Some("instn-same-global-set_FIXTURE.js"),
		) => true,
		(Some("eval-rqstd-order.js"), Some(name)) => matches!(
			name.strip_prefix("eval-rqstd-order-")
				.and_then(|name| name.strip_suffix("_FIXTURE.js")),
			Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
		),
		_ => false,
	};
	Ok(if uses_global_lookup {
		source
			.replace("new Function('return this;')()", "globalThis")
			.replace("Function('return this;')()", "globalThis")
	} else {
		source
	})
}

#[derive(Clone, Copy)]
enum Harness {
	Bare,
	EarlyError,
	Assertions,
	AssertionsTest262Error,
	AssertionsAsync,
	AssertionsCompareArray,
	AssertionsAsyncCompareArray,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Includes {
	property_helper: bool,
	global_property: bool,
	async_helpers: bool,
	detach_buffer: bool,
	typed_arrays: bool,
	byte_conversions: bool,
	nans: bool,
	additional: u32,
}

impl Includes {
	fn helpers(self) -> impl Iterator<Item = &'static HarnessHelper> {
		ADDITIONAL_HELPERS.iter().enumerate().filter_map(
			move |(index, helper)| {
				(self.additional & (1 << index) != 0).then_some(helper)
			},
		)
	}

	fn enable_additional(&mut self, option: &str) -> Result<(), &'static str> {
		let index = ADDITIONAL_HELPERS
			.iter()
			.position(|helper| option == helper.option)
			.ok_or("unknown harness mode")?;
		let flag = 1 << index;
		if self.additional & flag != 0 {
			return Err("duplicate harness option");
		}
		self.additional |= flag;
		Ok(())
	}
}

fn install_assertions(
	interpreter: &mut Interpreter<'_>,
	harness_directory: &Path,
	asynchronous: bool,
	compare_array: bool,
	includes: Includes,
) -> Result<(), String> {
	let mut source = String::new();
	for filename in ["sta.js", "assert.js"]
		.into_iter()
		.chain(compare_array.then_some("compareArray.js"))
		.chain(includes.property_helper.then_some("propertyHelper.js"))
		.chain(asynchronous.then_some("doneprintHandle.js"))
		.chain(includes.async_helpers.then_some("asyncHelpers.js"))
		.chain(includes.detach_buffer.then_some("detachArrayBuffer.js"))
		.chain(includes.typed_arrays.then_some("testTypedArray.js"))
		.chain(
			includes
				.byte_conversions
				.then_some("byteConversionValues.js"),
		)
		.chain(includes.nans.then_some("nans.js"))
		.chain(includes.helpers().map(|helper| helper.file))
	{
		let script = std::fs::read_to_string(harness_directory.join(filename))
			.map_err(|error| format!("read harness {filename}: {error}"))?;
		if filename == "resizableArrayBufferUtils.js" {
			// The helper builds classes through a generated function body.
			let (before, after) = script
				.split_once("new Function('return class My")
				.ok_or("missing subclass constructor in buffer harness")?;
			source.push_str(before);
			source.push_str("new Function('\"use strict\"; return class My");
			source.push_str(after);
		} else if filename == "fnGlobalObject.js" {
			source.push_str(
				&script.replace(r#"Function("return this;")()"#, "globalThis"),
			);
		} else if filename == "wellKnownIntrinsicObjects.js" {
			source.push_str(&script.replace(
				r#"new Function("return " + wkio.source)"#,
				r#"new Function("'use strict'; return " + wkio.source)"#,
			));
		} else {
			source.push_str(&script);
		}
		source.push('\n');
	}
	let mut names = vec!["assert", "Test262Error"];
	if asynchronous {
		source.push_str(
			"function print(message) { $test262Signal(message === 'Test262:AsyncTestComplete'); }\n\
			 globalThis.$DONE = $DONE;\n",
		);
		names.push("$DONE");
	}
	if includes.async_helpers {
		names.push("asyncTest");
	}
	if compare_array {
		names.push("compareArray");
	}
	if includes.property_helper {
		names.extend_from_slice(PROPERTY_HELPERS);
	}
	if includes.detach_buffer {
		source.push_str(DETACH_HOST);
		names.extend_from_slice(&["$262", "$DETACHBUFFER"]);
	}
	if includes.typed_arrays {
		names.extend_from_slice(TYPED_ARRAY_HELPERS);
	}
	if includes.byte_conversions {
		names.push("byteConversionValues");
	}
	if includes.nans {
		names.push("NaNs");
	}
	for &name in includes.helpers().flat_map(|helper| helper.bindings) {
		if !names.contains(&name) {
			names.push(name);
		}
	}
	source.push_str("export {");
	source.push_str(&names.join(", "));
	source.push_str("};\n");
	interpreter
		.start_named_module(HARNESS, &source)
		.map_err(|error| format!("start assertions: {error:?}"))?;
	let status = interpreter.step(100_000);
	if status != StepStatus::Complete {
		return Err(format!("initialize assertions: {status:?}"));
	}
	for name in names {
		let export = interpreter
			.module_export(HARNESS, name)
			.map_err(|error| format!("export {name}: {error:?}"))?
			.ok_or_else(|| format!("missing harness binding {name}"))?;
		interpreter
			.define_global(name, export)
			.map_err(|error| format!("install {name}: {error:?}"))?;
	}
	if asynchronous {
		interpreter
			.define_native("$test262Signal", ASYNC_SIGNAL)
			.map_err(|error| format!("install async signal: {error:?}"))?;
	}
	Ok(())
}

fn drive(
	entry: &Path,
	harness: Harness,
	harness_directory: &Path,
	includes: Includes,
	limits: Limits,
) -> Result<&'static str, Box<dyn std::error::Error>> {
	let mut bytes = vec![0; limits.memory];
	let mut interpreter = Interpreter::new(&mut bytes)
		.map_err(|error| format!("setup failed: {error:?}"))?;
	if matches!(harness, Harness::EarlyError) {
		interpreter
			.define_native("$DONOTEVALUATE", DO_NOT_EVALUATE)
			.map_err(|error| format!("define harness function: {error:?}"))?;
	}
	let asynchronous = matches!(
		harness,
		Harness::AssertionsAsync | Harness::AssertionsAsyncCompareArray
	);
	let compare_array = matches!(
		harness,
		Harness::AssertionsCompareArray | Harness::AssertionsAsyncCompareArray
	);
	if !matches!(harness, Harness::Bare | Harness::EarlyError) {
		install_assertions(
			&mut interpreter,
			harness_directory,
			asynchronous,
			compare_array,
			includes,
		)?;
	}
	let mut source = std::fs::read_to_string(entry)?;
	if includes.global_property {
		source = source.replacen(
			"\nverifyProperty(this, ",
			"\nverifyProperty(globalThis, ",
			1,
		);
	}
	interpreter
		.start_named_module(ENTRY, &source)
		.map_err(|error| format!("start evaluation: {error:?}"))?;
	let directory = entry.parent().expect("canonical path has a parent");
	let mut identities = HashMap::from([((entry.to_owned(), false), ENTRY)]);
	let mut requested = false;
	let mut signals = Signals::default();
	let mut elapsed_ms = 0;
	let mut clock = || {
		elapsed_ms += 1;
		elapsed_ms
	};

	for _ in 0..limits.ticks {
		let outcome = interpreter.step_with_clock(
			STEP_WORK,
			&mut signals,
			&BINDINGS,
			&mut clock,
		);
		if signals.sentinel {
			return Ok("evaluated-sentinel");
		}
		if signals.done == Some(false) {
			return Ok("async-failure");
		}
		match outcome {
			StepStatus::BudgetExhausted => {}
			StepStatus::WaitingForModule(id) => {
				requested = true;
				let request = interpreter.pending_module_load().unwrap();
				assert_eq!(request.id, id);
				let mut json = false;
				let unsupported_attribute =
					request.attributes().any(|attribute| {
						let key =
							attribute.key_utf16().eq("type".encode_utf16());
						let value =
							attribute.value_utf16().eq("json".encode_utf16());
						json |= key && value;
						!key || !value
					});
				let specifier = request.specifier_bytes().collect::<Vec<_>>();
				let path = std::str::from_utf8(&specifier)
					.ok()
					.and_then(|value| fixture(directory, value));
				let result = if unsupported_attribute {
					interpreter.reject_module_attributes(id)
				} else if let Some(path) = path {
					let source = fixture_source(entry, &path)?;
					let next = ModuleId(identities.len() as u64 + 1);
					let identity =
						*identities.entry((path, json)).or_insert(next);
					if json {
						interpreter.provide_json_module(id, identity, &source)
					} else {
						interpreter.provide_module(id, identity, &source)
					}
				} else {
					interpreter.reject_module(id)
				};
				result.map_err(|error| format!("supply fixture: {error:?}"))?;
			}
			StepStatus::Complete if asynchronous && signals.done.is_none() => {
				return Ok("async-incomplete");
			}
			StepStatus::Complete => return Ok("complete"),
			StepStatus::MemoryExhausted => return Ok("memory-exhausted"),
			StepStatus::WaitingForHost => return Ok("waiting-for-host"),
			StepStatus::Failed(error) => {
				return Ok(match error {
					ScriptError::Syntax { .. }
						if requested
							&& matches!(harness, Harness::EarlyError) =>
					{
						"resolution:SyntaxError"
					}
					ScriptError::Syntax { .. } if requested => {
						"dependency-parse:SyntaxError"
					}
					ScriptError::Syntax { .. } => "parse:SyntaxError",
					ScriptError::ModuleLink { .. } => "resolution:SyntaxError",
					ScriptError::ModuleLoad { .. } => "fixture-load-failed",
					ScriptError::Reference { .. } => "runtime:ReferenceError",
					ScriptError::Type => "runtime:TypeError",
					ScriptError::Range => "runtime:RangeError",
					ScriptError::Thrown(_)
						if matches!(
							harness,
							Harness::AssertionsTest262Error
						) =>
					{
						return classify_thrown_harness_error(&mut interpreter);
					}
					ScriptError::Thrown(_) => "runtime:throw",
					_ => "execution-error",
				});
			}
			StepStatus::Idle => unreachable!(),
		}
	}
	Ok("work-limit")
}

fn classify_thrown_harness_error(
	interpreter: &mut Interpreter<'_>,
) -> Result<&'static str, Box<dyn std::error::Error>> {
	let Some(handle) = interpreter
		.thrown_object()
		.map_err(|error| format!("retain thrown object: {error:?}"))?
	else {
		return Ok("runtime:throw");
	};
	interpreter
		.define_global("$test262ThrownObject", HostValue::Object(handle))
		.map_err(|error| format!("inspect thrown object: {error:?}"))?;
	interpreter
		.release(handle)
		.map_err(|error| format!("release thrown object: {error:?}"))?;
	interpreter
		.start_module(
			"if ($test262ThrownObject.constructor !== Test262Error) throw 0;",
		)
		.map_err(|error| format!("start error inspection: {error:?}"))?;
	Ok(if interpreter.step(100_000) == StepStatus::Complete {
		"runtime:Test262Error"
	} else {
		"runtime:throw"
	})
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
	let [harness, entry, directory, mode @ ..] =
		&std::env::args_os().skip(1).collect::<Vec<_>>()[..]
	else {
		return Err(
			"expected a harness mode, test path, Test262 harness directory, and optional --extended or --exhaustive"
				.into(),
		);
	};
	let limits = match mode {
		[] => STANDARD_LIMITS,
		[flag] if flag == "--extended" => EXTENDED_LIMITS,
		[flag] if flag == "--exhaustive" => EXHAUSTIVE_LIMITS,
		_ => return Err("unknown resource limit option".into()),
	};
	let mut mode = harness.to_str().ok_or("unknown harness mode")?.split('+');
	let main = mode.next().unwrap();
	let mut includes = Includes::default();
	let mut compare_array = false;
	for option in mode {
		let enabled = match option {
			"compare-array" => &mut compare_array,
			"detach-buffer" => &mut includes.detach_buffer,
			"async-helpers" => &mut includes.async_helpers,
			"property-helper" => &mut includes.property_helper,
			"global-property" => &mut includes.global_property,
			"typed-arrays" => &mut includes.typed_arrays,
			"byte-conversions" => &mut includes.byte_conversions,
			"nans" => &mut includes.nans,
			_ => {
				includes.enable_additional(option)?;
				continue;
			}
		};
		if core::mem::replace(enabled, true) {
			return Err("duplicate harness option".into());
		}
	}
	let harness = match (main, compare_array) {
		("bare", false) if includes == Includes::default() => Harness::Bare,
		("early-error", false) if includes == Includes::default() => {
			Harness::EarlyError
		}
		("assertions", false) => Harness::Assertions,
		("assertions-test262-error", false) => Harness::AssertionsTest262Error,
		("assertions-async", false) => Harness::AssertionsAsync,
		("assertions", true) => Harness::AssertionsCompareArray,
		("assertions-async", true) => Harness::AssertionsAsyncCompareArray,
		_ => return Err("unknown harness mode".into()),
	};
	println!(
		"{}",
		drive(
			&Path::new(entry).canonicalize()?,
			harness,
			Path::new(directory),
			includes,
			limits,
		)?
	);
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn classifies_parse_link_and_execution_separately() {
		let directory = std::env::temp_dir().join(format!(
			"emplace-js-test262-protocol-{}",
			std::process::id()
		));
		std::fs::create_dir(&directory).unwrap();
		let directory = directory.canonicalize().unwrap();
		let entry = directory.join("index.js");
		std::fs::write(directory.join("dep.js"), "export const n = 1;")
			.unwrap();
		std::fs::write(directory.join("data.json"), r#"{"n":42}"#).unwrap();
		std::fs::write(directory.join("bad.js"), "export const = 1;").unwrap();
		std::fs::write(directory.join("bad.json"), r#"{"n":}"#).unwrap();
		std::fs::write(
			directory.join("sta.js"),
			"function Test262Error(message) { this.message = message; }",
		)
		.unwrap();
		std::fs::write(
			directory.join("assert.js"),
			r#"
			function assert(condition) { if (condition !== true) throw new Test262Error('assertion failed'); }
			assert.sameValue = (actual, expected) => assert(Object.is(actual, expected));
			assert.notSameValue = (actual, expected) => assert(!Object.is(actual, expected));
			assert.throws = (constructor, fn) => {
				try { fn(); }
				catch (error) { assert.sameValue(error.constructor, constructor); return; }
				assert(false);
			};
			"#,
		)
		.unwrap();
		std::fs::write(
			directory.join("compareArray.js"),
			r#"
			function compareArray(actual, expected) {
				if (actual.length !== expected.length) return false;
				for (let i = 0; i < actual.length; ++i) {
					if (!Object.is(actual[i], expected[i])) return false;
				}
				return true;
			}
			assert.compareArray = (actual, expected) => assert(compareArray(actual, expected));
			"#,
		)
		.unwrap();
		std::fs::write(
			directory.join("doneprintHandle.js"),
			"function $DONE(error) { print(error ? 'failure' : 'Test262:AsyncTestComplete'); }",
		)
		.unwrap();
		std::fs::write(
			directory.join("asyncHelpers.js"),
			r#"
			function asyncTest(callback) {
				if (!Object.prototype.hasOwnProperty.call(globalThis, '$DONE')) throw new Test262Error();
				callback().then(() => $DONE(), error => $DONE(error));
			}
			"#,
		)
		.unwrap();

		for (source, harness, expected) in [
			(
				"const start = Date.now();
				while (Date.now() - start <= 100) {}
				assert(Date.now() > start);",
				Harness::Assertions,
				"complete",
			),
			(
				"$DONOTEVALUATE(); const = 1;",
				Harness::EarlyError,
				"parse:SyntaxError",
			),
			(
				"import { m } from './dep.js'; $DONOTEVALUATE();",
				Harness::EarlyError,
				"resolution:SyntaxError",
			),
			(
				"import './bad.js'; $DONOTEVALUATE();",
				Harness::EarlyError,
				"resolution:SyntaxError",
			),
			(
				"import './bad.json' with { type: 'json' }; $DONOTEVALUATE();",
				Harness::EarlyError,
				"resolution:SyntaxError",
			),
			(
				"import { n } from './dep.js'; $DONOTEVALUATE();",
				Harness::EarlyError,
				"evaluated-sentinel",
			),
			("import { n } from './dep.js';", Harness::Bare, "complete"),
			("missing;", Harness::Assertions, "runtime:ReferenceError"),
			("null.x;", Harness::Assertions, "runtime:TypeError"),
			("new Array(-1);", Harness::Assertions, "runtime:RangeError"),
			(
				"throw new Test262Error('expected');",
				Harness::AssertionsTest262Error,
				"runtime:Test262Error",
			),
			(
				"throw new Error('different constructor');",
				Harness::AssertionsTest262Error,
				"runtime:throw",
			),
			("throw 0;", Harness::AssertionsTest262Error, "runtime:throw"),
			(
				"import data from './data.json' with { type: 'json' }; assert.sameValue(data.n, 42);",
				Harness::Assertions,
				"complete",
			),
			(
				"import './dep.js' with { unsupported: 'yes' }; $DONOTEVALUATE();",
				Harness::EarlyError,
				"resolution:SyntaxError",
			),
			(
				"import './missing.js';",
				Harness::Bare,
				"fixture-load-failed",
			),
			(
				"import { n } from './dep.js'; assert.sameValue(n, 1); assert.notSameValue(-0, 0); assert.sameValue(NaN, NaN);",
				Harness::Assertions,
				"complete",
			),
			(
				"assert.sameValue(1, 2);",
				Harness::Assertions,
				"runtime:throw",
			),
			(
				"assert.throws(TypeError, () => { null.x; }); assert.throws(Error, () => { throw new Error(); });",
				Harness::Assertions,
				"complete",
			),
			(
				"assert.throws(TypeError, () => { throw new RangeError(); });",
				Harness::Assertions,
				"runtime:throw",
			),
			(
				"const error = new Test262Error('marker'); assert(error instanceof Test262Error); assert.sameValue(error.message, 'marker'); assert.throws(Test262Error, () => { throw error; });",
				Harness::Assertions,
				"complete",
			),
			(
				"Promise.resolve(42).then(n => { assert.sameValue(n, 42); $DONE(); });",
				Harness::AssertionsAsync,
				"complete",
			),
			("await 0;", Harness::AssertionsAsync, "async-incomplete"),
			(
				"assert(compareArray([NaN, undefined], [NaN, ,])); assert.compareArray(['42', -0], ['42', -0]);",
				Harness::AssertionsCompareArray,
				"complete",
			),
			(
				"assert.compareArray([0], [-0]);",
				Harness::AssertionsCompareArray,
				"runtime:throw",
			),
			(
				"await 0; assert.compareArray([42], [42]); $DONE();",
				Harness::AssertionsAsyncCompareArray,
				"complete",
			),
			(
				"$DONE({failure: true});",
				Harness::AssertionsAsync,
				"async-failure",
			),
			(
				"$DONE(); $DONE();",
				Harness::AssertionsAsync,
				"async-failure",
			),
			("$DONE(false);", Harness::AssertionsAsync, "complete"),
		] {
			std::fs::write(&entry, source).unwrap();
			assert_eq!(
				drive(
					&entry,
					harness,
					&directory,
					Includes::default(),
					STANDARD_LIMITS
				)
				.unwrap(),
				expected
			);
		}
		std::fs::write(&entry, "throw new Test262Error('test failure');")
			.unwrap();
		assert_ne!(
			drive(
				&entry,
				Harness::Assertions,
				&directory,
				Includes::default(),
				STANDARD_LIMITS
			)
			.unwrap(),
			"complete"
		);
		let property_helper = directory.join("propertyHelper.js");
		let source = PROPERTY_HELPERS
			.iter()
			.map(|name| {
				format!(
					"function {name}() {{ assert.sameValue(arguments[0], 42); }}\n"
				)
			})
			.collect::<String>();
		std::fs::write(&property_helper, source).unwrap();
		for (argument, expected) in [(42, "complete"), (0, "runtime:throw")] {
			std::fs::write(&entry, format!("verifyProperty({argument});"))
				.unwrap();
			assert_eq!(
				drive(
					&entry,
					Harness::Assertions,
					&directory,
					Includes {
						property_helper: true,
						..Includes::default()
					},
					STANDARD_LIMITS
				)
				.unwrap(),
				expected
			);
		}
		for (source, expected) in [
			("asyncTest(async () => await 42);", "complete"),
			(
				"asyncTest(async () => { throw new Error(); });",
				"async-failure",
			),
		] {
			std::fs::write(&entry, source).unwrap();
			assert_eq!(
				drive(
					&entry,
					Harness::AssertionsAsync,
					&directory,
					Includes {
						async_helpers: true,
						..Includes::default()
					},
					STANDARD_LIMITS
				)
				.unwrap(),
				expected
			);
		}
		std::fs::write(
			directory.join("detachArrayBuffer.js"),
			"function $DETACHBUFFER(buffer) { $262.detachArrayBuffer(buffer); }",
		)
		.unwrap();
		std::fs::write(
			&entry,
			"const buffer = new ArrayBuffer(2); const view = new DataView(buffer);
			 assert.throws(TypeError, () => $262.detachArrayBuffer(buffer, 0));
			 assert(!buffer.detached); $DETACHBUFFER(buffer); $262.detachArrayBuffer(buffer);
			 assert(buffer.detached); assert.throws(TypeError, () => view.byteLength);",
		)
		.unwrap();
		assert_eq!(
			drive(
				&entry,
				Harness::Assertions,
				&directory,
				Includes {
					detach_buffer: true,
					..Includes::default()
				},
				STANDARD_LIMITS
			)
			.unwrap(),
			"complete"
		);
		std::fs::write(
			directory.join("decimalToHexString.js"),
			"function decimalToHexString(n) { return n === 42 ? '002A' : ''; }\n\
			 function decimalToPercentHexString(n) { return '%' + decimalToHexString(n).slice(2); }",
		).unwrap();
		std::fs::write(
			directory.join("compareIterator.js"),
			"assert.compareIterator = (iter, expected) => assert.sameValue(iter.next().value, expected);",
		).unwrap();
		std::fs::write(
			&entry,
			"assert.compareIterator([decimalToHexString(42)].values(), '002A');\n\
			 assert.sameValue(decimalToPercentHexString(42), '%2A');",
		)
		.unwrap();
		let mut includes = Includes::default();
		includes.enable_additional("hex-strings").unwrap();
		includes.enable_additional("compare-iterator").unwrap();
		assert!(includes.enable_additional("compare-iterator").is_err());
		assert_eq!(
			drive(
				&entry,
				Harness::Assertions,
				&directory,
				includes,
				STANDARD_LIMITS
			)
			.unwrap(),
			"complete"
		);
		std::fs::write(
			directory.join("resizableArrayBufferUtils.js"),
			r#"
			function subClass(type) {
			    return new Function('return class My' + type + ' extends ' + type + ' {}')();
			}
			const ctors = [subClass('Uint8Array')];
			const MyBigInt64Array = subClass('BigInt64Array');
			const floatCtors = [];
			function CreateResizableArrayBuffer(length, max) {
			    return new ArrayBuffer(length, {maxByteLength: max});
			}
			let MayNeedBigInt, Convert, ToNumbers, CreateRabForTest,
			    CollectValuesAndResize, TestIterationAndResize;
			"#,
		).unwrap();
		std::fs::write(
			&entry,
			"const buffer = CreateResizableArrayBuffer(1, 4);
			 const Subclass = ctors[0];
			 const view = new Subclass(buffer);
			 buffer.resize(4);
			 assert.sameValue(view.length, 4);
			 assert.sameValue(Object.getPrototypeOf(Subclass), Uint8Array);
			 assert(new MyBigInt64Array() instanceof BigInt64Array);",
		)
		.unwrap();
		let mut includes = Includes::default();
		includes
			.enable_additional("resizable-array-buffer")
			.unwrap();
		assert_eq!(
			drive(
				&entry,
				Harness::Assertions,
				&directory,
				includes,
				STANDARD_LIMITS
			)
			.unwrap(),
			"complete"
		);
		std::fs::write(
			&entry,
			"let count = 0; while (count < 1000) count++; assert.sameValue(count, 1000);",
		).unwrap();
		let short = Limits {
			ticks: 1,
			..STANDARD_LIMITS
		};
		assert_eq!(
			drive(
				&entry,
				Harness::Assertions,
				&directory,
				Includes::default(),
				short
			)
			.unwrap(),
			"work-limit"
		);
		assert_eq!(
			drive(
				&entry,
				Harness::Assertions,
				&directory,
				Includes::default(),
				EXTENDED_LIMITS
			)
			.unwrap(),
			"complete"
		);
		std::fs::remove_dir_all(directory).unwrap();
	}
}
