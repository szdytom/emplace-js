use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

#[test]
fn promise_then_uses_species_and_settles_its_capability_after_restoration() {
	assert_snapshot_result(
		r#"
		const marker = {};
		const child = {};
		let order = '';
		function Species(executor) {
			order += 'n';
			executor(
				value => { order += 'f'; child.value = value; },
				reason => { order += 'r'; child.reason = reason; }
			);
			return child;
		}
		const parent = Promise.resolve(40);
		const constructor = {
			get [Symbol.species]() {
				if (this !== constructor) throw 1;
				order += 's';
				return Species;
			}
		};
		Object.defineProperty(parent, 'constructor', {
			get() { if (this !== parent) throw 2; order += 'c'; return constructor; }
		});
		const result = parent.then(value => { order += 'h'; return value + 2; });
		if (result !== child || order !== 'csn') throw 3;
		await 0;
		if (child.value !== 42 || order !== 'csnhf') throw 4;
		parent.then(() => { throw marker; });
		await 0;
		if (child.reason !== marker || order !== 'csnhfcsnr') throw 5;
		const rejection = Promise.reject(marker);
		rejection.constructor = constructor;
		if (rejection.then() !== child) throw 6;
		await 0;
		if (child.reason !== marker || order !== 'csnhfcsnrsnr') throw 7;
		const poisoned = Promise.resolve(0);
		Object.defineProperty(poisoned, 'constructor', { get() { throw marker; } });
		try { poisoned.then(); throw 8; }
		catch (error) { if (error !== marker) throw error; }
		const speciesDescriptor = Object.getOwnPropertyDescriptor(Promise, Symbol.species);
		Object.defineProperty(Promise, Symbol.species, {value: Species, configurable: true});
		if (Promise.resolve(42).then() !== child) throw 9;
		Object.defineProperty(Promise, Symbol.species, speciesDescriptor);
		await 0;
		if (order !== 'csnhfcsnrsnrnf') throw 10;
		throw child.value;
		"#,
		384 * 1024,
		23,
	);
}

#[test]
fn promise_resolving_functions_keep_independent_descriptors_across_snapshots() {
	assert_snapshot_result(
		r#"
		const {promise, resolve, reject} = Promise.withResolvers();
		if (resolve === reject || Object.getPrototypeOf(resolve) !== Function.prototype ||
		    Reflect.ownKeys(resolve).join(',') !== 'length,name' ||
		    Object.hasOwn(resolve, 'prototype')) throw 1;
		const length = Object.getOwnPropertyDescriptor(resolve, 'length');
		const name = Object.getOwnPropertyDescriptor(resolve, 'name');
		if (length.value !== 1 || length.enumerable || length.writable || !length.configurable ||
		    name.value !== '' || name.enumerable || name.writable || !name.configurable) throw 2;
		delete resolve.length;
		resolve.extra = 20;
		Object.defineProperty(reject, 'name', {value: 'failure'});
		if (resolve.length !== 0 || resolve.name !== '' || reject.name !== 'failure' ||
		    reject.length !== 1 || Object.hasOwn(reject, 'extra')) throw 3;
		try { new resolve(); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const extra = new Promise(function (accept, refuse) {
			if (accept === resolve || refuse === reject || accept.length !== 1 || refuse.name !== '') throw 5;
			accept(resolve.extra);
		});
		resolve({then(accept, refuse) {
			if (accept.length !== 1 || refuse.length !== 1) throw 6;
			accept(22);
		}});
		reject(100);
		throw await promise + await extra;
		"#,
		384 * 1024,
		31,
	);
}

#[test]
fn promise_combinators_snapshot_custom_constructors_iterators_and_then() {
	assert_snapshot_result(
		r#"
		let order = '';
		let resolveResult, rejectResult;
		function C(executor) {
			order += 'c';
			resolveResult = value => { order += 'f'; this.value = value; };
			rejectResult = reason => { order += 'r'; this.reason = reason; };
			executor(resolveResult, rejectResult);
		}
		Object.defineProperty(C, 'resolve', {get() {
			order += 'g';
			return function (value) {
				if (this !== C) throw 1;
				order += 'v';
				const intermediate = {get then() {
					order += 't';
					return function (fulfill, reject) {
						if (this !== intermediate || fulfill === resolveResult ||
						    fulfill === reject || fulfill.name !== '' || fulfill.length !== 1) throw 2;
						if (value === 22) {
							reject(value);
							fulfill(100);
						} else {
							fulfill(value);
							reject(100);
						}
					};
				}};
				return intermediate;
			};
		}});
		const input = {
			[Symbol.iterator]() {
				if (this !== input) throw 3;
				order += 'i';
				let n = 0;
				return { next() {
					order += 'n';
					n++;
					return {done: n > 2, value: n === 1 ? 20 : 22};
				}};
			}
		};
		const result = Promise.allSettled.call(C, input);
		if (!(result instanceof C) || order !== 'cginvtnvtnf' ||
		    result.value[0].status !== 'fulfilled' || result.value[1].status !== 'rejected' ||
		    Object.keys(result.value[0]).join(',') !== 'status,value' ||
		    Object.keys(result.value[1]).join(',') !== 'status,reason') throw 4;

		function R(executor) { executor(resolveResult, rejectResult); }
		R.resolve = () => ({then(fulfill, reject) {
			if (fulfill !== resolveResult || reject !== rejectResult) throw 5;
		}});
		if (!(Promise.race.call(R, new Set([1])) instanceof R)) throw 6;
		const array = [99];
		array[Symbol.iterator] = function* () { yield 'a'; yield 'b'; };
		if ((await Promise.all(array)).join('') !== 'ab') throw 7;
		const fulfilled = await Promise.any(new Set([Promise.reject(0), 1]));
		throw result.value[0].value + result.value[1].reason + fulfilled - 1;
		"#,
		512 * 1024,
		29,
	);
}

#[test]
fn promise_combinators_snapshot_iterator_closing_and_rejection_order() {
	assert_snapshot_result(
		r#"
		const reason = {};
		let order = '';
		function C(executor) {
			executor(() => { throw 1; }, error => {
				order += 'r';
				this.reason = error;
			});
		}
		C.resolve = () => ({get then() { order += 't'; throw reason; }});
		const input = {
			[Symbol.iterator]() { return this; },
			next() { order += 'n'; return { done: false, value: 1 }; },
			get return() {
				order += 'c';
				return function () { order += 'x'; throw 2; };
			}
		};
		const result = Promise.all.call(C, input);
		if (result.reason !== reason || order !== 'ntcxr') throw 3;
		input.next = () => ({get value() { throw reason; }});
		if (Promise.race.call(C, input).reason !== reason || order !== 'ntcxrr') throw 4;

		const empty = Promise.all.call(C, []);
		if (empty.reason !== 1 || order !== 'ntcxrrr') throw 5;
		function Broken(executor) {
			executor(() => {}, () => { throw reason; });
		}
		Broken.resolve = C.resolve;
		try { Promise.any.call(Broken, []); throw 6; }
		catch (error) { if (error !== reason) throw error; }
		throw 42;
		"#,
		512 * 1024,
		31,
	);
}

#[test]
fn promise_try_snapshots_variadic_calls_and_callback_failures() {
	assert_snapshot_result(
		r#"
		const failure = {};
		let trace = '';
		function Factory(executor) {
			trace += 'c';
			const result = this;
			executor(value => {
				trace += 's';
				result.value = value;
			}, reason => {
				trace += 'r';
				result.reason = reason;
			});
		}
		const success = Promise.try.call(Factory, function (...args) {
			if (trace !== 'c' || this !== undefined || args.join(',') !== '2,4,8') throw 1;
			trace += 'f';
			return 22;
		}, 2, 4, 8);
		const rejected = Promise.try.call(Factory, () => { trace += 'f'; throw failure; });
		if (trace !== 'cfscfr' || success.value !== 22 ||
		    rejected.reason !== failure || !(rejected instanceof Factory)) throw 2;
		try { await Promise.try(42); throw 3; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		function Broken(executor) {
			executor(() => { throw failure; }, () => { throw 4; });
		}
		try { Promise.try.call(Broken, () => 1); throw 5; }
		catch (error) { if (error !== failure) throw error; }
		throw success.value + await Promise.try(() => 20);
		"#,
		512 * 1024,
		31,
	);
}

#[test]
fn promise_statics_resume_custom_constructors_and_settlement_functions() {
	assert_snapshot_result(
		r#"
		const reason = {};
		let calls = '';
		function Factory(executor) {
			if (new.target !== Factory || executor.name !== '' || executor.length !== 2) throw 1;
			calls += 'c';
			const target = this;
			executor(undefined, undefined);
			executor(function (value) {
				if (this !== undefined) throw 2;
				calls += 's';
				target.value = value;
			}, function (value) {
				if (this !== undefined) throw 3;
				calls += 'r';
				target.value = value;
			});
			try { executor(() => {}, () => {}); throw 4; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		const resolved = Promise.resolve.call(Factory, 20);
		const rejected = Promise.reject.call(Factory, reason);
		if (!(resolved instanceof Factory) || resolved.value !== 20 ||
		    !(rejected instanceof Factory) || rejected.value !== reason || calls !== 'cscr') throw 5;
		const capability = Promise.withResolvers.call(Factory);
		if (!(capability.promise instanceof Factory) || calls !== 'cscrc' ||
		    Object.keys(capability).join(',') !== 'promise,resolve,reject') throw 6;
		const resolve = capability.resolve;
		resolve(22);
		if (calls !== 'cscrcs' || capability.promise.value !== 22) throw 7;
		const promise = Promise.resolve(1);
		Object.defineProperty(promise, 'constructor', {get() { calls += 'g'; return Factory; }});
		if (Promise.resolve.call(Factory, promise) !== promise || calls !== 'cscrcsg') throw 8;
		try { Promise.withResolvers.call(() => {}); throw 9; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }

		const wide = String.prototype.toWellFormed;
		if (await Promise.resolve(wide) !== wide) throw 10;
		try { await Promise.reject(wide); throw 11; }
		catch (error) { if (error !== wide) throw error; }
		throw resolved.value + capability.promise.value;
		"#,
		512 * 1024,
		31,
	);
}

#[test]
fn promise_constructor_preserves_descriptors_species_and_subclass_prototypes() {
	assert_snapshot_result(
		r#"
		const keys = Object.getOwnPropertyNames(Promise);
		const species = Object.getOwnPropertyDescriptor(Promise, Symbol.species);
		if (Object.getPrototypeOf(Promise) !== Function.prototype ||
		    keys[0] !== 'length' || keys[1] !== 'name' || Promise.name !== 'Promise' ||
		    Promise.length !== 1 || Promise.resolve.length !== 1 ||
		    Promise.withResolvers.name !== 'withResolvers' || !species.get ||
		    species.enumerable || !species.configurable || Promise[Symbol.species] !== Promise) throw 1;

		class Derived extends Promise {
			constructor(executor) { super(executor); }
		}
		const first = new Derived((resolve) => resolve(20));
		if (Object.getPrototypeOf(first) !== Derived.prototype ||
		    !(first instanceof Derived) || !(first instanceof Promise) ||
		    first.constructor !== Derived || Derived[Symbol.species] !== Derived) throw 2;
		function Alternative() {}
		Alternative.prototype = Object.create(Promise.prototype);
		const second = Reflect.construct(Promise, [(resolve) => resolve(22)], Alternative);
		if (Object.getPrototypeOf(second) !== Alternative.prototype ||
		    !(second instanceof Alternative) || !(second instanceof Promise)) throw 3;
		try { Promise(() => {}); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw await first + await second;
		"#,
		384 * 1024,
		29,
	);
}

fn thrown(number: f64) -> StepStatus {
	StepStatus::Failed(ScriptError::Thrown(Value::Number(number)))
}

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not finish");
}

fn assert_snapshot_result(source: &str, capacity: usize, budget: u64) {
	let mut memory = vec![0; capacity];
	let mut destination = vec![0; capacity];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..900 {
		let status = interpreter.step(budget);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, thrown(42.0));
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
	panic!("Promise evaluation did not finish");
}

#[test]
fn promise_prototype_is_shared_and_methods_use_the_actual_receiver() {
	let source = r#"
		const promise = Promise.resolve(40);
		const prototype = Promise.prototype;
		if (Object.getPrototypeOf(promise) !== prototype ||
				Reflect.getPrototypeOf(promise) !== prototype ||
				Object.getPrototypeOf(prototype) !== Object.prototype ||
				promise.constructor !== Promise || !(promise instanceof Promise) ||
				!prototype.isPrototypeOf(promise)) throw 1;
		const fake = Object.create(prototype);
		if (!(fake instanceof Promise) || prototype instanceof Promise ||
				!('then' in promise) || Object.hasOwn(promise, 'then')) throw 2;
		const then = promise['then'];
		if (then !== prototype.then || then.name !== 'then' || then.length !== 2) throw 3;
		try { then(() => {}); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { then.call(fake, () => {}); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (Object.prototype.toString.call(promise) !== '[object Promise]') throw 6;
		delete prototype[Symbol.toStringTag];
		if (Object.prototype.toString.call(promise) !== '[object Object]') throw 7;

		let reads = 0;
		Object.defineProperty(prototype, 'then', {configurable: true, get() {
			if (this !== promise) throw 8;
			reads++;
			return then;
		}});
		const value = await promise.then(n => n + 2);
		if (reads !== 1) throw 9;
		throw value;
	"#;
	assert_snapshot_result(source, 128 * 1024, 11);
}

#[test]
fn promise_properties_and_prototypes_survive_settlement_and_restoration() {
	let source = r#"
		const cap = Promise.withResolvers();
		const p = cap.promise;
		const tag = Symbol('tag');
		const parent = Object.create(Promise.prototype);
		parent.inherited = 7;
		if (!Reflect.setPrototypeOf(p, parent) || Object.getPrototypeOf(p) !== parent ||
				!(p instanceof Promise) || p.inherited !== 7) throw 1;
		p.own = 6;
		Object.defineProperty(p, tag, {value: 5, configurable: true});
		Object.defineProperties(p, {getValue: {get() { return this.own + this.inherited; }}});
		if (Object.keys(p).join() !== 'own' || p.getValue !== 13 ||
				Reflect.setPrototypeOf(parent, p)) throw 2;
		Object.preventExtensions(p);
		if (Object.isExtensible(p) || Reflect.setPrototypeOf(p, null) ||
				!Reflect.setPrototypeOf(p, parent)) throw 3;
		const child = p.then(value => value + p.getValue);
		cap.resolve(29);
		if (await child !== 42 || Object.getPrototypeOf(p) !== parent ||
				Object.isExtensible(p) || p[tag] !== 5 ||
				Object.getOwnPropertyDescriptor(p, 'own').value !== 6) throw 4;
		delete p[tag];
		if (tag in p) throw 5;

		let reads = 0;
		const custom = Promise.resolve(1);
		Object.defineProperty(custom, 'then', {get() {
			if (this !== custom) throw 6;
			reads++;
			return resolve => resolve(42);
		}});
		const adopt = Promise.withResolvers();
		adopt.resolve(custom);
		if (reads !== 1 || await adopt.promise !== 42) throw 7;
		async function wrap() { return custom; }
		if (await wrap() !== 42 || reads !== 2) throw 8;

		const bare = Promise.resolve(1);
		Object.setPrototypeOf(bare, null);
		if (Object.getPrototypeOf(bare) !== null || bare instanceof Promise ||
				bare instanceof Object || 'then' in bare) throw 9;
		const keep = Promise.withResolvers();
		keep.resolve(bare);
		if (await keep.promise !== bare) throw 10;
		const self = Promise.withResolvers();
		self.resolve(self.promise);
		try { await self.promise; throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	assert_snapshot_result(source, 192 * 1024, 17);
}

#[test]
fn promise_catch_delegates_to_the_receivers_then_method() {
	let source = r#"
		let gets = 0;
		let calls = 0;
		const fallback = () => { throw 1; };
		const p = {get then() {
			if (this !== p) throw 2;
			gets++;
			return function (fulfilled, rejected) {
				if (this !== p || arguments.length !== 2 || fulfilled !== undefined ||
						rejected !== fallback) throw 3;
				calls++;
				return 42;
			};
		}};
		const c = Promise.prototype.catch;
		if (c.call(p, fallback) !== 42 || gets !== 1 || calls !== 1) throw 4;
		try { c.call({get then() { throw 5; }}); throw 6; }
		catch (error) { if (error !== 5) throw error; }
		for (const receiver of [null, {then: 'not callable'}]) {
			try { c.call(receiver); throw 7; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		const rejected = Promise.reject(41);
		const then = rejected.then;
		let reads = 0;
		Object.defineProperty(rejected, 'then', {get() {
			if (this !== rejected) throw 8;
			reads++;
			return then;
		}});
		const result = await rejected.catch(reason => reason + 1);
		if (reads !== 1) throw 9;
		throw result;
	"#;
	assert_snapshot_result(source, 128 * 1024, 11);
}

#[test]
fn all_settled_and_any_keep_input_order_for_results_and_rejections() {
	for source in [
		"const a = Promise.withResolvers(); const b = Promise.withResolvers(); const p = Promise.allSettled([a.promise, , b.promise]); b.reject(22); a.resolve(20); const result = await p; if (result[0].status === 'fulfilled' && result[1].value === undefined && result[2].status === 'rejected') throw result[0].value + result[2].reason;",
		"const a = Promise.withResolvers(); const b = Promise.withResolvers(); const p = Promise.any([a.promise, b.promise]); b.reject(22); a.reject(20); try { await p; } catch (error) { if (error.constructor === AggregateError) throw error.errors[0] + error.errors[1]; }",
		"throw await Promise.any([Promise.reject(900), { then(resolve) { resolve(42); } }]);",
		"try { await Promise.any([]); } catch (error) { if (error.constructor === AggregateError && error.errors.length === 0) throw 42; }",
		"const results = await Promise.allSettled([Promise.resolve().then(() => missing())]); if (results[0].status === 'rejected' && results[0].reason.name === 'ReferenceError') throw 42;",
		"if ((await Promise.allSettled([])).length === 0) throw 42;",
	] {
		let mut memory = [0; 96 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}

#[test]
fn promise_any_can_restore_while_assembling_an_aggregate_error() {
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(
		"const p = Promise.any([Promise.reject(20), { then(resolve, reject) { reject(22); } }]);
		 try { await p; } catch (error) { throw error.errors[0] + error.errors[1]; }"
	).unwrap();
	for boundary in 0..500 {
		let status = interpreter.step(7);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, thrown(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut destination, &image)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
		assert_eq!(drive(&mut restored), thrown(42.0));
	}
	panic!("Promise.any did not finish");
}

#[test]
fn promise_resolution_captures_then_and_calls_it_in_a_later_job() {
	for source in [
		"let called = false; const obj = { n: 42, then(resolve) { called = true; resolve(this.n); } }; const p = Promise.resolve(obj); if (called) throw 900; obj.then = function () { throw 800; }; throw await p;",
		"throw await { then(resolve, reject) { resolve(42); reject(900); throw 800; } };",
		"try { await Promise.resolve({ then() { throw 42; } }); } catch (reason) { throw reason; }",
		"const obj = { then: 900, n: 42 }; throw (await obj).n;",
		"const capability = Promise.withResolvers(); capability.resolve({ then(resolve) { resolve({ then(final) { final(42); } }); } }); capability.reject(900); throw await capability.promise;",
		"throw await Promise.resolve(42).then(n => ({ then(resolve) { resolve(n); } }));",
		"throw await Promise.resolve(42).finally(() => ({ then(resolve) { resolve(900); } }));",
		"try { await Promise.resolve(900).finally(() => ({ then(resolve, reject) { reject(42); } })); } catch (reason) { throw reason; }",
		"throw await Promise.try(() => ({ then(resolve) { resolve(42); } }));",
		"async function f() { return { then(resolve) { resolve(42); } }; } throw await f();",
		"const values = await Promise.all([{ then(resolve) { resolve(40); } }, 2]); throw values[0] + values[1];",
		"const proto = { then(resolve) { resolve(this.n); } }; const value = Object.create(Object.create(proto)); value.n = 42; const p = Promise.resolve(value); proto.then = undefined; throw await p;",
		"const proto = { then() { throw 900; } }; const value = Object.create(proto); value.then = null; value.n = 42; throw (await value).n;",
		"Object.prototype.then = function (resolve) { resolve(42); }; throw await {};",
	] {
		let mut memory = [0; 96 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}

#[test]
fn thenable_getters_run_inline_and_reject_all_resolution_paths() {
	for source in [
		"let reads = 0; let calls = 0; const obj = { get then() { reads++; return function (resolve) { if (this !== obj) throw 1; calls++; resolve(42); }; } }; const p = Promise.resolve(obj); if (reads !== 1 || calls !== 0) throw 2; const value = await p; if (reads === 1 && calls === 1) throw value;",
		"const c = Promise.withResolvers(); c.resolve({get then() { c.reject(1); c.resolve(2); throw 42; }}); try { await c.promise; } catch (error) { throw error; }",
		"try { await { get then() { throw 42; } }; } catch (error) { throw error; }",
		"try { await Promise.resolve().then(() => ({ get then() { throw 42; } })); } catch (error) { throw error; }",
		"try { await Promise.resolve().finally(() => ({ get then() { throw 42; } })); } catch (error) { throw error; }",
		"try { await Promise.try(() => ({ get then() { throw 42; } })); } catch (error) { throw error; }",
		"try { await Promise.all([{ get then() { throw 42; } }]); } catch (error) { throw error; }",
		"let reads = 0; async function f() { return { get then() { reads++; throw 42; } }; } const result = f(); if (reads !== 1) throw 1; try { await result; } catch (error) { throw error; }",
		"const obj = { get then() { return 1; } }; if (await Promise.resolve(obj) === obj) throw 42;",
		"try { await Promise.resolve({ get then() { null.f(); } }); } catch (error) { if (error instanceof TypeError) throw 42; }",
	] {
		let mut memory = [0; 96 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}

#[test]
fn suspended_thenable_getters_restore_their_resolution_and_exception_state() {
	let source = r#"
		let calls = 0;
		const prototype = [];
		const value = Object.create(prototype);
		Object.defineProperty(prototype, 'then', { get() {
			if (this !== value) throw 1;
			calls++;
			if (calls === 2) throw 41;
			return function (resolve) { resolve(1); };
		}});
		async function result() { return value; }
		const first = await result();
		try { await result(); }
		catch (error) { if (calls === 2) throw first + error; }
		throw 2;
	"#;
	assert_snapshot_result(source, 128 * 1024, 11);
}

#[test]
fn proxy_thenable_reads_preserve_the_receiver_and_rejection_across_snapshots() {
	assert_snapshot_result(
		r#"
		const marker = {};
		let order = '';
		const target = {};
		const handler = {
			get(object, key, receiver) {
				if (object !== target || this !== handler || key !== 'then') throw 1;
				order += 'g';
				return function (resolve) {
					if (this !== receiver) throw 2;
					order += 'c';
					resolve(receiver === proxy ? 20 : 22);
				};
			}
		};
		const proxy = new Proxy(target, handler);
		const child = Object.create(proxy);
		const first = Promise.resolve(proxy);
		if (order !== 'g') throw 3;
		const a = await first;
		async function second() { return child; }
		const b = await second();
		if (order !== 'gcgc') throw 4;
		const poisoned = Object.create(new Proxy({}, { get() { throw marker; } }));
		try { await Promise.resolve(poisoned); throw 5; }
		catch (error) { if (error !== marker) throw error; }
		const revoked = Proxy.revocable({}, {});
		revoked.revoke();
		try { await revoked.proxy; throw 6; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw a + b;
		"#,
		512 * 1024,
		29,
	);
}

#[test]
fn thenable_lookup_and_a_suspended_then_callback_restore_from_snapshots() {
	let mut memory = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(
		"async function f() {
		    const proto = { async then(resolve) { await 0; resolve(this.n); }, a: 1, b: 2, c: 3 };
		    const value = Object.create(Object.create(proto));
		    value.n = 42;
		    return value;
		 }
		 throw await f();"
	).unwrap();
	for boundary in 0..600 {
		let status = interpreter.step(7);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, thrown(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut destination, &image)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
		assert_eq!(drive(&mut restored), thrown(42.0));
	}
	panic!("thenable resolution did not finish");
}

#[test]
fn promise_try_calls_synchronously_and_adopts_the_returned_value() {
	for source in [
		"let seen = 0; const p = Promise.try((a, b) => { seen = 1; return Promise.resolve(a + b); }, 40, 2); if (seen === 1) throw await p;",
		"try { await Promise.try(() => { throw 42; }); } catch (reason) { throw reason; }",
		"try { await Promise.try(undefined, 42); } catch (reason) { if (reason.name === 'TypeError') throw 42; }",
		"throw await Promise.try(async (a, b, c) => (await a) + b + c, Promise.resolve(39), 2, 1);",
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}

#[test]
fn promise_try_restores_an_active_callback_with_its_remaining_arguments() {
	let mut bytes = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(
		"throw await Promise.try((a, b, c) => Promise.try(() => a + b + c), 20, 12, 10);"
	).unwrap();
	for _ in 0..350 {
		let status = interpreter.step(5);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, thrown(42.0));
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &image).unwrap();
		assert_eq!(drive(&mut restored), thrown(42.0));
	}
	panic!("Promise.try did not finish");
}

#[test]
fn reactions_and_await_share_fifo_order_across_snapshots() {
	let source = "
		let n = 0;
		Promise.resolve(1).then(function (x) { n = n * 10 + x; })
			.then(function () { n = n * 10 + 3; });
		await 0;
		n = n * 10 + 2;
		await 0;
		throw n;
	";
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = thrown(123.0);
	for step in 0..2000 {
		if step % 7 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at work step {step}: {error:?}")
				});
			assert_eq!(drive(&mut restored), expected, "work step {step}");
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
fn reactions_preserve_values_and_adopt_returned_promises() {
	for source in [
		"throw await Promise.resolve(40).then(function (x) { return Promise.resolve(x + 2); });",
		"const p = Promise.resolve(42); if (Promise.resolve(p) === p) throw await p;",
		"const object = {value: 42}; throw (await Promise.resolve(object)).value;",
		"const reason = {value: 42}; throw await Promise.reject(reason).then().catch(function (x) { if (x === reason) return x.value; });",
		"try { await Promise.resolve().then(function () { throw null; }); } catch (reason) { if (reason === null) throw 42; }",
		"throw await Promise.resolve().then(function () { missing(); }).catch(function (error) { if (error.name === 'ReferenceError') return 42; });",
		"const p = Promise.resolve().then(function () { return p; }); try { await p; } catch (error) { if (error.name === 'TypeError') throw 42; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}

#[test]
fn promise_executors_run_synchronously_and_settle_at_most_once() {
	for source in [
		"let n = 0; const p = new Promise(function (resolve) { n = 40; resolve(2); }); if (n === 40) throw n + await p;",
		"throw await new Promise(function (resolve, reject) { resolve(Promise.resolve(42)); reject(900); throw 800; });",
		"let resolveLater; const p = new Promise(function (resolve) { resolveLater = resolve; }); Promise.resolve().then(function () { resolveLater(42); }); throw await p;",
		"const error = {value: 42}; try { await new Promise(function () { throw error; }); } catch (caught) { if (caught === error) throw caught.value; }",
		"try { await new Promise(function (resolve, reject) { reject(42); resolve(900); }); } catch (n) { throw n; }",
		"try { new Promise(true); } catch (err) { if (err.name === 'TypeError') throw 42; }",
		"try { Promise(function () {}); } catch (err) { if (err.name === 'TypeError') throw 42; }",
		"const capability = Promise.withResolvers(); let resolve = capability.resolve; resolve(Promise.resolve(42)); capability.reject(900); throw await capability.promise;",
		"const a = Promise.withResolvers(); const b = Promise.withResolvers(); if (a.resolve !== b.resolve) { b.resolve(42); throw await b.promise; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}

#[test]
fn executor_frames_and_escaped_resolvers_survive_snapshots() {
	let source = "
		let saved;
		let n = 39;
		const p = new Promise(function (resolve) { n = n + 1; saved = resolve; });
		saved(Promise.resolve(2));
		saved(900);
		throw await p + n;
	";
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2000 {
		if boundary % 7 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at work step {boundary}: {error:?}")
				});
			assert_eq!(
				drive(&mut restored),
				thrown(42.0),
				"work step {boundary}"
			);
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => {
				assert_eq!(status, thrown(42.0));
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn async_functions_run_to_the_first_await_and_resume_in_fifo_order() {
	let source = "
		let order = 0;
		async function inner(n) {
			order = order * 10 + 1;
			const value = await n;
			order = order * 10 + 3;
			return value;
		}
		async function outer(n) { return (await inner(n)) + 1; }
		const result = outer(41);
		order = order * 10 + 2;
		const answer = await result;
		if (order === 123) throw answer;
	";
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	for step in 0..2500 {
		if step % 7 == 0 {
			let mut image = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut image).unwrap();
			let mut restored = Interpreter::restore(&mut other, &image)
				.unwrap_or_else(|error| {
					panic!("restore at work step {step}: {error:?}")
				});
			assert_eq!(drive(&mut restored), thrown(42.0), "work step {step}");
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => {
				assert_eq!(status, thrown(42.0));
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn async_call_promises_adopt_returns_and_preserve_rejections() {
	for source in [
		"async function value() { return Promise.resolve(42); } throw await value();",
		"const twice = async function (n) { return (await n) * 2; }; throw await twice(21);",
		"async function value() { await 0; throw 42; } try { await value(); } catch (reason) { throw reason; }",
		"async function value() { try { return 800; } finally { await 0; return 42; } } throw await value();",
		"const async = 42; throw async;",
		"const double = async (n,) => (await n) * 2; throw await double(21);",
		"const result = async n => { return (await n) + 2; }; throw await result(40);",
		"const async = x => x + 2; const value = 40; throw async(value);",
		"const run = async () => 42; throw await run();",
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}

#[test]
fn finally_preserves_settlement_unless_its_callback_fails() {
	for source in [
		"throw await Promise.resolve(42).finally(value => { if (value !== undefined) throw 900; return 800; });",
		"try { await Promise.reject(42).finally(() => Promise.resolve(800)); } catch (err) { throw err; }",
		"try { await Promise.resolve(800).finally(() => Promise.reject(42)); } catch (err) { throw err; }",
		"try { await Promise.reject(800).finally(() => { throw 42; }); } catch (err) { throw err; }",
		"const item = { value: 42 }; if ((await Promise.resolve(item).finally(null)) === item) throw item.value;",
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}

#[test]
fn finally_invokes_then_on_the_receiver_and_the_species_result() {
	let source = "
		let events = '', fulfilled, rejected;
		const original = {};
		const marker = {};
		function Species(executor) {
			events += 'C';
			executor(value => {
				if (value !== 7) throw 901;
				events += 'V';
			}, () => { throw 902; });
			return {
				get then() {
					events += 'T';
					const resolved = this;
					return function (thunk) {
						if (this !== resolved || arguments.length !== 1 ||
							thunk.length !== 0 || thunk.name !== '') throw 903;
						events += 't';
						return thunk();
					};
				}
			};
		}
		Object.defineProperty(Species, 'resolve', { get() { throw 904; } });
		const receiver = {
			get constructor() {
				events += 'c';
				return { get [Symbol.species]() { events += 's'; return Species; } };
			},
			get then() {
				events += 'g';
				return function (first, second) {
					if (this !== receiver || arguments.length !== 2) throw 905;
					events += 'i';
					fulfilled = first;
					rejected = second;
					return marker;
				};
			}
		};
		const finalize = Promise.prototype.finally;
		if (finalize.call(receiver, marker) !== marker ||
			fulfilled !== marker || rejected !== marker) throw 906;
		if (finalize.call(receiver, function () {
			if (this !== undefined || arguments.length !== 0) throw 907;
			events += 'f';
			return 7;
		}) !== marker || fulfilled === rejected ||
			fulfilled.length !== 1 || rejected.name !== '') throw 908;
		if (fulfilled(original) !== original) throw 909;
		try {
			rejected(original);
		} catch (reason) {
			if (reason === original && events === 'csgicsgifCVTtfCVTt') throw 42;
		}
	";
	assert_snapshot_result(source, 128 * 1024, 23);
}

#[test]
fn an_async_finally_reaction_survives_restoration() {
	let source = "
		let count = 40;
		const result = Promise.resolve(1).finally(async () => {
			count = count + await Promise.resolve(1);
		});
		throw await result + count;
	";
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	for step in 0..2000 {
		if step % 7 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at work step {step}: {error:?}")
				});
			assert_eq!(drive(&mut restored), thrown(42.0), "work step {step}");
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => {
				assert_eq!(status, thrown(42.0));
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn promise_combinators_preserve_input_order_and_first_settlement() {
	for source in [
		"const a = Promise.withResolvers(); const b = Promise.withResolvers(); const p = Promise.all([a.promise, , b.promise]); b.resolve(2); a.resolve(40); const values = await p; if (values.length === 3 && values[1] === undefined) throw values[0] + values[2];",
		"const a = Promise.withResolvers(); const first = Promise.race([a.promise, 42]); a.resolve(800); throw await first;",
		"try { await Promise.all([1, Promise.reject(42)]); } catch (error) { throw error; }",
		"try { await Promise.all(null); } catch (error) { if (error.constructor === TypeError) throw 42; }",
		"const values = await Promise.all([]); if (values.length === 0) throw 42;",
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), thrown(42.0), "{source}");
	}
}

#[test]
fn a_promise_combinator_can_be_snapshotted_during_iteration() {
	let source = "
		const left = Promise.withResolvers();
		const right = Promise.withResolvers();
		const all = Promise.all([left.promise, , 10, 10, 10, right.promise]);
		right.resolve(2);
		left.resolve(10);
		const result = await all;
		throw result[0] + result[2] + result[3] + result[4] + result[5];
	";
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	for step in 0..2500 {
		if step % 11 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at work step {step}: {error:?}")
				});
			assert_eq!(drive(&mut restored), thrown(42.0), "work step {step}");
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => {
				assert_eq!(status, thrown(42.0));
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}
