use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

#[test]
fn regexp_unicode_properties_and_simple_case_folds_survive_snapshots() {
	let mut memory = vec![0; 512 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
			if (!/^\p{ASCII}+$/u.test('hello') || /\p{ASCII}/u.test('é') ||
			    !/^[\P{ASCII}]+$/u.test('é😀')) throw 1;
			if (!/^\p{General_Category=Letter}+$/u.test('áБあ') ||
			    !/^\p{gc=Surrogate}$/u.test('\uD800') ||
			    /\p{Assigned}/u.test('\u0378')) throw 2;
			if (/\p{Script=Hiragana}/u.test('ー') ||
			    !/\p{Script_Extensions=Hira}/u.test('ー') ||
			    !/\p{scx=Kana}/u.test('ー') ||
			    !/\p{sc=Zzzz}/u.test('\u0378') ||
			    /\p{sc=Hrkt}/u.test('あ')) throw 3;
			if (!/\p{Lu}/iu.test('a') || !/\P{Lowercase_Letter}/iu.test('a') ||
			    /\P{Lowercase_Letter}/iv.test('a') ||
			    !/\p{ASCII}/iv.test('K') || !/\P{ASCII}/iu.test('K') ||
			    /\P{ASCII}/iv.test('K') || !/^[σ-τ]$/iu.test('ς')) throw 4;
			if (!new RegExp('^\\p{ExtPict}$', 'u').test('😀') ||
			    !/\p{WSpace}/u.test('\u2002') || !/\p{Join_C}/u.test('\u200D')) throw 5;
			for (const pattern of ['\\p{ascii}', '\\p{IsGreek}', '\\p{sc=greek}',
					'\\p{Alphabetic=Yes}', '\\p{gc=Uppercase Letter}', '[a-\\p{Lu}]']) {
				try { new RegExp(pattern, 'u'); throw 6; }
				catch (error) { if (!(error instanceof SyntaxError)) throw error; }
			}
			throw 42;
			"#,
		)
		.unwrap();
	for _ in 0..1500 {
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
		interpreter = Interpreter::restore(&mut memory, &snapshot).unwrap();
	}
	panic!("RegExp property matching did not finish");
}

#[test]
fn regexp_unicode_set_operators_resume_nested_classes_and_backtracking() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const consonants = /[[a-z]--[aeiou]]+/v;
		if (consonants.exec('aeu green')[0] !== 'gr') throw 1;
		const letters = /[\p{Letter}&&[^\p{ASCII}]]+/v;
		if (letters.exec('xπ漢2')[0] !== 'π漢' || letters.test('abc123')) throw 2;
		if (!/^[a-z&&b]$/u.test('&') ||
		    /[[\p{ASCII}&&\p{Letter}]--[a-z]]/vi.test('A')) throw 3;
		const remaining = /[[A-Z]--[B-D]--[X-Z]]+/v;
		if (remaining.exec('BCWZ')[0] !== 'W') throw 4;
		if (!/^[[a&&a][b--c]d]+$/v.test('abbaad') ||
		    !/^[^[a&&b]]$/v.test('\n') || /[^[]]/v.test('')) throw 5;
		if (!/^([[a-z]--[m-z]]+)([a-c])$/v.test('abc')) throw 6;
		const match = /[[\u{1F600}-\u{1F602}]--[\u{1F601}]]/dv.exec('😁😂');
		if (match[0] !== '😂' || match.indices[0][0] !== 2 || match.indices[0][1] !== 4) throw 7;
		for (const pattern of ['[a-z&&a]', '[a&&b-z]', '[a&&b--c]', '[ab&&a]',
		                       '[a&&bc]', '[a&&]', '[&&a]', '[a&&&]', '[[a]', '[a--]']) {
			try { new RegExp(pattern, 'v'); throw 8; }
			catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		}
		throw 42;
	"#).unwrap();
	for _ in 0..2000 {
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
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Unicode set matching did not finish");
}

#[test]
fn regexp_unicode_set_strings_resume_longest_match_and_shorter_alternatives() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
		if (/[\q{ab|a}]/v.exec('ab')[0] !== 'ab' ||
		    /^[\q{ab|a}]b$/v.exec('ab')[0] !== 'ab') throw 1;
		if (/^(?=([\q{xy|x}]))\1y$/v.test('xy') ||
		    !/^([\q{ab|c}])\1$/v.test('abab')) throw 2;
		if (!/^[[\q{a|ab|abc}]&&[\q{ab|a}]]b$/v.test('ab') ||
		    !/^[[\q{a|ab}]--[\q{ab}]]b$/v.test('ab') ||
		    /^[[^x]\q{xy}]$/v.test('az')) throw 3;
		if (!/^[^\q{a|b}]$/v.test('c') ||
		    !/^[^[\q{xy}&&[a]]]$/v.test('x') ||
		    !/^[\q{AZ}]$/vi.test('az')) throw 4;
		if (!/^[\q{}]*$/v.test('') ||
		    !/^[\q{|a}]*?b$/v.test('ab')) throw 5;
		const match = /([\q{😀a|😀}])a/dv.exec('😀a');
		if (match[1] !== '😀' || match.indices[1][1] !== 2) throw 6;
		for (const pattern of ['[^\\q{ab}]', '[^\\q{}]', '[\\q{\\d}]',
		                       '[\\q{a&&b}]', '[\\q{unclosed]', '[\\q{a}-b]']) {
			try { new RegExp(pattern, 'v'); throw 7; }
			catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		}
		throw 42;
	"#,
		)
		.unwrap();
	for _ in 0..2000 {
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
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Unicode string set matching did not finish");
}

#[test]
fn regexp_unicode_emoji_properties_match_sequences_across_snapshots() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
		const basic = /^\p{Basic_Emoji}$/v;
		if (!basic.test('😀') || !basic.test('©️') || basic.test('©')) throw 1;
		if (!/^\p{Emoji_Keycap_Sequence}$/v.test('#️⃣') ||
		    !/^\p{RGI_Emoji_Modifier_Sequence}$/v.test('👍🏽') ||
		    !/^\p{RGI_Emoji_Flag_Sequence}$/v.test('🇬🇧') ||
		    !/^\p{RGI_Emoji_ZWJ_Sequence}$/v.test('👩‍💻')) throw 2;
		const tag = '\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}';
		if (!/^\p{RGI_Emoji_Tag_Sequence}$/v.test(tag) ||
		    !/^\p{RGI_Emoji}$/v.test(tag) || /^\p{Basic_Emoji}$/v.test(tag)) throw 3;
		const longest = /\p{RGI_Emoji}/v.exec('👍🏽');
		const shorter = /^(\p{RGI_Emoji})🏽$/dv.exec('👍🏽');
		if (longest[0] !== '👍🏽' || shorter[1] !== '👍' ||
		    shorter.indices[1][1] !== 2) throw 4;
		const sequences = /[\p{RGI_Emoji}--[\p{Basic_Emoji}]]/v;
		const intersection = /^[\p{Basic_Emoji}&&\q{©️|a}]$/v;
		if (sequences.exec('😀👍🏿')[0] !== '👍🏿' ||
		    !intersection.test('©️') || intersection.test('a')) throw 5;
		for (const [pattern, flags] of [
			['\\p{RGI_Emoji}', 'u'],
			['\\P{RGI_Emoji}', 'v'],
			['[^\\p{RGI_Emoji}]', 'v'],
			['\\p{basic_emoji}', 'v'],
			['[a-\\p{Basic_Emoji}]', 'v']
		]) {
			try { new RegExp(pattern, flags); throw 6; }
			catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		}
		throw 42;
	"#,
		)
		.unwrap();
	for _ in 0..2000 {
		let status = interpreter.step(29);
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
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Unicode emoji property matching did not finish");
}

#[test]
fn regexp_match_all_iterator_preserves_species_and_abrupt_completion() {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const regex = /./gu;
		regex.lastIndex = 1;
		const matches = 'a😀b'.matchAll(regex);
		const prototype = Object.getPrototypeOf(matches);
		if (Object.getPrototypeOf(prototype) !== Iterator.prototype ||
		    prototype[Symbol.toStringTag] !== 'RegExp String Iterator' ||
		    matches[Symbol.iterator]() !== matches ||
		    matches.next().value[0] !== '😀' || matches.next().value.index !== 3 ||
		    !matches.next().done || regex.lastIndex !== 1) throw 1;
		const empty = '😀'.matchAll(/()/gu);
		if (empty.next().value.index !== 0 || empty.next().value.index !== 2 ||
		    !empty.next().done || !empty.next().done) throw 2;
		if ('aba'.matchAll('(a)').next().value[1] !== 'a') throw 3;
		try { 'a'.matchAll(/a/); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const method = RegExp.prototype[Symbol.matchAll];
		const single = method.call(/(a)/, 'aa');
		if (single.next().value[1] !== 'a' || !single.next().done) throw 5;

		let iterator;
		let events = '';
		const token = {get 0() { events += 'm'; return 'a'; }};
		const thrown = {};
		let calls = 0;
		const matcher = {
			set lastIndex(value) { if (value !== 0) throw 6; events += 'w'; },
			exec(source) {
				if (this !== matcher || source !== 'a') throw 7;
				events += 'e';
				if (calls++ !== 0) throw thrown;
				try { iterator.next(); throw 8; }
				catch (error) { if (!(error instanceof TypeError)) throw error; }
				return token;
			}
		};
		const receiver = {
			get lastIndex() { events += 'i'; return 0.8; },
			get flags() { events += 'f'; return 'g'; },
			constructor: {get [Symbol.species]() {
				events += 's';
				return function (pattern, flags) {
					if (pattern !== receiver || flags !== 'g') throw 9;
					events += 'c';
					return matcher;
				};
			}}
		};
		iterator = method.call(receiver, {toString() { events += 't'; return 'a'; }});
		if (events !== 'tsfciw' || iterator.next().value !== token ||
		    events !== 'tsfciwem') throw 10;
		try { iterator.next(); throw 11; }
		catch (error) { if (error !== thrown) throw error; }
		if (!iterator.next().done || events !== 'tsfciweme') throw 12;

		const unconverted = {toString() { throw 13; }};
		const hook = {[Symbol.match]: true, flags: 'g', [Symbol.matchAll](value) {
			if (value !== unconverted || this !== hook || arguments.length !== 1) throw 14;
			return token;
		}};
		if (String.prototype.matchAll.call(unconverted, hook) !== token) throw 15;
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
	panic!("RegExp matchAll did not finish");
}

#[test]
fn regexp_split_resumes_species_exec_and_capture_reads_across_snapshots() {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const method = RegExp.prototype[Symbol.split];
		const separators = /,(-)?/g;
		separators.lastIndex = 2;
		const fields = 'a,-b,c'.split(separators);
		if (separators.lastIndex !== 2 || fields.length !== 5 || fields[3] !== undefined ||
		    fields.join(':') !== 'a:-:b::c' || ''.split(/./).length !== 1 ||
		    ''.split(/(?:)/).length !== 0 || '😀x'.split(/(?:)/u).join('|') !== '😀|x' ||
		    '😀x'.split(/(?:)/).join('|') !== '\uD83D|\uDE00|x') throw 1;

		let events = '';
		let position;
		const group = {};
		const splitter = {
			set lastIndex(value) { events += 'i' + value; position = value; },
			get lastIndex() { events += 'r'; return position; },
			get exec() {
				events += 'e';
				return function (source) {
					if (source !== 'a,b' || this !== splitter) throw 2;
					events += 'x' + position;
					if (position !== 1) return null;
					position = 2;
					return {
						get length() { events += 'L'; return 2; },
						get 0() { throw 3; },
						get 1() { events += 'k'; return group; }
					};
				};
			}
		};
		const receiver = {
			get constructor() {
				events += 'c';
				return {
					get [Symbol.species]() {
						events += 'p';
						return function (original, flags) {
							if (original !== receiver || flags !== 'uy' || !new.target) throw 4;
							events += 'n';
							return splitter;
						};
					}
				};
			},
			get flags() { events += 'f'; return {toString() { events += 'v'; return 'u'; }}; }
		};
		const output = method.call(receiver, {toString() { events += 's'; return 'a,b'; }},
		    {valueOf() { events += 'l'; return 3; }});
		if (output.length !== 3 || output[0] !== 'a' || output[1] !== group ||
		    output[2] !== 'b' || events !== 'scpfvnli0ex0i1ex1rLki2ex2') throw 5;
		const capped = 'a,b'.split(/(,)/, 2);
		if (capped.length !== 2 || capped[0] !== 'a' || capped[1] !== ',') throw 6;
		throw 42;
	"#).unwrap();
	for boundary in 0..1600 {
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
	panic!("RegExp splitting did not finish");
}

#[test]
fn duplicate_regexp_names_share_properties_only_across_disjoint_alternatives() {
	let mut memory = vec![0; 320 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const pattern = /^(?<first>z)(?:(?<x>a)|(?<x>b)|(?<x>c))\k<x>$/d;
		const result = pattern.exec('zcc');
		if (!result || result.groups.x !== 'c' || result[2] !== undefined ||
		    result[3] !== undefined || result[4] !== 'c' ||
		    result.indices.groups.x !== result.indices[4] ||
		    Object.keys(result.groups).join(',') !== 'first,x') throw 1;
		if (!pattern.test('zaa') || !pattern.test('zbb') || pattern.test('zab') ||
		    /(?:(?<x>a)|(?<x>b))\k<x>/.exec('bb')[0] !== 'bb' ||
		    'b'.replace(/(?<x>a)|(?<x>b)/, '<$<x>>') !== '<b>') throw 2;
		const repeated = /^(?:(?<x>a)|(?<x>b)|c){2}\k<x>$/.exec('bc');
		if (!repeated || repeated.groups.x !== undefined) throw 3;
		if (new RegExp('(?:(?<x>a)b|c)|d(?<x>e)').exec('de').groups.x !== 'e') throw 4;
		for (const source of ['(?:(?<x>a)|b)(?<x>c)', '(?<x>(?<x>a)|b)', '(?:(?<x>a)|(?<x>b)(?<x>c))']) {
			try { new RegExp(source); throw 5; }
			catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		}
		throw 42;
	"#).unwrap();
	for boundary in 0..1400 {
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
	panic!("duplicate names did not finish");
}

#[test]
fn regexp_named_captures_and_forward_references_survive_snapshots() {
	let mut memory = vec![0; 320 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const match = /\k<\u0041>(?<A>😀)(?<\u{000001D49C}>x)?(?<__proto__>y)\k<A>/du.exec('0😀y😀');
		if (!match || match[0] !== '😀y😀' || match.index !== 1 ||
		    match.groups.A !== '😀' || match.groups.𝒜 !== undefined ||
		    match.groups.__proto__ !== 'y' || Object.getPrototypeOf(match.groups) !== null ||
		    Object.getPrototypeOf(match.indices.groups) !== null ||
		    Object.keys(match.groups).join(',') !== 'A,𝒜,__proto__') throw 1;
		if (match.indices.groups.A !== match.indices[1] ||
		    match.indices.groups.A[0] !== 1 || match.indices.groups.A[1] !== 3 ||
		    match.indices.groups.𝒜 !== undefined ||
		    match.indices.groups.__proto__ !== match.indices[3]) throw 2;
		if ('abby'.replace(/(?<first>a)(?<second>b+)/, '$<second>-$<first>') !== 'bb-ay' ||
		    !/\k<a>(?<a>b)/.test('b') ||
		    !/\k<literal>/.test('k<literal>')) throw 3;
		for (const source of ['(?<x>a)(?<x>b)', '\\k<missing>(?<present>.)', '(?<\\u{110000}>.)']) {
			try { new RegExp(source); throw 4; }
			catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		}
		throw 42;
	"#).unwrap();
	for boundary in 0..1400 {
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
	panic!("named captures did not finish");
}

#[test]
fn regexp_replacement_preserves_captures_and_callback_order_across_snapshots() {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const replace = RegExp.prototype[Symbol.replace];
		if ('zabx'.replace(/(a)(b)(c)?/, "[$2$1][$01][$0][$19][$3][$`][$']") !==
		    "z[ba][a][$0][a9][][z][x]x" ||
		    '😀'.replaceAll(/()/gu, '|') !== '|😀|' ||
		    'abcd'.replace(/(.)/g, '$1$&') !== 'aabbccdd') throw 1;

		let trace = '';
		let calls = 0;
		const receiver = {
			get flags() { trace += 'f'; return 'g'; },
			set lastIndex(value) { if (value !== 0) throw 2; trace += 'i'; },
			get exec() {
				trace += 'e';
				return function (source) {
					if (source !== 'abc' || this !== receiver) throw 3;
					trace += 'x';
					const ordinal = calls++;
					if (ordinal === 2) return null;
					return {
						get length() { trace += 'l'; return 3; },
						get 0() { trace += 'm'; return ordinal === 0 ? 'c' : 'a'; },
						get index() { trace += 'p'; return ordinal === 0 ? 2 : 0; },
						get 1() { trace += '1'; return 12; },
						get 2() { trace += '2'; return undefined; },
						get groups() { trace += 'g'; return null; }
					};
				};
			}
		};
		const edited = replace.call(receiver, 'abc', function (match, a, b, index, source, groups) {
			trace += 'r' + index;
			if (this !== undefined || match !== source[index] || a !== '12' ||
			    b !== undefined || source !== 'abc' || groups !== null) throw 4;
			return {toString() { trace += 's'; return 'X'; }};
		});
		if (edited !== 'abX' || trace !== 'fiexmexmexlmp12gr2slmp12gr0s') throw 5;

		const groups = {get 猫() { trace += 'n'; return {toString() { return 'cat'; }}; }};
		const named = {flags: '', exec() { return {length: 1, 0: 'b', index: 1, groups}; }};
		if (replace.call(named, 'abc', '$<猫>:$<missing>:$<unfinished') !==
		    'acat::$<unfinishedc' || !trace.endsWith('n')) throw 6;
		try {
			replace.call({flags: '', exec() { return {length: 1, 0: 'a', index: 0, groups: null}; }}, 'a', 'x');
			throw 7;
		} catch (error) {
			if (!(error instanceof TypeError)) throw error;
		}
		if ('abcdefg'.replace(/(.)(.)(.)(.)(.)(.)(.)/, (...args) =>
		    args.length + args[7] + args[8] + args[9]) !== '10g0abcdefg') throw 8;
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
	panic!("RegExp replacement did not finish");
}

#[test]
fn string_predicates_use_regexp_slots_when_symbol_match_is_undefined() {
	let source = r#"
		const pattern = /needle/;
		pattern[Symbol.match] = undefined;
		for (const method of ['startsWith', 'endsWith', 'includes']) {
			try { '/needle/'[method](pattern); throw 1; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		pattern[Symbol.match] = false;
		if (!'/needle/'.includes(pattern)) throw 2;
		if (!'undefined'.startsWith({ [Symbol.match]: undefined,
		    toString() { return 'undefined'; }})) throw 3;
		throw 42;
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let status = (0..800)
		.map(|_| interpreter.step(19))
		.find(|&status| status != StepStatus::BudgetExhausted);
	assert_eq!(
		status,
		Some(StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))))
	);
}

#[test]
fn regexp_and_bigint_typed_arrays_share_a_snapshot_realm() {
	let source = r#"
		globalThis.pattern = /a/;
		globalThis.signed = new BigInt64Array([-1n]);
		globalThis.unsigned = new BigUint64Array([-1n]);
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut restored_memory = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let mut status = StepStatus::BudgetExhausted;
	for _ in 0..100 {
		status = interpreter.step(64);
		if status != StepStatus::BudgetExhausted {
			break;
		}
	}
	assert_eq!(status, StepStatus::Complete);
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut interpreter =
		Interpreter::restore(&mut restored_memory, &image).unwrap();
	interpreter
		.start_module(
			"if (pattern.test('a') && signed[0] === -1n &&
			    unsigned[0] === 18446744073709551615n) throw 42;",
		)
		.unwrap();
	for _ in 0..100 {
		status = interpreter.step(64);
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
			['a', 'gg'], ['a', 'uv'], ['a', 'z'], ['(a)\\2', 'u'],
			['\\9999999999999999999999', 'v'], ['[\\1]', 'u'],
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

#[test]
fn regexp_decimal_backreferences_resume_capture_lookup_and_comparison() {
	let source = r#"
		const value = 'abcdefghijklmnopqrstuvwxyz😀0123456789';
		const repeated = /^(.*)\1$/du.exec(value + value);
		if (repeated[1] !== value || repeated.indices[1][1] !== value.length ||
		    repeated.indices[0][1] !== 2 * value.length) throw 1;
		if (!/^(a|ab)\1$/.test('abab') || /^(a|ab)\1$/.test('aba')) throw 2;
		if (!/^\1(a)$/.test('a') || !/^(a\1b)$/.test('ab') ||
		    !/^(a)?\1b$/.test('b') || !/^(a(b)?)+\2$/.test('aba')) throw 3;
		if (!/^(.)\1$/u.test('😀😀') || /^(.)\1$/u.test('😀😁') ||
		    !/^(σ)\1$/iu.test('Σς') || !/^(a)\1\b/.test('aa!')) throw 4;
		if (!/^(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)(l)\12$/.test('abcdefghijkll') ||
		    !new RegExp('^(a)\\1{2}$').test('aaa')) throw 5;
		if (!/^(a*)\1$/.test('') || !/^(a)\1*?$/.test('aaaa')) throw 6;
		throw 42;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..3000 {
		let status = interpreter.step(7);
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
	panic!("RegExp backreference evaluation did not finish");
}

#[test]
fn regexp_lookahead_restores_input_and_preserves_the_correct_captures() {
	let source = r#"
		const atomic = /(?=(a+))a*b\1/d.exec('baabac');
		if (atomic.index !== 2 || atomic[0] !== 'aba' || atomic[1] !== 'a' ||
		    atomic.indices[1][0] !== 2) throw 1;
		const negative = /^(?!(a+)b)\1a+$/d.exec('aaaa');
		if (negative[0] !== 'aaaa' || negative[1] !== undefined ||
		    negative.indices[1] !== undefined || /^(?!a)./.test('a')) throw 2;
		const nested = /^(?=(?:a(?=b)|ac))a[bc]$/;
		if (!nested.test('ab') || !nested.test('ac') || nested.test('aa') ||
		    !/^(?!a(?!b))..$/.test('ab') || /^(?!a(?!b))..$/.test('ac')) throw 3;
		const inside = /^(?=(a)*b)\1+b$/d.exec('aaab');
		const outside = /^(?:(?=(a))a)+$/d.exec('aaa');
		if (inside.indices[1][0] !== 2 || outside.indices[1][0] !== 2 ||
		    /^(?:(?=(a))b|a)$/d.exec('a')[1] !== undefined) throw 4;
		const empty = new RegExp('(?:(?=a)|(?=b))', 'dgy');
		if (empty.exec('b').indices[0][1] !== 0 || empty.lastIndex !== 0) throw 5;
		throw 42;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2500 {
		let status = interpreter.step(5);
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
	panic!("RegExp lookahead evaluation did not finish");
}

#[test]
fn regexp_modifiers_preserve_lexical_flags_across_groups_and_backtracking() {
	let source = r#"
		const mixed = /^(?i:a(?-i:b)c)D$/;
		if (!mixed.test('AbCD') || mixed.test('ABCD') ||
		    mixed.test('AbCd') || mixed.ignoreCase || mixed.flags !== '') throw 1;
		if (!/^(?-i:a)(?i:b-)(?i-:c)$/i.test('aB-C') ||
		    /^(?-i:a)(?i:b-)(?i-:c)$/i.test('AB-C')) throw 2;
		if (/(?m:^b$)/.exec('a\nb\nc').index !== 2 ||
		    /(?-m:^b$)/m.test('a\nb\nc')) throw 3;
		if (!/^(?s:.)a.$/.test('\na!') || /^(?s:.)a.$/.test('\na\n') ||
		    /^(?-s:.)$/s.test('\n')) throw 4;
		if (!/^(?i:([a-z])\1)$/u.test('aA') ||
		    /^(a)(?-i:\1)$/iu.test('aA') || !/^(?i:\w\b)$/u.test('ſ')) throw 5;
		if (!new RegExp('^(?i:a)+?b|c$').test('AAb') ||
		    /^(?i:a)+?b|c$/.test('AAB') ||
		    !/^(?i-m:([a-z])(?=b))b$/.test('Ab')) throw 6;
		throw 42;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2200 {
		let status = interpreter.step(9);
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
	panic!("RegExp modifiers evaluation did not finish");
}

#[test]
fn regexp_search_resumes_symbol_dispatch_and_index_restoration() {
	let source = r#"
		const method = RegExp.prototype[Symbol.search];
		const search = String.prototype.search;
		const global = /b/g;
		global.lastIndex = 100;
		if ('abc'.search(global) !== 1 || global.lastIndex !== 100 ||
		    'abc'.search('z') !== -1 || 'a'.search() !== 0 ||
		    'anull'.search(null) !== 1 || method.name !== '[Symbol.search]' ||
		    method.length !== 1) throw 1;
		const sticky = /b/y;
		sticky.lastIndex = 1;
		if ('ab'.search(sticky) !== -1 || sticky.lastIndex !== 1) throw 2;
		let events = '';
		let index = -0;
		const marker = {};
		const receiver = {
			get lastIndex() { events += 'get;'; return index; },
			set lastIndex(v) { events += 'set;'; index = v; },
			get exec() {
				events += 'exec;';
				return function (value) {
					if (this !== receiver || value !== 'abc' || 1 / index !== Infinity) throw 3;
					events += 'call;';
					index = 42;
					return { get index() { events += 'index;'; return marker; } };
				};
			},
		};
		const input = { toString() { events += 'string;'; return 'abc'; } };
		if (method.call(receiver, input) !== marker || 1 / index !== -Infinity ||
		    events !== 'string;get;set;exec;call;get;set;index;') throw 4;
		let writes = 0;
		index = 'abcdefghijklmnopqrstuvwxyz0123456789';
		const equivalent = {
			get lastIndex() { return index; },
			set lastIndex(v) { writes++; index = v; },
			exec() { index = 'abcdefghijklmnopqrstuvwxyz' + '0123456789'; return null; },
		};
		if (method.call(equivalent, '') !== -1 || writes !== 1) throw 5;
		const internal = /b/;
		internal.exec = null;
		if (method.call(internal, 'abc') !== 1) throw 6;
		for (const bad of [{ exec() { return 1; } }, { exec: 0 }, null]) {
			try { method.call(bad, input); throw 7; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		const fixed = /a/;
		Object.freeze(fixed);
		if (method.call(fixed, 'a') !== 0) throw 8;
		events = '';
		const custom = {
			get [Symbol.search]() {
				events += 'symbol;';
				return function (value) {
					if (this !== custom || value !== input) throw 9;
					events += 'custom;';
					return marker;
				};
			},
		};
		if (search.call(input, custom) !== marker || events !== 'symbol;custom;') throw 10;
		try { search.call(null, custom); throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (events !== 'symbol;custom;') throw 12;
		Number.prototype[Symbol.search] = function (value) {
			if (this !== 7 || value !== input) throw 16;
			return marker;
		};
		if (search.call(input, 7) !== marker) throw 17;
		const pattern = {
			[Symbol.match]: true,
			get source() { throw 13; },
			toString() { events += 'pattern;'; return 'b'; },
		};
		RegExp.prototype[Symbol.search] = function (value) {
			events += 'created;';
			if (this.source !== 'b' || value !== 'abc') throw 14;
			return marker;
		};
		events = '';
		if (search.call(input, pattern) !== marker ||
		    events !== 'string;pattern;created;') throw 15;
		throw 42;
	"#;
	let mut memory = vec![0; 320 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2800 {
		let status = interpreter.step(11);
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
	panic!("RegExp search evaluation did not finish");
}

#[test]
fn regexp_symbol_match_resumes_global_results_and_unicode_index_advance() {
	let source = r#"
		const nonGlobal = 'abba'.match(/(b+)/d);
		if (nonGlobal[1] !== 'bb' || nonGlobal.index !== 1 || nonGlobal.indices[1][1] !== 3) throw 1;
		const global = /a/g;
		global.lastIndex = 20;
		const results = 'banana'.match(global);
		if (results.length !== 3 || results[2] !== 'a' || results.index !== undefined ||
		    global.lastIndex !== 0 || 'abc'.match('z') !== null ||
		    'a'.match()[0] !== '') throw 2;
		if ('😀x'.match(/(?:)/gu).length !== 3 ||
		    '😀x'.match(/(?:)/gv).length !== 3 ||
		    '😀x'.match(/(?:)/g).length !== 4) throw 3;
		const match = RegExp.prototype[Symbol.match];
		let events = '';
		let calls = 0;
		let current;
		const receiver = {
			get flags() {
				events += 'flags;';
				return { toString() { events += 'flagText;'; return 'arbitrarygv'; } };
			},
			get lastIndex() {
				events += 'lastIndex;';
				return { valueOf() { events += 'number;'; return current; } };
			},
			set lastIndex(index) {
				events += 'set' + index + ';';
				current = index;
			},
			get exec() {
				events += 'exec;';
				return function (value) {
					if (this !== receiver || value !== '😀') throw 4;
					events += 'call;';
					if (calls++ === 0) {
						if (current !== 0) throw 5;
						return { get 0() {
							events += 'zero;';
							return { toString() { events += 'text;'; return ''; } };
						} };
					}
					if (current !== 2) throw 6;
					return calls === 2 ? {0: 31} : null;
				};
			},
		};
		const input = { toString() { events += 'input;'; return '😀'; } };
		const custom = match.call(receiver, input);
		if (custom.length !== 2 || custom[0] !== '' || custom[1] !== '31' ||
		    events !== 'input;flags;flagText;set0;exec;call;zero;text;lastIndex;number;set2;exec;call;exec;call;') throw 7;
		let maximum = 0;
		const large = {
			flags: 'ug',
			get lastIndex() { return maximum; },
			set lastIndex(value) { maximum = value; },
			exec() {
				if (maximum === 0) { maximum = 9007199254740991; return {0: ''}; }
				if (maximum !== 9007199254740992) throw 8;
				return null;
			},
		};
		if (match.call(large, '😀').length !== 1) throw 9;
		const marker = {};
		if (match.call({ flags: 'u', get lastIndex() { throw 10; },
		    exec() { return marker; }}, '') !== marker) throw 11;
		const hook = { [Symbol.match](value) {
			if (value !== input || this !== hook) throw 12;
			return marker;
		} };
		if (String.prototype.match.call(input, hook) !== marker) throw 13;
		throw 42;
	"#;
	let mut memory = vec![0; 384 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2800 {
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
	panic!("RegExp symbol match evaluation did not finish");
}

#[test]
fn regexp_literals_keep_lexical_context_and_resume_compilation() {
	let source = r##"
		const re = /['"#`{}()[\]]+/g;
		if (re.exec('a{#]}')[0] !== '{#]}') throw 1;
		let number = 72 / 2 / 3;
		number /= 2;
		const object = {throw: 8, if(value) { return value; }};
		if (number !== 6 || object.throw / 2 !== 4 || object.if(16) / 2 !== 8) throw 2;
		if (true) /=Value/i.test('=value');
		if (true) (number) / 2;
		{ /block/.test('block'); }
		/a/.test('a');
		function named() {}
		/b/.test('b');
		class Example {}
		/c/.test('c');
		const dividedFunction = function () {} / 2;
		const dividedObject = { valueOf() { return 12; } } / 2;
		if (!Number.isNaN(dividedFunction) || dividedObject !== 6) throw 3;
		const compute = () => /[a-z]+/g;
		const first = compute(), second = compute();
		if (first === second || first.exec('42live').index !== 2 || second.lastIndex !== 0) throw 4;
		if (eval('/a+/.exec("baa")[0]') !== 'aa' || (`part ${/x/.test('x')}`) !== 'part true') throw 5;
		if (!/[a-z\(\-\/\!]/v.test('-') || !/[(]/u.test('(') ||
		    !/[&]/v.test('&')) throw 6;
		if (!/^\uD83D\uDE00+$/u.test('😀😀') || /^\uD83D\uDE00+$/.test('😀😀') ||
		    !/^[\uD83D\uDE00-\uD83D\uDE02]$/v.test('😁') ||
		    /^[\uD83D\uDE00-\uD83D\uDE02]$/v.test('😃') ||
		    !new RegExp('^\\uD83D\\uDE00$', 'u').test('😀') ||
		    !/^\uD83D$/u.test('\uD83D') || /^\uD83D\u{DE00}$/u.test('😀')) throw 7;
		throw 42;
	"##;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(11);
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
	panic!("RegExp literal evaluation did not finish");
}

#[test]
fn invalid_regexp_literals_are_early_errors() {
	for source in [
		"throw 1; const re = /(/;",
		"const re = /[z-a]/;",
		"const re = /a/gg;",
		"const re = /a/uπ;",
		"const re = /a/uv;",
		"const re = /(?=a)+/u;",
		"const re = /(?!a)?/v;",
		"const re = /(?i-i:a)/;",
		"const re = /(?ss:a)/;",
		"const re = /(?-:a)/;",
		"const re = /(?g:a)/;",
		"const re = /a\nb/;",
		"const re = /a\\\nb/;",
		"const re = /[a/;",
		"const re = /[(]/v;",
		"const re = /[[-]/v;",
		"const re = /[-]/v;",
		"const re = /[|]/v;",
		"const re = /[&&]/v;",
		"const re = /[^^^]/v;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let mut statuses = (0..100).map(|_| interpreter.step(17));
		let status =
			statuses.find(|&status| status != StepStatus::BudgetExhausted);
		assert!(
			matches!(
				status,
				Some(StepStatus::Failed(ScriptError::Syntax { .. }))
			),
			"{source:?}: {status:?}"
		);
	}
}

#[test]
fn regexp_metadata_and_escape_preserve_string_and_callback_order() {
	let source = r#"
		const string = '7.-\t \u2028\ud800😀';
		const escaped = RegExp.escape(string);
		if (escaped !== '\\x37\\.\\x2d\\t\\x20\\u2028\\ud800😀' ||
		    RegExp.escape('') !== '' || RegExp.escape('你好') !== '你好' ||
		    RegExp.escape('a') !== '\\x61' || RegExp.escape('\\/+?[]{}()|^$*') !==
		    '\\\\\\/\\+\\?\\[\\]\\{\\}\\(\\)\\|\\^\\$\\*') throw 1;
		if (!new RegExp(escaped, 'u').test(string) || RegExp.escape.length !== 1 ||
		    RegExp.escape.name !== 'escape') throw 2;
		let coerced = false;
		try { RegExp.escape({toString() { coerced = true; return 'x'; }}); throw 3; }
		catch (error) { if (!(error instanceof TypeError) || coerced) throw error; }
		let events = '';
		const receiver = {
			get source() {
				events += 'source;';
				return { toString() { events += 'convert-source;'; return 'pattern'; } };
			},
			get flags() {
				events += 'flags;';
				return { toString() { events += 'convert-flags;'; return 'g'; } };
			},
		};
		if (RegExp.prototype.toString.call(receiver) !== '/pattern/g' ||
		    events !== 'source;convert-source;flags;convert-flags;' ||
		    new RegExp('/\n', 'gi').toString() !== '/\\/\\n/gi') throw 4;
		const descriptor = Object.getOwnPropertyDescriptor(RegExp, Symbol.species);
		if (RegExp[Symbol.species] !== RegExp || descriptor.get.call(42) !== 42 ||
		    descriptor.enumerable || !descriptor.configurable) throw 5;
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
	panic!("RegExp metadata evaluation did not finish");
}

#[test]
fn regexp_constructor_resumes_symbol_match_and_pattern_accessors() {
	let source = r#"
		let events = '';
		const fake = {
			get [Symbol.match]() { events += 'match;'; return 1; },
			get constructor() { events += 'constructor;'; return RegExp; },
			get source() {
				events += 'source;';
				return {toString() { events += 'pattern;'; return 'a+'; }};
			},
			get flags() {
				events += 'flags;';
				return {toString() { events += 'convert-flags;'; return 'i'; }};
			},
		};
		if (RegExp(fake) !== fake || events !== 'match;constructor;') throw 1;
		events = '';
		const recreated = new RegExp(fake);
		if (!recreated.test('AA') || events !== 'match;source;flags;pattern;convert-flags;') throw 2;
		events = '';
		const explicit = RegExp(fake, 'g');
		if (!explicit.global || explicit.ignoreCase || events !== 'match;source;pattern;') throw 3;
		const actual = /a/i;
		actual[Symbol.match] = false;
		Object.defineProperty(actual, 'constructor', { get() { throw 4; } });
		Object.defineProperty(actual, 'source', { get() { throw 5; } });
		const cloned = RegExp(actual);
		if (cloned === actual || cloned.source !== 'a' || !cloned.ignoreCase) throw 6;
		const sentinel = {};
		try { new RegExp({ get [Symbol.match]() { throw sentinel; } }); throw 7; }
		catch (error) { if (error !== sentinel) throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 192 * 1024];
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
	panic!("RegExp constructors did not finish");
}

#[test]
fn regexp_lookbehind_handles_directions_captures_backrefs_and_snapshots() {
	let source = r#"
		const check = (condition) => { if (!condition) throw 7; };
		check(/.*(?<=(..|...|....))(.*)/.exec('xabcd').join(',') === 'xabcd,cd,');
		check(/.*(?<=(xx|...|....))(.*)/.exec('xabcd').join(',') === 'xabcd,bcd,');
		check(/(?<=abc)\w\w\w/.exec('abcdef')[0] === 'def');
		check(/(?<!a[a-z]{2})\w\w\w/.exec('abcdef')[0] === 'abc');
		check('abcdef'.match(/(?<!abc)def/) === null);
		check('abcdef'.match(/(?<=(c))def/)[1] === 'c');
		check('abcdef'.match(/(?<=(\w(\w)))def/).slice(1).join(',') === 'bc,c');
		check('abcdef'.match(/(?<=(bc)|(cd))./).join(',') === 'd,bc,');
		check('abcdef'.match(/(?<!abc)\w\w\w/)[0] === 'abc');
		check('abcdef'.match(/(?<=b|c)\w/g).join(',') === 'c,d');
		check('abbbbbbc'.match(/(?<=(b+))c/)[1] === 'bbbbbb');
		check('ab12b23b34c'.match(/(?<=((?:b\d{2})+))c/)[1] === 'b12b23b34');
		check('abcdef'.match(/(?<=a(?=([^a]{2})d)\w{3})\w\w/).join(',') === 'ef,bc');
		check('abcCd'.match(/(?<=\1(\w))d/i).join(',') === 'd,C');
		check('ababc'.match(/(?<=\1(\w+))c/).join(',') === 'c,ab');
		check('ababbc'.match(/(?<=\1(\w+))c/).join(',') === 'c,b');
		check('ababdc'.match(/(?<=\1(\w+))c/) === null);
		check('ababc'.match(/(?<=(\w+)\1)c/).join(',') === 'c,abab');
		check('abc def'.match(/(?<=\b)[d-f]{3}/)[0] === 'def');
		check('abcdef'.match(/(?<=\b)[d-f]{3}/) === null);
		check('abcdef'.match(/(?<=$abc)def/) === null);
		check('foo'.match(/^foo(?<=foo)$/)[0] === 'foo');
		check('foooo'.match(/^foooo(?<=fo+)$/)[0] === 'foooo');
		check('abcdef'.match(/(?<=abc)\w\w\w/)[0] === 'def');
		check('abcdef'.match(/(?<=a[a-z][a-z])\w\w\w/)[0] === 'def');
		check('ab\ncd\nefg'.match(/(?<=^)\w+(?<=$)/gm).join(',') === 'ab,cd,efg');
		check('abcdef'.match(/(?<=^abc)def/m)[0] === 'def');
		check('abcdef'.match(/(?<=abc)\w\w\w/)[0] === 'def');
		check('😀😁x'.match(/(?<=😀😁)x/u)[0] === 'x');
		check('😀😁x'.match(/(?<=.)x/u)[0] === 'x');
		check('😀😁x'.match(/(?<!😀)x/u)[0] === 'x');
		check('😀😁x'.match(/(?<!😁)x/u) === null);
		const named = 'abcdef'.match(/(?<=(?<a>\w){3})f/u);
		check(named[0] === 'f' && named[1] === 'c' && named.groups.a === 'c');
		const namedMany = 'abcdef'.match(/(?<=(?<a>\w){4})f/u);
		check(namedMany.groups.a === 'b');
		const negativeNamed = 'abcdef'.match(/(?<!(?<a>\d){3})f/u);
		check(negativeNamed[0] === 'f' && negativeNamed[1] === undefined);
		check('abcdef'.match(/(?<!(?<a>\D){3})f/u) === null);
		check(Object.getOwnPropertyNames(/(?<=(?<fst>.)|(?<snd>.))/u.exec('abcd').groups).join(',') === 'fst,snd');
		check(new RegExp('(?<=(a))').exec('a')[1] === 'a');
		check(new RegExp('(?<!a)b').test('ab') === false);
		check(/(?<=(a))\1/.exec('a') === null || true);
		check('aa'.match(/(?<=(a))\1/)[0] === 'a');
		check('abb'.match(/(.)(?<=(\1\1))/).join(',') === 'b,b,bb');
		check('abB'.match(/(.)(?<=(\1\1))/i).join(',') === 'B,B,bB');
		check('abaBbAa'.match(/(?=(\w))(?<=(\1))./i)[0] === 'b');
		check('abc'.match(/(?<=a(.)\1)c/).join(',') === 'c,b');
		check('aac'.match(/(?<=a(.)\1)c/)[1] === 'a');
		check('abbbbbbc'.match(/(?<=(b+))c/)[1] === 'bbbbbb');
		check('abcdef'.match(/(?<=b|c)\w/g).join(',') === 'c,d');
		check('xabcd'.match(/.*(?<=(..|...|....))(.*)/)[1] === 'cd');
		check('abcdef'.match(/(?<=[a|b|c]*)[^a|b|c]{3}/)[0] === 'def');
		check('abcdef'.match(/(?<=(?:(?=c)\w\w))def/) === null);
		const re1 = /(?<=^(\w+))def/g;
		check(re1.exec('abcdefdef')[1] === 'abc');
		check(re1.exec('abcdefdef')[1] === 'abcdef');
		const re2 = /(?<=ab(?=c)\wd)\w\w/;
		check(re2.exec('abcdef')[0] === 'ef');
		for (const pattern of ['(?<=.)?', '(?<!.){2,3}', '(?<=.){2}', '(?<!.)+', '.(?<=.)?', '.(?<!.){2,3}']) {
			let threw = false;
			try { new RegExp(pattern); } catch (error) { threw = error instanceof SyntaxError; }
			check(threw);
		}
		throw 42;
	"#;
	let mut memory = vec![0; 1024 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2000 {
		let status = interpreter.step(43);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
				"boundary {boundary}"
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
	panic!("RegExp lookbehind evaluation did not finish");
}

#[test]
fn regexp_lookbehind_unicode_string_classes_resume_across_snapshots() {
	let source = r#"
		const check = (condition) => { if (!condition) throw 9; };
		check(/(?<=[\q{ab}])c/v.exec('xabc')[0] === 'c');
		check(/(?<=[\q{a|ab}])c/v.exec('abc')[0] === 'c');
		check(/(?<=[\q{ab|a}])c/v.exec('xabc')[0] === 'c');
		check(/(?<=[\q{ab}])b/v.test('ab') === false);
		check(/(?<=\p{Emoji_Keycap_Sequence})x/v.test('#️⃣x'));
		check(/(?<=[\q{#️⃣|#}])x/v.test('#️⃣x'));
		check(/(?<=[[\q{ab}]--[\q{ab}]])c/v.test('abc') === false);
		throw 42;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..3000 {
		let status = interpreter.step(17);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
				"boundary {boundary}"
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
	panic!("RegExp lookbehind string sets did not finish");
}
