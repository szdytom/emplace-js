use core::num::NonZeroU64;

use emplace_js::{
	BindingId, Interpreter, NativeAction, NativeBinding, NativeFrame,
	NativeResume, NativeStep, ScriptError, StepStatus, Value,
};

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
fn aggregate_errors_copy_array_inputs_in_resumable_steps() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(
		"const input = [20, , 22, 0, 0, 0, 0];
		 const error = new AggregateError(input, 'combined');
		 input[0] = 900;
		 if (error.name === 'AggregateError' && error.constructor === AggregateError &&
		     error.message === 'combined' && error.errors !== input &&
		     error.errors.length === 7 && error.errors[1] === undefined)
		    throw error.errors[0] + error.errors[2];"
	).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..500 {
		let status = interpreter.step(11);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &image).unwrap();
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("AggregateError did not finish");
}

#[test]
fn catch_receives_values_and_runtime_errors_and_restores_scope() {
	for source in [
		"try { throw 41; } catch (n) { throw n + 1; }",
		"let n = 42; try { let n = 10; throw n; } catch { throw n; }",
		"try { missing(); } catch (error) { if (error.name === 'ReferenceError') throw 42; }",
		"try { null.length; } catch (error) { if (error.name === 'TypeError') throw 42; }",
		"try { eval('let =;'); } catch (error) { if (error.name === 'SyntaxError') throw 42; }",
		"try { new Uint8Array(-1); } catch (error) { if (error.name === 'RangeError') throw 42; }",
		"const f = function () { try { return 42; } catch { return 900; } }; throw f();",
		"let n = 0; try { n = 42; } catch { throw 999; } throw n;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn error_objects_distinguish_constructor_identity_and_keep_messages() {
	for source in [
		"try { throw new TypeError('bad'); } catch (e) { if (e.constructor === TypeError && e.constructor !== Error && e.name === 'TypeError' && e.message === 'bad') throw 42; }",
		"try { null.value; } catch (e) { if (e.constructor === TypeError && e.message === '') throw 42; }",
		"const err = RangeError(42); if (err.message === '42' && err.constructor.name === 'RangeError') throw 42;",
		"const err = new URIError(); if (err.constructor === URIError && typeof err === 'object' && typeof Error === 'function') throw 42;",
		"try { await Promise.reject(new Error('failed')); } catch (e) { if (e.constructor === Error && e.message === 'failed') throw 42; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn finally_runs_on_normal_returned_and_thrown_completions() {
	for source in [
		"let n = 0; try { n = 40; } finally { n = n + 2; } throw n;",
		"let n = 40; function f() { try { return n; } finally { n = 2; } } throw f() + n;",
		"function f() { try { return 800; } finally { return 42; } } throw f();",
		"function f() { try { return; } finally { throw 42; } } f();",
		"function f() { try { throw 800; } finally { return 42; } } throw f();",
		"let n = 0; try { try { throw 10; } finally { n = 2; } } catch (error) { n = n + error; } finally { n = n + 30; } throw n;",
		"let n = 40; try { let n = 800; missing(); } finally { if (n === 40) throw 42; }",
		"let n = 0; try { try { null.x; } finally { n = 2; } } catch (error) { if (error.name === 'TypeError') throw n + 40; }",
		"throw eval('try { 42; } finally { 800; }');",
		"if (eval('800; try {} finally { 900; }') === undefined) throw 42;",
		"if (eval('try { 800; throw 900; } catch {}') === undefined) throw 42;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn an_abrupt_completion_survives_an_await_inside_finally() {
	let source = "let n = 40; try { try { throw n; } finally { n = await Promise.resolve(2); } } catch (result) { throw result + n; }";
	assert_portable_completion(source);
}

#[test]
fn a_continue_survives_an_await_inside_finally() {
	let source = "let n = 40; while (n < 42) { try { continue; } finally { n = n + await 1; } } throw n;";
	assert_portable_completion(source);
}

#[test]
fn switch_selects_strictly_and_skips_tests_during_fallthrough() {
	for source in [
		"let n = 0;
		 switch (++n, 3) {
		   case (n += 10, '3'): throw 900;
		   default: throw 901;
		   case (n += 20, 3): n += 4;
		   case (n += 800, 4): n += 7; break;
		 }
		 throw n;",
		"let n = 0;
		 switch (null) {
		   case (n += 5, undefined): throw 900;
		   default: n += 3;
		   case (n += 30, false): n += 4;
		 }
		 throw n;",
		"const value = { switch: 40, case: 2 };
		 switch (value) {
		   case { switch: 40, case: 2 }: throw 900;
		   case value: throw value.switch + value.case;
		 }",
		"let n = 0;
		 while (n < 40) {
		   switch (n += 20) {
		     case 20: continue;
		     case 40: switch (n) { case 40: break; }
		       n += 2; break;
		   }
		   break;
		 }
		 throw n;",
		"let n = 40;
		 switch (n) {
		   case 40: n++;
		   default: try { break; } finally { let n = 900; }
		   case 42: throw 900;
		 }
		 throw n + 1;",
		"function f() { switch (3) { case 3: return 42; } }
		 throw f();",
		"let x = 40;
		 switch (x) { case 40: let x = 42; throw x; }",
		"try { switch (0) { case x: let x = 0; } }
		 catch (e) { if (e.constructor === ReferenceError) throw 42; }",
		"if (eval('99; switch (0) {}') === undefined &&
		     eval('switch (2) { case 2: 42; break; default: 90; }') === 42 &&
		     eval('switch (2) { default: 42; case 3: }') === 42)
		   throw 42;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn switch_checks_the_shared_lexical_scope_and_local_break_targets() {
	for source in [
		"switch (0) { default: default: }",
		"switch (0) { let x; }",
		"switch (0) { case 0: let x; default: let x; }",
		"switch (0) { case 0: const x = 1; case 1: var x; }",
		"switch (0) { case 0: continue; }",
		"switch (0) { case 0: function f() { break; } }",
		"switch (0) { case 0: const f = () => { break; }; }",
		"switch (0) { case 0: class C { static { break; } } }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				drive(&mut interpreter),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn switch_retains_the_saved_default_and_break_across_awaits() {
	assert_portable_completion(
		"let n = 0;
		 switch (1) {
		   default: try { n += 30; break; } finally { n += await 2; }
		   case (n += await 10, 2): throw 900;
		 }
		 throw n;",
	);
}

fn assert_portable_completion(source: &str) {
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for step in 0..1500 {
		if step % 7 == 0 {
			let mut image = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut image).unwrap();
			let mut restored = Interpreter::restore(&mut other, &image)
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
fn native_frames_can_rethrow_a_guest_error_into_the_caller() {
	fn bridge(_: &mut (), frame: NativeFrame<'_, '_>) -> NativeStep {
		let action = match frame.resume() {
			None => NativeAction::CallArgument {
				index: 0,
				state: [0; 16],
			},
			Some(NativeResume::Error(ScriptError::Reference { .. })) => {
				NativeAction::PropagateException
			}
			other => panic!("unexpected completion {other:?}"),
		};
		NativeStep {
			action,
			work: NonZeroU64::MIN,
		}
	}

	let bindings = [NativeBinding {
		id: BindingId(1),
		max_step_work: NonZeroU64::MIN,
		step: bridge,
	}];
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.define_native("bridge", BindingId(1)).unwrap();
	interpreter.start_module(
		"try { bridge(function () { missing(); }); } catch (error) { if (error.name === 'ReferenceError') throw 42; }",
	).unwrap();
	assert_eq!(
		interpreter.step_with(10_000, &mut (), &bindings),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn an_unfinished_stack_unwind_is_portable() {
	let source = "const f = function () { throw 42; }; try { 1 + (2 + (3 + f())); } catch (reason) { throw reason; }";
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for step in 0..1500 {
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
