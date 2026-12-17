use core::num::NonZeroU64;

use emplace_js::{
	BindingId, Interpreter, NativeAction, NativeBinding, NativeFrame,
	NativeStep, ScriptError, StepStatus, Value,
};

const MEMORY_BYTES: usize = 512 * 1024;
const BASELINE_BUDGET: u64 = 100_000;
const MAX_TICKS: usize = 100_000;
const SCHEDULES: u64 = 24;
const RECORD_BINDING: BindingId = BindingId(1);
const BINDINGS: [NativeBinding<Vec<Value>>; 1] = [NativeBinding {
	id: RECORD_BINDING,
	max_step_work: NonZeroU64::MIN,
	step: record,
}];

fn record(effects: &mut Vec<Value>, frame: NativeFrame<'_, '_>) -> NativeStep {
	effects.extend(frame.arguments());
	NativeStep {
		action: NativeAction::Return(Value::Undefined),
		work: NonZeroU64::MIN,
	}
}

struct Rng(u64);

impl Rng {
	fn new(seed: u64) -> Self {
		Self(seed)
	}

	fn next(&mut self) -> u64 {
		self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
		let mut value = self.0;
		value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
		value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
		value ^ (value >> 31)
	}

	fn below(&mut self, upper: u64) -> u64 {
		self.next() % upper
	}
}

#[derive(Debug, PartialEq)]
struct Outcome {
	status: StepStatus,
	effects: Vec<Value>,
}

fn start<'mem>(memory: &'mem mut [u8], source: &str) -> Interpreter<'mem> {
	let mut interpreter = Interpreter::new(memory).unwrap();
	interpreter.define_native("record", RECORD_BINDING).unwrap();
	interpreter.start_module(source).unwrap();
	interpreter
}

fn run_baseline(source: &str) -> Outcome {
	let mut memory = vec![0; MEMORY_BYTES];
	let mut effects = Vec::new();
	let mut interpreter = start(&mut memory, source);
	let status = (0..MAX_TICKS)
		.find_map(|_| {
			let status =
				interpreter.step_with(BASELINE_BUDGET, &mut effects, &BINDINGS);
			(status != StepStatus::BudgetExhausted).then_some(status)
		})
		.expect("baseline evaluation did not finish");
	Outcome { status, effects }
}

fn run_schedule(
	source: &str,
	seed: u64,
	effects_before_finish: usize,
) -> Outcome {
	let mut memory = vec![0; MEMORY_BYTES];
	let mut spare = vec![0; MEMORY_BYTES];
	let mut effects = Vec::new();
	let mut interpreter = start(&mut memory, source);
	let mut rng = Rng::new(seed);
	let restore_after = 1 + rng.below((effects_before_finish - 1) as u64);
	let mut ticks = 0;
	let mut restored = false;
	let status = loop {
		let budget = match rng.below(8) {
			0 => 0,
			1 => 1,
			_ => 1 + rng.below(48),
		};
		let status = interpreter.step_with(budget, &mut effects, &BINDINGS);
		ticks += 1;
		if status != StepStatus::BudgetExhausted {
			break status;
		}
		assert!(ticks < MAX_TICKS, "schedule seed {seed:#x} did not finish");
		if !restored && effects.len() as u64 >= restore_after {
			assert!(
				!effects.is_empty() && effects.len() < effects_before_finish,
				"schedule seed {seed:#x} restored outside execution"
			);
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			core::mem::swap(&mut memory, &mut spare);
			interpreter = Interpreter::restore(&mut memory, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore for seed {seed:#x}: {error:?}")
				});
			restored = true;
		}
	};
	assert!(
		restored,
		"schedule seed {seed:#x} finished before restoring"
	);
	Outcome { status, effects }
}

fn check_schedules(
	case: &str,
	source: &str,
	baseline: &Outcome,
	base_seed: u64,
) {
	assert!(
		baseline.effects.len() > 1,
		"{case}: not enough effects to restore partway"
	);
	for schedule in 0..SCHEDULES {
		let seed = base_seed
			.wrapping_add(schedule.wrapping_mul(0x9e37_79b9_7f4a_7c15));
		let actual = run_schedule(source, seed, baseline.effects.len());
		assert_eq!(
			actual.status, baseline.status,
			"{case}: status differs for schedule {schedule}, seed {seed:#x}"
		);
		assert_eq!(
			actual.effects, baseline.effects,
			"{case}: effects differ for schedule {schedule}, seed {seed:#x}"
		);
	}
}

fn thrown(number: f64) -> StepStatus {
	StepStatus::Failed(ScriptError::Thrown(Value::Number(number)))
}

#[test]
fn closure_array_results_and_effects_are_schedule_invariant_across_snapshots() {
	let source = r#"
		const total = (() => {
			const names = ['alpha', 'beta', 'gamma', 'delta'];
			const make = (offset) => {
				const entries = [];
				let acc = offset;
				return {
					push(value) {
						acc += value;
						entries.push({
							value,
							acc,
							tag: names[entries.length % names.length]
						});
						record(acc);
						return acc;
					},
					map(fn) {
						return entries.map(fn);
					},
					get length() {
						return entries.length;
					},
					get sum() {
						return acc;
					}
				};
			};
			const left = make(3);
			const right = make(10);
			const lift = (n) => (entry) =>
				n + entry.value + entry.tag.length;
			const transformed = [];
			const numbers = [1, 2, 3, 4, 5, 6, 7, 8];
			for (const [index, n] of numbers.entries()) {
				const box = index % 2 === 0 ? left : right;
				const value = box.push(n * (index + 1));
				transformed.push(value + box.length);
				if (index % 3 === 0) {
					transformed.push(...left.map(lift(index)).slice(-1));
				}
			}
			const seen = new Set();
			const unique = [];
			for (const value of transformed) {
				if (!seen.has(value)) {
					seen.add(value);
					unique.push(value);
				}
			}
			const byName = {};
			left.map((entry, index) => {
				byName[entry.tag + index] = entry.value;
				return entry;
			});
			const keys = Object.keys(byName).sort();
			const digest = unique.reduce(
				(sum, value, index) => sum + value * (index + 1), 0
			) + keys.reduce(
				(sum, key, index) =>
					sum + key.charCodeAt(0) * (index + 1), 0
			) + [...'closure'].reduce(
				(sum, char, index) =>
					sum + char.charCodeAt(0) * (index + 1), 0
			) + left.sum + right.sum + left.length * 7 - right.length * 3;
			record(digest);
			return digest;
		})();
		throw total;
	"#;
	let baseline = run_baseline(source);
	assert_eq!(baseline.status, thrown(7929.0));
	check_schedules(
		"closures with arrays",
		source,
		&baseline,
		0x1a2b_3c4d_5e6f_7081,
	);
}

#[test]
fn promise_results_and_effects_are_schedule_invariant_across_snapshots() {
	let source = r#"
		async function execute() {
			const trace = [];
			const makeTask = (label, value) => new Promise((resolve) => {
				const settle = () => {
					trace.push(label);
					record(trace.length * 100 + value);
					resolve(value);
				};
				if (label % 2 === 0) {
					Promise.resolve().then(settle);
				} else {
					settle();
				}
			});
			const first = makeTask(1, 20);
			const second = makeTask(2, 22);
			const third = makeTask(3, 7).then((value) => {
				trace.push(4);
				return value * 2;
			});
			const results = await Promise.all([first, second, third]);
			const mapped = await Promise.all(results.map((value, index) =>
				Promise.resolve(value).then((resolved) => {
					trace.push(5 + index);
					return resolved + index + 1;
				})
			));
			const outcomes = await Promise.allSettled([
				Promise.reject(7),
				Promise.resolve(9).then((value) => value + 1)
			]);
			let sum = mapped.reduce((acc, value) => acc + value, 0);
			let code = 0;
			for (let index = 0; index < trace.length; index++) {
				code = (code * 31 + trace[index]) % 100_000;
			}
			const digest = sum + code + outcomes[0].reason
				+ outcomes[1].value
				+ (outcomes[0].status === 'rejected' ? 1 : 0) * 3;
			record(digest);
			return digest;
		}
		throw await execute();
	"#;
	let baseline = run_baseline(source);
	assert_eq!(baseline.status, thrown(62420.0));
	check_schedules("promises", source, &baseline, 0x81f0_e5d4_c3b2_a190);
}
