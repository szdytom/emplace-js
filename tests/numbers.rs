use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not finish");
}

fn number(expected: f64) -> StepStatus {
	StepStatus::Failed(ScriptError::Thrown(Value::Number(expected)))
}

#[test]
fn radix_literals_round_like_the_corresponding_unsigned_integer() {
	let mut state = 0x3b19_4f3c_6d8b_0a77_41ad_909e_70de_abcdu128;
	let mut bytes = [0; 32 * 1024];
	for count in 0..128 {
		state ^= state << 47;
		state ^= state >> 53;
		state ^= state << 9;
		let value = state >> count;
		let source = match count % 3 {
			0 => format!("throw 0b{value:b};"),
			1 => format!("throw 0o{value:o};"),
			_ => format!("throw 0x{value:x};"),
		};
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(&source).unwrap();
		assert_eq!(drive(&mut interpreter), number(value as f64), "{source}");
	}

	for (source, expected) in [
		("throw 0B10_10 + 0X20;", 42.0),
		("throw 0x20000000000001;", 9007199254740992.0),
		("throw 0x20000000000003;", 9007199254740996.0),
		("throw 0o0_0_0;", 0.0),
	] {
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), number(expected), "{source}");
	}
}

#[test]
fn an_overflowing_radix_literal_can_resume_from_a_snapshot() {
	let source = format!("throw 0x{};", "f".repeat(257));
	let mut bytes = [0; 32 * 1024];
	let mut other = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(&source).unwrap();
	assert_eq!(interpreter.step(217), StepStatus::BudgetExhausted);
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut restored = Interpreter::restore(&mut other, &image).unwrap();
	assert_eq!(drive(&mut restored), number(f64::INFINITY));
}

#[test]
fn invalid_radix_digits_and_separators_are_early_errors() {
	let mut bytes = [0; 32 * 1024];
	for literal in [
		"0x", "0x_1", "0b2", "0o89", "0xFF_", "0b1__1", "0xfg", "0o07a",
	] {
		let source = format!("throw 42; {literal};");
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(&source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Syntax { offset: 10 }),
			"{source}"
		);
	}
}

#[test]
fn decimal_literals_match_binary64_rounding() {
	let mut bytes = [0; 64 * 1024];
	for (literal, value) in [
		("12_345.6_7e-1_0", 0.000001234567),
		("42.", 42.0),
		("0.e9999999999", 0.0),
		(".44e2", 44.0),
		("12.5e-2", 0.125),
		("1e-999999999999999999999999999", 0.0),
		("1e999999999999999999999999999", f64::INFINITY),
		("1.7976931348623157e308", f64::MAX),
		("1.7976931348623159e308", f64::INFINITY),
		("2.2250738585072014e-308", f64::MIN_POSITIVE),
		("4.9406564584124654e-324", f64::from_bits(1)),
		("2.4703282292062327e-324", 0.0),
	] {
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter
			.start_module(&format!("throw {literal};"))
			.unwrap();
		assert_eq!(drive(&mut interpreter), number(value), "{literal}");
	}

	let midpoint = "1.00000000000000011102230246251565404236316680908203125";
	let just_above = format!("{midpoint}{}1", "0".repeat(800));
	for (literal, value) in [
		(midpoint, 1.0),
		(&just_above, f64::from_bits(1.0f64.to_bits() + 1)),
	] {
		let mut other = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter
			.start_module(&format!("throw {literal};"))
			.unwrap();
		assert_eq!(interpreter.step(41), StepStatus::BudgetExhausted);
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut other, &image).unwrap();
		assert_eq!(drive(&mut restored), number(value), "{literal}");
	}
}

#[test]
fn decimal_exponents_and_separators_enforce_strict_syntax() {
	let mut bytes = [0; 32 * 1024];
	for literal in [
		"00.3", "01e2", "0_3", "1_.0", "1._0", "1e_0", ".1_", "1e", "1e-",
		"42x",
	] {
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter
			.start_module(&format!("throw 42; {literal};"))
			.unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Syntax { offset: 10 }),
			"{literal}"
		);
	}
}

#[test]
fn math_methods_preserve_signed_zero_and_ecmascript_rounding() {
	let source = r#"
		if (!Object.is(Math.abs(-0), 0) || !Object.is(Math.ceil(-0.25), -0)) throw 1;
		if (!Object.is(Math.trunc(-0.25), -0) || !Object.is(Math.sqrt(-0), -0)) throw 2;
		if (!Object.is(Math.round(-0.5), -0) || Math.round(-3.5) !== -3) throw 3;
		if (Math.round(0.49999999999999994) !== 0 || Math.round(-0.5000000000000001) !== -1) throw 4;
		if (Math.round(4503599627370495.5) !== 4503599627370496) throw 5;
		if (!Object.is(Math.sign(-0), -0) || Math.sign(Infinity) !== 1) throw 6;
		if (!Number.isNaN(Math.sign()) || !Number.isNaN(Math.pow(1, Infinity))) throw 7;
		if (Math.pow(NaN, 0) !== 1 || Math.pow(-2, 3) !== -8) throw 8;
		if (Math.imul(0xffffffff, 2) !== -2 || Math.imul(-1.5, 3.5) !== -3) throw 9;
		if (Math.clz32(0) !== 32 || Math.clz32(-1) !== 0 || Math.clz32(16) !== 27) throw 10;
		if (Math.fround(16777217) !== 16777216 || Math.f16round('0x2a') !== 42) throw 11;
		if (Math.atan2(-0, -0) !== -Math.PI || Math.cbrt(-8) !== -2) throw 12;
		if (Math.LN2 !== Math.log(2) || Math.SQRT2 !== Math.sqrt(2)) throw 13;
		if (Math.log2(8) !== 3 || Math.exp(0) !== 1 || Math.cos(0) !== 1) throw 14;
		if (Math.sin !== Math['sin'] || Math.sin === Math.sinh) throw 15;
		if (Math.pow.name !== 'pow' || Math.pow.length !== 2 || Math.log10.length !== 1) throw 16;
		const descriptor = Object.getOwnPropertyDescriptor(Math, 'PI');
		if (descriptor.value !== Math.PI || descriptor.writable || descriptor.enumerable || descriptor.configurable) throw 17;
		if (Reflect.deleteProperty(Math, 'PI')) throw 18;
		try { new Math.pow(2, 3); throw 19; } catch (error) { if (error === 19) throw error; }
		throw 42;
	"#;
	let mut bytes = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(drive(&mut interpreter), number(42.0));
}

#[test]
fn numeric_coercion_calls_methods_in_argument_order() {
	let source = r#"
		let order = '';
		const first = {
			get valueOf() { order += 'a'; return function () { order += 'b'; return this.bits; }; },
			toString() { throw 1; },
			bits: '0xffffffff',
		};
		const second = { valueOf() { order += 'c'; return this; }, toString() { order += 'd'; return '3'; } };
		if (Math.imul(first, second) !== -3 || order !== 'abcd') throw 2;
		const last = { valueOf() { order += 'e'; return 42; } };
		if (!Number.isNaN(Math.max(NaN, last)) || order !== 'abcde') throw 3;
		if (Math.hypot(Infinity, last) !== Infinity || order !== 'abcdee') throw 4;
		if (!Object.is(Number({toString() { return '-0'; }}), -0)) throw 5;
		try { Number(Object.create(null)); throw 6; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { Math.min(42, { valueOf() { throw 7; } }); throw 8; } catch (error) { if (error !== 7) throw error; }
		throw Number({ valueOf() { return 42; } });
	"#;
	let mut memory = [0; 112 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(drive(&mut interpreter), number(42.0));
}

#[test]
fn operators_convert_objects_in_evaluation_order_across_snapshots() {
	let source = r#"
		let order = '';
		const left = { valueOf() { order += 'L'; return '4'; } };
		const right = { valueOf() { order += 'R'; return '2'; } };
		if (left + right !== '42' || order !== 'LR') throw 1;
		if (left < right || order !== 'LRLR') throw 2;
		if (left * right !== 8 || order !== 'LRLRLR') throw 3;
		const add = { valueOf() { order += '+'; return 40; } };
		if (add + right !== '402' || order !== 'LRLRLR+R') throw 4;
		if (!(left == '4') || left === '4' || right == null || !(left == left) || left == right) throw 5;
		if (order !== 'LRLRLR+RL' || +left !== 4 || ~right !== -3) throw 6;
		try { Object.create(null) - 5; throw 7; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw { get valueOf() { return () => 40; } } + { toString() { return 2; } };
	"#;
	let mut memory = vec![0; 112 * 1024];
	let mut destination = vec![0; 112 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..150 {
		let status = interpreter.step(23);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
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
	panic!("operator coercion did not finish");
}

#[test]
fn math_resumes_fixed_and_variadic_string_conversions_from_snapshots() {
	let blanks = " ".repeat(600);
	let source = format!(
		"throw Math.pow(new String('{blanks} 2'), '5 {blanks}') + Math.hypot(3, {{ valueOf() {{ return '4{blanks}'; }} }}) + Math.min(9, '{blanks} 5');"
	);
	let mut bytes = vec![0; 64 * 1024];
	let mut other = vec![0; bytes.len()];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(&source).unwrap();
	let mut pauses = 0;
	loop {
		let status = interpreter.step(101);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			break;
		}
		pauses += 1;
		assert!(pauses < 150);
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut bytes, &mut other);
		interpreter = Interpreter::restore(&mut bytes, &image).unwrap();
	}
	assert!(pauses > 20);
}

#[test]
fn numeric_globals_resume_conversions_and_scan_only_the_numeric_prefix() {
	let zeros = "0".repeat(300);
	let source = r#"
		const zeros = 'PLACEHOLDER';
		if (Number.parseInt !== parseInt || Number.parseFloat !== parseFloat ||
		    globalThis.parseInt !== parseInt || globalThis.parseFloat !== parseFloat) throw 1;
		let trace = '';
		const input = { toString() { trace += 'input;'; return '\uFEFF\t+0x' + zeros + '2aTail'; } };
		const radix = { valueOf() { trace += 'radix;'; return 4294967312; } };
		if (parseInt(input, radix) !== 42 || trace !== 'input;radix;') throw 2;
		if (parseInt('10e3') !== 10 || parseInt('  -0X2a') !== -42 ||
		    parseInt('0x12', 10) !== 0 || !Number.isNaN(parseInt('0x', 16)) ||
		    parseInt('0b11') !== 0 || parseInt('21', 3) !== 7 ||
		    parseInt('z', 36) !== 35 || !Number.isNaN(parseInt('2', 2)) ||
		    !Number.isNaN(parseInt('99', -10)) || !Number.isNaN(parseInt('99', 1))) throw 3;
		if (!Object.is(parseInt(' -000x'), -0) || parseInt('9007199254740993') !== 9007199254740992 ||
		    parseInt('vvvvvvvvvvv', 32) !== 2 ** 55) throw 4;
		if (parseFloat('  +4.2e1tail') !== 42 || parseFloat('42e+') !== 42 ||
		    parseFloat('42e--9') !== 42 || parseFloat('42..1') !== 42 ||
		    parseFloat('0xFF') !== 0 || parseFloat('42.5_3') !== 42.5 ||
		    parseFloat('-InfinityMore') !== -Infinity || !Number.isNaN(parseFloat('   ')) ||
		    !Object.is(parseFloat('-0.0'), -0) || !Number.isNaN(Number('42e+'))) throw 5;
		if (!isFinite({ valueOf() { return '42'; } }) || isFinite('Infinity') ||
		    !isNaN('not a number') || isNaN(null) || Number.isFinite('42')) throw 6;
		const sentinel = {};
		try { parseInt({ toString() { throw sentinel; } }, radix); throw 7; }
		catch (error) { if (error !== sentinel || trace !== 'input;radix;') throw error; }
		try { parseFloat(Symbol()); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw parseFloat('0' + zeros + '42');
	"#
	.replace("PLACEHOLDER", &zeros);
	let mut bytes = vec![0; 192 * 1024];
	let mut other = vec![0; bytes.len()];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(&source).unwrap();
	for _ in 0..800 {
		let status = interpreter.step(37);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut bytes, &mut other);
		interpreter = Interpreter::restore(&mut bytes, &image).unwrap();
	}
	panic!("numeric prefix parsing did not finish");
}

#[test]
fn bigint_literals_parse_compare_and_add_across_snapshots() {
	let source = r#"
		if (typeof 0n !== 'bigint' || !1n || !!0n || !!-0n ||
		    -0n !== 0n || 0b1010n !== 0o12n || 1_000n !== 0x3_e8n) throw 1;
		const boundary = 0x100000000000000000000000000000000000000000000000000000000000000000000000000000000n;
		const lower = 0xffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffn;
		if (boundary - 1n !== lower || lower + 1n !== boundary ||
		    boundary + (-lower) !== 1n || lower - boundary !== -1n || !Object.is(1n - 1n, 0n)) throw 2;
		if (!(boundary > lower) || !(-boundary < -lower) ||
		    boundary !== 0x100000000000000000000000000000000000000000000000000000000000000000000000000000000n) throw 3;
		if (9007199254740993n == 9007199254740992 || 9007199254740992n != 9007199254740992 ||
		    9007199254740993n <= 9007199254740992 || Number(9007199254740993n) !== 9007199254740992 ||
		    !Object.is(5n, 0b101n) || Object.is(5n, 5)) throw 4;
		if (!(3n < 3.5) || !(-3n > -3.5) || 1n == null || 1n < NaN ||
		    !(boundary < Infinity) || !(boundary > -Infinity) || 0n != false || 1n !== 1n) throw 5;
		try { +1n; throw 6; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { 1n + 1; throw 7; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { Math.abs(1n); throw 8; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { throw boundary; } catch (value) { if (value !== boundary) throw 9; }
		throw Number(boundary - lower) + 41;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt evaluation did not finish");
}

#[test]
fn bigint_literals_reject_invalid_suffixes_and_radix_digits() {
	let mut memory = vec![0; 64 * 1024];
	for invalid in [
		"03n", "0xn", "0o8n", "2n3", "2nα", "2_n", "0x_2n", "2.0n", "2e1n",
		"2N",
	] {
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(invalid).unwrap();
		assert!(
			matches!(
				drive(&mut interpreter),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{invalid}"
		);
	}
}

#[test]
fn bigint_factory_and_string_comparisons_resume_coercion() {
	let source = r#"
		let conversions = 0;
		const value = {
			[Symbol.toPrimitive](hint) {
				if (hint !== 'number') throw 1;
				conversions++;
				return '\uFEFF\u2005\t-1234567890123456789012345678901234567890\u2028';
			}
		};
		const integer = BigInt(value);
		if (integer !== -1234567890123456789012345678901234567890n ||
		    conversions !== 1 || BigInt(integer) !== integer ||
		    BigInt(true) !== 1n || BigInt(false) !== 0n ||
		    BigInt(-0) !== 0n || BigInt(' -000 ') !== 0n ||
		    BigInt('\t\uFEFF') !== 0n || BigInt(' +00042 ') !== 42n ||
		    BigInt(' 0X2A ') !== 42n || BigInt('0O52') !== 42n ||
		    BigInt('0b101010') !== 42n) throw 2;
		if (BigInt(Number.MAX_VALUE) != Number.MAX_VALUE ||
		    BigInt(-Number.MAX_VALUE) != -Number.MAX_VALUE ||
		    BigInt(9007199254740992) !== 9007199254740992n ||
		    BigInt(-4294967297) !== -4294967297n) throw 3;
		if (integer != ' -1234567890123456789012345678901234567890 ' ||
		    ' -1234567890123456789012345678901234567891 ' >= integer ||
		    integer >= '-1234567890123456789012345678901234567889' ||
		    1n == '1.0' || '1e0' == 1n || 1n < 'Infinity' || '1z' >= 1n ||
		    0n != '' || '' < 0n || 0n > '\u202F' || '0x2a' != 42n || 42n === '42') throw 4;
		for (const invalid of ['1_0', '0x', '+0b1', '-0o7', '+ 1', '4 2', '42n', '42e0', '0b102']) {
			try { BigInt(invalid); throw 5; }
			catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		}
		for (const invalid of [1.5, NaN, Infinity, -Infinity]) {
			try { BigInt(invalid); throw 6; }
			catch (error) { if (!(error instanceof RangeError)) throw error; }
		}
		for (const invalid of [undefined, null, Symbol()]) {
			try { BigInt(invalid); throw 7; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		try { new BigInt(value); throw 8; }
		catch (error) { if (!(error instanceof TypeError) || conversions !== 1) throw error; }
		const sentinel = {};
		try { BigInt({ valueOf() { throw sentinel; } }); throw 9; }
		catch (error) { if (error !== sentinel) throw error; }
		throw Number(BigInt('42'));
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(43);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt conversions did not finish");
}

#[test]
fn bigint_formatting_resumes_through_string_methods_and_property_keys() {
	let source = r#"
		const digits = '123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890';
		const integer = -BigInt(digits);
		let radices = 0;
		const radix = { valueOf() { radices++; return '16.9'; } };
		if (integer.toString() !== '-' + digits || integer.toLocaleString(radix) !== '-' + digits ||
		    0n.toString(2) !== '0' || 0x1234567890abcdefn.toString(radix) !== '1234567890abcdef' ||
		    radices !== 1 || (-35n).toString(36) !== '-z' || 64n['toString'](2) !== '1000000') throw 1;
		const boxed = Object(integer);
		if (typeof boxed !== 'object' || Object.getPrototypeOf(boxed) !== BigInt.prototype ||
		    Object.getPrototypeOf(integer) !== BigInt.prototype || BigInt.prototype.constructor !== BigInt ||
		    boxed.valueOf() !== integer || BigInt(boxed) !== integer ||
		    Object.prototype.toString.call(integer) !== '[object BigInt]' ||
		    BigInt.prototype[Symbol.toStringTag] !== 'BigInt') throw 2;
		if (String(integer) !== '-' + digits || '' + integer !== '-' + digits ||
		    12n + ' apples' !== '12 apples' || `value ${42n}` !== 'value 42' ||
		    Symbol(42n).description !== '42' || Symbol.for(42n) !== Symbol.for('42') ||
		    new String(integer).valueOf() !== '-' + digits) throw 3;
		const receiver = { [integer]: 42 };
		if (receiver[integer] !== 42 || !(integer in receiver) ||
		    !Object.prototype.hasOwnProperty.call(receiver, integer) ||
		    Object.getOwnPropertyDescriptor(receiver, integer).value !== 42) throw 4;
		Object.defineProperty(receiver, 7n, {value: 7, configurable: true});
		if (receiver[7n] !== 7 || !delete receiver[7n] || 7n in receiver ||
		    !delete receiver[integer] || integer in receiver) throw 5;
		let assigned = 0n;
		Object.defineProperty(BigInt.prototype, 'sink', {
			set(value) { assigned = this + value; }
		});
		2n.sink = 3n;
		2n['sink'] = 7n;
		if (assigned !== 9n) throw 9;
		try { 2n.extra = 0; throw 10; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { 2n.toString(37); throw 6; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		try { 2n.toString(2n); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { BigInt.prototype.toString(radix); throw 8; }
		catch (error) { if (!(error instanceof TypeError) || radices !== 1) throw error; }
		throw Number(42n.toString());
	"#;
	let mut memory = vec![0; 384 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1600 {
		let status = interpreter.step(79);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt formatting did not finish");
}

#[test]
fn bigint_multiplication_resumes_cross_chunk_products() {
	let source = r#"
		const a = 0x200000000000000000000000000000000000000000000000000000000000000000000000000123abcn;
		const b = 0x7ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff3502n;
		const expected = 0xffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffe6a040091d5dffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff18b916178n;
		let trace = '';
		const left = { valueOf() { trace += 'left;'; return a; } };
		const right = { [Symbol.toPrimitive]() { trace += 'right;'; return -b; } };
		if (left * right !== -expected || trace !== 'left;right;' ||
		    -b * -a !== expected || a * 0n !== 0n || 0n * -a !== 0n ||
		    0xffffffffn * 0xffffffffn !== 0xfffffffe00000001n ||
		    0x100000000n * 0x100000000n !== 0x10000000000000000n ||
		    a * 1n !== a) throw 1;
		try { a * 2; throw 2; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw Number(6n * 7n);
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(47);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt multiplication did not finish");
}

#[test]
fn bigint_exponentiation_resumes_each_square_and_accumulation() {
	let source = r#"
		const big = 0x100000000000000000000000000000000000000000000000000000000000000000000000000000000n;
		if (0n ** 0n !== 1n || 0n ** big !== 0n || 1n ** big !== 1n ||
		    (-1n) ** big !== 1n || (-1n) ** (big + 1n) !== -1n ||
		    (-1234567890123456789n) ** 7n !==
		    -4371241899268725428364208289519510588539212553598950486912858825153547618526426094549436384682321156604105518810510686881926429n ||
		    2n ** 1000n != 2 ** 1000 || 2n ** 3n ** 2n !== 512n) throw 1;
		let assigned = 2n;
		assigned **= 10n;
		if (assigned !== 1024n) throw 2;
		try { 0n ** -1n; throw 3; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		try { 2n ** 2; throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw Number(3n ** 3n) + 15;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(43);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt exponentiation did not finish");
}

#[test]
fn bigint_division_and_remainder_resume_with_truncation_toward_zero() {
	let source = r#"
		const divisor = 0x200000000000000000000000000000000000000000000000000000000000000000000000000123abcn;
		const quotient = 0x10000000000000007n;
		const remainder = divisor - 123n;
		const dividend = divisor * quotient + remainder;
		if (dividend / divisor !== quotient || dividend % divisor !== remainder ||
		    -dividend / divisor !== -quotient || dividend / (-divisor) !== -quotient ||
		    -dividend / (-divisor) !== quotient || -dividend % (-divisor) !== -remainder ||
		    dividend % (-divisor) !== remainder || dividend % dividend !== 0n ||
		    remainder / divisor !== 0n || remainder % divisor !== remainder ||
		    1n / divisor !== 0n || -1n % divisor !== -1n || 0n / divisor !== 0n ||
		    -42n / 9n !== -4n || -42n % 9n !== -6n) throw 1;
		let conversions = 0;
		const input = { valueOf() { conversions++; return dividend; } };
		if (input / divisor !== quotient || conversions !== 1) throw 2;
		for (const op of [(a, b) => a / b, (a, b) => a % b]) {
			try { op(1n, 0n); throw 3; }
			catch (error) { if (!(error instanceof RangeError)) throw error; }
			try { op(1n, 1); throw 4; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		throw Number(123n / 3n + 4n % 3n);
	"#;
	let mut memory = vec![0; 384 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1600 {
		let status = interpreter.step(131);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt division did not finish");
}

#[test]
fn bigint_bitwise_operations_preserve_infinite_sign_extension() {
	let source = r#"
		const a = 0x10000000000000000000000000000000000000000000000000000000000000000000000ff00123400n;
		const b = -0x2000000000000000000000000000000000000000000000000000000000000000012121212n;
		if ((a & b) !== 0x10000000000000000000000000000000000000000000000000000000000000000000000ff00002400n ||
		    (a | b) !== -0x2000000000000000000000000000000000000000000000000000000000000000012000212n ||
		    (a ^ b) !== -0x10000000200000000000000000000000000000000000000000000000000000000000000ff12002612n ||
		    ~a !== -a - 1n || ~b !== -b - 1n || ~~a !== a ||
		    ~0n !== -1n || ~-1n !== 0n || (a & -1n) !== a || (b ^ b) !== 0n ||
		    (b & (b - 1n)) !== b - 2n ||
		    (-0x100000000n ^ 0xffffffffn) !== -1n) throw 1;
		let assigned = b;
		assigned ^= a;
		assigned ^= a;
		if (assigned !== b) throw 2;
		try { a & 1; throw 3; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw Number(40n | 2n);
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(41);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt bitwise operations did not finish");
}

#[test]
fn bigint_shifts_resume_across_limbs_and_reverse_negative_counts() {
	let source = r#"
		const large = 0x10000000000000000000000000000000000000000000000000000000000000000000000ff00123400n;
		const huge = 0x100000000000000000000n;
		if (((large << 317n) >> 317n) !== large ||
		    (large << -317n) !== (large >> 317n) ||
		    (large >> -317n) !== (large << 317n) ||
		    (large >> huge) !== 0n || (-large >> huge) !== -1n ||
		    (large << -huge) !== 0n || (-large << -huge) !== -1n ||
		    (0n << huge) !== 0n || (large >> 0n) !== large) throw 1;
		if ((-3n >> 1n) !== -2n || (-3n << -1n) !== -2n ||
		    (-0xffffffff00000001n >> 32n) !== -0x100000000n ||
		    (-0xffffffff00000000n >> 32n) !== -0xffffffffn ||
		    (-0x100000000n >> 31n) !== -2n ||
		    (1n << 32n) !== 0x100000000n || (1n << 63n) !== 0x8000000000000000n ||
		    (-1n >> 4096n) !== -1n) throw 2;
		let assigned = -1234567891n;
		assigned <<= 512n;
		assigned >>= 512n;
		if (assigned !== -1234567891n) throw 3;
		try { 1n >>> 0n; throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { 1n << 2; throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { 1n << huge; throw 6; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		throw Number(21n << 1n);
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(41);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt shifts did not finish");
}

#[test]
fn bigint_width_conversions_resume_index_and_value_coercion() {
	let source = r#"
		const big = 1n << 325n;
		if (BigInt.asIntN(8, 0x80n) !== -128n || BigInt.asIntN(8, -129n) !== 127n ||
		    BigInt.asIntN(1, 3n) !== -1n || BigInt.asUintN(1, -3n) !== 1n ||
		    BigInt.asIntN(325, big - 1n) !== -1n ||
		    BigInt.asIntN(325, -(big >> 1n)) !== -(big >> 1n) ||
		    BigInt.asUintN(325, -1n) !== big - 1n ||
		    BigInt.asUintN(325, big * 2n + 42n) !== 42n ||
		    BigInt.asUintN(32, -2n) !== 0xfffffffen ||
		    BigInt.asUintN(64, -2n) !== 0xfffffffffffffffen ||
		    BigInt.asUintN(Number.MAX_SAFE_INTEGER, big) !== big ||
		    BigInt.asIntN(Number.MAX_SAFE_INTEGER, -big) !== -big ||
		    BigInt.asUintN(NaN, true) !== 0n || BigInt.asIntN(-0.25, -1n) !== 0n) throw 1;
		let effects = '';
		const count = { valueOf() { effects += 'width;'; return '325.9'; } };
		const input = { [Symbol.toPrimitive](hint) {
			if (hint !== 'number') throw 2;
			effects += 'value;';
			return ' -42 ';
		} };
		if (BigInt.asUintN(count, input) !== big - 42n || effects !== 'width;value;') throw 3;
		try { BigInt.asUintN(-1, input); throw 4; }
		catch (error) { if (!(error instanceof RangeError) || effects !== 'width;value;') throw error; }
		try { BigInt.asIntN(0, 1); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { BigInt.asIntN(1n, input); throw 6; }
		catch (error) { if (!(error instanceof TypeError) || effects !== 'width;value;') throw error; }
		try { BigInt.asIntN(0, 'x'); throw 7; }
		catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		throw Number(BigInt.asUintN(6, -22n));
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(43);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt width conversions did not finish");
}

#[test]
fn bigint_values_compare_by_magnitude_in_collections_and_descriptors() {
	let source = r#"
		const original = (1n << 333n) + 1n;
		const equivalent = BigInt(original.toString());
		const different = equivalent + 1n;
		const array = [original, Object(original), original];
		if (!array.includes(equivalent) || array.includes(different) ||
		    array.indexOf(equivalent) !== 0 || array.lastIndexOf(equivalent) !== 2 ||
		    [0].includes(0n) || [0n].indexOf(false) !== -1) throw 1;
		const map = new Map([[original, 1], [equivalent, 2], [different, 3]]);
		if (map.size !== 2 || map.get(equivalent) !== 2 ||
		    map.get(original) !== 2 || map.get(different) !== 3 || !map.delete(equivalent) ||
		    map.size !== 1 || map.has(original)) throw 2;
		const set = new Set([0n, -0n, -1n, original, equivalent]);
		if (set.size !== 3 || !set.has(equivalent) || set.has(different) ||
		    set.intersection(new Set([equivalent])).size !== 1 ||
		    set.union(new Set([equivalent, different])).size !== 4) throw 3;
		const target = Object.defineProperty({}, 'value', {value: original});
		if (!Reflect.defineProperty(target, 'value', {value: equivalent}) ||
		    Reflect.defineProperty(target, 'value', {value: different}) ||
		    target.value !== equivalent) throw 4;
		throw map.get(different) + 39;
	"#;
	let mut memory = vec![0; 320 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(41);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, number(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt equality did not finish");
}

#[test]
fn bigint_json_hooks_run_before_rejecting_unconverted_values() {
	let source = r#"
		for (const value of [42n, Object(42n), [42n], {value: 42n}]) {
			try { JSON.stringify(value); throw 1; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		if (JSON.stringify(42n, (key, value) => String(value)) !== '"42"' ||
		    JSON.stringify({n: 42n}, (key, value) => key === 'n' ? Number(value) : value) !== '{"n":42}') throw 2;
		let keys = '';
		BigInt.prototype.toJSON = function (key) {
			keys += key + ';';
			return Number(this.valueOf());
		};
		if (JSON.stringify([42n, Object(42n)]) !== '[42,42]' ||
		    JSON.stringify({n: 42n}) !== '{"n":42}' || keys !== '0;1;n;') throw 3;
		for (const aggregate of [Math.max, Math.min, Math.hypot]) {
			try { aggregate(NaN, 42n); throw 4; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		throw Number(JSON.stringify(42n));
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(drive(&mut interpreter), number(42.0));
}
