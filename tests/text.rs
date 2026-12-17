use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			result => return result,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn string_conversion_uses_live_methods_and_the_original_receiver() {
	let source = r#"
		let order = '';
		const base = { get toString() {
			order += 'g';
			return function () { order += 't'; return this; };
		} };
		const object = Object.create(base);
		object.value = 42;
		object.valueOf = function () { order += 'v'; return this.value; };
		const boxed = new String(object);
		if (boxed.valueOf() !== '42' || order !== 'gtv' || String({}) !== '[object Object]') throw 1;
		if (String({ toString: 5, valueOf() { return null; } }) !== 'null') throw 2;
		boxed.toString = function () { return 'override'; };
		if (String(boxed) !== 'override') throw 3;
		try { String(Object.create(null)); throw 4; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { String({ get toString() { throw 8; } }); throw 5; } catch (error) { if (error !== 8) throw error; }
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
fn string_index_methods_use_utf16_and_distinguish_out_of_range_results() {
	let source = r#"
		const string = 'A😀Z';
		if (string.length !== 4 || string.at(-1) !== 'Z' || string.at(-5) !== undefined) throw 1;
		if (string.at(1) !== '\ud83d' || string.at(-2) !== '\ude00' || string.at(-0.9) !== 'A') throw 2;
		if (string.charAt(1.8) !== '\ud83d' || string.charAt(4) !== '' || string.charAt(-1) !== '') throw 3;
		if (string.charCodeAt(1) !== 0xd83d || string.charCodeAt(2) !== 0xde00 || string.charCodeAt(4) === string.charCodeAt(4)) throw 4;
		if (string.codePointAt(1) !== 0x1f600 || string.codePointAt(2) !== 0xde00 || string.codePointAt(4) !== undefined) throw 5;
		if ('\ud800X'.codePointAt(0) !== 0xd800 || '\ud800'.codePointAt(0) !== 0xd800) throw 6;
		if (new String('42').charAt(1) !== '2' || String.prototype.at.call(42) !== '4') throw 7;
		if (string.at(Infinity) !== undefined || string.charAt(-Infinity) !== '' || string.charCodeAt(NaN) !== 65) throw 8;
		const long = 'abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ😀';
		if (long.charAt(61) !== 'Z' || long.codePointAt(62) !== 0x1f600) throw 9;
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
fn string_index_coercions_resume_without_replaying_receiver_or_index() {
	let source = r#"
		let order = '';
		const receiver = { [Symbol.toPrimitive](hint) { order += hint; return 'AZ'; } };
		const index = { get valueOf() { order += 'g'; return () => { order += 'v'; return '-1'; }; } };
		if (String.prototype.at.call(receiver, index) !== 'Z' || order !== 'stringgv') throw 1;
		try { String.prototype.charAt.call(null, index); throw 2; }
		catch (error) { if (!(error instanceof TypeError) || order !== 'stringgv') throw error; }
		try { String.prototype.charAt.call(Symbol(), index); throw 3; }
		catch (error) { if (!(error instanceof TypeError) || order !== 'stringgv') throw error; }
		try { ''.at(Symbol()); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2000 {
		let status = interpreter.step(7);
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
				panic!("restore at boundary {boundary}: {error:?}");
			});
	}
	panic!("string indexing did not finish");
}

#[test]
fn string_ranges_apply_relative_or_clamped_utf16_bounds() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			r#"
		let effects = '';
		const receiver = { toString() { effects += 'r'; return 'α😀ω'; } };
		const start = { valueOf() { effects += 's'; return -2.9; } };
		const end = { valueOf() { effects += 'e'; return -1; } };
		if (String.prototype.slice.call(receiver, start, end) !== '\uDE00' ||
		    effects !== 'rse' || 'abcdef'.substring(4.9, 1.1) !== 'bcd' ||
		    'abc'.substring(-Infinity, -2) !== '' ||
		    'abc'.substring(0, undefined) !== 'abc' ||
		    'abc'.slice(3, 1) !== '' || 'abc'.slice(-Infinity, Infinity) !== 'abc' ||
		    'abc'.slice(NaN, null) !== '' || String.prototype.slice.length !== 2 ||
		    String.prototype.substring.length !== 2) throw false;
		try { String.prototype.slice.call(null, start); throw false; }
		catch (e) { if (e.constructor !== TypeError || effects !== 'rse') throw e; }
		try { 'abc'.substring(Symbol(), end); throw false; }
		catch (e) { if (e.constructor === TypeError) throw effects === 'rse'; }
	"#,
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
	);
}

#[test]
fn a_string_range_copies_across_chunks_after_restoration() {
	let prefix = "α😀".repeat(32);
	let body = "oλ😀".repeat(15);
	let start = prefix.encode_utf16().count() + 1;
	let end = start + 1 + body.encode_utf16().count();
	let source = format!(
		r#"let n = 0;
		const result = "{prefix}😀{body}end".slice(
			{{valueOf() {{ n++; return {start}; }}}},
			{{valueOf() {{ n++; return {end}; }}}}
		);
		throw n === 2 && result === "\uDE00{body}";"#
	);
	let mut bytes = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(&source).unwrap();
	let expected =
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)));
	for boundary in 0..900 {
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
	panic!("string range did not finish");
}

#[test]
fn trimming_scans_utf16_whitespace_across_snapshots() {
	let source = r#"
		const whitespace = '\t\n\v\f\r \u00a0\u1680\u2000\u200a\u2028\u2029\u202f\u205f\u3000\ufeff';
		const padding = whitespace.repeat(15);
		const payload = '\u0085\u180e\u200b\ud800a😀 \udc00';
		let calls = 0;
		const input = {
			[Symbol.toPrimitive](hint) {
				if (hint !== 'string') throw 1;
				calls++;
				return padding + payload + padding;
			}
		};
		if (String.prototype.trim.call(input) !== payload ||
		    String.prototype.trimStart.call(input) !== payload + padding ||
		    String.prototype.trimEnd.call(input) !== padding + payload ||
		    calls !== 3) throw 2;
		if (padding.trim() !== '' || padding.trimStart() !== '' ||
		    padding.trimEnd() !== '' || ''.trim() !== '' || 'abc'.trim() !== 'abc') throw 3;
		if (String.prototype.trim.call(42) !== '42' || String.prototype.trimEnd.length !== 0) throw 4;
		try { String.prototype.trimStart.call(null); throw 5; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { String.prototype.trimEnd.call(Symbol()); throw 6; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw 42;
	"#;
	let mut bytes = [0; 192 * 1024];
	let mut destination = [0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..900 {
		let status = interpreter.step(73);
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
	panic!("string trimming did not finish");
}

#[test]
fn string_search_resumes_utf16_matching_after_ordered_coercion() {
	let source = r#"
		const string = 'ω'.repeat(50) + '😀zz' + 'ω'.repeat(10) + '😀zz';
		let trace = '';
		const receiver = { toString() { trace += 'r'; return string; } };
		const needle = {
			get [Symbol.match]() { trace += 'm'; return false; },
			toString() { trace += 'n'; return '😀zz'; }
		};
		const position = { valueOf() { trace += 'p'; return 51; } };
		if (!String.prototype.includes.call(receiver, needle, position) || trace !== 'rmnp') throw 1;
		if (String.prototype.indexOf.call(receiver, needle, position) !== 64 ||
		    trace !== 'rmnprnp') throw 2;
		if (string.indexOf('\ude00z') !== 51 || string.lastIndexOf('\ude00z') !== 65 ||
		    string.lastIndexOf('😀zz', 63.9) !== 50 || string.lastIndexOf('😀zz', NaN) !== 64 ||
		    string.lastIndexOf('😀zz', -Infinity) !== -1) throw 3;
		if (!string.startsWith('\ude00z', 51) || string.startsWith('😀zz', Infinity) ||
		    !string.endsWith('😀zz', 54) || !string.endsWith('😀zz', undefined) ||
		    string.endsWith('😀zz', NaN)) throw 4;
		if ('abc'.lastIndexOf('', NaN) !== 3 || 'abc'.indexOf('', 9) !== 3 ||
		    ''.indexOf('x') !== -1 || !''.includes('', 1) || !'undefined'.startsWith()) throw 5;
		const rejected = { get [Symbol.match]() { return {}; }, toString() { throw 6; } };
		try { string.startsWith(rejected, {valueOf() { throw 7; }}); throw 8; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { String.prototype.endsWith.call(null, {get [Symbol.match]() { throw 9; }}); throw 10; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw 42;
	"#;
	let mut bytes = [0; 192 * 1024];
	let mut destination = [0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..900 {
		let status = interpreter.step(67);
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
	panic!("string search did not finish");
}

#[test]
fn string_concat_and_repeat_use_ordered_conversions_and_range_errors() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		let effects = '';
		const receiver = { toString() { effects += 'r'; return 'α'; } };
		const part = { toString() { effects += 'c'; return '😀'; } };
		const count = { valueOf() { effects += 'n'; return 2.8; } };
		if (String.prototype.concat.call(receiver, part, 2, undefined) !== 'α😀2undefined' ||
		    String.prototype.repeat.call(receiver, count) !== 'αα' ||
		    effects !== 'rcrn' || 'a'.repeat() !== '' || 'a'.repeat(-0.5) !== '' ||
		    ''.repeat(1e100) !== '' || 'x'.concat() !== 'x') throw false;
		for (const amount of [-1, Infinity, -Infinity, 4294967296]) {
			try { 'x'.repeat(amount); throw false; }
			catch (e) { if (e.constructor !== RangeError) throw e; }
		}
		try { 'x'.concat(Symbol(), part); throw false; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { String.prototype.repeat.call(null, count); throw false; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw effects === 'rcrn';
	").unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
	);
}

#[test]
fn string_padding_resumes_ordered_coercion_and_utf16_copying() {
	let mut memory = vec![0; 160 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
		let trace = '';
		const receiver = {toString() { trace += 's'; return 'λ'; }};
		const length = {valueOf() { trace += 'n'; return 4.9; }};
		const fill = {toString() { trace += 'f'; return '😀'; }};
		const padded = String.prototype.padStart.call(receiver, length, fill);
		if (padded !== '😀\uD83Dλ' || trace !== 'snf') throw 1;
		const right = String.prototype.padEnd.call(receiver, length, fill);
		if (right !== 'λ😀\uD83D' || trace !== 'snfsnf') throw 2;
		if ('λ'.padStart(3, undefined) !== '  λ' || 'λ'.padEnd(3) !== 'λ  ' ||
		    'λ'.padStart(0, fill) !== 'λ' || trace !== 'snfsnf' ||
		    'λ'.padEnd(Infinity, '') !== 'λ') throw 3;
		try { 'λ'.padEnd(Infinity, fill); throw 4; }
		catch (e) { if (!(e instanceof RangeError) || trace !== 'snfsnff') throw e; }
		const block = 'abcdefghij😀kλ'.repeat(5);
		const start = 'λ'.padStart(block.length * 2 + 4, block);
		if (start !== block + block + 'abcλ') throw 5;
		const end = 'λ'.padEnd(block.length * 2 + 4, block);
		if (end !== 'λ' + block + block + 'abc') throw 6;
		throw 42;
	"#,
		)
		.unwrap();
	for boundary in 0..1800 {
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
	panic!("string padding did not finish");
}

#[test]
fn well_formed_strings_detect_and_repair_unpaired_surrogates_across_snapshots()
{
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const prefix = 'abcdefghijklmnop💩'.repeat(19);
		const paired = '\uD800\uDC00';
		const malformed = prefix + '\uD800' + paired + '\uDC00' + 'z\uDFFF';
		const repaired = prefix + '\uFFFD' + paired + '\uFFFDz\uFFFD';
		let calls = 0;
		const wrapper = {toString() { ++calls; return malformed; }};
		if (String.prototype.isWellFormed.call(wrapper) ||
		    String.prototype.toWellFormed.call(wrapper) !== repaired ||
		    calls !== 2 || !repaired.isWellFormed() || repaired.toWellFormed() !== repaired)
		    throw 1;
		if ('\uD800'.isWellFormed() || '\uDC00'.isWellFormed() ||
		    !paired.isWellFormed() || !''.isWellFormed() || ''.toWellFormed() !== '' ||
		    String.prototype.toWellFormed.call(42) !== '42') throw 2;
		try { String.prototype.toWellFormed.call(null); throw 3; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { String.prototype.isWellFormed.call(Symbol()); throw 4; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw 42;
	"#).unwrap();
	for boundary in 0..1800 {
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
	panic!("string well-formedness did not finish");
}

#[test]
fn unicode_case_mapping_resumes_expansions_and_final_sigma_lookahead() {
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const marks = '\u0308'.repeat(90);
		let coerced = 0;
		const source = { toString() { coerced++; return 'AΣ' + marks + 'AΣ' + marks; } };
		const lower = String.prototype.toLowerCase.call(source);
		if (lower !== 'aσ' + marks + 'aς' + marks || coerced !== 1) throw 1;
		if ('Σ'.toLowerCase() !== 'σ' || 'AΣ.A'.toLowerCase() !== 'aσ.a' ||
		    'AΣ\u0345'.toLowerCase() !== 'aς\u0345' ||
		    'AΣ\uD800A'.toLowerCase() !== 'aς\uD800a') throw 2;
		const upper = String.prototype.toUpperCase.bind('\0\uD800ßﬃ𐐨');
		if (upper() !== '\0\uD800SSFFI𐐀' ||
		    String.prototype.toUpperCase.name !== 'toUpperCase' ||
		    String.prototype.toUpperCase === String.prototype.toLowerCase) throw 3;
		const reserved = { toString() { throw 4; } };
		if ('İ'.toLocaleLowerCase(reserved) !== 'i\u0307' ||
		    'ß'.toLocaleUpperCase(reserved) !== 'SS' ||
		    '\u0000'.toUpperCase() !== '\u0000') throw 5;
		throw 42;
	"#).unwrap();
	for boundary in 0..1800 {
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
	panic!("Unicode conversion did not finish");
}

#[test]
fn string_replacement_preserves_code_units_templates_and_callback_results() {
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		if ('abc'.replace('b', "[$`][$&][$'] [$$][$1][$<x>]") !== "a[a][b][c] [$][$1][$<x>]c" ||
		    'aaa'.replaceAll('aa', 'X') !== 'Xa' || 'aaa'.replace('a', 'X') !== 'Xaa' ||
		    '😀'.replaceAll('', '|') !== '|\uD83D|\uDE00|' ||
		    ''.replaceAll('', '$&!') !== '!') throw 1;
		let trace = '';
		const input = 'a猫😀a猫';
		const result = input.replaceAll('a', function (match, index, original) {
			if (this !== undefined || match !== 'a' || original !== input) throw 2;
			trace += 'c' + index;
			return {toString() {
				trace += 's' + index;
				return 'x'.replace('x', index);
			}};
		});
		if (result !== '0猫😀4猫' || trace !== 'c0s0c4s4') throw 3;
		const absent = 'abc'.replace('x', {toString() { trace += 'n'; return 'value'; }});
		if (absent !== 'abc' || trace !== 'c0s0c4s4n' ||
		    'undefined'.replace() !== 'undefined') throw 4;
		throw 42;
	"#).unwrap();
	for boundary in 0..1800 {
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
	panic!("string replacement did not finish");
}

#[test]
fn string_replace_dispatches_symbol_hooks_before_receiver_coercion() {
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("
		let trace = '';
		const receiver = {toString() { throw 1; }};
		const token = {};
		const result = {};
		const search = {
			get [Symbol.match]() { trace += 'm'; return true; },
			get flags() {
				trace += 'f';
				return {toString() {trace += 'g'; return 'ig';}};
			},
			get [Symbol.replace]() {
				trace += 'h';
				return function (value, replacement) {
					trace += 'c';
					if (this !== search || value !== receiver || replacement !== token) throw 2;
					return result;
				};
			},
		};
		if (String.prototype.replaceAll.call(receiver, search, token) !== result ||
		    trace !== 'mfghc' ||
		    String.prototype.replace.call(receiver, search, token) !== result ||
		    trace !== 'mfghchc') throw 3;
		Number.prototype[Symbol.replace] = function (value, replacement) {
			if (this !== 7 || value !== receiver || replacement !== token) throw 4;
			return result;
		};
		if (String.prototype.replace.call(receiver, 7, token) !== result) throw 5;
		try {
			'x'.replaceAll({[Symbol.match]: true, flags: 'i', get [Symbol.replace]() { throw 6; }});
			throw 7;
		} catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { 'x'.replace({[Symbol.replace]: 3}); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	").unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn concatenation_shares_the_right_operand_across_chunk_boundaries() {
	let mut memory = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
			const left = 'a'.repeat(40) + '\uD83D';
			const right = '\uDE00' + 'π'.repeat(100);
			const joined = left + right;
			const another = left + '!' + right;
			if (joined.length !== 142 || joined.codePointAt(40) !== 0x1F600 ||
			    joined.slice(42) !== 'π'.repeat(100) || another.length !== 143 ||
			    another.charAt(41) !== '!' || left.length !== 41 || right.length !== 101) throw 1;
			if ('' + joined !== joined || another + '' !== another) throw 2;
			throw 42;
			"#,
		)
		.unwrap();
	for _ in 0..900 {
		let status = interpreter.step(17);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("string concatenation did not finish");
}

#[test]
fn repeated_and_concatenated_text_keeps_its_output_after_restoration() {
	let prefix = "x😀α".repeat(32);
	let source = format!(
		"let effects = 0;
		 const result = 'x😀α'.repeat({{valueOf() {{ effects++; return 32; }}}})
		   .concat({{toString() {{ effects++; return 'x'; }}}}, '{prefix}');
		 throw result === '{prefix}x{prefix}' && effects === 2;"
	);
	let mut bytes = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(&source).unwrap();
	let expected =
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)));
	for boundary in 0..900 {
		let status = interpreter.step(23);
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
	panic!("string assembly did not finish");
}

#[test]
fn template_literals_resume_lexing_coercion_and_unicode_output() {
	let source = r#"
		let order = '';
		const value = { [Symbol.toPrimitive](hint) { order += hint; return 'x'; } };
		const first = `before${order += 'a', value}after${(order += 'b', 42)}!`;
		if (first !== 'beforexafter42!' || order !== 'astringb') throw 1;
		const nested = `outer ${`inner ${{number: await Promise.resolve(42)}.number}`} ${{toString() { return '🦀'; }}}`;
		if (nested !== 'outer inner 42 🦀') throw 2;
		if (`${''}` !== '' || `x\${42}\`y` !== 'x${42}`y' || `\u{1F600}` !== '😀') throw 3;
		if (`left<CRLF>middle<CR>right` !== 'left\nmiddle\nright') throw 4;
		if (`join\<CRLF>ed` !== 'joined') throw 5;
		if (eval('`eval ${21 * 2}`') !== 'eval 42') throw 6;
		try { `bad ${Symbol()} ${(order += 'c')}`; throw 7; }
		catch (error) { if (!(error instanceof TypeError) || order !== 'astringb') throw error; }
		throw 42;
	"#
	.replace("<CRLF>", "\r\n")
	.replace("<CR>", "\r");
	let mut memory = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(&source).unwrap();
	for boundary in 0..2500 {
		let status = interpreter.step(11);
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
				panic!("restore at boundary {boundary}: {error:?}");
			});
	}
	panic!("template evaluation did not finish");
}

#[test]
fn template_literals_reject_invalid_escapes_and_unterminated_substitutions() {
	for source in [r"`\8`", r"`${1}\xZZ`", "`", "`${}`", "`${42", "`${42}"] {
		let mut memory = [0; 32 * 1024];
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
fn tagged_templates_cache_frozen_arrays_and_pass_uncoerced_values() {
	let source = r#"
		let visits = '';
		const key = Symbol();
		const target = {
			get tag() {
				visits += 'g';
				return function (strings, value) {
					if (this !== target || value !== key) throw 1;
					visits += 'c';
					return strings;
				};
			}
		};
		async function render() {
			return target.tag`a\n${(visits += 'e', await Promise.resolve(key))}\u{1F600}`;
		}
		const first = await render();
		const again = await render();
		if (visits !== 'gecgec' || first !== again || first.raw !== again.raw) throw 2;
		if (first.length !== 2 || first[0] !== 'a\n' || first[1] !== '😀') throw 3;
		if (first.raw.length !== 2 || first.raw[0] !== 'a\\n' || first.raw[1] !== '\\u{1F600}') throw 4;
		const raw = Object.getOwnPropertyDescriptor(first, 'raw');
		const element = Object.getOwnPropertyDescriptor(first, '0');
		if (raw.writable || raw.enumerable || raw.configurable || element.writable || !element.enumerable || element.configurable) throw 5;
		if (Object.isExtensible(first) || Object.isExtensible(first.raw)) throw 6;
		try { first.raw[0] = ''; throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { first.length = 0; throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		function tag(parts) { return parts; }
		const invalid = tag`\8${key}\xQ0`;
		if (invalid[0] !== undefined || invalid[1] !== undefined || !Object.hasOwn(invalid, '0')) throw 9;
		if (invalid.raw[0] !== '\\8' || invalid.raw[1] !== '\\xQ0') throw 10;
		if (tag`same` === tag`same` || eval('tag`same`') === eval('tag`same`')) throw 11;
		const newline = tag`one<CRLF>two`;
		if (newline[0] !== 'one\ntwo' || newline.raw[0] !== 'one\ntwo') throw 12;
		function Maker() { this.value = 42; }
		function make() { return Maker; }
		const instance = new make`create`();
		throw instance.value;
	"#
	.replace("<CRLF>", "\r\n");
	let mut memory = [0; 192 * 1024];
	let mut destination = [0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(&source).unwrap();
	for boundary in 0..3000 {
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
				panic!("restore at boundary {boundary}: {error:?}");
			});
	}
	panic!("tagged template evaluation did not finish");
}

#[test]
fn optional_chains_cannot_be_used_directly_as_template_tags() {
	for source in [
		"const x = {}; x?.f`body`;",
		"const x = {}; x?.`body`;",
		"const x = {}; x?.f\n`body`;",
		"null?.f\n`body`;",
	] {
		let mut memory = [0; 32 * 1024];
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
fn string_raw_reads_fragments_and_converts_substitutions_in_order() {
	let source = r#"
		let order = '';
		const raw = {
			get length() { order += 'l'; return { valueOf() { order += 'n'; return 2; } }; },
			get 0() { order += 'a'; return { toString() { order += 'x'; return 'left'; } }; },
			get 1() { order += 'b'; return 'right'; },
		};
		const template = { get raw() { if (this !== template) throw 1; order += 'r'; return raw; } };
		const substitution = { [Symbol.toPrimitive](hint) { order += hint; return 42; } };
		if (String.raw(template, substitution, Symbol()) !== 'left42right' || order !== 'rlnaxstringb') throw 2;
		if (String.raw`raw\n${42}\u{1F600}` !== 'raw\\n42\\u{1F600}') throw 3;
		if (String.raw`\8` !== '\\8' || String['raw']({raw: 'abc'}, '_') !== 'a_bc') throw 4;
		if (String.raw({raw: [undefined, null]}, false) !== 'undefinedfalsenull') throw 5;
		if (String.raw({raw: []}, Symbol()) !== '' || String.raw({raw: ['one']}, Symbol()) !== 'one') throw 6;
		for (const input of [undefined, null, {}, {raw: null}, {raw: [Symbol()]}]) {
			try { String.raw(input); throw 7; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		throw 42;
	"#;
	let mut memory = [0; 128 * 1024];
	let mut direct = Interpreter::new(&mut memory).unwrap();
	direct.start_module(source).unwrap();
	assert_eq!(
		drive(&mut direct),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);

	// Leave room for `instanceof` lookups since each restore restarts collection.
	let mut memory = vec![0; 144 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2500 {
		let status = interpreter.step(13);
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
				panic!("restore at boundary {boundary}: {error:?}");
			});
	}
	panic!("string raw evaluation did not finish");
}

#[test]
fn suspended_string_conversion_preserves_lookup_order_and_callback_results() {
	let source = r#"
		let count = 0;
		const object = {
			get toString() { count++; return () => { count++; return object; }; },
			valueOf() { return 40 + count; },
		};
		throw Number(String(object));
	"#;
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in (0..2500).step_by(5) {
		let status = interpreter.step(5);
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
	panic!("string conversion did not finish");
}

#[test]
fn quoted_strings_preserve_ecmascript_utf16_code_units() {
	let cases = [
		(
			r#"if ("😀" === "\uD83D\uDE00") throw "\u{1f600}".length;"#,
			2.0,
		),
		(r#"if ("\uD800" !== "\uFFFD") throw "\uD800".length;"#, 1.0),
		(r#"if (!'') throw "\x61\t\0".length;"#, 3.0),
		(r#"throw ("😀" + "\\x").length;"#, 4.0),
		("throw 'line\\\r\ncontinuation'.length;", 16.0),
	];

	for (source, expected) in cases {
		let mut memory = [0; 32 * 1024];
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
fn strict_string_escape_errors_are_detected_before_evaluation() {
	for escape in [r"\01", r"\8", r"\u{110000}", r"\u{}", r"\x1", r"\u123z"] {
		let mut memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter
			.start_module(&format!("throw 1; '{escape}';"))
			.unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Syntax { offset: 9 }),
			"{escape}"
		);
	}
}

#[test]
fn strict_reserved_words_can_name_properties_and_cannot_name_bindings() {
	let mut bytes = [0; 32 * 1024];
	for source in [
		"super;",
		"yield;",
		"let implements = 0;",
		"const f = (protected) => protected;",
	] {
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				drive(&mut interpreter),
				StepStatus::Failed(ScriptError::Syntax { .. }),
			),
			"{source}"
		);
	}
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"throw ({implements: 40}).implements + ({yield: 2}).yield;",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
	);
}

#[test]
fn the_lexer_handles_hashbang_and_unicode_spacing_across_source_chunks() {
	for source in [
		format!("#!{}\u{2028}\u{a0}throw\u{3000}42;", "x".repeat(32)),
		"// comment\u{2029}throw 42;".to_owned(),
		"\u{feff}function f() { return/* foo\u{2028}*/ 99; } if (f() === undefined) throw 42;".to_owned(),
		r#"throw eval('#!ignored\n42');"#.to_owned(),
	] {
		let mut memory = [0; 32 * 1024];
		let mut other = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(&source).unwrap();
		assert_eq!(interpreter.step(12), StepStatus::BudgetExhausted);
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut other, &image).unwrap();
		assert_eq!(
			drive(&mut restored),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}",
		);
	}

	for (source, offset) in [
		(" #! misplaced", 1),
		("\u{feff}#! misplaced", 3),
		("# alone", 0),
		(r#"Function('#!ignored\n"use strict";');"#, 0),
	] {
		let mut memory = [0; 32 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Syntax { offset }),
			"{source}",
		);
	}
}

#[test]
fn string_decoding_and_comparison_resume_from_snapshots() {
	let prefix = "😀αxyz".repeat(20);
	let source = format!(
		"const left = '{prefix}\\x61'; throw left === '{prefix}a' && left < '{prefix}ab';"
	);
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(&source).unwrap();
	let expected =
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)));
	for step in 0..4000 {
		if step % 43 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|err| {
					panic!("restore at step {step}: {err:?}")
				});
			assert_eq!(drive(&mut restored), expected, "step {step}");
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			result => {
				assert_eq!(result, expected);
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn indexed_strings_expose_individual_utf16_units() {
	for source in [
		r#"const s = "α😀"; throw s["length"] === 3 && s[0] === "α" && s["1"] === "\uD83D" && s[2] === "\uDE00";"#,
		r#"const s = "\uD800"; throw s[-0] === "\uD800" && s["-0"] === undefined && s["00"] === undefined && s[1] === undefined;"#,
		r#"try { "x"[0] = "y"; } catch (error) { throw error.name === "TypeError"; }"#,
		r#"const a = [5]; const b = new Uint16Array(1); b["0"] = 9; throw a["0"] === 5 && b["0"] === 9;"#,
	] {
		let mut bytes = [0; 48 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true))),
			"{source}"
		);
	}
}

#[test]
fn a_long_string_index_scan_can_resume_after_restoration() {
	let text = "α😀".repeat(50);
	let source = format!(r#"throw "{text}"[130] === "\uD83D";"#);
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(&source).unwrap();
	let expected =
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)));
	for boundary in 0..2500 {
		if boundary % 17 == 0 {
			let mut image = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut image).unwrap();
			let mut restored = Interpreter::restore(&mut other, &image)
				.unwrap_or_else(|error| {
					panic!("restore at work step {boundary}: {error:?}")
				});
			assert_eq!(drive(&mut restored), expected, "work step {boundary}");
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
fn string_binary_operators_apply_primitive_coercion_and_utf16_ordering() {
	for source in [
		r#"throw "score: " + 42 === "score: 42";"#,
		r#"throw (null + ": " + true) === "null: true";"#,
		r#"throw ("zero:" + -0 + "," + undefined) === "zero:0,undefined";"#,
		r#"throw "10" < "2" && !("10" < 2) && (10 > "2");"#,
		r#"throw "" <= "" && "" < "x" && "a" < "ab" && "ab" > "a" && "zz" > "aaa";"#,
		r#"throw "\uD800" < "\uE000" && "\uD800" > "\uD7FF";"#,
		r#"throw " 0x2a " == 42 && false == "" && !("42" === 42);"#,
		r#"throw "0" != null && undefined != "" && "not a number" != 0;"#,
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true))),
			"{source}"
		);
	}
}

#[test]
fn string_split_resumes_search_and_ordered_conversion() {
	let source = r#"
		let trace = '';
		const prefix = 'ω'.repeat(50);
		const receiver = { toString() { trace += 'r'; return prefix + 'a😀' + prefix + 'a😀z'; } };
		const separator = {
			get [Symbol.split]() { trace += 'g'; return null; },
			toString() { trace += 's'; return 'a😀'; }
		};
		const limit = { valueOf() { trace += 'l'; return 4294967298; } };
		const pieces = String.prototype.split.call(receiver, separator, limit);
		if (pieces.length !== 2 || pieces[0] !== prefix || pieces[1] !== prefix || trace !== 'grls') throw 1;
		pieces.push('tail');
		if (pieces.length !== 3 || pieces[2] !== 'tail') throw 12;
		if (String.prototype.split.call(receiver, separator, 0).length !== 0 || trace !== 'grlsgrs') throw 2;
		const undefinedSeparator = 'undefined'.split(undefined);
		if (undefinedSeparator.length !== 1 || undefinedSeparator[0] !== 'undefined' ||
		    ''.split('').length !== 0 || ''.split('x')[0] !== '' || 'anullb'.split(null)[1] !== 'b') throw 3;
		const overlapping = 'aaaaa'.split('aa', -1);
		if (overlapping.length !== 3 || overlapping[0] !== '' || overlapping[1] !== '' || overlapping[2] !== 'a') throw 4;
		const adjacent = '::a::::'.split('::');
		if (adjacent.length !== 4 || adjacent[0] !== '' || adjacent[1] !== 'a' ||
		    adjacent[2] !== '' || adjacent[3] !== '') throw 5;
		const units = 'α😀z'.split('');
		if (units.length !== 4 || units[0] !== 'α' || units[1] !== '\ud83d' ||
		    units[2] !== '\ude00' || units[3] !== 'z' ||
		    '😀x'.split('\ud83d')[1] !== '\ude00x' ||
		    '😀x'.split('\ude00')[0] !== '\ud83d') throw 6;
		const hook = { get [Symbol.split]() {
			trace += 'h';
			return function (a, b) {
				if (this !== hook || a !== receiver || b !== limit) throw 7;
				trace += 'c';
				return 'hook result';
			};
		} };
		if (String.prototype.split.call(receiver, hook, limit) !== 'hook result' || trace !== 'grlsgrshc') throw 8;
		String.prototype[Symbol.split] = function (source, count) {
			return this === '4' && source === 'x' && count === 2;
		};
		if ('x'.split('4', 2) !== true || String.prototype.split.length !== 2) throw 9;
		try { String.prototype.split.call(null, hook, limit); throw 10; }
		catch (e) { if (e.constructor !== TypeError || trace !== 'grlsgrshc') throw e; }
		try { String.prototype.split.call(receiver, { [Symbol.split]: 3 }, limit); throw 11; }
		catch (e) { if (e.constructor !== TypeError || trace !== 'grlsgrshc') throw e; }
		throw 42;
	"#;
	let mut memory = [0; 192 * 1024];
	let mut other = [0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..900 {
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
		core::mem::swap(&mut memory, &mut other);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("string split did not finish");
}

#[test]
fn string_split_resumes_output_after_memory_growth() {
	let mut initial = vec![0; 96 * 1024];
	let mut larger = vec![0; 1024 * 1024];
	let mut interpreter = Interpreter::new(&mut initial).unwrap();
	interpreter.start_module(r#"
		let calls = 0;
		const input = { toString() { calls++; return 'a'.repeat(2048) + 'z'; } };
		const limit = { valueOf() { calls++; return -1; } };
		const output = String.prototype.split.call(input, '', limit);
		throw calls === 2 && output.length === 2049 && output[0] === 'a' && output[2048] === 'z';
	"#).unwrap();
	let run = |vm: &mut Interpreter<'_>| {
		for _ in 0..3000 {
			let status = vm.step(29);
			if status != StepStatus::BudgetExhausted {
				return status;
			}
		}
		panic!("string split did not finish");
	};
	assert_eq!(run(&mut interpreter), StepStatus::MemoryExhausted);
	let mut interpreter = interpreter.replace_memory(&mut larger).unwrap();
	assert_eq!(
		run(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true))),
	);
}

#[test]
fn uri_conversion_resumes_across_percent_escapes_and_utf16_pairs() {
	let source = r#"
		const reserved = ";/?:@&=+$,#";
		const escaped = '%3b%2F%3f%3A%40%26%3d%2B%24%2c%23';
		if (encodeURI(reserved) !== reserved || decodeURI(escaped) !== escaped ||
		    decodeURIComponent(escaped) !== reserved || encodeURIComponent(reserved) !== '%3B%2F%3F%3A%40%26%3D%2B%24%2C%23') throw 1;
		if (encodeURIComponent("-_.!~*'()Az09") !== "-_.!~*'()Az09" ||
		    encodeURI('é /💩') !== '%C3%A9%20/%F0%9F%92%A9' ||
		    decodeURIComponent('%00%7f%C2%80%F4%8f%bf%bf') !== '\u0000\u007f\u0080\uDBFF\uDFFF') throw 2;
		if (decodeURI('\uD800') !== '\uD800' || decodeURIComponent('\uDC00') !== '\uDC00' ||
		    decodeURI('%252f') !== '%2f') throw 3;
		for (const invalid of ['%', '%4', '%xx', '%80', '%C0%80', '%E2%82', '%E2x%82%AC',
		    '%ED%A0%80', '%F4%90%80%80', '%F0%9F%20%A9']) {
			try { decodeURIComponent(invalid); throw 4; }
			catch (error) { if (error.constructor !== URIError) throw error; }
		}
		for (const invalid of ['\uD800', '\uDC00', '\uD800a', '\uD800\uD800']) {
			try { encodeURI(invalid); throw 5; }
			catch (error) { if (error.constructor !== URIError) throw error; }
		}
		let conversions = 0;
		const source = '¢/💩'.repeat(180);
		const input = { [Symbol.toPrimitive](hint) {
			if (hint !== 'string') throw 6;
			conversions++;
			return source;
		} };
		const output = encodeURIComponent(input);
		if (conversions !== 1 || output.length !== 21 * 180 || decodeURIComponent(output) !== source) throw 7;
		try { encodeURI(Symbol()); throw 8; }
		catch (error) { if (error.constructor !== TypeError) throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut other = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(41);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut other);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("URI conversion did not finish");
}

#[test]
fn uri_conversion_keeps_the_committed_output_after_memory_growth() {
	let mut memory = vec![0; 112 * 1024];
	let mut larger = vec![0; 512 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		let conversions = 0;
		const text = '💩'.repeat(4096);
		const encoded = encodeURIComponent({ toString() { conversions++; return text; } });
		throw conversions === 1 && encoded.length === 49152 &&
		      encoded.slice(0, 12) === '%F0%9F%92%A9' && encoded.slice(-12) === '%F0%9F%92%A9';
	"#).unwrap();
	let run = |vm: &mut Interpreter<'_>| {
		for _ in 0..4000 {
			let status = vm.step(89);
			if status != StepStatus::BudgetExhausted {
				return status;
			}
		}
		panic!("URI conversion did not finish");
	};
	assert_eq!(run(&mut interpreter), StepStatus::MemoryExhausted);
	let mut interpreter = interpreter.replace_memory(&mut larger).unwrap();
	assert_eq!(
		run(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
	);
}
#[test]
fn string_code_construction_resumes_numeric_arguments_in_order() {
	let source = r#"
		let trace = '';
		const arg = (value, label) => ({ valueOf() { trace += label; return value; } });
		const chars = String.fromCharCode(arg(0x10041, 'a'), arg(-1, 'b'), 0xd83d, 0xde00, -0);
		if (chars !== 'A\uffff😀\0' || trace !== 'ab' ||
		    String.fromCharCode(Infinity, NaN, 65.9) !== '\0\0A') throw 1;
		const points = String.fromCodePoint(arg('65', 'c'), arg(0x1f600, 'd'), 0xd800, 0x10ffff);
		if (points !== 'A😀\ud800\u{10ffff}' || String.fromCodePoint() !== '' ||
		    String.fromCharCode() !== '' || trace !== 'abcd') throw 2;
		const bounds = [-1, NaN, Infinity, 1.01, 0x110000];
		for (const invalid of bounds) {
			try { String.fromCodePoint(invalid, arg(42, 'unexpected')); throw 3; }
			catch (error) { if (!(error instanceof RangeError) || trace !== 'abcd') throw error; }
		}
		try { String.fromCodePoint(0n); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (String.fromCharCode.name !== 'fromCharCode' || String.fromCodePoint.length !== 1) throw 5;
		throw 42;
	"#;
	let mut memory = vec![0; 160 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(13);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("string code construction did not finish");
}

#[test]
fn string_normalize_and_locale_compare_follow_unicode_and_metadata() {
	let mut memory = [0; 160 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
		const combined = '\u00C5\u2ADC\u0958\u2126\u0344';
		if (combined.normalize() !== '\u00C5\u2ADD\u0338\u0915\u093C\u03A9\u0308\u0301') throw 1;
		if (combined.normalize(undefined) !== combined.normalize('NFC')) throw 2;
		if (combined.normalize('NFD') !== 'A\u030A\u2ADD\u0338\u0915\u093C\u03A9\u0308\u0301') throw 3;
		if (combined.normalize('NFKC') !== '\u00C5\u2ADD\u0338\u0915\u093C\u03A9\u0308\u0301') throw 4;
		if (combined.normalize('NFKD') !== 'A\u030A\u2ADD\u0338\u0915\u093C\u03A9\u0308\u0301') throw 5;
		const s = '\u1E9B\u0323';
		if (s.normalize('NFC') !== '\u1E9B\u0323' || s.normalize('NFD') !== '\u017F\u0323\u0307' ||
		    s.normalize('NFKC') !== '\u1E69' || s.normalize('NFKD') !== 's\u0323\u0307') throw 6;
		if ('\u1100\u1161\u11A8'.normalize('NFC') !== '각' || '\u1100\u1161'.normalize('NFC') !== '가' || '가'.normalize('NFD') !== '\u1100\u1161' ||
		    '\u0CCB'.normalize('NFC') !== '\u0CCB' || '\uFB03'.normalize('NFKC') !== 'ffi') throw 7;
		if ('\uD800'.normalize('NFC') !== '\uD800' || 'a\uD800\u0301'.normalize('NFD') !== 'a\uD800\u0301' ||
		    '\uD83D\uDE00'.normalize('NFC') !== '\uD83D\uDE00') throw 8;
		for (const bad of [null, '', 'nfc', 'NFC1']) {
			try { 'a'.normalize(bad); throw 9; }
			catch (e) { if (e.constructor !== RangeError) throw e; }
		}
		let trace = '';
		const receiver = {toString() {trace += 'r'; return combined;}};
		const form = {toString() {trace += 'f'; return 'NFKC';}};
		if (String.prototype.normalize.call(receiver, form) !== combined.normalize('NFKC') || trace !== 'rf') throw 10;
		trace = '';
		try { String.prototype.normalize.call(receiver, {toString() {trace += 'b'; throw 11;}}); throw 12; }
		catch (e) { if (e !== 11 || trace !== 'rb') throw e; }
		try { String.prototype.normalize.call(Symbol(), form); throw 13; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { 'a'.normalize(Symbol()); throw 14; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		for (const [name, method, length] of [
			['normalize', String.prototype.normalize, 0],
			['localeCompare', String.prototype.localeCompare, 1],
		]) {
			const descriptor = Object.getOwnPropertyDescriptor(String.prototype, name);
			if (!descriptor || descriptor.value !== method || !descriptor.writable || descriptor.enumerable || !descriptor.configurable) throw 15;
			const nameDescriptor = Object.getOwnPropertyDescriptor(method, 'name');
			const lengthDescriptor = Object.getOwnPropertyDescriptor(method, 'length');
			if (nameDescriptor.value !== name || nameDescriptor.writable || nameDescriptor.enumerable || !nameDescriptor.configurable) throw 16;
			if (lengthDescriptor.value !== length || lengthDescriptor.writable || lengthDescriptor.enumerable || !lengthDescriptor.configurable) throw 17;
			if (method.prototype !== undefined) throw 18;
			try { new method(); throw 19; }
			catch (e) { if (!(e instanceof TypeError)) throw e; }
		}
		const pairs = [
			['o\u0308', 'ö'], ['ä\u0323', 'a\u0323\u0308'], ['a\u0308\u0323', 'a\u0323\u0308'],
			['ạ\u0308', 'a\u0323\u0308'], ['ä\u0306', 'a\u0308\u0306'], ['ă\u0308', 'a\u0306\u0308'],
			['Å', 'A\u030A'], ['x\u031B\u0323', 'x\u0323\u031B'], ['ự', 'u\u0323\u031B'],
			['Ç', 'C\u0327'], ['Ω', 'Ω'], ['ô', 'o\u0302'], ['ṩ', 's\u0323\u0307'],
			['ḋ\u0323', 'd\u0323\u0307'], ['ḋ\u0323', 'ḍ\u0307'], ['가', '\u1100\u1161'],
		];
		for (const [a, b] of pairs) {
			if (a.localeCompare(b) !== 0 || b.localeCompare(a) !== 0) throw 20;
		}
		if (!('a'.localeCompare('b') < 0 && 'b'.localeCompare('a') > 0 &&
		      'h'.localeCompare('H') === -'H'.localeCompare('h'))) throw 21;
		trace = '';
		const left = {toString() {trace += 'l'; return '\u00C5';}};
		const right = {toString() {trace += 'r'; return 'A\u030A';}};
		if (String.prototype.localeCompare.call(left, right,
			{toString() {throw 22;}}, {toString() {throw 23;}}) !== 0 || trace !== 'lr') throw 24;
		if ('a'.localeCompare() !== 'a'.localeCompare(undefined) ||
		    'a'.localeCompare(undefined) !== 'a'.localeCompare('undefined')) throw 25;
		try { String.prototype.localeCompare.call(Symbol(), right); throw 26; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { 'a'.localeCompare(Symbol()); throw 27; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { String.prototype.localeCompare.call(null, right); throw 28; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw 42;
	"#,
		)
		.unwrap();
	let mut status = StepStatus::BudgetExhausted;
	for _ in 0..100_000 {
		status = interpreter.step(100);
		if status != StepStatus::BudgetExhausted {
			break;
		}
	}
	assert_eq!(
		status,
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn normalization_and_locale_compare_resume_with_snapshots() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
		const marks = '\u0301\u0323'.repeat(20);
		let normalizeCalls = 0;
		const receiver = {
			toString() {
				normalizeCalls++;
				return '\u00C5' + marks + '\u1100\u1161\u11A8' + '\u0CCB';
			}
		};
		const form = {toString() {normalizeCalls++; return 'NFKD';}};
		const normalized = String.prototype.normalize.call(receiver, form);
		const expected = 'A' + '\u0323'.repeat(20) + '\u030A' + '\u0301'.repeat(20) +
			'\u1100\u1161\u11A8' + '\u0CC6\u0CC2\u0CD5';
		if (normalized !== expected || normalizeCalls !== 2) throw 1;
		if ('\u1100\u1161\u11A8\u0CCB'.normalize('NFC') !== '각\u0CCB') throw 2;
		let compareCalls = 0;
		const left = {toString() {compareCalls++; return '\u00C5' + '\u0301'.repeat(12);}};
		const right = {toString() {compareCalls++; return 'A\u030A' + '\u0301'.repeat(12);}};
		if (String.prototype.localeCompare.call(left, right) !== 0 || compareCalls !== 2) throw 3;
		if ('ự'.localeCompare('u\u0323\u031B') !== 0 || 'h'.localeCompare('H') <= 0) throw 4;
		throw 42;
	"#,
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..12000 {
		let status = interpreter.step(13);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected, "finished at boundary {boundary}");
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
	panic!("Unicode normalization and comparison did not finish");
}

#[test]
fn string_substr_applies_annex_b_bounds_and_coercions_across_restores() {
	let source = r#"
		let events = '';
		const receiver = { toString() { events += 'r'; return 'α😀ω'; } };
		const start = { valueOf() { events += 's'; return -3.9; } };
		const length = { valueOf() { events += 'l'; return 3; } };
		if (String.prototype.substr.call(receiver, start, length) !== '😀ω' ||
		    events !== 'rsl') throw 1;
		if ('abc'.substr(-1) !== 'c' || 'abc'.substr(1, 1) !== 'b' ||
		    'abc'.substr(-5, 2) !== 'ab' || 'abc'.substr(5) !== '' ||
		    'abc'.substr(1, -1) !== '' || 'abc'.substr(1, undefined) !== 'bc' ||
		    'abc'.substr(1, NaN) !== '' || 'abc'.substr(Infinity) !== '' ||
		    'abc'.substr(-Infinity, 2) !== 'ab' || 'abc'.substr(0, Infinity) !== 'abc') throw 2;
		const descriptor = Object.getOwnPropertyDescriptor(String.prototype, 'substr');
		if (!descriptor || !descriptor.writable || descriptor.enumerable ||
		    !descriptor.configurable || descriptor.value !== String.prototype.substr) throw 3;
		if (String.prototype.substr.length !== 2 || String.prototype.substr.name !== 'substr') throw 4;
		try { new String.prototype.substr(); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { String.prototype.substr.call(null); throw 6; }
		catch (error) { if (!(error instanceof TypeError) || events !== 'rsl') throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(17);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}");
			});
	}
	panic!("string substr did not finish");
}
