use core::num::NonZeroU64;

use emplace_js::{
	BindingId, Interpreter, NativeAction, NativeBinding, NativeStep,
	ScriptError, StepStatus, Value,
};

fn drive(interpreter: &mut Interpreter<'_>, budget: u64) -> StepStatus {
	for _ in 0..50_000 {
		match interpreter.step(budget) {
			StepStatus::BudgetExhausted => {}
			result => return result,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn typed_views_share_bytes_and_expose_offsets_and_lengths() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(
		"const b = new ArrayBuffer(128); const u = new Uint8Array(b); const w = new Uint16Array(b, 32, 2); w[0] = 513; w[1] = 1027; if (w.buffer === b && w.length === 2 && w.byteOffset === 32 && w.byteLength === 4 && b.byteLength === 128) throw u[32] * 1000 + u[33] * 100 + u[34] * 10 + u[35];",
	).unwrap();
	assert_eq!(
		drive(&mut interpreter, 2),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(1234.0)))
	);
}

#[test]
fn typed_elements_follow_integer_floating_point_and_clamping_rules() {
	for (source, expected) in [
		(
			"const a = new Int8Array(1); a[0] = 255; throw a[0];",
			Value::Number(-1.0),
		),
		(
			"const a = new Uint8ClampedArray(2); a[0] = 5 / 2; a[1] = 7 / 2; throw a[0] * 10 + a[1];",
			Value::Number(24.0),
		),
		(
			"const a = new Float64Array(1); a[0] = 1 / 8; throw a[0];",
			Value::Number(0.125),
		),
		(
			"const a = new Uint8Array(1); a[8] = 70; throw a[8] === undefined && a[0] === 0;",
			Value::Boolean(true),
		),
	] {
		let mut bytes = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			drive(&mut interpreter, 2),
			StepStatus::Failed(ScriptError::Thrown(expected)),
			"{source}"
		);
	}
}

#[test]
fn typed_array_constructors_expose_names_and_element_sizes() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const constructors = [Uint8Array, Uint8ClampedArray, Int8Array,
		    Uint16Array, Int16Array, Uint32Array, Int32Array,
		    Float32Array, Float64Array, Float16Array];
		const names = ['Uint8Array', 'Uint8ClampedArray', 'Int8Array',
		    'Uint16Array', 'Int16Array', 'Uint32Array', 'Int32Array',
		    'Float32Array', 'Float64Array', 'Float16Array'];
		const sizes = [1, 1, 1, 2, 2, 4, 4, 4, 8, 2];
		for (let i = 0; i < constructors.length; i++) {
			const constructor = constructors[i];
			const width = Object.getOwnPropertyDescriptor(constructor, 'BYTES_PER_ELEMENT');
			if (constructor.name !== names[i] || constructor.length !== 3 ||
			    constructor['BYTES_PER_ELEMENT'] !== sizes[i] || width.value !== sizes[i] ||
			    width.writable || width.enumerable || width.configurable) throw i;
		}
		throw 42;
	").unwrap();
	assert_eq!(
		drive(&mut interpreter, 7),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn typed_array_prototypes_keep_shared_accessors_and_constructor_identity() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const TypedArray = Object.getPrototypeOf(Int8Array);
		const shared = TypedArray.prototype;
		const prototype = Uint16Array.prototype;
		const backing = new ArrayBuffer(8, {maxByteLength: 16});
		const view = new Uint16Array(backing, 2);
		const tag = Object.getOwnPropertyDescriptor(shared, Symbol.toStringTag).get;
		const length = Object.getOwnPropertyDescriptor(shared, 'length');
		const species = Object.getOwnPropertyDescriptor(TypedArray, Symbol.species);
		if (TypedArray === Function.prototype || typeof TypedArray !== 'function' ||
		    typeof globalThis.TypedArray !== 'undefined' || TypedArray.name !== 'TypedArray' ||
		    TypedArray.length !== 0 || Object.getPrototypeOf(TypedArray) !== Function.prototype ||
		    Object.getPrototypeOf(Uint16Array) !== TypedArray ||
		    globalThis.Uint16Array !== Uint16Array ||
		    Object.getPrototypeOf(view) !== prototype ||
		    Object.getPrototypeOf(prototype) !== shared ||
		    Object.getPrototypeOf(shared) !== Object.prototype ||
		    prototype.BYTES_PER_ELEMENT !== 2 || prototype.constructor !== Uint16Array ||
		    view.constructor !== Uint16Array || shared.constructor !== TypedArray ||
		    !(view instanceof Uint16Array) || !(view instanceof TypedArray) ||
		    view instanceof Int16Array) throw 1;
		if (length.get.name !== 'get length' || length.get.length !== 0 ||
		    length.set !== undefined || length.enumerable || !length.configurable ||
		    length.get.call(view) !== 3 || view.byteLength !== 6 ||
		    view.byteOffset !== 2 || view.buffer !== backing ||
		    Object.hasOwn(view, 'length') || !('length' in view) ||
		    tag.call(view) !== 'Uint16Array' || tag.call(prototype) !== undefined ||
		    Object.prototype.toString.call(view) !== '[object Uint16Array]' ||
		    shared.values !== shared[Symbol.iterator] || view.values !== shared.values ||
		    TypedArray[Symbol.species] !== TypedArray || Uint16Array[Symbol.species] !== Uint16Array ||
		    !species.configurable || species.enumerable || species.set !== undefined) throw 2;
		try { new TypedArray(); throw 3; }
		catch (error) { if (error.constructor !== TypeError) throw error; }
		try { TypedArray(); throw 4; }
		catch (error) { if (error.constructor !== TypeError) throw error; }
		try { prototype.length; throw 5; }
		catch (error) { if (error.constructor !== TypeError) throw error; }
		view[0] = 40;
		view.label = 2;
		const key = Symbol('custom');
		view[key] = 'present';
		if (Reflect.ownKeys(view)[4] !== key || view[key] !== 'present') throw 6;
		view['-1'] = 99;
		view['-0'] = 99;
		view['4294967295'] = 99;
		view.NaN = 99;
		view['01'] = 5;
		if ('-1' in view || '-0' in view || '4294967295' in view ||
		    view.NaN !== undefined || !Object.hasOwn(view, '01') || view['01'] !== 5) throw 9;
		class Sub extends Uint16Array {}
		if (Object.getPrototypeOf(Sub) !== Uint16Array ||
		    Sub[Symbol.species] !== Sub ||
		    Object.getPrototypeOf(Sub.prototype) !== prototype) throw 7;
		const answer = view[0] + view.label;
		backing.transfer();
		if (view.length !== 0 || view.byteLength !== 0 || view.byteOffset !== 0 ||
		    view.buffer !== backing || Object.prototype.toString.call(view) !== '[object Uint16Array]') throw 8;
		throw answer;
	").unwrap();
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array prototype checks did not finish");
}

#[test]
fn typed_array_construction_preserves_conversion_order_and_new_target() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		let log = '';
		class Words extends Uint16Array {
			offset = this.byteOffset;
			constructor(...args) {
				super(...args);
				if (new.target !== Words) throw 1;
			}
		}
		class Bytes extends Uint8Array {}
		const backing = new ArrayBuffer(40, {maxByteLength: 80});
		const view = new Words(backing, {
			valueOf() { log += 'o'; return '32.9'; }
		}, {
			[Symbol.toPrimitive](hint) {
				if (hint !== 'number') throw 2;
				log += 'l';
				backing.resize(70);
				return '19';
			}
		});
		if (log !== 'ol' || view.length !== 19 || view.offset !== 32 ||
		    view.buffer !== backing || !(view instanceof Words) ||
		    !(view instanceof Uint16Array) || view.constructor !== Words) throw 3;
		const direct = new Bytes('7.6');
		if (direct.length !== 7 || !(direct instanceof Bytes) ||
		    Object.getPrototypeOf(direct) !== Bytes.prototype ||
		    Object.getPrototypeOf(direct.buffer) !== ArrayBuffer.prototype) throw 4;
		if (new Uint8ClampedArray(true).length !== 1 ||
		    new Uint8Array(-0.9).length !== 0 ||
		    new Uint8Array().length !== 0) throw 5;
		try { new Uint8Array(Symbol()); throw 6; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { new Uint16Array(backing, 31, {valueOf() { throw 7; }}); throw 8; }
		catch (e) { if (e.constructor !== RangeError) throw e; }
		const detached = new ArrayBuffer(8);
		try {
			new Uint8Array(detached, {valueOf() { detached.transfer(); return 1; }},
			    {valueOf() { return -1; }});
			throw 9;
		} catch (e) {
			if (e.constructor !== RangeError || !detached.detached) throw e;
		}
		try { new Uint8Array(detached, 0, 0); throw 10; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		view[18] = 40;
		direct[6] = 2;
		throw view[18] + direct[6];
	",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(41);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array construction did not finish");
}

#[test]
fn typed_array_join_captures_length_and_checks_the_receiver_before_coercion() {
	let mut bytes = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const backing = new ArrayBuffer(4, {maxByteLength: 8});
		const view = new Uint8Array(backing);
		view[0] = 40; view[1] = 2; view[2] = 17; view[3] = 18;
		const shared = Object.getPrototypeOf(Uint8Array.prototype);
		if (shared.toString !== Array.prototype.toString || shared.join.length !== 1 ||
		    view.toString() !== '40,2,17,18') throw 1;
		Object.defineProperty(view, 'length', {value: 1});
		if (Array.prototype.join.call(view) !== '40' ||
		    view.join() !== '40,2,17,18') throw 2;
		let calls = 0;
		const separator = {toString() {
			calls++;
			backing.resize(2);
			return '|';
		}};
		if (view.join(separator) !== '40|2||' || calls !== 1) throw 3;
		try { shared.join.call({}, separator); throw 4; }
		catch (e) { if (e.constructor !== TypeError || calls !== 1) throw e; }
		backing.transfer();
		try { view.join(separator); throw 5; }
		catch (e) { if (e.constructor !== TypeError || calls !== 1) throw e; }
		try { view.toString(); throw 6; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw 42;
	").unwrap();
	assert_eq!(
		drive(&mut interpreter, 3),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn typed_array_constructors_collect_iterators_before_converting_values() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		let log = '';
		const iterable = {
			get [Symbol.iterator]() {
				log += 'i';
				return function() {
					if (this !== iterable) throw 1;
					log += 'm';
					let pos = 0;
					return {
						next() {
							log += 'n';
							const index = pos++;
							return {done: index > 1, get value() {
								log += 'v';
								return {valueOf() { log += 'c'; return [40, 2][index]; }};
							}};
						}
					};
				};
			},
			get length() { throw 2; }
		};
		class Result extends Uint8Array {}
		const typed = new Result(iterable);
		if (log !== 'imnvnvncc' || typed.length !== 2 ||
		    !(typed instanceof Result)) throw 3;
		log = '';
		const other = new Uint8Array({
			[Symbol.iterator]: null,
			get length() { log += 'l'; return '3.9'; },
			get 0() { log += 'g'; return {valueOf() { log += 'c'; return '257'; }}; },
			get 1() { log += 'h'; return 2.5; }
		});
		if (log !== 'lgch' || other.length !== 3 || other[0] !== 1 ||
		    other[1] !== 2 || other[2] !== 0) throw 4;
		const sparse = new Float64Array([1, , 2]);
		if (sparse.length !== 3 || !Number.isNaN(sparse[1])) throw 5;
		try { new Uint8Array({[Symbol.iterator]: 7}); throw 6; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { new Uint8Array({[Symbol.iterator]() { return {next() { return 1; }}; }}); throw 7; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw typed[0] + typed[1];
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(39);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array iteration did not finish");
}

#[test]
fn typed_array_copies_preserve_same_type_bits_and_convert_different_types() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const backing = new ArrayBuffer(200, {maxByteLength: 240});
		const data = new DataView(backing);
		data.setUint32(60, 0x7f800123, true);
		data.setFloat32(64, 260.5, true);
		data.setFloat32(188, 38, true);
		const source = new Float32Array(backing, 60, 33);
		Object.defineProperty(source, Symbol.iterator, {get() { throw 1; }});
		const clone = new Float32Array(source);
		const cloned = new DataView(clone.buffer);
		const bytes = new Uint8Array(source);
		if (clone.buffer === backing || clone.byteOffset !== 0 || clone.length !== 33 ||
		    cloned.getUint32(0, true) !== 0x7f800123 || clone[1] !== 260.5 ||
		    clone[32] !== 38 || bytes[0] !== 0 || bytes[1] !== 4 || bytes[32] !== 38 ||
		    bytes.buffer.byteLength !== 33) throw 2;
		clone[32] = 100;
		if (source[32] !== 38) throw 3;
		backing.resize(64);
		try { new Uint8Array(source); throw 4; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw bytes[32] + bytes[1];
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(31);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array copy did not finish");
}

#[test]
fn typed_array_index_assignment_converts_the_value_once_and_rechecks_bounds() {
	let mut bytes = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const backing = new ArrayBuffer(80, {maxByteLength: 88});
		const view = new Uint8Array(backing);
		let calls = 0;
		const shrinking = {valueOf() {
			calls++;
			backing.resize(32);
			return 99;
		}};
		if ((view[63] = shrinking) !== shrinking || view.length !== 32) throw 1;
		const growing = {[Symbol.toPrimitive](hint) {
			if (hint !== 'number') throw 2;
			calls++;
			backing.resize(88);
			return '296.75';
		}};
		if ((view[63] = growing) !== growing || view[63] !== 40 || view.length !== 88) throw 3;
		if ((view[64] = '2') !== '2' || view[64] !== 2) throw 4;
		const missing = {valueOf() { calls++; return 9; }};
		view[90] = missing;
		view['-0'] = missing;
		view.NaN = missing;
		view['01'] = missing;
		if (calls !== 5 || view[90] !== undefined || view['-0'] !== undefined ||
		    view.NaN !== undefined || view['01'] !== missing || view[0] !== 0) throw 5;
		try { view[90] = Symbol(); throw 6; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		const result = view[63] + view[64];
		const detaching = {valueOf() { backing.transfer(); return 9; }};
		if ((view[0] = detaching) !== detaching || view[0] !== undefined) throw 7;
		throw result;
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(29);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array index assignment did not finish");
}

#[test]
fn typed_array_index_definitions_validate_descriptors_and_resume_value_conversion()
 {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const backing = new ArrayBuffer(80, {maxByteLength: 100});
		const view = new Uint16Array(backing);
		let calls = 0;
		const value = {valueOf() { calls++; return '40'; }};
		for (const key of ['-1', '-0', '40', '1.5', 'Infinity']) {
			if (Reflect.defineProperty(view, key, {value}) !== false) throw 1;
		}
		for (const descriptor of [
			{configurable: false, value},
			{enumerable: false, value},
			{writable: false, value},
			{get() { throw 2; }}
		]) {
			if (Reflect.defineProperty(view, '33', descriptor)) throw 3;
		}
		if (calls !== 0 || !Reflect.defineProperty(view, '33', {})) throw 4;
		if (Object.defineProperty(view, '33', {value}) !== view || calls !== 1) throw 5;
		const descriptor = Object.getOwnPropertyDescriptor(view, '33');
		if (descriptor.value !== 40 || !descriptor.configurable ||
		    !descriptor.enumerable || !descriptor.writable) throw 6;
		Object.defineProperties(view, {
			34: {value: {valueOf() { calls++; return 2.5; }}},
			tag: {value: 'named'}
		});
		const answer = view[33] + view[34];
		if (view.tag !== 'named' || calls !== 2) throw 7;
		if (!Reflect.defineProperty(view, '33', {
			value: {valueOf() { calls++; backing.resize(60); return 9; }}
		}) || view[33] !== undefined || calls !== 3) throw 8;
		try { Object.defineProperty(view, '30', {value}); throw 9; }
		catch (e) { if (e.constructor !== TypeError || calls !== 3) throw e; }
		const array = [answer];
		Object.defineProperty(array, 'constructor', {value: {
			[Symbol.species]: function(length) { return new Uint8Array(length); }
		}});
		const mapped = array.map(number => ({valueOf() { calls++; return number; }}));
		if (!(mapped instanceof Uint8Array) || calls !== 4) throw 10;
		throw mapped[0];
	").unwrap();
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array property definition did not finish");
}

#[test]
fn typed_array_traversal_captures_length_and_keeps_iterators_live() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const sample = new Float32Array([40, 2, NaN, 2]);
		if (sample.at(-1) !== 2 || sample.at !== sample.at || sample.at === Array.prototype.at ||
		    sample.at.name !== 'at' || sample.at.length !== 1 ||
		    !sample.includes(NaN) || sample.indexOf(NaN) !== -1 ||
		    sample.indexOf(2) !== 1 || sample.lastIndexOf(2) !== 3 ||
		    sample.lastIndexOf(2, undefined) !== -1 ||
		    sample.find(value => value === 2) !== 2 ||
		    sample.findIndex(value => value === 2) !== 1 ||
		    sample.findLast(value => value === 2) !== 2 ||
		    sample.findLastIndex(value => value === 2) !== 3 ||
		    !sample.some(value => Number.isNaN(value)) ||
		    sample.reduce((sum, value) => sum + (Number.isNaN(value) ? 0 : value), 0) !== 44 ||
		    sample.reduceRight((trace, value, index) => trace + index, '') !== '3210') throw 1;
		const backing = new ArrayBuffer(4, {maxByteLength: 8});
		const view = new Uint8Array(backing);
		view[0] = 40;
		view[1] = 2;
		Reflect.defineProperty(view, 'length', {value: 1});
		let trace = '';
		const token = {};
		if (!view.every(function(value, index, receiver) {
			if (this !== token || receiver !== view) throw 2;
			trace += index;
			if (index === 0) backing.resize(2);
			return index < 2 ? value !== undefined : value === undefined;
		}, token) || trace !== '0123') throw 3;
		const keys = view.keys();
		const entries = view.entries();
		if (keys.next().value !== 0 || entries.next().value[1] !== 40 ||
		    entries.next().value[1] !== 2) throw 4;
		backing.resize(3);
		view[2] = 5;
		const extra = entries.next().value;
		if (extra[0] !== 2 || extra[1] !== 5 || keys.next().value !== 1 ||
		    keys.next().value !== 2 || !keys.next().done) throw 5;
		if (view.at({valueOf() { backing.resize(2); return -1; }}) !== undefined) throw 6;
		let visited = 0;
		view.forEach(() => visited++);
		if (visited !== 2) throw 7;
		const result = view.at(0) + view.at(1);
		const iterator = view.entries();
		backing.transfer();
		for (const fn of [
			() => iterator.next(),
			() => view.keys(),
			() => view.at({valueOf() { throw 8; }}),
			() => sample.find.call([], () => { throw 9; })
		]) {
			try { fn(); throw 10; }
			catch (e) { if (e.constructor !== TypeError) throw e; }
		}
		throw result;
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(79);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array traversal did not finish");
}

#[test]
fn typed_array_map_constructs_and_validates_species_before_visiting_elements() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		class Samples extends Uint8Array {}
		const sample = new Samples([40, 2]);
		const doubled = sample.map(value => value * 2);
		if (!(doubled instanceof Samples) || doubled[0] !== 80 ||
		    doubled[1] !== 4 || doubled === sample) throw 1;
		let trace = '';
		const output = new Float32Array(3);
		const thisArg = {};
		Object.defineProperty(sample, 'constructor', {
			configurable: true,
			get() {
				trace += 'c';
				return {get [Symbol.species]() {
					trace += 's';
					return function Species(length) {
						trace += 'a';
						if (length !== 2) throw 2;
						return output;
					};
				}};
			}
		});
		const mapped = sample.map(function(value, index, receiver) {
			if (this !== thisArg || receiver !== sample) throw 3;
			trace += index;
			return {valueOf() { trace += 'v'; return value + 0.5; }};
		}, thisArg);
		if (mapped !== output || trace !== 'csa0v1v' || mapped[0] !== 40.5 ||
		    mapped[1] !== 2.5 || mapped[2] !== 0) throw 4;
		for (const bad of [{}, new Int8Array(1), new ArrayBuffer(2)]) {
			Object.defineProperty(sample, 'constructor', {value: {
				[Symbol.species]: function() { return bad; }
			}});
			try { sample.map(() => { throw 5; }); throw 6; }
			catch (e) { if (e.constructor !== TypeError) throw e; }
		}
		const detached = new Uint8Array(2);
		Object.defineProperty(sample, 'constructor', {value: {
			[Symbol.species]: function() { return detached; }
		}});
		let conversions = 0;
		if (sample.map((value, index) => {
			if (index === 0) detached.buffer.transfer();
			return {valueOf() { conversions++; return value; }};
		}) !== detached || detached.length !== 0 || conversions !== 2) throw 7;
		Object.defineProperty(sample, 'constructor', {value: {[Symbol.species]: null}});
		const fallback = sample.map(value => value);
		if (Object.getPrototypeOf(fallback) !== Uint8Array.prototype) throw 8;
		throw fallback[0] + fallback[1];
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array map did not finish");
}

#[test]
fn typed_array_filter_collects_values_before_constructing_the_species_result() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		class Samples extends Uint8Array {}
		const data = new Samples([40, 128, 2, 3]);
		const selected = data.filter(value => value < 10);
		if (!(selected instanceof Samples) || selected.length !== 2 ||
		    selected[0] !== 2 || selected[1] !== 3) throw 1;
		let trace = '';
		const target = new Float32Array(3);
		const token = {};
		Object.defineProperty(data, 'constructor', {configurable: true, get() {
			trace += 'g';
			return {get [Symbol.species]() {
				trace += 'k';
				return function Species(length) {
					trace += 's';
					if (length !== 2) throw 2;
					return target;
				};
			}};
		}});
		const result = data.filter(function(value, index, receiver) {
			if (this !== token || receiver !== data) throw 3;
			trace += index;
			if (index === 0) data[0] = 1;
			if (index === 1) data.buffer.transfer();
			return index === 0 || index === 2;
		}, token);
		if (result !== target || trace !== '0123gks' || result[0] !== 40 ||
		    !Number.isNaN(result[1]) || result[2] !== 0) throw 4;
		const input = new Uint16Array([2, 4, 6]);
		let calls = 0;
		Object.defineProperty(input, 'constructor', {get() {
			calls++;
			return {[Symbol.species]: function(length) {
				if (length !== 0) throw 5;
				return new Uint16Array();
			}};
		}});
		try { input.filter(1); throw 6; }
		catch (e) { if (e.constructor !== TypeError || calls !== 0) throw e; }
		const empty = input.filter(() => false);
		if (empty.length !== 0 || calls !== 1) throw 7;
		throw result[0] + selected[0];
	",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array filter did not finish");
}

#[test]
fn typed_array_set_copies_aliased_views_and_preserves_same_type_bits() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const backing = new ArrayBuffer(200);
		const bytes = new Uint8Array(backing);
		bytes[31] = 40; bytes[32] = 2; bytes[63] = 9; bytes[64] = 10;
		const source = new Uint8Array(backing, 31, 34);
		if (bytes.set(source, 32) !== undefined || bytes.set.length !== 1 ||
		    bytes[32] !== 40 || bytes[33] !== 2 || bytes[64] !== 9 || bytes[65] !== 10) throw 1;
		const words = new Uint16Array(backing, 32, 3);
		words[0] = 257; words[1] = 258; words[2] = 259;
		bytes.set(words, 34);
		if (bytes[34] !== 1 || bytes[35] !== 2 || bytes[36] !== 3) throw 2;
		const origin = new Float32Array(new ArrayBuffer(40), 28, 3);
		const original = new DataView(origin.buffer);
		original.setUint32(28, 0x7f800123, true);
		origin[1] = 40; origin[2] = 2;
		const target = new Float32Array(new ArrayBuffer(80), 4);
		target.set(origin, 6);
		const copied = new DataView(target.buffer);
		if (copied.getUint32(28, true) !== 0x7f800123) throw 3;
		throw target[7] + target[8];
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(43);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array set did not finish");
}

#[test]
fn typed_array_set_validates_offset_and_length_before_visiting_array_like_values()
 {
	let mut bytes = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const backing = new ArrayBuffer(8, {maxByteLength: 12});
		const view = new Uint8Array(backing);
		let trace = '';
		const source = {
			get [Symbol.iterator]() { throw 1; },
			get length() {
				trace += 'l';
				backing.resize(2);
				return {valueOf() { trace += 'n'; return 2; }};
			},
			get 0() { trace += 'a'; return {valueOf() {
				trace += 'v';
				backing.resize(8);
				return 40;
			}}; },
			get 1() { trace += 'b'; return '2'; }
		};
		view.set(source, {valueOf() { trace += 'o'; backing.resize(10); return 6.7; }});
		if (trace !== 'olnavb' || view[6] !== 40 || view[7] !== 2) throw 2;
		const result = view[6] + view[7];
		try { view.set(source, -1); throw 3; }
		catch (e) { if (e.constructor !== RangeError || trace !== 'olnavb') throw e; }
		try { view.set(source, Infinity); throw 4; }
		catch (e) { if (e.constructor !== RangeError || trace !== 'olnavbln') throw e; }
		view.set('35', -0.5);
		if (view[0] !== 3 || view[1] !== 5) throw 5;
		backing.transfer();
		try {
			view.set(source, {valueOf() { trace += 'd'; return 0; }});
			throw 6;
		} catch (e) {
			if (e.constructor !== TypeError || trace !== 'olnavblnd') throw e;
		}
		throw result;
	").unwrap();
	assert_eq!(
		drive(&mut interpreter, 5),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn typed_array_fill_rechecks_live_bounds_after_converting_value_and_range() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const backing = new ArrayBuffer(94, {maxByteLength: 128});
		const view = new Uint16Array(backing, 2);
		view[13] = 7;
		let trace = '';
		const filled = view.fill(
			{valueOf() { trace += 'v'; backing.resize(98); return 0x12345; }},
			{valueOf() { trace += 's'; return 14.9; }},
			{valueOf() { trace += 'e'; backing.resize(76); return -2; }}
		);
		if (filled !== view || view.length !== 37 || trace !== 'vse' || view[13] !== 7 ||
		    view[14] !== 0x2345 || view[15] !== 0x2345 || view[36] !== 0x2345) throw 1;
		backing.resize(98);
		if (view[37] !== 0 || view.fill.length !== 1) throw 2;
		const clamped = new Uint8ClampedArray(129);
		clamped.fill(2.5, -Infinity, undefined);
		clamped.fill(40, -3);
		if (clamped[0] !== 2 || clamped[125] !== 2 || clamped[128] !== 40) throw 3;
		try {
			view.fill({valueOf() { trace += 'd'; backing.transfer(); return 1; }},
			    {valueOf() { trace += 'a'; return 0; }},
			    {valueOf() { trace += 'b'; return 0; }});
			throw 4;
		} catch (e) {
			if (e.constructor !== TypeError || trace !== 'vsedab') throw e;
		}
		try { view.fill({valueOf() { throw 5; }}); throw 6; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw clamped[0] + clamped[128];
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(41);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array fill did not finish");
}

#[test]
fn typed_array_subarray_shares_buffers_and_preserves_length_tracking() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		class Words extends Uint16Array {}
		const backing = new ArrayBuffer(20, {maxByteLength: 32});
		const source = new Words(backing, 4);
		const tracked = source.subarray(-3);
		const explicit = source.subarray(-3, undefined);
		const fixed = source.subarray(2, 4);
		if (!(tracked instanceof Words) || !(fixed instanceof Words) ||
		    tracked.buffer !== backing || tracked.byteOffset !== 14 ||
		    tracked.length !== 3 || fixed.byteOffset !== 8 || fixed.length !== 2 ||
		    source.subarray.length !== 2 || source.subarray(4, 2).length !== 0) throw 1;
		tracked[0] = 40;
		if (source[5] !== 40) throw 2;
		backing.resize(28);
		if (tracked.length !== 7 || explicit.length !== 7 || fixed.length !== 2) throw 3;
		const replacement = new Uint8Array([2]);
		let log = '';
		Object.defineProperty(source, 'constructor', {configurable: true, get() {
			log += 'c';
			return {get [Symbol.species]() {
				log += 'p';
				return function Species(buffer, offset, count) {
					log += 'k';
					if (buffer !== backing || offset !== 6 || count !== 3 ||
					    arguments.length !== 3) throw 4;
					return replacement;
				};
			}};
		}});
		const alternate = source.subarray(
			{valueOf() { log += 's'; return 1.9; }},
			{valueOf() { log += 'e'; return 4; }}
		);
		if (alternate !== replacement || log !== 'secpk') throw 5;
		const answer = source[5] + alternate[0];
		backing.transfer();
		Object.defineProperty(source, 'constructor', {value: {
			[Symbol.species]: function(buffer, offset, length) {
				if (!buffer.detached || offset !== 4 || length !== 0) throw 6;
				return replacement;
			}
		}});
		if (source.subarray(7, 10) !== replacement) throw 7;
		Object.defineProperty(source, 'constructor', {value: undefined});
		try { source.subarray(0); throw 8; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw answer;
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(53);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array subarray did not finish");
}

#[test]
fn typed_array_slice_copies_bits_and_rechecks_bounds_after_species_construction()
 {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const backing = new ArrayBuffer(160);
		const original = new DataView(backing);
		original.setUint32(60, 0x7f800123, true);
		original.setFloat32(64, 38, true);
		original.setFloat32(132, 4, true);
		const source = new Float32Array(backing, 60, 19);
		const slice = source.slice(0, 19);
		if (slice.length !== 19 || slice.buffer === backing ||
		    slice.slice.length !== 2 || slice[1] !== 38 || slice[18] !== 4 ||
		    new DataView(slice.buffer).getUint32(0, true) !== 0x7f800123) throw 1;
		slice[1] = 99;
		if (source[1] !== 38) throw 2;
		const array = new Uint16Array([1, 2, 3, 4, 5]);
		const overlap = new Uint16Array(array.buffer, 2, 3);
		Object.defineProperty(array, 'constructor', {value: {
			[Symbol.species]: function() { return overlap; }
		}});
		if (array.slice(0, 3) !== overlap || array[0] !== 1 ||
		    array[1] !== 1 || array[2] !== 1 || array[3] !== 1 || array[4] !== 5) throw 3;
		const rab = new ArrayBuffer(8, {maxByteLength: 12});
		const dynamic = new Uint8Array(rab);
		dynamic[3] = 40; dynamic[4] = 2; dynamic[5] = 99;
		const target = new Float32Array([8, 8, 8, 8]);
		Object.defineProperty(dynamic, 'constructor', {value: {
			[Symbol.species]: function(length) {
				if (length !== 4) throw 4;
				rab.resize(5);
				return target;
			}
		}});
		if (dynamic.slice(3, 7) !== target || target[0] !== 40 || target[1] !== 2 ||
		    target[2] !== 8 || target[3] !== 8) throw 5;
		const zero = new Uint8Array(3);
		if (zero.slice({valueOf() { zero.buffer.transfer(); return 0; }}, 0).length !== 0) throw 6;
		const detached = new Uint8Array(3);
		try {
			detached.slice({valueOf() { detached.buffer.transfer(); return 0; }}, 2);
			throw 7;
		} catch (e) { if (e.constructor !== TypeError) throw e; }
		throw target[0] + target[1];
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(61);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array slice did not finish");
}

#[test]
fn typed_array_copy_within_moves_raw_bytes_in_both_directions() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const buffer = new ArrayBuffer(96, {maxByteLength: 320});
		const words = new DataView(buffer);
		const view = new Float32Array(buffer, 4);
		words.setUint32(12, 0x7f800123, true);
		view[10] = 38;
		buffer.resize(320);
		view[41] = 4;
		view[50] = 99;
		let trace = '';
		const result = view.copyWithin(
			{valueOf() { trace += 't'; return 10.9; }},
			{valueOf() { trace += 's'; return 2; }},
			{valueOf() { trace += 'e'; return 42; }}
		);
		if (result !== view || trace !== 'tse' || view.copyWithin.length !== 2 ||
		    words.getUint32(44, true) !== 0x7f800123 ||
		    view[18] !== 38 || view[49] !== 4 || view[50] !== 99) throw 1;
		buffer.resize(204);
		view.copyWithin(-Infinity, -40, undefined);
		if (words.getUint32(4, true) !== 0x7f800123 || view[8] !== 38 ||
		    view[39] !== 4 || view[40] !== 0) throw 2;
		const short = new ArrayBuffer(8, {maxByteLength: 10});
		const tracked = new Uint8Array(short);
		tracked.set([1, 2, 3, 4, 5, 6, 7, 8]);
		tracked.copyWithin(2, 0, {valueOf() { short.resize(6); return 8; }});
		if (tracked[2] !== 3 || tracked[5] !== 6) throw 3;
		tracked.copyWithin(0, 2, {valueOf() { short.resize(4); return 6; }});
		if (tracked[0] !== 3 || tracked[1] !== 4 || tracked[2] !== 3) throw 4;
		const empty = new Uint8Array(2);
		if (empty.copyWithin({valueOf() { empty.buffer.transfer(); return Infinity; }}, 0) !== empty)
		    throw 5;
		const detached = new Uint8Array(2);
		try {
			detached.copyWithin(0, {valueOf() { detached.buffer.transfer(); return 0; }});
			throw 6;
		} catch (e) { if (e.constructor !== TypeError) throw e; }
		try { view.copyWithin.call({}, {valueOf() { throw 7; }}); throw 8; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		throw view[8] + view[39];
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1500 {
		let status = interpreter.step(43);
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
		assert_eq!(drive(&mut restored, 5), expected);
	}
	panic!("typed array copyWithin did not finish");
}

#[test]
fn typed_array_sort_orders_numbers_and_bigints_without_reading_length() {
	let mut bytes = vec![0; 160 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		const values = new Float64Array([NaN, 10, 0, -0, 2, -Infinity, Infinity]);
		Object.defineProperty(values, 'length', {get() { throw 1; }});
		if (values.sort() !== values || values[0] !== -Infinity ||
		    !Object.is(values[1], -0) || !Object.is(values[2], 0) ||
		    values[3] !== 2 || values[4] !== 10 || values[5] !== Infinity ||
		    !Number.isNaN(values[6])) throw 2;
		const signed = new BigInt64Array([10n, -1n, 2n, -0x8000000000000000n]);
		signed.sort();
		if (signed[0] !== -0x8000000000000000n || signed[1] !== -1n ||
		    signed[2] !== 2n || signed[3] !== 10n) throw 3;
		const unsigned = new BigUint64Array([0xffffffffffffffffn, 10n, 2n]);
		const copy = unsigned.toSorted();
		if (!(copy instanceof BigUint64Array) || copy === unsigned ||
		    copy[0] !== 2n || copy[1] !== 10n || copy[2] !== unsigned[0]) throw 4;
		try { signed.sort(() => 1n); throw 5; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { values.sort.call([]); throw 6; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw 42;
	",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter, 3),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn typed_array_sort_resumes_after_comparators_change_the_source_buffer() {
	let mut bytes = vec![0; 160 * 1024];
	let mut destination = vec![0; bytes.len()];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		const buffer = new ArrayBuffer(4, {maxByteLength: 8});
		const live = new Uint8Array(buffer);
		live.set([22, 9, 23, 6]);
		let calls = 0;
		const result = live.sort((a, b) => {
			if (++calls === 1) buffer.resize(2);
			return a % 2 - b % 2;
		});
		if (result !== live || live.length !== 2 || live[0] !== 22 ||
		    live[1] !== 6 || calls < 2) throw 1;
		class Child extends Uint8Array {}
		const detached = new Child([10, 7, 2]);
		Object.defineProperty(detached, 'constructor', {get() { throw 2; }});
		calls = 0;
		const copy = detached.toSorted(function (a, b) {
			if (this !== undefined) throw 3;
			if (++calls === 1) detached.buffer.transfer();
			return {valueOf() { return a - b; }};
		});
		if (Object.getPrototypeOf(copy) !== Uint8Array.prototype ||
		    detached.length !== 0 || copy.length !== 3 || copy[0] !== 2 ||
		    copy[1] !== 7 || copy[2] !== 10) throw 4;
		const empty = new Uint8Array(0).toSorted();
		if (!(empty instanceof Uint8Array) || empty.length !== 0) throw 5;
		throw 42;
	",
		)
		.unwrap();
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
		core::mem::swap(&mut bytes, &mut destination);
		interpreter =
			Interpreter::restore(&mut bytes, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("typed array sort did not finish");
}

#[test]
fn typed_array_reorder_uses_internal_length_and_same_type_copies() {
	let mut bytes = vec![0; 160 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		class View extends Float64Array {}
		const view = new View([1, -0, 3, 4]);
		Object.defineProperties(view, {
			length: {get() { throw 1; }},
			constructor: {get() { throw 2; }},
		});
		if (view.reverse() !== view || view[0] !== 4 || view[1] !== 3 ||
		    !Object.is(view[2], -0) || view[3] !== 1) throw 3;
		const reversed = view.toReversed();
		if (Object.getPrototypeOf(reversed) !== Float64Array.prototype ||
		    reversed.buffer === view.buffer || reversed.length !== 4 ||
		    reversed[0] !== 1 || !Object.is(reversed[1], -0) ||
		    reversed[2] !== 3 || reversed[3] !== 4) throw 4;
		const replaced = view.with(-1, 42);
		if (Object.getPrototypeOf(replaced) !== Float64Array.prototype ||
		    replaced.buffer === view.buffer || replaced[0] !== 4 ||
		    replaced[3] !== 42 || view[3] !== 1) throw 5;
		const wide = new BigInt64Array([5n, 6n]);
		const big = wide.with(-2, {valueOf() { return '42'; }});
		if (!(big instanceof BigInt64Array) || big[0] !== 42n ||
		    big[1] !== 6n || wide[0] !== 5n) throw 6;
		for (const method of [view.reverse, view.toReversed, view.with]) {
			try { method.call([]); throw 7; }
			catch (e) { if (!(e instanceof TypeError)) throw e; }
		}
		throw 42;
	",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter, 3),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn typed_array_with_validates_live_bounds_after_resumable_coercion() {
	let mut bytes = vec![0; 160 * 1024];
	let mut destination = vec![0; bytes.len()];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		const buffer = new ArrayBuffer(4, {maxByteLength: 8});
		const view = new Uint8Array(buffer);
		view.set([11, 12, 13, 14]);
		let trace = '';
		const result = view.with(
			{valueOf() { trace += 'i'; return -3; }},
			{valueOf() { trace += 'v'; buffer.resize(2); view[0] = 20; return 42; }}
		);
		if (result.length !== 4 || result[0] !== 20 || result[1] !== 42 ||
		    result[2] !== 0 || result[3] !== 0 || trace !== 'iv') throw 1;
		const expanded = view.with(4, {valueOf() {buffer.resize(5); return 5;}});
		if (expanded.length !== 2 || expanded[0] !== 20 || expanded[1] !== 12 ||
		    view.length !== 5 || view[4] !== 0) throw 2;
		try { view.with(-9, {valueOf() { throw 37; }}); throw 3; }
		catch (e) { if (e !== 37) throw e; }
		try { view.with(0, {valueOf() { buffer.transfer(); return 9; }}); throw 4; }
		catch (e) { if (!(e instanceof RangeError)) throw e; }
		throw 42;
	",
		)
		.unwrap();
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
		core::mem::swap(&mut bytes, &mut destination);
		interpreter =
			Interpreter::restore(&mut bytes, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("typed array with did not finish");
}

#[test]
fn typed_array_of_constructs_and_validates_custom_targets_with_snapshots() {
	let mut bytes = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		const TypedArray = Object.getPrototypeOf(Int8Array);
		const desc = Object.getOwnPropertyDescriptor(TypedArray, 'of');
		if (typeof desc.value !== 'function' || desc.value !== Uint8Array.of ||
		    Uint8Array.hasOwnProperty('of') || BigInt64Array.hasOwnProperty('of') ||
		    desc.value.name !== 'of' || desc.value.length !== 0 ||
		    !desc.writable || desc.enumerable || !desc.configurable) throw 1;
		try { new (TypedArray.of)(1, 2); throw 2; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { TypedArray.of(); throw 3; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { const of = TypedArray.of; of(1); throw 4; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		const a = Uint8Array.of(40, 2.9, null);
		if (!(a instanceof Uint8Array) || a.length !== 3 || a[0] !== 40 ||
		    a[1] !== 2 || a[2] !== 0 || a.constructor !== Uint8Array) throw 5;
		if (Uint8Array.of().length !== 0 || Int8Array.of(-1, 257)[1] !== 1 ||
		    Uint16Array.of(-1)[0] !== 65535 || Uint32Array.of(-1)[0] !== 4294967295 ||
		    Int16Array.of(-1)[0] !== -1 || Int32Array.of(-1)[0] !== -1) throw 6;
		const clamped = Uint8ClampedArray.of(2.5, -1, 300);
		if (clamped[0] !== 2 || clamped[1] !== 0 || clamped[2] !== 255) throw 7;
		const f32 = Float32Array.of(1.5, NaN);
		const f64 = Float64Array.of(NaN, undefined, -0);
		const f16 = Float16Array.of(40, 2.5);
		if (f32[0] !== 1.5 || !Number.isNaN(f32[1]) || !Number.isNaN(f64[0]) ||
		    !Number.isNaN(f64[1]) || !Object.is(f64[2], -0) || f16[0] !== 40 ||
		    f16[1] !== 2.5) throw 8;
		const bi = BigInt64Array.of(40n, '2', true);
		const bu = BigUint64Array.of(-1n, '0x10');
		if (bi[0] !== 40n || bi[1] !== 2n || bi[2] !== 1n ||
		    bu[0] !== 0xffffffffffffffffn || bu[1] !== 16n) throw 9;
		for (const C of [Uint8Array, Int8Array, Uint16Array, Float64Array,
		    BigInt64Array, BigUint64Array]) {
			try { C.of(Symbol()); throw 10; }
			catch (e) { if (!(e instanceof TypeError)) throw e; }
		}
		for (const C of [BigInt64Array, BigUint64Array]) {
			try { C.of(1); throw 11; }
			catch (e) { if (!(e instanceof TypeError)) throw e; }
		}
		const custom = new Uint8Array(4);
		custom[3] = 7;
		let calls = 0;
		const ctor = function(len) {
			if (arguments.length !== 1 || len !== 3) throw 12;
			calls++;
			return custom;
		};
		const result = Uint8Array.of.call(ctor, 40, 2, 3);
		if (result !== custom || calls !== 1 || custom[0] !== 40 ||
		    custom[1] !== 2 || custom[2] !== 3 || custom[3] !== 7) throw 13;
		const big = Uint8Array.of.call(function() { return new BigInt64Array(2); }, 1n, 2n);
		if (!(big instanceof BigInt64Array) || big[0] !== 1n || big[1] !== 2n) throw 14;
		try {
			Uint8Array.of.call(function() { return new BigInt64Array(2); }, 1, 2);
			throw 15;
		} catch (e) { if (!(e instanceof TypeError)) throw e; }
		for (const bad of [
			function() { return new Uint8Array(1); },
			function() { return {}; },
			function() { return new ArrayBuffer(8); },
		]) {
			try { Uint8Array.of.call(bad, 1, 2); throw 16; }
			catch (e) { if (!(e instanceof TypeError)) throw e; }
		}
		const marker = new Error();
		try {
			Uint8Array.of.call(function() { throw marker; }, 1, 2);
			throw 17;
		} catch (e) { if (e !== marker) throw e; }
		try { Uint8Array.of.call({m() {}}, 1); throw 18; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		let last = '';
		const obj1 = {valueOf() { last += '1'; return 40; }};
		const obj2 = {valueOf() { last += '2'; throw marker; }};
		try { Uint8Array.of(obj1, obj2, obj1); throw 19; }
		catch (e) { if (e !== marker || last !== '12') throw e; }
		const rab = new ArrayBuffer(3, {maxByteLength: 4});
		const ta = new Int8Array(rab);
		let trace = '';
		const one = {valueOf() { rab.resize(0); trace += 'a'; return 1; }};
		const two = {valueOf() { rab.resize(4); trace += 'b'; return 2; }};
		const res = Int8Array.of.call(function() { return ta; }, one, two, 3);
		if (res !== ta || trace !== 'ab' || ta.length !== 4 || ta[0] !== 0 ||
		    ta[1] !== 2 || ta[2] !== 3 || ta[3] !== 0) throw 20;
		const missing = new ArrayBuffer(4, {maxByteLength: 8});
		const view = new Int8Array(missing);
		try {
			Int8Array.of.call(function() { missing.resize(0); return view; }, 1, 2);
			throw 21;
		} catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw 42;
	",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter, 2),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn typed_array_of_resumes_across_snapshots_and_tiny_budgets() {
	let mut bytes = vec![0; 128 * 1024];
	let mut destination = vec![0; bytes.len()];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		let trace = '';
		const rab = new ArrayBuffer(3, {maxByteLength: 4});
		const ta = new Int8Array(rab);
		const one = {valueOf() { rab.resize(0); trace += 'a'; return 1; }};
		const two = {valueOf() { rab.resize(4); trace += 'b'; return 2; }};
		const target = Int8Array.of.call(
			function(len) { if (len !== 3) throw 1; return ta; },
			one, two, 3
		);
		if (target !== ta || trace !== 'ab' || ta.length !== 4 ||
		    ta[0] !== 0 || ta[1] !== 2 || ta[2] !== 3) throw 2;
		const bi = BigInt64Array.of(40n, {
			valueOf() { trace += 'c'; return '2'; }
		});
		if (bi[0] !== 40n || bi[1] !== 2n || trace !== 'abc') throw 3;
		try {
			Uint8Array.of.call(function() { return new Uint8Array(1); }, 1, 2);
			throw 4;
		} catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw 42;
	",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1800 {
		let status = interpreter.step(19);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected, "boundary {boundary}");
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut bytes, &mut destination);
		interpreter =
			Interpreter::restore(&mut bytes, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("typed array of snapshots did not finish");
}

#[test]
fn typed_array_of_resumes_after_memory_replacement() {
	let mut small = [0; 64 * 230];
	let mut medium = [0; 64 * 900];
	let mut interpreter = Interpreter::new(&mut small).unwrap();
	interpreter
		.start_module(
			"
		const args = new Uint8Array(100).fill(3);
		const result = Reflect.apply(Float64Array.of, Float64Array, args);
		if (result.length !== 100 || result[0] !== 3 || result[99] !== 3) throw 1;
		throw 42;
	",
		)
		.unwrap();
	assert_eq!(drive(&mut interpreter, 5), StepStatus::MemoryExhausted);
	let mut interpreter = interpreter.replace_memory(&mut medium).unwrap();
	small.fill(0xff);
	assert_eq!(
		drive(&mut interpreter, 7),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn typed_array_from_collects_sources_maps_and_validates_targets() {
	let mut bytes = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		const TypedArray = Object.getPrototypeOf(Int8Array);
		const desc = Object.getOwnPropertyDescriptor(TypedArray, 'from');
		if (typeof desc.value !== 'function' || desc.value !== Uint8Array.from ||
		    Uint8Array.hasOwnProperty('from') || BigInt64Array.hasOwnProperty('from') ||
		    desc.value.name !== 'from' || desc.value.length !== 1 ||
		    !desc.writable || desc.enumerable || !desc.configurable) throw 1;
		try { new (TypedArray.from)([1]); throw 2; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		for (const bad of [null, undefined, {}, [], function() {}, (() => {})]) {
			try { TypedArray.from.call(bad, [1]); throw 3; }
			catch (e) { if (!(e instanceof TypeError)) throw e; }
		}
		for (const bad of [null, 42, '', {}, [], true, Symbol('x')]) {
			let touched = false;
			const source = {};
			Object.defineProperty(source, Symbol.iterator, {
				get() { touched = true; throw 4; }
			});
			try { Uint8Array.from(source, bad); throw 5; }
			catch (e) { if (!(e instanceof TypeError) || touched) throw e; }
		}
		for (const bad of [undefined, null]) {
			try { Uint8Array.from(bad); throw 6; }
			catch (e) { if (!(e instanceof TypeError)) throw e; }
		}
		if (Uint8Array.from(5).length !== 0) throw 7;
		try { Uint8Array.from(undefined, x => x); throw 7; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		const arrayLikeLog = [];
		const arrayLike = {
			get length() { arrayLikeLog.push('len'); return 3; },
			get 0() { arrayLikeLog.push('0'); return 10; },
			get 1() { arrayLikeLog.push('1'); return 20; },
			get 2() { arrayLikeLog.push('2'); return 30; }
		};
		const ctx = { tag: 'ctx' };
		const mapped = Int8Array.from.call(function(len) {
			arrayLikeLog.push('ctor:' + len);
			return new Int8Array(len);
		}, arrayLike, function(value, index) {
			arrayLikeLog.push('map:' + index + ':' + this.tag);
			return value + index;
		}, ctx);
		if (mapped.length !== 3 || mapped[0] !== 10 || mapped[1] !== 21 ||
		    mapped[2] !== 32 ||
		    arrayLikeLog.join(',') !== 'len,ctor:3,0,map:0:ctx,1,map:1:ctx,2,map:2:ctx') throw 8;
		const iterLog = [];
		const iterable = {
			[Symbol.iterator]() {
				iterLog.push('iterator');
				let index = 0;
				return {
					next() {
						iterLog.push('next:' + index);
						if (index >= 2) return { done: true };
						return { done: false, value: [5, 6][index++] };
					}
				};
			}
		};
		const fromIterable = Int8Array.from.call(function(len) {
			iterLog.push('ctor:' + len);
			return new Int8Array(len);
		}, iterable, function(value, index) {
			iterLog.push('map:' + index);
			return value * 2;
		});
		if (fromIterable.length !== 2 || fromIterable[0] !== 10 || fromIterable[1] !== 12 ||
		    iterLog.join(',') !== 'iterator,next:0,next:1,next:2,ctor:2,map:0,map:1') throw 9;
		const changed = [0, { valueOf() { changed.length = 0; return 100; } }, 2];
		const fromChanged = Int32Array.from(changed);
		if (fromChanged.length !== 3 || fromChanged[0] !== 0 ||
		    fromChanged[1] !== 100 || fromChanged[2] !== 2) throw 10;
		const typedSource = new Int16Array([1, -1, 300]);
		const converted = Int8Array.from(typedSource);
		const typedMapped = Int8Array.from(typedSource, (value, index) => value + index);
		if (converted[0] !== 1 || converted[1] !== -1 || converted[2] !== 44 ||
		    typedMapped[0] !== 1 || typedMapped[1] !== 0 || typedMapped[2] !== 46) throw 11;
		const big = BigInt64Array.from(['3', 4n, true]);
		const bigMapped = BigInt64Array.from([1n, 2n], (value, index) => value + BigInt(index));
		if (big[0] !== 3n || big[1] !== 4n || big[2] !== 1n ||
		    bigMapped[0] !== 1n || bigMapped[1] !== 3n) throw 12;
		for (const run of [
			() => Int8Array.from([1n, 2n]),
			() => BigInt64Array.from([1, 2]),
			() => BigInt64Array.from([1n], () => 1)
		]) {
			try { run(); throw 13; }
			catch (e) { if (!(e instanceof TypeError)) throw e; }
		}
		const customTarget = new Int8Array(3);
		customTarget[2] = 9;
		const custom = Int8Array.from.call(function(len) {
			if (len !== 2) throw 14;
			return customTarget;
		}, [1, 2], value => value * 10);
		if (custom !== customTarget || custom[0] !== 10 || custom[1] !== 20 ||
		    custom[2] !== 9) throw 15;
		for (const ctor of [
			function() { return new Int8Array(1); },
			function() { return {}; },
			function() { return new ArrayBuffer(8); }
		]) {
			let mapperCalls = 0;
			try {
				Int8Array.from.call(ctor, [1, 2], value => { mapperCalls++; return value; });
				throw 16;
			} catch (e) { if (!(e instanceof TypeError) || mapperCalls !== 0) throw e; }
		}
		class Sub extends Uint8Array {}
		const subclass = TypedArray.from.call(Sub, [1, 2, 3]);
		if (!(subclass instanceof Sub) || subclass[2] !== 3) throw 17;
		const ab = new ArrayBuffer(3);
		const detachedTarget = new Int8Array(ab);
		const detached = Int32Array.from.call(function() { return detachedTarget; },
			[0, 1, 2], value => {
				if (value === 1) ab.transfer();
				return value + 10;
			});
		if (detached !== detachedTarget || detached.length !== 0) throw 18;
		const rab = new ArrayBuffer(3, {maxByteLength: 5});
		const resizedTarget = new Int8Array(rab);
		const resized = Int32Array.from.call(function() { return resizedTarget; },
			[0, 1, 2], value => {
				if (value === 1) rab.resize(1);
				return value + 10;
			});
		if (resized !== resizedTarget || resized.length !== 1 || resized[0] !== 10) throw 19;
		try { Int8Array.from({ length: Infinity }); throw 20; }
		catch (e) { if (!(e instanceof RangeError)) throw e; }
		const marker = new Error();
		try {
			Int8Array.from({ get length() { throw marker; } });
			throw 21;
		} catch (e) { if (e !== marker) throw e; }
		throw 42;
	",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter, 16),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn typed_array_from_resumes_across_snapshots_and_tiny_budgets() {
	let mut bytes = vec![0; 192 * 1024];
	let mut destination = vec![0; bytes.len()];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		let trace = '';
		const arrayLike = {
			get length() { trace += 'L'; return 3; },
			get 0() { trace += '0'; return 1; },
			get 1() { trace += '1'; return 2; },
			get 2() { trace += '2'; return 3; }
		};
		const mapped = Int8Array.from.call(function(len) {
			if (len !== 3) throw 1;
			return new Int8Array(len);
		}, arrayLike, function(value, index) {
			trace += 'm' + index;
			return value + index;
		});
		if (mapped[0] !== 1 || mapped[1] !== 3 || mapped[2] !== 5 ||
		    trace !== 'L0m01m12m2') throw 2;
		trace = '';
		const iterable = {
			[Symbol.iterator]() {
				let index = 0;
				return {
					next() {
						trace += 'n' + index;
						if (index >= 2) return { done: true };
						return { done: false, value: index++ };
					}
				};
			}
		};
		const big = BigInt64Array.from(iterable, function(value, index) {
			trace += 'b' + index;
			return BigInt(value + index);
		});
		if (big[0] !== 0n || big[1] !== 2n ||
		    trace !== 'n0n1n2b0b1') throw 3;
		const rab = new ArrayBuffer(3, {maxByteLength: 4});
		const target = new Int8Array(rab);
		const result = Int32Array.from.call(function() { return target; },
			[0, 1, 2], value => {
				if (value === 1) rab.resize(1);
				return value + 10;
			});
		if (result !== target || result.length !== 1 || result[0] !== 10) throw 4;
		try {
			Uint8Array.from.call(function() { return new Uint8Array(1); }, [1, 2]);
			throw 5;
		} catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw 42;
	",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..3200 {
		let status = interpreter.step(17);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected, "boundary {boundary}");
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut bytes, &mut destination);
		interpreter =
			Interpreter::restore(&mut bytes, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("typed array from snapshots did not finish");
}

#[test]
fn typed_array_from_resumes_after_memory_replacement() {
	let mut small = [0; 64 * 240];
	let mut medium = [0; 64 * 900];
	let mut interpreter = Interpreter::new(&mut small).unwrap();
	interpreter
		.start_module(
			"
		const result = Int8Array.from({ length: 100 }, function(value, index) {
			return index;
		});
		if (result.length !== 100 || result[0] !== 0 || result[99] !== 99) throw 1;
		throw 42;
	",
		)
		.unwrap();
	assert_eq!(drive(&mut interpreter, 5), StepStatus::MemoryExhausted);
	let mut interpreter = interpreter.replace_memory(&mut medium).unwrap();
	small.fill(0xff);
	assert_eq!(
		drive(&mut interpreter, 7),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn a_buffer_builder_can_be_moved_and_restored_mid_allocation() {
	let mut small = [0; 64 * 220];
	let mut medium = [0; 64 * 244];
	let mut large = [0; 64 * 500];
	let mut interpreter = Interpreter::new(&mut small).unwrap();
	interpreter
		.start_module(
			"const a = new Uint8Array(8192); a[8191] = 300; throw a[8191];",
		)
		.unwrap();
	assert_eq!(drive(&mut interpreter, 3), StepStatus::MemoryExhausted);

	let mut interpreter = interpreter.replace_memory(&mut medium).unwrap();
	small.fill(0xff);
	assert_eq!(interpreter.step(10), StepStatus::BudgetExhausted);
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();

	let mut restored = Interpreter::restore(&mut large, &image).unwrap();
	assert_eq!(
		drive(&mut restored, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(44.0)))
	);
}

#[test]
fn array_buffers_coerce_size_and_expose_their_ordinary_prototype() {
	let mut bytes = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		let calls = 0;
		const size = {valueOf() { calls++; return ' 40.9 '; }};
		class Buffer extends ArrayBuffer { extra = 2; }
		const buffer = new Buffer(size);
		const desc = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, 'byteLength');
		if (calls !== 1 || !(buffer instanceof Buffer && buffer instanceof ArrayBuffer) ||
		    Object.getPrototypeOf(buffer) !== Buffer.prototype ||
		    Object.getPrototypeOf(ArrayBuffer.prototype) !== Object.prototype ||
		    Object.hasOwn(buffer, 'byteLength') ||
		    desc.enumerable || !desc.configurable || desc.set !== undefined ||
		    desc.get.name !== 'get byteLength' || desc.get.length !== 0 ||
		    buffer.byteLength !== 40 || buffer.maxByteLength !== 40 ||
		    buffer.resizable !== false || buffer.detached !== false ||
		    ArrayBuffer.name !== 'ArrayBuffer' || ArrayBuffer.length !== 1 ||
		    Object.prototype.toString.call(buffer) !== '[object ArrayBuffer]') throw 1;
		if (new ArrayBuffer(undefined).byteLength !== 0 ||
		    new ArrayBuffer(-0.9).byteLength !== 0 ||
		    new ArrayBuffer(true).byteLength !== 1) throw 2;
		try { ArrayBuffer(size); throw 3; }
		catch (e) { if (e.constructor !== TypeError || calls !== 1) throw e; }
		try { new ArrayBuffer(Symbol()); throw 4; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { new ArrayBuffer(Infinity); throw 5; }
		catch (e) { if (e.constructor !== RangeError) throw e; }
		try { desc.get.call(Object.create(buffer)); throw 6; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		Object.defineProperties(buffer, {note: {value: 2}});
		const view = new DataView(buffer);
		if (!Reflect.setPrototypeOf(buffer, null) || buffer instanceof ArrayBuffer ||
		    buffer.byteLength !== undefined || desc.get.call(buffer) !== 40 ||
		    Object.prototype.toString.call(buffer) !== '[object Object]') throw 7;
		Object.freeze(buffer);
		view.setUint8(0, desc.get.call(buffer));
		if (Object.isFrozen(buffer)) throw view.getUint8(0) + buffer.note;
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1800 {
		let status = interpreter.step(31);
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
		assert_eq!(drive(&mut restored, 2), expected);
	}
	panic!("array buffer construction did not finish");
}

#[test]
fn resizing_buffers_preserves_bytes_and_updates_views_after_restoration() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		let order = '';
		const size = {valueOf() { order += 's'; return 61; }};
		const options = {get maxByteLength() {
			order += 'g';
			return {valueOf() { order += 'm'; return 200.5; }};
		}};
		const buffer = new ArrayBuffer(size, options);
		if (order !== 'sgm' || !buffer.resizable || buffer.maxByteLength !== 200) throw 1;
		const raw = new Uint8Array(buffer);
		const tracking = new DataView(buffer, 31);
		const typed = new Uint16Array(buffer, 30);
		const fixed = new DataView(buffer, 30, 16);
		const fixedTyped = new Uint8Array(buffer, 30, 16);
		const iterator = fixedTyped.values();
		if (typed.length !== 15 || fixed.byteLength !== 16 || raw.length !== 61) throw 2;
		raw[31] = 5; raw[32] = 9; raw[60] = 99;
		if (buffer.resize({valueOf() { order += 'r'; return 32; }}) !== undefined ||
		    buffer.byteLength !== 32 || tracking.byteLength !== 1 || tracking.getUint8(0) !== 5 ||
		    typed.length !== 1 || fixedTyped.length !== 0 || fixedTyped.byteOffset !== 0 ||
		    fixedTyped[0] !== undefined || fixed.buffer !== buffer) throw 3;
		try { fixed.byteOffset; throw 4; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { iterator.next(); throw 5; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		buffer.resize(70);
		if (fixed.byteLength !== 16 || fixedTyped.byteOffset !== 30 || raw[60] !== 0 ||
		    raw[32] !== 0 || raw[31] !== 5 || iterator.next().done) throw 6;
		buffer.resize(31);
		buffer.resize(65);
		if (raw[31] !== 0 || raw[64] !== 0 || tracking.byteLength !== 34 ||
		    typed.length !== 17 || typed.byteLength !== 34) throw 7;
		try { fixed.setUint8(0, {valueOf() { buffer.resize(30); return 42; }}); throw 8; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { buffer.resize(201); throw 9; }
		catch (e) { if (e.constructor !== RangeError) throw e; }
		try { new ArrayBuffer(2, {maxByteLength: 1}); throw 10; }
		catch (e) { if (e.constructor !== RangeError) throw e; }
		try { new ArrayBuffer(1).resize({valueOf() { order += '?'; return 2; }}); throw 11; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		if (order === 'sgmr' && buffer.byteLength === 30) throw 42;
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1800 {
		let status = interpreter.step(43);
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
		assert_eq!(drive(&mut restored, 3), expected);
	}
	panic!("array buffer resize did not finish");
}

#[test]
fn buffer_growth_resumes_with_new_memory_without_replaying_coercion() {
	let binding = BindingId(1);
	let bindings = [NativeBinding {
		id: binding,
		max_step_work: NonZeroU64::MIN,
		step: |calls: &mut usize, _| {
			*calls += 1;
			NativeStep {
				action: NativeAction::Return(Value::Undefined),
				work: NonZeroU64::MIN,
			}
		},
	}];
	let drive_with = |interpreter: &mut Interpreter<'_>, calls: &mut usize| {
		for _ in 0..13_000 {
			let status = interpreter.step_with(7, calls, &bindings);
			if status != StepStatus::BudgetExhausted {
				return status;
			}
		}
		panic!("buffer growth did not finish");
	};
	let mut calls = 0;
	let mut small = [0; 24 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut small).unwrap();
	interpreter.define_native("mark", binding).unwrap();
	interpreter
		.start_module(
			"
		let calls = 0;
		const buffer = new ArrayBuffer(1, {maxByteLength: 24576});
		const view = new Uint8Array(buffer);
		view[0] = 41;
		buffer.resize({valueOf() { mark(); calls++; return 24576; }});
		if (view.length === 24576 && view[24575] === 0)
			throw view[0] + calls;
	",
		)
		.unwrap();
	assert_eq!(
		drive_with(&mut interpreter, &mut calls),
		StepStatus::MemoryExhausted
	);
	assert_eq!(calls, 1);
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut restored = Interpreter::restore(&mut destination, &image).unwrap();
	assert_eq!(
		drive_with(&mut restored, &mut calls),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(calls, 1);
}

#[test]
fn array_buffer_transfer_preserves_bytes_and_detaches_original_views() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		class Buffer extends ArrayBuffer {}
		let calls = 0;
		const source = new Buffer(4097, {maxByteLength: 4128});
		const typed = new Uint8Array(source);
		const original = new DataView(source);
		original.setUint8(0, 40); original.setUint8(64, 2);
		try { source.transfer(4129); throw 1; }
		catch (e) { if (e.constructor !== RangeError || source.detached) throw e; }
		const grown = source.transfer({valueOf() { calls++; return 4101.9; }});
		if (grown === source || Object.getPrototypeOf(grown) !== ArrayBuffer.prototype ||
		    !grown.resizable || grown.maxByteLength !== 4128 || grown.byteLength !== 4101 ||
		    !source.detached || source.maxByteLength !== 0 || !source.resizable ||
		    source.byteLength !== 0 || typed.length !== 0 || typed[0] !== undefined ||
		    !ArrayBuffer.isView(typed) || original.buffer !== source) throw 2;
		try { original.byteLength; throw 3; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { new DataView(source); throw 4; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { new Uint16Array(source); throw 5; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { source.resize({valueOf() { calls++; return 0; }}); throw 6; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { source.transfer(-1); throw 7; }
		catch (e) { if (e.constructor !== RangeError) throw e; }
		const moved = grown.transfer();
		const fixed = moved.transferToFixedLength(4200);
		const view = new DataView(fixed);
		if (!grown.detached || !moved.detached || fixed.resizable ||
		    fixed.maxByteLength !== 4200 || view.getUint8(4100) !== 0 ||
		    view.getUint8(4199) !== 0 || calls !== 2 ||
		    fixed.transfer.length !== 0 || fixed.transferToFixedLength.length !== 0) throw 8;
		throw view.getUint8(0) + view.getUint8(64);
	").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1800 {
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
		assert_eq!(drive(&mut restored, 3), expected);
	}
	panic!("array buffer transfer did not finish");
}

#[test]
fn transferring_rechecks_detachment_after_user_conversion() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const source = new ArrayBuffer(70);
		new DataView(source).setUint8(0, 42);
		let destination;
		try {
			source.transfer({valueOf() { destination = source.transfer(1); return 70; }});
			throw 1;
		} catch (e) {
			if (e.constructor !== TypeError) throw e;
		}
		if (source.detached && destination.byteLength === 1)
		    throw new DataView(destination).getUint8(0);
	").unwrap();
	assert_eq!(
		drive(&mut interpreter, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn array_buffer_slice_copies_unaligned_ranges_across_restoration() {
	let mut bytes = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		const source = new ArrayBuffer(547, {maxByteLength: 600});
		const view = new DataView(source);
		view.setUint8(31, 40); view.setUint8(32, 2);
		view.setUint8(63, 3); view.setUint8(64, 4);
		view.setUint8(543, 5);
		const result = source.slice(31, 544);
		const copy = new DataView(result);
		if (source.slice.length !== 2 || source.detached || result.resizable ||
		    result.byteLength !== 513 ||
		    copy.getUint8(0) !== 40 || copy.getUint8(1) !== 2 ||
		    copy.getUint8(32) !== 3 || copy.getUint8(33) !== 4 ||
		    copy.getUint8(512) !== 5 ||
		    source.slice(10, 5).byteLength !== 0 ||
		    source.slice().byteLength !== 547 ||
		    source.slice(-4, -1).byteLength !== 3 ||
		    source.slice(-4.9, undefined).byteLength !== 4) throw 1;
		copy.setUint8(0, 99);
		throw view.getUint8(31) + copy.getUint8(1);
	",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1200 {
		let status = interpreter.step(31);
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
		assert_eq!(drive(&mut restored, 3), expected);
	}
	panic!("array buffer slice did not finish");
}

#[test]
fn array_buffer_slice_checks_species_after_converting_the_range() {
	let mut bytes = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		const source = new ArrayBuffer(65, {maxByteLength: 70});
		const view = new DataView(source);
		view.setUint8(31, 40); view.setUint8(32, 2); view.setUint8(33, 90);
		const target = new ArrayBuffer(5);
		const output = new DataView(target);
		output.setUint8(2, 15); output.setUint8(3, 16);
		let trace = '';
		Object.defineProperty(source, 'constructor', {
			configurable: true,
			get() {
				trace += 'c';
				return {get [Symbol.species]() {
					trace += 'p';
					return function Factory(length) {
						trace += 'f';
						if (length !== 4) throw 1;
						source.resize(33);
						return target;
					};
				}};
			}
		});
		if (source.slice(
			{valueOf() { trace += 's'; return 31; }},
			{valueOf() { trace += 'e'; return 35; }}
		) !== target || trace !== 'secpf' ||
		    output.getUint8(2) !== 15 || output.getUint8(3) !== 16) throw 2;
		for (const constructor of [
			1,
			{[Symbol.species]: () => target},
			{[Symbol.species]: function() { return source; }},
			{[Symbol.species]: function() { return new ArrayBuffer(1); }},
			{[Symbol.species]: function() { return new Uint8Array(5); }},
			{[Symbol.species]: function() {
				const detached = new ArrayBuffer(5);
				detached.transfer();
				return detached;
			}}
		]) {
			Object.defineProperty(source, 'constructor', {value: constructor});
			try { source.slice(0, 4); throw 3; }
			catch (e) { if (e.constructor !== TypeError) throw e; }
		}
		Object.defineProperty(source, 'constructor', {value: {
			get [Symbol.species]() {
				source.transfer();
				return null;
			}
		}});
		try { source.slice(0, 4); throw 4; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		if (source.detached) throw output.getUint8(0) + output.getUint8(1);
	",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn array_buffer_slice_inherits_the_species_accessor_on_subclasses() {
	let mut bytes = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const descriptor = Object.getOwnPropertyDescriptor(ArrayBuffer, Symbol.species);
		const other = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array), Symbol.species);
		if (typeof descriptor.get !== 'function' ||
		    descriptor.get === other.get ||
		    descriptor.get.name !== 'get [Symbol.species]' ||
		    descriptor.get.length !== 0 || descriptor.set !== undefined ||
		    descriptor.enumerable || !descriptor.configurable ||
		    descriptor.get.call('receiver') !== 'receiver' ||
		    ArrayBuffer[Symbol.species] !== ArrayBuffer) throw 1;
		class Buffer extends ArrayBuffer {
			constructor(size) {
				super(size, {maxByteLength: size + 2});
				this.requested = size;
			}
		}
		if (Buffer[Symbol.species] !== Buffer ||
		    Object.getPrototypeOf(Buffer) !== ArrayBuffer ||
		    Object.hasOwn(Buffer, Symbol.species)) throw 2;
		const source = new Buffer(40);
		new DataView(source).setUint8(31, 42);
		const derived = source.slice(31, 33);
		if (!(derived instanceof Buffer) || derived.requested !== 2 ||
		    !derived.resizable || derived.maxByteLength !== 4) throw 3;
		Object.defineProperty(Buffer, Symbol.species, {value: undefined, configurable: true});
		const base = source.slice(31, 33);
		if (Object.getPrototypeOf(base) !== ArrayBuffer.prototype ||
		    base.resizable || base.requested !== undefined) throw 4;
		delete Buffer[Symbol.species];
		if (Buffer[Symbol.species] !== Buffer) throw 5;
		throw new DataView(base).getUint8(0);
	").unwrap();
	assert_eq!(
		drive(&mut interpreter, 3),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn float16_uses_round_to_nearest_even_and_preserves_subnormals() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(
		"const a = new Float16Array(3); a[0] = 2049 / 2048; a[1] = 2051 / 2048; a[2] = 1 / 16777216; throw a[0] === 1 && a[1] === 513 / 512 && a[2] === 1 / 16777216 && Math.f16round(2051 / 2048) === a[1];",
	).unwrap();
	assert_eq!(
		drive(&mut interpreter, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
	);
}

#[test]
fn data_views_share_unaligned_bytes_in_both_byte_orders() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("
		const buffer = new ArrayBuffer(128);
		const octets = new Uint8Array(buffer);
		const view = new DataView(buffer, 3, 90);
		if (view.buffer !== buffer || view.byteOffset !== 3 || view.byteLength !== 90 ||
		    !(view instanceof DataView) || Object.getPrototypeOf(view) !== DataView.prototype ||
		    Object.prototype.toString.call(view) !== '[object DataView]') throw 1;
		view.setUint32(27, 0xFEDCBA98);
		if (octets[30] !== 0xFE || octets[31] !== 0xDC ||
		    octets[32] !== 0xBA || octets[33] !== 0x98 ||
		    view.getUint32(27, true) !== 0x98BADCFE ||
		    view.getInt16(27) !== -292) throw 2;
		view.setFloat64(60, 42.5, true);
		view.setFloat16(31, 2051 / 2048);
		view.setInt8(0, 255);
		view.setFloat32(3, -0, true);
		view.stamp = 42;
		if (view.getFloat64(60, true) !== 42.5 || view.getFloat16(31) !== 513 / 512 ||
		    view.getInt8(0) !== -1 || view.getUint8(0) !== 255 ||
		    !Object.is(view.getFloat32(3, true), -0) ||
		    Object.getOwnPropertyDescriptor(DataView.prototype, 'byteLength').get.call(view) !== 90 ||
		    view.setFloat64.name !== 'setFloat64' || view.getFloat64.length !== 1 ||
		    view.setFloat64.length !== 2 || DataView.length !== 1) throw 3;
		throw view.stamp;
	").unwrap();
	assert_eq!(
		drive(&mut interpreter, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn data_view_checks_receiver_and_coercions_in_abstract_operation_order() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		let effects = '';
		const buffer = new ArrayBuffer(12);
		const offset = {valueOf() { effects += 'o'; return 2.8; }};
		const length = {valueOf() { effects += 'l'; return 5.7; }};
		const view = new DataView(buffer, offset, length);
		if (view.byteOffset !== 2 || view.byteLength !== 5 ||
		    new DataView(buffer, -0.5).byteLength !== 12 ||
		    new DataView(buffer, 12).byteLength !== 0 ||
		    new DataView(buffer, 1, null).byteLength !== 0) throw 1;
		try { DataView(buffer, offset); throw 2; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { new DataView({}, offset, length); throw 3; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { new DataView(buffer, 13, length); throw 4; }
		catch (e) { if (e.constructor !== RangeError) throw e; }
		try { view.getUint8.call({}, offset); throw 5; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		const value = {valueOf() { effects += 'v'; return 42; }};
		try { view.setInt16(4294967296, value); throw 6; }
		catch (e) { if (e.constructor !== RangeError) throw e; }
		try { view.setUint8(-1, value); throw 7; }
		catch (e) { if (e.constructor !== RangeError) throw e; }
		try { view.setUint8(90, Symbol()); throw 8; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try { DataView.prototype.byteLength; throw 9; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		view.setUint16(0, 42, {valueOf() { throw 10; }});
		if (effects === 'olv') throw view.getUint16(0, true);
	",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn data_view_saves_numeric_conversion_and_page_access_progress() {
	let mut bytes = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		let calls = 0;
		const buffer = new ArrayBuffer(512);
		const view = new DataView(buffer, 1);
		view.setFloat64({valueOf() { calls++; return 190; }},
		    {valueOf() { calls++; return 21; }});
		const alias = new DataView(buffer, 191, 8);
		throw calls === 2 ? alias.getFloat64() + view.getFloat64(190) : 900;
	",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1800 {
		let status = interpreter.step(7);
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
		assert_eq!(drive(&mut restored, 1), expected);
	}
	panic!("data view did not finish");
}

#[test]
fn data_view_bigints_keep_all_bits_through_coercion_and_snapshot() {
	let source = r#"
		const buffer = new ArrayBuffer(96);
		const view = new DataView(buffer);
		const bytes = new Uint8Array(buffer);
		let trace = '';
		const offset = { valueOf() { trace += 'offset;'; return 29; } };
		const input = { [Symbol.toPrimitive](hint) {
			if (hint !== 'number') throw 1;
			trace += 'value;';
			return ' -18446744073709551617 ';
		} };
		view.setBigUint64(offset, input, true);
		if (trace !== 'offset;value;' || view.getBigInt64(29, true) !== -1n ||
		    view.getBigUint64(29, true) !== 0xffffffffffffffffn ||
		    bytes[29] !== 255 || bytes[36] !== 255) throw 2;
		view.setBigInt64(61, 0x0123456789abcdefn);
		if (view.getBigUint64(61) !== 0x0123456789abcdefn ||
		    view.getBigUint64(61, true) !== 0xefcdab8967452301n ||
		    bytes[61] !== 1 || bytes[68] !== 239) throw 3;
		view.setBigInt64(77, -0x8000000000000000n, true);
		if (view.getBigInt64(77, true) !== -0x8000000000000000n ||
		    view.getBigUint64(77, true) !== 0x8000000000000000n) throw 4;
		try { view.setBigInt64(-1, input); throw 5; }
		catch (error) {
			if (!(error instanceof RangeError) || trace !== 'offset;value;') throw error;
		}
		try { view.setBigInt64(94, input); throw 6; }
		catch (error) {
			if (!(error instanceof RangeError) || trace !== 'offset;value;value;') throw error;
		}
		try { view.setBigUint64(29, 1); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { DataView.prototype.getBigInt64.call({}); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		view.setBigInt64(29, '42');
		throw Number(view.getBigInt64(29));
	"#;
	let mut bytes = vec![0; 256 * 1024];
	let mut destination = vec![0; bytes.len()];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(27);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut bytes, &mut destination);
		interpreter =
			Interpreter::restore(&mut bytes, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt data view did not finish");
}

#[test]
fn bigint_typed_arrays_preserve_content_type_and_wrapping_across_snapshots() {
	let source = r#"
		let conversions = 0;
		const signed = new BigInt64Array([0x8000000000000000n, '18446744073709551615', true, 0n]);
		const unsigned = new BigUint64Array(signed.buffer);
		if (BigInt64Array.BYTES_PER_ELEMENT !== 8 || BigUint64Array.BYTES_PER_ELEMENT !== 8 ||
		    signed[0] !== -0x8000000000000000n || unsigned[0] !== 0x8000000000000000n ||
		    signed[1] !== -1n || unsigned[1] !== 0xffffffffffffffffn ||
		    signed[2] !== 1n || unsigned[3] !== 0n ||
		    Object.prototype.toString.call(signed) !== '[object BigInt64Array]') throw 1;
		const converted = { valueOf() { conversions++; return '-18446744073709551618'; } };
		if ((unsigned[2] = converted) !== converted ||
		    Object.getOwnPropertyDescriptor(signed, '2').value !== -2n || conversions !== 1) throw 2;
		Object.defineProperty(unsigned, '3', {value: '18446744073709551658'});
		if (signed[3] !== 42n || !signed.includes(-2n) || signed.includes(-2)) throw 3;
		const copy = new BigUint64Array(signed);
		copy.set(signed.subarray(1, 3), 0);
		copy.set({length: 1, 0: '5'}, 2);
		copy.fill(converted, 3);
		const slice = copy.slice(0, 3);
		if (slice.buffer === copy.buffer || slice.length !== 3 ||
		    slice[0] !== 0xffffffffffffffffn || slice[1] !== 0xfffffffffffffffen ||
		    slice[2] !== 5n || copy[3] !== 0xfffffffffffffffen || conversions !== 2) throw 4;
		const mapped = signed.map(value => value + 1n);
		if (mapped.join() !== '-9223372036854775807,0,-1,43' ||
		    Array.from(mapped.values())[2] !== -1n || mapped.filter(value => value > 0n)[0] !== 43n) throw 5;
		for (const action of [
		    () => new BigUint64Array([1]),
		    () => new Uint8Array(signed),
		    () => signed.set(new Uint8Array(0)),
		    () => signed.set([1]),
		    () => signed.fill(1),
		    () => { signed[0] = 1; },
		    () => { signed[100] = 1; },
		    () => signed.map(value => Number(value)),
		]) {
			try { action(); throw 6; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
		}
		const flipped = new BigInt64Array(2);
		flipped.constructor = {[Symbol.species]: Uint8Array};
		try { flipped.slice(); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw Number(signed[3]);
	"#;
	let mut bytes = vec![0; 384 * 1024];
	let mut destination = vec![0; bytes.len()];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1400 {
		let status = interpreter.step(43);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		core::mem::swap(&mut bytes, &mut destination);
		interpreter =
			Interpreter::restore(&mut bytes, &image).unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("BigInt typed arrays did not finish");
}

#[test]
fn subclasses_keep_data_view_state_and_the_new_target_prototype() {
	let mut bytes = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"
		let calls = 0;
		class Base extends DataView {
			constructor(buffer) {
				super(buffer, {valueOf() {calls++; return 1;}}, 8);
				this.setInt16(0, 40);
			}
			read() { return super.getInt16(0); }
		}
		class Derived extends Base {}
		class WithField extends DataView {
			tail = 2;
		}
		class Plain extends DataView {}
		const buffer = new ArrayBuffer(16);
		const value = new Derived(buffer);
		const other = new WithField(buffer, 2);
		const plain = new Plain(buffer, 3);
		const direct = new (DataView.bind(null, buffer, 1, 8))();
		const view = ArrayBuffer.isView;
		if (Object.getPrototypeOf(value) !== Derived.prototype ||
		    !(value instanceof Base && value instanceof DataView) ||
		    value.byteOffset !== 1 || value.byteLength !== 8 || calls !== 1 ||
		    other.byteOffset !== 2 || other.byteLength !== 14 ||
		    plain.byteOffset !== 3 || !(plain instanceof Plain) ||
		    direct.byteOffset !== 1 || direct.byteLength !== 8 ||
		    !view(value) || !view(other) || !view(new Uint8Array(buffer)) ||
		    view(buffer) || view(Object.create(DataView.prototype)) || view(null) ||
		    view() || view.name !== 'isView' || view.length !== 1) throw 900;
		throw value.read() + other.tail;
	",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1800 {
		let status = interpreter.step(19);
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
		assert_eq!(drive(&mut restored, 2), expected);
	}
	panic!("derived DataView did not finish");
}

#[test]
fn typed_array_of_retries_constructor_allocation() {
	for slots in 64..=196 {
		let mut memory = vec![0; slots * 64];
		let mut larger = vec![0; 32 * 1024];
		let mut vm = Interpreter::new(&mut memory).unwrap();
		vm.start_module("throw Uint8Array.of(42)[0];").unwrap();
		let mut status = drive(&mut vm, 11);
		if status == StepStatus::MemoryExhausted {
			vm = vm.replace_memory(&mut larger).unwrap();
			status = drive(&mut vm, 11);
		}
		assert_eq!(
			status,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{slots} slots"
		);
	}
}

#[test]
fn typed_array_to_locale_string_checks_receiver_and_uses_internal_length() {
	let mut memory = vec![0; 96 * 1024];
	let mut vm = Interpreter::new(&mut memory).unwrap();
	vm.start_module(r#"
		const method = Uint8Array.prototype.toLocaleString;
		for (const value of [null, undefined, 42, {}, [], new Proxy(new Uint8Array(2), {})]) {
			try { method.call(value); throw 1; }
			catch (e) { if (!(e instanceof TypeError)) throw e; }
		}
		const buffer = new ArrayBuffer(2, { maxByteLength: 4 });
		const view = new Uint8Array(buffer, 0, 2);
		view.set([4, 2]);
		Object.defineProperty(view, 'length', { get() { throw 2; } });
		if (method.call(view) !== '4,2' || BigInt64Array.of(1n, 2n).toLocaleString() !== '1,2') throw 3;
		buffer.resize(1);
		try { method.call(view); throw 4; }
		catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw 42;
	"#).unwrap();
	assert_eq!(
		drive(&mut vm, 7),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn typed_array_set_observes_receivers_and_rejects_invalid_numeric_indices() {
	let source = r#"
		function checkNumber() {
			let calls = 0;
			const value = {valueOf() { calls++; return 7; }};
			const TA = Uint8Array;
			Object.defineProperty(TA.prototype, 0, {
				get() { throw 1; },
				set() { throw 2; },
				configurable: true,
			});
			let target = new TA([0]);
			let receiver = Object.create(target);
			receiver[0] = value;
			if (calls !== 0 || target[0] !== 0 || receiver[0] !== value) throw 3;
			target = new TA([0]);
			receiver = new Proxy(Object.create(target), {
				defineProperty(object, key, descriptor) {
					Object.defineProperty(object, key, descriptor);
					return true;
				},
			});
			receiver[0] = value;
			if (calls !== 0 || target[0] !== 0 || receiver[0] !== value) throw 4;
			target = new TA([0]);
			receiver = Object.preventExtensions(Object.create(target));
			let threw = false;
			try { receiver[0] = value; } catch (error) { threw = error instanceof TypeError; }
			if (!threw || calls !== 0 || receiver.hasOwnProperty(0)) throw 5;
			target = new TA([0]);
			receiver = Object.setPrototypeOf([], target);
			receiver[0] = value;
			if (calls !== 0 || receiver[0] !== value || receiver.length !== 1 || target[0] !== 0) throw 6;
			target = new TA([0]);
			receiver = Object.setPrototypeOf([], target);
			receiver[1] = value;
			if (calls !== 0 || receiver.hasOwnProperty(1) || receiver.length !== 0) throw 7;
			target = new TA([0]);
			receiver = Object.setPrototypeOf(new String(''), target);
			receiver[0] = value;
			if (calls !== 0 || receiver[0] !== value || target[0] !== 0) throw 8;
			target = new TA([0]);
			receiver = Object.setPrototypeOf(new String(''), target);
			receiver[1] = value;
			if (calls !== 0 || receiver.hasOwnProperty(1)) throw 9;
			Object.defineProperty(TA.prototype, 1.5, {
				get() { throw 10; },
				set() { throw 11; },
				configurable: true,
			});
			target = new TA([0]);
			receiver = Object.create(target);
			receiver[1.5] = value;
			if (calls !== 0 || receiver.hasOwnProperty(1.5)) throw 12;
			if (!delete TA.prototype[1.5]) throw 13;
			delete TA.prototype[0];
		}
		function checkBigInt() {
			let calls = 0;
			const value = {valueOf() { calls++; return 2n; }};
			const TA = BigInt64Array;
			Object.defineProperty(TA.prototype, 0, {
				get() { throw 20; },
				set() { throw 21; },
				configurable: true,
			});
			const target = new TA([0n]);
			const receiver = Object.create(target);
			receiver[0] = value;
			if (calls !== 0 || target[0] !== 0n || receiver[0] !== value) throw 22;
			const invalid = new TA([0n]);
			const invalidReceiver = Object.setPrototypeOf([], invalid);
			invalidReceiver[1] = value;
			if (calls !== 0 || invalidReceiver.hasOwnProperty(1) || invalidReceiver.length !== 0) throw 23;
			delete TA.prototype[0];
		}
		checkNumber();
		checkBigInt();
		let conversions = 0;
		const box = {valueOf() { conversions++; return 1; }};
		const view = new Int32Array(10);
		if (!Reflect.set(Object.create(view), 100, box, view) || conversions !== 1) throw 30;
		let skipped = 0;
		const skippedBox = {valueOf() { skipped++; return 1; }};
		const source = new Uint8Array([0]);
		const plain = {};
		if (!Reflect.set(source, 5, skippedBox, plain) || skipped !== 0 ||
		    plain.hasOwnProperty(5) || !Reflect.set(source, '1.5', skippedBox, plain) ||
		    skipped !== 0 || plain.hasOwnProperty('1.5')) throw 31;
		let direct = 0;
		const directBox = {valueOf() { direct++; return 7; }};
		if (!Reflect.set(source, 5, directBox, source) || direct !== 1) throw 32;
		throw 42;
	"#;
	let mut memory = vec![0; 512 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..3200 {
		let status = interpreter.step(19);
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
	panic!("typed array receiver writes did not finish");
}
