#![cfg(feature = "std")]

use std::io::Write;
use std::process::{Command, Stdio};

fn run(args: &[&str], input: &str, success: bool) -> (String, String) {
	let mut child = Command::new(env!("CARGO_BIN_EXE_ejs"))
		.args(args)
		.stdin(Stdio::piped())
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()
		.unwrap();
	child
		.stdin
		.take()
		.unwrap()
		.write_all(input.as_bytes())
		.unwrap();
	let output = child.wait_with_output().unwrap();
	assert_eq!(output.status.success(), success, "{output:?}");
	(
		String::from_utf8(output.stdout).unwrap(),
		String::from_utf8(output.stderr).unwrap(),
	)
}

#[test]
fn expressions_scripts_and_pipes() {
	assert_eq!(
		run(&["-p", "await Promise.resolve(6 * 7)"], "", true).0,
		"42\n"
	);
	assert_eq!(
		run(&["-e", "console.log('世界🌏', [1, 2], null)"], "", true).0,
		"世界🌏 [1,2] null\n"
	);
	assert_eq!(run(&[], "print(21 * 2)", true).0, "42\n");
	assert!(
		run(&["-"], "throw new Error('oops')", false)
			.1
			.contains("oops")
	);
	assert!(run(&["-e", "const ="], "", false).1.contains("SyntaxError"));
}

#[test]
fn repl_preserves_closures_and_rolls_back_failed_submissions() {
	let (out, err) = run(
		&["-i"],
		"let x = 40
function next() { return ++x; }
next()
x = 99; throw 'rollback'
next()
const =
x
console.log('once')
await Promise.resolve(x + 1)
.exit
print('unreachable')
",
		true,
	);
	assert_eq!(
		out,
		"undefined\nundefined\n41\n42\n42\nonce\nundefined\n43\n"
	);
	assert!(
		err.contains("rollback") && err.contains("SyntaxError"),
		"{err}"
	);
}

#[test]
fn files_resolve_imports_from_the_referrer() {
	let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/main.js");
	assert_eq!(run(&[file], "", true).0, "42\n");
}

#[test]
fn repl_rejects_duplicate_lexical_bindings_before_initializers_run() {
	let (out, err) = run(
		&["-i"],
		"let a\nlet a\na = 42\nconst a = print('bad')\na\nundefined\n",
		true,
	);
	assert_eq!(out, "undefined\n42\n42\nundefined\n");
	assert_eq!(
		err,
		"Uncaught SyntaxError: Identifier 'a' has already been declared\n"
			.repeat(2)
	);
}

#[test]
fn repl_checks_destructured_names_and_allows_local_shadowing() {
	let (out, err) = run(
		&["-i"],
		"const { π } = { π: 3 }\nlet b, π\n{ let π = 4; print(π) }\nπ\nlet b\n",
		true,
	);
	assert_eq!(out, "undefined\n4\nundefined\n3\nundefined\n");
	assert_eq!(
		err,
		"Uncaught SyntaxError: Identifier 'π' has already been declared\n"
	);
}

#[test]
fn diagnostics_count_characters_and_align_the_caret() {
	for newline in ["\n", "\r\n", "\r", "\u{2028}", "\u{2029}"] {
		let source = format!("let a;{newline}\"中🌏\"; missing");
		assert_eq!(
			run(&["-"], &source, false).1,
			"ejs: ReferenceError at 2:7\n\"中🌏\"; missing\n        ^\n"
		);
	}
}

#[test]
fn diagnostics_hide_expression_wrappers() {
	assert_eq!(
		run(&["-p", "1 +"], "", false).1,
		"ejs: SyntaxError at 1:4\n1 +\n   ^\n"
	);
	assert_eq!(
		run(&["-i"], "  missing\nconst a\n", true).1,
		"ReferenceError at 1:3\n  missing\n  ^\nSyntaxError at 1:8\nconst a\n       ^\n"
	);
}

#[test]
fn diagnostics_follow_static_imports() {
	let path = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/regex.mjs");
	let err = run(&["-e", &format!("import '{path}';")], "", false).1;
	assert!(
		err.contains("regex.mjs:2:26\nconst prices = log.match("),
		"{err}"
	);
	assert!(err.ends_with("\n                         ^\n"));
}

#[test]
fn dispatch_example_selects_arguments_by_function_length() {
	let path = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/dispatch.mjs");
	assert_eq!(run(&[path], "", true).0, "1 20\n2 13\n0 2\n");
}
