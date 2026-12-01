use core::num::NonZeroU64;

use emplace_js::{
	BindingId, Interpreter, ModuleId, ModuleLoad, ModuleLoadError,
	ModuleLoadMode, ModuleLoader, ModuleRequest, ModuleRequestId, NativeAction,
	NativeBinding, NativeFrame, NativeStep, ScriptError, StepStatus, Value,
};

type Request = (ModuleRequestId, Option<ModuleId>, ModuleLoadMode, String);

struct Loader {
	calls: Vec<Request>,
}

impl ModuleLoader for Loader {
	fn load(&mut self, request: ModuleRequest<'_, '_>) -> ModuleLoad<'_> {
		let specifier =
			String::from_utf8(request.specifier_bytes().collect()).unwrap();
		let answer = match (request.referrer, specifier.as_str(), request.mode)
		{
			(Some(ModuleId(1)), "./a.js", ModuleLoadMode::Normal) => {
				ModuleLoad::Ready {
					id: ModuleId(2),
					source: "import './entry.js'; mark(2); export {};",
				}
			}
			(Some(ModuleId(2)), "./entry.js", ModuleLoadMode::Normal) => {
				ModuleLoad::Ready {
					id: ModuleId(1),
					source: "throw 999;",
				}
			}
			(Some(ModuleId(1)), "./b.js", ModuleLoadMode::Normal) => {
				ModuleLoad::Pending
			}
			(Some(ModuleId(1)), "./b.js", ModuleLoadMode::Restore) => {
				ModuleLoad::Ready {
					id: ModuleId(3),
					source: "mark(3); export {};",
				}
			}
			_ => panic!("unexpected module request {specifier:?}"),
		};
		self.calls.push((
			request.id,
			request.referrer,
			request.mode,
			specifier,
		));
		answer
	}
}

fn record(effects: &mut Vec<Value>, frame: NativeFrame<'_, '_>) -> NativeStep {
	effects.push(frame.arguments().next().unwrap());
	NativeStep {
		action: NativeAction::Return(Value::Undefined),
		work: NonZeroU64::MIN,
	}
}

const BINDINGS: [NativeBinding<Vec<Value>>; 1] = [NativeBinding {
	id: BindingId(1),
	max_step_work: NonZeroU64::MIN,
	step: record,
}];

fn run(
	interpreter: &mut Interpreter<'_>,
	effects: &mut Vec<Value>,
	budget: u64,
) -> StepStatus {
	for _ in 0..10_000 {
		match interpreter.step_with(budget, effects, &BINDINGS) {
			StepStatus::BudgetExhausted => {}
			outcome => return outcome,
		}
	}
	panic!("module graph did not progress");
}

fn waiting(status: StepStatus) -> ModuleRequestId {
	let StepStatus::WaitingForModule(id) = status else {
		panic!("expected a module request, got {status:?}");
	};
	id
}

#[test]
fn linking_loads_the_graph_before_running_any_module_body() {
	let mut memory = [0; 32 * 1024];
	let mut other = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"mark(1); import './a.js'; import './b.js';",
		)
		.unwrap();

	let mut effects = Vec::new();
	let mut loader = Loader { calls: Vec::new() };

	assert_eq!(
		waiting(run(&mut interpreter, &mut effects, 1)),
		ModuleRequestId(1)
	);
	assert!(interpreter.dispatch_module_load(&mut loader).unwrap());

	assert_eq!(
		waiting(run(&mut interpreter, &mut effects, 1)),
		ModuleRequestId(2)
	);
	assert!(interpreter.dispatch_module_load(&mut loader).unwrap());

	let pending = waiting(run(&mut interpreter, &mut effects, 1));
	assert_eq!(pending, ModuleRequestId(3));
	assert!(interpreter.dispatch_module_load(&mut loader).unwrap());
	assert!(!interpreter.dispatch_module_load(&mut loader).unwrap());
	assert_eq!(interpreter.step(100), StepStatus::WaitingForModule(pending));
	assert!(effects.is_empty());
	assert_eq!(
		interpreter.provide_module(ModuleRequestId(2), ModuleId(3), ""),
		Err(ModuleLoadError::UnknownRequest)
	);

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();

	let mut restored =
		Interpreter::restore_with_loader(&mut other, &snapshot, &mut loader)
			.unwrap();
	assert_eq!(
		loader.calls.last().unwrap(),
		&(
			pending,
			Some(ModuleId(1)),
			ModuleLoadMode::Restore,
			"./b.js".into()
		)
	);
	assert_eq!(run(&mut restored, &mut effects, 1), StepStatus::Complete);
	assert_eq!(
		effects,
		[Value::Number(2.0), Value::Number(3.0), Value::Number(1.0)]
	);

	let mut effects = Vec::new();
	interpreter
		.provide_module(pending, ModuleId(3), "mark(4);")
		.unwrap();
	assert_eq!(run(&mut interpreter, &mut effects, 1), StepStatus::Complete);
	assert_eq!(
		effects,
		[Value::Number(2.0), Value::Number(4.0), Value::Number(1.0)]
	);
}

#[test]
fn failed_dependency_does_not_execute_any_module_during_linking() {
	let mut memory = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter
		.start_named_module(ModuleId(1), "import './a'; import './b'; mark(1);")
		.unwrap();

	let mut effects = Vec::new();
	let first = waiting(run(&mut interpreter, &mut effects, 2));
	interpreter
		.provide_module(first, ModuleId(2), "mark(2);")
		.unwrap();
	let second = waiting(run(&mut interpreter, &mut effects, 2));
	interpreter.reject_module(second).unwrap();
	assert_eq!(
		run(&mut interpreter, &mut effects, 2),
		StepStatus::Failed(ScriptError::ModuleLoad { offset: 21 })
	);
	assert!(effects.is_empty());
}
