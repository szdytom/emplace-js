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

fn drive_snapshot_script(source: &str, budget: u64, expected: ScriptError) {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for _ in 0..20_000 {
		let status = interpreter.step(budget);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, StepStatus::Failed(expected));
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot).unwrap();
	}
	panic!("script did not finish");
}

#[test]
fn weak_ref_and_finalization_registry_expose_es2025_prototypes_and_subclasses()
{
	let source = r#"
		const checked = (condition, code) => { if (!condition) throw code; };
		const descriptor = (owner, key) => Object.getOwnPropertyDescriptor(owner, key);
		checked(typeof WeakRef === "function" && typeof FinalizationRegistry === "function", 1);
		checked(WeakRef.length === 1 && WeakRef.name === "WeakRef", 2);
		checked(Object.getPrototypeOf(WeakRef) === Function.prototype, 3);
		checked(Object.getPrototypeOf(WeakRef.prototype) === Object.prototype, 4);
		checked(WeakRef.prototype.constructor === WeakRef, 5);
		checked(descriptor(WeakRef, "prototype").writable === false, 6);
		checked(descriptor(WeakRef, "prototype").configurable === false, 7);
		checked(descriptor(WeakRef, "name").writable === false, 8);
		checked(descriptor(WeakRef, "length").configurable === true, 9);
		checked(WeakRef.prototype.deref.length === 0 && WeakRef.prototype.deref.name === "deref", 10);
		checked(descriptor(WeakRef.prototype, "deref").writable === true, 11);
		checked(descriptor(WeakRef.prototype, Symbol.toStringTag).value === "WeakRef", 12);
		checked(descriptor(WeakRef.prototype, Symbol.toStringTag).writable === false, 13);
		checked(Object.prototype.toString.call(new WeakRef({})) === "[object WeakRef]", 14);

		checked(FinalizationRegistry.length === 1 && FinalizationRegistry.name === "FinalizationRegistry", 15);
		checked(Object.getPrototypeOf(FinalizationRegistry) === Function.prototype, 16);
		checked(Object.getPrototypeOf(FinalizationRegistry.prototype) === Object.prototype, 17);
		checked(FinalizationRegistry.prototype.constructor === FinalizationRegistry, 18);
		checked(FinalizationRegistry.prototype.register.length === 2, 19);
		checked(FinalizationRegistry.prototype.register.name === "register", 20);
		checked(FinalizationRegistry.prototype.unregister.length === 1, 21);
		checked(FinalizationRegistry.prototype.unregister.name === "unregister", 22);
		checked(descriptor(FinalizationRegistry.prototype, Symbol.toStringTag).value === "FinalizationRegistry", 23);
		checked(Object.prototype.toString.call(new FinalizationRegistry(() => {})) === "[object FinalizationRegistry]", 24);

		const target = {};
		const weak = new WeakRef(target);
		checked(weak instanceof WeakRef && Object.getPrototypeOf(weak) === WeakRef.prototype, 25);
		checked(weak.deref() === target, 26);
		weak.extra = 41;
		weak.deref = () => 7;
		checked(weak.extra === 41 && weak.deref() === 7, 27);
		delete weak.deref;
		checked(weak.deref() === target, 28);

		const symbol = Symbol("target");
		const symbolWeak = new WeakRef(symbol);
		checked(symbolWeak.deref() === symbol, 29);
		checked(new WeakRef(Symbol.hasInstance).deref() === Symbol.hasInstance, 30);

		let rejected = false;
		try { WeakRef({}); } catch (error) { rejected = error instanceof TypeError; }
		checked(rejected, 31);
		rejected = false;
		try { new WeakRef(Symbol.for("registered")); } catch (error) { rejected = error instanceof TypeError; }
		checked(rejected, 32);

		const newTarget = function () {}.bind(null);
		let getterCalls = 0;
		Object.defineProperty(newTarget, "prototype", {
			get() {
				getterCalls++;
				return Array.prototype;
			}
		});
		const reflected = Reflect.construct(WeakRef, [{}], newTarget);
		checked(Object.getPrototypeOf(reflected) === Array.prototype && getterCalls === 1, 33);
		const fallbackTarget = function () {};
		fallbackTarget.prototype = null;
		checked(
			Object.getPrototypeOf(Reflect.construct(WeakRef, [{}], fallbackTarget)) === WeakRef.prototype,
			34
		);
		checked(
			Object.getPrototypeOf(Reflect.construct(FinalizationRegistry, [() => {}], fallbackTarget)) ===
				FinalizationRegistry.prototype,
			35
		);

		class DerivedWeakRef extends WeakRef {}
		const derived = new DerivedWeakRef(symbol);
		checked(derived instanceof DerivedWeakRef && derived instanceof WeakRef, 36);
		checked(Object.getPrototypeOf(derived) === DerivedWeakRef.prototype, 37);
		checked(derived.deref() === symbol, 38);

		const registry = new FinalizationRegistry(function () {});
		const token = {};
		const symbolToken = Symbol("token");
		checked(registry instanceof FinalizationRegistry, 39);
		checked(registry.register(target, 42) === undefined, 40);
		checked(registry.register(target, 42, token) === undefined, 41);
		checked(registry.unregister(token) === true, 42);
		checked(registry.unregister(token) === false, 43);
		checked(registry.register(symbol, 1, symbol) === undefined, 44);
		checked(registry.unregister(symbol) === true, 45);
		checked(registry.register(Symbol.hasInstance, 2, symbolToken) === undefined, 46);
		checked(registry.unregister(symbolToken) === true, 47);
		rejected = false;
		try { registry.register(target, target); } catch (error) { rejected = error instanceof TypeError; }
		checked(rejected, 48);
		rejected = false;
		try { registry.register(symbol, symbol); } catch (error) { rejected = error instanceof TypeError; }
		checked(rejected, 49);
		rejected = false;
		try { registry.register(Symbol.for("registered"), 1); } catch (error) { rejected = error instanceof TypeError; }
		checked(rejected, 50);
		rejected = false;
		try { registry.register(target, 1, Symbol.for("registered")); } catch (error) { rejected = error instanceof TypeError; }
		checked(rejected, 51);

		for (const call of [
			() => WeakRef.prototype.deref.call({}),
			() => WeakRef.prototype.deref.call(registry),
			() => FinalizationRegistry.prototype.register.call({}, target),
			() => FinalizationRegistry.prototype.register.call(weak, target),
			() => FinalizationRegistry.prototype.unregister.call({}, token),
			() => FinalizationRegistry.prototype.unregister.call(token, token),
		]) {
			rejected = false;
			try { call(); } catch (error) { rejected = error instanceof TypeError; }
			checked(rejected, 52);
		}

		const sealed = new WeakRef({});
		sealed.value = 9;
		Object.seal(sealed);
		checked(Object.isSealed(sealed) && sealed.value === 9, 53);
		const frozen = new FinalizationRegistry(() => {});
		frozen.value = 10;
		Object.freeze(frozen);
		checked(Object.isFrozen(frozen) && frozen.value === 10, 54);
		const prototype = {};
		const movable = new FinalizationRegistry(() => {});
		Object.setPrototypeOf(movable, prototype);
		checked(Object.getPrototypeOf(movable) === prototype, 55);
		throw 42;
	"#;
	drive_snapshot_script(source, 13, ScriptError::Thrown(Value::Number(42.0)));
}

#[test]
fn weak_ref_constructor_prototype_getter_survives_snapshots_and_gc() {
	let source = r#"
		let calls = 0;
		const target = Symbol("kept");
		const newTarget = function () {}.bind(null);
		Object.defineProperty(newTarget, "prototype", {
			get() {
				calls++;
				return WeakRef.prototype;
			}
		});
		const weak = Reflect.construct(WeakRef, [target], newTarget);
		if (calls !== 1) throw 1;
		if (Object.getPrototypeOf(weak) !== WeakRef.prototype) throw 2;
		if (weak.deref() !== target) throw 3;
		let registryCalls = 0;
		const registryNewTarget = function () {}.bind(null);
		Object.defineProperty(registryNewTarget, "prototype", {
			get() {
				registryCalls++;
				return Array.prototype;
			}
		});
		const registry = Reflect.construct(
			FinalizationRegistry,
			[function () {}],
			registryNewTarget
		);
		if (registryCalls !== 1) throw 6;
		if (Object.getPrototypeOf(registry) !== Array.prototype) throw 7;
		const thrownTarget = {};
		const abrupt = function () {}.bind(null);
		Object.defineProperty(abrupt, "prototype", {
			get() { throw thrownTarget; }
		});
		try {
			Reflect.construct(WeakRef, [{}], abrupt);
			throw 4;
		} catch (error) {
			if (error !== thrownTarget) throw 5;
		}
		throw 42;
	"#;
	drive_snapshot_script(source, 9, ScriptError::Thrown(Value::Number(42.0)));
}

#[test]
fn collector_queues_cleanup_for_symbol_targets() {
	let mut bytes = [0; 64 * 1024];
	let mut second = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.define_native("checkpoint", BindingId(1))
		.unwrap();
	interpreter.define_native("report", BindingId(2)).unwrap();
	interpreter.start_module(
		"let target = Symbol('target'); const registry = new FinalizationRegistry(function (held) { report(held); }); registry.register(target, 42); target = null; checkpoint(); await 0;",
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
			return;
		}
	}
	panic!("collector did not queue symbol cleanup");
}
