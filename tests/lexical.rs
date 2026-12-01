use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..10_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn block_scopes_and_assignments_follow_lexical_binding_rules() {
	let cases = [
		(
			"let n = 0; while (n < 5) { const one = 1; n = n + one; } throw n;",
			5.0,
		),
		("let n = 4; { let n = 9; n = n + 1; } throw n;", 4.0),
		("let n, m; n = m = 42; throw n + m;", 84.0),
		(
			"let n = 41; const read = function () { return n; }; n = 42; throw read();",
			42.0,
		),
		(
			"let f; { let n = 40; f = function () { n = n + 1; return n; }; } f(); throw f();",
			42.0,
		),
		(
			"let make = function () { let n = 40; return function () { n = n + 1; return n; }; }; const f = make(); f(); throw f();",
			42.0,
		),
	];

	for (source, expected) in cases {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(expected))),
			"{source}"
		);
	}
}

#[test]
fn declarations_reject_duplicates_and_preserve_temporal_dead_zones() {
	let cases = [
		(
			"throw 1; if (false) { let n; const n = 2; }",
			ScriptError::Syntax { offset: 35 },
		),
		(
			"let n = 4; { throw n; let n = 6; }",
			ScriptError::Reference { offset: 19 },
		),
		("const n = n;", ScriptError::Reference { offset: 10 }),
		("const n = 1; n = 2;", ScriptError::Type),
		("let eval = 1;", ScriptError::Syntax { offset: 4 }),
	];

	for (source, expected) in cases {
		let mut memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(expected),
			"{source}"
		);
	}
}

#[test]
fn a_restored_closure_keeps_its_scope_after_the_declaring_block_exits() {
	let source = "let f; { let n = 41; f = function () { n = n + 1; return n; }; } throw f();";
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();

	for boundary in 0..1500 {
		if boundary % 7 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at boundary {boundary}: {error:?}")
				});
			assert_eq!(
				drive(&mut restored),
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
				"boundary {boundary}"
			);
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))) => {
				return;
			}
			status => panic!("unexpected status {status:?}"),
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn strict_function_parameters_bind_arguments_in_source_order() {
	for (source, expected) in [
		(
			"const f = function (x, y,) { let z = 1; x = x + z; return x * 10 + y; }; throw f(3, 2);",
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			"const f = function (x, y) { if (y === undefined) return x; }; throw f(42);",
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			"const f = function (x, x) { return x; };",
			StepStatus::Failed(ScriptError::Syntax { offset: 23 }),
		),
	] {
		let mut memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), expected, "{source}");
	}
}
