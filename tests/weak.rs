use core::num::NonZeroU64;

use emplace_js::{
	BindingId, Collection, Interpreter, NativeAction, NativeBinding,
	NativeFrame, NativeStep, ScriptError, StepStatus, Value,
};

const COST: NonZeroU64 = NonZeroU64::new(2000).unwrap();

fn checkpoint(count: &mut u32, _: NativeFrame<'_, '_>) -> NativeStep {
	*count += 1;
	NativeStep {
		action: NativeAction::Return(Value::Undefined),
		work: COST,
	}
}

const BINDINGS: [NativeBinding<u32>; 1] = [NativeBinding {
	id: BindingId(1),
	max_step_work: COST,
	step: checkpoint,
}];

fn collect(interpreter: &mut Interpreter<'_>) {
	for _ in 0..5000 {
		if interpreter.collect_step() == Collection::Complete {
			return;
		}
	}
	panic!("collection did not finish");
}

#[test]
fn weak_references_keep_targets_for_the_job_and_preserve_cleared_targets() {
	let mut first = [0; 64 * 1024];
	let mut second = [0; 64 * 1024];
	let mut final_memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut first).unwrap();
	interpreter
		.define_native("checkpoint", BindingId(1))
		.unwrap();
	interpreter.start_module(
		"let target = {}; const weak = new WeakRef(target); target = undefined; checkpoint(); if (weak.deref() === undefined) throw 1; await 0; checkpoint(); if (weak.deref() === undefined) throw 42;",
	).unwrap();
	let mut checkpoints = 0;

	assert_eq!(
		interpreter.step_with(1000, &mut checkpoints, &BINDINGS),
		StepStatus::BudgetExhausted
	);
	assert_eq!(checkpoints, 1);
	collect(&mut interpreter);

	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut interpreter = Interpreter::restore(&mut second, &image).unwrap();
	assert_eq!(
		interpreter.step_with(1000, &mut checkpoints, &BINDINGS),
		StepStatus::BudgetExhausted
	);
	assert_eq!(checkpoints, 2);
	collect(&mut interpreter);

	image.resize(interpreter.snapshot_size(), 0);
	interpreter.capture(&mut image).unwrap();
	let mut restored = Interpreter::restore(&mut final_memory, &image).unwrap();
	assert_eq!(
		restored.step(1000),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(checkpoints, 2);
}

#[test]
fn weak_ref_checks_the_target_and_method_receiver() {
	for source in [
		"WeakRef({});",
		"new WeakRef(1);",
		"const detached = new WeakRef({}).deref; detached();",
	] {
		let mut bytes = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			interpreter.step(1000),
			StepStatus::Failed(ScriptError::Type),
			"{source}"
		);
	}
}
