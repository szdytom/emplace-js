use emplace_js::{Interpreter, StepStatus};

fn evaluate(source: &str, budget: u64) -> (StepStatus, u64) {
	let mut memory = vec![0; 1024 * 1024];
	let mut vm = Interpreter::new(&mut memory).unwrap();
	vm.start_module(source).unwrap();
	for ticks in 0..1_000_000 {
		let status = vm.step(budget);
		if status != StepStatus::BudgetExhausted {
			return (status, ticks);
		}
	}
	panic!("did not terminate: {source}");
}

#[test]
fn batched_execution_preserves_results_and_work() {
	for source in [
		"let xx=55, xy=13; { let xx=xy; xy=xx*2; } throw xx-xy;",
		"function f(a) {let x = arguments; return x[0]+a;} throw f(21);",
		"let x=42; {throw x; let x;}",
		"const x=42; x=3;",
		"let a = {valueOf(){return 3;}}; a += 39; throw a;",
		"const x = {n:42, f(){return this.n;}}; let y=x; throw y.f();",
	] {
		let (expected, work) = evaluate(source, 1);
		for budget in [2, 7, 31, 170, 10000] {
			assert_eq!(
				evaluate(source, budget),
				(expected, work / budget),
				"{source}"
			);
		}
	}
}
