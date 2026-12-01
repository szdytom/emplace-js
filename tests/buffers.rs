use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn drive(interpreter: &mut Interpreter<'_>, budget: u64) -> StepStatus {
	for _ in 0..50_000 {
		match interpreter.step(budget) {
			StepStatus::BudgetExhausted => {}
			result => return result,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn typed_views_share_bytes_and_expose_offsets_and_lengths() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(
		"const b = new ArrayBuffer(128); const u = new Uint8Array(b); const w = new Uint16Array(b, 32, 2); w[0] = 513; w[1] = 1027; if (w.buffer === b && w.length === 2 && w.byteOffset === 32 && w.byteLength === 4 && b.byteLength === 128) throw u[32] * 1000 + u[33] * 100 + u[34] * 10 + u[35];",
	).unwrap();
	assert_eq!(
		drive(&mut interpreter, 2),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(1234.0)))
	);
}

#[test]
fn typed_elements_follow_integer_floating_point_and_clamping_rules() {
	for (source, expected) in [
		(
			"const a = new Int8Array(1); a[0] = 255; throw a[0];",
			Value::Number(-1.0),
		),
		(
			"const a = new Uint8ClampedArray(2); a[0] = 5 / 2; a[1] = 7 / 2; throw a[0] * 10 + a[1];",
			Value::Number(24.0),
		),
		(
			"const a = new Float64Array(1); a[0] = 1 / 8; throw a[0];",
			Value::Number(0.125),
		),
		(
			"const a = new Uint8Array(1); a[8] = 70; throw a[8] === undefined && a[0] === 0;",
			Value::Boolean(true),
		),
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter, 2),
			StepStatus::Failed(ScriptError::Thrown(expected)),
			"{source}"
		);
	}
}

#[test]
fn a_buffer_builder_can_be_moved_and_restored_mid_allocation() {
	let mut small = [0; 64 * 128];
	let mut medium = [0; 64 * 150];
	let mut large = [0; 64 * 500];
	let mut interpreter = Interpreter::new(&mut small).unwrap();
	interpreter
		.start_module(
			"const a = new Uint8Array(8192); a[8191] = 300; throw a[8191];",
		)
		.unwrap();
	assert_eq!(drive(&mut interpreter, 3), StepStatus::MemoryExhausted);

	let mut interpreter = interpreter.replace_memory(&mut medium).unwrap();
	small.fill(0xff);
	assert_eq!(interpreter.step(10), StepStatus::BudgetExhausted);
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();

	let mut restored = Interpreter::restore(&mut large, &image).unwrap();
	assert_eq!(
		drive(&mut restored, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(44.0)))
	);
}

#[test]
fn float16_uses_round_to_nearest_even_and_preserves_subnormals() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(
		"const a = new Float16Array(3); a[0] = 2049 / 2048; a[1] = 2051 / 2048; a[2] = 1 / 16777216; throw a[0] === 1 && a[1] === 513 / 512 && a[2] === 1 / 16777216 && Math.f16round(2051 / 2048) === a[1];",
	).unwrap();
	assert_eq!(
		drive(&mut interpreter, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
	);
}
