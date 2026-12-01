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
		(
			"throw Math.max(1, new String('0x2a'), new Number(9));",
			42.0,
		),
		("throw 1 / Math.min('0', '-0');", f64::NEG_INFINITY),
		("throw Math.hypot();", 0.0),
		("throw 1 / Math.hypot(-0, -0);", f64::INFINITY),
		("throw Math.hypot(NaN, -Infinity, 42);", f64::INFINITY),
		("throw Math.hypot(3, '-4', 12);", 13.0),
		("throw Math.hypot(-1e308);", 1e308),
		("throw Math.hypot(5e-324);", f64::from_bits(1)),
		("throw (function () { return 42; })();", 42.0),
	] {
		interpreter.start_module(source).unwrap();
		assert_eq!(thrown_number(&mut interpreter), expected);
	}
	interpreter
		.start_module("throw Math.max(undefined, 1, NaN);")
		.unwrap();
	assert!(thrown_number(&mut interpreter).is_nan());
	interpreter
		.start_module("throw Math.hypot(0, 'invalid', 1);")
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

#[test]
fn date_calls_capture_the_clock_and_use_utc_for_local_fields() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	let source = r#"
		const date = new Date();
		if (date.getHours() === 23)
			if (date.getTimezoneOffset() === 0)
				if (Date() === "Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)")
					throw date.getTime();
	"#;
	interpreter.start_module(source).unwrap();
	let mut clock = [-1, 0].into_iter();
	assert_eq!(
		interpreter.step_with_clock(10_000, &mut (), &[], &mut || clock
			.next()
			.unwrap()),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(-1.0)))
	);
	assert!(clock.next().is_none());
}

#[test]
fn date_formats_and_getters_handle_leap_days_and_invalid_times() {
	for (source, expected) in [
		(
			r#"if (new Date(1709164800000).toISOString() === "2024-02-29T00:00:00.000Z") throw new Date(0).getUTCFullYear();"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(1970.0))),
		),
		(
			r#"new Date(Infinity).toISOString();"#,
			StepStatus::Failed(ScriptError::Range),
		),
		(
			r#"const f = new Date(0).getTime; f();"#,
			StepStatus::Failed(ScriptError::Type),
		),
		(
			r#"throw new Function("'use strict'; return 42;")();"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(interpreter.step(10_000), expected, "{source}");
	}
}

#[test]
fn a_sampled_clock_value_is_preserved_at_a_budget_pause() {
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(r#"throw Date() === "Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)";"#).unwrap();
	let mut samples = 0;
	for _ in 0..2000 {
		assert_eq!(
			interpreter.step_with_clock(1, &mut (), &[], &mut || {
				samples += 1;
				0
			}),
			StepStatus::BudgetExhausted
		);
		if samples == 0 {
			continue;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut other, &image).unwrap();
		assert_eq!(
			restored.step_with_clock(10_000, &mut (), &[], &mut || panic!(
				"clock sampled again"
			)),
			StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
		);
		return;
	}
	panic!("the clock was never sampled");
}
