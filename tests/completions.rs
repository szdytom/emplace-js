use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn drive(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..200_000 {
		match interpreter.step(37) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn eval_statement_completion_values_follow_control_flow() {
	let source = r#"
		const cases = [
		["1; if(false){}else{}", undefined],
		["2; if(false){}else{3}", 3],
		["4; if(false){5}else{}", undefined],
		["6; if(false){7}else{8}", 8],
		["1; if(true){}", undefined],
		["2; if(true){3}", 3],
		["4; if(true){}else{5}", undefined],
		["6; if(true){7}else{8}", 7],
		["1; if(false){}", undefined],
		["2; if(false){3}", undefined],
		["1; {}", 1],
		["1; ;", 1],
		["1; {2;}", 2],
		["1; {if(false){}}", undefined],
		["1; while(false){}", undefined],
		["2; while(false){3}", undefined],
		["var n=0; 1; while(n++<2){}", undefined],
		["var n=0; 2; while(n++<2){3}", 3],
		["var n=0; while(true){ n++; if(n===1){4;continue;} break; }", undefined],
		["var n=0; while(true){ n++; if(n===1){continue;} break; }", undefined],
		["var n=0; do { n++; if(n===1){4;continue;} } while(n<2);", undefined],
		["var n=0; do { n++; if(n===1){continue;} } while(n<2);", undefined],
		["var n=0; do { n++; 4; if(true) continue; } while(n<2);", undefined],
		["var n=0; do { n++; 4; { continue; } } while(n<2);", 4],
		["1; do { break; } while(false)", undefined],
		["2; do { 3; break; } while(false)", 3],
		["4; do { continue; } while(false)", undefined],
		["5; do { 6; continue; } while(false)", 6],
		["1; do {} while(false)", undefined],
		["2; do {3} while(false)", 3],
		["1; for(;false;){}", undefined],
		["2; for(;false;){3}", undefined],
		["var n=0,r; for(;;){ n++; if(n===1){ 4; continue; } if(n===2){ break; } }", undefined],
		["var n=0,r; for(;;){ n++; if(n===1){ continue; } if(n===2){ 4; break; } }", 4],
		["var n=0,r; for(;;){ n++; 5; if(n===2){ break; } }", undefined],
		["1; for(;;){ break; }", undefined],
		["1; for(;;){ 2; break; }", 2],
		["1; for(;;){ if(true) break; }", undefined],
		["1; for(;;){ 2; if(true) break; }", undefined],
		["1; for(;;){ { 2; break; } }", 2],
		["1; for(;;){ { break; } }", undefined],
		["1; for(;;){ if(true) { 2; break; } }", 2],
		["1; for(var x in {a:1}){ break; }", undefined],
		["1; for(var x in {a:1}){ 2; break; }", 2],
		["1; for(var x in {a:1}){ if(true) break; }", undefined],
		["1; for(var x in {a:1}){ 2; if(true) break; }", undefined],
		["1; for(var x of [1]){ 2; continue; }", 2],
		["1; for(var x of [1]){ if(true) continue; }", undefined],
		["1; for(var x of [1]){ 2; if(true) continue; }", undefined],
		["1; for(var x in {a:1}){ if(true) continue; }", undefined],
		["1; for(var x in {a:1}){ 2; if(true) continue; }", undefined],
		["1; for(var a of [0]) { }", undefined],
		["2; for(var b of [0]) { 3; }", 3],
		["1; for(var a of [0]) { break; }", undefined],
		["2; for(var b of [0]) { 3; break; }", 3],
		["1; for(var {a} of [{a:1}]) { }", undefined],
		["2; for(var {a} of [{a:1}]) { a + 1; }", 2],
		["1; for(var {a} of [{a:1}]) { 2; break; }", 2],
		["1; for(var [a] of [[1]]) { if(a) continue; }", undefined],
		["1; switch(1){}", undefined],
		["1; switch(1){case 1:}", undefined],
		["1; switch(1){case 1:2}", 2],
		["1; switch(1){case 1: break}", undefined],
		["1; switch(1){case 1:2;break}", 2],
		["1; switch(\"a\"){case \"a\":2;default:3}", 3],
		["1; switch(\"a\"){case \"a\":7;default:}", 7],
		["1; switch(\"a\"){case \"a\":7; if(true) break;}", undefined],
		["1; switch(\"a\"){case \"a\":7; {break;}}", 7],
		["1; switch(\"a\"){case \"a\":7; if(true){8;break;}}", 8],
		["1; outer: { switch(1){case 1: break outer;} }", undefined],
		["1; try{}finally{}", undefined],
		["1; try{2}finally{}", 2],
		["1; try{}finally{2}", undefined],
		["1; try{2}finally{3}", 2],
		["1; try{}catch{}", undefined],
		["1; try{throw 0}catch{}", undefined],
		["1; try{throw 0}catch{2}", 2],
		["1; try{throw 0}catch{}finally{2}", undefined],
		["1; try{2}catch{}finally{}", 2],
		["1; try{throw 0}catch(e){2}finally{}", 2],
		["1; try{throw 0}catch(e){}finally{}", undefined],
		["1; try{throw 0}catch(e){2}finally{3}", 2],
		["1; try{2}catch(e){3}finally{}", 2],
		["1; for(;;){ try{throw 0}catch(e){2; break;} }", 2],
		["1; for(;;){ try{throw 0}catch(e){break;} }", undefined],
		["1; for(;;){ try{2}finally{3; break;} }", 3],
		["1; for(;;){ 2; try{3;} finally { 4; break; } }", 4],
		["1; for(;;){ 2; try{3;} finally { break; } }", undefined],
		["var n=0; for(;;){ n++; try { if(n===1) continue; break; } finally { if(n===2) break; } }", undefined],
		["1; outer: { while(true){ break outer; } }", undefined],
		["1; outer: { while(true){ 2; break outer; } }", 2],
		["1; outer: { while(true){ if(true) break outer; } }", undefined],
		["1; outer: { while(true){ 2; if(true) break outer; } }", undefined],
		["1; outer: { do { break outer; } while(true); }", undefined],
		["1; outer: { do { 2; break outer; } while(true); }", 2],
		["1; outer: { switch(1){ case 1: break outer; } }", undefined],
		["1; outer: { try { break outer; } finally {} }", undefined],
		["1; outer: { try { 2; break outer; } finally {} }", 2],
		["1; outer: { try { break outer; } finally { 3; } }", undefined],
		["1; label: { break label; }", 1],
		["1; label: if(true) break label;", undefined],
		["1; label: if(true){ 2; break label; }", 2],
		["1; outer: { inner: { 2; break outer; } }", 2],
		["1; outer: { inner: { break outer; } }", 1],
		["1; outer: do { inner: { 2; break outer; } } while(false)", 2],
		["1; outer: do { inner: { break outer; } } while(false)", undefined],
		["1; outer: do { 6; if(true){ break outer; } } while(false)", undefined],
		["1; outer: do { 6; if(true){ 7; break outer; } } while(false)", 7],
		["1; outer: do { 6; inner: { 7; break outer; } } while(false)", 7],
		["1; outer: do { 6; inner: { break outer; } } while(false)", 6],
		["var x=0; while(x<1){x++; 5; switch(\"a\"){case \"a\":7; continue;} }", 7],
		["var n=0; do { n++; try { continue; } finally {} } while(n<2);", undefined],
		["var n=0; do { n++; try { 4; continue; } finally {} } while(n<2);", 4],
		["var n=0; do { n++; try { 4; } finally { continue; } } while(n<2);", undefined],
		["var n=0; do { n++; try { 4; } finally { continue; } } while(n<1);", undefined],
		["1; for(var i=0;i<1;i++){ if(false){} }", undefined],
		["1; for(var i=0;i<1;i++){ if(false){2} }", undefined],
		["1; let x;", 1],
		["4; let y = 5;", 4],
		["1; function f(){}", 1],
		["1; class C{}", 1],
		];
		for (const [code, expected] of cases) {
			const actual = eval(code);
			if (!Object.is(actual, expected)) {
				throw new Error(code + " => " + actual + ", expected " + expected);
			}
		}
		throw 42;
	"#;
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		drive(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn eval_completion_frames_survive_budget_boundaries_and_restoration() {
	let source = r#"
		const cases = [
			'1; if(false){}else{}',
			'2; while(true){ 3; if(false){} else { break; } }',
			'4; outer: do { 5; switch("a") { case "a": try { 6; break outer; } finally { 7; } default: 9; } } while(false)',
			'8; try { 9; throw null; } catch (e) { 10; } finally { 11; }',
			'var n = 0; do { n++; if(n === 1) { 12; continue; } } while(n < 2)',
			'13; for (var {a} of [{a: 1}]) { a; break; }',
		];
		const results = [];
		for (const code of cases) results.push(eval(code));
		for (let i = 0; i < 20; i++) results.push(eval('1; do { ' + i + '; break; } while(false)'));
		if (results[0] === undefined && results[1] === undefined && results[2] === 6 &&
		    results[3] === 10 && results[4] === undefined && results[5] === 1 &&
		    results[6] === 0 && results[25] === 19) throw 42;
	"#;
	let mut bytes = [0; 160 * 1024];
	let mut other = [0; 160 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for step in 0..30000 {
		if step % 47 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at step {step}: {error:?}")
				});
			assert_eq!(drive(&mut restored), expected, "step {step}");
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			status => {
				assert_eq!(status, expected);
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}
