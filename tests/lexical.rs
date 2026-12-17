use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..10_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn named_function_expressions_keep_a_private_immutable_binding() {
	for source in [
		"let inner = 900;
		 const run = function inner(n, self = inner) {
		   if (n !== 0) return self(n - 1);
		   return inner === self ? 42 : 900;
		 };
		 const desc = Object.getOwnPropertyDescriptor(run, 'name');
		 if (inner === 900 && desc.value === 'inner' && !desc.writable &&
		     !desc.enumerable && desc.configurable) throw run(3);",
		"const run = function inner(inner) { return inner; };
		 if (typeof inner === 'undefined') throw run(42);",
		"const run = function inner() {
		   const captured = () => inner;
		   try { inner = 900; }
		   catch (e) { if (e.constructor === TypeError) return captured(); }
		 };
		 delete run.name;
		 if (run() === run) throw 42;",
		"const run = async function inner(n) {
		   if (n > 0) return await inner(n - 1);
		   return 42;
		 };
		 if (run.name === 'inner' && run.prototype === undefined)
		   throw await run(2);",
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
	for source in [
		"const run = function eval() {};",
		"const run = async function arguments() {};",
		"function run duplicate() {}",
		"const obj = { run duplicate() {} };",
		"if (false) async function ignored() {}",
		"for (;;) async function ignored() {}",
		"class C {} export default async function C() {}",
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
fn a_named_default_async_function_binds_its_name_during_instantiation() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"
		const answer = await read();
		export default async function read() { return 42; }
		throw answer;
	",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn a_named_closure_and_its_compiled_name_survive_restoration() {
	let name = "recursiveName".repeat(8);
	let source = format!(
		"const run = function {name}(n, next = {name}) {{
		   if (n === 0) return 42;
		   return next(n - 1);
		 }};
		 if (run.name === '{name}') throw run(2);"
	);
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(&source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1500 {
		let status = interpreter.step(7);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut destination, &image)
			.unwrap_or_else(|error| {
				panic!("restore at budget boundary {boundary}: {error:?}")
			});
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("named closure did not finish");
}

#[test]
fn rest_parameters_collect_trailing_arguments_in_source_order() {
	for source in [
		"function f(first, ...tail) { return tail.length === 2 ? first + tail[0] + tail[1] : 0; } throw f(10, 20, 12);",
		"const f = (...values) => values.length; if (f() === 0 && f(undefined) === 1) throw 42;",
		"const f = async (head, ...values) => head + await values[0]; throw await f(20, 22);",
		"const obj = { build(...parts) { return this.base + parts[0]; }, base: 40 }; throw obj.build(2);",
		"function f(ignored, ...values) { if (values.length === 0) return 42; } throw f();",
		"function f(...values) { 'use strict'\n + ' continued'; return values[0]; } throw f(42);",
		"function C(...values) { this.n = values[1]; } throw (new C(0, 42)).n;",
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
	for source in [
		"function f(...values,) {}",
		"function f(...values, later) {}",
		"function f(...values = []) {}",
		"function f(...) {}",
		"function f(x, ...x) {}",
		"function f(...values) { 'use strict' }",
		"const f = (...values) => { 'another'; 'use strict'; };",
		"Function('...values', '\"use strict\";');",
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
fn partial_rest_array_survives_restoration_during_scope_setup() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("const f = (head, ...tail) => head + tail[0] + tail[1] + tail[2] + tail[3] + tail[4]; throw f(2, 10, 10, 10, 8, 2);").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1500 {
		let status = interpreter.step(1);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored = Interpreter::restore(&mut destination, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("rest parameter setup did not finish");
}

#[test]
fn default_parameters_initialize_left_to_right_in_their_own_scope() {
	for source in [
		"let n = 0; function f(a = ++n, b = a + 40, ...tail) { return a + b + tail.length; } throw f();",
		"let n = 0; const f = (a = ++n, b = ++n) => a + b; throw f(42, null) + n;",
		"const f = (a = (() => ({x: 42}))().x, b = a) => b; throw f(undefined);",
		"let hidden = 42; function f(read = () => hidden) { let hidden = 0; return read(); } throw f();",
		"let hidden = 42; function f(read = () => hidden) { { var hidden = 0; } return read(); } throw f();",
		"function f(a = 41, read = () => a) { var a; a++; return read() + (a - 41); } throw f();",
		"function f(a = 40, read = () => a) { function a() { return 2; } return read() + a(); } throw f();",
		"function f(a) { function a() { return 42; } return a(); } throw f(0);",
		"const f = async (a = (async () => await 42)()) => await a; throw await f();",
		"const o = { getValue(n = this.n) { return n; }, n: 42 }; throw o.getValue();",
		"class C { constructor(a = 40, b = a + 2) { this.n = b; } } throw (new C()).n;",
		"let a = 1; const result = (a = 42); throw result;",
		"const async = (x) => x; let n; throw async(n = 42);",
		"function f(a = 42) { for (var a; false;) {} return a; } throw f();",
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

	for source in [
		"function f(a = a) {} f();",
		"function f(a = b, b = 42) {} f(undefined, 42);",
		"const f = (a = typeof b, b) => a; f(undefined, 42);",
		"function f(a = (b = 42), b) {} f();",
		"const o = { m(a = hidden) { function hidden() {} } }; o.m();",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				drive(&mut interpreter),
				StepStatus::Failed(ScriptError::Reference { .. })
			),
			"{source}"
		);
	}

	for source in [
		"function f(a = 1, a) {}",
		"function f(a = 1) { let a; }",
		"const f = (a = 1) => { 'other'; 'use strict'; };",
		"const f = async (a = await 1) => a;",
		"function f(a = await 1) {}",
		"Function('a = 42', '\"use strict\"; return a;');",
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
fn default_parameter_execution_and_body_setup_resume_from_snapshots() {
	let source = r#"
		let evaluations = 0;
		const f = (a = (() => { evaluations++; return 20; })(), b = () => a, c) => {
			var a;
			a += 2;
			return b() + a + evaluations - 1;
		};
		throw f(undefined, undefined, 99);
	"#;
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in (0..1500).step_by(3) {
		let status = interpreter.step(3);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored = Interpreter::restore(&mut destination, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
		assert_eq!(
			drive(&mut restored),
			expected,
			"restore at boundary {boundary}"
		);
	}
	panic!("default parameter setup did not finish");
}

#[test]
fn strict_arguments_are_unmapped_and_available_in_captured_function_scopes() {
	for source in [
		"function f(value, extra) { const copy = arguments; value = 0; arguments[1] = 99; if (copy !== arguments || extra !== 2 || Array.isArray(copy)) throw 1; return arguments[0] + arguments.length; } throw f(40, 2);",
		"function f(value) { const copy = arguments; const descriptor = Object.getOwnPropertyDescriptor(copy, 'length'); if (!descriptor.writable || !descriptor.configurable || descriptor.enumerable) throw 1; copy.length = 2; copy[1] = 2; const poison = Object.getOwnPropertyDescriptor(copy, 'callee'); if (poison.get !== poison.set || poison.enumerable || poison.configurable) throw 2; try { copy.callee; throw 3; } catch (error) { if (!(error instanceof TypeError)) throw error; } try { copy.callee = 0; throw 4; } catch (error) { if (!(error instanceof TypeError)) throw error; } if (Object.prototype.toString.call(copy) !== '[object Arguments]') throw 5; return Array.prototype.push.apply([], copy) + copy[0]; } throw f(40);",
		"function capture() { return () => arguments[0]; } const read = capture(42); throw read(100);",
		"function f(a = arguments[1], b) { return a; } throw f(undefined, 42);",
		"function f() { return eval('arguments[0];'); } throw f(42);",
		"const f = new Function('\"use strict\"; return arguments[0];'); throw f(42);",
		"class C { constructor() { this.value = arguments[0]; } get first() { return arguments.length; } } const x = new C(42); throw x.value + x.first;",
		"async function f() { await 0; return (() => arguments[0])(); } throw await f(42);",
		"const object = { method() { return arguments[0]; } }; throw object.method(42);",
	] {
		let mut memory = [0; 96 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
	let mut memory = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"throw (() => typeof arguments)() === 'undefined' ? 42 : 0;",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn arguments_objects_expose_the_intrinsic_iterator_property() {
	let source = r#"
		function inspect(a, b) {
			const iter = Symbol.iterator;
			const desc = Object.getOwnPropertyDescriptor(arguments, iter);
			if (desc.value !== Array.prototype.values || !desc.writable ||
			    desc.enumerable || !desc.configurable) throw 1;
			if (Object.getPrototypeOf(arguments) !== Object.prototype) throw 2;
			if (JSON.stringify([...arguments]) !== '[1,2]') throw 3;
			let total = 0;
			for (const value of arguments) total += value;
			const [first, second] = arguments;
			if (total !== 3 || first !== 1 || second !== 2) throw 4;
			Array.prototype.values = function* () { yield 99; };
			if (JSON.stringify([...arguments]) !== '[1,2]') throw 5;
			delete Array.prototype.values;
			Object.defineProperty(arguments, iter, {
				value() { return this.length === 2 ? 42 : 0; },
				configurable: true
			});
			if (arguments[iter]() !== 42) throw 6;
			delete arguments[iter];
			try { [...arguments]; throw 7; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		inspect(1, 2);
		throw 42;
	"#;
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn a_partly_materialized_arguments_object_restores_with_its_original_values() {
	let source = "function make() { return () => arguments; } const get = make(1, 2, 3, 4, 32); const args = get(); if (args !== get() || Object.keys(args).length !== 5) throw 0; throw args[0] + args[1] + args[2] + args[3] + args[4];";
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in (0..2000).step_by(3) {
		let status = interpreter.step(3);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored = Interpreter::restore(&mut destination, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
		assert_eq!(
			drive(&mut restored),
			expected,
			"restore at boundary {boundary}"
		);
	}
	panic!("arguments object did not finish");
}

#[test]
fn script_calls_use_strict_this_and_extract_function_values() {
	for source in [
		"const obj = { n: 42, read: function () { return this.n; } }; throw obj.read();",
		"const obj = { n: 42, read: function () { return this.n; } }; throw (obj['read'])();",
		"const arr = [function () { return this[1]; }, 42]; throw arr[0]();",
		"const obj = { read: function () { return this === undefined ? 42 : 0; } }; const f = obj.read; throw f();",
		"const obj = { read: function () { return this === undefined ? 42 : 0; } }; throw (false || obj.read)();",
		"const obj = { read: function () { return this === undefined ? 42 : 0; } }; throw (true ? obj.read : obj.read)();",
		"let f; const obj = { read: function () { return this === undefined ? 42 : 0; } }; throw (f = obj.read)();",
		"const a = {}; const obj = { read: function () { return this === undefined ? 42 : 0; } }; throw (a.f = obj.read)();",
		"const arr = []; const obj = { read: function () { return this === undefined ? 42 : 0; } }; throw (arr[0] = obj.read)();",
		"const obj = { read: function () { return this === undefined ? 42 : 0; } }; function call(f) { return f(); } throw call(obj.read);",
		"const obj = { read: function () { return this === undefined ? 42 : 0; } }; throw (await obj.read)();",
		"const obj = { n: 42, read: function () { return eval('this.n;'); } }; throw obj.read();",
		"throw this === undefined ? 42 : 0;",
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
fn async_receivers_and_lexically_captured_this_survive_snapshots() {
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(
		"const original = {
		    n: 20,
		    create: function () { return async () => { await 0; return this.n; }; }
		 };
		 const other = { n: 22, closure: original.create(), read: async function () { await 0; return this.n; } };
		 throw (await other.closure()) + (await other.read());"
	).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..300 {
		let status = interpreter.step(11);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut destination, &image)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("method calls did not finish");
}

#[test]
fn block_scopes_and_assignments_follow_lexical_binding_rules() {
	let cases = [
		(
			"let n = 0; while (n < 5) { const one = 1; n = n + one; } throw n;",
			5.0,
		),
		("let n = 4; { let n = 9; n = n + 1; } throw n;", 4.0),
		("let n, m; n = m = 42; throw n + m;", 84.0),
		(
			"let n = 41; const read = function () { return n; }; n = 42; throw read();",
			42.0,
		),
		(
			"let f; { let n = 40; f = function () { n = n + 1; return n; }; } f(); throw f();",
			42.0,
		),
		(
			"let make = function () { let n = 40; return function () { n = n + 1; return n; }; }; const f = make(); f(); throw f();",
			42.0,
		),
	];

	for (source, expected) in cases {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(expected))),
			"{source}"
		);
	}
}

#[test]
fn declarations_reject_duplicates_and_preserve_temporal_dead_zones() {
	let cases = [
		(
			"throw 1; if (false) { let n; const n = 2; }",
			ScriptError::Syntax { offset: 35 },
		),
		(
			"let n = 4; { throw n; let n = 6; }",
			ScriptError::Reference { offset: 19 },
		),
		("const n = n;", ScriptError::Reference { offset: 10 }),
		("const n = 1; n = 2;", ScriptError::Type),
		("let eval = 1;", ScriptError::Syntax { offset: 4 }),
	];

	for (source, expected) in cases {
		let mut memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(expected),
			"{source}"
		);
	}
}

#[test]
fn a_restored_closure_keeps_its_scope_after_the_declaring_block_exits() {
	let source = "let f; { let n = 41; f = function () { n = n + 1; return n; }; } throw f();";
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();

	for boundary in 0..1500 {
		if boundary % 7 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at boundary {boundary}: {error:?}")
				});
			assert_eq!(
				drive(&mut restored),
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
				"boundary {boundary}"
			);
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))) => {
				return;
			}
			status => panic!("unexpected status {status:?}"),
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn strict_function_parameters_bind_arguments_in_source_order() {
	for (source, expected) in [
		(
			"const f = function (x, y,) { let z = 1; x = x + z; return x * 10 + y; }; throw f(3, 2);",
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			"const f = function (x, y) { if (y === undefined) return x; }; throw f(42);",
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			"const f = function (x, x) { return x; };",
			StepStatus::Failed(ScriptError::Syntax { offset: 23 }),
		),
	] {
		let mut memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), expected, "{source}");
	}
}

#[test]
fn function_declarations_are_initialized_when_a_scope_opens() {
	for source in [
		"throw factorial(5) - 78; function factorial(n) { if (n < 2) return 1; return n * factorial(n - 1); }",
		"let outside; { outside = local; function local(n) { return n + 1; } } throw outside(41);",
		"function outer(inner) { return inner(); function inner() { return 0; } function inner() { return 42; } } throw outer(null);",
		"let n = 41; { function n() { return 90; } } function add() { return n + 1; } throw add();",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}",
		);
	}

	for source in [
		"function f() {} function f() {}",
		"{ function f() {} let f; }",
		"if (true) function f() {}",
		"function outer() { function f() {} let f; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				drive(&mut interpreter),
				StepStatus::Failed(ScriptError::Syntax { .. }),
			),
			"{source}"
		);
	}
}

#[test]
fn arrow_parameters_and_expression_bodies_share_lexical_closures() {
	for source in [
		"throw ((a, b,) => a * b)(6, 7);",
		"let add = x => y => x + y; throw add(40)(2);",
		"let f = () => ({value: 42}); throw f().value;",
		"let n = 40; let f = () => { n = n + 2; return n; }; throw f();",
		"let x = 1; throw ((x) + 1) + 40;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}",
		);
	}

	for source in [
		"const f = (a, a) => a;",
		"const f = (a)\n=> a;",
		"const f = a\n=> a;",
		"const f = eval => 0;",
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
fn for_let_closures_capture_their_own_iteration_and_initializer() {
	for source in [
		"let a, b; for (let i = 0, n = 40; i < 2; i = i + 1) { if (i === 0) { a = () => i + n; continue; } b = () => i; } throw a() + b() + 1;",
		"let read; for (let i = 0, saved = () => i; i < 3; i = i + 1) { read = saved; } if (typeof i === 'undefined') throw read() + 42;",
		"let a, b; for (let i = 0; i < 2; i++) { if (i === 0) a = () => i; else b = () => i; } throw a() + b() + 41;",
		"let result; for (const current = 42; true;) { result = current; break; } if (typeof current === 'undefined') throw result;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut other = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let expected =
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
		let mut reached = false;
		for boundary in 0..2500 {
			if boundary % 19 == 0 {
				let mut image = vec![0; interpreter.snapshot_size()];
				interpreter.capture(&mut image).unwrap();
				let mut restored = Interpreter::restore(&mut other, &image)
					.unwrap_or_else(|error| {
						panic!("restore at work step {boundary}: {error:?}")
					});
				assert_eq!(
					drive(&mut restored),
					expected,
					"{source} at work step {boundary}"
				);
			}
			match interpreter.step(1) {
				StepStatus::BudgetExhausted => {}
				status => {
					assert_eq!(status, expected, "{source}");
					reached = true;
					break;
				}
			}
		}
		assert!(reached, "evaluation did not finish");
	}
}

#[test]
fn object_binding_patterns_initialize_in_order_across_compiler_and_runtime_pauses()
 {
	let source = r#"
		let log = '';
		const key = { toString() { log += 'key;'; return 'selected'; } };
		function source() {
			log += 'source;';
			return {
				get present() { log += 'get;'; return 10; },
				selected: { inner: 20, '5': 7 },
				1: 4,
				nullish: null
			};
		}
		function fail() { throw 1; }
		function fallback(value) { log += 'default;'; return value + 1; }
		const {
			present,
			'literal': alias = fallback(present),
			[key]: { inner, '5': innerNumeric },
			1: numeric,
			nullish = fail(),
		} = source(), last = alias;
		if (present !== 10 || alias !== 11 || last !== 11 || inner !== 20
			|| innerNumeric !== 7 || numeric !== 4 || nullish !== null
			|| log !== 'source;get;default;key;') throw 2;
		function f() {
			{ var { a: repeated, b: repeated } = { a: 1, b: 42 }; }
			return repeated;
		}
		if (f() !== 42) throw 3;
		const {} = 1;
		try { let {} = undefined; throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { const { [fail()]: rejected } = null; throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { const { first = second, second } = {}; throw 6; }
		catch (error) { if (!(error instanceof ReferenceError)) throw error; }
		const sym = Symbol('removed');
		const kept = Symbol('kept');
		let reads = 0;
		const from = Object.create({ inherited: 88 });
		from.a = 10;
		from[sym] = 20;
		from[kept] = 32;
		Object.defineProperty(from, 'live', {
			enumerable: true,
			get() {
				reads++;
				if (removed !== 20 || this !== from) throw 7;
				return a;
			}
		});
		const { a, a: aliasA, [{ toString() { reads++; return sym; } }]: removed, ...rest } = from;
		if (a !== aliasA || reads !== 2 || rest.live + rest[kept] !== 42
			|| Object.hasOwn(rest, 'a') || Object.hasOwn(rest, sym) || Object.hasOwn(rest, 'inherited')
			|| Object.getPrototypeOf(rest) !== Object.prototype) throw 8;
		const { inner: { x, ...nested }, ...outer } = { inner: { x: 1, y: 2 }, z: 3 };
		if (x !== 1 || nested.y !== 2 || outer.z !== 3 || Object.hasOwn(outer, 'inner')) throw 9;
		const { 0: lead, ...trail } = '🎮';
		if (Object.hasOwn(trail, '0') || lead + trail[1] !== '🎮') throw 10;
		function defaults() { reads++; return { first: 12, second: 30 }; }
		const {
			missing: { first: defaultFirst, ...defaultRest } = defaults(),
			existing: { value: supplied } = fail()
		} = { existing: { value: 42 } };
		if (defaultFirst + defaultRest.second !== supplied || reads !== 3) throw 11;
		try { const { some: {} = fail() } = { some: null }; throw 12; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw f();
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..800 {
		let status = interpreter.step(29);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("object binding evaluation did not finish");
}

#[test]
fn array_binding_patterns_close_iterators_after_initialization_or_failure() {
	let source = r#"
		let log = '';
		const symbol = Symbol.iterator;
		function make(mode) {
			return {
				[symbol]() {
					let index = 0;
					return {
						get next() {
							log += 'next;';
							return function() {
								if (mode === 'step') throw 1;
								log += 'step;';
								return { value: mode === 'value' ? 42 : undefined, done: index++ > 0 };
							};
						},
						get return() {
							log += 'get;';
							return function() { log += 'close;'; if (mode === 'cleanup') throw 2; return {}; };
						}
					};
				}
			};
		}
		const [full] = make('value');
		if (full !== 42 || log !== 'next;step;get;close;') throw 3;
		log = '';
		const [] = make('value');
		if (log !== 'next;get;close;') throw 4;
		log = '';
		const [a = 40, b = 2, c] = make('done');
		if (a + b !== 42 || c !== undefined || log !== 'next;step;step;') throw 5;
		log = '';
		try { const [d] = make('step'); throw 6; }
		catch (err) { if (err !== 1 || log !== 'next;') throw err; }
		log = '';
		try { const [x] = make('cleanup'); throw 7; }
		catch (err) { if (err !== 2 || log !== 'next;step;get;close;') throw err; }
		log = '';
		function bad() { throw 8; }
		try { const [x = bad()] = make('cleanup'); throw 9; }
		catch (err) { if (err !== 8 || log !== 'next;step;get;close;') throw err; }
		const [[first, second] = [40, 2], { value }] = [undefined, { value: 42 }];
		const { source: [unit] } = { source: '🎮X' };
		if (first + second !== value || unit !== '🎮') throw 10;
		try { const [x] = 5; throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		log = '';
		const sequence = {
			[symbol]() {
				let index = 0;
				return {
					next() {
						const item = index++;
						return {
							get done() { log += 'd'; return item >= 3; },
							get value() {
								if (item === 0) throw 12;
								log += 'v';
								return item === 1 ? 20 : 22;
							}
						};
					},
					get return() { throw 13; }
				};
			}
		};
		const [, head, ...tail] = sequence;
		if (log !== 'ddvdvd' || tail.length !== 1 || head + tail[0] !== 42) throw 14;
		const [...{ length, 0: entry }] = [42, 0];
		if (length !== 2 || entry !== 42) throw 15;
		const [...[codePoint]] = '🎮';
		if (codePoint !== '🎮') throw 16;
		throw first + second;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..800 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("array binding evaluation did not finish");
}

#[test]
fn binding_rest_rejects_initializers_and_trailing_commas() {
	for source in [
		"const [...tail,] = [];",
		"const [...tail = []] = [];",
		"const [...{} = {}] = [];",
		"const {...rest,} = {};",
		"const {...rest = {}} = {};",
	] {
		let mut memory = [0; 16 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				interpreter.step(20_000),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn destructured_parameters_share_the_parameter_scope_across_restores() {
	let source = r#"
		function f(head, {pair: [x = head, ...tail]} = {pair: []}, read = () => x) {
			var x;
			x++;
			if (arguments[1] !== undefined || tail.length !== 0) throw 1;
			return x + read();
		}
		const g = async ([{n, ...properties}], offset = n) => await (offset + properties.m);
		const h = ({value}, ...[first, ...tail]) => first + tail.length + value;
		function tail(...{length}) { return length; }
		const empty = async (...[value = 1]) => await value;
		throw f(10) + await g([{n: 9, m: 5}])
			+ h({value: 1}, 1, 0, 0, 0, 0) + tail() + await empty();
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in (0..40_000).step_by(31) {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("destructured parameters did not finish");
}

#[test]
fn destructured_parameters_observe_strict_names_and_initialization_order() {
	for source in [
		"function f({x}, x) {}",
		"function f([x], {x}) {}",
		"function f({x}) { 'use strict'; }",
		"const f = ([x]) => { let x; };",
		"const f = async ({x = await 1}) => x;",
		"Function('{x}', '\"use strict\"; return x;');",
		"function f(...[x],) {}",
		"const f = (...[x] = []) => x;",
		"function f(x, ...{x}) {}",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let status = drive(&mut interpreter);
		assert!(
			matches!(status, StepStatus::Failed(ScriptError::Syntax { .. })),
			"{source}: {status:?}"
		);
	}

	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module("function f([x = y], {y}) {} f([], {y: 42});")
		.unwrap();
	assert!(matches!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Reference { .. })
	));
}

#[test]
fn catch_patterns_initialize_new_bindings_and_propagate_errors() {
	let source = r#"
		let read;
		let total = 0;
		try {
			try {
				throw {pair: [10], extra: 9};
			} catch ({pair: [x, y = x + 1], ...rest}) {
				read = () => x + y + rest.extra;
				throw [undefined];
			}
		} catch ([x = read(), y = x + 11]) {
			total = y;
		} finally {
			total++;
		}
		throw total;
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut destination = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..800 {
		let status = interpreter.step(17);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("catch binding patterns did not finish");
}

#[test]
fn catch_patterns_reject_duplicate_names_and_whole_pattern_defaults() {
	for source in [
		"try {} catch ({x, x}) {}",
		"try {} catch ([x]) { let x; }",
		"try {} catch ({x}) { var x; }",
		"try {} catch ([x] = []) {}",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let status = drive(&mut interpreter);
		assert!(
			matches!(status, StepStatus::Failed(ScriptError::Syntax { .. })),
			"{source}: {status:?}"
		);
	}
}

#[test]
fn loop_head_patterns_keep_each_iteration_scope_across_restores() {
	let source = r#"
		const closures = [];
		for (let {pair: [value, add = () => value]} of [{pair: [10]}, {pair: [20]}]) {
			closures.push(add);
			value++;
			continue;
		}
		var total = 2;
		for (var {n: total = total + 1} of [{}, {}]) {}
		for (const [initial] in {abc: 1, xyz: 2}) {
			if (initial === "a") total += 2;
		}
		for (let [i] = [0]; i < 4; i++) total++;
		throw closures[0]() + closures[1]() + total;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(23);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("loop head bindings did not finish");
}

#[test]
fn loop_head_patterns_enforce_declaration_rules() {
	for source in [
		"for (let [x, x] of []) {}",
		"for (const {x} of []) { var x; }",
		"for (var [x] = [] of []) {}",
		"for (let [x], [y] of []) {}",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let status = drive(&mut interpreter);
		assert!(
			matches!(status, StepStatus::Failed(ScriptError::Syntax { .. })),
			"{source}: {status:?}"
		);
	}

	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module("const x = []; for (let {x} of x) {}")
		.unwrap();
	assert!(matches!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Reference { .. })
	));
}

#[test]
fn destructuring_assignments_update_existing_names_and_return_the_source() {
	let source = r#"
		let first = 0;
		let second = 1;
		let tail;
		let rest;
		let calls = 0;
		function key() { calls++; return "other"; }
		const source = {pair: [, 10, 20], extra: 5};
		const result = ({pair: [first = 7, ...tail], [key()]: second = first + 7, ...rest} = source);
		if (result !== source || Object.keys(rest).length !== 1) throw 1;
		const list = [4];
		if (([first, second = second] = list) !== list) throw 2;
		throw first + second + tail[0] + tail.length + rest.extra + calls + 6;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(19);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("destructuring assignment did not finish");
}

#[test]
fn destructuring_assignments_enforce_strict_writes_and_rest_syntax() {
	for source in [
		"([eval] = [1]);",
		"({arguments} = {});",
		"let x; ([...x = []] = []);",
		"let x; ({...x,} = {});",
		"let x; ([...x,] = []);",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let status = drive(&mut interpreter);
		assert!(
			matches!(status, StepStatus::Failed(ScriptError::Syntax { .. })),
			"{source}: {status:?}"
		);
	}
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module("try { const x = 0; [x] = [42]; } catch (error) { if (error instanceof TypeError) throw 42; }")
		.unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn nested_literals_reuse_matching_delimiters_during_lookahead() {
	let source = format!("{}0{}; throw 42;", "[".repeat(256), "]".repeat(256));
	let mut memory = vec![0; 512 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(&source).unwrap();
	assert_eq!(
		interpreter.step(24_000),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn destructuring_member_targets_evaluate_in_order_across_restores() {
	let source = r#"
		let log = "";
		let assigned = 0;
		const bag = {set x(v) { log += "s"; assigned = v; }};
		function target() { log += "t"; return bag; }
		function key() { log += "k"; return "n"; }
		function init() { log += "i"; return 10; }
		const computed = {toString() { log += "c"; return "x"; }};
		const source = {
			get n() { log += "g"; return undefined; },
			get extra() { log += "r"; return 20; }
		};
		({[key()]: target()[computed] = init(), ...target().rest} = source);
		if (log !== "ktgicstr") throw log;
		log = "";
		const iterable = {[Symbol.iterator]() {
			log += "o";
			return {
				next() { log += "n"; return {value: 7}; },
				return() { log += "z"; return {}; }
			};
		}};
		[, target().last] = iterable;
		if (log !== "ontnz") throw log;
		[...target()["tail"]] = [5, 6];
		throw assigned + bag.rest.extra + bag.last + bag.tail[0];
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(29);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("destructuring member assignment did not finish");
}

#[test]
fn destructuring_closes_the_iterator_if_a_member_target_throws() {
	let source = r#"
		let closed = 0;
		const iterable = {[Symbol.iterator]() {
			return {
				next() { throw 1; },
				return() { closed++; throw 2; }
			};
		}};
		function target() { throw 41; }
		try { [target().x] = iterable; } catch (error) { throw error + closed; }
	"#;
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn destructuring_loop_targets_write_existing_bindings_and_members() {
	let source = r#"
		const target = {};
		let key;
		for ([target.value, , ...target.rest] of [[17, 0, 10], [100]]) break;
		for ({0: key} in {xyz: true}) {}
		if (key !== "x") throw 1;
		let log = "";
		const inner = {[Symbol.iterator]() {
			return {
				next() { throw 2; },
				return() { log += "I"; return {}; }
			};
		}};
		const outer = {[Symbol.iterator]() {
			return {
				next() { return {value: inner}; },
				return() { log += "O"; return {}; }
			};
		}};
		function fail() { throw 15; }
		try {
			for ([fail().value] of outer) {}
		} catch (error) {
			if (log !== "IO") throw 3;
			throw target.value + target.rest[0] + error;
		}
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(29);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("destructuring loop targets did not finish");
}

#[test]
fn comma_expressions_preserve_evaluation_order_and_remove_references() {
	let source = r#"
		let x = 0, y = 0;
		x = 1, x = 2;
		if (x++, x !== 3) throw 1;
		let trips = 0;
		for (x = 0, y = 0; y += 1, x < 3; x++, y += 2) trips++;
		do { y += 3; } while (x++, false);
		if (x !== 4 || y !== 13 || trips !== 3) throw 2;
		const object = {m() { return this; }};
		object[x = 5, "score"] = y;
		if (object.score !== 13 || x !== 5 || (0, object.m)() !== undefined) throw 3;
		if (!delete (0, object.score) || !("score" in object)) throw 4;
		let enumerated = 0;
		for (const key in x++, { a: 1, b: 2 }) enumerated++;
		if (x !== 6 || enumerated !== 2) throw 5;
		try {
			(0, eval)("x");
			throw 6;
		} catch (error) {
			if (!(error instanceof SyntaxError)) throw error;
		}
		if ((0, eval)('"use strict"; typeof x') !== "undefined") throw 7;
		function result() { return x++, y + trips + 26; }
		throw y = 13, result();
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut destination = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(23);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("comma expressions did not finish");
}

#[test]
fn comma_expressions_cannot_be_targets_or_unparenthesized_of_sources() {
	for source in [
		"let x, y; (x, y) = 1;",
		"let x; for (x of [], []) {}",
		"const o = {[0, 1]: 2};",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let status = drive(&mut interpreter);
		assert!(
			matches!(status, StepStatus::Failed(ScriptError::Syntax { .. })),
			"{source}: {status:?}"
		);
	}
}

#[test]
fn unicode_identifiers_keep_the_same_names_across_source_and_escape_spellings()
{
	let source = r#"
		const café = 13;
		const 𐐀 = caf\u00e9;
		const x\u{200C}\u{200d} = 𐐀 + 7;
		const \u{000000000000000000000010401} = x‌‍;
		const prefixAcrossMultipleSourceChunksAndFurthermore\u0041 = \u{10401};
		const a\u0073ync = value => value + 2;
		const obj = {
			\u0069f: a\u0073ync(𐐁),
			g\u0065t() { return this.\u{69}f; },
			𐐀() { return this["\u{10400}"] === obj.\u{10400}; }
		};
		class Example {
			\u0064efault() { return obj.get(); }
			\u0073tatic() { return 1; }
			st\u0061tic = 2;
		}
		const instance = new Example();
		const generated = Function('𐐀', '"use strict"; return 𐐀 + 1;');
		const result = eval('const 𐐀 = 42; 𐐀;');
		if (obj.𐐀() && instance.default() === 22 && instance.static === 2 &&
		    prefixAcrossMultipleSourceChunksAndFurthermoreA === 20 && generated(41) === 42)
			throw result;
		throw 0;
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut destination = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..4000 {
		match interpreter.step(3) {
			StepStatus::BudgetExhausted => {
				let mut snapshot = vec![0; interpreter.snapshot_size()];
				interpreter.capture(&mut snapshot).unwrap();
				core::mem::swap(&mut memory, &mut destination);
				interpreter = Interpreter::restore(&mut memory, &snapshot)
					.unwrap_or_else(|error| {
						panic!("restore at boundary {boundary}: {error:?}")
					});
			}
			status => {
				assert_eq!(
					status,
					StepStatus::Failed(ScriptError::Thrown(Value::Number(
						42.0
					)))
				);
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn escaped_keywords_and_invalid_identifier_code_points_are_syntax_errors() {
	for source in [
		r"const \u0069f = 1;",
		r"const aw\u0061it = 1;",
		r"const \u0065val = 1;",
		r"const constr\u{110000} = 1;",
		r"const \u{d800} = 1;",
		r"const \u0030name = 1;",
		r"const \u200cname = 1;",
		r"const x\u002d = 1;",
		r"const name\u{} = 1;",
		r"const name\u123 = 1;",
		r"const name\x31 = 1;",
		r"const 🦀 = 1;",
		r"const α = 1β;",
		r"const α = 0x1β;",
		r"const α = 1\u0061;",
		r"const x = class { g\u0065t value() {} };",
		r"const x = a\u0073ync () => {};",
		r"impor\u0074 './dep.js';",
	] {
		let mut memory = [0; 48 * 1024];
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
fn anonymous_definitions_receive_names_in_binding_initializers() {
	let source = r#"
		const direct = function () {};
		const wrapped = (((() => 1)));
		const gen = function* () {};
		const asyncGen = async function* () {};
		const asyncArrow = (async () => {});
		const Elsewhere = function kept() {};
		const comma = (0, function () {});
		const conditional = true ? function () {} : function () {};
		const nested = (x => function () {})();
		if (direct.name !== 'direct' || wrapped.name !== 'wrapped' || gen.name !== 'gen' ||
		    asyncGen.name !== 'asyncGen' || asyncArrow.name !== 'asyncArrow' ||
		    Elsewhere.name !== 'kept' || comma.name === 'comma' ||
		    conditional.name === 'conditional' || nested.name === 'nested') throw 1;

		let reassigned, opt, pattern;
		reassigned = (function () {});
		opt ??= () => {};
		[pattern = function* () {}] = [];
		const [one = () => {}, two = class { static recorded = this.name; }] = [];
		const {field: three = async function () {}} = {};
		function verify(parameter = () => {}, [defaulted = function () {}] = []) {
			return parameter.name === 'parameter' && defaulted.name === 'defaulted';
		}
		if (reassigned.name !== 'reassigned' || opt.name !== 'opt' ||
		    pattern.name !== 'pattern' || one.name !== 'one' || two.name !== 'two' ||
		    two.recorded !== 'two' || three.name !== 'three' || !verify()) throw 2;

		const object = { ident: function () {}, μ: class Named { static recorded = this.name; } };
		object.added = function () {};
		const desc = Object.getOwnPropertyDescriptor(object.ident, 'name');
		if (object.ident.name !== 'ident' || object.μ.name !== 'Named' ||
		    object.μ.recorded !== 'Named' || object.added.name === 'added' ||
		    !desc.configurable || desc.writable || desc.enumerable) throw 3;
		class Base { static initial = this.name; }
		const Derived = class extends Base { static initial = this.name; };
		if (Base.initial !== 'Base' || Derived.initial !== 'Derived') throw 4;
		const Existing = class { static name = 'custom'; };
		if (Existing.name !== 'custom') throw 5;
		throw 42;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2400 {
		let status = interpreter.step(19);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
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
	panic!("evaluation did not finish");
}

#[test]
fn function_length_counts_parameters_before_the_first_default_or_rest() {
	let source = r#"
		function f({x = 1}, [y], z = 3, w) {}
		const desc = Object.getOwnPropertyDescriptor(f, 'length');
		if (desc.value !== 2 || desc.writable || desc.enumerable || !desc.configurable)
			throw 1;
		class C { constructor(a, b) {} method(a, ...rest) {} }
		if (C.length !== 2 || C.prototype.method.length !== 1) throw 2;
		if ((x => x).length !== 1 || ((a, {b} = {}, c) => c).length !== 1) throw 3;
		if ((function g(...args) {}).length !== 0) throw 4;
		if (Function('a', 'b', '"use strict";').length !== 2) throw 5;
		delete f.length;
		if (!Object.hasOwn(f, 'length')) throw 42;
	"#;
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}
