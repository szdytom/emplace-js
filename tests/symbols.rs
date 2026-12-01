use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

const RESULT: StepStatus =
	StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));

fn assert_snapshot_result(source: &str, budget: u64) {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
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
	panic!("symbol evaluation did not finish");
}

#[test]
fn symbols_have_unique_identity_descriptions_and_strict_conversions() {
	let source = r#"
		const left = Symbol('name');
		const right = Symbol('name');
		if (typeof left !== 'symbol' || left === right || !Object.is(left, left) || !left) throw 1;
		if (left.description !== 'name' || Symbol().description !== undefined || Symbol(undefined).description !== undefined) throw 2;
		if (String(left) !== 'Symbol(name)' || Symbol().toString() !== 'Symbol()' || left.valueOf() !== left) throw 3;
		const wrapper = Object(left);
		if (wrapper === left || !(wrapper == left) || !(wrapper instanceof Symbol) || left instanceof Symbol) throw 4;
		if (wrapper.description !== 'name' || Object.getPrototypeOf(left) !== Symbol.prototype || Object.getPrototypeOf(wrapper) !== Symbol.prototype) throw 5;
		if (Object.prototype.toString.call(wrapper) !== '[object Symbol]') throw 6;
		const description = Object.getOwnPropertyDescriptor(Symbol.prototype, 'description');
		if (!description.configurable || description.enumerable || description.set !== undefined || description.get.call(left) !== 'name') throw 7;
		try { new Symbol(); throw 8; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { Number(left); throw 9; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { String(wrapper); throw 10; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { Math.max(1, left); throw 11; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { left + ''; throw 12; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { [left].join(); throw 13; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (JSON.stringify({symbol: left}) !== '{}' || JSON.stringify([left]) !== '[null]' || JSON.stringify(wrapper) !== '{}') throw 14;
		throw 42;
	"#;
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(interpreter.step(20_000), RESULT);
}

#[test]
fn symbol_registry_retains_key_identity_and_string_copy_progress_across_snapshots()
 {
	let key = "λx".repeat(350);
	let source = format!(
		r#"
		const first = Symbol.for('{key}');
		const unregistered = Symbol('{key}');
		const second = Symbol.for({{ toString() {{ return '{key}'; }} }});
		if (first !== second || first === unregistered || Symbol.keyFor(unregistered) !== undefined) throw 1;
		if (Symbol.keyFor(first) !== first.description || Symbol.for() !== Symbol.for('undefined')) throw 2;
		if (String(first).length !== {length}) throw 3;
		throw 42;
	"#,
		length = key.chars().count() + 8
	);
	assert_snapshot_result(&source, 41);
}

#[test]
fn computed_symbol_keys_preserve_identity_attributes_and_receivers() {
	let source = r#"
		const key = Symbol('');
		const other = Symbol('');
		const parent = {
			[key]: 3,
			[other]: 4,
			'': 5
		};
		const child = Object.create(parent);
		if (child[key] !== 3 || child[other] !== 4 || child[''] !== 5 || !(key in child)) throw 1;
		if (!Reflect.has(child, other) || Object.hasOwn(child, key)) throw 2;
		child[Object(key)] = 6;
		if (child[key] !== 6 || parent[key] !== 3 || !child.propertyIsEnumerable(key)) throw 3;
		if (!delete child[key] || child[key] !== 3 || Object.hasOwn(child, key)) throw 4;
		let calls = 0;
		const access = Symbol();
		class Counter {
			get [access]() { return this.value; }
			set [access](value) { this.value = value; }
			static [key]() { return 15; }
		}
		const tally = new Counter();
		tally[access] = Counter[key]();
		if (tally[access] !== 15 || tally.value !== 15) throw 5;
		const array = [1];
		Object.defineProperty(array, { toString() { calls++; return key; } }, {
			value: 7, configurable: true
		});
		const desc = Object.getOwnPropertyDescriptor(array, key);
		if (array[key] !== 7 || calls !== 1 || desc.writable || desc.enumerable || !desc.configurable) throw 6;
		if (!Reflect.deleteProperty(array, key) || array[key] !== undefined || array.length !== 1) throw 7;
		Reflect.defineProperty(parent, key, { value: 8, configurable: false });
		if (Reflect.deleteProperty(parent, key) || parent[key] !== 8 || !Object.hasOwn(parent, other)) throw 8;
		try { delete parent[key]; throw 9; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		const names = Object.getOwnPropertyNames(parent);
		if (names.length !== 1 || names[0] !== '' || Object.values(parent)[0] !== 5 || Object.entries(parent).length !== 1) throw 10;
		if (Object.keys(parent).length !== 1 || JSON.stringify(parent) !== '{"":5}') throw 11;
		let count = 0;
		for (const name in child) {
			if (name !== '') throw 12;
			count++;
		}
		if (count !== 1) throw 13;
		throw 42;
	"#;
	assert_snapshot_result(source, 53);
}

#[test]
fn reflect_own_keys_groups_indices_names_and_symbols_in_order() {
	let source = r#"
		const first = Symbol('key');
		const second = Symbol('key');
		const inherited = Symbol('inherited');
		const input = Object.create({ [inherited]: 1 });
		input[first] = 2;
		input.b = 3;
		input[12] = 4;
		Object.defineProperty(input, second, { get() { throw 5; } });
		input[2] = 6;
		Object.defineProperty(input, 'a', { value: 7 });
		const initial = Object.getOwnPropertySymbols(input);
		if (initial.length !== 2 || initial[0] !== first || initial[1] !== second) throw 1;
		delete input[first];
		input[first] = 8;
		const keys = Reflect.ownKeys(input);
		if (keys.length !== 6 || keys[0] !== '2' || keys[1] !== '12'
			|| keys[2] !== 'b' || keys[3] !== 'a' || keys[4] !== second || keys[5] !== first) throw 2;
		const array = [0];
		array[first] = 9;
		const arrayKeys = Reflect.ownKeys(array);
		if (arrayKeys.length !== 3 || arrayKeys[0] !== '0' || arrayKeys[1] !== 'length' || arrayKeys[2] !== first) throw 3;
		if (Object.getOwnPropertySymbols('xy').length !== 0 || Object.getOwnPropertySymbols(first).length !== 0) throw 4;
		try { Reflect.ownKeys(first); throw 6; } catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { Object.getOwnPropertySymbols(null); throw 7; } catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw 42;
	"#;
	assert_snapshot_result(source, 19);
}

#[test]
fn well_known_symbols_are_stable_immutable_and_distinct_from_the_registry() {
	let source = r#"
		const names = [
			'asyncIterator', 'hasInstance', 'isConcatSpreadable', 'iterator',
			'match', 'matchAll', 'replace', 'search', 'species', 'split',
			'toPrimitive', 'toStringTag', 'unscopables'
		];
		const markers = {};
		for (const name of names) {
			const value = Symbol[name];
			const description = 'Symbol.' + name;
			if (typeof value !== 'symbol' || value.description !== description || Symbol.keyFor(value) !== undefined) throw 1;
			if (Symbol.for(description) === value || Symbol(description) === value || Object.hasOwn(markers, value)) throw 2;
			const desc = Object.getOwnPropertyDescriptor(Symbol, name);
			if (desc.value !== value || desc.writable || desc.enumerable || desc.configurable) throw 3;
			if (Reflect.deleteProperty(Symbol, name)) throw 4;
			markers[value] = name;
		}
		if (markers[Symbol.iterator] !== 'iterator' || markers[Symbol.toPrimitive] !== 'toPrimitive') throw 5;
		if (Reflect.ownKeys(Symbol).length !== 18 || Object.getOwnPropertySymbols(Symbol).length !== 0) throw 6;
		if (Object.keys(Symbol).length !== 0 || Object.getOwnPropertyNames(Symbol)[8] !== 'iterator') throw 7;
		try { Symbol.iterator = 1; throw 8; } catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { delete Symbol.iterator; throw 9; } catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw 42;
	"#;
	assert_snapshot_result(source, 59);
}

#[test]
fn exotic_primitive_conversion_preserves_hints_and_getter_side_effects() {
	let source = r#"
		const hook = Symbol.toPrimitive;
		const key = Symbol('key');
		let trace = '';
		const parent = {
			get [hook]() {
				trace += 'get;';
				return function (hint) {
					if (this !== value) throw 1;
					trace += hint + ';';
					return hint === 'string' ? 'named' : 4;
				};
			},
			valueOf() { throw 2; },
			toString() { throw 3; }
		};
		const value = Object.create(parent);
		if (value + 1 !== 5 || value != 4 || value >= 5 || -value !== -4
			|| Math.max(value, 2) !== 4 || String(value) !== 'named') throw 4;
		if (trace !== 'get;default;get;default;get;number;get;number;get;number;get;string;') throw 5;
		const bySymbol = { [hook](hint) { if (hint !== 'string') throw 6; return key; } };
		const object = { [bySymbol]: 7 };
		if (object[bySymbol] !== 7 || !Object.hasOwn(object, bySymbol)) throw 8;
		const boxed = Object(3);
		boxed[hook] = (hint) => hint === 'number' ? 9 : 'scalar';
		if (Number(boxed) !== 9 || String(boxed) !== 'scalar') throw 9;
		const fallback = { [hook]: null, valueOf() { return 10; } };
		if (fallback + 1 !== 11 || +{ get [hook]() { return undefined; }, valueOf() { return 12; } } !== 12) throw 10;
		try { +{ [hook]: 0, valueOf() { throw 11; } }; throw 12; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { +{ [hook]() { return {}; }, valueOf() { throw 13; } }; throw 14; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { +{ get [hook]() { throw key; } }; throw 15; }
		catch (e) { if (e !== key) throw e; }
		const proto = Symbol.prototype;
		const descriptor = Object.getOwnPropertyDescriptor(proto, hook);
		if (descriptor.value.call(Object(key), 'number') !== key
			|| descriptor.value.call(key) !== key
			|| descriptor.value.name !== '[Symbol.toPrimitive]'
			|| descriptor.value.length !== 1
			|| descriptor.writable || descriptor.enumerable || !descriptor.configurable) throw 16;
		if (proto[Symbol.toStringTag] !== 'Symbol') throw 17;
		throw 42;
	"#;
	assert_snapshot_result(source, 43);
}

#[test]
fn object_to_string_reads_custom_tags_once_and_streams_the_text() {
	let tag = "λ🎮".repeat(145);
	let source = format!(
		r#"
		const tag = Symbol.toStringTag;
		const stringify = Object.prototype.toString;
		let reads = 0;
		const receiver = Object.create({{
			get [tag]() {{
				if (this !== receiver) throw 1;
				reads++;
				return '{tag}';
			}}
		}});
		if (stringify.call(receiver) !== '[object {tag}]' || reads !== 1) throw 2;
		const array = [];
		array[tag] = '';
		if (stringify.call(array) !== '[object ]') throw 3;
		array[tag] = {{toString() {{ throw 4; }}}};
		if (stringify.call(array) !== '[object Array]') throw 5;
		const fn = function() {{}};
		fn[tag] = 'Callable';
		if (stringify.call(fn) !== '[object Callable]') throw 6;
		try {{ stringify.call({{ get [tag]() {{ throw 7; }} }}); throw 0; }}
		catch (error) {{ if (error !== 7) throw error; }}
		Object.defineProperty(Symbol.prototype, tag, {{
			configurable: true,
			get() {{ return typeof this; }}
		}});
		if (stringify.call(Symbol()) !== '[object object]') throw 8;
		delete Symbol.prototype[tag];
		if (stringify.call(Symbol()) !== '[object Object]') throw 9;
		if (stringify.call(null) !== '[object Null]' || stringify.call(undefined) !== '[object Undefined]') throw 10;
		throw 42;
	"#
	);
	assert_snapshot_result(&source, 49);
}
