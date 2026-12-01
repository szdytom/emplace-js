use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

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
