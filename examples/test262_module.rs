use std::collections::HashMap;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use emplace_js::{
	BindingId, Interpreter, ModuleId, NativeAction, NativeBinding, NativeFrame,
	NativeStep, ScriptError, StepStatus, Value,
};

const ENTRY: ModuleId = ModuleId(1);
const HARNESS: ModuleId = ModuleId(0);
const ASSERTIONS: &str = r#"
	function fail() { throw 0; }
	function same(left, right) {
		if (left !== right) return left !== left && right !== right;
		if (left !== 0) return true;
		return 1 / left === 1 / right;
	}
	export function assert(condition) { if (condition !== true) fail(); }
	assert._isSameValue = same;
	assert.sameValue = (actual, expected) => { if (!same(actual, expected)) fail(); };
	assert.notSameValue = (actual, unexpected) => { if (same(actual, unexpected)) fail(); };
"#;
const DO_NOT_EVALUATE: BindingId = BindingId(1);
const BINDINGS: [NativeBinding<bool>; 1] = [NativeBinding {
	id: DO_NOT_EVALUATE,
	max_step_work: NonZeroU64::MIN,
	step: |executed, _: NativeFrame<'_, '_>| {
		*executed = true;
		NativeStep {
			action: NativeAction::Throw(Value::Undefined),
			work: NonZeroU64::MIN,
		}
	},
}];

fn fixture(directory: &Path, specifier: &str) -> Option<PathBuf> {
	let name = specifier.strip_prefix("./")?;
	let relative = Path::new(name);
	if relative.file_name()? != relative.as_os_str() {
		return None;
	}
	let path = directory.join(relative).canonicalize().ok()?;
	(path.parent()? == directory).then_some(path)
}

#[derive(Clone, Copy)]
enum Harness {
	Bare,
	EarlyError,
	Assertions,
}

fn install_assertions(interpreter: &mut Interpreter<'_>) -> Result<(), String> {
	interpreter
		.start_named_module(HARNESS, ASSERTIONS)
		.map_err(|error| format!("start assertions: {error:?}"))?;
	let status = interpreter.step(10_000);
	if status != StepStatus::Complete {
		return Err(format!("initialize assertions: {status:?}"));
	}
	let assert = interpreter
		.module_export(HARNESS, "assert")
		.map_err(|error| format!("export assertions: {error:?}"))?
		.ok_or("missing assertion function")?;
	interpreter
		.define_global("assert", assert)
		.map_err(|error| format!("install assertions: {error:?}"))?;
	Ok(())
}

fn drive(
	entry: &Path,
	harness: Harness,
) -> Result<&'static str, Box<dyn std::error::Error>> {
	let mut bytes = vec![0; 2 * 1024 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes)
		.map_err(|error| format!("setup failed: {error:?}"))?;
	if matches!(harness, Harness::EarlyError) {
		interpreter
			.define_native("$DONOTEVALUATE", DO_NOT_EVALUATE)
			.map_err(|error| format!("define harness function: {error:?}"))?;
	}
	if matches!(harness, Harness::Assertions) {
		install_assertions(&mut interpreter)?;
	}
	let source = std::fs::read_to_string(entry)?;
	interpreter
		.start_named_module(ENTRY, &source)
		.map_err(|error| format!("start evaluation: {error:?}"))?;
	let directory = entry.parent().expect("canonical path has a parent");
	let mut identities = HashMap::from([(entry.to_owned(), ENTRY)]);
	let mut requested = false;
	let mut evaluated_sentinel = false;

	for _ in 0..2000 {
		let outcome =
			interpreter.step_with(1000, &mut evaluated_sentinel, &BINDINGS);
		if evaluated_sentinel {
			return Ok("evaluated-sentinel");
		}
		match outcome {
			StepStatus::BudgetExhausted => {}
			StepStatus::WaitingForModule(id) => {
				requested = true;
				let request = interpreter.pending_module_load().unwrap();
				assert_eq!(request.id, id);
				let specifier = request.specifier_bytes().collect::<Vec<_>>();
				let path = std::str::from_utf8(&specifier)
					.ok()
					.and_then(|value| fixture(directory, value));
				let result = if let Some(path) = path {
					let source = std::fs::read_to_string(&path)?;
					let next = ModuleId(identities.len() as u64 + 1);
					let identity = *identities.entry(path).or_insert(next);
					interpreter.provide_module(id, identity, &source)
				} else {
					interpreter.reject_module(id)
				};
				result.map_err(|error| format!("supply fixture: {error:?}"))?;
			}
			StepStatus::Complete => return Ok("complete"),
			StepStatus::MemoryExhausted => return Ok("memory-exhausted"),
			StepStatus::WaitingForHost => return Ok("waiting-for-host"),
			StepStatus::Failed(error) => {
				return Ok(match error {
					ScriptError::Syntax { .. } if requested => {
						"dependency-parse:SyntaxError"
					}
					ScriptError::Syntax { .. } => "parse:SyntaxError",
					ScriptError::ModuleLink { .. } => "resolution:SyntaxError",
					ScriptError::ModuleLoad { .. } => "fixture-load-failed",
					ScriptError::Reference { .. } => "runtime:ReferenceError",
					ScriptError::Type => "runtime:TypeError",
					ScriptError::Range => "runtime:RangeError",
					ScriptError::Thrown(_) => "runtime:throw",
					_ => "execution-error",
				});
			}
			StepStatus::Idle => unreachable!(),
		}
	}
	Ok("work-limit")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
	let [harness, entry] = &std::env::args_os().skip(1).collect::<Vec<_>>()[..]
	else {
		return Err("expected a harness mode and a Test262 module path".into());
	};
	let harness = match harness.to_str() {
		Some("bare") => Harness::Bare,
		Some("early-error") => Harness::EarlyError,
		Some("assertions") => Harness::Assertions,
		_ => return Err("unknown harness mode".into()),
	};
	println!("{}", drive(&Path::new(entry).canonicalize()?, harness)?);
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

		for (source, harness, expected) in [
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
				"import { n } from './dep.js'; $DONOTEVALUATE();",
				Harness::EarlyError,
				"evaluated-sentinel",
			),
			("import { n } from './dep.js';", Harness::Bare, "complete"),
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
		] {
			std::fs::write(&entry, source).unwrap();
			assert_eq!(drive(&entry, harness).unwrap(), expected);
		}
		std::fs::remove_dir_all(directory).unwrap();
	}
}
