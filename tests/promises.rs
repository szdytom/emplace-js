use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn thrown(number: f64) -> StepStatus {
	StepStatus::Failed(ScriptError::Thrown(Value::Number(number)))
}

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn reactions_and_await_share_fifo_order_across_snapshots() {
	let source = "
		let n = 0;
		Promise.resolve(1).then(function (x) { n = n * 10 + x; })
			.then(function () { n = n * 10 + 3; });
		await 0;
		n = n * 10 + 2;
		await 0;
		throw n;
	";
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = thrown(123.0);
	for step in 0..2000 {
		if step % 7 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at work step {step}: {error:?}")
				});
			assert_eq!(drive(&mut restored), expected, "work step {step}");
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
fn reactions_preserve_values_and_adopt_returned_promises() {
	for source in [
		"throw await Promise.resolve(40).then(function (x) { return Promise.resolve(x + 2); });",
		"const p = Promise.resolve(42); if (Promise.resolve(p) === p) throw await p;",
		"const object = {value: 42}; throw (await Promise.resolve(object)).value;",
		"const reason = {value: 42}; throw await Promise.reject(reason).then().catch(function (x) { if (x === reason) return x.value; });",
		"try { await Promise.resolve().then(function () { throw null; }); } catch (reason) { if (reason === null) throw 42; }",
		"throw await Promise.resolve().then(function () { missing(); }).catch(function (error) { if (error.name === 'ReferenceError') return 42; });",
		"const p = Promise.resolve().then(function () { return p; }); try { await p; } catch (error) { if (error.name === 'TypeError') throw 42; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}
