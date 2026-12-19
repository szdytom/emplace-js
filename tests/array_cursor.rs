use emplace_js::{Interpreter, ScriptError, StepStatus, Value};
use std::fmt::Write;

#[test]
fn sparse_array_mutations_match_a_slot_model() {
	let mut seed = 0x170f_a2c3_u32;
	for _ in 0..12 {
		let mut slots = [None; 31];
		let mut source = String::from("const a=[];");
		for n in 1..=55 {
			seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
			let index = (seed as usize) % slots.len();
			match seed >> 29 {
				0 => {
					slots[index..].fill(None);
					write!(source, "a.length={index};").unwrap();
				}
				1 | 2 => {
					slots[index] = None;
					write!(source, "delete a[{index}];").unwrap();
				}
				_ => {
					slots[index] = Some(n);
					write!(source, "a[{index}]={n};").unwrap();
				}
			}
		}
		source.push_str("let v=0;for(let i=0;i<31;i++)v+=i*(a[i]??0);for(let i=30;i>=0;i--)v+=a[i]??0;throw v;");
		let expected = slots
			.iter()
			.enumerate()
			.map(|(i, s)| (i + 1) * s.unwrap_or(0))
			.sum::<usize>();
		let mut memory = vec![0; 512 * 1024];
		let mut vm = Interpreter::new(&mut memory).unwrap();
		vm.start_module(&source).unwrap();
		let mut status = vm.step(541);
		for i in 0..1000 {
			if status != StepStatus::BudgetExhausted {
				break;
			}
			if i % 7 == 0 {
				let mut image = vec![0; vm.snapshot_size()];
				vm.capture(&mut image).unwrap();
				vm = Interpreter::restore(&mut memory, &image).unwrap();
			}
			status = vm.step(541);
		}
		assert_eq!(
			status,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(
				expected as f64
			))),
			"{source}"
		);
	}
}

#[test]
fn indexed_scans_charge_the_same_work_at_each_budget() {
	let source = "const a=[];
        for(let i=0;i<75;i++) a.push(i);
        delete a[51];
        let sum=0;
        for(let i=0;i<60;i++) sum+=a[i*17%75]??0;
        throw sum;";
	let run = |budget| {
		let mut memory = vec![0; 512 * 1024];
		let mut vm = Interpreter::new(&mut memory).unwrap();
		vm.start_module(source).unwrap();
		for ticks in 0..100_000 {
			let status = vm.step(budget);
			if status != StepStatus::BudgetExhausted {
				return (ticks, status);
			}
		}
		panic!("unfinished search");
	};
	let (work, result) = run(1);
	let sum = (0..60)
		.map(|i| i * 17 % 75)
		.filter(|i| *i != 51)
		.sum::<i32>();
	assert_eq!(
		result,
		StepStatus::Failed(ScriptError::Thrown(Value::Number(f64::from(sum))))
	);
	for budget in [2, 13, 61, 256, 10000] {
		assert_eq!(run(budget), (work / budget, result));
	}
}
