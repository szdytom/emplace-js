use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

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
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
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
