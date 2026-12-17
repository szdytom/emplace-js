use std::io::{self, IsTerminal};
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, process::ExitCode};

use emplace_js::{
	BindingId, Interpreter, ModuleId, NativeAction, NativeBinding, NativeStep,
	ScriptError, StepStatus, Value,
};
use rustyline::{DefaultEditor, error::ReadlineError};
use unicode_width::UnicodeWidthStr;

const HELP: &str = "Usage: ejs [FILE | - | -e CODE | -p EXPR | -i]
  FILE     Run a JavaScript module
  -        Read a module from stdin
  -e       Evaluate code
  -p       Print an expression
  -i       Start the interactive shell (.help for commands)
Without arguments, read stdin or start the shell on a terminal.";
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
const WRITE: BindingId = BindingId(1);
const OUTPUT: NativeBinding<bool> = NativeBinding {
	id: WRITE,
	max_step_work: NonZeroU64::MAX,
	step: |started, frame| {
		*started = true;
		let mut work = 1;
		if let Some(units) = frame.argument_utf16(0) {
			let line: String = char::decode_utf16(units)
				.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
				.collect();
			work += line.len() as u64;
			println!("{line}");
		}
		NativeStep {
			action: NativeAction::Return(Value::Undefined),
			work: NonZeroU64::new(work).unwrap(),
		}
	},
};

fn clock() -> i64 {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.unwrap()
		.as_millis() as i64
}

enum Outcome {
	Complete,
	RetryAsStatement,
}

const PREFIX: &str = "__ejsWrite(); __ejsDisplay((";
const PRINT_PREFIX: &str = "print((";
const SUFFIX: &str = "\n));";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
	Module,
	Probe,
	Print,
}

fn diagnostic(
	vm: &Interpreter,
	paths: &[PathBuf],
	mode: Mode,
	label: &str,
	offset: u32,
) -> String {
	let Some((id, source)) = vm.failed_source() else {
		return label.into();
	};
	let file = match id {
		Some(ModuleId(0)) if paths[0].as_os_str() == "<stdin>" => String::new(),
		Some(id) => format!("{}:", paths[id.0 as usize].display()),
		None => String::new(),
	};
	let prefix = match (mode, id) {
		(Mode::Probe, None) => PREFIX,
		(Mode::Print, Some(ModuleId(0))) => PRINT_PREFIX,
		_ => "",
	};
	let source = if prefix.is_empty() {
		&source[..]
	} else {
		&source[prefix.len()..source.len() - SUFFIX.len()]
	};
	let offset = (offset as usize)
		.saturating_sub(prefix.len())
		.min(source.len());
	let before = &source[..source.floor_char_boundary(offset)];
	let breaks = ['\n', '\r', '\u{2028}', '\u{2029}'];
	let line =
		1 + before.matches(breaks).count() - before.matches("\r\n").count();
	let start = before.rsplit(breaks).next().unwrap();
	let end = source[before.len()..].split(breaks).next().unwrap();
	let col = start.chars().count() + 1;
	let start = start.replace('\t', "    ");
	let end = end.replace('\t', "    ");
	let pad = " ".repeat(start.width());
	let note = if label == "SyntaxError" {
		vm.failed_syntax_message()
			.map(|message| format!(": {message}"))
			.unwrap_or_default()
	} else {
		String::new()
	};
	format!("{label} at {file}{line}:{col}{note}\n{start}{end}\n{pad}^")
}

fn drive(
	vm: &mut Interpreter,
	paths: &mut Vec<PathBuf>,
	mode: Mode,
) -> Result<Outcome, String> {
	// The first native call marks successful parsing before any user effects.
	let mut started = mode != Mode::Probe;
	loop {
		if INTERRUPTED.swap(false, Ordering::Relaxed) {
			return Err("Interrupted".into());
		}
		match vm.step_with_clock(10000, &mut started, &[OUTPUT], &mut clock) {
			StepStatus::Complete => return Ok(Outcome::Complete),
			StepStatus::BudgetExhausted => continue,
			StepStatus::WaitingForModule(id) => {
				let request =
					vm.pending_module_loads().find(|r| r.id == id).unwrap();
				let base = request.referrer.map_or(0, |m| m.0 as usize);
				let name = String::from_utf16(
					&request.specifier_utf16().collect::<Vec<_>>(),
				)
				.map_err(|e| e.to_string())?;
				let path = paths[base].with_file_name(&name);
				let path =
					path.canonicalize().map_err(|e| format!("{name}: {e}"))?;
				let source = fs::read_to_string(&path)
					.map_err(|e| format!("{name}: {e}"))?;
				let index = paths
					.iter()
					.position(|p| *p == path)
					.unwrap_or_else(|| {
						paths.push(path);
						paths.len() - 1
					});
				vm.provide_module(id, ModuleId(index as u64), &source)
					.map_err(|e| format!("{e:?}"))?;
			}
			StepStatus::Failed(ScriptError::Syntax { .. }) if !started => {
				return Ok(Outcome::RetryAsStatement);
			}
			StepStatus::Failed(e) => {
				let (label, offset) = match e {
					ScriptError::Syntax { offset } => {
						("SyntaxError", Some(offset))
					}
					ScriptError::Reference { offset } => {
						("ReferenceError", Some(offset))
					}
					ScriptError::ModuleLink { offset } => {
						("ModuleLinkError", Some(offset))
					}
					ScriptError::ModuleLoad { offset } => {
						("ModuleLoadError", Some(offset))
					}
					ScriptError::Type => ("TypeError", None),
					ScriptError::Range => ("RangeError", None),
					ScriptError::Thrown(_) => ("Uncaught", None),
					_ => return Err(format!("{e:?}")),
				};
				if let Some(units) = vm.thrown_message_utf16() {
					return Err(format!(
						"{label}: {}",
						String::from_utf16_lossy(&units.collect::<Vec<_>>())
					));
				}
				if let ScriptError::Thrown(value) = e {
					return Err(format!("{label}: {value:?}"));
				}
				return Err(match offset {
					Some(offset) => diagnostic(vm, paths, mode, label, offset),
					None => label.into(),
				});
			}
			other => return Err(format!("{other:?}")),
		}
	}
}

fn expression(prefix: &str, code: &str) -> String {
	format!("{prefix}{}{SUFFIX}", code.trim_end().trim_end_matches(';'))
}

fn check_declarations(vm: &mut Interpreter) -> Result<(), String> {
	use std::task::Poll;
	loop {
		match vm.repl_declaration_conflict() {
			Poll::Pending if vm.step(1) == StepStatus::BudgetExhausted => {
				if INTERRUPTED.swap(false, Ordering::Relaxed) {
					return Err("Interrupted".into());
				}
			}
			Poll::Ready(Some(name)) => {
				return Err(format!(
					"Uncaught SyntaxError: Identifier '{name}' has already been declared"
				));
			}
			_ => return Ok(()),
		}
	}
}

fn repl(memory: &mut [u8], paths: &mut Vec<PathBuf>) -> Result<(), String> {
	let mut vm = init(memory, paths)?;
	let mut editor = DefaultEditor::new().map_err(|e| e.to_string())?;
	if io::stdin().is_terminal() {
		println!(
			"Emplace JS {}  (.help for commands)",
			env!("CARGO_PKG_VERSION")
		);
	}
	let mut snapshot = Vec::new();
	loop {
		let input = match editor.readline("ejs> ") {
			Ok(line) => line,
			Err(ReadlineError::Interrupted) => continue,
			Err(ReadlineError::Eof) => break,
			Err(e) => return Err(e.to_string()),
		};
		let code = input.trim_end();
		match code.trim_start() {
			"" => continue,
			".exit" | ".quit" => break,
			".help" => {
				println!(
					"Enter an expression or statement. Ctrl-C interrupts execution. Ctrl-D or .exit quits."
				);
				continue;
			}
			_ => {}
		}
		editor.add_history_entry(code).map_err(|e| e.to_string())?;
		snapshot.resize(vm.snapshot_size(), 0);
		vm.capture(&mut snapshot).unwrap();
		let mut words = code.split_whitespace();
		let mut first = words.next();
		if first == Some("async") {
			first = words.next();
		}
		let mut probe = !matches!(
			first,
			Some(
				"let"
					| "const"
					| "var"
					| "function"
					| "function*"
					| "class"
					| "export"
			)
		);
		loop {
			let source = if probe {
				expression(PREFIX, code)
			} else {
				code.to_owned()
			};
			let result = vm
				.start_repl(&source)
				.map_err(|e| format!("{e:?}"))
				.and_then(|_| {
					if !probe {
						check_declarations(&mut vm)?;
					}
					drive(
						&mut vm,
						paths,
						if probe { Mode::Probe } else { Mode::Module },
					)
				});
			if matches!(result, Ok(Outcome::Complete)) {
				if !probe {
					println!("undefined");
				}
				break;
			}
			vm = Interpreter::restore(memory, &snapshot)
				.map_err(|e| format!("{e:?}"))?;
			if let Err(e) = result {
				eprintln!("{e}");
				break;
			}
			probe = false;
		}
	}
	Ok(())
}

fn init<'a>(
	memory: &'a mut [u8],
	paths: &mut Vec<PathBuf>,
) -> Result<Interpreter<'a>, String> {
	let mut vm = Interpreter::new_seeded(memory, clock() as u64).unwrap();
	vm.define_native("__ejsWrite", WRITE).unwrap();
	vm.start_module(include_str!("prelude.js")).unwrap();
	drive(&mut vm, paths, Mode::Module)?;
	Ok(vm)
}

fn run() -> Result<(), String> {
	let args: Vec<_> = env::args().skip(1).collect();
	let mut paths = vec![PathBuf::from("<stdin>")];
	let mut mode = Mode::Module;
	let source = match args.as_slice() {
		[flag] if flag == "-h" || flag == "--help" => {
			println!("{HELP}");
			return Ok(());
		}
		[flag] if flag == "-i" => None,
		[] if io::stdin().is_terminal() => None,
		[] => Some(io::read_to_string(io::stdin()).map_err(|e| e.to_string())?),
		[flag] if flag == "-" => {
			Some(io::read_to_string(io::stdin()).map_err(|e| e.to_string())?)
		}
		[flag, code] if flag == "-e" => Some(code.clone()),
		[flag, code] if flag == "-p" => {
			mode = Mode::Print;
			Some(expression(PRINT_PREFIX, code))
		}
		[path] if !path.starts_with('-') => {
			paths[0] =
				fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
			Some(fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?)
		}
		_ => return Err(HELP.into()),
	};
	ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::Relaxed))
		.map_err(|e| e.to_string())?;
	let mut memory = vec![0; 64 * 1024 * 1024];
	if let Some(source) = source {
		let mut vm = init(&mut memory, &mut paths)?;
		vm.start_named_module(ModuleId(0), &source)
			.map_err(|e| format!("{e:?}"))?;
		drive(&mut vm, &mut paths, mode).map(|_| ())
	} else {
		repl(&mut memory, &mut paths)
	}
}

fn main() -> ExitCode {
	match run() {
		Ok(()) => ExitCode::SUCCESS,
		Err(e) => {
			eprintln!("ejs: {e}");
			ExitCode::FAILURE
		}
	}
}
