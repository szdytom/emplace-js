use std::cell::Cell;
use std::num::NonZeroU64;
use std::rc::Rc;

use emplace_js::{
	BindingId, Interpreter, NativeAction, NativeBinding, NativeFrame,
	NativeStep, ScriptError, StepStatus, Value,
};

const BINDING: BindingId = BindingId(7);
const WORK: NonZeroU64 = NonZeroU64::new(2_000).unwrap();

fn staged(
	context: &mut Rc<Cell<u32>>,
	input: NativeFrame<'_, '_>,
) -> NativeStep {
	context.set(context.get() + 1);
	let mut saved = input.state();
	let action = if saved[0] == 0 {
		let args: Vec<_> = input.arguments().collect();
		assert_eq!(args, [Value::Number(20.0), Value::Number(22.0)]);
		saved[0] = 1;
		saved[8..].copy_from_slice(&42u64.to_le_bytes());
		NativeAction::Continue(saved)
	} else {
		let value = u64::from_le_bytes(saved[8..].try_into().unwrap());
		NativeAction::Return(Value::Number(value as f64))
	};
	NativeStep { action, work: WORK }
}

fn replacement(
	context: &mut Rc<Cell<u32>>,
	input: NativeFrame<'_, '_>,
) -> NativeStep {
	context.set(context.get() + 1);
	let saved = input.state();
	assert_eq!(saved[0], 1);
	let value = u64::from_le_bytes(saved[8..].try_into().unwrap());
	NativeStep {
		action: NativeAction::Throw(Value::Number((value + 1) as f64)),
		work: WORK,
	}
}

#[test]
fn native_steps_overshoot_and_resume_with_a_rebound_implementation() {
	let bindings = [NativeBinding {
		id: BINDING,
		max_step_work: WORK,
		step: staged,
	}];
	let updated = [NativeBinding {
		id: BINDING,
		max_step_work: WORK,
		step: replacement,
	}];
	let mut context = Rc::new(Cell::new(0));
	let mut memory = [0; 64 * 180];
	let mut restored_memory = [0; 64 * 180];
	let mut unbound_memory = [0; 64 * 180];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("run", BINDING).unwrap();
	interpreter.start_module("throw run(20, 22);").unwrap();

	assert_eq!(
		interpreter.step_with(1000, &mut context, &bindings),
		StepStatus::BudgetExhausted
	);
	assert_eq!(context.get(), 1);
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();

	assert_eq!(
		interpreter.step_with(1000, &mut context, &bindings),
		StepStatus::BudgetExhausted
	);
	assert_eq!(context.get(), 2);
	assert_eq!(
		interpreter.step(2),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);

	let mut restored =
		Interpreter::restore(&mut restored_memory, &image).unwrap();
	assert_eq!(
		restored.step_with(1000, &mut context, &updated),
		StepStatus::BudgetExhausted,
	);
	assert_eq!(
		restored.step(1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(43.0)))
	);
	assert_eq!(context.get(), 3);

	let mut unbound =
		Interpreter::restore(&mut unbound_memory, &image).unwrap();
	assert_eq!(
		unbound.step(1000),
		StepStatus::Failed(ScriptError::Thrown(Value::Undefined))
	);
}

#[test]
fn nested_guest_calls_supply_native_arguments_in_source_order() {
	fn record(
		context: &mut Vec<Vec<Value>>,
		frame: NativeFrame<'_, '_>,
	) -> NativeStep {
		let args: Vec<_> = frame.arguments().collect();
		let value = args.first().copied().unwrap_or(Value::Undefined);
		context.push(args);
		NativeStep {
			action: NativeAction::Return(value),
			work: NonZeroU64::MIN,
		}
	}

	let bindings = [NativeBinding {
		id: BINDING,
		max_step_work: NonZeroU64::MIN,
		step: record,
	}];
	let mut calls = Vec::new();
	let mut memory = [0; 64 * 250];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let long_name = "record_arguments_in_the_order_the_parser_emitted_them";
	interpreter.define_native(long_name, BINDING).unwrap();
	interpreter.start_module("throw record_arguments_in_the_order_the_parser_emitted_them(20, record_arguments_in_the_order_the_parser_emitted_them(22), 10,);").unwrap();

	for _ in 0..2000 {
		match interpreter.step_with(1, &mut calls, &bindings) {
			StepStatus::BudgetExhausted => {}
			status => {
				assert_eq!(
					status,
					StepStatus::Failed(ScriptError::Thrown(Value::Number(
						20.0
					)))
				);
				assert_eq!(
					calls,
					[
						vec![Value::Number(22.0)],
						vec![
							Value::Number(20.0),
							Value::Number(22.0),
							Value::Number(10.0)
						]
					]
				);
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn committed_native_effect_survives_later_exhaustion() {
	fn record(
		context: &mut Vec<Value>,
		frame: NativeFrame<'_, '_>,
	) -> NativeStep {
		context.push(frame.arguments().next().unwrap_or(Value::Undefined));
		NativeStep {
			action: NativeAction::Return(Value::Number(42.0)),
			work: WORK,
		}
	}

	let mut original_memory = [0; 64 * 300];
	let mut larger_memory = [0; 64 * 400];
	let mut interpreter = Interpreter::new(&mut original_memory).unwrap();
	let bindings = [NativeBinding {
		id: BINDING,
		max_step_work: WORK,
		step: record,
	}];
	let mut effects = Vec::new();
	interpreter.define_native("record", BINDING).unwrap();
	interpreter
		.start_module("record(1); throw record(2, 3, 4, 5, 6, 7, 8, 9, 10);")
		.unwrap();

	assert_eq!(
		interpreter.step_with(1000, &mut effects, &bindings),
		StepStatus::BudgetExhausted
	);
	assert_eq!(effects, [Value::Number(1.0)]);

	while interpreter.collect_step() != emplace_js::Collection::Complete {}
	while interpreter.create_object().is_ok() {}

	assert_eq!(
		interpreter.step_with(10_000, &mut effects, &bindings),
		StepStatus::MemoryExhausted
	);
	assert_eq!(effects, [Value::Number(1.0)]);

	let mut interpreter =
		interpreter.replace_memory(&mut larger_memory).unwrap();
	original_memory.fill(0xff);
	assert_eq!(
		interpreter.step_with(1000, &mut effects, &bindings),
		StepStatus::BudgetExhausted
	);
	assert_eq!(
		interpreter.step(2),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(effects, [Value::Number(1.0), Value::Number(2.0)]);
}

#[test]
fn missing_callee_throws_before_argument_evaluation() {
	fn record(effects: &mut usize, _: NativeFrame<'_, '_>) -> NativeStep {
		*effects += 1;
		NativeStep {
			action: NativeAction::Return(Value::Undefined),
			work: NonZeroU64::MIN,
		}
	}

	let mut effects = 0;
	let mut memory = [0; 64 * 128];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let bindings = [NativeBinding {
		id: BINDING,
		max_step_work: NonZeroU64::MIN,
		step: record,
	}];
	interpreter.define_native("record", BINDING).unwrap();
	interpreter.start_module("missing(record());").unwrap();
	assert_eq!(
		interpreter.step_with(1000, &mut effects, &bindings),
		StepStatus::Failed(ScriptError::Reference { offset: 0 })
	);
	assert_eq!(effects, 0);
}

#[test]
fn a_snapshot_inside_a_reentrant_call_preserves_returns_and_throws() {
	use emplace_js::NativeResume;

	fn bridge(
		context: &mut Rc<Cell<u32>>,
		frame: NativeFrame<'_, '_>,
	) -> NativeStep {
		context.set(context.get() + 1);
		let mut state = frame.state();
		let action = match frame.resume() {
			None => {
				assert_eq!(state[0], 0);
				state[0] = 41;
				NativeAction::CallArgument { index: 0, state }
			}
			Some(NativeResume::Return(Value::Number(number))) => {
				NativeAction::Return(Value::Number(
					number + f64::from(state[0]),
				))
			}
			Some(NativeResume::Throw(Value::Number(number))) => {
				NativeAction::Throw(Value::Number(number - f64::from(state[0])))
			}
			other => panic!("unexpected completion {other:?}"),
		};
		NativeStep {
			action,
			work: NonZeroU64::MIN,
		}
	}

	fn checkpoint(
		context: &mut Rc<Cell<u32>>,
		_: NativeFrame<'_, '_>,
	) -> NativeStep {
		context.set(context.get() + 1);
		NativeStep {
			action: NativeAction::Return(Value::Undefined),
			work: WORK,
		}
	}

	let bindings = [
		NativeBinding {
			id: BindingId(1),
			max_step_work: NonZeroU64::MIN,
			step: bridge,
		},
		NativeBinding {
			id: BindingId(2),
			max_step_work: WORK,
			step: checkpoint,
		},
	];
	for (statement, answer) in [("return 1;", 142.0), ("throw 83;", 42.0)] {
		let source = format!(
			"throw 100 + bridge(function () {{ checkpoint(); {statement} }});"
		);
		let mut original_memory = [0; 32 * 1024];
		let mut restored_memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut original_memory).unwrap();
		let mut context = Rc::new(Cell::new(0));
		interpreter.define_native("bridge", BindingId(1)).unwrap();
		interpreter
			.define_native("checkpoint", BindingId(2))
			.unwrap();
		interpreter.start_module(&source).unwrap();

		assert_eq!(
			interpreter.step_with(1000, &mut context, &bindings),
			StepStatus::BudgetExhausted
		);
		assert_eq!(context.get(), 2);

		let interpreter = std::thread::scope(|scope| {
			scope
				.spawn(move || {
					assert_eq!(
						interpreter.collect_step(),
						emplace_js::Collection::InProgress
					);
					interpreter
				})
				.join()
				.unwrap()
		});

		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut interpreter = std::thread::scope(|scope| {
			scope
				.spawn(move || {
					let mut interpreter = interpreter;
					for _ in 0..4096 {
						if interpreter.collect_step()
							== emplace_js::Collection::Complete
						{
							return interpreter;
						}
					}
					panic!("background collection did not finish");
				})
				.join()
				.unwrap()
		});
		let expected =
			StepStatus::Failed(ScriptError::Thrown(Value::Number(answer)));
		assert_eq!(
			interpreter.step_with(1000, &mut context, &bindings),
			expected
		);
		assert_eq!(context.get(), 3);
		context.set(2);
		let mut restored =
			Interpreter::restore(&mut restored_memory, &snapshot).unwrap();
		assert_eq!(restored.step_with(1000, &mut context, &bindings), expected);
		assert_eq!(context.get(), 3);
	}
}
