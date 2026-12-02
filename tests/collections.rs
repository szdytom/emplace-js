use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

#[test]
fn weak_collections_resume_identity_lookups_and_constructor_iteration() {
	check_snapshots_with_capacity(
		r#"
		class Derived extends WeakMap {}
		const a = Symbol('a');
		const b = Symbol('a');
		const keys = [a, b, Symbol.iterator, {}, () => {}];
		for (let n = 0; n < 8; n++) keys.push({});
		const map = new Derived(keys.map((key, n) => [key, n]));
		const set = new WeakSet(keys);
		if (Object.getPrototypeOf(map) !== Derived.prototype ||
		    Object.prototype.toString.call(map) !== '[object WeakMap]' ||
		    Object.prototype.toString.call(set) !== '[object WeakSet]' ||
		    map.size !== undefined || set[Symbol.iterator] !== undefined) throw 1;
		for (let n = 0; n < keys.length; n++) {
			if (map.get(keys[n]) !== n || !set.has(keys[n])) throw 2;
		}
		for (let n = 0; n < keys.length; n += 2) {
			if (!map.delete(keys[n]) || !set.delete(keys[n]) || map.has(keys[n]) || set.has(keys[n])) throw 3;
			map.set(keys[n], 42);
		}
		const registered = Symbol.for('a');
		if (map.get(registered) !== undefined || map.has(registered) || set.delete(registered)) throw 4;
		try { set.add(registered); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { WeakSet.prototype.has.call(map, a); throw 6; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		delete WeakMap.prototype.constructor;
		if (Object.hasOwn(WeakMap.prototype, 'constructor')) throw 7;
		throw map.get(a);
		"#,
		512 * 1024,
	);
}

#[test]
fn map_and_set_lookup_and_clear_resume_across_snapshots() {
	let source = r#"
		const map = new Map();
		const set = new Set(null);
		const object = {};
		const equalLookingObject = {};
		const symbol = Symbol('key');
		const another = Symbol('key');
		const prefix = 'ωα'.repeat(38);
		map.set(NaN, 1).set(-0, 2).set(object, 3).set(symbol, 4).set(prefix + '😀', 5);
		map.set(0, 8);
		if (map.size !== 5 || map.get(NaN) !== 1 || map.get(-0) !== 8 ||
		    map.get(object) !== 3 || map.get(equalLookingObject) !== undefined ||
		    map.get(another) !== undefined || map.get(prefix.concat('😀')) !== 5) throw 1;
		if (!map.has(NaN) || map.delete(another) || !map.delete(symbol) ||
		    map.delete(symbol) || map.size !== 4) throw 2;
		map.set();
		if (!map.has(undefined) || map.get(undefined) !== undefined) throw 3;
		if (map.clear() !== undefined || map.size !== 0 || map.has(NaN)) throw 4;
		map.set('new', 42);
		if (map.get('new') !== 42 || map.size !== 1) throw 5;

		set.add(-0).add(0).add(NaN).add(NaN).add(object).add(symbol);
		if (set.size !== 4 || !set.has(0) || !set.has(NaN) || set.has(equalLookingObject) ||
		    set.has(another) || !set.delete(object) || set.delete(object)) throw 6;
		for (let i = 0; i < 15; i++) set.add(i);
		if (set.size !== 17 || set.clear() !== undefined || set.size !== 0) throw 7;
		if (set.add(undefined) !== set || !set.has(undefined) || set.size !== 1) throw 8;

		if (Map.name !== 'Map' || Set.name !== 'Set' || Map.length !== 0 ||
		    Map[Symbol.species] !== Map || Set[Symbol.species] !== Set ||
		    Object.prototype.toString.call(map) !== '[object Map]' ||
		    Object.prototype.toString.call(set) !== '[object Set]' ||
		    Object.getPrototypeOf(map) !== Map.prototype || ArrayBuffer.isView(set)) throw 9;
		const size = Object.getOwnPropertyDescriptor(Map.prototype, 'size');
		if (size.enumerable || !size.configurable || size.set !== undefined ||
		    size.get.name !== 'get size' || size.get.call(map) !== map.size) throw 10;
		try { Map(); throw 11; } catch (e) { if (e.constructor !== TypeError) throw e; }
		try { Map.prototype.has.call(set, NaN); throw 12; } catch (e) { if (e.constructor !== TypeError) throw e; }
		try { Set.prototype.has.call(Object.create(Set.prototype), 0); throw 13; }
		catch (e) { if (e.constructor !== TypeError) throw e; }

		class Derived extends Map {}
		const derived = new Derived();
		if (!(derived instanceof Derived) || !(derived instanceof Map) ||
		    derived.set('a', 42).get('a') !== 42) throw 14;
		throw 42;
	"#;
	check_snapshots(source);
}

fn check_snapshots(source: &str) {
	check_snapshots_with_capacity(source, 256 * 1024);
}

fn check_snapshots_with_capacity(source: &str, capacity: usize) {
	let mut memory = vec![0; capacity];
	let mut destination = vec![0; capacity];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2400 {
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
	panic!("collections did not finish");
}

#[test]
fn collection_constructors_resume_iteration_and_close_on_insertion_errors() {
	let source = r#"
		let trace = '';
		class TraceMap extends Map {
			get set() {
				trace += 's';
				return function (key, value) {
					trace += 'a';
					return Map.prototype.set.call(this, key, value);
				};
			}
		}
		const pair = {
			get 0() { trace += 'k'; return 'key'; },
			get 1() { trace += 'v'; return 42; }
		};
		let delivered = false;
		const iterator = {
			get next() {
				trace += 'n';
				return function () {
					trace += 'x';
					if (delivered) return {done: true};
					delivered = true;
					return {done: false, value: pair};
				};
			},
			return() { throw 1; }
		};
		const iterable = {
			get [Symbol.iterator]() {
				trace += 'i';
				return () => iterator;
			}
		};
		const mapped = new TraceMap(iterable);
		if (trace !== 'sinxkvax' || mapped.size !== 1 || mapped.get('key') !== 42 ||
		    !(mapped instanceof TraceMap)) throw 2;
		const set = new Set('a😀a');
		if (set.size !== 2 || !set.has('a') || !set.has('😀') ||
		    new Map([[0, 1], [0, 2], [NaN, 3]]).size !== 2) throw 3;

		let closed = 0;
		function failing(value) {
			return {
				[Symbol.iterator]() { return this; },
				next() { return {value, done: false}; },
				return() { closed++; throw 4; }
			};
		}
		try { new Map(failing(1)); throw 5; }
		catch (e) { if (e.constructor !== TypeError || closed !== 1) throw e; }
		try { new Map(failing({get 0() { throw 6; }, get 1() { throw 7; }})); throw 8; }
		catch (e) { if (e !== 6 || closed !== 2) throw e; }
		class Refuse extends Set { add() { throw 9; } }
		try { new Refuse(failing(0)); throw 10; }
		catch (e) { if (e !== 9 || closed !== 3) throw e; }
		try { new Map({[Symbol.iterator]() { return {next() { throw 11; }, return() { closed++; }}; }}); throw 12; }
		catch (e) { if (e !== 11 || closed !== 3) throw e; }
		class BadAdder extends Set { get add() { return undefined; } }
		try { new BadAdder({get [Symbol.iterator]() { throw 13; }}); throw 14; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw 42;
	"#;
	check_snapshots(source);
}

#[test]
fn collection_iterators_observe_mutation_in_insertion_order() {
	let source = r#"
		const map = new Map([[-0, 'a'], [2, 'b'], [3, 'c']]);
		const entries = map.entries();
		const first = entries.next();
		if (first.done || 1 / first.value[0] !== Infinity || first.value[1] !== 'a') throw 1;
		map.delete(2);
		map.set(3, 'updated');
		map.set(2, 'reinserted');
		const next = entries.next().value;
		const reinserted = entries.next().value;
		if (next[0] !== 3 || next[1] !== 'updated' || reinserted[0] !== 2 ||
		    reinserted[1] !== 'reinserted') throw 2;
		map.clear();
		map.set(7, 'fresh');
		if (entries.next().value[0] !== 7) throw 3;
		const end = entries.next();
		map.set(8, 'later');
		if (!end.done || end.value !== undefined || !entries.next().done ||
		    map.keys().next().value !== 7 || map.values().next().value !== 'fresh' ||
		    new Map(map).size !== 2) throw 4;
		if (Map.prototype.entries !== Map.prototype[Symbol.iterator] ||
		    entries[Symbol.iterator]() !== entries ||
		    Object.getPrototypeOf(map.keys()) !== Object.getPrototypeOf(entries) ||
		    Object.prototype.toString.call(entries) !== '[object Map Iterator]') throw 5;

		const set = new Set([1, 2, 3]);
		const values = set.values();
		if (values.next().value !== 1 || set.keys !== set.values ||
		    set[Symbol.iterator] !== set.values) throw 6;
		set.delete(2);
		set.add(2);
		if (values.next().value !== 3 || values.next().value !== 2 || !values.next().done) throw 7;
		const pair = set.entries().next().value;
		if (pair[0] !== 1 || pair[1] !== 1 || new Set(set).size !== 3 ||
		    Object.prototype.toString.call(values) !== '[object Set Iterator]' ||
		    Object.getPrototypeOf(Object.getPrototypeOf(values)) !==
		    Object.getPrototypeOf(Object.getPrototypeOf(entries))) throw 8;
		try { entries.next.call(values); throw 9; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		let total = 0;
		for (const value of set) total += value;
		throw total + 36;
	"#;
	check_snapshots(source);
}

#[test]
fn collection_for_each_resumes_callbacks_with_live_mutations() {
	let source = r#"
		const map = new Map([['a', 20], ['b', 100], ['c', 2]]);
		const context = {};
		let keys = '';
		let total = 0;
		const returned = map.forEach(function (value, key, source) {
			if (this !== context || source !== map) throw 1;
			keys += key;
			total += value;
			if (key === 'a') {
				source.delete('b');
				source.set('d', 100);
			}
			if (key === 'c') {
				source.clear();
				source.set('e', 20);
			}
			return 99;
		}, context);
		if (returned !== undefined || keys !== 'ace' || total !== 42 || map.size !== 1) throw 2;

		const set = new Set([1, 2]);
		let visits = '';
		try {
			set.forEach(function (value, key, source) {
				if (this !== undefined || source !== set || key !== value) throw 3;
				visits += value;
				if (value === 1) source.add(3);
				if (value === 3) throw 4;
			});
			throw 5;
		} catch (e) { if (e !== 4 || visits !== '123') throw e; }
		try { new Set().forEach(1); throw 6; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { Map.prototype.forEach.call(set, () => {}); throw 7; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw total;
	"#;
	check_snapshots(source);
}

#[test]
fn grouping_resumes_callbacks_key_conversion_and_iterator_cleanup() {
	check_snapshots(
		r#"
		const symbol = Symbol('group');
		const object = {};
		const map = Map.groupBy.call(null, [7, 2, 5, 10, 19], function (value, index) {
			if (this !== undefined || arguments.length !== 2) throw 1;
			return [NaN, -0, NaN, 0, object][index];
		});
		const keys = [...map.keys()];
		if (Object.getPrototypeOf(map) !== Map.prototype || map.size !== 3 ||
		    map.get(NaN).join(',') !== '7,5' || map.get(0).join(',') !== '2,10' ||
		    map.get(object)[0] !== 19 || !Object.is(keys[1], +0)) throw 2;
		let trace = '';
		const grouped = Object.groupBy('abcde', (char, index) => ({
			[Symbol.toPrimitive](hint) {
				if (hint !== 'string') throw 3;
				trace += char;
				return [symbol, '__proto__', symbol, 12, '__' + 'proto__'][index];
			}
		}));
		if (trace !== 'abcde' || Object.getPrototypeOf(grouped) !== null ||
		    grouped[symbol].join(',') !== 'a,c' || grouped.__proto__.join(',') !== 'b,e' ||
		    grouped[12][0] !== 'd' || Object.keys(grouped).join(',') !== '12,__proto__') throw 4;

		function* source() {
			try { yield 1; yield 2; }
			finally { trace += 'close;'; }
		}
		const error = {};
		try { Map.groupBy(source(), () => { throw error; }); throw 5; }
		catch (caught) { if (caught !== error) throw caught; }
		try { Object.groupBy(source(), () => ({ toString() { throw error; } })); throw 6; }
		catch (caught) { if (caught !== error) throw caught; }
		if (trace !== 'abcdeclose;close;') throw 7;
		const input = { get [Symbol.iterator]() { throw 8; } };
		try { Map.groupBy(input, null); throw 9; }
		catch (caught) { if (!(caught instanceof TypeError)) throw caught; }
		throw 42;
	"#,
	);
}

#[test]
fn set_predicates_suspend_during_set_like_reads_and_cleanup() {
	check_snapshots(
		r#"
		const left = new Set([1, 2]);
		let trace = '';
		let own = {
			get size() { trace += 'size;'; return { valueOf() { trace += 'convert;'; return 2.5; } }; },
			get has() {
				trace += 'has;';
				return function (key) {
					if (this !== own) throw 1;
					trace += key + ';';
					if (key === 1) { left.delete(2); left.add(3); }
					return true;
				};
			},
			get keys() { trace += 'keys;'; return () => { throw 2; }; }
		};
		if (!left.isSubsetOf(own) || trace !== 'size;convert;has;keys;1;3;') throw 3;
		trace = '';
		const external = {
			get size() { trace += 'size;'; return 0; },
			get has() { trace += 'has;'; return () => { throw 4; }; },
			get keys() {
				trace += 'keys;';
				return function () {
					if (this !== external) throw 5;
					trace += 'call;';
					return {
						next() { trace += 'next;'; return { value: 3, done: false }; },
						return() { trace += 'return;'; return {}; }
					};
				};
			}
		};
		if (left.isDisjointFrom(external) || trace !== 'size;has;keys;call;next;return;') throw 6;
		trace = '';
		if (left.isSubsetOf(external) || trace !== 'size;has;keys;') throw 7;
		if (!left.isSupersetOf(new Set([3])) || left.isSupersetOf(new Set([42])) ||
		    !left.isDisjointFrom(new Map([[2, 9]])) || left.isDisjointFrom(new Set([3]))) throw 8;
		const error = {};
		const missing = { size: 1, has() {}, keys() {
			return { next() { return { value: 42 }; }, get return() { throw error; } };
		} };
		try { left.isSupersetOf(missing); throw 9; }
		catch (caught) { if (caught !== error) throw caught; }
		try { left.isSubsetOf({ size: -1 }); throw 10; }
		catch (caught) { if (!(caught instanceof RangeError)) throw caught; }
		try { left.isSubsetOf({ size: NaN }); throw 11; }
		catch (caught) { if (!(caught instanceof TypeError)) throw caught; }
		if (!new Set().isSubsetOf({ size: -0.5, has() {}, keys() {} })) throw 12;
		throw 42;
	"#,
	);
}

#[test]
fn set_results_keep_order_and_snapshot_the_source_at_the_required_point() {
	check_snapshots(
		r#"
		class Derived extends Set {
			static get [Symbol.species]() { throw 1; }
		}
		const set = new Derived([1, 2]);
		let n = 0;
		const addition = { size: Infinity, has() { throw 2; }, keys() {
			set.add(3);
			return {
				get next() {
					set.add(4);
					return function () {
						set.add(5);
						return { value: [3, 6, 6][n], done: n++ === 3 };
					};
				},
				return() { throw 3; }
			};
		} };
		const union = set.union(addition);
		if ([...union].join(',') !== '1,2,3,4,6' ||
		    [...set].join(',') !== '1,2,3,4,5' || Object.getPrototypeOf(union) !== Set.prototype) throw 4;
		const removed = set.difference({ size: 0, has() { throw 5; }, *keys() {
			set.clear(); set.add(10);
			yield 2; yield 4; yield 10;
		} });
		if ([...removed].join(',') !== '1,3,5' || [...set].join(',') !== '10') throw 6;
		const remaining = new Set([1, 2, 3]);
		let visits = '';
		const filtered = remaining.difference({ size: 3, has(value) {
			visits += value;
			remaining.clear();
			return value === 2;
		}, keys() { throw 7; } });
		if (visits !== '123' || [...filtered].join(',') !== '1,3' || remaining.size !== 0) throw 8;
		throw 42;
	"#,
	);
}

#[test]
fn set_intersections_handle_mutations_duplicates_and_key_identity() {
	check_snapshots(
		r#"
		const set = new Set([1, 2, 3]);
		let visits = '';
		const live = set.intersection({ size: 9, has(value) {
			visits += value;
			if (visits === '1') { set.delete(2); set.delete(1); set.add(4); set.add(1); }
			return true;
		}, keys() { throw 1; } });
		if (visits !== '1341' || [...live].join(',') !== '1,3,4') throw 2;
		const source = new Set([NaN, 0, 5, 8]);
		const keys = { size: 1, has() { throw 3; }, *keys() {
			yield 8; yield -0; yield NaN; yield 8;
		} };
		const intersection = [...source.intersection(keys)];
		if (intersection.length !== 3 || intersection[0] !== 8 ||
		    !Object.is(intersection[1], +0) || !Number.isNaN(intersection[2])) throw 4;
		const different = source.symmetricDifference({ size: 0, has() { throw 5; }, *keys() {
			yield -0; yield 11; yield -0; yield NaN; yield 11;
		} });
		if ([...different].join(',') !== '5,8,11') throw 6;
		const changing = new Set([1, 2]);
		const result = changing.symmetricDifference({ size: 1, has() { throw 7; }, *keys() {
			changing.delete(1); changing.add(3);
			yield 1; yield 2; yield 3; yield 4;
		} });
		if ([...result].join(',') !== '1,4') throw 8;
		throw 42;
	"#,
	);
}

#[test]
fn entries_define_own_properties_after_ordered_reads_and_key_conversion() {
	check_snapshots(
		r#"
		let trace = '';
		const symbol = Symbol('entry');
		const key = { [Symbol.toPrimitive](hint) {
			if (hint !== 'string') throw 1;
			trace += 'key;';
			return 'inherited';
		} };
		Object.defineProperty(Object.prototype, 'inherited', {
			set() { throw 2; }, configurable: true
		});
		const pair = Object.create({
			get 0() { trace += '0;'; return key; },
			get 1() { trace += '1;'; return 1; }
		});
		const result = Object.fromEntries.call(null, [
			pair, [symbol, 19], ['__proto__', 'data'], ['inherited', 42], ['7', 'index']
		]);
		const descriptor = Object.getOwnPropertyDescriptor(result, 'inherited');
		if (trace !== '0;1;key;' || Object.getPrototypeOf(result) !== Object.prototype ||
		    result.__proto__ !== 'data' || result[symbol] !== 19 || result.inherited !== 42 ||
		    Object.keys(result).join(',') !== '7,inherited,__proto__' ||
		    !descriptor.enumerable || !descriptor.writable || !descriptor.configurable) throw 3;
		if (Object.fromEntries(new Map([['word', 42]])).word !== 42) throw 4;

		const sentinel = {};
		function* source(value) {
			try { yield value; yield ['ignored', false]; }
			finally { trace += 'close;'; }
		}
		try { Object.fromEntries(source(42)); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { Object.fromEntries(source({0: key, get 1() { throw sentinel; }})); throw 6; }
		catch (error) { if (error !== sentinel) throw error; }
		try { Object.fromEntries(source([{ toString() { throw sentinel; } }, 1])); throw 7; }
		catch (error) { if (error !== sentinel) throw error; }
		if (trace !== '0;1;key;close;close;close;') throw 8;
		const broken = { [Symbol.iterator]() { return this; },
			next() { throw sentinel; }, return() { trace += 'unexpected;'; return {}; }
		};
		try { Object.fromEntries(broken); throw 9; }
		catch (error) { if (error !== sentinel || trace.endsWith('unexpected;')) throw error; }
		throw result.inherited;
	"#,
	);
}
