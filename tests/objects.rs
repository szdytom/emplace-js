use core::num::NonZeroU64;

use emplace_js::{
	BindingId, Collection, DefineNativeError, HostValue, Interpreter, ModuleId,
	NativeAction, NativeBinding, NativeFrame, NativeStep, ObjectHandle,
	ScriptError, SnapshotKey, StepStatus, Value,
};

#[test]
fn retains_thrown_object_identity_after_snapshot_restore() {
	let mut memory = [0; 24 * 1024];
	let mut destination = [0; 24 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let module = ModuleId(1);
	interpreter
		.start_named_module(module, "export const marker = {}; throw marker;")
		.unwrap();
	assert_eq!(interpreter.thrown_object(), Ok(None));
	assert_eq!(
		interpreter.step(10_000),
		StepStatus::Failed(ScriptError::Thrown(Value::Undefined))
	);
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut restored = Interpreter::restore(&mut destination, &image).unwrap();
	let thrown = restored.thrown_object().unwrap().unwrap();
	let Some(HostValue::Object(exported)) =
		restored.module_export(module, "marker").unwrap()
	else {
		panic!("missing exported marker");
	};
	assert!(restored.same_object(thrown, exported).unwrap());
	restored.release(thrown).unwrap();
	restored.release(exported).unwrap();
	restored.start_module("throw 17;").unwrap();
	assert_eq!(
		restored.step(10_000),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(17.0)))
	);
	assert_eq!(restored.thrown_object(), Ok(None));
}

#[test]
fn reflect_set_resumes_setters_and_reports_rejected_writes() {
	let mut memory = vec![0; 384 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const symbol = Symbol();
		let trace = '';
		const key = { [Symbol.toPrimitive](hint) {
			if (hint !== 'string') throw 1;
			trace += 'key';
			return symbol;
		}};
		const parent = {
			set [symbol](v) { trace += '/set'; this.result = v; return false; },
			get getterOnly() { throw 2; },
		};
		const target = Object.create(parent);
		const receiver = {};
		if (!Reflect.set(target, key, 42, receiver) || trace !== 'key/set' ||
		    receiver.result !== 42 || Object.hasOwn(target, 'result') ||
		    Reflect.set(target, 'getterOnly', 4)) throw 3;
		const data = {};
		Object.defineProperty(data, 'hidden', {value: 1, writable: true});
		if (!Reflect.set(data, 'hidden', 2) ||
		    Object.getOwnPropertyDescriptor(data, 'hidden').enumerable ||
		    Reflect.set(data, 'hidden', 3, undefined) ||
		    !Reflect.set(data, 'hidden', 4, receiver) ||
		    !Object.getOwnPropertyDescriptor(receiver, 'hidden').enumerable) throw 4;
		Object.defineProperty(receiver, 'accessor', {set(v) {throw 5;}});
		if (Reflect.set(data, 'accessor', 7, receiver) ||
		    Reflect.set(data, 'absent', 8, Object.preventExtensions({}))) throw 6;
		const a = [1, 2, 3];
		Object.defineProperty(a, '1', {configurable: false});
		if (Reflect.set(a, 'length', 0) || a.length !== 2 || a[2] !== undefined) throw 7;
		const view = new Uint8Array([5]);
		const number = {valueOf() {trace += '/number'; return 258;}};
		if (!Reflect.set(view, '0', number) || view[0] !== 2 ||
		    !Reflect.set(view, '-0', number) || trace !== 'key/set/number/number' ||
		    !Reflect.set(view, '900', number, receiver) || receiver['900'] !== undefined ||
		    !Reflect.set(view, '0', number, receiver) || receiver[0] !== number ||
		    trace !== 'key/set/number/number') throw 8;
		try { Reflect.set(view, '-0', Symbol()); throw 9; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		function Example() {}
		if (!Reflect.set(Example, 'prototype', receiver) || Example.prototype !== receiver) throw 10;
		throw receiver.result;
	"#).unwrap();
	for boundary in 0..1500 {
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
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}");
			});
	}
	panic!("reflective property write did not finish");
}

#[test]
fn reflect_get_resumes_property_key_coercion_and_preserves_the_receiver() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const symbol = Symbol();
		let log = '';
		const key = { [Symbol.toPrimitive](hint) {
			if (hint !== 'string') throw 1;
			log += 'key';
			return symbol;
		}};
		const proto = {
			get [symbol]() { log += '/get'; return this.value; },
			get receiver() { return this; },
			get method() { return function () { return this; }; },
			set writeOnly(value) {},
		};
		const target = Object.create(proto);
		const receiver = { value: 42 };
		const result = Reflect.get(target, key, receiver);
		if (log !== 'key/get' || result !== 42 ||
		    Reflect.get(target, 'receiver') !== target ||
		    Reflect.get(target, 'receiver', undefined) !== undefined ||
		    Reflect.get(target, 'receiver', 4) !== 4 ||
		    Reflect.get(target, 'method')() !== undefined ||
		    Reflect.get(target, 'writeOnly') !== undefined) throw 2;
		try { Reflect.get(null, key); throw 3; }
		catch (error) { if (!(error instanceof TypeError) || log !== 'key/get') throw error; }
		if (Reflect.get({ undefined: 4 }) !== 4 ||
		    Reflect.get(new Uint8Array([5]), 0, {}) !== 5 ||
		    Reflect.get(new Uint8Array([5]), '-0') !== undefined ||
		    Reflect.get(Object('x'), '0') !== 'x' ||
		    Reflect.get(Object, 'call') !== Function.prototype.call) throw 4;
		throw result;
	"#).unwrap();
	for boundary in 0..1000 {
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
		interpreter =
			Interpreter::restore(&mut memory, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}");
			});
	}
	panic!("reflective property read did not finish");
}

#[test]
fn builtin_namespaces_keep_identity_and_property_changes_across_snapshots() {
	let mut memory = vec![0; 384 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const random = Math.random;
		const parse = JSON.parse;
		const objects = [Math, JSON, Reflect];
		const names = ['Math', 'JSON', 'Reflect'];
		for (let i = 0; i < objects.length; i++) {
			const namespace = objects[i];
			const tag = Object.getOwnPropertyDescriptor(namespace, Symbol.toStringTag);
			if (namespace !== globalThis[names[i]] || Object.getPrototypeOf(namespace) !== Object.prototype ||
			    tag.value !== names[i] || tag.enumerable || tag.writable || !tag.configurable ||
			    Object.keys(namespace).length !== 0) throw 1;
		}
		const pi = Object.getOwnPropertyDescriptor(Math, 'PI');
		const abs = Object.getOwnPropertyDescriptor(Math, 'abs');
		if (pi.value < 3 || pi.writable || pi.enumerable || pi.configurable ||
		    abs.value.name !== 'abs' || abs.value.length !== 1 ||
		    !abs.writable || abs.enumerable || !abs.configurable ||
		    Reflect.apply.name !== 'apply' || Reflect.apply.length !== 3 ||
		    JSON.stringify.name !== 'stringify' || JSON.stringify.length !== 3 ||
		    random !== Math.random || parse !== JSON.parse) throw 2;
		Math.abs = n => n + 22;
		const key = new WeakMap([[Math, 20]]);
		delete JSON.parse;
		if ('parse' in JSON || parse('20') !== 20 ||
		    Object.prototype.toString.call(Math) !== '[object Math]') throw 3;
		let calls = 0;
		Object.defineProperty(Reflect, 'ownKeys', {get() { calls++; return () => Math.abs(key.get(Math)); }});
		if (Reflect.ownKeys({}) !== 42 || calls !== 1) throw 4;
		delete Reflect[Symbol.toStringTag];
		if (Object.prototype.toString.call(Reflect) !== '[object Object]') throw 5;
		throw 42;
	"#).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(31);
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
	panic!("namespace operations did not finish");
}

#[test]
fn error_initialization_resumes_cause_lookup_and_aggregate_iteration() {
	let mut memory = vec![0; 448 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		let events = '';
		const value = {};
		const options = Object.create({get cause() {
			if (this !== options) throw 1;
			events += 'c';
			return value;
		}});
		const input = {
			get [Symbol.iterator]() {
				events += 'i';
				return function* () { events += 'y'; yield 1; yield value; };
			}
		};
		const aggregate = AggregateError(input, {toString() { events += 'm'; return 'batch'; }}, options);
		if (events !== 'mciy' || aggregate.message !== 'batch' ||
		    aggregate.cause !== value || aggregate.errors.length !== 2 ||
		    aggregate.errors[0] !== 1 || aggregate.errors[1] !== value ||
		    Object.getOwnPropertyNames(aggregate).join(',') !== 'message,cause,errors') throw 2;
		for (const key of ['message', 'cause', 'errors']) {
			const property = Object.getOwnPropertyDescriptor(aggregate, key);
			if (!property.writable || property.enumerable || !property.configurable) throw 3;
		}
		const missing = new TypeError(undefined, {cause: undefined});
		if (Object.hasOwn(missing, 'message') || !Object.hasOwn(missing, 'cause') ||
		    Object.hasOwn(new Error('hi', 1), 'cause')) throw 4;
		try { new Error(Symbol(), options); throw 5; }
		catch (error) { if (!(error instanceof TypeError) || events !== 'mciy') throw error; }

		class CustomError extends Error {
			constructor(message, options) { super(message, options); }
		}
		const extended = new CustomError('custom', {cause: value});
		if (!(extended instanceof CustomError) || !(extended instanceof Error) ||
		    extended.message !== 'custom' || extended.cause !== value) throw 6;
		function Other() {}
		Other.prototype = {via: 'other'};
		const constructed = Reflect.construct(AggregateError, [new Set(['a', 'b'])], Other);
		if (Object.getPrototypeOf(constructed) !== Other.prototype ||
		    constructed.via !== 'other' || constructed.errors.join(',') !== 'a,b') throw 7;
		Other.prototype = 5;
		if (Object.getPrototypeOf(Reflect.construct(Error, [], Other)) !== Error.prototype) throw 8;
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
	panic!("error initialization did not finish");
}

#[test]
fn errors_expose_mutable_properties_and_resume_string_coercions() {
	let mut memory = vec![0; 320 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const error = new TypeError('broken');
		if (Object.getPrototypeOf(TypeError) !== Error ||
		    Object.getPrototypeOf(TypeError.prototype) !== Error.prototype ||
		    Object.getPrototypeOf(error) !== TypeError.prototype ||
		    !(error instanceof Error) || error.constructor !== TypeError ||
		    Error.prototype.name !== 'Error' || TypeError.prototype.message !== '' ||
		    Object.prototype.toString.call(TypeError.prototype) !== '[object Object]') throw 1;
		const descriptor = Object.getOwnPropertyDescriptor(error, 'message');
		if (!descriptor || descriptor.value !== 'broken' || !descriptor.writable ||
		    descriptor.enumerable || !descriptor.configurable) throw 2;
		if (String(error) !== 'TypeError: broken') throw 3;
		error.name = 'changed';
		delete error.message;
		if (error.toString() !== 'changed' || Object.hasOwn(error, 'message')) throw 4;
		Object.setPrototypeOf(error, null);
		if (Object.getPrototypeOf(error) !== null || error instanceof TypeError ||
		    Object.prototype.toString.call(error) !== '[object Error]') throw 5;

		let events = '';
		const source = {
			get name() { events += 'n'; return {toString() { events += 'N'; return '猫'; }}; },
			get message() { events += 'm'; return {toString() { events += 'M'; return '😀'; }}; }
		};
		const format = Error.prototype.toString;
		if (format.call(source) !== '猫: 😀' || events !== 'nNmM' ||
		    format.call({name: '', message: 5}) !== '5' || format.call({}) !== 'Error') throw 6;
		try { unknownErrorFixture; throw 7; }
		catch (runtime) {
			if (Object.getPrototypeOf(runtime) !== ReferenceError.prototype ||
			    runtime.toString() !== 'ReferenceError') throw 8;
		}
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
	panic!("error stringification did not finish");
}

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			result => return result,
		}
	}
	panic!("evaluation did not finish")
}

#[test]
fn intrinsic_methods_keep_mutable_properties_and_aliases_across_snapshots() {
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const method = String.prototype.toUpperCase;
		const signature = Object.getOwnPropertyDescriptor(method, 'length');
		if (signature.value !== 0 || signature.writable || signature.enumerable ||
		    !signature.configurable || Object.getPrototypeOf(method) !== Function.prototype ||
		    Object.getOwnPropertyDescriptor(String.prototype, 'toUpperCase').value !== method)
		    throw 1;
		Object.defineProperty(method, 'name', {value: 'upper', configurable: true});
		method.extra = 42;
		delete method.length;
		if (String.prototype.toUpperCase !== method || ''.toUpperCase.extra !== 42 ||
		    method.name !== 'upper' || method.hasOwnProperty('length') ||
		    String.prototype.toLowerCase.extra !== undefined ||
		    method.call('ß') !== 'SS') throw 2;
		const iterator = Array.prototype[Symbol.iterator];
		iterator.extra = 'shared';
		if (iterator !== Array.prototype.values || [].values.extra !== 'shared' ||
		    Object.getOwnPropertyDescriptor(Array.prototype, Symbol.iterator).value !== iterator ||
		    [7].values().next().value !== 7) throw 3;
		const get = Object.getOwnPropertyDescriptor(
			Object.getPrototypeOf(Uint8Array).prototype, 'length').get;
		get.tag = 'getter';
		if (get !== Object.getOwnPropertyDescriptor(
			Object.getPrototypeOf(Uint8Array).prototype, 'length').get ||
			get.tag !== 'getter' || get.call(new Uint8Array(2)) !== 2) throw 4;
		throw method.extra;
	"#).unwrap();
	for boundary in 0..1800 {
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
	panic!("intrinsic method property test did not finish");
}

#[test]
fn a_builtin_method_export_can_be_retained_by_the_host() {
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let module = ModuleId(17);
	interpreter
		.start_named_module(
			module,
			"export const upper = String.prototype.toUpperCase;",
		)
		.unwrap();
	assert_eq!(drive(&mut interpreter), StepStatus::Complete);
	let value = interpreter.module_export(module, "upper").unwrap().unwrap();
	assert!(matches!(value, HostValue::Object(_)));
	interpreter.define_global("upper", value).unwrap();
	interpreter
		.start_module(
			"throw upper === String.prototype.toUpperCase && upper.call('ß') === 'SS';",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
	);
}

#[test]
fn boolean_wrappers_share_prototypes_and_retain_internal_values_on_restore() {
	let source = r#"
		if (Boolean() || Boolean(null) || Boolean(false) || Boolean(0n) ||
		    Boolean(NaN) || Boolean('') || !Boolean({}) || !Boolean(Symbol()) ||
		    !Boolean('false') || typeof Boolean(true) !== 'boolean') throw 1;
		if (typeof true.Array !== 'undefined' || Object.getPrototypeOf(false) !== Boolean.prototype ||
		    Boolean.prototype.constructor !== Boolean || globalThis.Boolean !== Boolean ||
		    Object.getPrototypeOf(Boolean) !== Function.prototype) throw 2;
		const boxed = new Boolean(false);
		if (!(boxed instanceof Boolean) || !boxed || boxed.valueOf() !== false ||
		    String(boxed) !== 'false' || JSON.stringify(boxed) !== 'false' ||
		    Object.prototype.toString.call(boxed) !== '[object Boolean]') throw 3;
		if (Object(false).valueOf() !== false || Boolean.prototype.valueOf() !== false ||
		    true.toString() !== 'true' || false['toString']() !== 'false' ||
		    Object.getPrototypeOf(Object(true)) !== Boolean.prototype) throw 4;
		const descriptor = Object.getOwnPropertyDescriptor(Boolean, 'prototype');
		if (descriptor.value !== Boolean.prototype || descriptor.writable ||
		    descriptor.configurable || descriptor.enumerable || Boolean.length !== 1 ||
		    Boolean.name !== 'Boolean') throw 5;
		class Option extends Boolean {}
		const child = new Option(true);
		if (!(child instanceof Boolean) || !(child instanceof Option) ||
		    child.valueOf() !== true || Object.getPrototypeOf(child) !== Option.prototype) throw 6;
		function Alternate() {}
		const alternate = Reflect.construct(Boolean, [0], Alternate);
		if (Object.getPrototypeOf(alternate) !== Alternate.prototype ||
		    Boolean.prototype.valueOf.call(alternate) !== false) throw 7;
		for (const bad of [undefined, {}, new Number(0), 1, 'true']) {
			try { Boolean.prototype.toString.call(bad); throw 8; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		let count = 0;
		Object.defineProperty(Boolean.prototype, 'custom', {
			get() { if (this !== false) throw 9; return count; },
			set(value) { if (this !== true) throw 10; count += value; },
		});
		true.custom = 18;
		true['custom'] = 24;
		if (false.custom !== 42) throw 11;
		try { false.unknown = 1; throw 12; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { true['unknown'] = 1; throw 13; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw count;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1900 {
		let status = interpreter.step(23);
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
	panic!("Boolean evaluation did not finish");
}

#[test]
fn ordinary_accessors_use_the_original_receiver_and_report_descriptors() {
	let source = r#"
		const base = {};
		let reads = 0;
		let writes = 0;
		const read = function () { reads++; return this._value; };
		const write = function (value) { writes++; this._value = value; return 99; };
		Object.defineProperty(base, 'value', {get: read, set: write, enumerable: true});
		const child = Object.create(base);
		child._value = 19;
		if ((child.value = 20) !== 20 || (child['value'] += 2) !== 22) throw 1;
		if (child.value !== 22 || reads !== 2 || writes !== 2 || Object.hasOwn(child, 'value')) throw 2;
		if (Object.keys(base)[0] !== 'value' || !('value' in child)) throw 3;
		const descriptor = Object.getOwnPropertyDescriptor(base, 'value');
		if (descriptor.get !== read || descriptor.set !== write || !descriptor.enumerable || descriptor.configurable) throw 4;
		if ('value' in descriptor || 'writable' in descriptor || reads !== 2) throw 5;
		if (!Reflect.defineProperty(base, 'value', {get: read}) || Reflect.defineProperty(base, 'value', {get: undefined})) throw 6;
		if (Reflect.defineProperty(base, 'value', {value: 7}) || Reflect.deleteProperty(base, 'value')) throw 7;
		Object.defineProperty(child, 'method', {get() {return function () {return this._value + 20;};}});
		throw child.method();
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
fn configurable_accessors_can_be_replaced_and_forward_callback_exceptions() {
	let source = r#"
		const object = { value: 0 };
		const get = () => 20;
		Object.defineProperty(object, 'value', {get});
		if (object.value !== 20) throw 1;
		Object.defineProperty(object, 'value', {set() {throw 42;}});
		const both = Object.getOwnPropertyDescriptor(object, 'value');
		if (both.get !== get || !both.configurable || !both.enumerable) throw 2;
		try { object.value = 3; throw 4; } catch (error) { if (error !== 42) throw error; }
		Object.defineProperty(object, 'value', {value: 7});
		if (object.value !== 7 || !delete object.value) throw 5;
		Object.defineProperty(object, 'only', {get() {throw 6;}});
		try { object.only; throw 7; } catch (error) { if (error !== 6) throw error; }
		try { object.only = 1; throw 8; } catch (error) { if (error === 8) throw error; }
		try { Reflect.defineProperty(object, 'bad', {value: 0, get}); throw 9; } catch (error) { if (error === 9) throw error; }
		Object.defineProperty(globalThis, 'shared', {get: () => 20, set(value) {this.result = value + 22;}});
		shared = shared;
		throw globalThis.result;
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
fn accessor_calls_resume_once_per_read_and_write_across_snapshots() {
	let source = r#"
		let count = 0;
		const base = {};
		Object.defineProperty(base, 'x', {
			get() { count++; return (() => this.value)(); },
			set(value) { count++; this.value = (() => value)(); }
		});
		const object = Object.create(base);
		object.x = 40;
		throw object.x + count;
	"#;
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in (0..3000).step_by(5) {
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
	panic!("accessor calls did not finish");
}

#[test]
fn descriptor_fields_run_in_specification_order_with_live_inherited_values() {
	let source = r#"
		const base = {};
		const descriptor = Object.create(base);
		const object = {};
		let order = '';
		Object.defineProperty(base, 'value', {get() {
			order += 'v';
			return this.number;
		}});
		Object.defineProperty(descriptor, 'writable', {get() { order += 'w'; return true; }});
		Object.defineProperty(descriptor, 'configurable', {get() { order += 'c'; return true; }});
		Object.defineProperty(descriptor, 'enumerable', {get() {
			order += 'e';
			delete this.value;
			this.number = 41;
			return true;
		}});
		Object.defineProperty(descriptor, 'value', {configurable: true, value: 17});
		Object.defineProperty(object, 'x', descriptor);
		if (order !== 'ecvw' || object.x !== 41 || Object.keys(object)[0] !== 'x') throw 1;
		Object.defineProperty(descriptor, 'get', {get() { order += 'g'; return undefined; }});
		Object.defineProperty(descriptor, 'set', {get() { order += 's'; return undefined; }});
		try { Reflect.defineProperty(object, 'invalid', descriptor); throw 2; }
		catch (error) { if (error === 2) throw error; }
		if (order !== 'ecvwecvwgs' || 'invalid' in object) throw 3;
		object.x += 1;
		throw object.x;
	"#;
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn descriptor_getter_resumes_definition_without_being_called_twice() {
	let source = r#"
		const target = {};
		const descriptor = {};
		let count = 0;
		Object.defineProperty(descriptor, 'get', {get() {
			count++;
			return () => 40;
		}});
		Object.defineProperty(descriptor, 'enumerable', {get() { count++; return true; }});
		Object.defineProperty(target, 'x', descriptor);
		throw target.x + count;
	"#;
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in (0..3000).step_by(5) {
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
	panic!("descriptor getter did not finish");
}

#[test]
fn object_and_class_declarations_merge_getters_and_setters() {
	let source = r#"
		let computed = 0;
		function key() { computed++; return 'score'; }
		const object = {
			get [key()]() { return this.value; },
			set 'score'(value = 40) { this.value = value; },
			get 3() { return this.score; },
			set get(value) { this.score = value; },
			set() { return 'ordinary method'; },
			get erased() { return 0; },
			erased: 1,
		};
		object.get = undefined;
		if (computed !== 1 || object[3] !== 40 || object.set() !== 'ordinary method') throw 1;
		if (object.erased !== 1 || 'get' in Object.getOwnPropertyDescriptor(object, 'erased')) throw 2;
		if (!Object.getOwnPropertyDescriptor(object, 'score').enumerable) throw 3;
		class Box {
			get score() { return this.value; }
			set [key()](value) { this.value = value + 1; }
			static get 'base'() { return 1; }
			static set 'current'(value) { this.value = value + this.base; }
		}
		const box = new Box();
		box.score = object.score;
		Box.current = box.score;
		const d = Object.getOwnPropertyDescriptor(Box.prototype, 'score');
		if (computed !== 2 || !d.configurable || d.enumerable || typeof d.get !== 'function' || typeof d.set !== 'function') throw 4;
		throw Box.value;
	"#;
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn accessor_declarations_check_arity_and_restricted_class_names() {
	for source in [
		"const x = { get value(a) {} };",
		"const x = { set value() {} };",
		"const x = { set value(a,) {} };",
		"const x = { set value(a, b) {} };",
		"const x = { set value(...a) {} };",
		"const x = { async get value() {} };",
		"class C { get constructor() {} }",
		"class C { set 'constructor'(value) {} }",
		"class C { static get prototype() {} }",
		"class C { get ['name'](argument) {} }",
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
fn computed_property_keys_preserve_conversion_order_for_initializers_and_assignments()
 {
	let source = r#"
		let order = '';
		const key = { toString() { order += 'k'; return 'x'; }, valueOf() { throw 1; } };
		function rhs() { order += 'r'; return 21; }
		const object = { [key]: rhs() };
		if (order !== 'kr' || object.x !== 21) throw 2;
		order = '';
		object[key] = rhs();
		if (order !== 'rk') throw 3;
		order = '';
		object[key] += rhs();
		if (order !== 'krk' || object.x !== 42) throw 4;
		order = '';
		if (object[key] !== 42 || !(key in object) || order !== 'kk') throw 5;
		if (!delete object[key] || ('x' in object) || order !== 'kkk') throw 6;
		try { null[key]; throw 7; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (order !== 'kkk') throw 8;
		class C { [key]() { return 42; } }
		if (order !== 'kkkk') throw 9;
		throw (new C()).x();
	"#;
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn reflective_property_keys_resume_without_repeating_conversion() {
	let source = r#"
		let calls = 0;
		const key = { get toString() { calls++; return () => { calls++; return 'value'; }; } };
		const object = {};
		try { Reflect.defineProperty(object, key, 0); throw 1; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (calls !== 2 || !Reflect.defineProperty(object, key, {value: 42, configurable: true})) throw 2;
		if (!Object.hasOwn(object, key) || !Reflect.has(object, key)) throw 3;
		const descriptor = Object.getOwnPropertyDescriptor(object, key);
		if (!Reflect.deleteProperty(object, key) || object.value !== undefined || calls !== 12) throw 4;
		throw descriptor.value;
	"#;
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in (0..4500).step_by(13) {
		let status = interpreter.step(13);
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
	panic!("reflective key conversion did not finish");
}

#[test]
fn object_values_and_entries_read_descriptors_live_in_key_order() {
	let source = r#"
		let calls = 0;
		function make() {
			const object = Object.create({ inherited: 99 });
			Object.defineProperty(object, 'first', {
				get() {
					calls++;
					delete this.removed;
					Object.defineProperty(this, 'hidden', {enumerable: true});
					this.added = 50;
					return 20;
				},
				enumerable: true,
			});
			object.removed = 100;
			Object.defineProperty(object, 'hidden', {value: 22, configurable: true});
			object[2] = 'two';
			return object;
		}
		const object = make();
		const keys = Object.keys(object);
		if (calls !== 0 || keys.length !== 3 || keys[1] !== 'first') throw 1;
		const values = Object.values(object);
		if (values.length !== 3 || values[0] !== 'two' || values[1] !== 20 || values[2] !== 22) throw 2;
		const entries = Object.entries(make());
		if (entries.length !== 3 || entries[0][0] !== '2' || entries[0][1] !== 'two' || entries[1][0] !== 'first' || entries[2][0] !== 'hidden' || calls !== 2) throw 3;
		const textEntries = Object.entries('xy');
		if (textEntries[1][0] !== '1' || textEntries[1][1] !== 'y' || Object.values(false).length !== 0) throw 4;
		if (Object.entries(new Uint8Array(2))[1][1] !== 0) throw 5;
		if (Object.values({ set writeOnly(x) {} })[0] !== undefined) throw 6;
		try { Object.values({ get value() { throw 7; } }); throw 8; } catch (error) { if (error !== 7) throw error; }
		throw entries[1][1] + entries[2][1];
	"#;
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn entry_enumeration_keeps_getter_progress_across_snapshots() {
	let source = r#"
		let calls = 0;
		const entries = Object.entries({get value() { calls++; return (() => 41)(); }});
		if (entries[0][0] !== 'value') throw 1;
		throw entries[0][1] + calls;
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
	panic!("entry enumeration did not finish");
}

#[test]
fn for_in_enumerates_ordered_keys_and_applies_prototype_shadowing() {
	let source = r#"
		const base = { hidden: 1, removed: 2, parent: 3 };
		const object = Object.create(base);
		object[10] = 5;
		object[2] = 6;
		object.own = 7;
		object.removed = 0;
		Object.defineProperty(object, 'hidden', {value: 9});
		let order = '';
		for (const key in object) {
			if (key === '2') { delete object.removed; object.introduced = 8; }
			order += key + ',';
		}
		if (order !== '2,10,own,removed,parent,') throw 1;
		let async;
		for (async in null) throw 2;
		for (var unused in undefined) throw 3;
		for (async in '\uD83D\uDE00z') { order += async; }
		if (order !== '2,10,own,removed,parent,012') throw 4;
		let indices = '';
		const typed = new Uint16Array(3);
		typed[2] = 42;
		for (var index in typed) { indices += index; }
		if (indices !== '012' || !Reflect.has(typed, 'length') || Object.hasOwn(typed, 'length')) throw 5;
		if (Object.keys(typed)[2] !== '2' || Object.getOwnPropertyNames(typed).length !== 3 || ('3' in typed)) throw 6;
		if (Reflect.deleteProperty(typed, {toString() { return '2'; }}) || !Reflect.deleteProperty(typed, '3')) throw 7;
		throw Object.getOwnPropertyDescriptor(typed, '2').value;
	"#;
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn for_in_retains_visited_keys_and_lexical_bindings_across_snapshots() {
	let source = r#"
		const prototype = { x: 30, y: 2 };
		const object = Object.create(prototype);
		object.x = 3;
		object.z = 4;
		let first, third;
		let count = 0;
		for (let key in object) {
			count++;
			try {
				if (key === 'x') { first = () => key; continue; }
				if (key === 'y') { third = () => key; break; }
			} finally { count += 10; }
		}
		if (count !== 33 || first() !== 'x' || third() !== 'y') throw count;
		throw 42;
	"#;
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in (0..4000).step_by(7) {
		let status = interpreter.step(7);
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
	panic!("key iteration did not finish");
}

#[test]
fn ordinary_objects_read_inherited_properties_and_shadow_them_on_assignment() {
	let source = "
		const root = Object['prototype'];
		const base = Object.create(null);
		base.value = 20;
		base.read = function () { return this.value; };
		const middle = Object.create(base);
		const leaf = Object.create(middle);
		if (leaf['value'] !== 20 || leaf.read() !== 20 || base.constructor !== undefined) throw 0;
		leaf.value = 42;
		if (base.value === 20 && middle.value === 20 && leaf.read() === 42
			&& Object.getPrototypeOf(leaf) === middle && Object.getPrototypeOf(middle) === base
			&& Object.getPrototypeOf(base) === null && Object.getPrototypeOf({}) === root
			&& Object.getPrototypeOf(root) === null && ({}).constructor === Object) throw 42;
	";
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn prototypes_survive_collection_and_restore_without_a_guest_reference() {
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module("Object.prototype.answer = 42;")
		.unwrap();
	assert_eq!(drive(&mut interpreter), StepStatus::Complete);
	while interpreter.collect_step() != Collection::Complete {}
	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored = Interpreter::restore(&mut other, &snapshot).unwrap();
	restored.start_module("throw ({}).answer;").unwrap();
	assert_eq!(
		drive(&mut restored),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn script_constructors_create_receivers_and_apply_object_return_overrides() {
	for source in [
		"function Game(value) { this.value = value; return 900; } const game = new Game(42); if (Object.getPrototypeOf(game) === Game.prototype && game.constructor === Game) throw game.value;",
		"const Game = function (value) { this.value = value; return 'ignored'; }; const original = Game.prototype; Game['prototype'] = { read() { return this.value; } }; const game = new Game(42); if (Object.getPrototypeOf(game) === Game.prototype && original !== Game.prototype) throw game.read();",
		"function Factory() { this.value = 900; return { value: 42 }; } throw (new Factory()).value;",
		"function Factory() { this.value = 42; } Factory.prototype = 900; const value = new Factory; if (Object.getPrototypeOf(value) === Object.prototype && Factory.prototype === 900) throw value.value;",
		"const Constructor = Function('value', '\"use strict\"; this.value = value;'); throw (new Constructor(42)).value;",
		"const arrow = () => 900; try { new arrow(); } catch (error) { if (error.name === 'TypeError' && arrow.prototype === undefined) throw 42; }",
		"const methods = { method() {} }; try { new methods.method(); } catch (error) { if (error.name === 'TypeError' && methods.method.prototype === undefined) throw 42; }",
		"async function f() {} try { new f(); } catch (error) { if (error.name === 'TypeError' && f.prototype === undefined) throw 42; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn script_constructor_receiver_survives_restoration() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("function Game(value) { const save = () => this; this.value = value; if (save() !== this) throw 0; } Game.prototype.read = function () { return this.value; }; throw (new Game(42)).read();").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..500 {
		let status = interpreter.step(3);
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
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("constructor did not finish");
}

#[test]
fn class_heritage_links_prototypes_and_default_constructors_across_snapshots() {
	let source = r#"
		class Base {
			constructor(first, second) { this.sum = first + second; }
			read() { return this.sum; }
			static owner() { return this; }
		}
		let selected = 0;
		function choose(base) { selected++; return base; }
		class Child extends choose(await Promise.resolve(Base)) {}
		class Grandchild extends Child {}
		const instance = new Grandchild(...[20, 22]);
		if (selected !== 1 || instance.read() !== 42 || instance.constructor !== Grandchild ||
				!(instance instanceof Base) || !(instance instanceof Child) ||
				Object.getPrototypeOf(instance) !== Grandchild.prototype ||
				Object.getPrototypeOf(Grandchild.prototype) !== Child.prototype ||
				Object.getPrototypeOf(Child.prototype) !== Base.prototype ||
				Object.getPrototypeOf(Child) !== Base || Grandchild.owner() !== Grandchild) throw 1;

		class ObjectChild extends Object {}
		const ordinary = new ObjectChild({unused: true});
		if (!(ordinary instanceof ObjectChild) || Object.getPrototypeOf(ObjectChild.prototype) !== Object.prototype ||
				Object.hasOwn(ordinary, 'unused')) throw 2;
		class NullBase extends null {
			constructor() { return {read: 42}; }
		}
		if (new NullBase().read !== 42 || Object.getPrototypeOf(NullBase.prototype) !== null ||
				Object.getPrototypeOf(NullBase) !== Function.prototype) throw 3;
		try { const C = class extends null {}; new C(); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { const C = class extends Base { constructor() { return 0; } }; new C(); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { const C = class extends Base { constructor() { this.read(); } }; new C(); throw 6; }
		catch (error) { if (!(error instanceof ReferenceError)) throw error; }
		try { const C = class extends Base { constructor() {} }; new C(); throw 7; }
		catch (error) { if (!(error instanceof ReferenceError)) throw error; }
		try { const C = class Self extends Self {}; throw 8; }
		catch (error) { if (!(error instanceof ReferenceError)) throw error; }

		const bound = Base.bind(undefined);
		let reads = 0;
		Object.defineProperty(bound, 'prototype', {get() {
			if (this !== bound) throw 9;
			reads++;
			return Base.prototype;
		}});
		class FromBound extends bound {}
		if (reads !== 1 || Object.getPrototypeOf(FromBound.prototype) !== Base.prototype) throw 10;
		try { class Bad extends (() => {}) {} throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		function Invalid() {}
		Invalid.prototype = 1;
		try { class Bad extends Invalid {} throw 12; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw instance.read();
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("derived class evaluation did not finish");
}

#[test]
fn super_initializes_this_and_preserves_the_derived_construction_target() {
	let source = r#"
		let calls = 0;
		class Base {
			constructor(first, second) {
				calls++;
				this.sum = first + second;
			}
		}
		class Child extends Base {
			constructor(...parts) {
				try { this.sum; throw 1; }
				catch (error) { if (!(error instanceof ReferenceError)) throw error; }
				const instance = super(...parts);
				if (instance !== this) throw 2;
				this.sum += 1;
			}
		}
		class Leaf extends Child {
			constructor() { super(20, 21); }
		}
		const result = new Leaf();
		if (result.sum !== 42) throw 31;
		if (result.constructor !== Leaf) throw 32;
		if (!(result instanceof Base)) throw 33;
		if (Object.getPrototypeOf(result) !== Leaf.prototype) throw 34;
		if (calls !== 1) throw 35;

		class Double extends Base {
			constructor() {
				super(1, 2);
				try { super(4, 5); throw 4; }
				catch (error) { if (!(error instanceof ReferenceError)) throw error; }
			}
		}
		if ((new Double()).sum !== 3 || calls !== 3) throw 5;
		try {
			class Primitive extends Base { constructor() { super(1, 1); return 3; } }
			new Primitive();
			throw 6;
		} catch (error) { if (!(error instanceof TypeError)) throw error; }
		const returned = {};
		class Foreign { constructor() { return returned; } }
		class Wrapper extends Foreign { constructor() { super(); this.sum = 42; } }
		if (new Wrapper() !== returned || returned.sum !== 42) throw 7;

		const Bound = Base.bind(null, 20);
		Object.defineProperty(Bound, 'prototype', {value: Base.prototype});
		class FromBound extends Bound {
			constructor(n) { super(n); }
		}
		class DefaultBound extends Bound {}
		if ((new FromBound(22)).sum !== 42 || (new DefaultBound(22)).sum !== 42) throw 8;
		class ObjectChild extends Object { constructor() { super(); this.sum = 42; } }
		if ((new ObjectChild()).sum !== 42 || !(new ObjectChild() instanceof ObjectChild)) throw 9;
		let evaluated = false;
		try {
			class NoParent extends null { constructor() { super(evaluated = true); } }
			new NoParent();
			throw 10;
		} catch (error) { if (!(error instanceof TypeError) || !evaluated) throw error; }
		throw result.sum;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("super call did not finish");
}

#[test]
fn new_target_follows_the_nearest_non_arrow_function() {
	let source = r#"
		function Read(expected = new.target) {
			if (expected !== new.target) throw 1;
			if (eval('eval("new.target")') !== expected) throw 2;
			return async () => {
				await 0;
				const read = () => new.target;
				if (read() !== expected || eval('new.target') !== expected) throw 3;
				return read();
			};
		}
		const plain = Read();
		if (await plain() !== undefined) throw 4;
		const bound = Read.bind(null);
		const constructed = new bound();
		if (await constructed() !== Read) throw 5;

		class Base {
			constructor() {
				if (new.target !== Child) throw 6;
				this.ctor = () => new.target;
			}
		}
		class Child extends Base {
			constructor() {
				if (new.target !== Child) throw 7;
				super();
			}
		}
		if ((new Child()).ctor() !== Child) throw 8;
		const Dynamic = Function('"use strict"; return new.target;');
		if (Dynamic() !== undefined || new Dynamic() !== Dynamic) throw 9;
		const method = { target() { return new.target; } };
		if (method.target() !== undefined) throw 10;
		try { eval('new.target'); throw 11; }
		catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		try { (0, eval)('"use strict";new.target'); throw 12; }
		catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("new.target evaluation did not finish");
}

#[test]
fn reflect_construct_resumes_arguments_and_preserves_new_target() {
	let source = r#"
		let reads = '';
		const args = {
			get length() { reads += 'length;'; return 2; },
			get 0() { reads += 'first;'; return 40; },
			get 1() { reads += 'second;'; return 2; },
		};
		function Target(a, b) {
			this.answer = a + b;
			this.target = new.target;
			this.captured = () => new.target;
		}
		function Other() { throw 1; }
		Other.prototype.marker = 'custom';
		const value = Reflect.construct(Target, args, Other);
		if (value.answer !== 42 || value.marker !== 'custom' || value.target !== Other ||
		    value.captured() !== Other || Object.getPrototypeOf(value) !== Other.prototype ||
		    reads !== 'length;first;second;') throw 2;
		const defaultTarget = Reflect.construct(Target, [41, 1]);
		if (defaultTarget.answer !== 42 || defaultTarget.target !== Target ||
		    Object.getPrototypeOf(defaultTarget) !== Target.prototype) throw 3;
		const backing = Reflect.construct(Target, [41, 1], Array);
		if (backing.target !== Array || backing.captured() !== Array ||
		    Object.getPrototypeOf(backing) !== Array.prototype || Array.isArray(backing)) throw 4;
		const array = Reflect.construct(Array, [40, 2], Other);
		if (!Array.isArray(array) || array.length !== 2 || array[0] !== 40 ||
		    Object.getPrototypeOf(array) !== Other.prototype) throw 5;
		const bound = Reflect.construct(Target.bind(null, 40), [2], Other);
		if (bound.answer !== 42 || bound.target !== Other) throw 6;
		for (const invoke of [
		    () => Reflect.construct(() => 0, args),
		    () => Reflect.construct(Target, args, undefined),
		    () => Reflect.construct(Target, 0),
		]) {
			try { invoke(); throw 7; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		if (reads !== 'length;first;second;' || Reflect.construct.length !== 2 ||
		    Reflect.construct.name !== 'construct') throw 8;
		const sentinel = {};
		try { Reflect.construct(Target, {get length() { throw sentinel; }}); throw 9; }
		catch (error) { if (error !== sentinel) throw error; }
		for (const intrinsic of [BigInt, Symbol]) {
			const result = Reflect.construct(Target, [40, 2], intrinsic);
			if (result.target !== intrinsic || Object.getPrototypeOf(result) !== intrinsic.prototype) throw 10;
			let argRead = false;
			let converted = false;
			const input = {valueOf() { converted = true; return 7; }};
			try {
				Reflect.construct(intrinsic, {length: 1, get 0() { argRead = true; return input; }});
				throw 11;
			} catch (error) {
				if (!(error instanceof TypeError) || !argRead || converted) throw error;
			}
		}
		throw value.answer;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(31);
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
	panic!("Reflect.construct did not finish");
}

#[test]
fn private_class_fields_preserve_brands_and_values_across_snapshots() {
	let source = r#"
		class Counter {
			constructor(value) { this.#value = value; }
			increase() { return (this.#value += 2); }
			static read(receiver) { return receiver?.#value; }
			static has(receiver) { return #value in receiver; }
			static get total() { return Counter.#total; }
			makeNested() {
				return class {
					#inner = 3;
					read(receiver) { return receiver.#value + this.#inner; }
				};
			}
			#\u0076alue;
			#callback = function () { return this.#value; };
			call() { return this.#callback(); }
			static #total = 40;
			static { this.#total += 2; }
		}
		const value = new Counter(40);
		const Nested = value.makeNested();
		if (Counter.read(null) !== undefined || Counter.total !== 42 ||
		    new Nested().read(value) !== 43) throw 1;
		const imitation = Object.create(value);
		if (!Counter.has(value) || Counter.has(imitation) ||
		    Counter.has(Counter.prototype) || Reflect.ownKeys(value).length !== 0 ||
		    Object.getOwnPropertySymbols(Counter).length !== 0) throw 2;
		for (const probe of [
			() => Counter.read(imitation), () => Counter.read(1), () => Counter.has(1),
		]) {
			try { probe(); throw 3; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		Object.freeze(value);
		if (value.increase() !== 42 || value.call() !== 42 ||
		    !Object.isFrozen(value)) throw 4;
		const make = () => class {
			#value = 1;
			static has(receiver) { return #value in receiver; }
		};
		const A = make(), B = make();
		if (A.has(new B()) || B.has(new A()) || !A.has(new A())) throw 5;
		const object = Object.freeze({});
		let initialized = 0;
		class Parent { constructor() { return object; } }
		class Child extends Parent {
			#value = (initialized += 1);
			static read(value) { return value.#value; }
		}
		if (new Child() !== object || Child.read(object) !== 1) throw 6;
		try { new Child(); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (initialized !== 2) throw 8;
		throw value.call();
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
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
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("private field evaluation did not finish");
}

#[test]
fn private_methods_and_accessors_initialize_before_fields_across_snapshots() {
	let source = r#"
		class Base {
			offset() { return 2; }
		}
		class Counter extends Base {
			seed = this.#offset();
			static answer = this.#answer();
			#value = 40;
			#arrow = () => this.#value;
			#offset() { return super.offset(); }
			static #answer() { return 42; }
			get #pair() { return this.#value; }
			set #pair(value) { this.#value = value; }
			get #getter() { return 5; }
			set #setter(value) { this.#value = value; }
			static set #staticPair(value) { this.value = value; }
			static get #staticPair() { return this.value; }
			async #two() { return await this.#offset(); }
			*#once() { yield this.#value; }
			async *#asyncOnce() { yield await this.#two(); }
			readPair() { return this.#pair; }
			add(value) { return (this.#pair += value); }
			getterWrite() { this.#getter = 0; }
			setterRead() { return this.#setter; }
			methodWrite() { this.#offset = 0; }
			method() { return this.#offset; }
			arrowName() { return this.#arrow.name; }
			async checkAsync() {
				const a = this.#once();
				const b = this.#asyncOnce();
				const first = a.next(), second = await b.next();
				return first.value + second.value;
			}
			static has(receiver) { return #offset in receiver; }
			static read() { this.#staticPair = 42; return this.#staticPair; }
		}
		const first = new Counter();
		const second = new Counter();
		if (first.seed !== 2 || Counter.answer !== 42 || Counter.read() !== 42 ||
		    first.readPair() !== 40 || first.add(2) !== 42 || first.readPair() !== 42 ||
		    second.readPair() !== 40) throw 1;
		if (!Counter.has(first) || Counter.has(Counter.prototype) ||
		    first.method() !== second.method() || first.method().name !== '#offset' ||
		    first.arrowName() !== '#arrow' ||
		    Object.getOwnPropertySymbols(first).length !== 0) throw 2;
		for (const key of ['getterWrite', 'setterRead', 'methodWrite']) {
			try { first[key](); throw 3; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		const object = {};
		class StampBase { constructor() { return object; } }
		class Stamp extends StampBase {
			#method() { return 42; }
			static call(receiver) { return receiver.#method(); }
		}
		if (new Stamp() !== object || Stamp.call(object) !== 42) throw 4;
		try { new Stamp(); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw (await first.checkAsync()) - 2;
	"#;
	let mut memory = vec![0; 384 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("private method evaluation did not finish");
}

#[test]
fn direct_eval_inherits_private_bindings_across_snapshots() {
	let source = r#"
		class Outer {
			#value = 38;
			#method() { return 4; }
			factory() {
				let adjustment = 4;
				if (!eval('#value in this')) throw 1;
				const read = eval('() => this.#value + adjustment');
				if (read() !== 42 || eval('this.#method()') !== 4) throw 2;
				const inner = eval(`class Inside {
					read(object) { return object.#value; }
					make() {
						return class Nested {
							#value = 6;
							read() { return eval('this.#value'); }
						};
					}
				}; new Inside()`);
				const Nested = inner.make();
				if (inner.read(this) !== 38 || new Nested().read() !== 6) throw 3;
				for (const run of [
					() => eval('this.#missing'),
					() => (0, eval)('"use strict"; this.#value'),
					() => Function('"use strict"; return this.#value'),
				]) {
					try { run(); throw 4; }
					catch (error) { if (!(error instanceof SyntaxError)) throw error; }
				}
				return read;
			}
		}
		const read = new Outer().factory();
		throw read();
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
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
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("private direct eval did not finish");
}

#[test]
fn updates_preserve_numeric_values_and_targets_across_snapshots() {
	let source = r#"
		let negativeZero = -0;
		if (!Object.is(negativeZero++, -0) || negativeZero !== 1) throw 1;
		let text = '43';
		if (--text !== 42 || text !== 42) throw 2;
		let large = 18446744073709551615n;
		if ((large)++ !== 18446744073709551615n ||
		    large !== 18446744073709551616n || --(large) !== 18446744073709551615n) throw 3;
		let trace = '', stored;
		const receiver = {
			get value() {
				trace += 'get;';
				return {
					[Symbol.toPrimitive](hint) { trace += hint + ';'; return 41n; }
				};
			},
			set value(next) { trace += 'set;'; stored = next; },
		};
		const key = { toString() { trace += 'key;'; return 'value'; } };
		function getReceiver() { trace += 'receiver;'; return receiver; }
		if (getReceiver()[key]++ !== 41n || stored !== 42n ||
		    trace !== 'receiver;key;get;number;key;set;') throw 4;
		class Base {
			get value() { return this.saved; }
			set value(next) { this.saved = next; }
		}
		class Child extends Base {
			#value = 41n;
			read() {
				this.saved = 43;
				if (super['value']-- !== 43 || this.saved !== 42) throw 5;
				return ++this.#value;
			}
		}
		const child = new Child();
		if (child.read() !== 42n) throw 6;
		const numbers = new BigInt64Array([41n]);
		if (numbers[0]++ !== 41n || numbers[0] !== 42n) throw 7;
		let reads = 0, writes = 0;
		Object.defineProperty(globalThis, 'updateTarget', {
			get() { reads++; return 41n; },
			set(value) { writes++; if (value !== 42n) throw 8; },
		});
		if (++updateTarget !== 42n || reads !== 1 || writes !== 1) throw 9;
		let conversions = 0;
		const frozen = { valueOf() { conversions++; return 1; } };
		try { frozen++; throw 10; }
		catch (error) { if (!(error instanceof TypeError) || conversions !== 1) throw error; }
		let invalid = Symbol();
		try { --invalid; throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw text;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("update evaluation did not finish");
}

#[test]
fn proxy_receivers_keep_public_define_traps_and_private_class_elements_across_snapshots()
 {
	let source = r#"
		let trace = '';
		class ProxyBase {
			constructor() {
				return new Proxy(this, {
					defineProperty(target, key, descriptor) {
						trace += 'd:' + String(key) + ':' + descriptor.value + ':' +
							descriptor.writable + descriptor.enumerable +
							descriptor.configurable + ';';
						return Reflect.defineProperty(target, key, descriptor);
					},
					get(target, key) {
						trace += 'g:' + String(key) + ';';
						return target[key];
					},
				});
			}
		}
		class Test extends ProxyBase {
			f = 3;
			#p = 4;
			#m() { return this.#p + 1; }
			get #g() { return this.#p; }
			method() { return this.#m() + this.#g; }
			setP(value) { this.#p = value; return this.#p; }
		}
		const t = new Test();
		if (t.f !== 3 || t.method() !== 9 || t.setP(5) !== 5 ||
		    t.method() !== 11 || trace !==
			'd:f:3:truetruetrue;g:f;g:method;g:setP;g:method;') throw 1;
		class ThrowingBase {
			constructor() {
				return new Proxy(this, {
					defineProperty() { throw 99; },
				});
			}
		}
		class Rejected extends ThrowingBase { field = 1; }
		try { new Rejected(); throw 2; }
		catch (error) { if (error !== 99) throw error; }
		class Named {
			static #field = () => 'Test262';
			static field = function() { return 42; };
			static read() { return this.#field; }
			get #value() { return 7; }
			set #value(next) { this.saved = next; }
			check() {
				this.#value = 5;
				if (this.saved !== 5 || this.#value !== 7) throw 4;
				if (this.hasOwnProperty('#value') || '#value' in this) throw 5;
				return true;
			}
		}
		if (Named.read().name !== '#field' || Named.field.name !== 'field' ||
		    !new Named().check()) throw 6;
		class Looping {
			#field;
			sum() {
				let total = 0;
				for (this.#field of [1, 2, 3]) total += this.#field;
				for (this.#field in { a: 0 }) total += this.#field.length;
				return total;
			}
		}
		if (new Looping().sum() !== 7) throw 7;
		try { Looping.prototype.sum.call({}); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 384 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2500 {
		let status = interpreter.step(23);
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
	panic!("proxy class element evaluation did not finish");
}

#[test]
fn for_in_and_for_of_member_targets_resume_across_snapshots() {
	let source = r#"
		let order = '';
		const holder = {};
		function receiver() { order += 'r'; return holder; }
		for (receiver().x of [40, 2]) {}
		if (holder.x !== 2 || order !== 'rr') throw 1;
		for (holder.y in { a: null }) {
			if (holder.y !== 'a') throw 2;
		}
		let parenthesized;
		for ((parenthesized) of [42]) {}
		if (parenthesized !== 42) throw 3;
		for ((holder.z) in { b: null }) {
			if (holder.z !== 'b') throw 4;
		}
		throw 42;
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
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
	panic!("member iteration target evaluation did not finish");
}

#[test]
fn updates_require_valid_assignment_targets() {
	for source in [
		"++1;",
		"1--;",
		"++(eval);",
		"arguments++;",
		"const value = {}; ++value?.x;",
		"const value = {}; value?.x++;",
		"const value = {}; ++(1, value.x);",
		"let value = 0; value++++;",
		"let value = 0; ++value++;",
		"let value = 0; value++.toString();",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let result = drive(&mut interpreter);
		assert!(
			matches!(result, StepStatus::Failed(ScriptError::Syntax { .. })),
			"{source}: {result:?}"
		);
	}
}

#[test]
fn private_names_require_a_unique_visible_declaration() {
	for source in [
		"class C { #x; static #x; }",
		"class C { #x() {} #x; }",
		"class C { get #x() {} static set #x(value) {} }",
		"class C { get #x() {} get #x() {} }",
		"class C { get #x() {} set #x(value) {} get #x() {} }",
		"class C { static async #x() {} static *#x() {} }",
		r"class C { #x; #\u0078; }",
		"class C { #constructor; }",
		"class C { #1; }",
		"class C { #; }",
		"class C { m() { return this.#missing; } }",
		"({}).#x;",
		"class C { #x; m() { return #x; } }",
		"class C { #x; m() { delete this.#x; } }",
		"class C { #x; m() { delete this?.#x; } }",
		"class C { #x; m() { super.#x; } }",
		"class C { #x; m() { this?.#x = 1; } }",
		"class C extends (x.#x) { #x; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let result = drive(&mut interpreter);
		assert!(
			matches!(result, StepStatus::Failed(ScriptError::Syntax { .. })),
			"{source}: {result:?}"
		);
	}
}

#[test]
fn derived_receiver_is_shared_with_arrows_and_direct_eval() {
	let source = r#"
		let calls = 0;
		class Base { constructor(value) { calls++; this.value = value; } }
		class Child extends Base {
			constructor() {
				const read = () => this;
				try { read(); throw 1; }
				catch (error) { if (!(error instanceof ReferenceError)) throw error; }
				try { eval('this'); throw 2; }
				catch (error) { if (!(error instanceof ReferenceError)) throw error; }
				try { (0, eval)('"use strict";super(0)'); throw 3; }
				catch (error) { if (!(error instanceof SyntaxError)) throw error; }
				const initialize = (value) => eval('eval("super(value)")');
				if (initialize(42) !== this || read() !== this) throw 4;
				if (eval('this') !== this || eval('new.target') !== Child) throw 5;
			}
		}
		if ((new Child()).value !== 42 || calls !== 1) throw 6;
		let initializeLater;
		let readLater;
		class Deferred extends Base {
			constructor() {
				initializeLater = async () => { await 0; return super(42); };
				readLater = () => this;
				return {};
			}
		}
		const placeholder = new Deferred();
		try { readLater(); throw 7; }
		catch (error) { if (!(error instanceof ReferenceError)) throw error; }
		const initialized = await initializeLater();
		if (initialized === placeholder || initialized !== readLater() || !(initialized instanceof Deferred)) throw 8;
		try { await initializeLater(); throw 9; }
		catch (error) { if (!(error instanceof ReferenceError)) throw error; }
		if (calls !== 3) throw 10;
		throw initialized.value;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("lexical super call did not finish");
}

#[test]
fn super_property_reads_preserve_the_home_object_and_actual_receiver() {
	let source = r#"
		class Base {
			get value() { return this.number; }
			read(n) { return this.number + n; }
			static read(n) { return this.number + n; }
		}
		class Child extends Base {
			constructor() { super(); this.number = 40; }
			getValue() { return super.value; }
			call(key) { return super[key](2); }
			static call() { return eval('super.read(2)'); }
			async arrow() { await 0; return () => super.read(2); }
		}
		const child = new Child();
		Child.number = 40;
		if (child.getValue() !== 40 || child.call('read') !== 42 || Child.call() !== 42) throw 1;
		const escaped = await child.arrow();
		if (escaped() !== 42) throw 2;
		const key = Symbol();
		const home = {
			read() {
				return super[(Object.setPrototypeOf(home, replacement), key)];
			},
			remove() { return delete super.value; }
		};
		const replacement = { get [key]() { return this.value; } };
		const receiver = { value: 42, read: home.read };
		if (receiver.read() !== 42) throw 3;
		try { home.remove(); throw 4; }
		catch (error) { if (!(error instanceof ReferenceError)) throw error; }
		let evaluated = false;
		class Before extends Base {
			constructor() { super[(evaluated = true)]; }
		}
		try { new Before(); throw 5; }
		catch (error) { if (!(error instanceof ReferenceError) || evaluated) throw error; }
		Object.setPrototypeOf(home, null);
		const empty = { read() { return super[(evaluated = true)]; } };
		Object.setPrototypeOf(empty, null);
		try { empty.read(); throw 6; }
		catch (error) { if (!(error instanceof TypeError) || !evaluated) throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("super property evaluation did not finish");
}

#[test]
fn super_property_writes_use_base_descriptors_and_the_actual_receiver() {
	let source = r#"
		let effects = '';
		const base = {
			value: 40,
			set status(n) { effects += 's'; this.value = n; },
			get readonly() { return 0; }
		};
		Object.defineProperty(base, 'constant', {value: 1});
		const home = {
			named(n) { return super.status = n; },
			write(key, n) { return super[key] = (effects += 'r', n); },
			update(key, n) { return super[key] += (effects += 'r', n); },
			resize(n) { super.length = n; },
		};
		Object.setPrototypeOf(home, base);
		const receiver = {value: 1};
		if (home.named.call(receiver, 42) !== 42 || receiver.value !== 42 || effects !== 's') throw 1;
		const key = { [Symbol.toPrimitive](hint) { effects += 'k'; return 'value'; } };
		effects = '';
		if (home.write.call(receiver, key, 3) !== 3 || effects !== 'rk' || base.value !== 40 || receiver.value !== 3) throw 2;
		effects = '';
		if (home.update.call(receiver, key, 2) !== 42 || effects !== 'kr' || base.value !== 40 || receiver.value !== 42) throw 3;
		for (const property of ['constant', 'readonly']) {
			try { home.write.call(receiver, property, 2); throw 4; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		const accessor = { set value(n) { throw 5; } };
		try { home.write.call(accessor, 'value', 2); throw 6; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		Object.preventExtensions(receiver);
		try { home.write.call(receiver, 'unknown', 2); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const values = [1];
		home.write.call(values, 2, 42);
		if (values.length !== 3 || values[2] !== 42 || 1 in values) throw 8;
		home.resize.call(values, 1);
		if (values.length !== 1 || 2 in values) throw 9;
		Object.setPrototypeOf(home, null);
		effects = '';
		try { home.write.call(receiver, key, 2); throw 10; }
		catch (error) { if (!(error instanceof TypeError) || effects !== 'r') throw error; }
		throw receiver.value;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("super property assignment did not finish");
}

#[test]
fn static_fields_run_in_source_order_after_keys_and_methods_are_installed() {
	let source = r#"
		let order = '';
		const key = Symbol();
		class Base { static offset(value) { return this.bias + value; } }
		class Model extends Base {
			static bias = (order += 'a', 40);
			static [(order += 'k', await Promise.resolve(key))] = (order += 'b', super.offset(2));
			static nameCheck = (order += 'c', Model === this && new.target === undefined);
			static get later() { throw 1; }
			static fromMethod = this.getValue();
			static later = 42;
			static getValue() { return this[key]; }
			static empty
			static 'quoted' = this.later;
			static 10 = this.quoted;
		}
		if (order !== 'kabc' || Model[key] !== 42 || !Model.nameCheck) throw 2;
		if (!Object.hasOwn(Model, 'empty') || Model.empty !== undefined || Model[10] !== 42) throw 3;
		if (Model.fromMethod !== 42 || Model.later !== 42 || Object.hasOwn(Base, 'later')) throw 4;
		const descriptor = Object.getOwnPropertyDescriptor(Model, 'later');
		if (!descriptor.enumerable || !descriptor.configurable || !descriptor.writable) throw 5;
		const Dynamic = class Inner {
			static read = eval('Inner');
			static caught = (() => { try { eval('arguments'); } catch (error) { return error instanceof SyntaxError; } })();
		};
		if (Dynamic.read !== Dynamic || !Dynamic.caught) throw 6;
		try { class Invalid { static ['prototype'] = (order += 'x'); } throw 7; }
		catch (error) { if (!(error instanceof TypeError) || order !== 'kabc') throw error; }
		let partial;
		function fail() { throw 12; }
		try {
			class Aborted {
				static first = (partial = this, 42);
				static broken = fail();
				static never = (order += 'x');
			}
			throw 8;
		} catch (error) { if (error !== 12) throw error; }
		if (partial.first !== 42 || Object.hasOwn(partial, 'broken') || order !== 'kabc') throw 9;
		throw Model.later;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("static field evaluation did not finish");
}

#[test]
fn static_blocks_share_the_ordered_class_initialization_sequence() {
	let source = r#"
		let events = '';
		let counter = 1;
		class Base { static offset(value) { return this.seed + value; } }
		class Derived extends Base {
			static first = (events += 'f', 2);
			static {
				events += 'b';
				if (local !== undefined || Derived !== this || new.target !== undefined) throw 1;
				var local = 19;
				{ var nested = 21; }
				let counter = 0;
				while (true) {
					counter++;
					if (counter === 1) continue;
					break;
				}
				const compute = () => { return super.offset(local + nested); };
				this.seed = counter;
				this.answer = compute();
				this.argument = (function () { return arguments[0]; })(42);
				try { eval('arguments'); throw 2; }
				catch (error) { if (!(error instanceof SyntaxError)) throw error; }
			}
			static [(events += 'k', 'last')] = (events += 'l', this.answer);
			static { events += 'z'; }
		}
		if (events !== 'kfblz' || Derived.last !== 42 || Derived.argument !== 42) throw 3;
		if (counter !== 1 || typeof local !== 'undefined' || typeof nested !== 'undefined') throw 4;
		try {
			class Aborted { static { throw 12; } static { events += 'x'; } }
			throw 5;
		} catch (error) { if (error !== 12 || events !== 'kfblz') throw error; }
		throw Derived.last;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("static block evaluation did not finish");
}

#[test]
fn instance_fields_run_at_each_construction_boundary_with_the_actual_receiver()
{
	let source = r#"
		let order = '';
		const key = Symbol();
		class Base {
			[(order += 'k', key)] = (order += 'b', {});
			own = 1;
			set own(value) { throw 1; }
			constructor(first = (order += 'p', 40), second = 2) {
				order += 'B';
				if (!Object.hasOwn(this, 'own')) throw 2;
				this.value = first + second;
			}
			read() { return this.value; }
		}
		class Middle extends Base {
			middle = (order += 'm', super.read());
		}
		class Leaf extends Middle {
			leaf = (order += 'l', this.middle);
			constructor(...values) {
				order += 's';
				if (super(...values) !== this || this.leaf !== 42) throw 3;
				order += 'L';
			}
		}
		const first = new Leaf();
		const second = new Leaf(20, 22);
		if (order !== 'ksbpBmlLsbBmlL' || first.leaf !== 42 || second.leaf !== 42) throw 4;
		if (first[key] === second[key] || first.constructor !== Leaf || !(first instanceof Base)) throw 5;
		class Foreign { constructor() { return []; } }
		class Indexed extends Foreign { [3] = 42; }
		const indexed = new Indexed();
		if (!Array.isArray(indexed) || indexed[3] !== 42 || indexed.length !== 4 || 1 in indexed) throw 6;
		class WithObject extends Object { field = new.target; }
		const withObject = new WithObject({ignored: true});
		if (Object.hasOwn(withObject, 'ignored') || !(withObject instanceof WithObject) || !Object.hasOwn(withObject, 'field') || withObject.field !== undefined) throw 7;
		const fixed = {};
		let attempted = 0;
		Object.defineProperty(fixed, 'locked', {value: 1});
		class ReturnsFixed { constructor() { return fixed; } }
		class Fails extends ReturnsFixed {
			locked = (attempted++, 2);
			never = 1;
			constructor() {
				try { super(); throw 8; }
				catch (error) { if (!(error instanceof TypeError) || this !== fixed) throw error; }
			}
		}
		if (new Fails() !== fixed || attempted !== 1 || fixed.locked !== 1 || Object.hasOwn(fixed, 'never')) throw 9;
		class ViaStatic {
			static instance = new ViaStatic();
			value = 42;
			owner = () => ViaStatic;
		}
		if (ViaStatic.instance.owner() !== ViaStatic) throw 10;
		throw ViaStatic.instance.value;
	"#;
	let mut memory = vec![0; 384 * 1024];
	let mut destination = vec![0; 384 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1500 {
		let status = interpreter.step(23);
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
	panic!("instance field evaluation did not finish");
}

#[test]
fn new_target_requires_a_function_context_and_the_literal_property_name() {
	for source in [
		"new.target;",
		"const read = () => new.target;",
		"const read = (value = new.target) => value;",
		"function read() { return new.value; }",
		"function read() { new.target = 1; }",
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
fn base_classes_construct_instances_with_hidden_methods_and_private_name_bindings()
 {
	for source in [
		"class Box { static increment(n) { return n + 2; } read() { return this.value; } constructor(n) { this.value = n; } } const box = new Box(Box.increment(40)); if (box instanceof Box && box.constructor === Box && Object.keys(Box).length === 0 && Object.keys(Box.prototype).length === 0) throw box.read();",
		"let Class = class Inner { owner() { return Inner; } }; const saved = Class; Class = 0; if ((new saved()).owner() === saved && typeof Inner === 'undefined') throw 42;",
		"class Empty {} const obj = new Empty(); if (obj instanceof Empty && Object.getPrototypeOf(obj) === Empty.prototype) throw 42;",
		"class Base { async read() { await 0; return 42; } } throw await (new Base()).read();",
		"class Base { async [await Promise.resolve('read')]() { return 42; } } throw await (new Base()).read();",
		"let order = 0; function key(index) { order = order * 10 + index; return index; } class C { [key(1)]() { return this[2](); } [key(2)]() { return 42; } static [key(3)]() {} } if (order === 123 && typeof C[3] === 'function') throw (new C())[1]();",
		"class C { ['constructor']() { return 42; } } const obj = new C(); if (obj instanceof C) throw obj.constructor();",
		"class C { 'construc\\u0074or'(n) { this.n = n; } 'some key'() { return this[1](); } 0x1() { return this.n; } static async 'read'() { return new C(42); } } throw (await C.read())['some key']();",
		"try { const C = class Inner { [Inner]() {} }; } catch (err) { if (err instanceof ReferenceError) throw 42; }",
		"try { class C { static ['prototype']() {} } } catch (err) { if (err instanceof TypeError) throw 42; }",
		"class C {} try { C(); } catch (first) { try { C.call(null); } catch (second) { if (first instanceof TypeError && second instanceof TypeError) throw 42; } }",
		"class C {} try { C.prototype = {}; } catch (err) { if (err instanceof TypeError) throw 42; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
	for invalid in [
		"class C { constructor() {} constructor() {} }",
		"class C { constructor = 0; }",
		"class C { value = arguments; }",
		"class C { async constructor() {} }",
		"class C { constructor() {} 'construc\\u0074or'() {} }",
		"class C { async 'constructor'() {} }",
		"class C { static prototype() {} }",
		"class C { static 'proto\\u0074ype'() {} }",
		"class C { static prototype = 1; }",
		"class C { static constructor; }",
		"class C { static 'construc\\u0074or' = 1; }",
		"class C { static value = arguments; }",
		"class C { static value = {arguments}; }",
		"class C { static value = await 0; }",
		"class C { static value = 1 static another = 2; }",
		"class C { static { await 0; } }",
		"class C { static { () => arguments; } }",
		"class C extends Object { static { super(); } }",
		"function f() { class C { static { return 1; } } }",
		"while (false) { class C { static { break; } } }",
		"class C { constructor() { super(); } }",
		"class C extends Object { constructor() { function f() { super(); } } }",
		"class C extends Object { static f() { super(); } }",
		"class C {",
		"if (true) class C {}",
	] {
		let mut memory = [0; 64 * 1024];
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
fn class_methods_and_constructor_can_be_restored_mid_definition() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("export class Model { [await Promise.resolve('read')]() { return this.value; }
		constructor(value) { this.value = value; } static make(value) { return new Model(value); } }
		throw Model.make(42).read();").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..600 {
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
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("class evaluation did not finish");
}

#[test]
fn instanceof_uses_the_live_constructor_prototype_and_handles_primitives() {
	let source = "
		function Game() {}
		const before = new Game();
		const inherited = Object.create(Object.create(before));
		if (!(inherited instanceof Game) || !(before instanceof Object)
			|| Object.prototype instanceof Object || Object.create(null) instanceof Object) throw 0;
		Game.prototype = {};
		if (before instanceof Game || !(new Game() instanceof Game) || 1 instanceof Game) throw 0;
		Game.prototype = null;
		try { before instanceof Game; } catch (err) {
			if (err instanceof TypeError && err instanceof Error && !(err instanceof RangeError)) throw 42;
		}
	";
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn in_distinguishes_missing_properties_from_undefined_values_and_holes() {
	let source = "
		const base = { inherited: undefined };
		const child = Object.create(base);
		const sparse = [10, , 30];
		const dense = [...sparse];
		if (!('inherited' in child) || ('missing' in child) || !(0 in sparse)
			|| 1 in sparse || !('1' in dense) || !('push' in sparse) || !('length' in sparse)) throw 0;
		child.false = undefined;
		if (!(false in child) || 'constructor' in Object.create(null)) throw 0;
		try { 'length' in 'text'; } catch (err) { if (err instanceof TypeError) throw 42; }
	";
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn own_property_queries_and_reflect_has_use_the_correct_lookup_scope() {
	let source = "
		const parent = { shared: undefined };
		const child = Object.create(parent);
		child.local = undefined;
		child.undefined = 0;
		const array = [undefined, , 0];
		Object.defineProperty(child, 'hidden', { value: 42 });
		if (Object.hasOwn(child, 'shared') || !Reflect.has(child, 'shared') || !Object.hasOwn(child, 'local')
			|| !child.hasOwnProperty() || !child.hasOwnProperty('hidden') || child.propertyIsEnumerable('hidden')
			|| !child.propertyIsEnumerable('local') || !Object.prototype.hasOwnProperty.call(array, 0)
			|| Object.prototype.hasOwnProperty.call(array, 1) || !Object.prototype.propertyIsEnumerable.call('🎮', 1)
			|| !Object.hasOwn(child) || !Object.hasOwn(array, 'length') || Object.hasOwn(array, 'push')
			|| !Object.hasOwn(array, 0) || Object.hasOwn(array, 1) || !Object.hasOwn('🎮', 1)
			|| Object.hasOwn('🎮', 2) || !Object.hasOwn('🎮', 'length') || Object.hasOwn(3, 'value')) throw 0;
		try { Reflect.has('text', 'length'); } catch (err) { if (err instanceof TypeError) throw 42; }
	";
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn object_prototype_conversion_uses_the_explicit_receiver() {
	let source = "
		const tag = Object.prototype.toString;
		const object = { answer: 42 };
		const boxed = Object.prototype.valueOf.call('🎮');
		if (tag() !== '[object Undefined]' || tag.call(null) !== '[object Null]'
			|| tag.call(true) !== '[object Boolean]' || tag.call(42) !== '[object Number]') throw 1;
		if (tag.call(boxed) !== '[object String]' || typeof boxed !== 'object'
			|| Object.getOwnPropertyDescriptor(boxed, 'length').value !== 2) throw 2;
		if (tag.call([]) !== '[object Array]' || tag.call(() => 0) !== '[object Function]'
			|| tag.call(async () => 0) !== '[object AsyncFunction]') throw 3;
		if (tag.call(new Float16Array(1)) !== '[object Float16Array]'
			|| tag.call(new ArrayBuffer(1)) !== '[object ArrayBuffer]'
			|| tag.call(new Date(0)) !== '[object Date]' || tag.call(new TypeError()) !== '[object Error]') throw 4;
		if (tag.call(Promise.resolve()) !== '[object Promise]' || tag.call(Math) !== '[object Math]'
			|| tag.call(Reflect) !== '[object Reflect]' || tag.call(JSON) !== '[object JSON]') throw 5;
		if (object.toString() !== '[object Object]' || object.valueOf() !== object
			|| Object.prototype.valueOf.call(boxed) !== boxed) throw 6;
		try { Object.prototype.valueOf.call(null); } catch (error) {
			if (error instanceof TypeError) throw object.answer;
		}
	";
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn prototype_queries_visit_inherited_objects_and_check_receiver_order() {
	let source = "
		const root = Object.prototype;
		const first = Object.create(null);
		const middle = Object.create(first);
		const last = Object.create(middle);
		const check = root.isPrototypeOf;
		if (check.call(null, 0) || check.call('value', last)
			|| !check.call(first, last) || check.call(last, first)
			|| root.isPrototypeOf(last) || !root.isPrototypeOf(Math)
			|| !root.isPrototypeOf(function () {})
			|| !Array.prototype.isPrototypeOf([])
			|| Reflect.getPrototypeOf(last) !== middle || Reflect.getPrototypeOf(first) !== null
			|| Reflect.getPrototypeOf(Array) !== Function.prototype
			|| Reflect.getPrototypeOf([]) !== Array.prototype
			|| Reflect.getPrototypeOf(Math) !== root) throw 0;
		try { Reflect.getPrototypeOf('value'); throw 1; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { check.call(null, {}); }
		catch (error) { if (error instanceof TypeError) throw 42; }
	";
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn bound_functions_define_name_and_length_with_spec_coercion_and_lookup() {
	let source = r#"
		function target(a, b, c) {}
		Object.defineProperty(target, 'name', {value: 'target'});
		const bound = target.bind({}, 1);
		const length = Object.getOwnPropertyDescriptor(bound, 'length');
		const name = Object.getOwnPropertyDescriptor(bound, 'name');
		if (length.value !== 2 || length.writable || length.enumerable || !length.configurable ||
		    name.value !== 'bound target' || name.writable || name.enumerable || !name.configurable ||
		    !Object.hasOwn(bound, 'length') || !Object.hasOwn(bound, 'name')) throw 1;
		if (bound.bind().name !== 'bound bound target' ||
		    target.bind().bind().length !== 3 ||
		    Function.prototype.bind.name !== 'bind' || Function.prototype.bind.length !== 1) throw 2;

		for (const [value, expected] of [
			[2147483648, 2147483647],
			[Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER - 1],
			[Infinity, Infinity],
			[-Infinity, 0],
			[NaN, 0],
			[3.66, 2],
			[-0.77, 0],
			['3', 0],
			[new Number(3), 0],
			[undefined, 0],
		]) {
			const fn = function () {};
			Object.defineProperty(fn, 'length', {value});
			const b = fn.bind(null, 1);
			if (b.length !== expected) throw 3;
			const d = Object.getOwnPropertyDescriptor(b, 'length');
			if (d.value !== expected || d.writable || d.enumerable || !d.configurable) throw 4;
		}

		const log = [];
		const accessor = function () {};
		Object.defineProperty(accessor, 'length', {
			configurable: true,
			get() { log.push('length'); return 5; },
		});
		Object.defineProperty(accessor, 'name', {
			configurable: true,
			get() { log.push('name'); return 42; },
		});
		const accessorBound = accessor.bind(null, 1, 2);
		if (accessorBound.length !== 3 || accessorBound.name !== 'bound ' ||
		    log.join(',') !== 'length,name') throw 6;

		const boom = function () {};
		Object.defineProperty(boom, 'name', {get() { throw 7; }});
		try { boom.bind(); throw 8; } catch (error) { if (error !== 7) throw error; }

		const proxyLog = [];
		const proxyTarget = function (a) {};
		const proxy = new Proxy(proxyTarget, {
			getOwnPropertyDescriptor(t, key) {
				proxyLog.push('own:' + key);
				if (key === 'length') return undefined;
				return Object.getOwnPropertyDescriptor(t, key);
			},
			get(t, key) {
				proxyLog.push('get:' + key);
				if (key === 'length') throw 9;
				if (key === 'name') return 'proxy';
				return t[key];
			},
		});
		const proxyBound = Function.prototype.bind.call(proxy, null, 1);
		if (proxyBound.length !== 0 || proxyBound.name !== 'bound proxy' ||
		    proxyLog.join(',') !== 'own:length,get:name') throw 10;

		const {proxy: caller, revoke} = Proxy.revocable(function () {}, {});
		revoke();
		try { Function.prototype.bind.call(caller); throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	let mut memory = [0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let mut result = StepStatus::BudgetExhausted;
	for _ in 0..2000 {
		result = interpreter.step(1000);
		if result != StepStatus::BudgetExhausted {
			break;
		}
	}
	assert_eq!(
		result,
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn bound_metadata_reads_resume_through_getters_and_proxies_across_snapshots() {
	let source = r#"
		const order = [];
		const target = function (a, b, c) {};
		const proxy = new Proxy(target, {
			getOwnPropertyDescriptor(t, key) {
				order.push('own:' + key);
				return Object.getOwnPropertyDescriptor(t, key);
			},
			get(t, key) {
				order.push('get:' + key);
				if (key === 'name') return 'p';
				return t[key];
			},
		});
		const first = Function.prototype.bind.call(proxy, {x: 1}, 2);
		const second = first.bind({x: 100}, 3);
		if (first.name !== 'bound p' || first.length !== 2 ||
		    second.name !== 'bound bound p' || second.length !== 1 ||
		    order.join(',') !== 'own:length,get:length,get:name') throw 2;
		throw 42;
	"#;
	let mut memory = [0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1500 {
		let status = interpreter.step(19);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected, "boundary {boundary}");
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("bound metadata did not finish");
}

#[test]
fn bound_functions_prepend_arguments_and_preserve_construction_after_restore() {
	let source = "
		function total(first, second, third) {
			return this.base + first + second + third;
		}
		const first = total.bind({base: 1}, 10);
		const second = Function.prototype.bind.call(first, {base: 900}, 12);
		if (second(19) !== 42 || second.call({base: 900}, 19) !== 42
			|| Reflect.apply(second, undefined, [19]) !== 42
			|| Math.max.bind(null, 20, 42)(10) !== 42
			|| first === total || first === second
			|| !(second instanceof Function) || Object.getPrototypeOf(second) !== Function.prototype) throw 1;
		const receiver = {};
		function Box(first, second) { this.total = first + second; }
		const BoundBox = Box.bind(receiver, 20);
		BoundBox.info = 4;
		const box = new BoundBox(22);
		if (BoundBox.info !== 4 || receiver.total !== undefined || Object.hasOwn(BoundBox, 'prototype')
			|| Object.getPrototypeOf(box) !== Box.prototype || !(box instanceof Box)
			|| !(box instanceof BoundBox) || box.total !== 42) throw 2;
		const boundArrow = (a => a).bind(null, box.total);
		try { new boundArrow(); } catch (error) {
			if (error instanceof TypeError) throw await Promise.resolve().then(boundArrow);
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
	panic!("bound calls did not finish");
}

#[test]
fn callable_function_prototype_is_shared_by_guest_and_builtin_functions() {
	let source = "
		const proto = Function.prototype;
		function read(n) { return this.value + n; }
		if (typeof proto !== 'function' || proto() !== undefined
			|| Object.getPrototypeOf(proto) !== Object.prototype
			|| Object.getPrototypeOf(read) !== proto || Object.getPrototypeOf(Math.random) !== proto
			|| Object.getPrototypeOf(Object) !== proto || proto instanceof Function
			|| !(read instanceof Function) || !(Math.random instanceof Function)
			|| !(read instanceof Object) || proto.constructor !== Function) throw 1;
		const name = Object.getOwnPropertyDescriptor(proto, 'name');
		if (name.value !== '' || name.writable || name.enumerable || !name.configurable
			|| proto.length !== 0 || Object.hasOwn(read, 'call') || !('call' in read)
			|| read.call !== proto.call || proto.call.call(read, {value: 40}, 2) !== 42) throw 2;
		proto.extra = function () { return this === read; };
		if (!read.extra()) throw 3;
		try { new proto(); } catch (error) {
			if (error instanceof TypeError) throw 42;
		}
	";
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn builtin_functions_read_inherited_function_prototype_properties() {
	let mut memory = vec![0; 128 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
			const toString = Function.prototype.toString;
			if (Object.toString !== toString || Array.toString !== toString ||
			    String.toString !== toString || Object.hasOwnProperty !== Object.prototype.hasOwnProperty ||
			    Object.valueOf !== Object.prototype.valueOf ||
			    Object.toString.call(Object) !== toString.call(Object)) throw 1;
			if (Object.name !== 'Object' || Object.length !== 1 ||
			    Array.name !== 'Array' || Array.length !== 1 ||
			    String.name !== 'String' || String.length !== 1) throw 2;
			let calls = 0;
			Object.defineProperty(Function.prototype, 'probe', {
				configurable: true,
				get() { calls++; return this; },
			});
			if (Object.probe !== Object || Array.probe !== Array || calls !== 2) throw 3;
			delete Function.prototype.probe;
			if ('probe' in Object || Object.probe !== undefined) throw 4;
			throw 42;
		"#,
		)
		.unwrap();
	for boundary in 0..1000 {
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
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("builtin function property reads did not finish");
}

#[test]
fn callable_builtins_do_not_inherit_function_prototype_name_or_length() {
	let source = r#"
		const proto = Function.prototype;
		const callables = [
			WeakRef, FinalizationRegistry, eval, Object.keys,
			Array.prototype.push, Function.prototype.call,
		];
		for (const callable of callables) {
			if (!Object.prototype.hasOwnProperty.call(callable, 'name') &&
			    callable.name === proto.name) throw 1;
			if (!Object.prototype.hasOwnProperty.call(callable, 'length') &&
			    callable.length === proto.length) throw 2;
		}
		if (Object.name !== 'Object' || Object.length !== 1 ||
		    Array.name !== 'Array' || Array.length !== 1 ||
		    String.name !== 'String' || String.length !== 1) throw 3;
		throw 42;
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..20_000 {
		let status = interpreter.step(1);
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
	panic!("callable builtin metadata did not finish");
}

#[test]
fn apply_reads_array_like_arguments_with_an_explicit_receiver_across_snapshots()
{
	let source = "
		function add(first, second, third) {
			if (second !== undefined) throw 1;
			return this.offset + first + third;
		}
		const receiver = {offset: 12};
		const inherited = Object.create({length: '3.9', 0: 10});
		inherited[2] = 20;
		const sparse = [10, , 20];
		if (add.apply(receiver, inherited) !== 42
			|| Reflect.apply(add, receiver, sparse) !== 42
			|| Function.prototype.apply.call(add, receiver, inherited) !== 42
			|| Math.max.apply(null, [10, 42, 20]) !== 42) throw 2;
		sparse.push(30);
		const view = new Int16Array(2);
		view[0] = 20;
		view[1] = 22;
		const sum = Reflect.apply((a, b) => a + b, null, view);
		const units = Function.prototype.apply.call((a, b) => a + b, null, new String('🎮'));
		if (sum !== 42 || units !== '🎮'
			|| (function () { return this; }).apply(42, null) !== 42
			|| (function (x) { return x; }).apply(null) !== undefined) throw 3;
		try { Reflect.apply(add, receiver, null); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { add.apply(receiver, '12'); throw 5; }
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
	panic!("apply did not finish");
}

#[test]
fn string_conversion_and_prototype_methods_use_primitive_and_boxed_receivers() {
	let source = "
		if (String() !== '' || String(undefined) !== 'undefined' || String(null) !== 'null'
			|| String(true) !== 'true' || String(-0) !== '0' || String(1e21) !== '1e+21'
			|| String(Object('🎮')) !== '🎮' || String.prototype.valueOf() !== '') throw 1;
		const boxed = new String('🎮');
		if (!(boxed instanceof String) || !(boxed instanceof Object) || '🎮' instanceof String
			|| boxed.length !== 2 || boxed[1] !== '\\uDFAE' || boxed['toString']() !== '🎮'
			|| Object.getPrototypeOf('') !== String.prototype
			|| Object.getPrototypeOf(boxed) !== String.prototype
			|| Object.getPrototypeOf(String.prototype) !== Object.prototype) throw 2;
		String.prototype.receiver = function () { return typeof this; };
		const inherited = Object.create(String.prototype);
		if (!(inherited instanceof String) || 'x'.constructor !== String
			|| 'x'.receiver() !== 'string' || boxed.receiver() !== 'object'
			|| 'x'.toString() !== 'x' || String.prototype.valueOf.call('hi') !== 'hi') throw 3;
		try { inherited.valueOf(); } catch (error) {
			if (error instanceof TypeError) throw 42;
		}
	";
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn boxed_string_indices_are_read_only_and_survive_resuming_lookup() {
	let source = "
		const boxed = Object('abcdefghijklmnopqrstuvwxyz01234567890123456789🎮');
		if (boxed.length !== 48 || boxed['length'] !== 48 || boxed[46] !== '\\uD83C'
			|| boxed['47'] !== '\\uDFAE' || !('46' in boxed) || !Reflect.has(boxed, 'length')) throw 1;
		if (!Reflect.defineProperty(boxed, 46, {value: '\\uD83C', enumerable: true})
			|| !Reflect.defineProperty(boxed, 'length', {value: 48})
			|| Reflect.defineProperty(boxed, 46, {value: '\\uDFAE'})
			|| Reflect.defineProperty(boxed, 46, {get: undefined})
			|| Reflect.defineProperty(boxed, 47, {enumerable: false})
			|| Reflect.defineProperty(boxed, 'length', {writable: true})) throw 2;
		try { boxed[46] = 'x'; throw 3; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { boxed.length = 0; throw 4; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		boxed[48] = 42;
		if (boxed.length === 48 && boxed[48] === 42) throw 42;
	";
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	let capture = |interpreter: Interpreter<'_>| {
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		snapshot
	};
	for boundary in 0..2000 {
		let status = interpreter.step(11);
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
	panic!("boxed string operations did not finish");
}

#[test]
fn object_keys_orders_indices_before_insertion_order_and_survives_snapshots() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("const base = {hidden: 1};
		const value = Object.create(base);
		value.b = 1; value[9] = 1; value['04'] = 1; value[2] = 1;
		value['a long property name across several source chunks'] = 1; value.b = 8;
		Object.defineProperty(value, 'hidden', {value: 42});
		const keys = Object.keys(value);
		const names = Object.getOwnPropertyNames(value);
		const sparse = [42, , 12]; sparse.extra = 1;
		const array = Object.keys(sparse);
		const units = Object.keys('🎮');
		if (keys.length === 5 && keys[0] === '2' && keys[1] === '9' && keys[2] === 'b' && keys[3] === '04'
			&& keys[4] === 'a long property name across several source chunks' && array.length === 3
			&& array[0] === '0' && array[1] === '2' && array[2] === 'extra' && units.length === 2
			&& units[0] === '0' && units[1] === '1' && Object.keys(Object.prototype).length === 0
			&& names.length === 6 && names[0] === '2' && names[5] === 'hidden') throw 42;").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1000 {
		let status = interpreter.step(11);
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
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("object key enumeration did not finish");
}

#[test]
fn own_property_names_include_array_and_string_length_and_class_methods() {
	let source = "
		const array = [, 42];
		array.label = 'sparse';
		const keys = Object.getOwnPropertyNames(array);
		if (keys.length !== 3 || keys[0] !== '1' || keys[1] !== 'length' || keys[2] !== 'label') throw 1;
		const charKeys = Object.getOwnPropertyNames('🎮');
		if (charKeys.length !== 3 || charKeys[0] !== '0' || charKeys[1] !== '1' || charKeys[2] !== 'length') throw 2;
		const boxed = Object('🎮');
		boxed[3] = 0;
		boxed.extra = true;
		const boxKeys = Object.getOwnPropertyNames(boxed);
		if (boxKeys.length !== 5 || boxKeys[2] !== '3' || boxKeys[3] !== 'length' || boxKeys[4] !== 'extra') throw 3;
		class C { method() {} }
		const methods = Object.getOwnPropertyNames(C.prototype);
		const classNames = Object.getOwnPropertyNames(C);
		let hasPrototype = false;
		for (let i = 0; i < classNames.length; i++) {
			if (classNames[i] === 'prototype') hasPrototype = true;
		}
		if (methods.length === 2 && methods[0] === 'constructor' && methods[1] === 'method'
			&& hasPrototype) throw 42;
	";
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn descriptors_report_ordinary_class_array_and_string_attributes() {
	let source = "
		const obj = {value: 42};
		const ordinary = Object.getOwnPropertyDescriptor(obj, 'value');
		const length = Reflect.getOwnPropertyDescriptor([42], 'length');
		const character = Object.getOwnPropertyDescriptor('🎮', 1);
		class C { read() { return 42; } }
		const method = Object.getOwnPropertyDescriptor(C.prototype, 'read');
		const prototype = Object.getOwnPropertyDescriptor(C, 'prototype');
		if (ordinary.value === 42 && ordinary.writable && ordinary.enumerable && ordinary.configurable
			&& length.value === 1 && length.writable && !length.enumerable && !length.configurable
			&& character.value === '\\uDFae' && !character.writable && character.enumerable && !character.configurable
			&& method.writable && !method.enumerable && method.configurable && method.value === C.prototype.read
			&& prototype.value === C.prototype && !prototype.writable && !prototype.enumerable && !prototype.configurable
			&& Reflect.getOwnPropertyDescriptor(obj, 'constructor') === undefined) throw ordinary.value;
	";
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn data_definitions_default_attributes_and_preserve_restricted_values() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("const parent = {};
		if (Object.defineProperty(parent, 'locked', {value: 'a long value across several chunks for SameValue comparison'}) !== parent) throw 0;
		if (!Reflect.defineProperty(parent, 'locked', {value: 'a long value across several chunks for SameValue comparison'})
			|| Reflect.defineProperty(parent, 'locked', {value: 'a long value across several chunks for SameValue comparisoo'})
			|| Reflect.defineProperty(parent, 'locked', {writable: true}) || Reflect.defineProperty(parent, 'locked', {enumerable: true})) throw 0;
		const child = Object.create(parent);
		try { child.locked = 1; throw 0; } catch (err) { if (!(err instanceof TypeError)) throw 0; }
		const flags = Object.getOwnPropertyDescriptor(parent, 'locked');
		if (flags.enumerable || flags.writable || flags.configurable || Object.hasOwn(child, 'locked') || Object.keys(parent).length !== 0) throw 0;
		const options = Object.create({enumerable: true, value: 42, writable: true});
		Object.defineProperty(child, 'answer', options);
		if (Object.keys(child)[0] === 'answer') throw child.answer;").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1000 {
		let status = interpreter.step(9);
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
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("property definition did not finish");
}

#[test]
fn non_extensible_objects_reject_new_properties_and_prototype_changes() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("const parent = { inherited: 0 };
		const child = Object.create(parent); child.value = 40;
		if (Object.preventExtensions(child) !== child || Object.isExtensible(child)
			|| Reflect.defineProperty(child, 'new', {value: 0}) || Reflect.setPrototypeOf(child, null)
			|| !Reflect.setPrototypeOf(child, parent)) throw 0;
		try { child.inherited = 0; throw 0; } catch (err) { if (!(err instanceof TypeError)) throw err; }
		const array = [12]; if (!Reflect.preventExtensions(array) || Reflect.isExtensible(array)) throw 0;
		array[0] = 2;
		try { array[1] = 0; throw 0; } catch (err) { if (!(err instanceof TypeError)) throw err; }
		try { array.push(0); throw 0; } catch (err) { if (!(err instanceof TypeError)) throw err; }
		if (array.push() === 1 && Object.preventExtensions(null) === null && !Object.isExtensible(42)) throw child.value + array[0];").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1000 {
		let status = interpreter.step(17);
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
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("extensibility test did not finish");
}

#[test]
fn proxy_extensibility_and_revocation_survive_snapshots() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		if (Proxy.name !== 'Proxy' || Proxy.length !== 2 ||
		    Object.getPrototypeOf(Proxy) !== Function.prototype ||
		    Object.hasOwn(Proxy, 'prototype') ||
		    typeof new Proxy(() => 0, {}) !== 'function') throw 1;
		let effects = '';
		const target = {};
		const handler = {
			get isExtensible() {
				effects += 'g';
				return function (value) {
					if (this !== handler || value !== target) throw 2;
					effects += 'q';
					return Reflect.isExtensible(value);
				};
			},
			preventExtensions(value) {
				if (this !== handler || value !== target) throw 3;
				effects += 'p';
				return Reflect.preventExtensions(value);
			}
		};
		const proxy = new Proxy(target, handler);
		const outer = new Proxy(proxy, { isExtensible: null });
		if (!Reflect.isExtensible(outer) || Object.preventExtensions(outer) !== outer ||
		    Object.isExtensible(proxy) || Object.isExtensible(target) || effects !== 'gqpgq') throw 4;
		const refused = new Proxy({}, {preventExtensions() { return 0; }});
		if (Reflect.preventExtensions(refused)) throw 5;
		const invalid = new Proxy({}, { isExtensible() { return false; },
			preventExtensions() { return {}; } });
		for (const action of [() => Object.preventExtensions(refused),
			() => Reflect.isExtensible(invalid), () => Reflect.preventExtensions(invalid),
			() => new Proxy(null, {}), () => Proxy({}, {}), () => new Proxy({}, 1)]) {
			try { action(); throw 6; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		const revocable = Proxy.revocable(target, {
			get isExtensible() {
				revocable.revoke();
				return () => false;
			}
		});
		if (Object.keys(revocable).join(',') !== 'proxy,revoke' ||
		    revocable.revoke.length !== 0 || revocable.revoke.name !== '' ||
		    Reflect.isExtensible(revocable.proxy)) throw 7;
		revocable.revoke();
		try { Reflect.preventExtensions(revocable.proxy); } catch (error) {
			if (error instanceof TypeError) throw 42;
		}
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..2000 {
		let status = interpreter.step(23);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy extensibility test did not finish");
}

#[test]
fn proxy_property_reads_preserve_receivers_and_enforce_target_invariants() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		let events = '';
		const symbol = Symbol();
		const target = { get identity() { return this; } };
		Object.defineProperties(target, {
			fixed: { value: 'iced' },
			zero: { value: -0 },
			writeOnly: { set(value) {} }
		});
		const transparent = new Proxy(target, { get: null });
		const receiver = {};
		if (transparent.identity !== transparent ||
		    Reflect.get(transparent, 'identity', receiver) !== receiver) throw 1;
		const original = {
			get get() {
				events += 'g';
				return function (object, key, custom) {
					if (this !== handler || object !== target) throw 2;
					events += 'c';
					switch (key) {
						case symbol: return custom;
						case 'fixed': return 'ic' + 'ed';
						case 'zero': return 0;
						case 'writeOnly': return 1;
						case 'member': return function () { return this; };
					}
				};
			}
		};
		const handler = new Proxy(original, { get(object, key, custom) {
			events += 'h';
			return Reflect.get(object, key, custom);
		}});
		const proxy = new Proxy(target, handler);
		if (proxy[symbol] !== proxy || Reflect.get(proxy, symbol, receiver) !== receiver ||
		    proxy.fixed !== 'iced' || proxy.member() !== proxy) throw 3;
		for (const key of ['zero', 'writeOnly']) {
			try { proxy[key]; throw 4; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		if (events !== 'hgchgchgchgchgchgc') throw 5;
		const revoked = Proxy.revocable(target, {});
		revoked.revoke();
		const reason = {};
		try { Reflect.get(revoked.proxy, { toString() { throw reason; } }); }
		catch (error) { if (error !== reason) throw 6; }
		try { revoked.proxy.fixed; }
		catch (error) { if (error instanceof TypeError) throw 42; }
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..2000 {
		let status = interpreter.step(29);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy property reads did not finish");
}

#[test]
fn proxy_calls_and_construction_resume_traps_and_keep_new_target() {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const assert = (result, code) => { if (!result) throw code; };
		let events = '';
		const receiver = { name: 'receiver' };
		function target(...args) { return this.name + ':' + args.join(','); }
		const application = {
			get apply() {
				events += 'g';
				return function (original, actualThis, args) {
					events += 'a';
					assert(this === application && original === target && actualThis === receiver, 10);
					assert(Array.isArray(args) && args.length === 30 && args[0] === 1 && args[29] === 30, 11);
					return Reflect.apply(original, actualThis, args);
				};
			}
		};
		const callable = new Proxy(new Proxy(target, application), { apply: null });
		receiver.invoke = callable;
		const input = [
			1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
			11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
			21, 22, 23, 24, 25, 26, 27, 28, 29, 30
		];
		const expected = 'receiver:' + input.join(',');
		assert(receiver.invoke(...input) === expected, 22);
		assert(callable.call(receiver, ...input) === expected, 23);
		assert(Reflect.apply(callable, receiver, input) === expected, 24);
		let revocable;
		const revokedHandler = { get apply() { events += 'r'; revocable.revoke(); } };
		revocable = Proxy.revocable(target, revokedHandler);
		assert(revocable.proxy.call(receiver, 6) === 'receiver:6', 28);
		try { Reflect.apply(revocable.proxy, receiver, []); throw 1; }
		catch (e) { assert(e instanceof TypeError, 30); }
		const marker = {};
		function Constructor(first) { this.first = first; this.calledWith = new.target; }
		const construction = {
			construct(original, args, newTarget) {
				events += 'c';
				assert(this === construction && original === Constructor, 36);
				assert(Array.isArray(args) && args.join(',') === '8,9', 37);
				assert(newTarget === Custom, 38);
				return marker;
			}
		};
		const constructing = new Proxy(Constructor, construction);
		function Custom() {}
		assert(Reflect.construct(constructing, [8, 9], Custom) === marker, 44);
		const wrapping = new Proxy(Constructor, {
			get(original, key, actualReceiver) {
				events += 'p';
				assert(original === Constructor && key === 'prototype' && actualReceiver === wrapping, 48);
				return marker;
			}
		});
		const output = new wrapping(42);
		assert(output.first === 42 && output.calledWith === wrapping, 53);
		assert(Object.getPrototypeOf(output) === marker, 54);
		const fallback = Reflect.construct(new Proxy(new Proxy(Constructor, {}), {}), [7], Custom);
		assert(fallback.first === 7 && fallback.calledWith === Custom, 56);
		assert(Object.getPrototypeOf(fallback) === Custom.prototype, 57);
		try { new (new Proxy(Constructor, { construct() { return 2; } }))(); throw 1; }
		catch (e) { assert(e instanceof TypeError, 59); }
		const failure = {};
		try { new (new Proxy(Constructor, { get construct() { throw failure; } }))(); throw 1; }
		catch (e) { assert(e === failure, 62); }
		assert(events === 'gagagarcp', 63);
		const tracked = new Proxy(Constructor, { construct(original, args, newTarget) {
			assert(newTarget === Derived && args[0] === 4, 39);
			return Reflect.construct(original, args, newTarget);
		}});
		class Derived extends tracked {}
		const derived = new Derived(4);
		assert(derived.first === 4 && derived.calledWith === Derived, 40);
		assert(Object.getPrototypeOf(derived) === Derived.prototype, 41);
		const object = Reflect.construct(Object, [], wrapping);
		assert(Object.getPrototypeOf(object) === marker, 64);
		const revokedWithDefault = Proxy.revocable(Constructor, {
			get(original, key) {
				assert(original === Constructor && key === 'prototype', 65);
				revokedWithDefault.revoke();
			}
		});
		try { new revokedWithDefault.proxy(); throw 66; }
		catch (error) { assert(error instanceof TypeError, 67); }
		const revokedWithPrototype = Proxy.revocable(Constructor, {
			get() {
				revokedWithPrototype.revoke();
				return marker;
			}
		});
		const revived = new revokedWithPrototype.proxy(81);
		assert(revived.first === 81 && Object.getPrototypeOf(revived) === marker, 68);
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..2400 {
		let status = interpreter.step(23);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy invocation did not finish");
}

#[test]
fn proxy_prototype_traps_preserve_forwarding_and_invariants_across_snapshots() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const originalPrototype = {};
		const reportedPrototype = {};
		const target = Object.create(originalPrototype);
		let trace = '';
		const handler = {
			get getPrototypeOf() {
				trace += 'g';
				return function (object) {
					check(this === handler && object === target, 1);
					trace += 'r';
					return reportedPrototype;
				};
			},
			setPrototypeOf(object, value) {
				check(this === handler && object === target && value === reportedPrototype, 2);
				trace += 's';
				return true;
			}
		};
		const proxy = new Proxy(target, handler);
		check(Object.getPrototypeOf(proxy) === reportedPrototype, 3);
		check(Reflect.getPrototypeOf(proxy) === reportedPrototype, 4);
		check(Reflect.setPrototypeOf(proxy, reportedPrototype), 5);
		check(Object.setPrototypeOf(proxy, reportedPrototype) === proxy, 6);
		check(Object.getPrototypeOf(target) === originalPrototype, 7);
		Object.preventExtensions(target);
		try { Object.getPrototypeOf(proxy); throw 8; }
		catch (error) { check(error instanceof TypeError, 9); }
		try { Reflect.setPrototypeOf(proxy, reportedPrototype); throw 10; }
		catch (error) { check(error instanceof TypeError, 11); }
		check(trace === 'grgrssgrs', 12);
		const transparent = new Proxy(new Proxy(target, {}), {
			getPrototypeOf: undefined, setPrototypeOf: null,
		});
		check(Reflect.getPrototypeOf(transparent) === originalPrototype, 13);
		check(Object.setPrototypeOf(transparent, originalPrototype) === transparent, 14);
		check(!Reflect.setPrototypeOf(transparent, reportedPrototype), 15);
		try { Object.setPrototypeOf(transparent, reportedPrototype); throw 16; }
		catch (error) { check(error instanceof TypeError, 17); }
		const reject = new Proxy(target, { setPrototypeOf() { return 0; } });
		check(!Reflect.setPrototypeOf(reject, null), 18);
		try { Object.setPrototypeOf(reject, null); throw 19; }
		catch (error) { check(error instanceof TypeError, 20); }
		try { Reflect.getPrototypeOf(new Proxy({}, { getPrototypeOf() { return 1; } })); throw 21; }
		catch (error) { check(error instanceof TypeError, 22); }
		const nullBase = Object.create(null);
		const matching = new Proxy(Object.preventExtensions(nullBase), {
			getPrototypeOf() { return null; }
		});
		check(Reflect.getPrototypeOf(matching) === null, 23);
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..2000 {
		let status = interpreter.step(23);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy prototype operations did not finish");
}

#[test]
fn proxy_prototype_walk_resumes_and_propagates_trap_errors() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		function Constructor() {}
		const desired = Constructor.prototype;
		const target = {};
		let trace = '';
		const outer = new Proxy(target, { getPrototypeOf() {
			trace += 'o';
			return inner;
		}});
		const inner = new Proxy({}, { getPrototypeOf() {
			trace += 'i';
			return Object.create(desired);
		}});
		check(outer instanceof Constructor, 1);
		check(desired.isPrototypeOf(outer), 2);
		check(!(outer instanceof Array), 3);
		check(trace === 'oioioi', 4);
		Object.preventExtensions(target);
		try { outer instanceof Constructor; throw 5; }
		catch (error) { check(error instanceof TypeError, 6); }
		try { desired.isPrototypeOf(outer); throw 7; }
		catch (error) { check(error instanceof TypeError, 8); }
		const detached = new Proxy({}, { getPrototypeOf() { return null; } });
		check(!(detached instanceof Object), 9);
		throw 42;
	"#,
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..1500 {
		let status = interpreter.step(23);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy prototype walk did not finish");
}

#[test]
fn proxy_membership_and_deletion_resume_and_enforce_target_invariants() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const symbol = Symbol();
		const target = { kept: 2, removing: 4, [symbol]: 8 };
		Object.defineProperty(target, 'fixed', { value: 16 });
		let trace = '';
		const handler = {
			get has() {
				trace += 'g';
				return function (object, key) {
					check(this === handler && object === target, 1);
					trace += 'h';
					return key === symbol;
				};
			},
			deleteProperty(object, key) {
				check(this === handler && object === target, 2);
				trace += 'd';
				if (key === 'removing') return Reflect.deleteProperty(object, key);
				return key !== symbol;
			}
		};
		const proxy = new Proxy(target, handler);
		check(symbol in proxy, 3);
		check(!Reflect.has(proxy, 'kept'), 4);
		check(delete proxy.removing && !Reflect.has(target, 'removing'), 5);
		check(!Reflect.deleteProperty(proxy, symbol), 6);
		try { delete proxy[symbol]; throw 7; }
		catch (error) { check(error instanceof TypeError, 8); }
		try { 'fixed' in proxy; throw 9; }
		catch (error) { check(error instanceof TypeError, 10); }
		try { Reflect.deleteProperty(proxy, 'fixed'); throw 11; }
		catch (error) { check(error instanceof TypeError, 12); }
		Object.preventExtensions(target);
		try { Reflect.has(proxy, 'kept'); throw 13; }
		catch (error) { check(error instanceof TypeError, 14); }
		try { delete proxy.kept; throw 15; }
		catch (error) { check(error instanceof TypeError, 16); }
		check(delete proxy.missing && !('missing' in proxy), 17);
		check(trace === 'ghghdddghdghddgh', 18);
		const transparent = new Proxy(new Proxy(target, {}), { has: null, deleteProperty: null });
		check('kept' in transparent && !Reflect.deleteProperty(transparent, 'fixed'), 19);
		check(delete transparent[symbol], 20);
		const revocable = Proxy.revocable({}, {});
		revocable.revoke();
		const reason = {};
		try { Reflect.has(revocable.proxy, { toString() { throw reason; } }); throw 21; }
		catch (error) { check(error === reason, 22); }
		try { delete revocable.proxy.foo; throw 23; }
		catch (error) { check(error instanceof TypeError, 24); }
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..2200 {
		let status = interpreter.step(23);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy membership and deletion did not finish");
}

#[test]
fn proxy_descriptors_observe_field_order_and_resume_nested_invariants() {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const target = {};
		Object.defineProperty(target, 'frozen', { value: 'iced' });
		Object.preventExtensions(target);
		let trace = '';
		const inner = new Proxy(target, {
			getOwnPropertyDescriptor(object, key) {
				trace += 'target:' + key + ';';
				return Reflect.getOwnPropertyDescriptor(object, key);
			},
			isExtensible(object) {
				trace += 'extensible;';
				return Reflect.isExtensible(object);
			}
		});
		const report = new Proxy({ value: 'ic' + 'ed' }, {
			has(object, key) {
				trace += 'has:' + key + ';';
				return Reflect.has(object, key);
			},
			get(object, key, receiver) {
				trace += 'get:' + key + ';';
				return Reflect.get(object, key, receiver);
			}
		});
		const handler = { getOwnPropertyDescriptor(object, key) {
			check(object === inner && this === handler, 1);
			trace += 'report:' + key + ';';
			return key === 'frozen' ? report : undefined;
		}};
		const proxy = new Proxy(inner, handler);
		const result = Reflect.getOwnPropertyDescriptor(proxy, 'frozen');
		check(result.value === 'iced' && result.writable === false, 2);
		check(result.enumerable === false && result.configurable === false, 3);
		check(Object.getPrototypeOf(result) === Object.prototype, 4);
		check(trace === 'report:frozen;target:frozen;extensible;has:enumerable;has:configurable;' +
			'has:value;get:value;has:writable;has:get;has:set;', 5);
		check(Object.hasOwn(proxy, 'frozen'), 6);
		check(Object.prototype.hasOwnProperty.call(proxy, 'frozen'), 7);
		check(!Object.prototype.propertyIsEnumerable.call(proxy, 'frozen'), 8);
		check(!Object.hasOwn(proxy, 'missing'), 9);
		const brokenRead = new Proxy(inner, { get() { return false; } });
		try { brokenRead.frozen; throw 10; }
		catch (error) { check(error instanceof TypeError, 11); }
		const counterfeit = new Proxy(target, { getOwnPropertyDescriptor() { return { value: 'other' }; } });
		try { Object.getOwnPropertyDescriptor(counterfeit, 'frozen'); throw 12; }
		catch (error) { check(error instanceof TypeError, 13); }
		const brokenAccessor = new Proxy({}, { getOwnPropertyDescriptor() { return { get: 3, configurable: true }; } });
		try { Object.getOwnPropertyDescriptor(brokenAccessor, 'absent'); throw 14; }
		catch (error) { check(error instanceof TypeError, 15); }
		const madeUp = new Proxy({}, { getOwnPropertyDescriptor() { return { value: 42, configurable: true, enumerable: true }; } });
		check(Object.prototype.propertyIsEnumerable.call(madeUp, 'key'), 16);
		check(Reflect.getOwnPropertyDescriptor(madeUp, 'key').value === 42, 17);
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..2600 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy own-property descriptor did not finish");
}

#[test]
fn proxy_set_traps_preserve_receivers_and_fixed_properties_after_restore() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const symbol = Symbol();
		const target = {};
		Object.defineProperties(target, {
			fixed: { value: 'iced' },
			zero: { value: -0 },
			readOnly: { get() { return 1; } }
		});
		let events = '';
		const handler = { get set() {
			events += 'g';
			return function (object, key, value, receiver) {
				check(this === handler && object === target, 1);
				events += 's';
				if (key === symbol) {
					check((receiver === explicit || receiver === proxy) && value === 42, 2);
					return { accepted: true };
				}
				return key !== 'rejected';
			};
		}};
		const inner = new Proxy(target, handler);
		const proxy = new Proxy(inner, { set: null });
		const explicit = {};
		check(Reflect.set(proxy, symbol, 42, explicit), 3);
		check((proxy[symbol] = 42) === 42, 4);
		check(proxy[symbol] === undefined, 5);
		check(!Reflect.set(proxy, 'rejected', 2), 6);
		try { proxy.rejected = 2; throw 7; }
		catch (error) { check(error instanceof TypeError, 8); }
		check(Reflect.set(proxy, 'fixed', 'ic' + 'ed'), 9);
		for (const [key, value] of [['fixed', 'else'], ['zero', 0], ['readOnly', 2]]) {
			try { Reflect.set(proxy, key, value); throw 10; }
			catch (error) { check(error instanceof TypeError, 11); }
		}
		check(events === 'gsgsgsgsgsgsgsgs', 12);
		const forwarding = new Proxy(target, {});
		check(Reflect.set(forwarding, 'ordinary', 9, explicit), 13);
		check(explicit.ordinary === 9 && target.ordinary === undefined, 14);
		const revoked = Proxy.revocable({}, {});
		revoked.revoke();
		const reason = {};
		try { Reflect.set(revoked.proxy, { toString() { throw reason; } }, 2); throw 15; }
		catch (error) { check(error === reason, 16); }
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..2400 {
		let status = interpreter.step(29);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy property assignment did not finish");
}

#[test]
fn transparent_proxy_writes_define_on_the_receiver_and_resume_descriptor_reads()
{
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const target = { existing: 1 };
		const observed = [];
		const handler = {
			getOwnPropertyDescriptor(object, key) {
				observed.push('own:' + key);
				return Reflect.getOwnPropertyDescriptor(object, key);
			},
			defineProperty(object, key, descriptor) {
				check(this === handler && object === target && Object.getPrototypeOf(descriptor) === Object.prototype, 1);
				observed.push('define:' + key + ':' + Object.keys(descriptor).join(','));
				if (key === 'ignored') return false;
				return Reflect.defineProperty(object, key, descriptor);
			}
		};
		const proxy = new Proxy(new Proxy(target, handler), { set: null, defineProperty: null });
		check((proxy.existing = 2) === 2, 2);
		check((proxy['new'] = 3) === 3, 3);
		check(target.existing === 2 && target.new === 3, 4);
		check(observed.slice(0, 4).join(';') ===
			'own:existing;define:existing:value;own:new;define:new:value,writable,enumerable,configurable', 5);
		check(!Reflect.defineProperty(proxy, 'ignored', {value: 7}), 6);
		try { Object.defineProperty(proxy, 'ignored', {value: 7}); throw 7; }
		catch (error) { check(error instanceof TypeError, 8); }
		let conversion = '';
		const options = new Proxy({ value: 42, configurable: true }, {
			has(object, key) { conversion += 'h' + key[0]; return Reflect.has(object, key); },
			get(object, key, receiver) { conversion += 'g' + key[0]; return Reflect.get(object, key, receiver); }
		});
		check(Object.defineProperty(proxy, 'specified', options) === proxy && target.specified === 42, 9);
		check(conversion === 'hehcgchvgvhwhghs', 10);
		const ordinary = {};
		Object.defineProperty(ordinary, 'specified', options);
		check(ordinary.specified === 42, 11);
		const fabricated = new Proxy(Object.preventExtensions({}), {
			defineProperty() { return true; }
		});
		try { Reflect.defineProperty(fabricated, 'forbidden', { value: 1 }); throw 12; }
		catch (error) { check(error instanceof TypeError, 13); }
		let converted = false;
		const revocable = Proxy.revocable({}, {});
		try {
			Reflect.defineProperty(revocable.proxy, 'item', { get value() {
				converted = true;
				revocable.revoke();
				return 1;
			}});
			throw 14;
		} catch (error) { check(error instanceof TypeError && converted, 15); }
		const setterTarget = { set field(value) { check(this === setterProxy && value === 29, 16); } };
		const setterProxy = new Proxy(setterTarget, {});
		setterProxy.field = 29;
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..3200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy property definition did not finish");
}

#[test]
fn proxy_own_keys_resume_array_like_reads_validation_and_filtering() {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const symbol = Symbol();
		const target = { omitted: 1 };
		Object.defineProperty(target, 'fixed', { value: 2 });
		let order = '';
		const handler = {
			ownKeys(object) {
				check(this === handler && object === target, 1);
				order += 't';
				return {
					get length() { order += 'l'; return 3; },
					get 0() { order += '0'; return symbol; },
					get 1() { order += '1'; return 'added'; },
					get 2() { order += '2'; return 'fixed'; }
				};
			},
			getOwnPropertyDescriptor(object, key) {
				if (key === 'added') return { value: 5, configurable: true, enumerable: true };
				return Reflect.getOwnPropertyDescriptor(object, key);
			}
		};
		const proxy = new Proxy(new Proxy(target, handler), { ownKeys: null });
		const keys = Reflect.ownKeys(proxy);
		check(keys.length === 3 && keys[0] === symbol && keys[1] === 'added' && keys[2] === 'fixed', 2);
		check(order === 'tl012', 3);
		check(Object.getOwnPropertyNames(proxy).join(',') === 'added,fixed', 4);
		check(Object.getOwnPropertySymbols(proxy)[0] === symbol, 5);
		check(Object.keys(proxy).join(',') === 'added', 6);
		Object.preventExtensions(target);
		try { Reflect.ownKeys(proxy); throw 7; }
		catch (error) { check(error instanceof TypeError, 8); }
		const duplicate = new Proxy({}, { ownKeys() { return ['iced', 'ic' + 'ed']; } });
		try { Reflect.ownKeys(duplicate); throw 9; }
		catch (error) { check(error instanceof TypeError, 10); }
		const missing = new Proxy(target, { ownKeys() { return ['unrelated', 'omitted']; } });
		try { Reflect.ownKeys(missing); throw 11; }
		catch (error) { check(error instanceof TypeError, 12); }
		const invalid = new Proxy({}, { ownKeys() { return {length: 1, 0: 7}; } });
		try { Reflect.ownKeys(invalid); throw 13; }
		catch (error) { check(error instanceof TypeError, 14); }
		const empty = new Proxy({}, { ownKeys() { return {}; } });
		check(Reflect.ownKeys(empty).length === 0, 15);
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..3200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy own-key enumeration did not finish");
}

#[test]
fn json_stringify_resumes_ordinary_proxy_key_enumeration_and_traps() {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const s = Symbol('s');
		const target = { a: 1, b: 2, [s]: 4 };
		Object.defineProperty(target, 'hidden', { value: 3, enumerable: false });
		const log = [];
		const handler = {
			ownKeys(t) {
				check(this === handler && t === target, 1);
				log.push('ownKeys');
				return ['hidden', 'b', 'a', s];
			},
			getOwnPropertyDescriptor(t, key) {
				check(this === handler && t === target, 2);
				log.push('gopd:' + String(key));
				return Reflect.getOwnPropertyDescriptor(t, key);
			},
			get(t, key, receiver) {
				check(this === handler && t === target && receiver === proxy, 3);
				log.push('get:' + String(key));
				return Reflect.get(t, key, receiver);
			}
		};
		const proxy = new Proxy(target, handler);
		check(JSON.stringify(proxy) === '{"b":2,"a":1}', 4);
		const expected = 'get:toJSON,ownKeys,gopd:hidden,gopd:b,gopd:a,get:b,get:a';
		check(log.join(',') === expected, 5);
		const nested = new Proxy({ x: [new Proxy({ y: 3 }, {})] }, {});
		check(JSON.stringify({ p: nested }) === '{"p":{"x":[{"y":3}]}}', 6);
		const ownKeysError = new Error('ownKeys');
		try {
			JSON.stringify(new Proxy({ a: 1 }, { ownKeys() { throw ownKeysError; } }));
			throw 7;
		} catch (error) { check(error === ownKeysError, 8); }
		const descriptorError = new Error('descriptor');
		try {
			JSON.stringify(new Proxy({ a: 1 }, { getOwnPropertyDescriptor() { throw descriptorError; } }));
			throw 9;
		} catch (error) { check(error === descriptorError, 10); }
		const getError = new Error('get');
		try {
			JSON.stringify(new Proxy({ a: 1 }, { get() { throw getError; } }));
			throw 11;
		} catch (error) { check(error === getError, 12); }
		try {
			JSON.stringify(new Proxy({}, { ownKeys() { return ['x', 'x']; } }));
			throw 13;
		} catch (error) { check(error instanceof TypeError, 14); }
		const fixed = {};
		Object.defineProperty(fixed, 'fixed', { value: 1, configurable: false });
		try {
			JSON.stringify(new Proxy(fixed, { ownKeys() { return []; } }));
			throw 15;
		} catch (error) { check(error instanceof TypeError, 16); }
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..5000 {
		let status = interpreter.step(13);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("JSON.stringify proxy serialization did not finish");
}

#[test]
fn json_stringify_resumes_proxy_array_values_with_length_and_index_traps() {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const log = [];
		const target = [1, 2];
		const proxy = new Proxy(target, {
			get(t, key, receiver) {
				log.push('get:' + String(key));
				return Reflect.get(t, key, receiver);
			},
			getOwnPropertyDescriptor(t, key) {
				log.push('gopd:' + String(key));
				return Reflect.getOwnPropertyDescriptor(t, key);
			},
			ownKeys(t) { log.push('ownKeys'); return Reflect.ownKeys(t); }
		});
		check(JSON.stringify(proxy) === '[1,2]', 1);
		check(log.join(',') === 'get:toJSON,get:length,get:0,get:1', 2);
		const custom = new Proxy([], {
			get(_t, key) { if (key === 'length') return 2; return Number(key); }
		});
		check(JSON.stringify(custom) === '[0,1]', 3);
		check(JSON.stringify([[new Proxy(new Proxy(custom, {}), {})]]) === '[[[0,1]]]', 4);
		check(JSON.stringify(proxy, null, 2) === '[\n  1,\n  2\n]', 5);
		check(JSON.stringify({ a: new Proxy([{ x: 1 }], {}) }) === '{"a":[{"x":1}]}', 6);
		const lengthError = new Error('length');
		try {
			JSON.stringify(new Proxy([], { get(_t, k) { if (k === 'length') throw lengthError; } }));
			throw 7;
		} catch (error) { check(error === lengthError, 8); }
		const indexError = new Error('index');
		try {
			JSON.stringify({ key: new Proxy([1], {
				get(t, k, r) { if (k === '0') throw indexError; return Reflect.get(t, k, r); }
			}) });
			throw 9;
		} catch (error) { check(error === indexError, 10); }
		const conversionError = new Error('primitive');
		try {
			JSON.stringify(new Proxy([], {
				get(_t, k) { if (k === 'length') return { valueOf() { throw conversionError; } }; }
			}));
			throw 11;
		} catch (error) { check(error === conversionError, 12); }
		const revoked = Proxy.revocable([1], {});
		revoked.revoke();
		try { JSON.stringify(revoked.proxy); throw 13; }
		catch (error) { check(error instanceof TypeError, 14); }
		const innerRevoked = Proxy.revocable([1], {});
		const outer = new Proxy(innerRevoked.proxy, {});
		innerRevoked.revoke();
		try { JSON.stringify(outer); throw 15; }
		catch (error) { check(error instanceof TypeError, 16); }
		const cyclicTarget = [];
		const cyclic = new Proxy(cyclicTarget, {});
		cyclicTarget.push(cyclic);
		try { JSON.stringify(cyclic); throw 17; }
		catch (error) { check(error instanceof TypeError, 18); }
		check(JSON.stringify(new Proxy({ a: 1 }, {})) === '{"a":1}', 19);
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..6000 {
		let status = interpreter.step(13);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("JSON.stringify proxy array serialization did not finish");
}

#[test]
fn for_in_resumes_proxy_own_keys_and_walks_proxy_prototypes() {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		const symbol = Symbol();
		const seen = [];
		const target = { first: 1, [symbol]: 2 };
		Object.defineProperty(target, 'hidden', { value: 4 });
		const parentTarget = { first: 0, hidden: 1, gone: 2, last: 3 };
		const parent = new Proxy(parentTarget, {
			ownKeys(object) { seen.push('parent keys'); return Reflect.ownKeys(object); },
			getOwnPropertyDescriptor(object, key) {
				seen.push('parent ' + key);
				return Reflect.getOwnPropertyDescriptor(object, key);
			}
		});
		const proxy = new Proxy(target, {
			ownKeys() {
				seen.push('keys');
				return ['first', 'hidden', 'gone', symbol];
			},
			getOwnPropertyDescriptor(object, key) {
				seen.push('own ' + key);
				return Reflect.getOwnPropertyDescriptor(object, key);
			},
			getPrototypeOf() { seen.push('get proto'); return parent; }
		});
		const collected = [];
		for (const key in proxy) collected.push(key);
		check(collected.join(',') === 'first,gone,last', 1);
		check(seen.includes('keys') && seen.includes('own first') && seen.includes('get proto') && seen.includes('parent keys') && seen.includes('parent gone'), 2);
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..2400 {
		let status = interpreter.step(23);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Proxy for-in iteration did not finish");
}

#[test]
fn inherited_proxy_operations_preserve_the_receiver_across_snapshots() {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(r#"
		const check = (ok, stage) => { if (!ok) throw stage; };
		let symbolReads = 0;
		const cold = Object.create(new Proxy({}, {
			get(_, key) {
				check(typeof key === 'symbol', 22);
				return ++symbolReads === 1 ? () => 'cold' : 'Cold';
			}
		}));
		check(String(cold) === 'cold', 23);
		check(Object.prototype.toString.call(cold) === '[object Cold]' && symbolReads === 2, 24);
		const target = {};
		const calls = [];
		const handler = {
		  get(object, key, receiver) {
		    check(object === target && this === handler, 1);
		    calls.push([key, receiver]);
		    if (key === Symbol.toPrimitive) return function (hint) {
		      check(this === child && hint === 'string', 2);
		      return 'converted';
		    };
		    if (key === Symbol.toStringTag) return 'Inherited';
		    if (key === 'method') return function () { return this; };
		    if (key === '0') return receiver;
		    if (key === 'value') return 42;
		  },
		  has(object, key) {
		    check(object === target && this === handler, 3);
		    return key === 'value' || key === '0';
		  },
		  set(object, key, value, receiver) {
		    check(object === target && this === handler, 4);
		    calls.push([key, receiver]);
		    return Reflect.set(object, key, value, receiver);
		  }
		};
		const proxy = new Proxy(target, handler);
		const child = Object.create(proxy);
		const explicit = {};
		check(Object.getPrototypeOf(child) === proxy, 5);
		check(child.value === 42 && child['value'] === 42 && child.method() === child, 6);
		check(Reflect.get(child, '0', explicit) === explicit && child[0] === child, 7);
		check('value' in child && Reflect.has(child, 0) && !('absent' in child), 8);
		child.named = 11;
		child[1] = 12;
		check(Reflect.set(child, 'isExplicit', 13, explicit), 9);
		check(child.named === 11 && child[1] === 12 && explicit.isExplicit === 13, 10);
		check(calls[0][1] === child && calls[3][1] === explicit, 11);
		check(String(child) === 'converted', 12);
		check(Object.prototype.toString.call(child) === '[object Inherited]', 13);
		const array = new Array(1);
		check(Object.setPrototypeOf(array, proxy) === array, 14);
		check(array[0] === array && 0 in array, 15);
		check(Array.prototype.values.call(array).next().value === array, 16);
		const otherKinds = [new ArrayBuffer(8), new Uint8Array(4), Promise.resolve(0)];
		for (const value of otherKinds) {
		  check(Object.setPrototypeOf(value, proxy) === value, 20);
		  check(value.value === 42 && Object.getPrototypeOf(value) === proxy, 21);
		}
		const descriptor = Object.create(proxy);
		const result = Object.defineProperty({}, 'value', descriptor);
		check(result.value === 42, 17);
		const revocable = Proxy.revocable({}, {});
		const revokedChild = Object.create(revocable.proxy);
		revocable.revoke();
		try { revokedChild.value; throw 18; }
		catch (error) { check(error instanceof TypeError, 19); }
		throw 42;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..2200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("Inherited Proxy operations did not finish");
}

#[test]
fn sealing_and_freezing_update_own_descriptors_across_snapshots() {
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"
		let effects = 0;
		const key = Symbol('key');
		const parent = { inherited: 900 };
		const object = Object.create(parent);
		Object.defineProperty(object, 'access', {
			configurable: true, enumerable: true,
			get() { return effects; }, set(value) { effects = value; }
		});
		object[key] = 900;
		Object.defineProperty(object, 'hidden', {writable: true, value: 0});
		Object.preventExtensions(object);
		if (Object.isSealed(object) || Object.seal(object) !== object ||
		    !Object.isSealed(object) || Object.isFrozen(object) ||
		    Reflect.deleteProperty(object, key)) throw 1;
		object[key] = 20;
		object.hidden = 10;
		if (Object.freeze(object) !== object || !Object.isFrozen(object) ||
		    Object.isExtensible(object) || effects !== 0 ||
		    Reflect.defineProperty(object, key, {value: 900}) ||
		    Object.getOwnPropertyDescriptor(object, 'hidden').writable ||
		    !Object.isExtensible(parent)) throw 2;
		object.access = 5;
		const values = [1, , 2]; values.extra = 4;
		Object.seal(values); values[2] = 3;
		if (Object.isFrozen(values) || !Object.isSealed(values)) throw 3;
		Object.freeze(values);
		if (!Object.isFrozen(values) ||
		    Object.getOwnPropertyDescriptor(values, 'length').writable ||
		    Object.getOwnPropertyDescriptor(values, 'extra').writable ||
		    Reflect.deleteProperty(values, 0) || 1 in values) throw 4;
		try { values.push(); throw 5; }
		catch (error) { if (error.constructor !== TypeError) throw error; }
		if (Object.freeze(7) === 7 && Object.seal(null) === null &&
		    Object.isFrozen(undefined) && Object.isSealed(key))
			throw object[key] + object.hidden + object.access + values[2] + values.extra;
	",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(37);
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
	panic!("object integrity operations did not finish");
}

#[test]
fn freezing_a_constructor_makes_its_lazy_prototype_read_only() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("
		function C(n) { this.n = n; }
		Object.seal(C);
		if (!Object.isSealed(C) || Object.isFrozen(C)) throw 1;
		Object.freeze(C);
		if (!Object.isFrozen(C) || Object.getOwnPropertyDescriptor(C, 'prototype').writable)
			throw 2;
		try { C.prototype = {}; throw 3; }
		catch (error) { if (error.constructor !== TypeError) throw error; }
		C.prototype.extra = 2;
		const instance = new C(40);
		if (instance instanceof C) throw instance.n + instance.extra;
	").unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn deletion_unlinks_configurable_properties_and_keeps_array_length() {
	for source in [
		"const parent = {a: 42}; const own = Object.create(parent); own.a = 0; own.b = 0; own.c = 0; own.d = 0;
		 if (!delete own.a || !Reflect.deleteProperty(own, 'd') || !delete (own['c'])) throw 0;
		 own.e = 0; const keys = Object.keys(own);
		 if (keys.length === 2 && keys[0] === 'b' && keys[1] === 'e' && !Object.hasOwn(own, 'a')) throw own.a;",
		"const a = [10, 0, 32]; if (!delete a[1] || (1 in a) || a.length !== 3 || Reflect.deleteProperty(a, 'length')) throw 0;
		 a[1] = 0; if (Reflect.deleteProperty(a, 0) && Reflect.deleteProperty(a, 2) && a.length === 3 && 1 in a) throw 42;",
		"const object = {}; Object.defineProperty(object, 'fixed', {value: 42});
		 if (Reflect.deleteProperty(object, 'fixed')) throw 0; try { delete object.fixed; } catch (err) { if (err instanceof TypeError) throw object.fixed; }",
		"let hit = 0; function f() { hit = 42; return {}; } if (delete f()) throw hit;",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(drive(&mut interpreter), StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))), "{source}");
	}
	for source in ["let x; delete x;", "let x; delete ((x));"] {
		let mut memory = [0; 64 * 1024];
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
fn prototype_mutation_rejects_cycles_and_restores_during_the_check() {
	let source = "
		const target = {};
		const before = Reflect.getPrototypeOf(target);
		const chain = Object.create(Object.create(Object.create(target)));
		if (Reflect.setPrototypeOf(target, chain) || Reflect.getPrototypeOf(target) !== before) throw 0;
		if (Reflect.setPrototypeOf(Object.prototype, {}) || Object.setPrototypeOf(6, null) !== 6) throw 0;
		const base = Object.create(null);
		base.read = function () { return this.value; };
		target.value = 42;
		if (Object.setPrototypeOf(target, base) !== target || Reflect.getPrototypeOf(target) !== base) throw 0;
		if (Object.setPrototypeOf(new Number(1), null) instanceof Object) throw 0;
		try { Object.setPrototypeOf(base, target); } catch (err) {
			if (err instanceof TypeError && Reflect.getPrototypeOf(base) === null) throw target.read();
		}
	";
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..500 {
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
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("prototype mutation did not finish");
}

#[test]
fn object_literals_support_shorthand_and_methods_with_strict_receivers() {
	for source in [
		"const n = 41; const obj = { n, read(step) { return this.n + step; } }; throw obj.read(1);",
		"const obj = { n: 40, 'a b'(delta) { return this.n + delta; } }; throw obj['a b'](2);",
		"let computed = 0; function key() { computed++; return 'read'; } const obj = { n: 41, [key()]() { return this.n; } }; throw obj.read() + computed;",
		"const n = 42; const key = 'run'; const obj = { n, async [key]() { await 0; return this.n; } }; throw await obj.run();",
		"const obj = { n: 42, async 'read'() { return await this.n; } }; throw await obj.read();",
		"const async = 42; throw ({ async }).async;",
		"throw ({ async() { return 42; } }).async();",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}",
		);
	}
	for invalid in [
		"const obj = { async\nread() {} };",
		"const obj = { async read: 42 };",
		"const obj = { 'read' + 'more': 42 };",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(invalid).unwrap();
		assert!(matches!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Syntax { .. })
		));
	}
}

#[test]
fn call_overrides_strict_method_receivers_and_preserves_arrow_receivers() {
	for source in [
		"const obj = { value: 900, read(a, b) { return this.value + a + b; } }; throw obj.read['call']({value: 30}, 10, 2);",
		"function who() { return this; } if (who.call() === undefined && who.call(null) === null && who.call(false) === false) throw who.call(42);",
		"const obj = { value: 42, make() { return () => this.value; } }; const arrow = obj.make(); throw arrow.call({value: 0});",
		"async function read(n) { await 0; return this.value + n; } throw await read.call({ value: 20 }, 22);",
		"function read(n) { return this.value + n; } throw read.call.call(read, {value: 20}, 22);",
		"const target = []; const source = []; source.push['call'](target, 42); if (source.length === 0) throw target[0];",
		"throw Math.max.call(null, 10, 42, 2);",
		"const n = 900; globalThis.n = 42; throw eval.call(null, '\"use strict\"; n;');",
		"function f() {} const call = f.call; try { call(null); } catch (err) { if (err instanceof TypeError) throw 42; }",
		"function f() {} try { new f.call(null); } catch (err) { if (err instanceof TypeError) throw 42; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn object_is_compares_same_values_and_resumes_string_comparisons() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let long = "å😀".repeat(25);
	interpreter
		.start_module(&format!(
			"const value = {{}}; throw Object.is(NaN, 0 / 0) && !Object.is(0, -0) &&
			 Object.is(value, value) && !Object.is(value, {{}}) &&
			 Object.is() && Object.is('{long}', '{long}') && !Object['is']('a', 'b');"
		))
		.unwrap();
	let expected =
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)));
	for _ in 0..500 {
		let status = interpreter.step(19);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &image).unwrap();
		assert_eq!(drive(&mut restored), expected);
	}
	panic!("Object.is did not finish");
}

#[test]
fn computed_primitive_keys_use_string_property_names() {
	for source in [
		"const obj = { 1: 40, 2(delta) { return this[1] + delta; } }; throw obj[2](2);",
		"const obj = { [-0]: 20, [null]: 10, [true]: 12 }; throw obj['0'] + obj[null] + obj[true];",
		"const obj = {}; obj[new Number(2)] = 42; throw obj[2];",
		"const arr = [1, 2, 3]; arr['length'] = 2; arr[-1] = 40; if (arr[2] === undefined) throw arr['length'] + arr['-1'];",
		"const arr = []; arr['push'](40); arr['tag'] = 2; throw arr[0] + arr.tag;",
		"throw '😀'['length'] + 40;",
		"const obj = { async 42() { return await 42; } }; throw await obj[42]();",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}",
		);
	}
}

#[test]
fn ordinary_objects_keep_identity_and_properties_at_snapshot_boundaries() {
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(
		r#"const key = "value"; const o = { value: 1, ["va" + "lue"]: 40, "": 0, "a\u0062": 2 }; const p = { inner: o, }; p.inner[key] = p.inner.value + p.inner["ab"]; o["self"] = o; if (o.self === p.inner) throw o.value + o[""];"#,
	).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1500 {
		if boundary % 11 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at boundary {boundary}: {error:?}")
				});
			assert_eq!(drive(&mut restored), expected, "boundary {boundary}");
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
fn quoted_and_computed_function_properties_are_ordinary_data_properties() {
	let mut bytes = [0; 48 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(r#"const fn = () => 0; const name = "output"; fn[name] = 42; throw fn.output;"#).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);

	let mut malformed = Interpreter::new(&mut bytes).unwrap();
	malformed
		.start_module(r#"const object = { "a" + "b": 42 };"#)
		.unwrap();
	assert!(matches!(
		drive(&mut malformed),
		StepStatus::Failed(ScriptError::Syntax { .. })
	));
}

#[test]
fn guest_objects_pass_through_hosts_with_their_identity_intact() {
	struct Context {
		handle: ObjectHandle,
		calls: u32,
	}
	fn round_trip(
		context: &mut Context,
		frame: NativeFrame<'_, '_>,
	) -> NativeStep {
		assert!(frame.argument_is_object(0, context.handle));
		context.calls += 1;
		NativeStep {
			action: NativeAction::ReturnObject(context.handle),
			work: NonZeroU64::MIN,
		}
	}

	let bindings = [NativeBinding {
		id: BindingId(1),
		max_step_work: NonZeroU64::MIN,
		step: round_trip,
	}];
	let key = SnapshotKey(0x0123_4567_89ab_cdef);
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"export const object = { result: 41 };",
		)
		.unwrap();
	assert_eq!(drive(&mut interpreter), StepStatus::Complete);
	let HostValue::Object(handle) = interpreter
		.module_export(ModuleId(1), "object")
		.unwrap()
		.unwrap()
	else {
		panic!("expected an object");
	};
	interpreter.register_snapshot_object(key, handle).unwrap();
	interpreter
		.define_native("roundTrip", BindingId(1))
		.unwrap();
	interpreter
		.define_global("saved", HostValue::Object(handle))
		.unwrap();
	interpreter
		.define_global("one", HostValue::Primitive(Value::Number(1.0)))
		.unwrap();
	interpreter.release(handle).unwrap();
	assert_eq!(
		interpreter.define_global("expired", HostValue::Object(handle)),
		Err(DefineNativeError::InvalidHandle)
	);
	while interpreter.collect_step() != Collection::Complete {}

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored = Interpreter::restore(&mut other, &snapshot).unwrap();
	let handle = restored.snapshot_object(key).unwrap().unwrap();
	let HostValue::Object(exported) = restored
		.module_export(ModuleId(1), "object")
		.unwrap()
		.unwrap()
	else {
		panic!("expected an object");
	};
	assert!(restored.same_object(handle, exported).unwrap());

	restored.start_module("const again = roundTrip(saved); again.result = again.result + one; if (again === saved) throw saved.result;").unwrap();
	let mut context = Context { handle, calls: 0 };
	assert_eq!(
		restored.step_with(10_000, &mut context, &bindings),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(context.calls, 1);
}

#[test]
fn bulk_property_definitions_collect_live_descriptors_before_applying_them() {
	let source = r#"
		const key = Symbol('key');
		const target = { a: 1 };
		let log = '';
		const properties = {
			get a() {
				log += 'a;';
				delete properties.deleted;
				properties.added = { value: 7 };
				return {
					get enumerable() { log += 'enum;'; return true; },
					get value() { if (target.a !== 1) throw 1; return 40; },
					writable: true,
					configurable: true
				};
			},
			deleted: { value: 2 },
			get [key]() {
				log += 'symbol;';
				if (target.a !== 1) throw 2;
				return { get() { return this.a + 2; }, enumerable: true };
			}
		};
		Object.defineProperty(properties, 'hidden', { get() { throw 3; } });
		if (Object.defineProperties(target, properties) !== target || target[key] !== 42
			|| target.a !== 40 || log !== 'a;enum;symbol;' || Object.hasOwn(target, 'deleted')
			|| Object.hasOwn(target, 'hidden') || Object.hasOwn(target, 'added')) throw 4;
		try { Object.defineProperties(target, { a: { value: 9 }, b: { get: false } }); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (target.a !== 40) throw 6;
		try { Object.defineProperties(target, { a: { value: 9 }, b: 0 }); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (target.a !== 40) throw 8;
		if (Object.defineProperties(target, 123) !== target || Object.defineProperties(target, key) !== target) throw 9;
		try { Object.defineProperties(target, 'x'); throw 10; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		Object.preventExtensions(target);
		try { Object.defineProperties(target, { a: { value: 42 }, blocked: { value: 0 } }); throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const proto = { inherited: 2 };
		let reads = 0;
		const child = Object.create(proto, {
			[key]: { get() { return this.own + this.inherited; } },
			get own() { reads++; return { value: 40, enumerable: true }; }
		});
		if (Object.getPrototypeOf(child) !== proto || child[key] !== target.a || reads !== 1
			|| Object.keys(child).join() !== 'own') throw 12;
		const bare = Object.create(null, { value: { value: child[key] } });
		if (Object.getPrototypeOf(bare) !== null || Object.keys(bare).length !== 0
			|| Object.getPrototypeOf(Object.create(proto, undefined)) !== proto) throw 13;
		try { Object.create(proto, null); throw 14; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { Object.create(1, { get x() { throw 15; } }); throw 16; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw bare.value;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..700 {
		let status = interpreter.step(37);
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
	panic!("bulk property definition did not finish");
}

#[test]
fn own_descriptors_include_hidden_and_symbol_keys_without_calling_getters() {
	let source = r#"
		const key = Symbol('method');
		const original = Object.create({ inherited: 1 });
		let reads = 0;
		Object.defineProperties(original, {
			hidden: { value: 40 },
			[key]: { get() { reads++; return this.hidden + 2; }, configurable: true },
			['__proto__']: { value: 5, enumerable: true }
		});
		const descriptors = Object.getOwnPropertyDescriptors(original);
		if (reads !== 0 || descriptors.inherited !== undefined
			|| Object.getPrototypeOf(descriptors) !== Object.prototype
			|| descriptors['__proto__'].value !== 5) throw 1;
		if (descriptors.hidden.value !== 40 || descriptors.hidden.writable
			|| descriptors.hidden.enumerable || descriptors.hidden.configurable) throw 2;
		const method = descriptors[key];
		if (method.set !== undefined || Object.hasOwn(method, 'value') || method.enumerable
			|| !method.configurable || method.get.call(original) !== 42 || reads !== 1) throw 3;
		const keys = Reflect.ownKeys(descriptors);
		if (keys.length !== 3 || keys[0] !== 'hidden' || keys[1] !== '__proto__' || keys[2] !== key) throw 4;
		const units = Object.getOwnPropertyDescriptors('🎮');
		if (units.length.writable || units.length.value !== 2
			|| units[0].value + units[1].value !== '🎮' || !units[1].enumerable) throw 5;
		if (Reflect.ownKeys(Object.getOwnPropertyDescriptors(key)).length !== 0) throw 6;
		try { Object.getOwnPropertyDescriptors(null); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..600 {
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
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("own property enumeration did not finish");
}

#[test]
fn object_assign_resumes_source_getters_and_target_setters_in_key_order() {
	let source = r#"
		const key = Symbol('key');
		let log = '';
		const target = Object.create({
			set a(value) {
				if (this !== target) throw 1;
				log += 'set;';
				this.total = value;
			}
		});
		const from = {
			get a() { log += 'a;'; delete from.deleted; return 40; },
			deleted: 1,
			get [key]() { log += 'symbol;'; return 2; },
			get 20() { log += '20;'; return 20; },
			get 2() { log += '2;'; return 2; }
		};
		Object.defineProperty(from, 'hidden', { get() { throw 2; } });
		if (Object.assign(target, null, from, undefined, { after: 1 }) !== target
			|| log !== '2;20;a;set;symbol;' || Object.hasOwn(target, 'deleted')
			|| Object.hasOwn(target, 'hidden') || Object.hasOwn(target, 'a')
			|| target.after !== 1 || target.total + target[key] !== 42) throw 3;
		const boxed = Object.assign(1, '🎮');
		if (typeof boxed !== 'object' || boxed[0] + boxed[1] !== '🎮') throw 4;
		const data = {};
		Object.defineProperty(data, 'blocked', { value: 0 });
		try {
			Object.assign(data, { first: 42, blocked: 1, get later() { throw 5; } });
			throw 6;
		} catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (data.first !== 42 || data.blocked !== 0) throw 7;
		try { Object.assign(null, from); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw data.first;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..600 {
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
	panic!("object assignment did not finish");
}

#[test]
fn object_spread_creates_data_properties_and_keeps_getter_progress() {
	let source = r#"
		const key = Symbol('key');
		let log = '';
		const source = {
			get a() { log += 'a;'; delete source.deleted; return 40; },
			deleted: 1,
			get [key]() { log += 'symbol;'; return 2; },
			['__proto__']: 8
		};
		Object.defineProperty(source, 'hidden', { value: 1 });
		const clone = {
			set a(value) { throw 1; },
			before: (log += 'before;'),
			...null,
			...undefined,
			...5,
			...source,
			...'🎮',
			after: (log += 'after;'),
		};
		if (log !== 'before;a;symbol;after;' || clone.a + clone[key] !== 42
			|| Object.hasOwn(clone, 'hidden') || Object.hasOwn(clone, 'deleted')
			|| clone[0] + clone[1] !== '🎮' || clone['__proto__'] !== 8
			|| Object.getPrototypeOf(clone) !== Object.prototype) throw 2;
		const descriptor = Object.getOwnPropertyDescriptor(clone, 'a');
		if (!descriptor.writable || !descriptor.enumerable || !descriptor.configurable
			|| descriptor.value !== 40 || Object.hasOwn(descriptor, 'set')) throw 3;
		const replaced = { ...clone, a: 41 };
		if (replaced.a !== 41 || clone.a !== 40) throw 4;
		try {
			const ignored = { ...{ get x() { throw 5; } }, after: (log += 'failed;') };
			throw 6;
		} catch (error) {
			if (error !== 5 || log !== 'before;a;symbol;after;') throw error;
		}
		throw 42;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..650 {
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
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("object spread did not finish");
}
#[test]
fn object_and_array_builtin_method_metadata_has_own_name_and_length_descriptors()
 {
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
			function check(owner, key, expectedName, expectedLength) {
				const method = owner[key];
				if (method.name !== expectedName || method.length !== expectedLength) throw 2;
				const name = Object.getOwnPropertyDescriptor(method, 'name');
				const length = Object.getOwnPropertyDescriptor(method, 'length');
				if (!name || name.value !== expectedName || name.writable ||
				    name.enumerable || !name.configurable) throw 3;
				if (!length || length.value !== expectedLength || length.writable ||
				    length.enumerable || !length.configurable) throw 4;
			}
			if (Function.prototype.name !== '') throw 1;
			check(Object, 'is', 'is', 2);
			check(Object, 'getPrototypeOf', 'getPrototypeOf', 1);
			check(Object, 'setPrototypeOf', 'setPrototypeOf', 2);
			check(Object, 'hasOwn', 'hasOwn', 2);
			check(Object, 'keys', 'keys', 1);
			check(Object, 'getOwnPropertyNames', 'getOwnPropertyNames', 1);
			check(Object, 'defineProperty', 'defineProperty', 3);
			check(Object, 'preventExtensions', 'preventExtensions', 1);
			check(Object, 'isExtensible', 'isExtensible', 1);
			check(Object, 'getOwnPropertyDescriptor', 'getOwnPropertyDescriptor', 2);
			check(Object.prototype, 'hasOwnProperty', 'hasOwnProperty', 1);
			check(Object.prototype, 'isPrototypeOf', 'isPrototypeOf', 1);
			check(Object.prototype, 'propertyIsEnumerable', 'propertyIsEnumerable', 1);
			check(Object.prototype, 'valueOf', 'valueOf', 0);
			check(Array, 'isArray', 'isArray', 1);
			check(Array.prototype, 'pop', 'pop', 0);
			check(Array.prototype, 'push', 'push', 1);
			check(Uint8Array.prototype, 'set', 'set', 1);
			check(Uint8Array.prototype, 'slice', 'slice', 2);
			check(Uint8Array.prototype, 'subarray', 'subarray', 2);
			throw 42;
		"#,
		)
		.unwrap();
	for boundary in 0..1200 {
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
	panic!("builtin method metadata checks did not finish");
}

#[test]
fn object_literal_proto_semantics_resume_across_snapshots() {
	let source = r#"
		const proto = { inherited: 40 };
		const object = { __proto__: proto, own: 2 };
		if (Object.getPrototypeOf(object) !== proto || object.inherited !== 40 ||
		    object.own !== 2 || Object.hasOwn(object, '__proto__')) throw 1;
		const nullProto = { '__proto__': null };
		if (Object.getPrototypeOf(nullProto) !== null ||
		    Object.hasOwn(nullProto, '__proto__')) throw 2;
		let log = '';
		const side = { __proto__: (log += 'value;', proto), after: (log += 'after;', 1) };
		if (log !== 'value;after;' || Object.getPrototypeOf(side) !== proto ||
		    side.after !== 1) throw 3;
		const primitive = { __proto__: 42, after: 1 };
		if (Object.getPrototypeOf(primitive) !== Object.prototype ||
		    Object.hasOwn(primitive, '__proto__') || primitive.after !== 1) throw 4;
		const computed = { __proto__: proto, ['__proto__']: 8 };
		if (Object.getPrototypeOf(computed) !== proto ||
		    !Object.hasOwn(computed, '__proto__') || computed.__proto__ !== 8) throw 5;
		var __proto__ = 9;
		const shorthand = { __proto__, __proto__ };
		if (Object.getPrototypeOf(shorthand) !== Object.prototype ||
		    !Object.hasOwn(shorthand, '__proto__') || shorthand.__proto__ !== 9) throw 6;
		const method = { __proto__: null, __proto__() { return 21; } };
		if (Object.getPrototypeOf(method) !== null || method.__proto__() !== 21) throw 7;
		const accessor = { get __proto__() { return 33; }, set __proto__(value) {} };
		if (Object.getPrototypeOf(accessor) !== Object.prototype ||
		    accessor.__proto__ !== 33) throw 8;
		const anonymous = { __proto__: function () {} };
		if (Object.getPrototypeOf(anonymous).name !== '') throw 9;
		const original = Object.prototype.__proto__;
		Object.defineProperty(Object.prototype, '__proto__', {
			configurable: true,
			set() { throw 10; }
		});
		const poisoned = { __proto__: proto };
		Object.defineProperty(Object.prototype, '__proto__', {
			configurable: true, value: original, writable: true
		});
		if (Object.getPrototypeOf(poisoned) !== proto ||
		    Object.hasOwn(poisoned, '__proto__')) throw 11;
		const dynamic = Function("'use strict'; const p = {marker: 1}; return { __proto__: p };")();
		if (Object.getPrototypeOf(dynamic).marker !== 1) throw 12;
		const nested = { __proto__: null, value: { __proto__: proto } };
		if (Object.getPrototypeOf(nested) !== null ||
		    Object.getPrototypeOf(nested.value) !== proto) throw 13;
		const value = Object.defineProperty({}, '__proto__', { value: 7 });
		let x, y;
		const assigned = ({ __proto__: x, __proto__: y } = value);
		if (assigned !== value || x !== 7 || y !== 7) throw 14;
		try { Function("'use strict'; return { __proto__: null, __proto__: null };"); throw 15; }
		catch (error) { if (!(error instanceof SyntaxError)) throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..4000 {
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
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("object literal __proto__ evaluation did not finish");
}

#[test]
fn object_literal_duplicate_proto_properties_are_early_syntax_errors() {
	for source in [
		"({ __proto__: null, other: 1, __proto__: null });",
		"({ __proto__: null, '__proto__': null });",
		r#"({ '__proto__': null, __proto__: null });"#,
		r#"({ __proto__: null, __pro\u0074o__: null });"#,
		r#"({ __proto__: null, nested: { __proto__: 1 }, __proto__: 2 });"#,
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
	for source in [
		"({ __proto__: null, ['__proto__']: 1 });",
		"({ __proto__: null, __proto__() {}, get __proto__() { return 1; } });",
		"var __proto__; ({ __proto__, __proto__ });",
	] {
		let mut memory = vec![0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		let mut status = StepStatus::BudgetExhausted;
		for _ in 0..100 {
			status = interpreter.step(10_000);
			if status != StepStatus::BudgetExhausted {
				break;
			}
		}
		assert!(
			!matches!(status, StepStatus::Failed(ScriptError::Syntax { .. })),
			"{source}: {status:?}"
		);
	}
}

#[test]
fn nested_proxy_forwarding_resumes_inherited_lengths_and_function_prototypes() {
	let source = r#"
		const stringTarget = new Proxy(new String('str'), {});
		const stringProxy = new Proxy(stringTarget, {});
		const zero = Object.getOwnPropertyDescriptor(stringProxy, '0');
		const length = Object.getOwnPropertyDescriptor(stringProxy, 'length');
		if (!zero || zero.value !== 's' || zero.writable ||
		    !zero.enumerable || zero.configurable) throw 1;
		if (!length || length.value !== 3 || length.writable ||
		    length.enumerable || length.configurable) throw 2;
		function Original(a, b) {}
		const functionTarget = new Proxy(Original, {});
		const functionProxy = new Proxy(functionTarget, {set: undefined});
		const prototype = Object.getOwnPropertyDescriptor(functionProxy, 'prototype');
		if (!prototype || typeof prototype.value !== 'object' || !prototype.writable ||
		    prototype.enumerable || prototype.configurable) throw 3;
		if (!Reflect.set(functionProxy, 'prototype', null) || Original.prototype !== null) throw 4;
		if (Reflect.set(functionProxy, 'length', 2)) throw 5;
		const arrayTarget = new Proxy(Object.create(Array.prototype), {});
		const arrayProxy = new Proxy(arrayTarget, {});
		if ('missing' in arrayProxy || !('length' in arrayProxy) ||
		    !Reflect.has(arrayProxy, 'length') || ('length' in Object.create(Array.prototype)) !== true) throw 6;
		let calls = 0;
		const inner = new Proxy({}, {
			set(_target, key) { calls++; return key === 'foo'; },
		});
		const outer = new Proxy(inner, {set: undefined});
		if (!Reflect.set(Object.create(outer), 'foo', 1) || calls !== 1) throw 7;
		if (Reflect.set(outer, 'bar', 2) || calls !== 2) throw 8;
		if (!Reflect.set(outer, 'foo', 3) || calls !== 3) throw 9;
		throw 42;
	"#;
	let mut memory = vec![0; 384 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2400 {
		let status = interpreter.step(17);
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
	panic!("nested proxy forwarding did not finish");
}

#[test]
fn object_literal_proto_builtins_keep_identity_and_inherited_lookup() {
	let source = r#"
		const builtins = {
			Array, Object, String, Symbol, Date, Number, Boolean, BigInt,
			RegExp, Map, Set, WeakMap, WeakSet, ArrayBuffer, DataView,
			Promise, Proxy, Function, WeakRef, FinalizationRegistry, eval,
			parseFloat, parseInt, isFinite, isNaN, encodeURI,
			encodeURIComponent, decodeURI, decodeURIComponent, Math, JSON,
			Reflect, Error, TypeError, AggregateError, Iterator,
			Uint8Array, Float64Array,
		};
		for (const name in builtins) {
			const value = builtins[name];
			const target = { __proto__: value };
			if (Object.getPrototypeOf(target) !== value) throw 1;
		}
		const array = { __proto__: Array };
		if (array.isArray !== Array.isArray || array.from !== Array.from ||
		    array.of !== Array.of || array.prototype !== Array.prototype ||
		    array.name !== 'Array' || array.length !== 1 ||
		    array.call !== Function.prototype.call || !array.isArray([])) throw 2;
		const object = { __proto__: Object };
		if (object.keys !== Object.keys || object.keys({a: 1}).join() !== 'a' ||
		    object.create !== Object.create || object.getPrototypeOf !== Object.getPrototypeOf ||
		    object.prototype !== Object.prototype) throw 3;
		const string = { __proto__: String };
		if (string.raw !== String.raw || string.fromCharCode !== String.fromCharCode ||
		    string.fromCodePoint !== String.fromCodePoint ||
		    string.prototype !== String.prototype) throw 4;
		const symbol = { __proto__: Symbol };
		if (symbol.for !== Symbol.for || symbol.keyFor !== Symbol.keyFor ||
		    symbol.iterator !== Symbol.iterator || symbol.prototype !== Symbol.prototype ||
		    Symbol.keyFor(Symbol.for('snapshot-key')) !== 'snapshot-key') throw 5;
		const view = { __proto__: DataView };
		if (view.prototype !== DataView.prototype || view.name !== 'DataView' ||
		    view.length !== 1) throw 6;
		const math = { __proto__: Math };
		if (math.max !== Math.max || math.PI !== Math.PI || math.max(4, 5) !== 5 ||
		    math.abs(-3) !== 3 || math.random !== Math.random) throw 7;
		const max = { __proto__: Math.max };
		if (Object.getPrototypeOf(max) !== Math.max || max.name !== 'max' ||
		    max.length !== 2 || max.call !== Function.prototype.call ||
		    max.apply !== Function.prototype.apply) throw 8;
		const json = { __proto__: JSON };
		if (json.parse !== JSON.parse || json.parse('20') !== 20 ||
		    json.stringify !== JSON.stringify) throw 9;
		const reflect = { __proto__: Reflect };
		if (reflect.get !== Reflect.get || reflect.apply !== Reflect.apply) throw 10;
		const method = { __proto__: Array.prototype.map };
		if (Object.getPrototypeOf(method) !== Array.prototype.map ||
		    method.name !== 'map' || method.length !== 1 ||
		    method.call !== Function.prototype.call) throw 11;
		const weak = { __proto__: WeakRef };
		if (Object.getPrototypeOf(weak) !== WeakRef || weak.name !== 'WeakRef' ||
		    weak.prototype !== WeakRef.prototype) throw 12;
		const ignored = { __proto__: 1 };
		if (Object.getPrototypeOf(ignored) !== Object.prototype) throw 13;
		throw 42;
	"#;
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..6000 {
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
	panic!("built-in prototype identity test did not finish");
}

#[test]
fn proxy_enumeration_copying_and_integrity_traps_resume_across_snapshots() {
	let source = r#"
		const sym = Symbol('s');
		const ownKeysResult = [sym, 'missing', 'hidden', 'a', '0'];
		let log = '';
		const target = { a: 1, hidden: 2, 0: 'zero', [sym]: 'S' };
		Object.defineProperty(target, 'hidden', {
			value: 2, enumerable: false, configurable: true,
		});
		const proxy = new Proxy(target, {
			ownKeys() { log += 'K;'; return ownKeysResult; },
			getOwnPropertyDescriptor(t, k) {
				log += 'D' + String(k) + ';';
				if (k === 'missing') return undefined;
				return Reflect.getOwnPropertyDescriptor(t, k);
			},
			get(t, k, r) { log += 'G' + String(k) + ';'; return Reflect.get(t, k, r); },
		});
		const assigned = Object.assign({}, proxy);
		if (log !== 'K;DSymbol(s);GSymbol(s);Dmissing;Dhidden;Da;Ga;D0;G0;' ||
		    assigned.a !== 1 || assigned[0] !== 'zero' || assigned[sym] !== 'S' ||
		    Object.hasOwn(assigned, 'hidden') || Object.hasOwn(assigned, 'missing'))
			throw 1;
		log = '';
		const values = Object.values(proxy);
		if (log !== 'K;Dmissing;Dhidden;Da;Ga;D0;G0;' ||
		    values.length !== 2 || values[0] !== 1 || values[1] !== 'zero')
			throw 2;
		log = '';
		const entries = Object.entries(proxy);
		if (log !== 'K;Dmissing;Dhidden;Da;Ga;D0;G0;' ||
		    entries.length !== 2 || entries[0][0] !== 'a' || entries[0][1] !== 1 ||
		    entries[1][0] !== '0' || entries[1][1] !== 'zero') throw 3;
		log = '';
		const descriptors = Object.getOwnPropertyDescriptors(proxy);
		if (log !== 'K;DSymbol(s);Dmissing;Dhidden;Da;D0;' ||
		    !Object.hasOwn(descriptors, sym) || !Object.hasOwn(descriptors, 'hidden') ||
		    Object.hasOwn(descriptors, 'missing') || descriptors.a.value !== 1 ||
		    descriptors[0].value !== 'zero' || descriptors[sym].value !== 'S') throw 4;
		log = '';
		const spread = { before: 0, ...proxy, after: 1 };
		if (log !== 'K;DSymbol(s);GSymbol(s);Dmissing;Dhidden;Da;Ga;D0;G0;' ||
		    spread.a !== 1 || spread[0] !== 'zero' || spread[sym] !== 'S' ||
		    spread.before !== 0 || spread.after !== 1 || Object.hasOwn(spread, 'hidden'))
			throw 5;
		log = '';
		const rest = (({ [sym]: _, a: __, ...copy }) => copy)(proxy);
		if (!/K;.*D0;/.test(log) || Object.hasOwn(rest, sym) ||
		    Object.hasOwn(rest, 'a') || rest[0] !== 'zero' ||
		    Object.hasOwn(rest, 'hidden') || Object.hasOwn(rest, 'missing')) throw 6;
		if (!('length' in new Proxy(Object.create(Array.prototype), {}))) throw 7;
		let keyError = null;
		try {
			Object.assign({}, new Proxy({}, { ownKeys() { throw keyError = {}; } }));
		} catch (error) { if (error !== keyError) throw 8; }
		if (keyError === null) throw 9;
		const integrityKeys = [sym, 'a', 'foo'];
		let integrityLog = '';
		const integrityTarget = { a: 1, [sym]: 2, get foo() {} };
		const integrity = new Proxy(integrityTarget, {
			ownKeys() { integrityLog += 'K;'; return integrityKeys; },
			getOwnPropertyDescriptor(t, k) {
				integrityLog += 'D' + String(k) + ';';
				return Reflect.getOwnPropertyDescriptor(t, k);
			},
			defineProperty(t, k, d) {
				integrityLog += 'Q' + String(k) + ';';
				if (k === 'foo') {
					if (d.writable !== undefined || d.enumerable !== undefined ||
					    d.get !== undefined || d.set !== undefined ||
					    d.value !== undefined || d.configurable !== false) throw 10;
				} else if (d.value !== undefined || d.enumerable !== undefined ||
				    d.writable !== false || d.get !== undefined ||
				    d.set !== undefined || d.configurable !== false) {
					throw 11;
				}
				return Reflect.defineProperty(t, k, d);
			},
			preventExtensions(t) { integrityLog += 'P;'; return Reflect.preventExtensions(t); },
			isExtensible(t) { integrityLog += 'E;'; return Reflect.isExtensible(t); },
		});
		Object.freeze(integrity);
		if (integrityLog !== 'P;K;DSymbol(s);QSymbol(s);Da;Qa;Dfoo;Qfoo;' ||
		    !Object.isFrozen(integrity) || !Object.isSealed(integrity)) throw 12;
		let prevented = false;
		const abrupt = new Proxy({}, {
			preventExtensions() { throw { marker: 13 }; },
		});
		try { Object.seal(abrupt); } catch (error) {
			if (error.marker !== 13) throw 14;
			prevented = true;
		}
		if (!prevented) throw 15;
		throw 42;
	"#;
	let mut memory = vec![0; 2 * 1024 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..5000 {
		let status = interpreter.step(19);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			assert!(boundary > 100);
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
	panic!("proxy enumeration snapshot test did not finish");
}

#[test]
fn proxy_key_order_preserves_trap_sequence_across_copy_operations() {
	let mut seed = 0x1234_5678_9abc_def0u64;
	let mut next = || {
		seed ^= seed << 13;
		seed ^= seed >> 7;
		seed ^= seed << 17;
		seed
	};
	for case in 0..12 {
		let mut keys = ["0", "a", "b", "c"];
		for index in (1..keys.len()).rev() {
			let swap = (next() as usize) % (index + 1);
			keys.swap(index, swap);
		}
		let enumerable = (next() as u8) & 0x0f;
		let order = keys
			.iter()
			.map(|key| format!("'{key}'"))
			.collect::<Vec<_>>()
			.join(",");
		let flags = keys
			.iter()
			.enumerate()
			.map(|(index, key)| {
				let value = match *key {
					"0" => "0".to_string(),
					_ => format!("'{key}'"),
				};
				let is_enum = enumerable & (1 << index) != 0;
				format!(
					"target['{key}'] = {value}; Object.defineProperty(target, '{key}', {{enumerable: {is_enum}}});"
				)
			})
			.collect::<Vec<_>>()
			.join("\n");
		let mut expected_trace = String::from("K");
		for (index, key) in keys.iter().enumerate() {
			expected_trace.push_str(&format!(",D{key}"));
			if enumerable & (1 << index) != 0 {
				expected_trace.push_str(&format!(",G{key}"));
			}
		}
		let source = format!(
			r#"
			const order = [{order}];
			const target = {{}};
			{flags}
			let log = '';
			const proxy = new Proxy(target, {{
				ownKeys() {{ log += (log ? ',' : '') + 'K'; return order; }},
				getOwnPropertyDescriptor(t, k) {{
					log += (log ? ',' : '') + 'D' + k;
					return Reflect.getOwnPropertyDescriptor(t, k);
				}},
				get(t, k, r) {{
					log += (log ? ',' : '') + 'G' + k;
					return Reflect.get(t, k, r);
				}},
			}});
			const assigned = Object.assign({{}}, proxy);
			if (log !== '{expected_trace}') throw 1;
			for (const key of order) {{
				const value = target[key];
				if (Object.hasOwn(assigned, key) !== (value !== undefined)) {{
					if (Object.hasOwn(assigned, key)) throw 2;
				}}
			}}
			log = '';
			const values = Object.values(proxy);
			if (log !== '{expected_trace}') throw 3;
			log = '';
			const entries = Object.entries(proxy);
			if (log !== '{expected_trace}') throw 4;
			log = '';
			const spread = {{ ...proxy }};
			if (log !== '{expected_trace}') throw 5;
			if (values.length !== entries.length) throw 6;
			const expectedKeys = {expected_enum_count};
			if (values.length !== expectedKeys || Object.keys(spread).length !== expectedKeys) throw 7;
			throw 42;
		"#,
			expected_enum_count =
				(0..4).filter(|&i| enumerable & (1 << i) != 0).count(),
		);
		let mut memory = vec![0; 256 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(&source).unwrap();
		assert_eq!(
			interpreter.step(500_000),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"proxy key order case {case}"
		);
	}
}
