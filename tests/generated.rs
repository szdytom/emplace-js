use emplace_js::{Interpreter, ScriptError, StartError, StepStatus, Value};

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(3) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn direct_eval_uses_the_strict_lexical_environment() {
	for (source, expected) in [
		(
			r#"let n = 40; eval("n = n + 2;"); throw n;"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"let n = 42; throw (eval)("let n = 41; n + 1;");"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"throw eval(42);"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"eval("export {};");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 0 }),
		),
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), expected, "{source}");
	}
}

#[test]
fn indirect_eval_and_function_require_a_strict_directive() {
	let cases = [
		(
			r#"const e = eval; throw e("'use strict'; 42;");"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"const e = eval; e("42;");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 0 }),
		),
		(
			r#"const e = eval; e("'use\\x20strict'; 42;");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 17 }),
		),
		(
			r#"const e = eval; e("'use strict'\n[0]; 42;");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 0 }),
		),
		(
			r#"throw Function("'note'; 'use strict'; return " + "42;")();"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"const f = new Function("a, /* ignored */ b", "c,", "'use strict'; return a * b + c;"); throw f(5, 8, 2);"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"throw Function("a // joins the next argument", "ignored", "'use strict'; return a;")(42);"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"try { Function("a", "a", "'use strict';"); } catch (err) { if (err.name === 'SyntaxError') throw 42; }"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"try { Function("a)", "'use strict';"); } catch (err) { if (err.name === 'SyntaxError') throw 42; }"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"let n = 42; Function("'use strict'; return n;")();"#,
			StepStatus::Failed(ScriptError::Reference { offset: 21 }),
		),
		(
			r#"Function("return 42;");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 0 }),
		),
	];
	for (source, expected) in cases {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), expected, "{source}");
	}
}

#[test]
fn generated_code_resumes_through_parser_compiler_and_call_frames() {
	let source = r#"const f = Function("n /* a comment that takes more than one source chunk */", "m", "'use strict'; n = n + m; return n;"); throw eval("f(40, 2);");"#;
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..3000 {
		if boundary % 11 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at boundary {boundary}: {error:?}")
				});
			assert_eq!(drive(&mut restored), expected, "boundary {boundary}");
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => {
				assert_eq!(status, expected);
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn dynamically_generated_infinite_loop_yields() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(r#"eval("while (true) {}");"#)
		.unwrap();
	for _ in 0..10 {
		assert_eq!(interpreter.step(500), StepStatus::BudgetExhausted);
	}
	assert_eq!(interpreter.start_module(""), Err(StartError::Busy));
}
