use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn assert_snapshot_result(source: &str) {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..800 {
		let status = interpreter.step(43);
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
	panic!("iterator evaluation did not finish");
}

#[test]
fn generators_resume_with_values_and_abrupt_completions_across_snapshots() {
	assert_snapshot_result(
		r#"
		let calls = 0;
		function* generate([start], added = ++calls) {
			try {
				const value = yield start + added;
				yield value + this.offset;
			} catch (error) {
				yield error;
			} finally {
				yield 'finally';
			}
			return 42;
		}
		const receiver = {offset: 2};
		const g = generate.call(receiver, [1]);
		if (calls !== 1 || g[Symbol.iterator]() !== g || g.next(99).value !== 2 ||
		    g.next(38).value !== 40) throw 1;
		if (g.throw(9).value !== 9 || g.next().value !== 'finally') throw 2;
		const finished = g.next();
		if (!finished.done || finished.value !== 42 || !g.next().done) throw 3;
		const stopped = generate.call(receiver, [1]);
		stopped.next();
		if (stopped.return(97).value !== 'finally') throw 4;
		const returned = stopped.next();
		if (!returned.done || returned.value !== 97 || calls !== 2) throw 5;
		function* blank() { yield; return 42; }
		const empty = blank();
		if (empty.next().value !== undefined || !empty.next().done) throw 6;
		const initial = blank();
		try { initial.throw(19); throw 7; } catch (e) { if (e !== 19 || !initial.next().done) throw e; }
		let active;
		const recursive = function* named() {
			try { active.next(); throw 8; }
			catch (e) { if (e.constructor !== TypeError) throw e; }
			yield named === recursive ? 40 : 9;
			yield 2;
		};
		active = recursive();
		const values = [...active];
		if (Object.prototype.toString.call(active) !== '[object Generator]' ||
		    Object.getPrototypeOf(active) !== recursive.prototype ||
		    Object.getPrototypeOf(recursive.prototype) !== Object.getPrototypeOf(blank.prototype) ||
		    Object.prototype.toString.call(recursive) !== '[object GeneratorFunction]') throw 10;
		try { new recursive(); throw 11; } catch (e) { if (e.constructor !== TypeError) throw e; }
		try { active.next.call({}); throw 12; } catch (e) { if (e.constructor !== TypeError) throw e; }
		throw values[0] + values[1];
	"#,
	);
}

#[test]
fn generator_methods_preserve_their_receiver_home_and_own_prototype() {
	assert_snapshot_result(
		r#"
		const key = Symbol.iterator;
		const input = {
			amount: 38,
			*[key]([add] = [2]) { yield this.amount + add; yield 2; },
			*get() { yield 9; }
		};
		const values = [...input];
		if (values.length !== 2 || values[0] !== 40 || values[1] !== 2 ||
		    input.get().next().value !== 9) throw 1;
		class Parent {
			get amount() { return this.n; }
			static total(x) { return x + 30; }
		}
		class Child extends Parent {
			n = 40;
			*['parts']() { yield super.amount; yield 2; }
			static *sum(value) { yield super.total(value); }
			*3() { yield 42; }
			*'words'() { yield 'text'; }
		}
		const child = new Child();
		const method = Child.prototype.parts;
		const old = method.prototype;
		const custom = Object.create(old);
		method.prototype = custom;
		const parts = method.call(child);
		if (Object.getPrototypeOf(parts) !== custom || parts.next().value !== 40 ||
		    parts.next().value !== 2 || !parts.next().done ||
		    child[3]().next().value !== 42 || child.words().next().value !== 'text') throw 2;
		const description = Object.getOwnPropertyDescriptor(method, 'prototype');
		if (description.value !== custom || !description.writable ||
		    description.configurable || description.enumerable) throw 3;
		const detached = Child.sum;
		try { new detached(12); throw 4; } catch (e) { if (e.constructor !== TypeError) throw e; }
		throw detached(12).next().value;
	"#,
	);
}

#[test]
fn delegated_yield_preserves_results_and_forwards_completions_across_snapshots()
{
	assert_snapshot_result(
		r#"
		let doneReads = 0;
		const innerResult = {
			get done() { doneReads++; return false; },
			get value() { throw 1; }
		};
		let count = 0;
		const iterator = {
			[Symbol.iterator]() { return this; },
			get next() {
				count++;
				return function(value) {
					if (arguments.length !== 1 || this !== iterator) throw 2;
					return value === undefined ? innerResult : {done: true, value};
				};
			},
			return(value) { return {done: false, value: value + 1}; },
			throw(error) { return {done: true, value: error + 2}; }
		};
		function* delegate() {
			const total = yield* iterator;
			return total + 2;
		}
		const g = delegate();
		if (g.next(5) !== innerResult || doneReads !== 1 || count !== 1) throw 3;
		const returned = g.return(30);
		if (returned.done || returned.value !== 31) throw 4;
		const recovered = g.throw(38);
		if (!recovered.done || recovered.value !== 42 || count !== 1) throw 5;
		const h = delegate();
		if (h.next() !== innerResult || h.next(40).value !== 42 || count !== 2) throw 6;
		let closed = 0;
		const closeable = {
			[Symbol.iterator]() { return this; },
			next() { return {done: false, value: 1}; },
			return() { closed += arguments.length + 1; return {}; }
		};
		function* catchMissing() {
			try { yield* closeable; throw 7; }
			catch (e) { if (e.constructor !== TypeError) throw e; }
			return 42;
		}
		const missing = catchMissing();
		if (missing.next().value !== 1 || missing.throw(10).value !== 42 || closed !== 1) throw 8;
		function* done() {
			try { yield* [1, 2, 3]; throw 9; }
			finally { yield 'final'; }
		}
		const array = done();
		if (array.next().value !== 1 || array.return(42).value !== 'final') throw 10;
		const result = array.next();
		if (!result.done) throw 11;
		throw result.value;
	"#,
	);
}

#[test]
fn yield_respects_the_for_initializer_expression_grammar() {
	let mut memory = vec![0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module("function* g() { for (yield '' in {}; ; ) ; }")
		.unwrap();
	let status = loop {
		let status = interpreter.step(29);
		if status != StepStatus::BudgetExhausted {
			break status;
		}
	};
	assert!(matches!(
		status,
		StepStatus::Failed(ScriptError::Syntax { .. })
	));
	assert_snapshot_result(
		r#"
		function* g() {
			for (yield ('' in {}); ; ) break;
			for (let value = yield ('x' in {x: 1}); ; ) break;
			return 42;
		}
		const iterator = g();
		if (iterator.next().value !== false || iterator.next().value !== true) throw 1;
		throw iterator.next().value;
	"#,
	);
}

#[test]
fn async_generators_queue_requests_across_awaits_and_restoration() {
	assert_snapshot_result(
		r#"
		let release;
		const pending = new Promise(resolve => { release = resolve; });
		let effects = 0;
		async function* generate(initial = ++effects) {
			try {
				const n = yield pending;
				yield n + initial;
			} finally {
				yield 'final';
			}
		}
		const g = generate();
		if (effects !== 1 || g[Symbol.asyncIterator]() !== g || g[Symbol.iterator] !== undefined)
			throw 1;
		const first = g.next(999);
		const second = g.next(39);
		const third = g.return(Promise.resolve(42));
		const fourth = g.next();
		release(2);
		const a = await first;
		const b = await second;
		const c = await third;
		const d = await fourth;
		if (a.done || a.value !== 2 || b.done || b.value !== 40 ||
		    c.done || c.value !== 'final' || !d.done || d.value !== 42) throw 2;
		const e = await g.next();
		if (!e.done || e.value !== undefined) throw 3;
		const detached = g.next;
		try { await detached(); throw 4; }
		catch (err) { if (err.constructor !== TypeError) throw err; }
		const blank = generate();
		try { await blank.throw(19); throw 5; }
		catch (err) { if (err !== 19 || !(await blank.next()).done) throw err; }
		const dynamic = generate.constructor('n', "'use strict'; yield n; return n + 2;");
		if (dynamic.constructor !== generate.constructor) throw 6;
		const h = dynamic(40);
		if ((await h.next()).value !== 40) throw 7;
		throw (await h.next()).value;
		"#,
	);
}

#[test]
fn async_generator_methods_restore_super_and_catch_rejected_returns() {
	assert_snapshot_result(
		r#"
		class Parent {
			value() { return this.base; }
			static value() { return 2; }
		}
		class Child extends Parent {
			base = 40;
			async *[Symbol.asyncIterator]() {
				try {
					yield 0;
				} catch (e) {
					if (e !== 9) throw e;
					yield super.value();
				}
			}
			static async *sum() { yield super.value(); }
		}
		const instance = new Child();
		const g = instance[Symbol.asyncIterator]();
		if ((await g.next()).value !== 0) throw 1;
		const recovered = await g.return(Promise.reject(9));
		if (recovered.done || recovered.value !== 40 || !(await g.next()).done) throw 2;
		const input = { async *values() { yield 20; yield 20; } };
		let sum = 0;
		for await (const value of input.values()) sum += value;
		throw sum + (await Child.sum().next()).value;
		"#,
	);
}

#[test]
fn async_generator_result_promises_adopt_inherited_thenables() {
	assert_snapshot_result(
		r#"
		let reads = 0;
		Object.defineProperty(Object.prototype, 'then', {
			configurable: true,
			get() {
				if (this.done === false && this.value === 40) {
					reads++;
					return resolve => resolve(this.value + 2);
				}
			}
		});
		const g = (async function* () { yield 40; })();
		const answer = await g.next();
		delete Object.prototype.then;
		if (reads !== 1 || !(await g.next()).done) throw 1;
		throw answer;
		"#,
	);
}

#[test]
fn async_delegation_awaits_results_and_forwards_rejected_return_across_snapshots()
 {
	assert_snapshot_result(
		r#"
		const value = Promise.resolve(20);
		const iterator = {
			[Symbol.asyncIterator]() { return this; },
			next(arg) {
				if (arguments.length !== 1 || arg !== undefined) throw 1;
				return Promise.resolve({done: false, value});
			},
			return(arg) {
				if (arg !== 42) throw 2;
				return Promise.resolve({done: true, value: arg});
			},
			throw(error) {
				if (error !== 38) throw error;
				return Promise.resolve({done: true, value: error + 2});
			}
		};
		async function* outer() {
			const result = yield* iterator;
			return result + 2;
		}
		const g = outer();
		const first = await g.next();
		if (first.done || first.value !== value) throw 3;
		const error = await g.return(Promise.reject(38));
		if (!error.done || error.value !== 42) throw 4;
		const h = outer();
		await h.next();
		const returned = await h.return(Promise.resolve(42));
		if (!returned.done) throw 5;
		throw returned.value;
		"#,
	);
}

#[test]
fn async_delegation_unwraps_sync_iterator_values_and_closes_on_rejection() {
	assert_snapshot_result(
		r#"
		async function* wrap(source) { yield* source; }
		const array = wrap([Promise.resolve(40), 2]);
		if ((await array.next()).value !== 40 || (await array.next()).value !== 2 ||
		    !(await array.next()).done) throw 1;
		let closed = 0;
		const sync = {
			[Symbol.iterator]() { return this; },
			next() { return {done: false, value: Promise.reject(42)}; },
			return() { closed += 1 + arguments.length; throw 99; }
		};
		const iterator = wrap(sync);
		try {
			await iterator.next();
			throw 2;
		} catch (error) {
			if (closed !== 1 || !(await iterator.next()).done) throw 3;
			throw error;
		}
		"#,
	);
}

const SPREAD_DELEGATION_COMMON: &str = r#"
	function source(log, asynchronous) {
		const record = (name, self, args) => log.push([name, self.name, args.length, args[0]]);
		const inner = {
			name: asynchronous ? 'async' : 'sync',
			next(value) { record('next', this, [...arguments]); return {done: false, value: value === undefined ? 10 : value}; },
			throw(value) { record('throw', this, [...arguments]); return {done: false, value: value + 1}; },
			return(value) { record('return', this, [...arguments]); return {done: true, value: value + 1}; }
		};
		return {
			name: 'source',
			get [Symbol.asyncIterator]() {
				if (!asynchronous) return null;
				return function () {
					record('asyncIterator', this, [...arguments]);
					return inner;
				};
			},
			[Symbol.iterator]() {
				record('iterator', this, [...arguments]);
				return inner;
			}
		};
	}
	function verify(log, asynchronous) {
		const self = asynchronous ? 'async' : 'sync';
		const entry = asynchronous ? 'asyncIterator' : 'iterator';
		if (log.length !== 4 || log[0][0] !== entry || log[0][1] !== 'source' ||
		    log[0][2] !== 0 || log[0][3] !== undefined) throw 2;
		for (const [index, name, argument] of [[1, 'next', undefined], [2, 'throw', 40], [3, 'return', 80]]) {
			const call = log[index];
			if (call[0] !== name || call[1] !== self || call[2] !== 1 || call[3] !== argument)
				throw 3;
		}
	}
"#;

fn assert_spread_delegation_throws_42(case: &str) {
	assert_snapshot_result(&format!("{SPREAD_DELEGATION_COMMON}\n{case}"));
}

#[test]
fn async_delegation_forwards_spread_arguments_from_sync_fallback() {
	assert_spread_delegation_throws_42(
		r#"
		class C { static async *method(value) { return yield* value; } }
		const log = [];
		const generator = C.method.call(C, source(log, false));
		const first = await generator.next(20);
		const second = await generator.throw(40);
		const third = await generator.return(80);
		const last = await generator.next();
		if (first.done || first.value !== 10 || second.done || second.value !== 41 ||
		    !third.done || third.value !== 81 || !last.done || last.value !== undefined) throw 1;
		verify(log, false);
		throw 42;
		"#,
	);
}

#[test]
fn async_delegation_forwards_spread_arguments_from_async_iterator() {
	assert_spread_delegation_throws_42(
		r#"
		const object = { async *method(value) { return yield* value; } };
		const log = [];
		const generator = object.method.call(object, source(log, true));
		const first = await generator.next(20);
		const second = await generator.throw(40);
		const third = await generator.return(80);
		const last = await generator.next();
		if (first.done || first.value !== 10 || second.done || second.value !== 41 ||
		    !third.done || third.value !== 81 || !last.done || last.value !== undefined) throw 1;
		verify(log, true);
		throw 42;
		"#,
	);
}

#[test]
fn array_and_string_iterator_objects_resume_with_live_positions() {
	let source = r#"
		const iterate = Symbol.iterator;
		if (Array.prototype[iterate] !== Array.prototype.values) throw 1;
		const array = [0, , 42];
		const values = array.values();
		if (values[iterate]() !== values || values.next().value !== 0) throw 2;
		array[1] = 5;
		if (values.next().value !== 5 || values.next().value !== 42) throw 3;
		const end = values.next();
		if (end.value !== undefined || end.done !== true || Object.keys(end).join() !== 'value,done') throw 4;
		array.push(9);
		if (!values.next().done) throw 5;
		const keys = [7, , 8].keys();
		if (keys.next().value !== 0 || keys.next().value !== 1 || keys.next().value !== 2 || !keys.next().done) throw 6;
		const entries = [7, , 8].entries();
		const first = entries.next();
		const hole = entries.next();
		if (first.done !== false || first.value[0] !== 0 || first.value[1] !== 7
			|| hole.value[0] !== 1 || hole.value[1] !== undefined) throw 7;
		const str = '🎮λ\udc00'[iterate]();
		if (str.next().value !== '🎮' || str.next().value !== 'λ' || str.next().value !== '\udc00'
			|| !str.next().done || str[iterate]() !== str) throw 8;
		if (Object.prototype.toString.call(values) !== '[object Array Iterator]'
			|| Object.prototype.toString.call(str) !== '[object String Iterator]') throw 9;
		const arrayPrototype = Object.getPrototypeOf(values);
		const stringPrototype = Object.getPrototypeOf(str);
		if (arrayPrototype === stringPrototype
			|| Object.getPrototypeOf(arrayPrototype) !== Object.getPrototypeOf(stringPrototype)) throw 10;
		try { arrayPrototype.next.call(str); throw 11; } catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { str.next.call({}); throw 12; } catch (e) { if (!(e instanceof TypeError)) throw e; }
		const view = new Uint8Array(2);
		view[1] = 42;
		const typed = Array.prototype.values.call(view);
		if (typed.next().value !== 0 || typed.next().value !== 42 || !typed.next().done) throw 13;
		throw 42;
	"#;
	assert_snapshot_result(source);
}

#[test]
fn for_of_reads_iterator_methods_and_result_getters_across_snapshots() {
	let source = r#"
		const method = Symbol.iterator;
		let log = '';
		let index = 0;
		const input = Object.create({
			get [method]() {
				if (this !== input) throw 1;
				log += 'get;';
				return function () {
					if (this !== input) throw 2;
					log += 'iterator;';
					return iterator;
				};
			}
		});
		const iterator = {
			get next() {
				if (this !== iterator) throw 3;
				log += 'next;';
				return function () {
					if (this !== iterator) throw 4;
					const item = index++;
					return {
						get done() { log += 'done;'; return item > 1 ? {} : 0; },
						get value() { if (item > 1) throw 5; log += 'value;'; return item + 20; }
					};
				};
			}
		};
		let sum = 0;
		for (const value of input) {
			Object.defineProperty(iterator, 'next', { value() { throw 6; }, configurable: true });
			sum += value;
		}
		if (sum !== 41 || log !== 'get;iterator;next;done;value;done;value;done;') throw 7;
		let redirected = 0;
		const array = [100];
		array[method] = function() { return [21, 21].values(); };
		for (const x of array) redirected += x;
		if (redirected !== 42) throw 8;
		try { for (const x of { [method]() { return 0; } }) {} throw 9; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { for (const x of { [method]() { return { next: false }; } }) {} throw 10; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { for (const x of { [method]() { return { next() { return false; } }; } }) {} throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		delete Array.prototype[method];
		try { for (const x of []) {} throw 12; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	assert_snapshot_result(source);
}

#[test]
fn abrupt_for_of_exit_closes_the_iterator_and_preserves_completion_order() {
	let source = r#"
		const symbol = Symbol.iterator;
		function iterable(iterator) { return { [symbol]() { return iterator; } }; }
		let log = '';
		const iterator = {
			next() { return { value: 1 }; },
			get return() {
				if (this !== iterator) throw 1;
				log += 'get;';
				return function () {
					if (this !== iterator || arguments.length !== 0) throw 2;
					log += 'call;';
					return {};
				};
			}
		};
		try {
			for (const x of iterable(iterator)) {
				try { break; } finally { log += 'inner;'; }
			}
		} finally { log += 'outer;'; }
		if (log !== 'inner;get;call;outer;') throw 3;
		function returnFromLoop() {
			for (const value of iterable(iterator)) return value + 41;
		}
		if (returnFromLoop() !== 42 || log !== 'inner;get;call;outer;get;call;') throw 4;
		try {
			for (const x of iterable({ next: iterator.next, return() { throw 5; } })) throw 6;
		} catch (error) { if (error !== 6) throw error; }
		try {
			for (const x of iterable({ next: iterator.next, get return() { throw 7; } })) throw 8;
		} catch (error) { if (error !== 8) throw error; }
		try {
			for (const x of iterable({ next: iterator.next, return() { throw 9; } })) break;
			throw 10;
		} catch (error) { if (error !== 9) throw error; }
		try {
			for (const x of iterable({ next: iterator.next, return() { return 1; } })) break;
			throw 11;
		} catch (error) { if (!(error instanceof TypeError)) throw error; }
		try {
			for (const x of iterable({ next: iterator.next, return: false })) break;
			throw 12;
		} catch (error) { if (!(error instanceof TypeError)) throw error; }
		for (const x of iterable({ next: iterator.next, return: null })) break;
		let step = 0;
		for (const x of iterable({
			next() { return { done: step++ === 2 }; },
			get return() { throw 13; }
		})) { continue; }
		if (step !== 3) throw 14;
		step = 0;
		try {
			for (const x of iterable({
				next() {
					if (step++ === 0) return { value: 1 };
					return { get value() { throw 15; } };
				},
				get return() { throw 16; }
			})) {}
			throw 17;
		} catch (error) { if (error !== 15) throw error; }
		throw 42;
	"#;
	assert_snapshot_result(source);
}

#[test]
fn for_await_waits_for_async_next_and_return_across_snapshots() {
	let source = r#"
		let log = '';
		const promise = Promise.resolve(41);
		const input = { get [Symbol.asyncIterator]() {
			if (this !== input) throw 1;
			log += 'method;';
			return function () {
				if (this !== input) throw 2;
				log += 'iterator;';
				return iterator;
			};
		}, get [Symbol.iterator]() { throw 3; } };
		const iterator = {
			get next() {
				if (this !== iterator) throw 4;
				log += 'get next;';
				return async function () {
					if (this !== iterator || arguments.length !== 0) throw 5;
					log += 'next;';
					await 0;
					return { get done() { log += 'done;'; return false; },
						get value() { log += 'value;'; return [promise]; } };
				};
			},
			async return() {
				if (this !== iterator || arguments.length !== 0) throw 6;
				log += 'return;';
				await 0;
				log += 'closed;';
				return {};
			}
		};
		for await (const [value] of input) {
			if (value !== promise) throw 7;
			log += 'body;';
			break;
		}
		if (log !== 'method;iterator;get next;next;done;value;body;return;closed;') throw 8;

		let count = 0;
		async function sum() {
			let result = 0;
			for await (let value of {
				[Symbol.asyncIterator]() { return this; },
				next() { return Promise.resolve({ done: count === 3, value: ++count }); }
			}) {
				if (value === 2) continue;
				result += value;
			}
			return result;
		}
		if (await sum() !== 4 || count !== 4) throw 9;

		const rejects = {
			[Symbol.asyncIterator]() { return this; },
			next() { return Promise.resolve({value: 1}); },
			return() { return Promise.reject(14); }
		};
		try {
			for await (const value of rejects) break;
			throw 10;
		} catch (error) { if (error !== 14) throw error; }
		try {
			for await (const value of rejects) throw 42;
		} catch (error) { throw error; }
		throw 11;
	"#;
	assert_snapshot_result(source);
}

#[test]
fn for_await_adapts_synchronous_iterators_and_unwraps_their_values() {
	let source = r#"
		let sum = 0;
		let async;
		for await (async of [18, Promise.resolve(24)]) sum += async;
		if (sum !== 42 || async !== 24) throw 1;

		let log = '';
		const input = {
			get [Symbol.asyncIterator]() { log += 'async;'; return null; },
			get [Symbol.iterator]() { log += 'sync;'; return function () { return iterator; }; }
		};
		const iterator = {
			next() {
				log += 'next;';
				return {
					get done() { log += 'done;'; return false; },
					get value() { log += 'value;'; return Promise.resolve(42); }
				};
			},
			return() {
				log += 'return;';
				return {
					get done() { log += 'return done;'; return true; },
					get value() {
						log += 'return value;';
						return Promise.resolve().then(() => { log += 'closed;'; });
					}
				};
			}
		};
		for await (const value of input) {
			if (value !== 42) throw 2;
			log += 'body;';
			break;
		}
		if (log !== 'async;sync;next;done;value;body;return;return done;return value;closed;') throw 3;

		let closed = 0;
		const rejected = {
			[Symbol.iterator]() { return this; },
			next() { return { value: Promise.reject(9) }; },
			return() { closed++; return {get value() { throw 4; }}; }
		};
		try { for await (const value of rejected) throw 5; throw 6; }
		catch (error) { if (error !== 9 || closed !== 1) throw error; }
		const finished = {
			[Symbol.iterator]() { return this; },
			next() { return { done: true, get value() { return Promise.reject(8); } }; },
			return() { closed++; }
		};
		try { for await (const value of finished) throw 7; throw 10; }
		catch (error) { if (error !== 8 || closed !== 1) throw error; }

		try {
			for await (const value of { [Symbol.asyncIterator]: 0, [Symbol.iterator]() { throw 11; } }) {}
			throw 12;
		} catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	assert_snapshot_result(source);
}

#[test]
fn for_await_preserves_rejection_job_order_when_adapting_sync_iterators() {
	let source = r#"
		let log = '';
		function queue() {
			Promise.resolve().then(() => { log += 'tick;'; }).then(() => { log += 'later;'; });
		}
		for (const next of [
			function () { throw 7; },
			function () { return { get done() { throw 7; } }; },
			function () { return { done: true, get value() { throw 7; } }; },
			function () { return 0; }
		]) {
			log = '';
			queue();
			try {
				for await (const value of {
					[Symbol.iterator]() { return this; }, next,
					return() { log += 'unexpected close;'; return {}; }
				}) throw 1;
				throw 2;
			} catch (error) {
				if (error !== 7 && !(error instanceof TypeError)) throw error;
				log += 'catch;';
			}
			await 0;
			if (log !== 'tick;catch;later;') throw 3;
		}

		for (const done of [false, true]) {
			log = '';
			queue();
			try {
				for await (const value of {
					[Symbol.iterator]() { return this; },
					next() { return { done, value: Promise.reject(8) }; },
					return() { log += 'close;'; throw 4; }
				}) throw 5;
				throw 6;
			} catch (error) {
				if (error !== 8) throw error;
				log += 'catch;';
			}
			if (log !== (done ? 'tick;later;catch;' : 'tick;close;later;catch;')) throw 9;
		}

		log = '';
		try {
			for await (const value of {
				[Symbol.iterator]() { return this; },
				next() { return { value: 1 }; },
				return() { log += 'return;'; throw 10; }
			}) {
				queue();
				break;
			}
			throw 11;
		} catch (error) {
			if (error !== 10) throw error;
			log += 'catch;';
		}
		await 0;
		if (log !== 'return;tick;catch;later;') throw 12;
		throw 42;
	"#;
	assert_snapshot_result(source);
}

#[test]
fn for_await_reads_the_resolved_async_from_sync_result() {
	let source = r#"
		let original;
		let observed = '';
		Object.defineProperty(Object.prototype, 'then', {configurable: true, get() {
			if (!Object.hasOwn(this, 'done') || !Object.hasOwn(this, 'value')) return;
			if (this === original) throw 1;
			if (this.done) {
				observed += 'close;';
			} else {
				observed += 'next;';
				return resolve => resolve({done: false, value: this.value * 2, then: undefined});
			}
		}});
		const iterable = {
			[Symbol.iterator]() { return this; },
			next() {
				original = {done: false, value: 21};
				return original;
			}
		};
		let selected;
		for await (const value of iterable) {
			selected = value;
			break;
		}
		delete Object.prototype.then;
		if (observed !== 'next;close;') throw 2;
		throw selected;
	"#;
	assert_snapshot_result(source);
}

#[test]
fn for_await_rejects_synchronous_contexts_and_non_of_headers() {
	for source in [
		"function f() { for await (const x of []) {} }",
		"for await (const x in {}) {}",
		"for await (let x = 0; x < 10; x++) {}",
	] {
		let mut memory = vec![0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				interpreter.step(10_000),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn spread_consumes_iterators_in_argument_and_literal_evaluation_order() {
	let source = r#"
		const method = Symbol.iterator;
		let effects = '';
		const iterable = {
			[method]() {
				let index = 0;
				effects += 'start;';
				return {
					next() {
						const n = index++;
						effects += 'next;';
						return {
							get done() { effects += 'done;'; return n === 2; },
							get value() { effects += 'value;'; return n + 20; }
						};
					}
				};
			}
		};
		function after() { effects += 'after;'; return 1; }
		const spread = [9, ...iterable, after()];
		const expected = 'start;next;done;value;next;done;value;next;done;after;';
		if (spread.join() !== '9,20,21,1' || effects !== expected) throw 1;
		function sum(a, b, c) { return a + b + c; }
		if (sum(...iterable, after()) !== 42 || effects !== expected + expected) throw 2;
		function Constructor(a, b, c) { this.sum = sum(a, b, c); }
		if (new Constructor(...iterable, after()).sum !== 42) throw 3;
		const typed = new Uint8Array(2);
		typed[0] = 40;
		typed[1] = 2;
		if (typed[method] !== typed.values || [...typed].join() !== '40,2') throw 4;
		let total = 0;
		for (const item of typed) total += item;
		if (total !== 42) throw 5;
		let calls = 0;
		try {
			const result = [...{ [method]() { return {
				next() { return { get value() { throw 6; } }; },
				return() { calls++; return {}; }
			}; } }, after()];
			throw 7;
		} catch (error) { if (error !== 6 || calls !== 0) throw error; }
		throw 42;
	"#;
	assert_snapshot_result(source);
}

#[test]
fn iterator_from_caches_next_and_wraps_direct_iterators_across_snapshots() {
	assert_snapshot_result(
		r#"
		if (Iterator.name !== 'Iterator' || Iterator.length !== 0 || Iterator.from.length !== 1 ||
		    Object.getPrototypeOf(Iterator.prototype) !== Object.prototype ||
		    Object.getPrototypeOf(Object.getPrototypeOf([].values())) !== Iterator.prototype)
			throw 1;
		try { Iterator(); throw 2; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { new Iterator(); throw 3; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		class Derived extends Iterator {
			next() { return { value: 7, done: false }; }
		}
		const derived = new Derived();
		if (!(derived instanceof Derived) || !(derived instanceof Iterator) ||
		    Iterator.from(derived) !== derived || derived.next().value !== 7)
			throw 4;
		const tag = Object.getOwnPropertyDescriptor(Iterator.prototype, Symbol.toStringTag);
		const ctor = Object.getOwnPropertyDescriptor(Iterator.prototype, 'constructor');
		if (tag.get.call(null) !== 'Iterator' || !tag.configurable || tag.enumerable ||
		    ctor.get.call(null) !== Iterator || !ctor.configurable || ctor.enumerable)
			throw 5;
		const inheritor = Object.create(Iterator.prototype);
		inheritor.constructor = 1;
		inheritor[Symbol.toStringTag] = 'Tagged';
		if (inheritor.constructor !== 1 || Iterator.prototype.constructor !== Iterator ||
		    Object.prototype.toString.call(inheritor) !== '[object Tagged]') throw 6;
		try { Iterator.prototype[Symbol.toStringTag] = 'Tag'; throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		let trace = '';
		const result = { value: 42, done: false };
		const direct = {
			[Symbol.iterator]: null,
			get next() {
				trace += 'get';
				return function () {
					trace += 'next';
					return this === direct && arguments.length === 0 ? result : null;
				};
			}
		};
		const iter = Iterator.from(direct);
		Object.defineProperty(direct, 'next', { value: () => null });
		if (!(iter instanceof Iterator) || iter === direct || iter.next(2) !== result ||
		    trace !== 'getnext') throw 8;
		if (!iter.return().done) throw 9;
		direct.return = function () { trace += 'return'; return this === direct ? 123 : 0; };
		if (iter.return(1) !== 123 || trace !== 'getnextreturn') throw 10;
		const string = Iterator.from('🎮a');
		if (string.next().value !== '🎮' || string.next().value !== 'a' ||
		    !string.next().done || Iterator.from(string) !== string) throw 11;
		try { Iterator.from(null); throw 12; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const sentinel = {};
		try { Iterator.from({ get next() { throw sentinel; } }); throw 13; }
		catch (error) { if (error !== sentinel) throw error; }
		throw 42;
	"#,
	);
}

#[test]
fn iterator_consumers_resume_callbacks_and_close_their_sources() {
	assert_snapshot_result(
		r#"
		const src = [1, 2, 3];
		const copy = src.values().toArray();
		if (copy === src || copy.join(',') !== '1,2,3' ||
		    src.values().reduce((a, b, index) => a + b + index) !== 9 ||
		    src.values().reduce((a, b, index) => a + b + index, 0) !== 9)
			throw 1;
		if ([1].values().reduce((a, b) => a === undefined ? b : 0, undefined) !== 1)
			throw 2;
		try { [].values().reduce(() => 0); throw 3; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		let trace = '';
		function* source() {
			try { yield 1; yield 2; yield 3; }
			finally { trace += '!'; }
		}
		if (source().find((value, index) => { trace += index; return value === 2; }) !== 2 ||
		    trace !== '01!' || [].values().some(() => true) ||
		    ![].values().every(() => false))
			throw 4;
		let total = 0;
		const result = source().forEach(function (value, index) {
			if (this !== undefined) throw 5;
			total += value + index;
		});
		if (result !== undefined || trace !== '01!!' || total !== 9) throw 6;
		const sentinel = {};
		const borrowed = Object.create(Iterator.prototype);
		Object.defineProperty(borrowed, 'next', {
			get() { trace += 'n'; return () => ({ done: false, value: 42 }); }
		});
		borrowed.return = function () { trace += 'r'; throw sentinel; };
		try { borrowed.some(null); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (trace !== '01!!r') throw 8;
		try { borrowed.every(() => false); throw 9; }
		catch (error) { if (error !== sentinel) throw error; }
		if (trace !== '01!!rnr') throw 10;
		try { source().forEach(() => { throw sentinel; }); throw 11; }
		catch (error) { if (error !== sentinel) throw error; }
		if (trace !== '01!!rnr!') throw 12;
		const direct = { next() { throw sentinel; }, return() { throw 13; } };
		try { Iterator.prototype.toArray.call(direct); throw 14; }
		catch (error) { if (error !== sentinel) throw error; }
		throw 42;
	"#,
	);
}

#[test]
fn lazy_iterator_maps_and_filters_preserve_suspension_and_cleanup() {
	assert_snapshot_result(
		r#"
		let trace = '';
		let number = 0;
		const source = {
			get next() {
				trace += 'get;';
				return function () {
					trace += 'next;';
					return { value: number++, done: number > 4 };
				};
			},
			return() { trace += 'return;'; return {value: 99, done: false}; }
		};
		const mapped = Iterator.prototype.map.call(source, (value, index) => {
			trace += 'map' + index + ';';
			return value + 10;
		});
		const filtered = mapped.filter((value, index) => {
			trace += 'filter' + index + ';';
			return value % 2 === 1;
		});
		if (trace !== 'get;' || !(filtered instanceof Iterator) ||
		    filtered[Symbol.iterator]() !== filtered ||
		    Object.prototype.toString.call(filtered) !== '[object Iterator Helper]') throw 1;
		const first = filtered.next();
		if (first.done || first.value !== 11 ||
		    trace !== 'get;next;map0;filter0;next;map1;filter1;') throw 2;
		const closed = filtered.return(77);
		if (!closed.done || closed.value !== undefined || !filtered.next().done ||
		    !mapped.next().done || !trace.endsWith('filter1;return;')) throw 3;
		const early = Iterator.prototype.filter.call(source, () => { throw 4; });
		if (!early.return().done || trace.endsWith('next;') || !trace.endsWith('get;return;'))
			throw 5;
		const sentinel = {};
		const broken = Iterator.prototype.map.call(source, () => { throw sentinel; });
		try { broken.next(); throw 6; }
		catch (error) { if (error !== sentinel) throw error; }
		if (!broken.next().done || !trace.endsWith('get;next;return;')) throw 7;
		let reentrant;
		reentrant = [42].values().map((value) => {
			try { reentrant.next(); throw 8; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
			return value;
		});
		if (reentrant.next().value !== 42 || !reentrant.next().done) throw 9;
		const bad = Iterator.prototype.map.call({
			next() { throw sentinel; },
			return() { throw 10; }
		}, () => 0);
		try { bad.next(); throw 11; }
		catch (error) { if (error !== sentinel) throw error; }
		if (!bad.next().done) throw 12;
		throw 42;
	"#,
	);
}

#[test]
fn iterator_take_and_drop_convert_limits_and_resume_skipping() {
	assert_snapshot_result(
		r#"
		let trace = '';
		let n = 0;
		const source = {
			get next() {
				trace += 'get;';
				return function () {
					trace += 'next;';
					const value = n++;
					return {
						get done() { return value >= 3; },
						get value() { trace += 'value' + value + ';'; return value; }
					};
				};
			},
			return() { trace += 'return;'; return { done: true }; }
		};
		const dropped = Iterator.prototype.drop.call(source, { valueOf() {
			trace += 'limit;'; return 2.8;
		} });
		if (trace !== 'limit;get;' || dropped.next().value !== 2 ||
		    trace !== 'limit;get;next;next;next;value2;' || !dropped.next().done)
			throw 1;
		n = 0;
		trace = '';
		const taken = Iterator.prototype.take.call(source, 1);
		if (trace !== 'get;' || taken.next().value !== 0 || trace !== 'get;next;value0;')
			throw 2;
		if (!taken.next().done || !taken.next().done || trace !== 'get;next;value0;return;')
			throw 3;
		trace = '';
		const zero = Iterator.prototype.take.call(source, -0.5);
		if (!zero.next().done || trace !== 'get;return;') throw 4;
		trace = '';
		for (const limit of [undefined, NaN, -1, -Infinity]) {
			try { Iterator.prototype.drop.call(source, limit); throw 5; }
			catch (error) { if (!(error instanceof RangeError)) throw error; }
		}
		if (trace !== 'return;return;return;return;') throw 6;
		const sentinel = {};
		try { Iterator.prototype.take.call(source, { valueOf() { throw sentinel; } }); throw 7; }
		catch (error) { if (error !== sentinel) throw error; }
		if (trace !== 'return;return;return;return;return;') throw 8;
		if ([1, 2].values().take(Infinity).toArray().join(',') !== '1,2' ||
		    [1, 2].values().drop(Infinity).toArray().length !== 0 ||
		    [1, 2].values().take(2 ** 64).toArray().join(',') !== '1,2' ||
		    [1, 2].values().drop(Number.MAX_VALUE).toArray().length !== 0)
			throw 9;
		throw 42;
	"#,
	);
}

#[test]
fn iterator_flat_map_resumes_inner_iteration_and_closes_in_order() {
	assert_snapshot_result(
		r#"
		const values = [1, 2, 3].values().flatMap(function (value, index) {
			if (this !== undefined || arguments.length !== 2) throw 1;
			return value === 2 ? [] : [value, [index]];
		});
		if (values.next().value !== 1 || values.next().value[0] !== 0 ||
		    values.next().value !== 3 || values.next().value[0] !== 2 ||
		    !values.next().done || !values.return().done) throw 2;

		let trace = '';
		const innerError = {};
		const outerError = {};
		const source = {
			next() { return {value: 42, done: false}; },
			return() { trace += 'outer;'; throw outerError; }
		};
		const flattened = Iterator.prototype.flatMap.call(source, value => ({
			get [Symbol.iterator]() { trace += 'iterator;'; return undefined; },
			get next() {
				trace += 'next;';
				return () => ({value, done: false});
			},
			return() { trace += 'inner;'; throw innerError; }
		}));
		if (trace !== '' || flattened.next().value !== 42 ||
		    flattened.next().value !== 42 || trace !== 'iterator;next;') throw 3;
		try { flattened.return(); throw 4; }
		catch (error) { if (error !== innerError) throw error; }
		if (trace !== 'iterator;next;inner;outer;' || !flattened.next().done) throw 5;

		trace = '';
		const broken = Iterator.prototype.flatMap.call(source, () => ({
			next() { return {get value() { throw innerError; }}; },
			return() { trace += 'unexpected;'; return {}; }
		}));
		try { broken.next(); throw 6; }
		catch (error) { if (error !== innerError) throw error; }
		if (trace !== 'outer;' || !broken.next().done) throw 7;
		const invalid = Iterator.prototype.flatMap.call(source, () => 'abc');
		try { invalid.next(); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (trace !== 'outer;outer;' || !invalid.next().done) throw 9;
		throw 42;
	"#,
	);
}

#[test]
fn iterator_helpers_close_object_literal_receivers_after_argument_errors() {
	assert_snapshot_result(
		r#"
		const methods = [
			'drop', 'every', 'filter', 'find', 'flatMap',
			'forEach', 'map', 'reduce', 'some', 'take'
		];
		for (const method of methods) {
			let closed = false;
			const closable = {
				__proto__: Iterator.prototype,
				get next() { throw 99; },
				return() { closed = true; return {}; }
			};
			const range = method === 'drop' || method === 'take';
			try {
				closable[method]({});
				throw 1;
			} catch (error) {
				if (range ? !(error instanceof RangeError)
				          : !(error instanceof TypeError)) throw error;
			}
			if (!closed) throw 2;
		}
		const sentinel = {};
		const closable = {
			__proto__: Iterator.prototype,
			get next() { throw 99; },
			return() { return {}; }
		};
		for (const method of ['drop', 'take']) {
			try {
				closable[method]({ get valueOf() { throw sentinel; } });
				throw 3;
			} catch (error) {
				if (error !== sentinel) throw error;
			}
		}
		throw 42;
	"#,
	);
}
