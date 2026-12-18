use emplace_js::{
	BindingId, Interpreter, ScriptError, StartError, StepStatus, Value,
};

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(3) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn function_to_string_uses_builtin_initial_names_and_accepts_native_bindings() {
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.define_native("hostFunction", BindingId(7))
		.unwrap();
	interpreter
		.start_module(
			"const stringify = Function.prototype.toString;
			const desc = Object.getOwnPropertyDescriptor(Function.prototype, 'toString');
			if (desc.value !== stringify || desc.enumerable || !desc.writable ||
			    !desc.configurable || stringify.length !== 0 || stringify.name !== 'toString') throw 1;
			const builtin = Math.abs;
			if (String(builtin) !== 'function abs() { [native code] }') throw 2;
			Object.defineProperty(builtin, 'name', {value: 'renamed'});
			if (stringify.call(builtin) !== 'function abs() { [native code] }') throw 3;
			const bound = (() => 42).bind(null);
			if (String(bound) !== 'function () { [native code] }' ||
			    String(hostFunction) !== 'function () { [native code] }') throw 4;
			try { stringify.call({}); throw 5; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
			throw bound();",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn direct_eval_uses_the_strict_lexical_environment() {
	for (source, expected) in [
		(
			r#"let n = 40; eval("n = n + 2;"); throw n;"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"let n = 42; throw (eval)("let n = 41; n + 1;");"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"throw eval(42);"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"eval("export {};");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 0 }),
		),
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), expected, "{source}");
	}
}

#[test]
fn strict_indirect_eval_uses_the_shared_global_receiver() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"const global = globalThis;
		globalThis.answer = 40;
		const other = globalThis.eval("'use strict'; this.answer = answer + 1; this;");
		answer++;
		if (globalThis === globalThis.globalThis && globalThis === other && eval('this;') === undefined
			&& globalThis.JSON === JSON && Reflect.has(globalThis, 'Math') && Object.hasOwn(globalThis, 'JSON')
			&& typeof missing === 'undefined') throw global.answer;"#).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn indirect_eval_and_function_require_a_strict_directive() {
	let cases = [
		(
			r#"const e = eval; throw e("'use strict'; 42;");"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"const e = eval; e("42;");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 0 }),
		),
		(
			r#"const e = eval; e("'use\\x20strict'; 42;");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 17 }),
		),
		(
			r#"const e = eval; e("'use strict'\n[0]; 42;");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 0 }),
		),
		(
			r#"throw Function("'note'; 'use strict'; return " + "42;")();"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"const f = new Function("a, /* ignored */ b", "c,", "'use strict'; return a * b + c;"); throw f(5, 8, 2);"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"throw Function("a // joins the next argument", "ignored", "'use strict'; return a;")(42);"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"try { Function("a", "a", "'use strict';"); } catch (err) { if (err.name === 'SyntaxError') throw 42; }"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"try { Function("a)", "'use strict';"); } catch (err) { if (err.name === 'SyntaxError') throw 42; }"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
		(
			r#"let n = 42; Function("'use strict'; return n;")();"#,
			StepStatus::Failed(ScriptError::Reference { offset: 21 }),
		),
		(
			r#"Function("return 42;");"#,
			StepStatus::Failed(ScriptError::Syntax { offset: 0 }),
		),
	];
	for (source, expected) in cases {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), expected, "{source}");
	}
}

#[test]
fn generated_code_resumes_through_parser_compiler_and_call_frames() {
	let source = r#"const f = Function("n /* a comment that takes more than one source chunk */", "m", "'use strict'; n = n + m; return n;"); throw eval("f(40, 2);");"#;
	assert_generated_result(source);
}

#[test]
fn dynamic_function_converts_arguments_in_order_across_restoration() {
	assert_generated_result(
		r#"
		let trace = '';
		const f = Function(
			{ [Symbol.toPrimitive](hint) { trace += hint; return 'a'; } },
			{ toString() { trace += '2'; return 'b'; } },
			{ toString() { trace += '3'; return "'use strict'; return a + b;"; } }
		);
		if (trace !== 'string23') throw 1;
		try {
			Function({ toString() { trace += '4'; throw 19; } },
				{ toString() { trace += 'x'; } });
			throw 2;
		} catch (e) { if (e !== 19 || trace !== 'string234') throw e; }
		try { Function(Symbol(), "'use strict';"); throw 3; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw f(40, 2);
		"#,
	);
}

#[test]
fn generator_constructor_builds_strict_functions_with_portable_bodies() {
	assert_generated_result(
		r#"
		const generator = function* () {};
		const ctor = generator.constructor;
		if (ctor.name !== 'GeneratorFunction' || ctor.length !== 1 ||
		    Object.getPrototypeOf(ctor) !== Function || Function.prototype.constructor !== Function ||
		    ctor.prototype !== Object.getPrototypeOf(generator)) throw 1;
		const defaultLength = Object.getOwnPropertyDescriptor(ctor, 'prototype');
		if (defaultLength.writable || defaultLength.enumerable || defaultLength.configurable) throw 2;
		const f = new ctor('x, y,', { toString() {
			return "'use strict'; yield x; return y;";
		} });
		if (Object.getPrototypeOf(f) !== ctor.prototype || f.name !== 'anonymous' || f.length !== 2 ||
		    !(f instanceof ctor)) throw 3;
		const g = f(40, 2);
		if (g.next().value !== 40 || g.next().value !== 2 || !g.next().done) throw 4;
		try { ctor('yield 0;'); throw 5; } catch (e) { if (e.constructor !== SyntaxError) throw e; }
		try { new f(); throw 6; } catch (e) { if (e.constructor !== TypeError) throw e; }
		throw ctor("'use strict'; return 42;")().next().value;
		"#,
	);
}

#[test]
fn async_function_constructor_runs_strict_awaitable_bodies() {
	assert_generated_result(
		r#"
		async function declared() {}
		const ctor = declared.constructor;
		if (ctor.name !== 'AsyncFunction' || Object.getPrototypeOf(ctor) !== Function ||
		    Object.getPrototypeOf(async () => {}) !== ctor.prototype) throw 1;
		const f = new ctor('value', "'use strict'; return (await value) + 2;");
		if (f.length !== 1 || f.name !== 'anonymous' || Object.hasOwn(f, 'prototype') ||
		    Object.getPrototypeOf(f) !== ctor.prototype || !(f instanceof ctor)) throw 2;
		try { ctor("return await 42;"); throw 3; }
		catch (e) { if (e.constructor !== SyntaxError) throw e; }
		throw await f(Promise.resolve(40));
		"#,
	);
}

fn assert_generated_result(source: &str) {
	let mut bytes = [0; 128 * 1024];
	let mut other = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..6000 {
		if boundary % 11 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at boundary {boundary}: {error:?}")
				});
			assert_eq!(drive(&mut restored), expected, "boundary {boundary}");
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
fn dynamically_generated_infinite_loop_yields() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(r#"eval("while (true) {}");"#)
		.unwrap();
	for _ in 0..10 {
		assert_eq!(interpreter.step(500), StepStatus::BudgetExhausted);
	}
	assert_eq!(interpreter.start_module(""), Err(StartError::Busy));
}

#[test]
fn json_parse_uses_json_grammar_and_primitive_string_conversion() {
	let cases = [
		r#"const parse = JSON.parse;
		const value = parse(' {"inner":[false,null,-0,1e3],"dup":1,"dup":2,"__proto__":5} ');
		if (value.inner[0] === false && value.inner[1] === null && Object.is(value.inner[2], -0)
			&& value.inner[3] === 1000 && value.dup === 2 && value.__proto__ === 5) throw 42;"#,
		r#"if (JSON.parse(12.5) === 12.5 && JSON.parse(true) === true
			&& JSON.parse(null) === null && JSON.parse(new Number(4)) === 4) throw 42;"#,
		r#"if (JSON.parse('"\\u00e9\\uD800"') === '\u00e9\uD800') throw 42;"#,
	];
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for source in cases {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), expected, "{source}");
	}
	for invalid in [
		"",
		"[1,]",
		"true false",
		"- 1",
		"01",
		"1.",
		"null/*x*/",
		"'x'",
		"\u{00a0}false",
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		let source = format!(
			"try {{ JSON.parse(\"{invalid}\"); }} catch (err) {{ if (err.name === 'SyntaxError') throw 42; }}"
		);
		interpreter.start_module(&source).unwrap();
		assert_eq!(drive(&mut interpreter), expected, "{invalid:?}");
	}
}

#[test]
fn json_parse_can_restore_each_lexer_compiler_and_execution_step() {
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(r#"throw JSON.parse('{"a long property name over one source chunk":[1,{"b":"long string contents beyond a source chunk"},42]}')["a long property name over one source chunk"][2];"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..3000 {
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored = Interpreter::restore(&mut other, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
		assert_eq!(drive(&mut restored), expected, "boundary {boundary}");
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
fn json_parse_resumes_proxy_revivers_with_abrupt_completions_and_revoked() {
	let source = r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const sentinel = {};
		let visits = 0;
		const revoked = Proxy.revocable([], {});
		revoked.revoke();
		try {
			JSON.parse('[null, null]', function (key, value) {
				if (key === '0') this[1] = revoked.proxy;
				visits += 1;
				return value;
			});
			throw 1;
		} catch (error) { check(error instanceof TypeError, 2); }
		check(visits === 1, 3);

		const innerRevoked = Proxy.revocable([], {});
		const outerRevoked = new Proxy(innerRevoked.proxy, {});
		innerRevoked.revoke();
		try {
			JSON.parse('[0, 0]', function () { this[1] = outerRevoked; });
			throw 4;
		} catch (error) { check(error instanceof TypeError, 5); }

		const objectProxy = new Proxy({length: 0, other: 0}, {});
		const arrayProxy = new Proxy([], {});
		const arrayProxyProxy = new Proxy(arrayProxy, {});
		const visitProxy = (proxy, expected) => {
			let visited = false;
			JSON.parse('[null, null]', function (name, value) {
				if (name === 'other') visited = true;
				this[1] = proxy;
				return value;
			});
			check(visited === expected, 6);
		};
		visitProxy(objectProxy, true);
		visitProxy(arrayProxy, false);
		visitProxy(arrayProxyProxy, false);

		const lengthError = new Proxy([], {
			get(target, key, receiver) {
				if (key === 'length') throw sentinel;
				return Reflect.get(target, key, receiver);
			}
		});
		try { JSON.parse('[0,0]', function () { this[1] = lengthError; }); throw 7; }
		catch (error) { check(error === sentinel, 8); }

		const lengthCoerce = new Proxy([], {
			get(target, key, receiver) {
				if (key === 'length') return {valueOf() { throw sentinel; }};
				return Reflect.get(target, key, receiver);
			}
		});
		try { JSON.parse('[0,0]', function () { this[1] = lengthCoerce; }); throw 9; }
		catch (error) { check(error === sentinel, 10); }

		const arrayDefine = new Proxy([null], {
			defineProperty() { throw sentinel; }
		});
		try {
			JSON.parse('["first", null]', function (_, value) {
				if (value === 'first') this[1] = arrayDefine;
				return value;
			});
			throw 11;
		} catch (error) { check(error === sentinel, 12); }

		const arrayDelete = new Proxy([0], {
			deleteProperty() { throw sentinel; }
		});
		try { JSON.parse('[0,0]', function () { this[1] = arrayDelete; }); throw 13; }
		catch (error) { check(error === sentinel, 14); }

		const objectDefine = new Proxy({0: null}, {
			defineProperty() { throw sentinel; }
		});
		try {
			JSON.parse('["first", null]', function (_, value) {
				if (value === 'first') this[1] = objectDefine;
				return value;
			});
			throw 15;
		} catch (error) { check(error === sentinel, 16); }

		const objectDelete = new Proxy({a: 1}, {
			deleteProperty() { throw sentinel; }
		});
		try { JSON.parse('[0,0]', function () { this[1] = objectDelete; }); throw 17; }
		catch (error) { check(error === sentinel, 18); }

		const ownKeysError = new Proxy({}, {
			ownKeys() { throw sentinel; }
		});
		try { JSON.parse('[0,0]', function () { this[1] = ownKeysError; }); throw 19; }
		catch (error) { check(error === sentinel, 20); }

		const descriptorError = new Proxy({a: 1}, {
			getOwnPropertyDescriptor() { throw sentinel; }
		});
		try { JSON.parse('[0,0]', function () { this[1] = descriptorError; }); throw 21; }
		catch (error) { check(error === sentinel, 22); }

		const ignoredDefine = new Proxy([null], {
			defineProperty() { return false; }
		});
		let injectedDefine = false;
		JSON.parse('[0, null]', function (name, value) {
			if (name === '0' && !injectedDefine) {
				injectedDefine = true;
				this[1] = ignoredDefine;
			}
			return value;
		});
		const ignoredDelete = new Proxy({a: 1}, {
			deleteProperty() { return false; }
		});
		JSON.parse('[0, null]', function (name, value) {
			if (name === '0') this[1] = ignoredDelete;
		});

		throw 42;
	"#;
	run_json_snapshots_with_budget(source, 4000, 113);
}

#[test]
fn json_parse_proxy_reviver_snapshots_each_boundary() {
	let source = r#"
		const array = new Proxy([null], {
			get(target, key, receiver) {
				return Reflect.get(target, key, receiver);
			},
			defineProperty(target, key, descriptor) {
				return Reflect.defineProperty(target, key, descriptor);
			},
			deleteProperty(target, key) {
				return Reflect.deleteProperty(target, key);
			}
		});
		const object = new Proxy({a: 1}, {
			ownKeys(target) { return Reflect.ownKeys(target); },
			getOwnPropertyDescriptor(target, key) {
				return Reflect.getOwnPropertyDescriptor(target, key);
			},
			defineProperty(target, key, descriptor) {
				return Reflect.defineProperty(target, key, descriptor);
			},
			deleteProperty(target, key) {
				return Reflect.deleteProperty(target, key);
			}
		});
		let arrayInjected = false;
		JSON.parse('[0, null]', function (name, value) {
			if (name === '0' && !arrayInjected) {
				arrayInjected = true;
				this[1] = array;
			}
			return value;
		});
		let objectInjected = false;
		JSON.parse('[0, null]', function (name, value) {
			if (name === '0' && !objectInjected) {
				objectInjected = true;
				this[1] = object;
			}
			return value;
		});
		throw 42;
	"#;
	run_json_snapshots_with_budget(source, 1500, 7);
}

#[test]
fn json_stringify_handles_order_escaping_omission_and_cycles() {
	for source in [
		r#"const value = JSON.parse('{"b":1,"9":2,"2":3,"a":4}');
		value.skip = undefined; value.callable = () => 0;
		if (JSON.stringify(value) === '{"2":3,"9":2,"b":1,"a":4}') throw 42;"#,
		r#"if (JSON.stringify([, undefined, ()=>0, -0, NaN, Infinity, true, null]) === '[null,null,null,0,null,null,true,null]'
		&& JSON.stringify() === undefined && JSON.stringify(()=>0) === undefined && JSON.stringify(new Number(42)) === '42') throw 42;"#,
		r#"if (JSON.stringify('\uD800') === '"\\ud800"' && JSON.stringify('🎮') === '"🎮"'
		&& JSON.stringify('\n\u0001') === '"\\n\\u0001"' && JSON.stringify('"') === '"\\\""'
		&& JSON.stringify('\\') === '"\\\\"') throw 42;"#,
		r#"const shared = {x: 1}; if (JSON.stringify([shared, shared]) === '[{"x":1},{"x":1}]') {
		const cycle = []; cycle[0] = {self: cycle};
		try { JSON.stringify(cycle); } catch (err) { if (err instanceof TypeError) throw 42; } }"#,
	] {
		let mut bytes = [0; 96 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn json_stringify_restores_partial_keys_strings_and_nested_traversal() {
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"const value = {'key with many characters across source records': ['🎮\n\uD800', {n:42}]};
		const copy = JSON.parse(JSON.stringify(value));
		if (copy['key with many characters across source records'][0] === '🎮\n\uD800')
			throw copy['key with many characters across source records'][1].n;"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1000 {
		let status = interpreter.step(7);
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
	panic!("JSON serialization did not finish");
}

#[test]
fn json_stringify_resumes_getters_and_to_json_hooks() {
	let source = r#"
		let trace = '';
		const target = {
			get first() {
				trace += 'get:';
				delete this.second;
				return {toJSON(key) { trace += key + ':'; return 1; }};
			},
			second: 2,
			skip: {toJSON(key) { trace += key + ':'; return undefined; }},
			last: new Date(0)
		};
		const time = '1970-01-01T00:00:00.000Z';
		if (JSON.stringify(target) !== '{"first":1,"last":"' + time + '"}' ||
		    trace !== 'get:first:skip:') throw 1;
		const values = [0, , 2];
		Object.defineProperty(values, '0', {
			get() {
				trace += 'array:';
				values.length = 1;
				return {
					get toJSON() {
						trace += 'hook:';
						return function (key) { trace += key; return this === values ? 4 : 3; };
					}
				};
			}
		});
		if (JSON.stringify(values) !== '[3,null,null]' || trace !== 'get:first:skip:array:hook:0')
			throw 2;
		const callable = () => 0;
		callable.toJSON = function (key) { return this === callable && key === '' ? 42 : null; };
		if (JSON.stringify(callable) !== '42' || JSON.stringify(new Date(NaN)) !== 'null' ||
		    JSON.stringify({toJSON() { return undefined; }}) !== undefined) throw 3;
		const sentinel = {};
		try { JSON.stringify({get toJSON() { throw sentinel; }}); throw 4; }
		catch (error) { if (error !== sentinel) throw error; }
		throw 42;
	"#;
	check_json_snapshots(source);
}

#[test]
fn json_stringify_replaces_values_using_their_original_holders() {
	let source = r#"
		const source = {date: new Date(0), hidden: 0, nested: [1, undefined]};
		let calls = '';
		function replace(key, value) {
			calls += '[' + key + ']';
			if (key === '') {
				if (value !== source || this[''] !== source ||
				    Object.getPrototypeOf(this) !== Object.prototype) throw 1;
				return value;
			}
			if (key === 'date') {
				if (this !== source || value !== '1970-01-01T00:00:00.000Z') throw 2;
				return 42;
			}
			if (key === 'hidden') return undefined;
			if (key === '1' && this === source.nested && value === undefined) return 2;
			return value;
		}
		if (JSON.stringify(source, replace) !== '{"date":42,"nested":[1,2]}' ||
		    calls !== '[][date][hidden][nested][0][1]') throw 3;
		if (JSON.stringify(undefined, () => 42) !== '42' ||
		    JSON.stringify(42, () => undefined) !== undefined) throw 4;
		const sentinel = {};
		try { JSON.stringify(0, () => { throw sentinel; }); throw 5; }
		catch (error) { if (error !== sentinel) throw error; }
		const cycle = { x: 0 };
		try {
			JSON.stringify(cycle, (key, value) => key === 'x' ? cycle : value);
			throw 6;
		} catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	check_json_snapshots(source);
}

fn run_json_snapshots(source: &str, limit: usize) -> usize {
	run_json_snapshots_with_budget(source, limit, 17)
}

fn run_json_snapshots_with_budget(
	source: &str,
	limit: usize,
	budget: u64,
) -> usize {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; 512 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..limit {
		let status = interpreter.step(budget);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return boundary;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("JSON serialization did not finish");
}

fn check_json_snapshots(source: &str) {
	run_json_snapshots(source, 1800);
}

#[test]
fn json_stringify_collects_array_replacer_keys_before_reading_properties() {
	let source = r#"
		let events = '';
		const number = new Number(1);
		number.toString = function () { events += 'n'; return 'inherited'; };
		const string = new String('unused');
		string.toString = function () { events += 's'; return 'hidden'; };
		const keys = ['x', 'x', number, string, null, false, Symbol(), 0, -0];
		Object.defineProperty(keys, '0', {
			get() {
				events += 'k';
				keys.push('ignored');
				return 'x';
			}
		});
		const input = Object.create({ inherited: 2 });
		Object.defineProperty(input, 'x', { get() { events += 'x'; return {x: 1, ignored: true}; } });
		Object.defineProperty(input, 'hidden', { value: 3 });
		input[0] = 4;
		input.ignored = 5;
		if (JSON.stringify(input, keys) !== '{"x":{"x":1},"inherited":2,"hidden":3,"0":4}' ||
		    events !== 'knsx') throw 1;
		if (JSON.stringify([input], []) !== '[{}]' ||
		    JSON.stringify([0, 1, 2], ['1']) !== '[0,1,2]') throw 2;
		const boxed = new Number(2);
		boxed.valueOf = function () { events += 'v'; return '42'; };
		const quoted = new String('old');
		quoted.toString = function () { events += 'q'; return 'new'; };
		if (JSON.stringify([boxed, quoted]) !== '[42,"new"]' || events !== 'knsxvq')
			throw 3;
		const sentinel = {};
		const broken = new String('broken');
		broken.toString = function () { throw sentinel; };
		try { JSON.stringify(null, [{}, broken]); throw 4; }
		catch (error) { if (error !== sentinel) throw error; }
		throw 42;
	"#;
	check_json_snapshots(source);
}

#[test]
fn json_stringify_resumes_proxy_array_replacers_with_abrupt_and_revoked() {
	let source = r#"
		let events = '';
		const filter = new Proxy(['a'], {
			get(target, key, receiver) {
				if (receiver !== filter) throw 14;
				events += String(key) + ',';
				return Reflect.get(target, key, receiver);
			}
		});
		if (JSON.stringify({a: 1, b: 2}, filter) !== '{"a":1}') throw 11;
		if (events !== 'length,0,') throw 12;
		const nested = new Proxy(new Proxy(['b'], {}), {});
		if (JSON.stringify({a: 1, b: 2}, nested) !== '{"b":2}') throw 13;
		const revoked = Proxy.revocable([], {});
		revoked.revoke();
		let spaceCalled = false;
		const space = {valueOf() { spaceCalled = true; return 2; }};
		try { JSON.stringify({}, revoked.proxy, space); throw 2; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (spaceCalled) throw 3;
		const inner = Proxy.revocable([], {});
		const outer = new Proxy(inner.proxy, {});
		inner.revoke();
		try { JSON.stringify({}, outer); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const sentinel = {};
		const abruptLength = new Proxy([], {
			get(target, key, receiver) {
				if (key === 'length') throw sentinel;
				return Reflect.get(target, key, receiver);
			}
		});
		try { JSON.stringify(null, abruptLength); throw 5; }
		catch (error) { if (error !== sentinel) throw error; }
		const abruptToLength = new Proxy([], {
			get(target, key, receiver) {
				if (key === 'length') return {valueOf() { throw sentinel; }};
				return Reflect.get(target, key, receiver);
			}
		});
		try { JSON.stringify([], abruptToLength); throw 6; }
		catch (error) { if (error !== sentinel) throw error; }
		const abruptIndex = new Array(1);
		Object.defineProperty(abruptIndex, '0', {
			get() { throw sentinel; }
		});
		try { JSON.stringify({}, abruptIndex); throw 7; }
		catch (error) { if (error !== sentinel) throw error; }
		throw 42;
	"#;
	check_json_snapshots(source);
}

#[test]
fn json_stringify_resumes_deep_proxy_array_replacers_per_link() {
	let source = r#"
		let outer;
		let lengthTraps = 0;
		let indexTraps = 0;
		const outerHandler = {
			get(target, key, receiver) {
				if (receiver !== outer) throw 8;
				if (key === 'length') { lengthTraps++; return 1; }
				if (key === '0') { indexTraps++; return 'a'; }
				throw 9;
			}
		};
		let chain = ['a'];
		for (let i = 0; i < 31; i++) chain = new Proxy(chain, {});
		chain = new Proxy(chain, outerHandler);
		outer = chain;
		if (JSON.stringify({a: 1, b: 2}, chain) !== '{"a":1}') throw 1;
		if (lengthTraps !== 1 || indexTraps !== 1) throw 2;
		throw 42;
	"#;
	run_json_snapshots(source, 3000);
}

fn json_proxy_chain_source(depth: usize, stringify: bool) -> String {
	let call = if stringify {
		"if (JSON.stringify({a: 1}, chain) !== '{\"a\":1}') throw 1; if (traps !== 0) throw 2;"
	} else {
		""
	};
	format!(
		r#"
		let traps = 0;
		const handler = {{ get() {{ traps++; throw 3; }} }};
		let chain = {{a: 1}};
		for (let i = 0; i < {depth}; i++) chain = new Proxy(chain, handler);
		{call}
		throw 42;
	"#
	)
}

#[test]
fn json_stringify_proxy_replacer_work_scales_with_chain_depth() {
	let shallow_without =
		run_json_snapshots(&json_proxy_chain_source(16, false), 20000);
	let shallow_with =
		run_json_snapshots(&json_proxy_chain_source(16, true), 20000);
	let deep_without =
		run_json_snapshots(&json_proxy_chain_source(128, false), 20000);
	let deep_with =
		run_json_snapshots(&json_proxy_chain_source(128, true), 20000);
	let shallow_cost = shallow_with - shallow_without;
	let deep_cost = deep_with - deep_without;
	assert!(
		deep_cost >= shallow_cost + 4,
		"shallow={shallow_cost} deep={deep_cost}"
	);
}

#[test]
fn json_stringify_indents_nested_values_and_resumes_space_conversion() {
	let source = r#"
		const value = {items: [1, {x: 2}], empty: {}, omitted: () => {}};
		const expected = '{\n  "items": [\n    1,\n    {\n      "x": 2\n    }\n  ],\n  "empty": {}\n}';
		if (JSON.stringify(value, null, 2.9) !== expected ||
		    JSON.stringify({x: []}, null, 2) !== '{\n  "x": []\n}' ||
		    JSON.stringify([], null, 10) !== '[]' ||
		    JSON.stringify({}, null, 10) !== '{}') throw 1;
		let events = '';
		const keys = [{}, 'x'];
		Object.defineProperty(keys, '0', { get() { events += 'k'; return 0; } });
		const gap = new String('unused');
		gap.toString = function () { events += 's'; return '012345678🎮z'; };
		const input = { get x() { events += 'x'; return 1; }, ignored: 0 };
		if (JSON.stringify(input, keys, gap) !== '{\n012345678\uD83C"x": 1\n}' ||
		    events !== 'ksx') throw 2;
		const spaces = new Number(1);
		spaces.valueOf = function () { events += 'n'; return Infinity; };
		if (JSON.stringify({x: 1}, null, spaces) !== '{\n          "x": 1\n}' ||
		    events !== 'ksxn') throw 3;
		if (JSON.stringify({ x: 1 }, null, {toString() { throw 4; }}) !== '{"x":1}' ||
		    JSON.stringify({ x: 1 }, null, -10) !== '{"x":1}') throw 5;
		const sentinel = {};
		spaces.valueOf = function () { throw sentinel; };
		try { JSON.stringify(undefined, null, spaces); throw 6; }
		catch (error) { if (error !== sentinel) throw error; }
		let nested = 0;
		for (let i = 0; i < 14; i++) nested = [nested];
		const formatted = JSON.stringify(nested, null, ' ');
		if (!formatted.includes('\n              0\n') || !formatted.endsWith('\n]'))
		    throw 7;
		throw 42;
	"#;
	check_json_snapshots(source);
}

#[test]
fn json_parse_converts_input_and_revives_properties_in_post_order() {
	let source = r#"
		let trace = '';
		const source = {
			[Symbol.toPrimitive](hint) {
				trace += hint + ':';
				return '{"a":[1,2],"b":{"n":3},"z":4}';
			}
		};
		let root;
		const value = JSON.parse(source, function (key, value) {
			trace += key + ':';
			if (key === '0') {
				Object.defineProperty(this, '1', {value: 20, configurable: false});
				return value * 10;
			}
			if (key === '1' || key === 'z') return undefined;
			if (key === 'n') return 42;
			if (key === '') {
				root = this;
				if (this[''] !== value || arguments.length !== 2) throw 1;
			}
			return value;
		});
		if (trace !== 'string:0:1:a:n:b:z::' ||
		    value.a[0] !== 10 || value.a[1] !== 20 || value.b.n !== 42 || 'z' in value ||
		    root[''] !== value || JSON.parse(true) !== true || JSON.parse(null) !== null)
			throw 2;
		const changed = JSON.parse('{"a":1,"b":2}', function (key, value) {
			if (key === 'a') {
				Object.defineProperty(this, 'b', {
					get() { trace += 'get:'; return 3; }, configurable: true
				});
			}
			return key === 'b' ? value + 1 : value;
		});
		if (changed.b !== 4 || !trace.endsWith('get:') ||
		    Object.getOwnPropertyDescriptor(changed, 'b').get !== undefined)
			throw 3;
		if (JSON.parse('42', () => undefined) !== undefined) throw 4;
		const sentinel = {};
		try { JSON.parse({toString() { throw sentinel; }}); throw 5; }
		catch (error) { if (error !== sentinel) throw error; }
		try { JSON.parse('0', () => { throw sentinel; }); throw 6; }
		catch (error) { if (error !== sentinel) throw error; }
		try { JSON.parse(Symbol()); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	check_json_snapshots(source);
}
