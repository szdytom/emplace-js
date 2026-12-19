use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

#[test]
fn utf16_reads_can_restart_at_any_code_unit() {
	let pattern = "a中🍎β";
	let units: Vec<_> = pattern.repeat(47).encode_utf16().collect();
	let expected: u32 = (0..units.len())
		.chain((0..units.len()).map(|i| (i * 61) % units.len()))
		.map(|i| u32::from(units[i]))
		.sum();
	let source=format!("
        const s='{pattern}'.repeat(47), box=Object(s);
        let sum=0;
        for (let i=0; i<s.length; ++i) sum += s.charCodeAt(i);
        for (let i=0; i<s.length; ++i) sum += box[(i*61)%s.length].charCodeAt(0);
        if (s.codePointAt(2)!==0x1f34e || s.charCodeAt(3)!==0xdf4e) throw -1;
        throw sum;");
	for budget in [163, 100_000] {
		let mut region = vec![0; 1024 * 1024];
		let mut vm = Interpreter::new(&mut region).unwrap();
		vm.start_module(&source).unwrap();
		let mut status = vm.step(budget);
		for tick in 0..5000 {
			if status != StepStatus::BudgetExhausted {
				break;
			}
			if tick % 71 == 0 {
				let mut image = vec![0; vm.snapshot_size()];
				vm.capture(&mut image).unwrap();
				vm = Interpreter::restore(&mut region, &image).unwrap();
			}
			status = vm.step(budget);
		}
		assert_eq!(
			status,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(f64::from(
				expected
			))))
		);
	}
}
