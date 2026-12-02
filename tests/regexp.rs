use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

#[test]
fn regexp_compilation_backtracking_and_capture_results_survive_snapshots() {
	let source = r#"
		const pattern = new RegExp('^(a|ab)+?([0-9]{2,3})$', 'igd');
		const result = pattern.exec('abA123');
		if (result.length !== 3 || result[0] !== 'abA123' ||
		    result[1] !== 'A' || result[2] !== '123' ||
		    result.index !== 0 || result.input !== 'abA123' || result.groups !== undefined ||
		    result.indices[0][1] !== 6 || result.indices[1][0] !== 2 ||
		    result.indices[2][0] !== 3 || result.indices.groups !== undefined) throw 1;
		if (pattern.flags !== 'dgi' || pattern.lastIndex !== 6 ||
		    !pattern.global || !pattern.ignoreCase || !pattern.hasIndices ||
		    pattern.sticky || pattern.multiline || pattern.unicode || pattern.unicodeSets) throw 2;
		if (pattern.exec('abA123') !== null || pattern.lastIndex !== 0) throw 3;
		const repeated = new RegExp('(?:a(b)?)+', 'd').exec('aba');
		if (repeated[0] !== 'aba' || repeated[1] !== undefined ||
		    repeated.indices[1] !== undefined) throw 4;
		const empty = new RegExp('(a?)*').exec('');
		if (empty[0] !== '' || empty[1] !== undefined) throw 5;
		const unicode = new RegExp('.', 'uy');
		unicode.lastIndex = 1;
		const point = unicode.exec('😀!');
		if (point[0] !== '😀' || point.index !== 0 || unicode.lastIndex !== 2 ||
		    unicode.exec('😀!')[0] !== '!' || unicode.exec('😀!') !== null ||
		    unicode.lastIndex !== 0) throw 6;
		if (new RegExp('^\\w+\\b$', 'm').exec('.\nword\n.').index !== 2 ||
		    !new RegExp('[^a-c]\\s\\D', 'i').test('d !') ||
		    new RegExp('a.*b').test('a\nb') || !new RegExp('a.*b', 's').test('a\nb')) throw 7;
		if (new RegExp('/\n').source !== '\\/\\n' || RegExp().source !== '(?:)' ||
		    RegExp.prototype.source !== '(?:)' || RegExp.prototype.global !== undefined) throw 8;
		const descriptor = Object.getOwnPropertyDescriptor(pattern, 'lastIndex');
		if (!descriptor.writable || descriptor.enumerable || descriptor.configurable ||
		    RegExp(pattern) !== pattern || new RegExp(pattern) === pattern ||
		    Object.prototype.toString.call(pattern) !== '[object RegExp]') throw 9;
		let events = '';
		const test = RegExp.prototype.test;
		const input = {toString() {events += 'toString;'; return 'a';}};
		const receiver = {
			get exec() {
				events += 'get;';
				return function (text) {
					if (this !== receiver || text !== 'a') throw 10;
					events += 'call;';
					return {};
				};
			},
		};
		if (!test.call(receiver, input) || events !== 'toString;get;call;') throw 11;
		class Custom extends RegExp {}
		const custom = new Custom('a', 'y');
		if (!(custom instanceof Custom) || !custom.test('ab') || custom.lastIndex !== 1) throw 12;
		throw 42;
	"#;
	let mut memory = vec![0; 384 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1600 {
		let status = interpreter.step(19);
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
	panic!("RegExp evaluation did not finish");
}

#[test]
fn regexp_rejects_invalid_patterns_and_flags_and_respects_index_writes() {
	let source = r#"
		for (const [pattern, flags] of [
			['(', ''], ['[z-a]', ''], ['a{3,2}', ''], ['a**', ''],
			['a', 'gg'], ['a', 'uv'], ['a', 'z'],
		]) {
			try { new RegExp(pattern, flags); throw 1; }
			catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		}
		const fixed = new RegExp('a', 'g');
		Object.freeze(fixed);
		try { fixed.exec('a'); throw 2; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		let conversions = 0;
		const ordinary = new RegExp('a');
		ordinary.lastIndex = { valueOf() { conversions++; return 100; } };
		if (ordinary.exec('a')[0] !== 'a' || conversions !== 1) throw 3;
		try { RegExp.prototype.test.call({ exec() { return 0; } }, ''); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for _ in 0..800 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
	}
	panic!("RegExp validation did not finish");
}
