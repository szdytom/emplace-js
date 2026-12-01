use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not finish");
}

fn number(expected: f64) -> StepStatus {
	StepStatus::Failed(ScriptError::Thrown(Value::Number(expected)))
}

#[test]
fn radix_literals_round_like_the_corresponding_unsigned_integer() {
	let mut state = 0x3b19_4f3c_6d8b_0a77_41ad_909e_70de_abcdu128;
	let mut bytes = [0; 32 * 1024];
	for count in 0..128 {
		state ^= state << 47;
		state ^= state >> 53;
		state ^= state << 9;
		let value = state >> count;
		let source = match count % 3 {
			0 => format!("throw 0b{value:b};"),
			1 => format!("throw 0o{value:o};"),
			_ => format!("throw 0x{value:x};"),
		};
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(&source).unwrap();
		assert_eq!(drive(&mut interpreter), number(value as f64), "{source}");
	}

	for (source, expected) in [
		("throw 0B10_10 + 0X20;", 42.0),
		("throw 0x20000000000001;", 9007199254740992.0),
		("throw 0x20000000000003;", 9007199254740996.0),
		("throw 0o0_0_0;", 0.0),
	] {
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), number(expected), "{source}");
	}
}

#[test]
fn an_overflowing_radix_literal_can_resume_from_a_snapshot() {
	let source = format!("throw 0x{};", "f".repeat(257));
	let mut bytes = [0; 32 * 1024];
	let mut other = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(&source).unwrap();
	assert_eq!(interpreter.step(217), StepStatus::BudgetExhausted);
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut restored = Interpreter::restore(&mut other, &image).unwrap();
	assert_eq!(drive(&mut restored), number(f64::INFINITY));
}

#[test]
fn invalid_radix_digits_and_separators_are_early_errors() {
	let mut bytes = [0; 32 * 1024];
	for literal in [
		"0x", "0x_1", "0b2", "0o89", "0xFF_", "0b1__1", "0xfg", "0o07a",
	] {
		let source = format!("throw 42; {literal};");
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(&source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Syntax { offset: 10 }),
			"{source}"
		);
	}
}
