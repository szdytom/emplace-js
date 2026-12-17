use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

const RESULT: StepStatus =
	StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));

fn run(source: &str, budget: u64) {
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(interpreter.step(budget), RESULT);
}

fn run_snapshots(source: &str, budget: u64) {
	let mut memory = vec![0; 96 * 1024];
	let mut destination = vec![0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..4000 {
		let status = interpreter.step(budget);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, RESULT);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("instanceof evaluation did not finish");
}

const DISPATCH: &str = r#"
	class Base {}
	class Derived extends Base {}
	const base = new Base();
	const derived = new Derived();
	if (!(base instanceof Base) || !(derived instanceof Base) ||
		!(derived instanceof Derived) || base instanceof Derived) throw 1;
	const array = [];
	if (!(array instanceof Array) || !({} instanceof Object) ||
		!(new Date() instanceof Date) || !(new Map() instanceof Map) ||
		!(new Set() instanceof Set) || !(/x/ instanceof RegExp) ||
		!(new Error() instanceof Error) ||
		!(new Uint8Array(1) instanceof Uint8Array) ||
		!(function() {} instanceof Function) ||
		function() {} instanceof Array) throw 2;
	try { array instanceof Function.prototype; throw 3; }
	catch (error) { if (!(error instanceof TypeError)) throw error; }
	if (Object.prototype instanceof Object) throw 4;
	function Constructor() {}
	const bound = Constructor.bind(null);
	const instance = new Constructor();
	if (!(instance instanceof Constructor) || !(instance instanceof bound) ||
		!(bound[Symbol.hasInstance](instance)) ||
		new Constructor() instanceof bound === false) throw 5;
	if (!(function() {} instanceof bound) === false) throw 6;
	let receiver;
	const custom = {
		[Symbol.hasInstance](value) {
			receiver = this;
			return value === 7 ? 1 : 0;
		}
	};
	if (!(7 instanceof custom) || receiver !== custom ||
		8 instanceof custom || new Number(7) instanceof custom) throw 7;
	const falsy = { [Symbol.hasInstance]() { return ''; } };
	if (0 instanceof falsy) throw 8;
	const truthy = { [Symbol.hasInstance]() { return 'x'; } };
	if (!(0 instanceof truthy)) throw 9;
	try {
		({ [Symbol.hasInstance]: 1 }) instanceof 0;
		throw 10;
	} catch (error) {}
	try {
		0 instanceof { [Symbol.hasInstance]: 1 };
		throw 11;
	} catch (error) { if (!(error instanceof TypeError)) throw error; }
	const throwsGetter = {};
	Object.defineProperty(throwsGetter, Symbol.hasInstance, {
		get() { throw new RangeError('getter'); }
	});
	try { 0 instanceof throwsGetter; throw 12; }
	catch (error) { if (!(error instanceof RangeError)) throw error; }
	const target = function() {};
	const proxyConstructor = new Proxy(target, {});
	if (!(new target() instanceof proxyConstructor)) throw 13;
	const trap = new Proxy({}, {
		getPrototypeOf() { throw new URIError('proto'); }
	});
	const child = Object.create(trap);
	try { target[Symbol.hasInstance](child); throw 14; }
	catch (error) { if (!(error instanceof URIError)) throw error; }
	const protoGetter = Object.getOwnPropertyDescriptor({ get f() {} }, 'f').get;
	Object.defineProperty(protoGetter, 'prototype', {
		get() { throw new EvalError('prototype'); }
	});
	try { protoGetter[Symbol.hasInstance]({}); throw 15; }
	catch (error) { if (!(error instanceof EvalError)) throw error; }
	const intrinsic = Function.prototype[Symbol.hasInstance];
	if (typeof intrinsic !== 'function' ||
		intrinsic.name !== '[Symbol.hasInstance]' || intrinsic.length !== 1 ||
		intrinsic.call() !== false || intrinsic.call({}) !== false ||
		intrinsic.call(function() {}, 1) !== false) throw 16;
	const descriptor =
		Object.getOwnPropertyDescriptor(Function.prototype, Symbol.hasInstance);
	if (descriptor.writable !== false || descriptor.enumerable !== false ||
		descriptor.configurable !== false ||
		descriptor.value !== intrinsic) throw 17;
	throw 42;
"#;

#[test]
fn symbol_has_instance_dispatch_and_regressions() {
	run(DISPATCH, 50_000);
}

const RESUMABLE: &str = r#"
	let log = "";
	const key = Symbol.hasInstance;
	const H = {};
	Object.defineProperty(H, key, {
		get() {
			log += "g";
			return function(value) { log += "c"; return value === 1; };
		}
	});
	if (!(1 instanceof H) || log !== "gc") throw 1;
	const P = function() {};
	const instance = new P();
	const proxy = new Proxy(instance, {
		getPrototypeOf() { log += "p"; return P.prototype; }
	});
	if (!(proxy instanceof P) || log !== "gcp") throw 2;
	const g = Object.getOwnPropertyDescriptor({ get f() {} }, "f").get;
	Object.defineProperty(g, "prototype", {
		get() { log += "r"; return P.prototype; }
	});
	if (!(proxy instanceof g) || log !== "gcprp") throw 3;
	const bound = P.bind(null);
	if (!(instance instanceof bound) || !(proxy instanceof bound)) throw 4;
	throw 42;
"#;

#[test]
fn symbol_has_instance_survives_tiny_budget_snapshots() {
	run_snapshots(RESUMABLE, 3);
}
