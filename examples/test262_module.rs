use std::collections::HashMap;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use emplace_js::{
	BindingId, Interpreter, ModuleId, NativeAction, NativeBinding, NativeFrame,
	NativeStep, ScriptError, StepStatus, Value,
};

const ENTRY: ModuleId = ModuleId(1);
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

fn drive(entry: &Path) -> Result<&'static str, Box<dyn std::error::Error>> {
	let mut bytes = vec![0; 2 * 1024 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes)
		.map_err(|error| format!("setup failed: {error:?}"))?;
	interpreter
		.define_native("$DONOTEVALUATE", DO_NOT_EVALUATE)
		.map_err(|error| format!("define harness function: {error:?}"))?;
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
	let [entry] = &std::env::args_os().skip(1).collect::<Vec<_>>()[..] else {
		return Err("expected one Test262 module path".into());
	};
	println!("{}", drive(&Path::new(entry).canonicalize()?)?);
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

		for (source, expected) in [
			("$DONOTEVALUATE(); const = 1;", "parse:SyntaxError"),
			(
				"import { m } from './dep.js'; $DONOTEVALUATE();",
				"resolution:SyntaxError",
			),
			(
				"import { n } from './dep.js'; $DONOTEVALUATE();",
				"evaluated-sentinel",
			),
			("import { n } from './dep.js';", "complete"),
			("import './missing.js';", "fixture-load-failed"),
		] {
			std::fs::write(&entry, source).unwrap();
			assert_eq!(drive(&entry).unwrap(), expected);
		}
		std::fs::remove_dir_all(directory).unwrap();
	}
}
