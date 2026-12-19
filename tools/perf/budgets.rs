//! Standalone embedding probe. Link the same source against each engine.
use emplace_js::{Interpreter, ScriptError, StepStatus, Value};
use std::time::Instant;

fn main() {
	let budget: u64 = std::env::args().nth(1).unwrap().parse().unwrap();
	assert!(budget > 0);
	let mut memory = vec![0; 64 * 1024 * 1024];
	let mut vm = Interpreter::new(&mut memory).unwrap();
	let start = Instant::now();
	vm.start_module("let s=0; for(let i=0;i<30000;i++) s+=i; throw s;")
		.unwrap();
	let mut ticks = 1;
	loop {
		match vm.step(budget) {
			StepStatus::BudgetExhausted => ticks += 1,
			StepStatus::Failed(ScriptError::Thrown(Value::Number(n))) => {
				assert_eq!(n, 29999.0 * 30000.0 / 2.0);
				break;
			}
			status => panic!("{status:?}"),
		}
	}
	println!("{ticks} {:.6}", start.elapsed().as_secs_f64() * 1000.0);
}
