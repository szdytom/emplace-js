use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn run(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			outcome => return outcome,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn spread_copies_arrays_in_evaluation_order_and_materializes_holes() {
	for source in [
		"const source = [20,,22]; const result = [0, ...source, source[0] = 900]; if (result.length === 5 && result[2] === undefined) throw result[1] + result[3];",
		"function f(a, b, c, d) { if (b === undefined && d === 900) return a + c; } const values = [20,,22]; throw f(...values, values[0] = 900);",
		"const f = (...values) => values[0] + values[1] + values[2] + values[3]; throw f(...[], 8, ...[10, 12], ...[12]);",
		"function F(a, b) { this.n = a + b; } throw (new F(...[20, 22])).n;",
		"const values = [...'a🎮b']; if (values.length === 3 && values[1] === '🎮' && values[1].length === 2) throw 42;",
		"function f(a, b, c) { if (a === '\\uD800' && b === 'x' && c === '\\uDC00') return 42; } throw f(...'\\uD800x\\uDC00');",
		"try { const value = [...42]; } catch (err) { if (err instanceof TypeError) throw 42; }",
		"try { Math.max(...null); } catch (err) { if (err instanceof TypeError) throw 42; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn spread_array_copy_and_argument_gather_survive_restoration() {
	let mut bytes = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("function total(a, b, c, d, symbol, f) { return a + b + c + d + symbol.length + f; } const parts = [0, ...[10, 10, 10]]; throw total(...parts, ...'🎮', 10);").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1000 {
		let status = interpreter.step(1);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored = Interpreter::restore(&mut destination, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
		assert_eq!(run(&mut restored), expected);
	}
	panic!("spread operation did not finish");
}

#[test]
fn arrays_keep_holes_and_sparse_indices_separate_from_length() {
	for (source, expected) in [
		(
			"const a = [1,,3,]; if (a.length === 3 && a[1] === undefined) throw a[2];",
			Value::Number(3.0),
		),
		(
			"const a = new Array(20); a[10] = 41; a[3] = 1; a[5] = a[3] + a[10]; if (Array.isArray(a) && a.length === 20) throw a[5];",
			Value::Number(42.0),
		),
		(
			"const a = Array(1, 2); a.push(3, 4); const last = a.pop(); a.length = 1; if (a.length === 1 && a[1] === undefined) throw last;",
			Value::Number(4.0),
		),
		(
			"const a = []; a.push = function (x) { return x + 1; }; throw a.push(41);",
			Value::Number(42.0),
		),
		(
			"const f = function (x) { return x; }; f.value = 42; throw f.value;",
			Value::Number(42.0),
		),
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(expected)),
			"{source}"
		);
	}
}

#[test]
fn array_append_and_shrink_resume_at_snapshot_boundaries() {
	let source = "const a = [1,,3,]; a[40] = 40; a.push(41, 42); const n = a.pop(); a.length = 2; if (a[41] === undefined && a[0] === 1) throw n;";
	let mut bytes = [0; 64 * 1024];
	let mut second_bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..3000 {
		if boundary % 19 == 0 {
			let mut image = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut image).unwrap();
			let mut restored = Interpreter::restore(&mut second_bytes, &image)
				.unwrap_or_else(|error| {
					panic!("restore at work step {boundary}: {error:?}")
				});
			assert_eq!(run(&mut restored), expected, "work step {boundary}");
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			outcome => {
				assert_eq!(outcome, expected);
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}
