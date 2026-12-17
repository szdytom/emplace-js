use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

const SOURCE: &str = r#"
let trace = '';
let calls = 0;
const bag = {
  _len: 0,
  get length() { trace += 'L'; return this._len; },
  set length(v) { trace += 'l' + v + ';'; this._len = v; },
  set 0(v) { trace += 's0:' + v + ';'; this.v0 = v; },
  set 1(v) { trace += 's1:' + v + ';'; this.v1 = v; },
  set 2(v) { trace += 's2:' + v + ';'; this.v2 = v; },
};
const a = { valueOf() { calls++; trace += 'a;'; const n = Array.prototype.push.call(bag, 11, 12, 13); trace += 'p' + n + ';'; return 40; } };
const b = { valueOf() { calls++; trace += 'b;'; return 2; } };
const result = Uint8Array.of(a, b);
if (calls !== 2 || bag._len !== 3 || bag.v0 !== 11 || bag.v1 !== 12 || bag.v2 !== 13 ||
    result.length !== 2 || result[0] !== 40 || result[1] !== 2 ||
    trace !== 'a;Ls0:11;s1:12;s2:13;l3;p3;b;') throw 1;
throw result[0] * 10 + result[1];
"#;

#[test]
fn combined_native_continuations_survive_tiny_budget_snapshots() {
	check_snapshots(SOURCE, 402.0, 3, 128 * 1024);
}

#[test]
fn typed_array_from_resumes_bound_mapper_and_proxy_replacer() {
	let source = r#"
let trace = '';
let calls = 0;
function run() {
  const holder = { tag: 'H' };
  const keys = new Proxy(['b', 'a'], {
    get(t, k, r) {
      trace += 'g:' + String(k) + ';';
      return Reflect.get(t, k, r);
    }
  });
  const mapper = function (value, index) {
    calls++;
    trace += 'm:' + index + ':' + value + ':' + this.tag + ';';
    const json = JSON.stringify({ a: 1, b: 2, c: 3 }, keys);
    trace += 'j:' + json + ';';
    const items = [{ toLocaleString() {
      trace += 'L:' + (this === items[0]) + ';';
      return 'z';
    } }, null, undefined];
    const text = items.toLocaleString();
    trace += 't:' + text + ';';
    return value + index;
  };
  const bytes = Uint8Array.from(arguments, mapper.bind(holder));
  const one = 'm:0:10:H;g:length;g:0;g:1;j:{"b":2,"a":1};L:true;t:z,,;';
  const two = 'm:1:20:H;g:length;g:0;g:1;j:{"b":2,"a":1};L:true;t:z,,;';
  if (bytes.length !== 2 || bytes[0] !== 10 || bytes[1] !== 21 ||
      calls !== 2 || trace !== one + two) throw 1;
  return bytes[0] + bytes[1];
}
if (run(10, 20) !== 31) throw 2;
throw 731;
"#;
	check_snapshots(source, 731.0, 17, 256 * 1024);
}

fn check_snapshots(source: &str, result: f64, budget: u64, bytes: usize) {
	let expected =
		StepStatus::Failed(ScriptError::Thrown(Value::Number(result)));

	let mut direct_memory = vec![0; bytes];
	let mut direct = Interpreter::new(&mut direct_memory).unwrap();
	direct.start_module(source).unwrap();
	assert_eq!(direct.step(1_000_000), expected, "direct run");

	let mut memory = vec![0; bytes];
	let mut destination = vec![0; bytes];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..20_000 {
		match interpreter.step(budget) {
			StepStatus::BudgetExhausted => {}
			status => {
				assert_eq!(status, expected, "live snapshot run at {boundary}");
				assert!(
					boundary > 100,
					"too few snapshot restores: {boundary}"
				);
				return;
			}
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("combined script did not finish");
}
