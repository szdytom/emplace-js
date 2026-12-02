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
	for _ in 0..15_000 {
		if interpreter.collect_step() == Collection::Complete {
			return;
		}
	}
	panic!("collection did not finish");
}

#[test]
fn weak_map_reaches_an_ephemeron_fixed_point_and_clears_a_key_value_cycle() {
	let mut bytes = vec![0; 128 * 1024];
	let mut other = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.define_native("checkpoint", BindingId(1))
		.unwrap();
	interpreter.start_module(
		r#"
		const rooted = {};
		let shared = {};
		const first = new WeakMap([[shared, { result: 42 }]]);
		const second = new WeakMap([[rooted, shared]]);
		shared = null;
		let key = {};
		let value = {key};
		const cycle = new WeakMap([[key, value]]);
		const weakKey = new WeakRef(key);
		const weakValue = new WeakRef(value);
		key = null;
		value = null;
		await 0;
		checkpoint();
		if (weakKey.deref() !== undefined || weakValue.deref() !== undefined || cycle.has(rooted)) throw 1;
		throw first.get(second.get(rooted)).result;
		"#,
	).unwrap();
	let mut checkpoints = 0;
	for _ in 0..10 {
		assert_eq!(
			interpreter.step_with(1000, &mut checkpoints, &BINDINGS),
			StepStatus::BudgetExhausted,
		);
		if checkpoints == 1 {
			break;
		}
	}
	assert_eq!(checkpoints, 1);
	let mut image = vec![0; interpreter.snapshot_size()];
	for _ in 0..10_000 {
		assert_eq!(interpreter.collect_step(), Collection::InProgress);
		interpreter.capture(&mut image).unwrap();
		let cleared = image[16..]
			.as_chunks::<64>()
			.0
			.iter()
			.any(|record| record[0] == 215 && record[8..12] == [0; 4]);
		if cleared {
			let mut restored =
				Interpreter::restore(&mut other, &image).unwrap();
			collect(&mut restored);
			assert_eq!(
				restored.step(1000),
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			);
			return;
		}
	}
	panic!("collection did not clear the weak map entry");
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

#[derive(Default)]
struct CleanupContext {
	checkpoints: u32,
	values: Vec<Value>,
}

fn cleanup_checkpoint(
	context: &mut CleanupContext,
	_: NativeFrame<'_, '_>,
) -> NativeStep {
	context.checkpoints += 1;
	NativeStep {
		action: NativeAction::Return(Value::Undefined),
		work: COST,
	}
}

fn report_cleanup(
	context: &mut CleanupContext,
	frame: NativeFrame<'_, '_>,
) -> NativeStep {
	context.values.push(frame.arguments().next().unwrap());
	NativeStep {
		action: NativeAction::Return(Value::Undefined),
		work: NonZeroU64::MIN,
	}
}

const CLEANUP_BINDINGS: [NativeBinding<CleanupContext>; 2] = [
	NativeBinding {
		id: BindingId(1),
		max_step_work: COST,
		step: cleanup_checkpoint,
	},
	NativeBinding {
		id: BindingId(2),
		max_step_work: NonZeroU64::MIN,
		step: report_cleanup,
	},
];

fn finalize(
	interpreter: &mut Interpreter<'_>,
	context: &mut CleanupContext,
) -> StepStatus {
	for _ in 0..10_000 {
		match interpreter.step_with(3, context, &CLEANUP_BINDINGS) {
			StepStatus::BudgetExhausted => {}
			result => return result,
		}
	}
	panic!("cleanup did not finish");
}

#[test]
fn collector_queues_cleanup_and_restores_it_between_collector_steps() {
	let mut bytes = [0; 64 * 1024];
	let mut second = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.define_native("checkpoint", BindingId(1))
		.unwrap();
	interpreter.define_native("report", BindingId(2)).unwrap();
	interpreter.start_module(
		"let target = {}; const registry = new FinalizationRegistry(function (held) { report(held); }); registry.register(target, 42); target = null; checkpoint(); await 0;",
	).unwrap();
	let mut context = CleanupContext::default();
	assert_eq!(
		interpreter.step_with(1000, &mut context, &CLEANUP_BINDINGS),
		StepStatus::BudgetExhausted
	);
	assert_eq!(context.checkpoints, 1);

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	for _ in 0..5000 {
		assert_eq!(interpreter.collect_step(), Collection::InProgress);
		interpreter.capture(&mut snapshot).unwrap();
		let queued = snapshot[16..]
			.as_chunks::<64>()
			.0
			.iter()
			.any(|record| record[0] == 46 && record[8..12] != [0; 4]);
		if queued {
			assert!(context.values.is_empty());
			let mut restored =
				Interpreter::restore(&mut second, &snapshot).unwrap();
			assert_eq!(
				finalize(&mut restored, &mut context),
				StepStatus::Complete
			);
			assert_eq!(context.values, [Value::Number(42.0)]);
			assert_eq!(context.checkpoints, 1);
			collect(&mut restored);
			assert_eq!(
				finalize(&mut restored, &mut context),
				StepStatus::Complete
			);
			assert_eq!(context.values, [Value::Number(42.0)]);
			return;
		}
	}
	panic!("collector did not queue cleanup");
}

#[test]
fn unregister_cancels_queued_cleanup() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.define_native("checkpoint", BindingId(1))
		.unwrap();
	interpreter.define_native("report", BindingId(2)).unwrap();
	interpreter.start_module(
		"const token = {}; let target = {}; const registry = new FinalizationRegistry(report); registry.register(target, 42, token); target = null; checkpoint(); if (!registry.unregister(token)) throw 1; if (registry.unregister(token)) throw 2; await 0;",
	).unwrap();
	let mut context = CleanupContext::default();
	assert_eq!(
		interpreter.step_with(1000, &mut context, &CLEANUP_BINDINGS),
		StepStatus::BudgetExhausted
	);
	collect(&mut interpreter);
	assert!(context.values.is_empty());
	assert_eq!(
		finalize(&mut interpreter, &mut context),
		StepStatus::Complete
	);
	assert!(context.values.is_empty());
}
