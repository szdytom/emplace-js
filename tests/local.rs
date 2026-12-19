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

#[test]
fn scalar_loops_match_single_stepping() {
	for source in [
		"let x=0; for(let i=0;i<100;i++){x+=i;} throw x;",
		"let x=0; for(let i=0;i<100;++i) x+=i; throw x;",
		"let x=3, y=47; while (y-->0){x^=x<<3; x^=x>>>4;} throw x;",
		"let x=3,y=8; while(y>0){x+= (x=5); y--;} throw x;",
		"let x=3,y=8; while(y>0){x+=x++; y--;} throw x;",
		"let x=3,y=true; while(y){y=x>0; x--;} throw x;",
		"let x=0; for(let i=0;i<40;i++){if(i<15) x+=i; else x-=i;} throw x;",
		"let x=0; for(let i=0;i<30;i++){if(i>17) break; x+=i;} throw x;",
		"let x=0; for(let i=0;i<10;i++){x+=i; if(i>5) x='';} throw x.length;",
		"let f; for(let i=0;i<20; i>0 ? i++ : (f=()=>i,i++)){} throw f();",
		"let f; for(let i=(f=()=>i,0);i<23;i++){} throw f();",
		"let f; for(let i=0;i<100;i++){if (i===42) f=()=>i;} throw f();",
		"let x=0; for(let i=0; i<3;i++){for(let j=0;j<9;j++){x+=i*j;}} throw x;",
		"let x=0; for(let i=0,j=1; i<10;i++,j++) x+=i*j; throw x;",
	] {
		let (expected, work) = evaluate(source, 1);
		for budget in [5, 63, 256, 509, 1024, 10000] {
			assert_eq!(
				evaluate(source, budget),
				(expected, work / budget),
				"{source} budget {budget}"
			);
		}
	}
}

#[test]
fn ordinary_property_access_respects_aliasing_and_descriptors() {
	for source in [
		"let a={x:2,y:3}, b=a;for(let i=0;i<51;i++){a.x+=b.y; b.y-=a.x;}throw a.y;",
		"let a={x:3}, b=a;for(let i=0;i<51;i++) a.x+= (b.x=2); throw a.x;",
		"let a={x:3};for(let i=0;i<51;i++) a.x+=a.x++;throw a.x;",
		"let a=Object.freeze({x:1});for(let i=0;i<55;i++) a.x+=1;",
		"let a={get x(){return ++n;}},n=0;for(let i=0;i<45;i++)a.x;throw n;",
		"let a={set x(v){n+=v;}},n=0;for(let i=0;i<45;i++)a.x=i;throw n;",
		"let a=Object.create({x:4});for(let i=0;i<51;i++) a.x+=1;throw a.x;",
		"let a={x:1}, b=new Proxy(a,{get(){return 2;}});for(let i=0;i<50;i++)a.x+=b.x;throw a.x;",
		"let a={x:1},b={x:3};for(let i=0;i<40;i++){a=b; a.x+=2;} throw b.x;",
		"let a={x:2};for(let i=0;i<40;i++)a.x+=a;throw a.x.length;",
	] {
		let (expected, work) = evaluate(source, 1);
		for budget in [7, 50, 275, 1000, 10000] {
			assert_eq!(
				evaluate(source, budget),
				(expected, work / budget),
				"{source} budget {budget}"
			);
		}
	}
}
