use emplace_js::{Interpreter, ScriptError, StartError, StepStatus, Value};

#[test]
fn exponentiation_is_right_associative_and_handles_ecmascript_number_edges() {
	for source in [
		"throw 2 ** 3 ** 2 === 512 && 2 * 3 ** 2 === 18;",
		"throw 16 ** 0.5 === 4 && 2 ** -3 === 0.125 && 2 ** '-2' === 0.25;",
		"throw (-2) ** 3 === -8 && 1 / ((-0) ** 3) === -Infinity;",
		"throw Number.isNaN((-1) ** Infinity) && Number.isNaN(1 ** NaN) && NaN ** 0 === 1;",
		"let n = 2; throw ++n ** 2 === 9 && n++ ** 2 === 9;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true))),
			"{source}"
		);
	}
	for source in [
		"-2 ** 3;",
		"0 + typeof 2 ** 3;",
		"2 ** -3 ** 4;",
		"await 2 ** 3;",
	] {
		let mut memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn object_and_number_constructors_preserve_primitive_and_object_semantics() {
	for source in [
		"const a = {}; throw Object(a) === a && new Object(a) === a;",
		"const a = Object(null); a.n = 42; throw a.n === 42 && a !== Object();",
		"const n = new Number('42'); throw typeof n === 'object' && +n === 42 && n == '42' && n !== 42 && n !== new Number(42);",
		"const a = Object('41'); throw a + 1 === '411' && Number(a) === 41;",
		"throw Number() === 0 && Number(null) === 0 && Number(true) === 1 && Number('0x2A') === 42 && Number.isNaN(Number(undefined));",
		"throw Number.isInteger(42) && !Number.isInteger(42.5) && !Number.isNaN('NaN') && !Number.isFinite(new Number(1));",
		"throw Number['isFinite'](42) && !Number.isFinite(Infinity) && Number['POSITIVE_INFINITY'] === Infinity;",
		"throw Number.isSafeInteger(Number.MAX_SAFE_INTEGER) && !Number.isSafeInteger(Number.MAX_SAFE_INTEGER + 1) && Number.MIN_VALUE > 0;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true))),
			"{source}",
		);
	}
}

#[test]
fn number_boxing_restores_during_native_string_conversion() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let zeros = "0".repeat(180);
	interpreter
		.start_module(&format!(
			"const number = new Number('{zeros}42'); throw +number;"
		))
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..250 {
		let status = interpreter.step(13);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &snapshot).unwrap();
		assert_eq!(run(&mut restored, 13), expected);
	}
	panic!("number conversion did not complete");
}

#[test]
fn bitwise_operators_use_32_bit_coercion_and_javascript_precedence() {
	for (expression, expected) in [
		("1 << 2 + 1", 8.0),
		("2 + 1 << 3", 24.0),
		("1 | 6 ^ 3 & 5", 7.0),
		("0 || 4 & 7", 4.0),
		("1 | 2 === 1", 1.0),
		("2 << 3 << 2", 64.0),
		("-2.9 >> 1", -1.0),
		("-2.9 >>> 1", 2_147_483_647.0),
		("1 << -1", -2_147_483_648.0),
		("0x1_0000_0001 | 0", 1.0),
		("~undefined", -1.0),
		("~(1 & false)", -1.0),
		("true | Infinity", 1.0),
	] {
		let mut memory = [0; 48 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter
			.start_module(&format!("throw {expression};"))
			.unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(expected))),
			"{expression}"
		);
	}
}

#[test]
fn arithmetic_and_bitwise_compound_assignments_return_the_written_value() {
	for (operator, start, right, expected) in [
		("+=", 40.0, 2.0, 42.0),
		("-=", 50.0, 8.0, 42.0),
		("*=", 21.0, 2.0, 42.0),
		("/=", 84.0, 2.0, 42.0),
		("%=", 142.0, 100.0, 42.0),
		("**=", 2.0, 5.0, 32.0),
		("<<=", 21.0, 1.0, 42.0),
		(">>=", -84.0, 1.0, -42.0),
		(">>>=", -1.0, 1.0, 2_147_483_647.0),
		("&=", 46.0, 43.0, 42.0),
		("|=", 40.0, 2.0, 42.0),
		("^=", 43.0, 1.0, 42.0),
	] {
		let mut memory = [0; 48 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter
			.start_module(&format!("let n = {start}; let result = n {operator} {right}; if (n === result) throw result;"))
			.unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(expected))),
			"{operator}"
		);
	}
}

#[test]
fn compound_property_assignments_preserve_order_and_short_circuit_after_restore()
 {
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"
		const object = {value: '4', missing: null};
		const immutable = 42;
		const array = [0];
		let order = 0;
		function base() { order = order * 10 + 1; return object; }
		function key() { order = order * 10 + 2; return 'value'; }
		function rhs() { order = order * 10 + 3; return '2'; }
		function unexpected() { throw 0; }
		const addition = base()[key()] += rhs();
		const skipIndex = array[0] &&= unexpected();
		const skipProperty = object.value ||= unexpected();
		const skipBinding = immutable ||= unexpected();
		const fill = object.missing ??= await Promise.resolve(40);
		object.missing += 2;
		let x = 1;
		let y = 2;
		const chained = x += y *= 10;
		if (order === 123 && addition === '42' && skipProperty === addition
			&& skipIndex === 0 && array[0] === 0 && skipBinding === 42
			&& fill === 40 && object.missing === 42 && chained === 21
			&& x === 21 && y === 20) throw object.missing;
	",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	let capture = |interpreter: Interpreter<'_>| {
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		snapshot
	};
	for boundary in 0..2000 {
		let status = interpreter.step(7);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let snapshot = capture(interpreter);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("compound assignments did not finish");
}

#[test]
fn parentheses_preserve_assignment_references() {
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"
		let n = 0;
		let calls = 0;
		const object = { count: null };
		function base() { calls++; return object; }
		((n)) = 40;
		const fill = (base()['count']) ??= 2;
		const total = (n) += (base().count);
		if (calls === 2 && fill === 2 && total === 42 && n === 42) throw total;
	",
		)
		.unwrap();
	assert_eq!(
		run(&mut interpreter, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	for invalid in [
		"(eval) = 0;",
		"(arguments) += 1;",
		"const object = {}; (object?.count) = 42;",
		"let a = 0; let b = 0; (true ? a : b) = 42;",
	] {
		interpreter.start_module(invalid).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{invalid}"
		);
	}
}

#[test]
fn for_of_uses_fresh_bindings_and_unwinds_break_continue_and_return() {
	let source = "
		const closures = [];
		let seen = 0;
		for (const n of [0, 20, 22, 1, 90]) {
			try {
				if (n === 0) continue;
				if (n === 1) break;
				closures.push(() => n);
			} finally { seen++; }
		}
		if (seen !== 4 || closures.length !== 2 || closures[0]() !== 20 || closures[1]() !== 22) throw 1;
		let existing = 0;
		for (existing of [40]) {}
		for (var v of [2]) {}
		const shadowed = [900];
		try { for (let shadowed of shadowed) throw 0; }
		catch (error) { if (!(error instanceof ReferenceError)) throw error; }
		function first(values) { for (const value of values) return value; }
		if (first([]) === undefined) throw first([existing + v, 900]);
	";
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		run(&mut interpreter, 3),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn for_of_visits_live_array_items_unicode_code_points_and_typed_elements() {
	let source = "
		let observed = '';
		const values = [1, , 3];
		for (const item of values) {
			observed += '/' + item;
			if (item === 1) {
				delete values[2];
				values[1] = 2;
				values.push(4);
			}
		}
		if (observed !== '/1/2/undefined/4') throw 1;
		let widths = '';
		for (const point of new String('a🎮b')) widths += point.length;
		if (widths !== '121') throw 2;
		const view = new Int16Array(3);
		view[0] = 12;
		view[2] = 30;
		let sum = 0;
		for (const item of view) sum += item;
		try { for (const item of null) throw 3; }
		catch (error) { if (error instanceof TypeError) throw sum; }
	";
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	let capture = |interpreter: Interpreter<'_>| {
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		snapshot
	};
	for boundary in 0..2500 {
		let status = interpreter.step(7);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let snapshot = capture(interpreter);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("iteration did not finish");
}

#[test]
fn optional_chains_skip_keys_and_arguments_keep_receivers_and_support_delete() {
	let source = "
		let touches = 0;
		function unexpected() { touches++; return 0; }
		const object = { n: 40, removable: true, add(n) { return this.n + n; } };
		if (null?.x.y !== undefined || null?.[unexpected()] !== undefined
			|| object.missing?.(unexpected()) !== undefined
			|| undefined?.x[unexpected()]?.y !== undefined || touches !== 0) throw 1;
		if (object?.add?.(2) !== 42 || (object?.add)(2) !== 42
			|| (true?.3:0) !== .3 || (null?.n ?? 42) !== 42) throw 2;
		if (!delete object?.removable || 'removable' in object || !delete null?.[unexpected()]
			|| touches !== 0) throw 3;
		const hidden = 42;
		if (eval?.('\"use strict\"; typeof hidden;') !== 'undefined') throw 4;
		try { (null?.missing).n; } catch (error) {
			if (error instanceof TypeError) throw hidden;
		}
	";
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	let capture = |interpreter: Interpreter<'_>| {
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		snapshot
	};
	let mut outcome = StepStatus::BudgetExhausted;
	for boundary in 0..2500 {
		outcome = interpreter.step(5);
		if outcome != StepStatus::BudgetExhausted {
			break;
		}
		let snapshot = capture(interpreter);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	assert_eq!(outcome, expected);
	for invalid in [
		"const o = {}; o?.a = 1;",
		"const o = {}; o?.a.b += 1;",
		"const o = {}; o?.['a'] ||= 1;",
		"new Object?.();",
		"const o = {}; o?.;",
	] {
		interpreter.start_module(invalid).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{invalid}"
		);
	}
}

#[test]
fn numeric_operators_convert_strings_with_ecmascript_number_syntax() {
	for (expression, expected) in [
		(r#"+"\u00a0+42\u2029""#, 42.0),
		(r#""00012.5e1" / 5"#, 25.0),
		(r#""0x2A" | 0"#, 42.0),
		(r#""0b101010" * "1""#, 42.0),
		(r#""0o52" & "255""#, 42.0),
		(r#"+" .42e+2 ""#, 42.0),
		(r#"-"-42""#, 42.0),
		(r#"1 / "-0""#, f64::NEG_INFINITY),
		(r#"+"-Infinity""#, f64::NEG_INFINITY),
		(r#"+"\t\uFEFF""#, 0.0),
		(r#"+"1_2""#, f64::NAN),
		(r#"+"0b102""#, f64::NAN),
		(r#"+"-0x2a""#, f64::NAN),
		(r#"+"+ 42""#, f64::NAN),
		(r#"+"1." + +".e2""#, f64::NAN),
		(r#"+"Infinity.more""#, f64::NAN),
	] {
		let mut memory = [0; 48 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter
			.start_module(&format!("throw {expression};"))
			.unwrap();
		let StepStatus::Failed(ScriptError::Thrown(Value::Number(actual))) =
			run(&mut interpreter, 1)
		else {
			panic!("expected a number from {expression}");
		};
		if expected.is_nan() {
			assert!(actual.is_nan(), "{expression} yielded {actual}");
		} else {
			assert_eq!(actual.to_bits(), expected.to_bits(), "{expression}");
		}
	}
}

#[test]
fn string_to_number_conversion_can_resume_across_source_chunks() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let space = " ".repeat(200);
	let zeros = "0".repeat(200);
	interpreter
		.start_module(&format!("throw +'{space}+{zeros}42.00{space}';"))
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	let mut tested = 0;
	for _ in 0..500 {
		let status = interpreter.step(11);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			assert!(tested > 15);
			return;
		}
		tested += 1;
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &image).unwrap();
		assert_eq!(run(&mut restored, 7), expected, "boundary {tested}");
	}
	panic!("numeric conversion did not complete");
}

#[test]
fn var_hoists_to_the_module_or_function_and_preserves_existing_values() {
	for source in [
		"if (n === undefined) { { let other = 2; var n = 40 + other; } } var n; throw n;",
		"function f(n) { var n; { let other = 2; var n = n + other; } return n; } throw f(40);",
		"function f(n) { var n; function n() { return 42; } var n; return n(); } throw f(0);",
		"var n = 2; for (var i = 0, count = 4; i < count; i++) { var n = n + 9; } throw n + i;",
		"var n = 42; { let n = 800; function f() { var n = 900; } f(); } throw n;",
		"let n = 40; eval('var n = 900; { var local = n; }'); throw n + 2;",
		r#"throw Function('n', '"use strict"; { var n = n + 2; } return n;')(40);"#,
	] {
		let mut bytes = [0; 96 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn var_conflicts_with_intervening_lexical_declarations_in_either_order() {
	for source in [
		"let n; if (false) { var n; }",
		"if (false) { var n; } let n;",
		"{ let n; { var n; } }",
		"{ { var n; } function n() {} }",
		"for (let n = 0; false;) { var n; }",
		"function n() {} var n;",
		"function f() { var n; const n = 0; }",
		"export var n; export var n;",
	] {
		let mut bytes = [0; 48 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn var_declaration_searches_resume_during_compilation_and_initialization() {
	let mut bytes = [0; 64 * 1024];
	let mut restored_bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"{ let pad = 2; { let unused = 5; var result = pad + 40; } } throw result;",
		)
		.unwrap();
	let mut boundaries = 0;
	loop {
		let status = interpreter.step(1);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			break;
		}
		boundaries += 1;
		assert!(boundaries < 500);
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored =
			Interpreter::restore(&mut restored_bytes, &snapshot).unwrap();
		assert_eq!(
			run(&mut restored, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"boundary {boundaries}"
		);
	}
}

#[test]
fn typeof_only_suppresses_unresolvable_identifier_references() {
	let cases = [
		(
			"throw typeof ((unknown)) === 'undefined';",
			Value::Boolean(true),
		),
		(
			"try { typeof unknown.field; } catch (err) { throw err.name === 'ReferenceError'; }",
			Value::Boolean(true),
		),
		(
			"try { typeof blocked; let blocked; } catch (err) { throw err.name === 'ReferenceError'; }",
			Value::Boolean(true),
		),
		(
			"throw typeof Date === 'function' && typeof Promise === 'function' && typeof Math === 'object';",
			Value::Boolean(true),
		),
		(
			"throw typeof function () {} === 'function' && typeof null === 'object' && typeof [] === 'object';",
			Value::Boolean(true),
		),
		(
			"throw typeof 0 === 'number' && typeof '' === 'string' && typeof true === 'boolean';",
			Value::Boolean(true),
		),
		(
			"let n = 0; if (void (n = 42) === undefined) throw n;",
			Value::Number(42.0),
		),
	];
	for (source, value) in cases {
		let mut bytes = [0; 48 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(value)),
			"{source}",
		);
	}
}

#[test]
fn break_and_continue_restore_the_loop_scope_and_run_finally() {
	for source in [
		"let n = 0; let total = 0; while (n < 4) { n = n + 1; try { if (n < 3) continue; break; } finally { total = total + 14; } } throw total;",
		"let n = 40; while (true) { let n = 900; { let other = 800; break; } } throw n + 2;",
		"let n = 0; let result = 2; while (n < 2) { n = n + 1; while (true) { result = result + 20; break; } } throw result;",
		"function f() { while (true) { try { break; } finally { return 42; } } } throw f();",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
	for source in [
		"break;",
		"continue;",
		"while (true) { const f = () => { continue; }; }",
		"while (true) { function f() { break; } }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn do_while_and_for_place_continue_at_the_test_or_update() {
	for source in [
		"let n = 0; do { n = n + 14; continue; } while (n < 42) throw n;",
		"let n = 0; do { n = 42; } while (false); throw n;",
		"let i = 100; let n = 0; for (i = 0; i < 4; i = i + 1) { if (i < 1) continue; n = n + 14; } throw n;",
		"let n = 42; for (; false;) n = 800; for (;;) { break; } throw n;",
		"let n = 0; let i = 0; for (; i < 3;) { i = i + 1; n = n + 14; } throw n;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}",
		);
	}
}

#[test]
fn identifier_updates_return_the_old_or_new_numeric_value() {
	for source in [
		"let n = 40; const old = n++; if (old === 40) throw ++n;",
		"let n = 44; const old = n--; if (old === 44) throw --n;",
		"let n = false; if (n++ === 0) throw n + 41;",
		"let n = 40; n\n++n; throw n + 1;",
		"const n = 0; try { n++; } catch (err) { if (err.name === 'TypeError') throw 42; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn for_head_in_and_of_ambiguities_disambiguate_expressions_from_targets() {
	let positive = r#"
		let calls = 0;
		for (true ? '' in (() => (calls++, {}))() : (() => { throw 1; })();
		     false; ) {}
		if (calls !== 1) throw 1;
		const object = { of: [], in: [] };
		for (object.of in { property: null }) {}
		if (object.of !== 'property') throw 2;
		for (object.in in { property: null }) {}
		if (object.in !== 'property') throw 3;
		for (object.of of [40, 2]) {}
		if (object.of !== 2) throw 4;
		for ((object.in in { property: null }); false; ) {}
		let key = 0;
		for (key ? '' in { property: 1 } : 0; false; ) {}
		let of = 3;
		for (of; false; ) {}
		for (true ? of : of; false; ) {}
		throw 42;
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(positive).unwrap();
	assert_eq!(
		run(&mut interpreter, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module("for (true ? '' in {} : 0; false; ) ;")
		.unwrap();
	assert_eq!(run(&mut interpreter, 1), StepStatus::Complete);
	let negative = "for (true ? 0 : 0 in {}; false; ) ;";
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(negative).unwrap();
	let outcome = run(&mut interpreter, 1);
	assert!(
		matches!(outcome, StepStatus::Failed(ScriptError::Syntax { .. })),
		"{negative}: {outcome:?}"
	);
}

fn run(interpreter: &mut Interpreter<'_>, budget: u64) -> StepStatus {
	for _ in 0..20_000 {
		let outcome = interpreter.step(budget);
		if outcome != StepStatus::BudgetExhausted {
			return outcome;
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn expression_and_control_flow_use_primitive_javascript_semantics() {
	let cases = [
		("", StepStatus::Complete),
		(
			"while (false) throw 10; if (0) throw 11; else {};",
			StepStatus::Complete,
		),
		(
			"if (1 + 3 * 4 === 13) throw -(1 + 2) * 4;",
			StepStatus::Failed(ScriptError::Thrown(Value::Number(-12.0))),
		),
		(
			"if (1 < 2) { if (false) throw 10; } else throw 11;",
			StepStatus::Complete,
		),
		(
			"if (false) ; else if (true) throw !null;",
			StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true))),
		),
		(
			"throw\n1;",
			StepStatus::Failed(ScriptError::Syntax { offset: 6 }),
		),
		(
			"throw /*\n*/1;",
			StepStatus::Failed(ScriptError::Syntax { offset: 11 }),
		),
		(
			"throw 012;",
			StepStatus::Failed(ScriptError::Syntax { offset: 6 }),
		),
		(
			"throw 1; 2 3",
			StepStatus::Failed(ScriptError::Syntax { offset: 11 }),
		),
	];

	for (source, expected) in cases {
		let mut memory = [0; 64 * 256];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(run(&mut interpreter, 1), expected, "{source:?}");
	}
}

#[test]
fn snapshot_resumes_from_each_budget_boundary_before_completion() {
	let source = "/* the lexer crosses more than one caller memory slot */ if (true) { throw 6 * (7 + 1); }";
	let mut memory = [0; 64 * 256];
	let mut destination = [0; 64 * 256];
	let mut machine = Interpreter::new(&mut memory).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(48.0)));
	machine.start_module(source).unwrap();

	for boundary in 0..1024 {
		let mut snapshot = vec![0; machine.snapshot_size()];
		machine.capture(&mut snapshot).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &snapshot).unwrap();
		assert_eq!(run(&mut restored, 7), expected, "boundary {boundary}");

		match machine.step(1) {
			StepStatus::BudgetExhausted => {}
			outcome => {
				assert_eq!(outcome, expected);
				assert!(boundary > source.len());
				return;
			}
		}
	}
	panic!("original evaluation did not finish");
}

#[test]
fn an_infinite_loop_can_be_snapshotted_after_execution_starts() {
	let mut memory = [0; 64 * 24];
	let mut destination = [0; 64 * 24];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("while (true) {}").unwrap();
	assert_eq!(interpreter.step(0), StepStatus::BudgetExhausted);
	for _ in 0..10 {
		assert_eq!(interpreter.step(200), StepStatus::BudgetExhausted);
	}
	assert_eq!(interpreter.start_module(""), Err(StartError::Busy));

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut destination, &snapshot).unwrap();
	for _ in 0..10 {
		assert_eq!(restored.step(200), StepStatus::BudgetExhausted);
	}
}

#[test]
fn a_pending_allocation_retries_in_larger_memory() {
	let mut first = [0; 64 * 10];
	let mut second = [0; 64 * 15];
	let mut third = [0; 64 * 128];
	let mut interpreter = Interpreter::new(&mut first).unwrap();
	interpreter
		.start_module("if (4 * 3 === 12) throw 42;")
		.unwrap();
	assert_eq!(run(&mut interpreter, 3), StepStatus::MemoryExhausted);

	let mut interpreter = interpreter.replace_memory(&mut second).unwrap();
	first.fill(0xff);
	assert_eq!(run(&mut interpreter, 3), StepStatus::MemoryExhausted);

	let mut interpreter = interpreter.replace_memory(&mut third).unwrap();
	second.fill(0xff);
	assert_eq!(
		run(&mut interpreter, 3),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn logical_and_conditional_expressions_only_evaluate_selected_operands() {
	for (source, expected) in [
		(
			"false && missing(); true || missing(); 0 ?? missing(); throw null ?? (false || 42);",
			Value::Number(42.0),
		),
		(
			"let n = 0; const a = (n = n + 1) && (n = n + 1); throw a + n;",
			Value::Number(4.0),
		),
		("throw 1 < 2 ? 42 : missing();", Value::Number(42.0)),
		(
			"throw false ? missing() : false ? missing() : 42;",
			Value::Number(42.0),
		),
		(
			"throw null == undefined && true == 1 && false != 1;",
			Value::Boolean(true),
		),
		("throw 'x' == '\\x78';", Value::Boolean(true)),
	] {
		let mut memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter, 1),
			StepStatus::Failed(ScriptError::Thrown(expected)),
			"{source}"
		);
	}
	for source in [
		"true && false ?? 42;",
		"null ?? false && 42;",
		"null ?? false || 42;",
	] {
		let mut memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn primitive_property_assignment_forwards_to_proxy_prototypes_and_resumes() {
	let source = r#"
		let threw = false;
		try { 2n.extra = 0; } catch (error) { threw = error instanceof TypeError; }
		if (!threw) throw 7;
		function attach(prototype, expected, label) {
			let calls = 0;
			const spy = new Proxy({}, {
				set(_target, key, value, receiver) {
					if (key !== 'test262' || value !== null || receiver !== expected) throw 1;
					calls++;
					return true;
				},
			});
			Object.setPrototypeOf(prototype, spy);
			return () => { if (calls !== 1) throw label; };
		}
		const symbol = Symbol();
		let check = attach(Number.prototype, 0, 2);
		0..test262 = null;
		check();
		check = attach(String.prototype, '', 3);
		''.test262 = null;
		check();
		check = attach(Boolean.prototype, true, 4);
		true.test262 = null;
		check();
		check = attach(Symbol.prototype, symbol, 5);
		symbol.test262 = null;
		check();
		check = attach(BigInt.prototype, 1n, 6);
		1n.test262 = null;
		check();
		throw 42;
	"#;
	let mut memory = vec![0; 384 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1600 {
		let status = interpreter.step(13);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
				"boundary {boundary}"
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
	panic!("primitive property assignment did not finish");
}
