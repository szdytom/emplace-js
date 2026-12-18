use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn thrown_number(interpreter: &mut Interpreter<'_>) -> f64 {
	for _ in 0..20_000 {
		match interpreter.step(17) {
			StepStatus::BudgetExhausted => {}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(number))) => {
				return number;
			}
			status => panic!("unexpected status {status:?}"),
		}
	}
	panic!("evaluation did not finish")
}

#[test]
fn variadic_math_handles_zero_nan_and_infinities() {
	let mut memory = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	for (source, expected) in [
		("throw Math.max(1, true, -9, 42);", 42.0),
		("throw Math.max();", f64::NEG_INFINITY),
		("throw Math.min();", f64::INFINITY),
		("throw 1 / Math.max(-0, 0);", f64::INFINITY),
		("throw 1 / Math.min(0, -0);", f64::NEG_INFINITY),
		(
			"throw Math.max(1, new String('0x2a'), new Number(9));",
			42.0,
		),
		("throw 1 / Math.min('0', '-0');", f64::NEG_INFINITY),
		("throw Math.hypot();", 0.0),
		("throw 1 / Math.hypot(-0, -0);", f64::INFINITY),
		("throw Math.hypot(NaN, -Infinity, 42);", f64::INFINITY),
		("throw Math.hypot(3, '-4', 12);", 13.0),
		("throw Math.hypot(-1e308);", 1e308),
		("throw Math.hypot(5e-324);", f64::from_bits(1)),
		("throw (function () { return 42; })();", 42.0),
	] {
		interpreter.start_module(source).unwrap();
		assert_eq!(thrown_number(&mut interpreter), expected);
	}
	interpreter
		.start_module("throw Math.max(undefined, 1, NaN);")
		.unwrap();
	assert!(thrown_number(&mut interpreter).is_nan());
	interpreter
		.start_module("throw Math.hypot(0, 'invalid', 1);")
		.unwrap();
	assert!(thrown_number(&mut interpreter).is_nan());
}

#[test]
fn date_now_uses_the_borrowed_clock_for_every_invocation() {
	let mut memory = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module("throw Date.now() - Date.now();")
		.unwrap();
	let mut readings = [1234, 1000].into_iter();
	assert_eq!(
		interpreter.step_with_clock(10_000, &mut (), &[], &mut || readings
			.next()
			.unwrap()),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(234.0)))
	);
	assert_eq!(readings.next(), None);
}

#[test]
fn seeded_random_matches_reference_and_resumes_the_sequence() {
	let mut memory = [0; 32 * 1024];
	let mut other_memory = [0; 32 * 1024];
	let mut interpreter =
		Interpreter::new_seeded(&mut memory, 0x0123_4567_89ab_cdef).unwrap();

	interpreter.start_module("throw Math.random();").unwrap();
	assert_eq!(
		thrown_number(&mut interpreter).to_bits(),
		0x3fc5_5ff5_354d_78c0
	);

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut other_memory, &snapshot).unwrap();
	for expected in [
		0x3fc0_9930_b59a_ab28,
		0x3fe0_a06f_1876_5c84,
		0x3fc9_36fb_82e6_1480,
	] {
		restored.start_module("throw Math.random();").unwrap();
		assert_eq!(thrown_number(&mut restored).to_bits(), expected);
	}
}

#[test]
fn date_calls_capture_the_clock_and_use_utc_for_local_fields() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	let source = r#"
		const date = new Date();
		if (date.getHours() === 23)
			if (date.getTimezoneOffset() === 0)
				if (Date() === "Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)")
					throw date.getTime();
	"#;
	interpreter.start_module(source).unwrap();
	let mut clock = [-1, 0].into_iter();
	assert_eq!(
		interpreter.step_with_clock(10_000, &mut (), &[], &mut || clock
			.next()
			.unwrap()),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(-1.0)))
	);
	assert!(clock.next().is_none());
}

#[test]
fn date_formats_and_getters_handle_leap_days_and_invalid_times() {
	for (source, expected) in [
		(
			r#"if (new Date(1709164800000).toISOString() === "2024-02-29T00:00:00.000Z") throw new Date(0).getUTCFullYear();"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(1970.0))),
		),
		(
			r#"new Date(Infinity).toISOString();"#,
			StepStatus::Failed(ScriptError::Range),
		),
		(
			r#"const f = new Date(0).getTime; f();"#,
			StepStatus::Failed(ScriptError::Type),
		),
		(
			r#"throw new Function("'use strict'; return 42;")();"#,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		),
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(interpreter.step(10_000), expected, "{source}");
	}
}

#[test]
fn a_sampled_clock_value_is_preserved_at_a_budget_pause() {
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(r#"throw Date() === "Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)";"#).unwrap();
	let mut samples = 0;
	for _ in 0..2000 {
		assert_eq!(
			interpreter.step_with_clock(1, &mut (), &[], &mut || {
				samples += 1;
				0
			}),
			StepStatus::BudgetExhausted
		);
		if samples == 0 {
			continue;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut other, &image).unwrap();
		assert_eq!(
			restored.step_with_clock(10_000, &mut (), &[], &mut || panic!(
				"clock sampled again"
			)),
			StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
		);
		return;
	}
	panic!("the clock was never sampled");
}

#[test]
fn date_calendar_converts_components_in_order_across_snapshots() {
	let source = r#"
		let trace = '';
		function field(marker, number) {
			return { valueOf() { trace += marker; return number; } };
		}
		const value = new Date(
			field('y', '2000'), field('m', 13), field('d', 29.9),
			field('h', 24), field('i', -1), field('s', 59), field('t', 1001),
			{ valueOf() { throw 1; } }
		);
		if (trace !== 'ymdhist' || value.toISOString() !== '2001-03-02T00:00:00.001Z' ||
		    value.getTimezoneOffset() !== 0) throw 2;
		if (Date.UTC(70) !== 0 || new Date(70, 0).getTime() !== 0 ||
		    new Date(-1, 12).getUTCFullYear() !== 0 ||
		    Date.UTC(2000, 1, 29) !== 951782400000 ||
		    Date.UTC(275760, 8, 13) !== 8640000000000000 ||
		    Date.UTC(-271821, 3, 20) !== -8640000000000000 ||
		    Date.UTC(275760, 8, 14) === Date.UTC(275760, 8, 14) ||
		    Date.UTC() === Date.UTC() || Date.UTC(2000, undefined) === Date.UTC(2000, undefined))
			throw 3;
		const invalid = Date.UTC(field('a', Infinity), field('b', 0), field('c', 1));
		if (invalid === invalid || trace !== 'ymdhistabc') throw 4;
		try { Date.UTC(field('f', 2000), Symbol(), field('g', 1)); throw 5; }
		catch (error) { if (error.constructor !== TypeError || trace !== 'ymdhistabcf') throw error; }
		if (Date.UTC.name !== 'UTC' || Date.UTC.length !== 7 || Date.length !== 7) throw 6;
		throw 42;
	"#;
	check_intrinsic_snapshots(source);
}

fn check_intrinsic_snapshots(source: &str) {
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2000 {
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
	panic!("intrinsic operation did not finish");
}

#[test]
fn date_parsing_uses_utc_and_resumes_primitive_conversion() {
	let source = r#"
		let trace = '';
		const source = {
			[Symbol.toPrimitive](hint) {
				trace += hint;
				return '2000-02-29T24:00:00.000+01:30';
			}
		};
		const time = Date.parse(source);
		const date = new Date(source);
		if (trace !== 'stringdefault' || time !== Date.UTC(2000, 2, 1, -1, -30) ||
		    date.valueOf() !== time || date.toISOString() !== '2000-02-29T22:30:00.000Z') throw 1;
		if (date.toUTCString() !== 'Tue, 29 Feb 2000 22:30:00 GMT' ||
		    Date.parse(date.toUTCString()) !== time || Date.parse(date.toString()) !== time ||
		    Date.parse(date.toISOString()) !== time) throw 2;
		if (Date.parse('1970') !== 0 || Date.parse('1970-01') !== 0 ||
		    Date.parse('1970-01-01T00:00') !== 0 || Date.parse('1970T00:00Z') !== 0 ||
		    Date.parse('1970-01-01T01:00+01:00') !== 0 ||
		    Date.parse('1970-01-01T00:00-01:00') !== 3600000) throw 3;
		if (Date.parse('-271821-04-20T00:00:00.000Z') !== -8640000000000000 ||
		    Date.parse('+275760-09-13T00:00:00.000Z') !== 8640000000000000 ||
		    Date.parse('-000001-01-01') !== new Date(-1, 0).getTime()) throw 4;
		for (const invalid of [
			'-000000-01-01', '1970-13', '1970-01-00',
			'1970-01-01T24:00:00.001Z', '1970-01-01T00:00:60Z', '1970-01-01T00:00+24:00',
			'+275760-09-13T00:00:00.001Z', '1970-01-01T00:00Zextra', 'x'.repeat(100)
		]) {
			const result = Date.parse(invalid);
			if (result === result) throw 5;
		}
		const numeric = {valueOf() { trace += 'v'; return 42; }};
		if (new Date(numeric).getTime() !== 42 || new Date(date).getTime() !== time ||
		    trace !== 'stringdefaultv' || Date.parse.length !== 1 || Date.parse.name !== 'parse')
			throw 6;
		try { new Date({[Symbol.toPrimitive]() { return Symbol(); }}); throw 7; }
		catch (error) { if (error.constructor !== TypeError) throw error; }
		try { Date.parse(Symbol()); throw 8; }
		catch (error) { if (error.constructor !== TypeError) throw error; }
		throw 42;
	"#;
	check_intrinsic_snapshots(source);
}

#[test]
fn date_prototype_exposes_methods_and_resumes_ordinary_conversion() {
	let source = r#"
		const date = new Date(1);
		if (Object.getPrototypeOf(date) !== Date.prototype ||
		    Object.getPrototypeOf(Date.prototype) !== Object.prototype ||
		    Date.prototype.constructor !== Date || !(date instanceof Date) ||
		    Date.length !== 7 || Date.now.name !== 'now' || Date.now.length !== 0)
			throw 1;
		const method = Object.getOwnPropertyDescriptor(Date.prototype, 'getTime');
		if (method.value !== date.getTime || !method.writable || method.enumerable ||
		    !method.configurable || date.valueOf === date.getTime ||
		    date.getUTCHours === date.getHours || date.getUTCHours.name !== 'getUTCHours')
			throw 2;
		const hook = Object.getOwnPropertyDescriptor(Date.prototype, Symbol.toPrimitive);
		if (hook.configurable !== true || hook.writable !== false ||
		    hook.enumerable || hook.value.length !== 1 || hook.value.name !== '[Symbol.toPrimitive]')
			throw 3;
		try { Date.prototype.getTime.call({}); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { Date.prototype.toString(); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		class Derived extends Date {}
		const derived = new Derived(13);
		derived.flag = true;
		if (Object.getPrototypeOf(derived) !== Derived.prototype ||
		    !derived.flag || !(derived instanceof Date) || derived.getTime() !== 13)
			throw 6;
		let trace = '';
		const generic = {
			get toString() {
				trace += 'g';
				return function () { trace += 's'; return this === generic ? 'date' : undefined; };
			},
			valueOf() { trace += 'v'; return 42; }
		};
		if (hook.value.call(generic, 'default') !== 'date' ||
		    hook.value.call(generic, 'number') !== 42 ||
		    hook.value.call(generic, 'string') !== 'date' || trace !== 'gsvgs')
			throw 7;
		try { hook.value.call(generic, new String('number')); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		date.toString = function () { trace += 'd'; return '1970-01-02'; };
		if (Date.parse(date) !== 86400000 || new Date(date).getTime() !== 1 ||
		    Date.UTC(new Date(2000)) !== Date.UTC(2000) || trace !== 'gsvgsd')
			throw 9;
		throw 42;
	"#;
	check_intrinsic_snapshots(source);
}

#[test]
fn date_setters_resume_coercion_and_commit_against_the_original_time() {
	let source = r#"
		const d = new Date('2000-01-02T01:02:03.004Z');
		let calls = '';
		const n = (name, number) => ({
			valueOf() { calls += name; return number; }
		});
		const changed = d.setUTCHours({
			valueOf() {
				calls += 'h';
				d.setTime(0);
				return -1;
			}
		}, n('m', 61), n('s', -2), n('u', 1500));
		if (calls !== 'hmsu' || changed !== d.valueOf() ||
		    d.toISOString() !== '2000-01-02T00:00:59.500Z') throw 1;
		d.setFullYear(99);
		d.setUTCMonth(12, 0);
		d.setDate(0);
		if (d.toISOString() !== '0099-11-30T00:00:59.500Z' ||
		    d.setUTCHours.length !== 4 || d.setFullYear.length !== 3 ||
		    d.setUTCDate === d.setDate || d.setUTCDate.name !== 'setUTCDate') throw 2;
		if (d.setTime(-0.5) !== 0 || 1 / d.getTime() !== Infinity ||
		    d.setMilliseconds(-1) !== -1) throw 3;
		d.setTime(NaN);
		const invalid = d.setMinutes(n('a', 0), {
			valueOf() { calls += 'b'; d.setTime(10); return 0; }
		}, n('c', 0));
		if (invalid === invalid || d.valueOf() !== 10 || calls !== 'hmsuabc') throw 4;
		d.setTime(NaN);
		if (d.setUTCFullYear(2000) !== Date.UTC(2000)) throw 5;
		try { d.setSeconds(n('d', 0), Symbol()); throw 6; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { Date.prototype.setDate.call({}, n('e', 2)); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (calls !== 'hmsuabcd' || d.getTime() !== Date.UTC(2000)) throw 8;
		const missing = d.setHours();
		if (missing === missing || d.getTime() === d.getTime()) throw 9;
		throw 42;
	"#;
	check_intrinsic_snapshots(source);
}

#[test]
fn date_to_json_resumes_conversion_and_invokes_the_current_iso_method() {
	let source = r#"
		const toJSON = Date.prototype.toJSON;
		if (toJSON.name !== 'toJSON' || toJSON.length !== 1 ||
		    new Date(0).toJSON() !== '1970-01-01T00:00:00.000Z' ||
		    new Date(NaN).toJSON() !== null ||
		    toJSON.call(Infinity) !== null) throw 1;
		let calls = '';
		const value = {
			[Symbol.toPrimitive](hint) { calls += hint; return 'text'; },
			get toISOString() {
				calls += 'get';
				return function () {
					calls += 'call';
					return this === value && arguments.length === 0 ? value : null;
				};
			}
		};
		if (toJSON.call(value, 'unused') !== value || calls !== 'numbergetcall') throw 2;
		const infinite = {
			valueOf() { calls += 'v'; return -Infinity; },
			get toISOString() { throw 3; }
		};
		if (toJSON.call(infinite) !== null || calls !== 'numbergetcallv') throw 4;
		for (const invalid of [null, undefined, {}, {toISOString: 1}]) {
			try { toJSON.call(invalid); throw 5; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		const error = {};
		try { toJSON.call({toISOString() { throw error; }}); throw 6; }
		catch (thrown) { if (thrown !== error) throw thrown; }
		throw 42;
	"#;
	check_intrinsic_snapshots(source);
}

#[test]
fn number_wrappers_inherit_the_number_prototype_and_coerce_observably() {
	let source = r#"
		if (Number.name !== 'Number' || Number.length !== 1 ||
		    Number.prototype.constructor !== Number || Number.prototype.valueOf() !== 0 ||
		    Object.getPrototypeOf(42) !== Number.prototype ||
		    Object.getPrototypeOf(Object(42)) !== Number.prototype) throw 1;
		const constant = Object.getOwnPropertyDescriptor(Number, 'MAX_SAFE_INTEGER');
		if (constant.value !== 9007199254740991 || constant.configurable ||
		    constant.enumerable || constant.writable || !Number.isSafeInteger(constant.value)) throw 2;
		class Measured extends Number {}
		const instance = new Measured(42);
		if (Object.getPrototypeOf(instance) !== Measured.prototype || !(instance instanceof Number) ||
		    !(instance instanceof Measured) || instance.valueOf() !== 42) throw 3;
		let trace = '';
		instance.valueOf = function () { trace += 'v'; return -1; };
		instance.toString = function () { trace += 's'; return '42'; };
		if (Number(instance) !== -1 || String(instance) !== '42' ||
		    Math.max(instance, -2) !== -1 || trace !== 'vsv') throw 4;
		const radix = {valueOf() { trace += 'r'; return 16; }};
		if ((255).toString(radix) !== 'ff' || trace !== 'vsvr' ||
		    (-4.5)['toString'](2) !== '-100.1' || (42).toLocaleString() !== '42' ||
		    (1.5).toString(3) !== '1.111111111111111111111111111111112' ||
		    (35).toString(36) !== 'z' ||
		    (-0).toString(36) !== '0' || (255).toString(undefined) !== '255') throw 5;
		try { Number.prototype.valueOf.call({}); throw 6; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { (NaN).toString(1); throw 7; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		const extreme = Number.MIN_VALUE.toString(2);
		if (extreme.length !== 1076 || !extreme.startsWith('0.000') || !extreme.endsWith('1') ||
		    Number.MAX_VALUE.toString(2).length !== 1024) throw 8;
		throw 42;
	"#;
	check_intrinsic_snapshots(source);
}

#[test]
fn number_decimal_formatting_rounds_exact_midpoints_and_resumes_argument_conversion()
 {
	let source = r#"
		let calls = 0;
		const digits = { valueOf() { calls += 1; return '1'; } };
		if ((1.25).toFixed(digits) !== '1.3' || (-1.25).toFixed(1) !== '-1.3' ||
		    (1.75).toFixed(1) !== '1.8' || (1.005).toFixed(2) !== '1.00' ||
		    (-0.0001).toFixed(2) !== '-0.00' || (-0).toFixed(2) !== '0.00' ||
		    (1000000000000000128).toFixed() !== '1000000000000000128' ||
		    (1e21).toFixed(100) !== '1e+21') throw 1;
		if ((1.25).toExponential(digits) !== '1.3e+0' ||
		    (250).toExponential(0) !== '3e+2' || (249).toExponential(0) !== '2e+2' ||
		    (0).toExponential(3) !== '0.000e+0' || (1234).toExponential() !== '1.234e+3' ||
		    Number.MIN_VALUE.toExponential() !== '5e-324') throw 2;
		if ((2.5).toPrecision(digits) !== '3' || (9.5).toPrecision(1) !== '1e+1' ||
		    (0.00000125).toPrecision(2) !== '0.0000013' ||
		    (0).toPrecision(3) !== '0.00' || (123.4).toPrecision(6) !== '123.400' ||
		    (0.00000001).toPrecision(3) !== '1.00e-8' || calls !== 3) throw 3;
		if (Infinity.toExponential(-10) !== 'Infinity' ||
		    NaN.toPrecision(0) !== 'NaN' || (0).toPrecision(undefined) !== '0') throw 4;
		try { Infinity.toFixed(101); throw 5; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		try { (1).toPrecision(0); throw 6; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		const sentinel = {};
		try {
			NaN.toExponential({ valueOf() { throw sentinel; } });
			throw 7;
		} catch (error) { if (error !== sentinel) throw error; }
		try { Number.prototype.toFixed.call({}, digits); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (calls !== 3) throw 9;
		throw 42;
	"#;
	check_intrinsic_snapshots(source);
}

#[test]
fn global_intrinsic_bindings_have_real_descriptors_and_redefine_cleanly() {
	let mut memory = vec![0; 512 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
		const names = [
			'globalThis', 'Math', 'Date', 'Iterator', 'Promise', 'Proxy', 'JSON',
			'Reflect', 'eval', 'Function', 'WeakRef', 'FinalizationRegistry',
			'Array', 'Object', 'Number', 'String', 'Boolean', 'BigInt', 'RegExp',
			'Map', 'Set', 'WeakMap', 'WeakSet', 'DataView', 'Symbol',
			'parseFloat', 'parseInt', 'isFinite', 'isNaN', 'encodeURI',
			'encodeURIComponent', 'decodeURI', 'decodeURIComponent', 'undefined',
			'Infinity', 'NaN', 'ArrayBuffer', 'Error', 'EvalError', 'RangeError',
			'ReferenceError', 'SyntaxError', 'TypeError', 'URIError',
			'AggregateError', 'Uint8Array', 'Uint8ClampedArray', 'Int8Array',
			'Uint16Array', 'Int16Array', 'Uint32Array', 'Int32Array',
			'Float32Array', 'Float64Array', 'Float16Array', 'BigInt64Array',
			'BigUint64Array'
		];
		const getDescriptor = Object.getOwnPropertyDescriptor;
		const hasOwn = Object.hasOwn;
		const deleteProperty = Reflect.deleteProperty;
		const defineProperty = Object.defineProperty;
		for (const name of names) {
			const descriptor = getDescriptor(globalThis, name);
			if (!descriptor || !hasOwn(globalThis, name) || descriptor.enumerable)
				throw 1;
			const fixed = name === 'undefined' || name === 'Infinity' || name === 'NaN';
			if (descriptor.writable !== !fixed || descriptor.configurable !== !fixed)
				throw 2;
			if (!Object.is(descriptor.value, globalThis[name])) throw 3;
		}

		const originalArray = getDescriptor(globalThis, 'Array');
		if (!deleteProperty(globalThis, 'Array')) throw 4;
		if (hasOwn(globalThis, 'Array') || getDescriptor(globalThis, 'Array') !== undefined ||
		    typeof Array !== 'undefined') throw 5;
		let referenceError = false;
		try { Array; } catch (error) { referenceError = error instanceof ReferenceError; }
		if (!referenceError) throw 6;
		const replacement = function replacement() { return 42; };
		defineProperty(globalThis, 'Array', {
			value: replacement, writable: true, enumerable: false, configurable: true
		});
		if (Array !== replacement || globalThis.Array !== replacement) throw 7;
		Array = 20;
		if (Array !== 20 || globalThis.Array !== 20) throw 8;
		const partial = getDescriptor(globalThis, 'Array');
		if (partial.value !== 20 || !partial.writable || partial.enumerable ||
		    !partial.configurable) throw 9;
		delete globalThis.Array;
		if (hasOwn(globalThis, 'Array')) throw 10;
		defineProperty(globalThis, 'Array', {
			value: 1, writable: true, enumerable: false, configurable: true
		});
		defineProperty(globalThis, 'Array', {
			value: 2, writable: true, enumerable: false, configurable: true
		});
		if (Array !== 2) throw 11;
		delete globalThis.Array;
		defineProperty(globalThis, 'Array', originalArray);

		const originalJson = getDescriptor(globalThis, 'JSON');
		delete globalThis.JSON;
		defineProperty(globalThis, 'JSON', {get() { return 40; }, configurable: true});
		if (JSON !== 40) throw 12;
		try { JSON = 1; throw 13; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		delete globalThis.JSON;
		defineProperty(globalThis, 'JSON', originalJson);
		if (JSON !== originalJson.value) throw 14;

		for (const name of ['undefined', 'Infinity', 'NaN']) {
			const before = globalThis[name];
			if (deleteProperty(globalThis, name)) throw 15;
			let threw = false;
			try { delete globalThis[name]; } catch (error) { threw = error instanceof TypeError; }
			if (!threw) throw 16;
			threw = false;
			try { defineProperty(globalThis, name, {value: 1}); } catch (error) {
				threw = error instanceof TypeError;
			}
			if (!threw) throw 17;
			threw = false;
			try { globalThis[name] = 1; } catch (error) { threw = error instanceof TypeError; }
			if (!threw) throw 18;
			if (!Object.is(globalThis[name], before) || !hasOwn(globalThis, name)) throw 19;
		}
		for (const action of [
			() => { undefined = 1; },
			() => { Infinity = 1; },
			() => { NaN = 1; },
		]) {
			let threw = false;
			try { action(); } catch (error) { threw = error instanceof TypeError; }
			if (!threw) throw 20;
		}
		if (undefined !== void 0 || Infinity !== 1 / 0 || NaN === NaN) throw 21;

		const originalGlobalThis = getDescriptor(globalThis, 'globalThis');
		const global = globalThis;
		delete globalThis.globalThis;
		if (typeof globalThis !== 'undefined') throw 22;
		let threw = false;
		try { globalThis; } catch (error) { threw = error instanceof ReferenceError; }
		if (!threw) throw 23;
		defineProperty(global, 'globalThis', {value: 7, writable: true, configurable: true});
		if (globalThis !== 7) throw 24;
		delete global.globalThis;
		defineProperty(global, 'globalThis', originalGlobalThis);
		if (globalThis !== global) throw 25;
		throw 42;
	"#,
		)
		.unwrap();
	for _ in 0..100_000 {
		match interpreter.step(10_000) {
			StepStatus::BudgetExhausted => {}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(value))) => {
				assert_eq!(value, 42.0);
				return;
			}
			status => panic!("unexpected status {status:?}"),
		}
	}
	panic!("global property test did not finish");
}

#[test]
fn global_property_changes_survive_snapshots_at_every_budget_boundary() {
	let source = r#"
		const getDescriptor = Object.getOwnPropertyDescriptor;
		const originalArray = getDescriptor(globalThis, 'Array');
		const originalJSON = getDescriptor(globalThis, 'JSON');
		const fixed = getDescriptor(globalThis, 'Infinity');
		if (fixed.writable || fixed.enumerable || fixed.configurable ||
		    Reflect.deleteProperty(globalThis, 'Infinity')) throw 1;
		if (getDescriptor(globalThis, 'Array').value !== Array ||
		    getDescriptor(globalThis, 'globalThis').value !== globalThis) throw 2;
		delete globalThis.Array;
		if (typeof Array !== 'undefined' || Object.hasOwn(globalThis, 'Array')) throw 3;
		Object.defineProperty(globalThis, 'Array', {
			value: 40, writable: true, enumerable: false, configurable: true
		});
		if (Array !== 40) throw 4;
		globalThis.Array = Array + 2;
		if (Array !== 42) throw 5;
		delete globalThis.Array;
		if (Object.hasOwn(globalThis, 'Array')) throw 6;
		Object.defineProperty(globalThis, 'JSON', {get() { return 20; }, configurable: true});
		if (JSON !== 20) throw 7;
		delete globalThis.JSON;
		Object.defineProperty(globalThis, 'JSON', originalJSON);
		Object.defineProperty(globalThis, 'Array', originalArray);
		if (Array !== originalArray.value || JSON !== originalJSON.value) throw 8;
		throw 42;
	"#;
	check_intrinsic_snapshots(source);
}

#[test]
fn global_object_creation_resumes_after_memory_replacement() {
	let source = r#"
		const descriptor = Object.getOwnPropertyDescriptor(globalThis, 'Array');
		if (!descriptor || descriptor.value !== Array || !descriptor.writable ||
		    descriptor.enumerable || !descriptor.configurable) throw 1;
		if (Object.getOwnPropertyDescriptor(globalThis, 'NaN').configurable) throw 2;
		delete globalThis.Array;
		if (typeof Array !== 'undefined') throw 3;
		Object.defineProperty(globalThis, 'Array', {value: 42, configurable: true});
		throw Array;
	"#;
	let mut small = vec![0; 9 * 1024];
	let mut large = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut small).unwrap();
	interpreter.start_module(source).unwrap();
	let mut exhausted = false;
	for _ in 0..10_000 {
		match interpreter.step(10_000) {
			StepStatus::BudgetExhausted => {}
			StepStatus::MemoryExhausted => {
				exhausted = true;
				break;
			}
			status => panic!("unexpected pre-replacement status {status:?}"),
		}
	}
	assert!(exhausted, "small memory did not pause global creation");
	let mut interpreter = interpreter.replace_memory(&mut large).unwrap();
	for _ in 0..10_000 {
		match interpreter.step(10_000) {
			StepStatus::BudgetExhausted => {}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(value))) => {
				assert_eq!(value, 42.0);
				return;
			}
			status => panic!("unexpected post-replacement status {status:?}"),
		}
	}
	panic!("global property test did not finish");
}
