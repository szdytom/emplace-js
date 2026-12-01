use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

const RESULT: StepStatus =
	StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));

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
	let mut memory = vec![0; 128 * 1024];
	let mut destination = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(&source).unwrap();
	for boundary in 0..400 {
		let status = interpreter.step(41);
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
	panic!("symbol registry evaluation did not finish");
}
