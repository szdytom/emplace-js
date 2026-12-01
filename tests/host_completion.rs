use core::num::NonZeroU64;

use emplace_js::{
	BindingId, HostCompletionError, HostCompletionId, Interpreter, ModuleId,
	NativeAction, NativeBinding, NativeFrame, NativeStep, ScriptError,
	StepStatus, Value,
};

const FETCH_WORK: NonZeroU64 = NonZeroU64::new(2000).unwrap();

#[derive(Default)]
struct Host {
	requests: Vec<HostCompletionId>,
	marks: Vec<Value>,
}

fn fetch(host: &mut Host, frame: NativeFrame<'_, '_>) -> NativeStep {
	host.requests.push(frame.completion_id());
	NativeStep {
		action: NativeAction::ReturnPromise,
		work: FETCH_WORK,
	}
}

fn mark(host: &mut Host, frame: NativeFrame<'_, '_>) -> NativeStep {
	host.marks.push(frame.arguments().next().unwrap());
	NativeStep {
		action: NativeAction::Return(Value::Undefined),
		work: NonZeroU64::MIN,
	}
}

const BINDINGS: [NativeBinding<Host>; 2] = [
	NativeBinding {
		id: BindingId(1),
		max_step_work: FETCH_WORK,
		step: fetch,
	},
	NativeBinding {
		id: BindingId(2),
		max_step_work: NonZeroU64::MIN,
		step: mark,
	},
];

#[test]
fn a_parked_promise_reaction_is_restored_before_host_completion() {
	let mut memory = [0; 64 * 1024];
	let mut restored_memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let mut host = Host::default();
	interpreter.define_native("fetch", BindingId(1)).unwrap();
	interpreter
		.start_module(
			"const p = fetch().then(function (n) { return n + 2; }); throw await p;",
		)
		.unwrap();
	assert_eq!(
		drive(&mut interpreter, &mut host),
		StepStatus::WaitingForHost
	);
	let request = host.requests[0];

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut restored_memory, &snapshot).unwrap();
	restored
		.resolve_host_completion(request, Value::Number(40.0))
		.unwrap();
	assert_eq!(
		drive(&mut restored, &mut host),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
	);
	assert_eq!(host.requests, [request]);
}

fn drive(interpreter: &mut Interpreter<'_>, host: &mut Host) -> StepStatus {
	for _ in 0..10_000 {
		match interpreter.step_with(5, host, &BINDINGS) {
			StepStatus::BudgetExhausted => {}
			status => return status,
		}
	}
	panic!("evaluation did not reach a host wait or completion");
}

#[test]
fn host_completion_id_is_available_at_the_native_budget_boundary() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let mut host = Host::default();
	interpreter.define_native("fetch", BindingId(1)).unwrap();
	interpreter.start_module("throw await fetch();").unwrap();

	assert_eq!(
		interpreter.step_with(1000, &mut host, &BINDINGS),
		StepStatus::BudgetExhausted
	);
	assert_eq!(host.requests.len(), 1);
	assert_eq!(
		interpreter.pending_host_completions().collect::<Vec<_>>(),
		host.requests
	);
	let request = host.requests[0];

	interpreter
		.resolve_host_completion(request, Value::Number(42.0))
		.unwrap();
	assert_eq!(
		interpreter.resolve_host_completion(request, Value::Null),
		Err(HostCompletionError)
	);
	assert_eq!(
		drive(&mut interpreter, &mut host),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(host.requests, [request]);
}

#[test]
fn pending_host_completions_survive_restoration_and_leave_other_jobs_ready() {
	let mut memory = [0; 64 * 1024];
	let mut restored_memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let mut host = Host::default();
	interpreter.define_native("fetch", BindingId(1)).unwrap();
	interpreter.define_native("mark", BindingId(2)).unwrap();
	interpreter
		.start_module("import('background'); throw 1 + await fetch();")
		.unwrap();

	let StepStatus::WaitingForModule(module) =
		drive(&mut interpreter, &mut host)
	else {
		panic!("expected a pending module load");
	};
	assert_eq!(host.requests.len(), 1);
	let completion = host.requests[0];
	interpreter
		.provide_module(module, ModuleId(1), "mark(9);")
		.unwrap();
	assert_eq!(
		drive(&mut interpreter, &mut host),
		StepStatus::WaitingForHost
	);
	assert_eq!(host.marks, [Value::Number(9.0)]);

	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut restored =
		Interpreter::restore(&mut restored_memory, &image).unwrap();
	assert_eq!(
		restored.pending_host_completions().collect::<Vec<_>>(),
		[completion]
	);

	restored
		.reject_host_completion(completion, Value::Number(7.0))
		.unwrap();
	assert_eq!(
		drive(&mut restored, &mut host),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(7.0)))
	);
	assert_eq!(host.requests, [completion]);
	assert_eq!(host.marks, [Value::Number(9.0)]);

	interpreter
		.resolve_host_completion(completion, Value::Number(41.0))
		.unwrap();
	assert_eq!(
		drive(&mut interpreter, &mut host),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(host.requests, [completion]);
}
