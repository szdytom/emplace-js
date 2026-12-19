use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

#[test]
fn sequential_access_survives_resize_transfer_and_restore() {
	let source = "
        let b = new ArrayBuffer(192, {maxByteLength:256});
        let a = new Uint8Array(b);
        for (let i=0; i<192; ++i) a[i]=i;
        b.resize(32);
        b.resize(192);
        if (a[170] !== 0 || a[31] !== 31) throw -1;
        const v = new DataView(b);
        v.setUint32(95, 0xdeadbeef);
        if (a[96] !== 0xad || v.getUint32(95) !== 0xdeadbeef) throw -2;
        const copy = new Uint8Array(b.transfer());
        if (a.length !== 0 || copy[98] !== 0xef) throw -3;
        throw copy[31]+copy[11];";
	for budget in [83, 100000] {
		let mut region = vec![0; 256 * 1024];
		let mut vm = Interpreter::new(&mut region).unwrap();
		vm.start_module(source).unwrap();
		let mut status = vm.step(budget);
		for i in 0..1000 {
			if status != StepStatus::BudgetExhausted {
				break;
			}
			if i % 23 == 0 {
				let mut image = vec![0; vm.snapshot_size()];
				vm.capture(&mut image).unwrap();
				vm = Interpreter::restore(&mut region, &image).unwrap();
			}
			status = vm.step(budget);
		}
		assert_eq!(
			status,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
		);
	}
}
