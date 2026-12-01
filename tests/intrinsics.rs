use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn thrown_number(interpreter: &mut Interpreter<'_>) -> f64 {
	for _ in 0..20_000 {
		match interpreter.step(17) {
			StepStatus::BudgetExhausted => {}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(number))) => {
				return number;
			}
			status => panic!("unexpected status {status:?}"),
		}
	}
	panic!("evaluation did not finish")
}

#[test]
fn variadic_math_handles_zero_nan_and_infinities() {
	let mut memory = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	for (source, expected) in [
		("throw Math.max(1, true, -9, 42);", 42.0),
		("throw Math.max();", f64::NEG_INFINITY),
		("throw Math.min();", f64::INFINITY),
		("throw 1 / Math.max(-0, 0);", f64::INFINITY),
		("throw 1 / Math.min(0, -0);", f64::NEG_INFINITY),
		("throw (function () { return 42; })();", 42.0),
	] {
		interpreter.start_module(source).unwrap();
		assert_eq!(thrown_number(&mut interpreter), expected);
	}
	interpreter
		.start_module("throw Math.max(undefined, 1, NaN);")
		.unwrap();
	assert!(thrown_number(&mut interpreter).is_nan());
}

#[test]
fn date_now_uses_the_borrowed_clock_for_every_invocation() {
	let mut memory = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module("throw Date.now() - Date.now();")
		.unwrap();
	let mut readings = [1234, 1000].into_iter();
	assert_eq!(
		interpreter.step_with_clock(10_000, &mut (), &[], &mut || readings
			.next()
			.unwrap()),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(234.0)))
	);
	assert_eq!(readings.next(), None);
}

#[test]
fn seeded_random_matches_reference_and_resumes_the_sequence() {
	let mut memory = [0; 32 * 1024];
	let mut other_memory = [0; 32 * 1024];
	let mut interpreter =
		Interpreter::new_seeded(&mut memory, 0x0123_4567_89ab_cdef).unwrap();

	interpreter.start_module("throw Math.random();").unwrap();
	assert_eq!(
		thrown_number(&mut interpreter).to_bits(),
		0x3fc5_5ff5_354d_78c0
	);

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut other_memory, &snapshot).unwrap();
	for expected in [
		0x3fc0_9930_b59a_ab28,
		0x3fe0_a06f_1876_5c84,
		0x3fc9_36fb_82e6_1480,
	] {
		restored.start_module("throw Math.random();").unwrap();
		assert_eq!(thrown_number(&mut restored).to_bits(), expected);
	}
}
