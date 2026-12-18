use core::num::NonZeroU64;

use emplace_js::{
	BindingId, HostValue, Interpreter, ModuleId, ModuleLoad, ModuleLoadError,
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
fn namespace_and_import_meta_report_null_prototypes() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("import * as ns from './dep.js';
		if (!('x' in ns) || 'constructor' in ns) throw 0;
		if (Object.prototype.toString.call(ns) !== '[object Module]'
			|| Object.prototype.valueOf.call(ns) !== ns) throw 0;
		if (Object.isExtensible(ns) || Reflect.isExtensible(ns) || !Reflect.preventExtensions(ns)
			|| Object.preventExtensions(ns) !== ns) throw 0;
		if (Reflect.deleteProperty(ns, 'x') || !delete ns.missing) throw 0;
		if (Reflect.get(ns, 'x') !== 42 || Reflect.set(ns, 'x', 42)) throw 0;
		try { delete ns.x; throw 0; } catch (err) { if (!(err instanceof TypeError)) throw err; }
		const entry = Object.getOwnPropertyDescriptor(ns, 'x');
		if (!entry.writable || !entry.enumerable || entry.configurable || entry.value !== 42
			|| Reflect.getOwnPropertyDescriptor(ns, 'missing') !== undefined
			|| !Object.prototype.hasOwnProperty.call(ns, 'x') || !Object.prototype.propertyIsEnumerable.call(ns, 'x')) throw 0;
		if (Object.defineProperty(ns, 'x', {value: 42}) !== ns || !Reflect.defineProperty(ns, 'x', {})
			|| Reflect.defineProperty(ns, 'x', {value: 0}) || Reflect.defineProperty(ns, 'x', {configurable: true})
			|| Reflect.defineProperty(ns, 'x', {get: undefined}) || Reflect.defineProperty(ns, 'missing', {})) throw 0;
		if (ns instanceof Object || Object.getPrototypeOf(ns) !== null
			|| Reflect.getPrototypeOf(ns) !== null || Object.prototype.isPrototypeOf(ns)
			|| Object.getPrototypeOf(import.meta) !== null) throw 0;
		if (Object.setPrototypeOf(ns, null) !== ns || !Reflect.setPrototypeOf(ns, null) || Reflect.setPrototypeOf(ns, {})) throw 0;
		try { Object.setPrototypeOf(ns, {}); } catch (err) { if (err instanceof TypeError) throw ns.x; }").unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(request, ModuleId(2), "export const x = 42;")
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn namespace_own_property_queries_check_uninitialized_exports() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_named_module(ModuleId(1), "import * as ns from './self.js';
		if (!Reflect.has(ns, 'x') || !('x' in ns) || Object.hasOwn(ns, 'missing')) throw 0;
		const names = Object.getOwnPropertyNames(ns);
		if (names.length !== 1 || names[0] !== 'x') throw 0;
		const key = Symbol.toStringTag;
		const all = Reflect.ownKeys(ns);
		if (all.length !== 2 || all[0] !== 'x' || all[1] !== key
			|| Object.getOwnPropertySymbols(ns)[0] !== key) throw 0;
		try { Object.keys(ns); throw 0; }
		catch (err) { if (!(err instanceof ReferenceError)) throw err; }
		try { Object.prototype.hasOwnProperty.call(ns, 'x'); throw 0; }
		catch (err) { if (!(err instanceof ReferenceError)) throw err; }
		try { Object.hasOwn(ns, 'x'); } catch (err) { if (err instanceof ReferenceError) throw 42; }
		export const x = 0;").unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(request, ModuleId(1), "")
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn module_namespace_has_an_immutable_symbol_to_string_tag_after_restore() {
	let source = r#"
		import * as ns from './dep.js';
		const tag = Symbol.toStringTag;
		const other = Symbol('Symbol.toStringTag');
		if (ns[tag] !== 'Module' || ns[other] !== undefined || !(tag in ns) || !Object.hasOwn(ns, tag)) throw 1;
		const desc = Reflect.getOwnPropertyDescriptor(ns, tag);
		if (desc.value !== 'Module' || desc.writable || desc.enumerable || desc.configurable) throw 2;
		const descriptors = Object.getOwnPropertyDescriptors(ns);
		if (descriptors.z.value !== 42 || !descriptors.z.writable || descriptors[tag].value !== 'Module') throw 2;
		const keys = Reflect.ownKeys(ns);
		if (keys.length !== 3 || keys[0] !== 'a' || keys[1] !== 'z' || keys[2] !== tag) throw 3;
		const symbols = Object.getOwnPropertySymbols(ns);
		if (symbols.length !== 1 || symbols[0] !== tag || Object.keys(ns).length !== 2) throw 4;
		if (Reflect.deleteProperty(ns, tag) || !Reflect.deleteProperty(ns, other)) throw 5;
		if (Object.defineProperty(ns, tag, {value: 'Mod' + 'ule'}) !== ns
			|| !Reflect.defineProperty(ns, tag, {writable: false})
			|| Reflect.defineProperty(ns, tag, {writable: true})
			|| Reflect.defineProperty(ns, tag, {value: 'Other'})
			|| Reflect.defineProperty(ns, tag, {get: undefined})
			|| Reflect.defineProperty(ns, other, {})) throw 6;
		try { ns[tag] = 'Other'; throw 7; } catch (e) { if (!(e instanceof TypeError)) throw e; }
		try { delete ns[tag]; throw 8; } catch (e) { if (!(e instanceof TypeError)) throw e; }
		throw ns.z;
	"#;
	let mut memory = vec![0; 160 * 1024];
	let mut destination = vec![0; 160 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..400 {
		match interpreter.step(41) {
			StepStatus::BudgetExhausted => {
				let mut snapshot = vec![0; interpreter.snapshot_size()];
				interpreter.capture(&mut snapshot).unwrap();
				core::mem::swap(&mut memory, &mut destination);
				interpreter = Interpreter::restore(&mut memory, &snapshot)
					.unwrap_or_else(|error| {
						panic!("restore at boundary {boundary}: {error:?}")
					});
			}
			StepStatus::WaitingForModule(request) => {
				interpreter
					.provide_module(
						request,
						ModuleId(2),
						"export const z = 42; export const a = 0;",
					)
					.unwrap();
			}
			outcome => {
				assert_eq!(
					outcome,
					StepStatus::Failed(ScriptError::Thrown(Value::Number(
						42.0
					)))
				);
				return;
			}
		}
	}
	panic!("namespace reflection did not finish");
}

#[test]
fn static_and_dynamic_modules_share_the_restored_global_object() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("import {global} from './static.js';
		if (global !== globalThis || answer !== 40) throw 0;
		const late = await import('./late.js');
		if (late.global === global && late.global === globalThis) throw answer;").unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(
			request,
			ModuleId(2),
			"export const global = globalThis; globalThis.answer = 40;",
		)
		.unwrap();
	let status = run(&mut interpreter, &mut Vec::new(), 1);
	assert!(matches!(status, StepStatus::WaitingForModule(_)));
	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut destination, &snapshot).unwrap();
	let request = waiting(run(&mut restored, &mut Vec::new(), 1));
	restored
		.provide_module(
			request,
			ModuleId(3),
			"export const global = globalThis; answer = answer + 2;",
		)
		.unwrap();
	assert_eq!(
		run(&mut restored, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn dynamic_import_resolves_a_callable_namespace_export_across_snapshots() {
	struct ThenLoader;
	impl ModuleLoader for ThenLoader {
		fn load(&mut self, request: ModuleRequest<'_, '_>) -> ModuleLoad<'_> {
			if request.specifier_bytes().eq(b"./base.js".iter().copied()) {
				ModuleLoad::Ready {
					id: ModuleId(2),
					source: "export const n = 14; export async function then(resolve) { await 0; resolve(this.n); }",
				}
			} else {
				assert!(
					request.specifier_bytes().eq(b"./star.js".iter().copied())
				);
				ModuleLoad::Ready {
					id: ModuleId(3),
					source: "export * from './base.js';",
				}
			}
		}
	}
	let mut memory = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"import * as ns from './base.js';
		const a = await import('./star.js');
		const b = await import('./star.js');
		throw a + b + await Promise.resolve(ns);",
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1000 {
		if boundary % 5 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored =
				Interpreter::restore(&mut destination, &snapshot)
					.unwrap_or_else(|error| {
						panic!("restore at boundary {boundary}: {error:?}")
					});
			loop {
				match run(&mut restored, &mut Vec::new(), 20) {
					StepStatus::WaitingForModule(_) => assert!(
						restored.dispatch_module_load(&mut ThenLoader).unwrap()
					),
					status => {
						assert_eq!(status, expected, "boundary {boundary}");
						break;
					}
				}
			}
		}
		match interpreter.step(7) {
			StepStatus::BudgetExhausted => {}
			StepStatus::WaitingForModule(_) => assert!(
				interpreter.dispatch_module_load(&mut ThenLoader).unwrap()
			),
			status => {
				assert_eq!(status, expected);
				return;
			}
		}
	}
	panic!("dynamic import did not settle");
}

#[test]
fn labelled_statements_preserve_scope_and_reject_duplicate_active_labels() {
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"outer: {
				var answer = 40;
				function increment() { outer: { answer += 2; } }
				inner: increment();
			}
			outer: ;
			throw answer;",
		)
		.unwrap();
	let mut completed = false;
	for _ in 0..1000 {
		match interpreter.step(7) {
			StepStatus::BudgetExhausted => {
				let mut image = vec![0; interpreter.snapshot_size()];
				interpreter.capture(&mut image).unwrap();
				interpreter =
					Interpreter::restore(&mut memory, &image).unwrap();
			}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))) => {
				completed = true;
				break;
			}
			status => panic!("unexpected status {status:?}"),
		}
	}
	assert!(completed, "labelled module did not finish");
	for source in [
		r"outer: { \u006futer: ; }",
		"outer: outer: ;",
		"outer: let a;",
		"outer: function f() {}",
		"outer: { while (true) continue outer; }",
		"outer: while (false) { function f() { break outer; } }",
		"break missing;",
	] {
		let mut candidate = Interpreter::new(&mut memory).unwrap();
		candidate.start_module(source).unwrap();
		assert!(
			matches!(
				run(&mut candidate, &mut Vec::new(), 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn labelled_jumps_resume_finally_and_close_only_abandoned_iterators() {
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"let events = '';
			function makeIterator() {
				return {
					[Symbol.iterator]() { return this; },
					next() { return { value: 1, done: false }; },
					return() { events += 'c'; return {}; }
				};
			}
			outer: repeat: for (let i = 0; i < 3; i++) {
				try {
					for (const item of makeIterator()) {
						try {
							if (i === 0) continue outer;
							if (i === 1) continue repeat;
							break outer;
						} finally { events += 'f'; }
					}
					throw 1;
				} finally { events += 'g'; }
			}
			if (events !== 'fcgfcgfcg') throw 2;
			let result = 39;
			block: {
				switch (0) { case 0: ++result; break block; }
				throw 3;
			}
			iter: for (const value of [1, 1]) {
				try { continue iter; }
				finally { result += value; }
			}
			throw result;",
		)
		.unwrap();
	for _ in 0..1500 {
		let status = interpreter.step(17);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		interpreter = Interpreter::restore(&mut memory, &image).unwrap();
	}
	panic!("labelled jumps did not finish");
}

#[test]
fn import_calls_require_parentheses_in_constructor_position() {
	let mut bytes = [0; 64 * 1024];
	for source in [
		"new import('./dep.js');",
		"function unused() { new import('./dep.js').Constructor(); }",
	] {
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(matches!(
			run(&mut interpreter, &mut Vec::new(), 1),
			StepStatus::Failed(ScriptError::Syntax { .. })
		));
	}
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_module(
			"if (false) { new (import('./dep.js')); new import.meta; }",
		)
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Complete
	);
}

#[test]
fn dynamic_import_rejects_when_the_exported_then_throws() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"try { await import('./dep.js'); } catch (error) { throw error; }",
		)
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(
			request,
			ModuleId(2),
			"export function then() { throw 42; }",
		)
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn json_modules_share_their_default_value_between_static_and_dynamic_imports() {
	struct JsonLoader;
	impl ModuleLoader for JsonLoader {
		fn supports_import_attribute(
			&self,
			key: &mut dyn Iterator<Item = u16>,
		) -> bool {
			key.eq("type".encode_utf16())
		}

		fn load(&mut self, request: ModuleRequest<'_, '_>) -> ModuleLoad<'_> {
			assert!(request.specifier_utf16().eq("./data.json".encode_utf16()));
			let attribute = request.attributes().next().unwrap();
			assert!(attribute.value_utf16().eq("json".encode_utf16()));
			ModuleLoad::ReadyJson {
				id: ModuleId(2),
				source: r#"{"first":[20,{"n":22}],"zero":-0,"duplicate":0,"duplicate":42,"surrogate":"\ud800","\u0061":"ok","__proto__":{"kept":true}}"#,
			}
		}
	}
	let mut memory = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"import data from './data.json' with { type: 'json' };
		 const ns = await import('./data.json', { with: { type: 'json' } });
		 const keys = Object.keys(ns);
		 if (ns.default === data && ns.first === undefined && data.duplicate === 42 &&
		     1 / data.zero === -Infinity && data.surrogate.length === 1 &&
		     data.a === 'ok' && data.__proto__.kept &&
		     keys.length === 1 && keys[0] === 'default')
		     throw data.first[0] + data.first[1].n;",
		)
		.unwrap();
	waiting(run(&mut interpreter, &mut Vec::new(), 1));
	assert!(interpreter.dispatch_module_load(&mut JsonLoader).unwrap());

	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..600 {
		match interpreter.step(13) {
			StepStatus::BudgetExhausted => {
				let mut image = vec![0; interpreter.snapshot_size()];
				interpreter.capture(&mut image).unwrap();
				let mut restored =
					Interpreter::restore(&mut destination, &image)
						.unwrap_or_else(|error| {
							panic!("restore at boundary {boundary}: {error:?}")
						});
				match run(&mut restored, &mut Vec::new(), 1) {
					StepStatus::WaitingForModule(_) => {
						assert!(
							restored
								.dispatch_module_load(&mut JsonLoader)
								.unwrap()
						);
						assert_eq!(
							run(&mut restored, &mut Vec::new(), 1),
							expected
						);
					}
					outcome => assert_eq!(outcome, expected),
				}
			}
			StepStatus::WaitingForModule(_) => {
				assert!(
					interpreter.dispatch_module_load(&mut JsonLoader).unwrap()
				);
			}
			outcome => {
				assert_eq!(outcome, expected);
				return;
			}
		}
	}
	panic!("JSON module did not finish");
}

#[test]
fn json_module_sources_follow_the_json_grammar() {
	for source in [
		"'text'",
		"{unquoted: 1}",
		r#"{"trailing": 1,}"#,
		"[1,]",
		"[1,,2]",
		"01",
		"0x10",
		"1_000",
		".1",
		"1.",
		"1.e2",
		"+1",
		"- 1",
		"/* comment */ 0",
		"\u{00a0}0",
		r#""\x61""#,
		r#""\u{61}""#,
		"\"raw\tcontrol\"",
		"0 true",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module("import './data.json';").unwrap();
		let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
		interpreter
			.provide_json_module(request, ModuleId(2), source)
			.unwrap();
		assert!(
			matches!(
				run(&mut interpreter, &mut Vec::new(), 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source:?}",
		);
	}
}

#[test]
fn static_attributes_reach_the_host_with_decoded_keys_and_values() {
	let first = r#"import { n } from './leaf.js'
		with { type: 'script', "mod\u0065": "\uD800", default: '', };"#;
	let second =
		"export { n as copy } from './leaf.js' with { type: 'script' };";
	let source = format!("{first} {second} throw n;");
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_named_module(ModuleId(1), &source)
		.unwrap();

	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut destination, &snapshot).unwrap();
	let pending = restored.pending_module_load().unwrap();
	assert_eq!(pending.id, request);
	assert_eq!(pending.mode, ModuleLoadMode::Restore);
	assert!(pending.specifier_utf16().eq("./leaf.js".encode_utf16()));
	let attributes: Vec<_> = pending
		.attributes()
		.map(|attribute| {
			let key: Vec<_> = attribute.key_utf16().collect();
			(
				String::from_utf16(&key).unwrap(),
				attribute.value_utf16().collect::<Vec<_>>(),
			)
		})
		.collect();
	assert_eq!(
		attributes,
		[
			("type".to_owned(), "script".encode_utf16().collect()),
			("mode".to_owned(), vec![0xd800]),
			("default".to_owned(), vec![]),
		]
	);
	restored
		.provide_module(request, ModuleId(2), "export const n = 42;")
		.unwrap();
	let request = waiting(run(&mut restored, &mut Vec::new(), 1));
	let pending = restored.pending_module_load().unwrap();
	assert_eq!(pending.attributes().count(), 1);
	restored.provide_module(request, ModuleId(2), "").unwrap();
	assert_eq!(
		run(&mut restored, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn duplicate_decoded_attribute_keys_and_non_string_values_fail_before_loading()
{
	for source in [
		r#"import './leaf.js' with { type: 'a', 'ty\u0070e': 'b' };"#,
		r#"export { n } from './leaf.js' with { "": 'a', '': 'b' };"#,
		"import './leaf.js' with { type: 42 };",
		"import './leaf.js' with { type: 'a' other: 'b' };",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, &mut Vec::new(), 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
		assert!(interpreter.pending_module_load().is_none());
	}
}

#[test]
fn the_loader_declares_supported_attribute_keys_before_source_resolution() {
	struct AttributeLoader(usize);
	impl ModuleLoader for AttributeLoader {
		fn supports_import_attribute(
			&self,
			key: &mut dyn Iterator<Item = u16>,
		) -> bool {
			key.eq("type".encode_utf16())
		}

		fn load(&mut self, request: ModuleRequest<'_, '_>) -> ModuleLoad<'_> {
			self.0 += 1;
			let attribute = request.attributes().next().unwrap();
			assert!(attribute.value_utf16().eq("script".encode_utf16()));
			ModuleLoad::Ready {
				id: ModuleId(2),
				source: "export {};",
			}
		}
	}
	for (key, expected_calls) in [("type", 1), ("unknown", 0)] {
		let mut memory = [0; 48 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter
			.start_module(&format!(
				"import './leaf.js' with {{ {key}: 'script' }};"
			))
			.unwrap();
		waiting(run(&mut interpreter, &mut Vec::new(), 1));
		let mut loader = AttributeLoader(0);
		assert!(interpreter.dispatch_module_load(&mut loader).unwrap());
		assert_eq!(loader.0, expected_calls);
		let status = run(&mut interpreter, &mut Vec::new(), 1);
		if expected_calls == 0 {
			assert!(matches!(
				status,
				StepStatus::Failed(ScriptError::ModuleLink { .. })
			));
		} else {
			assert_eq!(status, StepStatus::Complete);
		}
	}
}

#[test]
fn compiler_can_restore_while_decoding_and_comparing_import_attributes() {
	let mut memory = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(
		"import './leaf.js' with { 'attributeFirst': 'one', 'attributeOther': 'two' };"
	).unwrap();
	for _ in 0..300 {
		let outcome = interpreter.step(5);
		if outcome != StepStatus::BudgetExhausted {
			waiting(outcome);
			return;
		}
		let mut bytes = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut bytes).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &bytes).unwrap();
		waiting(run(&mut restored, &mut Vec::new(), 1));
	}
	panic!("attributes did not finish compiling");
}

#[test]
fn dynamic_import_attributes_are_available_after_restoring_during_collection() {
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"const first = await import('./leaf.js', {
				with: { ['kind']: 'source', type: 'first' }, ignored: 99
			},);
			const second = await import('./leaf.js', { with: [, 'second'] });
			throw first.n + second.n;"#,
		)
		.unwrap();
	let request = loop {
		let status = interpreter.step(7);
		if status != StepStatus::BudgetExhausted {
			break waiting(status);
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &snapshot).unwrap();
		waiting(run(&mut restored, &mut Vec::new(), 1));
	};
	let pending = interpreter.pending_module_load().unwrap();
	assert_eq!(pending.attributes().count(), 2);
	assert!(pending.attributes().any(|attribute| {
		attribute.key_utf16().eq("kind".encode_utf16())
			&& attribute.value_utf16().eq("source".encode_utf16())
	}));
	interpreter
		.provide_module(request, ModuleId(2), "export const n = 20;")
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	let pending = interpreter.pending_module_load().unwrap();
	let attribute = pending.attributes().next().unwrap();
	assert!(attribute.key_utf16().eq("1".encode_utf16()));
	assert!(attribute.value_utf16().eq("second".encode_utf16()));
	interpreter
		.provide_module(request, ModuleId(3), "export const n = 22;")
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn invalid_dynamic_import_options_reject_the_promise_without_loading() {
	for options in [
		"null",
		"42",
		"''",
		"{ with: null }",
		"{ with: { type: 42 } }",
		"{ with: [false] }",
	] {
		let source = format!(
			"const p = import('./leaf.js', {options}); try {{ await p; }} catch (err) {{ throw err.name === 'TypeError'; }}"
		);
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(&source).unwrap();
		assert_eq!(
			run(&mut interpreter, &mut Vec::new(), 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true))),
			"{options}",
		);
		assert!(interpreter.pending_module_load().is_none());
	}
}

#[test]
fn dynamic_import_reads_inherited_options_and_own_enumerable_attributes() {
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"let order = '';
			const reason = {};
			const attributes = {
				get z() { order += 'z'; delete this.removed; this.added = 3; return 'z'; },
				get removed() { throw 2; },
				get a() { order += 'a'; return 'a'; },
				['\\uE000']: 'bmp',
				['\\u{1F600}']: 'astral',
				get [Symbol.iterator]() { throw 3; }
			};
			Object.setPrototypeOf(attributes, { get inherited() { throw 1; } });
			Object.defineProperty(attributes, 'hidden', { get() { throw 4; } });
			const options = Object.create({
				get with() {
					if (this !== options) throw 5;
					order += 'with';
					return attributes;
				}
			});
			const loaded = import('./leaf.js', options);
			if (order !== 'withza') throw 6;
			const rejected = import('./unrequested.js', {
				with: {
					get first() { order += 'f'; return 1; },
					get second() { order += 's'; throw reason; }
				}
			});
			if (!(rejected instanceof Promise) || order !== 'withzafs') throw 7;
			try { await rejected; throw 8; }
			catch (error) { if (error !== reason) throw error; }
			try { await import('./unrequested.js', { get with() { throw reason; } }); throw 9; }
			catch (error) { if (error !== reason) throw error; }
			throw (await loaded).n;",
		)
		.unwrap();
	let mut request_seen = false;
	for _ in 0..1000 {
		match interpreter.step(19) {
			StepStatus::BudgetExhausted => {}
			StepStatus::WaitingForModule(request) => {
				assert!(!request_seen);
				request_seen = true;
				{
					let pending = interpreter.pending_module_load().unwrap();
					assert!(
						pending
							.specifier_bytes()
							.eq(b"./leaf.js".iter().copied())
					);
					let mut attributes = pending.attributes();
					for (key, value) in [
						("a", "a"),
						("z", "z"),
						("😀", "astral"),
						("\u{e000}", "bmp"),
					] {
						let attribute = attributes.next().unwrap();
						assert!(attribute.key_utf16().eq(key.encode_utf16()));
						assert!(
							attribute.value_utf16().eq(value.encode_utf16())
						);
					}
					assert!(attributes.next().is_none());
				}
				interpreter
					.provide_module(
						request,
						ModuleId(2),
						"export const n = 42;",
					)
					.unwrap();
			}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))) => {
				assert!(request_seen);
				return;
			}
			status => panic!("unexpected status {status:?}"),
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		interpreter = Interpreter::restore(&mut memory, &snapshot).unwrap();
	}
	panic!("dynamic import did not settle");
}

#[test]
fn proxy_attribute_enumeration_and_own_values_survive_restore() {
	let mut memory = vec![0; 512 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
			const symbol = Symbol('s');
			const events = [];
			const reason = {};
			const proxy = new Proxy({}, {
				ownKeys() {
					events.push('keys');
					return [symbol, 'hidden', 'type', 'absent'];
				},
				getOwnPropertyDescriptor(target, key) {
					events.push('desc:' + String(key));
					if (key === 'hidden') {
						return { configurable: true, enumerable: false, value: 'x' };
					}
					if (key === 'type') {
						return { configurable: true, enumerable: true, value: 'reported' };
					}
					return undefined;
				},
				get(target, key) {
					events.push('get:' + String(key));
					return 'json';
				}
			});
			const loaded = import('./data.json', { with: proxy });
			if (events.join(',') !==
				'keys,desc:hidden,desc:type,get:type,desc:absent') throw 1;
			if ((await loaded).default !== 262) throw 2;
			const rejected = import('./unused.js', {
				with: new Proxy({}, { ownKeys() { throw reason; } })
			});
			try { await rejected; throw 3; }
			catch (error) { if (error !== reason) throw error; }
			const revocable = Proxy.revocable({}, {});
			revocable.revoke();
			const revoked = import('./unused.js', { with: revocable.proxy });
			try { await revoked; throw 8; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
			const target = { [symbol]: 'sym', visible: 2, hidden: 3 };
			Object.defineProperty(target, 'hidden', { enumerable: false });
			const enumProxy = new Proxy(target, {
				ownKeys(t) { return Reflect.ownKeys(t); },
				getOwnPropertyDescriptor(t, key) {
					return Object.getOwnPropertyDescriptor(t, key);
				},
				get(t, key, receiver) { return Reflect.get(t, key, receiver); }
			});
			if (Object.keys(enumProxy).join(',') !== 'visible') throw 4;
			if (Object.values(enumProxy).join(',') !== '2') throw 5;
			const entries = Object.entries(enumProxy);
			if (entries.length !== 1 || entries[0][0] !== 'visible' ||
				entries[0][1] !== 2) throw 6;
			const descriptors = Object.getOwnPropertyDescriptors(enumProxy);
			if (descriptors.visible.value !== 2 ||
				descriptors.hidden.value !== 3 ||
				descriptors.hidden.enumerable !== false ||
				descriptors[symbol].value !== 'sym' ||
				descriptors[symbol].enumerable !== true) throw 7;
			throw 42;
			"#,
		)
		.unwrap();
	let mut provided = false;
	for _ in 0..5000 {
		match interpreter.step(3) {
			StepStatus::BudgetExhausted => {}
			StepStatus::WaitingForModule(request) => {
				assert!(!provided);
				provided = true;
				let pending = interpreter.pending_module_load().unwrap();
				let attributes: Vec<_> = pending
					.attributes()
					.map(|attribute| {
						(
							String::from_utf16(
								&attribute.key_utf16().collect::<Vec<_>>(),
							)
							.unwrap(),
							String::from_utf16(
								&attribute.value_utf16().collect::<Vec<_>>(),
							)
							.unwrap(),
						)
					})
					.collect();
				assert_eq!(
					attributes,
					[("type".to_owned(), "json".to_owned())]
				);
				interpreter
					.provide_json_module(request, ModuleId(2), "262")
					.unwrap();
			}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))) => {
				assert!(provided);
				return;
			}
			status => panic!("unexpected status {status:?}"),
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		interpreter = Interpreter::restore(&mut memory, &snapshot).unwrap();
	}
	panic!("proxy attribute enumeration did not settle");
}

#[test]
fn unsupported_dynamic_import_attributes_reject_with_type_error() {
	struct LoaderWithoutAttributes;
	impl ModuleLoader for LoaderWithoutAttributes {
		fn load(&mut self, _: ModuleRequest<'_, '_>) -> ModuleLoad<'_> {
			panic!("unsupported attribute was sent to the loader");
		}
	}
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(
		"try { await import('./leaf.js', { with: { type: 'script' } }); } catch (err) { throw err.name === 'TypeError'; }"
	).unwrap();
	waiting(run(&mut interpreter, &mut Vec::new(), 1));
	assert!(
		interpreter
			.dispatch_module_load(&mut LoaderWithoutAttributes)
			.unwrap()
	);
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
	);
}

#[test]
fn import_meta_is_shared_by_module_functions_and_survives_restoration() {
	let mut initial = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut initial).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"import.meta.path = './leaf.js';
			 import.meta.value = 42;
			 const meta = import.meta;
			 function current() { return import.meta; }
			 const leaf = await import(import.meta.path);
			 throw current() === meta && leaf.meta !== meta &&
			       leaf.meta.value === undefined && meta.value === 42;",
		)
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut destination, &snapshot).unwrap();
	restored
		.provide_module(
			request,
			ModuleId(2),
			"export const meta = import.meta;",
		)
		.unwrap();
	assert_eq!(
		run(&mut restored, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true)))
	);
}

#[test]
fn import_meta_requires_the_module_parse_goal_and_the_meta_identifier() {
	for source in [
		"import.other;",
		"import.'meta';",
		"try { eval('import.meta;'); } catch (err) { throw err; }",
		"try { Function(\"'use strict'; return import.meta;\"); } catch (err) { throw err; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, &mut Vec::new(), 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn a_cyclic_import_reads_an_exported_var_before_the_initializer_runs() {
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"import './consumer.js'; var counter; export var counter = 42; mark(counter);",
		)
		.unwrap();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	let mut effects = Vec::new();
	let request = waiting(run(&mut interpreter, &mut effects, 1));
	interpreter
		.provide_module(
			request,
			ModuleId(2),
			"import { counter } from './entry.js'; mark(counter);",
		)
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut effects, 1));
	interpreter
		.provide_module(request, ModuleId(1), "")
		.unwrap();
	assert_eq!(run(&mut interpreter, &mut effects, 1), StepStatus::Complete);
	assert_eq!(effects, [Value::Undefined, Value::Number(42.0)]);
}

#[test]
fn a_cyclic_import_can_call_a_hoisted_export_before_the_exporter_runs() {
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_named_module(
		ModuleId(1),
		"import './consumer.js'; throw 900; export function answer(addend) { return 40 + addend; }",
	).unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(
			request,
			ModuleId(2),
			"import { answer } from './entry.js'; throw answer(2);",
		)
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(request, ModuleId(1), "")
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));

	for boundary in 0..1000 {
		if boundary % 7 == 0 {
			let mut image = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut image).unwrap();
			let mut restored =
				Interpreter::restore(&mut other, &image).unwrap();
			assert_eq!(
				run(&mut restored, &mut Vec::new(), 1),
				expected,
				"boundary {boundary}"
			);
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

#[test]
fn dynamic_import_uses_the_lexical_referrer_in_exported_callbacks() {
	for body in [
		"return import('./leaf.js');",
		r#"return eval("import('./leaf.js')");"#,
	] {
		let mut memory = [0; 64 * 1024];
		let mut other = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		let mut effects = Vec::new();
		interpreter.start_named_module(
			ModuleId(1),
			"import { load } from './dep.js'; const leaf = await Promise.resolve().then(load); throw leaf.answer;",
		).unwrap();
		let dependency = waiting(run(&mut interpreter, &mut effects, 1));
		interpreter
			.provide_module(
				dependency,
				ModuleId(2),
				&format!("export function load() {{ {body} }}"),
			)
			.unwrap();
		let leaf = waiting(run(&mut interpreter, &mut effects, 1));
		let request = interpreter.pending_module_load().unwrap();
		assert_eq!(request.referrer, Some(ModuleId(2)));
		assert_eq!(request.specifier_bytes().collect::<Vec<_>>(), b"./leaf.js");

		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut other, &image).unwrap();
		let request = restored.pending_module_load().unwrap();
		assert_eq!(request.id, leaf);
		assert_eq!(request.referrer, Some(ModuleId(2)));
		assert_eq!(request.mode, ModuleLoadMode::Restore);
		restored
			.provide_module(leaf, ModuleId(3), "export const answer = 42;")
			.unwrap();
		assert_eq!(
			run(&mut restored, &mut effects, 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
		);
	}
}

#[test]
fn static_and_dynamic_import_share_a_live_read_only_namespace() {
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let mut effects = Vec::new();
	interpreter
		.start_named_module(
			ModuleId(1),
			"
		import * as ns from './dep.js';
		if (ns.n !== 40) throw 800;
		ns.advance();
		if ((await import('./dep.js')) !== ns) throw 801;
		try { ns.n = 999; } catch (err) {
			if (err.name !== 'TypeError') throw 802;
		}
		try { ns = null; } catch (err) {
			if (err.name === 'TypeError') throw ns['n'];
		}
	",
		)
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut effects, 1));
	let source = "export let n = 40; export function advance() { n = n + 2; }";
	interpreter
		.provide_module(request, ModuleId(2), source)
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut effects, 1));
	interpreter
		.provide_module(request, ModuleId(2), "")
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1000 {
		if boundary % 7 == 0 {
			let mut image = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut image).unwrap();
			let mut restored =
				Interpreter::restore(&mut other, &image).unwrap();
			assert_eq!(
				run(&mut restored, &mut effects, 1),
				expected,
				"boundary {boundary}"
			);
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

#[test]
fn default_imports_share_the_modules_export_cell() {
	for source in [
		"import answer, { extra } from './dep.js'; throw answer + extra;",
		"import answer, * as ns from './dep.js'; if (answer === ns.default) throw ns.default + ns.extra;",
		"import { default as answer, extra } from './dep.js'; throw answer + extra;",
	] {
		let mut bytes = [0; 64 * 1024];
		let mut other = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_named_module(ModuleId(1), source).unwrap();
		let waiting_id = waiting(run(&mut interpreter, &mut Vec::new(), 1));
		interpreter
			.provide_module(
				waiting_id,
				ModuleId(2),
				"export default (20 + 20); export const extra = 2;",
			)
			.unwrap();
		assert_eq!(interpreter.step(20), StepStatus::BudgetExhausted);
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored = Interpreter::restore(&mut other, &image).unwrap();
		assert_eq!(
			run(&mut restored, &mut Vec::new(), 1),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}",
		);
	}
}

#[test]
fn anonymous_default_function_exports_are_hoisted_in_cycles() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"import './importer.js'; export default function (a, b) { return a + b; }",
		)
		.unwrap();
	let first = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(
			first,
			ModuleId(2),
			"import sum from './entry.js'; throw sum(40, 2);",
		)
		.unwrap();
	let second = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter.provide_module(second, ModuleId(1), "").unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
	);
}

#[test]
fn decoded_import_specifiers_preserve_exact_code_units_on_restore() {
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	let mut effects = Vec::new();
	interpreter.start_named_module(
		ModuleId(1),
		r#"import './st\u0061tic.js'; const emoji = "😀"; const dep = await import("./" + emoji + "\uD800.js",); throw dep.answer;"#,
	).unwrap();
	let request = waiting(run(&mut interpreter, &mut effects, 1));
	let static_load = interpreter.pending_module_load().unwrap();
	assert_eq!(
		static_load.specifier_bytes().collect::<Vec<_>>(),
		b"./static.js"
	);
	interpreter
		.provide_module(request, ModuleId(2), "")
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut effects, 1));
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut restored = Interpreter::restore(&mut other, &image).unwrap();
	let dynamic_load = restored.pending_module_load().unwrap();
	assert_eq!(dynamic_load.id, request);
	assert_eq!(dynamic_load.mode, ModuleLoadMode::Restore);
	assert_eq!(
		dynamic_load.specifier_bytes().collect::<Vec<_>>(),
		"./😀�.js".as_bytes()
	);
	assert_eq!(
		dynamic_load.specifier_utf16().collect::<Vec<_>>(),
		[0x2e, 0x2f, 0xd83d, 0xde00, 0xd800, 0x2e, 0x6a, 0x73],
	);
	restored
		.provide_module(request, ModuleId(3), "export const answer = 42;")
		.unwrap();
	assert_eq!(
		run(&mut restored, &mut effects, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn dynamic_import_coerces_primitive_specifier_values() {
	let mut bytes = [0; 64 * 1024];
	for (source, expected) in [
		("false", "false"),
		("undefined", "undefined"),
		("null", "null"),
		("-0", "0"),
		("1e21", "1e+21"),
		("1.25e20", "125000000000000000000"),
		("1.5e-6", "0.0000015"),
		("-1e-7", "-1e-7"),
		("Infinity", "Infinity"),
		("NaN", "NaN"),
		(
			"123456789012345678901234567890n",
			"123456789012345678901234567890",
		),
	] {
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter
			.start_module(&format!("await import({source});"))
			.unwrap();
		waiting(run(&mut interpreter, &mut Vec::new(), 1));
		assert_eq!(
			interpreter
				.pending_module_load()
				.unwrap()
				.specifier_bytes()
				.collect::<Vec<_>>(),
			expected.as_bytes(),
			"{source}",
		);
	}
}

#[test]
fn dynamic_import_resumes_string_conversion_and_preserves_rejection_reasons() {
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"let order = '';
			const reason = {};
			const input = {
				get [Symbol.toPrimitive]() {
					order += 'get';
					return function(hint) {
						if (this !== input || hint !== 'string') throw 1;
						order += 'call';
						return './dep.js';
					};
				}
			};
			const loaded = import(input, (order += 'options', undefined));
			if (order !== 'optionsgetcall') throw 2;
			const rejected = import({
				toString() { throw reason; }
			}, undefined);
			if (!(rejected instanceof Promise)) throw 3;
			try { await rejected; throw 4; }
			catch (error) { if (error !== reason) throw error; }
			try { await import(Symbol()); throw 5; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
			try { import((() => { throw reason; })()); throw 6; }
			catch (error) { if (error !== reason) throw error; }
			throw (await loaded).n;",
		)
		.unwrap();
	let mut request_seen = false;
	for _ in 0..1000 {
		match interpreter.step(17) {
			StepStatus::BudgetExhausted => {}
			StepStatus::WaitingForModule(request) => {
				assert!(!request_seen);
				request_seen = true;
				assert!(
					interpreter
						.pending_module_load()
						.unwrap()
						.specifier_bytes()
						.eq(b"./dep.js".iter().copied())
				);
				interpreter
					.provide_module(
						request,
						ModuleId(2),
						"export const n = 42;",
					)
					.unwrap();
			}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))) => {
				assert!(request_seen);
				return;
			}
			status => panic!("unexpected status {status:?}"),
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		interpreter = Interpreter::restore(&mut memory, &snapshot).unwrap();
	}
	panic!("dynamic import did not settle");
}

#[test]
fn namespace_primitive_conversion_reads_live_exports_across_snapshots() {
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"import * as conversion from './conversion.js';
			if (String(conversion) !== './leaf.js' || Number(conversion) !== 42 ||
				+conversion !== 42 || Math.max(1, conversion) !== 42) throw 1;
			const loaded = import(conversion);
			conversion.update();
			if (String(conversion) !== '42' || Reflect.get({ 42: 2 }, conversion) !== 2)
				throw 2;
			const leaf = await loaded;
			try { String(leaf); throw 3; }
			catch (error) { if (!(error instanceof TypeError)) throw error; }
			throw leaf.n;",
		)
		.unwrap();
	let mut requests = 0;
	for _ in 0..1000 {
		match interpreter.step(23) {
			StepStatus::BudgetExhausted => {}
			StepStatus::WaitingForModule(request) => {
				let pending = interpreter.pending_module_load().unwrap();
				let (specifier, source) = match requests {
					0 => (
						"./conversion.js",
						"export let toString = () => './leaf.js';
						export function valueOf() { return 42; }
						export function update() { toString = undefined; }",
					),
					1 => ("./leaf.js", "export const n = 42;"),
					_ => panic!("unexpected module request"),
				};
				assert!(pending.specifier_bytes().eq(specifier.bytes()));
				requests += 1;
				interpreter
					.provide_module(request, ModuleId(requests + 1), source)
					.unwrap();
			}
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))) => {
				assert_eq!(requests, 2);
				return;
			}
			status => panic!("unexpected status {status:?}"),
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		interpreter = Interpreter::restore(&mut memory, &snapshot).unwrap();
	}
	panic!("namespace conversion did not finish");
}

#[test]
fn a_module_namespace_reads_the_persistent_module_scope() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_named_module(
		ModuleId(1),
		"import * as self from './self.js'; export const n = 40; function read() { const n = 900; return self.n + 2; } throw read();",
	).unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(request, ModuleId(1), "")
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
	);
}

#[test]
fn namespace_integrity_resolves_live_exports_in_key_order() {
	for source in [
		"import * as self from './self.js';
		 if (!Object.isFrozen(self) || !Object.isSealed(self) ||
		     Object.freeze(self) !== self) throw 900;
		 throw 42;",
		"import * as self from './self.js';
		 export const a = 40;
		 if (Object.isFrozen(self)) throw 900;
		 try { Object.freeze(self); throw 900; }
		 catch (e) { if (e.constructor !== TypeError) throw e; }
		 try { Object.isSealed(self); throw 900; }
		 catch (e) { if (e.constructor !== ReferenceError) throw e; }
		 try { Object.seal(self); throw 900; }
		 catch (e) { if (e.constructor !== ReferenceError) throw e; }
		 export const z = 2;
		 if (Object.isSealed(self) && Object.seal(self) === self)
		   throw self.a + self.z;",
	] {
		let mut bytes = [0; 64 * 1024];
		let mut other = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_named_module(ModuleId(1), source).unwrap();
		let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
		interpreter
			.provide_module(request, ModuleId(1), "")
			.unwrap();
		let expected =
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
		let mut complete = false;
		for boundary in 0..1200 {
			let status = interpreter.step(17);
			if status != StepStatus::BudgetExhausted {
				assert_eq!(status, expected, "{source}");
				complete = true;
				break;
			}
			let mut image = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut image).unwrap();
			let mut restored = Interpreter::restore(&mut other, &image)
				.unwrap_or_else(|error| {
					panic!("restore at boundary {boundary}: {error:?}")
				});
			assert_eq!(run(&mut restored, &mut Vec::new(), 13), expected);
		}
		assert!(complete);
	}
}

#[test]
fn local_export_aliases_share_live_cells_in_imports_namespaces_and_rust() {
	let mut bytes = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"
		import get, { current } from './dep.js';
		import * as ns from './dep.js';
		if (current !== 40 || ns.current !== 40 || ns.default !== get) throw 900;
		get();
		if (current === ns.current) throw current;
	",
		)
		.unwrap();
	let dependency = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter.provide_module(
		dependency,
		ModuleId(2),
		"export { state as current, }; let state = 40; export default function advance() { state = state + 2; }",
	).unwrap();
	assert_eq!(interpreter.step(31), StepStatus::BudgetExhausted);
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut restored = Interpreter::restore(&mut other, &image).unwrap();
	let dependency = waiting(run(&mut restored, &mut Vec::new(), 1));
	restored
		.provide_module(dependency, ModuleId(2), "")
		.unwrap();
	assert_eq!(
		run(&mut restored, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(
		restored.module_export(ModuleId(2), "current").unwrap(),
		Some(HostValue::Primitive(Value::Number(42.0))),
	);
	assert_eq!(restored.module_export(ModuleId(2), "state").unwrap(), None);
}

#[test]
fn export_lists_reject_missing_and_duplicate_names_before_loading() {
	let mut bytes = [0; 64 * 1024];
	for source in [
		"import './never.js'; export { missing };",
		"import './never.js'; const n = 42; export { n as q, n as q };",
		"import './never.js'; export const q = 42; export { q };",
		"import './never.js'; export default 42; export default function f() {}",
	] {
		let mut interpreter = Interpreter::new(&mut bytes).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, &mut Vec::new(), 1),
				StepStatus::Failed(ScriptError::Syntax { .. }),
			),
			"{source}"
		);
		assert!(interpreter.pending_module_load().is_none());
	}
}

#[test]
fn exported_import_aliases_follow_live_and_namespace_bindings() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	let mut effects = Vec::new();
	interpreter
		.start_named_module(
			ModuleId(1),
			"
		import { forwarded, touch, source } from './bridge.js';
		import * as bridge from './bridge.js';
		if (forwarded !== 40 || bridge.forwarded !== 40) throw 900;
		touch();
		if (source.n === forwarded && bridge.forwarded === forwarded) throw forwarded;
	",
		)
		.unwrap();
	let result = loop {
		match run(&mut interpreter, &mut effects, 1) {
			StepStatus::WaitingForModule(request) => {
				let specifier = interpreter
					.pending_module_load()
					.unwrap()
					.specifier_bytes()
					.collect::<Vec<_>>();
				let (id, source) = match specifier.as_slice() {
					b"./bridge.js" => (
						ModuleId(2),
						"
						import { n, advance } from './origin.js';
						import * as contents from './origin.js';
						export { n as forwarded, advance as touch, contents as source };
					",
					),
					b"./origin.js" => (
						ModuleId(3),
						"export let n = 40; export function advance() { n = n + 2; }",
					),
					_ => panic!("unexpected module"),
				};
				interpreter.provide_module(request, id, source).unwrap();
			}
			status => break status,
		}
	};
	assert_eq!(
		result,
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(
		interpreter.module_export(ModuleId(2), "forwarded").unwrap(),
		Some(HostValue::Primitive(Value::Number(42.0)))
	);
}

#[test]
fn circular_import_aliases_fail_during_linking() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	let mut effects = Vec::new();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"mark(1); import { x } from './other.js'; export { x as y };",
		)
		.unwrap();
	let other = waiting(run(&mut interpreter, &mut effects, 1));
	interpreter
		.provide_module(
			other,
			ModuleId(2),
			"mark(2); import { y } from './entry.js'; export { y as x };",
		)
		.unwrap();
	let entry = waiting(run(&mut interpreter, &mut effects, 1));
	interpreter.provide_module(entry, ModuleId(1), "").unwrap();
	assert!(matches!(
		run(&mut interpreter, &mut effects, 1),
		StepStatus::Failed(ScriptError::ModuleLink { .. })
	));
	assert!(effects.is_empty());
}

#[test]
fn named_and_namespace_reexports_forward_values_without_local_bindings() {
	let mut bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	let mut effects = Vec::new();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"
		import { current, touch, source } from './bridge.js';
		if (current !== 40 || source.default !== current) throw 900;
		touch();
		throw current;
	",
		)
		.unwrap();
	let result = loop {
		match run(&mut interpreter, &mut effects, 1) {
			StepStatus::WaitingForModule(id) => {
				let specifier = interpreter
					.pending_module_load()
					.unwrap()
					.specifier_bytes()
					.collect::<Vec<_>>();
				let (module, source) = match specifier.as_slice() {
					b"./bridge.js" => (
						ModuleId(2),
						"
						export { default as current, advance as touch } from './origin.js';
						export * as source from './origin.js';
						export {} from './side.js';
						const advance = 1;
						if (typeof source === 'undefined') mark(advance);
					",
					),
					b"./origin.js" => (
						ModuleId(3),
						"let n = 40; export { n as default }; export function advance() { n = n + 2; }",
					),
					b"./side.js" => (ModuleId(4), "mark(2);"),
					_ => panic!("unexpected module"),
				};
				interpreter.provide_module(id, module, source).unwrap();
			}
			status => break status,
		}
	};
	assert_eq!(
		result,
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(effects, [Value::Number(2.0), Value::Number(1.0)]);
}

#[test]
fn default_class_declarations_complete_at_the_closing_brace() {
	let mut memory = [0; 96 * 1024];
	let mut other = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"
			import Anonymous from './anonymous.js';
			import Named, { replace } from './named.js';
			const original = Named;
			if (Anonymous.name !== 'default' || Anonymous.display !== 'default' ||
				original.name !== 'Named' || original.self() !== original) throw 900;
			replace();
			if (original.self() !== original) throw 901;
			throw Named;
			",
		)
		.unwrap();
	let status = loop {
		match interpreter.step(11) {
			StepStatus::BudgetExhausted => {
				let mut snapshot = vec![0; interpreter.snapshot_size()];
				interpreter.capture(&mut snapshot).unwrap();
				core::mem::swap(&mut memory, &mut other);
				interpreter =
					Interpreter::restore(&mut memory, &snapshot).unwrap();
			}
			StepStatus::WaitingForModule(request) => {
				let specifier = interpreter
					.pending_module_load()
					.unwrap()
					.specifier_bytes()
					.collect::<Vec<_>>();
				let (module, source) = match specifier.as_slice() {
					b"./anonymous.js" => (
						ModuleId(2),
						"export default class { static display = this.name; } if (false) throw 902;",
					),
					b"./named.js" => (
						ModuleId(3),
						"export default class Named { static self() { return Named; } } if (typeof Named !== 'function') throw 903;
						export function replace() { Named = 42; }",
					),
					_ => panic!("unexpected dependency"),
				};
				interpreter.provide_module(request, module, source).unwrap();
			}
			status => break status,
		}
	};
	assert_eq!(
		status,
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn imported_hoisted_functions_have_names_before_evaluation() {
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			r#"
			import item, { renamed, named } from './functions.js';
			const name = Object.getOwnPropertyDescriptor(item, 'name');
			if (name.value !== 'default' || name.writable || name.enumerable ||
			    !name.configurable || item().next().value !== 20 ||
			    renamed.name !== 'คำ' || named.name !== 'named') throw 900;
			throw item().next().value + renamed() + await named();
			"#,
		)
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut destination, &snapshot).unwrap();
	restored
		.provide_module(
			request,
			ModuleId(2),
			r#"
			import self from './functions.js';
			if (self.name !== 'default' || self().next().value !== 20) throw 901;
			export default function* () { yield 20; }
			function คำ() { return 20; }
			export { คำ as renamed };
			export async function named() { return 2; }
			"#,
		)
		.unwrap();
	let self_request = waiting(run(&mut restored, &mut Vec::new(), 1));
	restored
		.provide_module(self_request, ModuleId(2), "")
		.unwrap();
	assert_eq!(
		run(&mut restored, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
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

#[test]
fn top_level_await_suspends_while_other_dynamic_imports_can_finish() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter.start_named_module(
		ModuleId(1),
		"import './static.js'; import('./background.js'); mark(1); await import('./await.js'); mark(4);",
	).unwrap();
	let mut effects = Vec::new();
	let request = waiting(run(&mut interpreter, &mut effects, 1));
	interpreter
		.provide_module(request, ModuleId(2), "mark(0); export {};")
		.unwrap();

	let background = waiting(run(&mut interpreter, &mut effects, 1));
	assert_eq!(effects, [Value::Number(0.0), Value::Number(1.0)]);
	let requests: Vec<_> = interpreter
		.pending_module_loads()
		.map(|request| {
			(
				request.id,
				String::from_utf8(request.specifier_bytes().collect()).unwrap(),
			)
		})
		.collect();
	assert_eq!(
		requests,
		[
			(background, "./background.js".into()),
			(ModuleRequestId(background.0 + 1), "./await.js".into())
		]
	);

	interpreter
		.provide_module(background, ModuleId(3), "mark(2);")
		.unwrap();
	let pending = waiting(run(&mut interpreter, &mut effects, 1));
	assert_eq!(pending, requests[1].0);
	assert_eq!(
		effects,
		[Value::Number(0.0), Value::Number(1.0), Value::Number(2.0)]
	);

	interpreter
		.provide_module(pending, ModuleId(4), "mark(3); export {};")
		.unwrap();
	assert_eq!(run(&mut interpreter, &mut effects, 1), StepStatus::Complete);
	assert_eq!(
		effects,
		[
			Value::Number(0.0),
			Value::Number(1.0),
			Value::Number(2.0),
			Value::Number(3.0),
			Value::Number(4.0)
		]
	);
}

#[test]
fn dynamic_import_subscribers_settle_in_registration_order_after_restore() {
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	let mut effects = Vec::new();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"
			let resume;
			globalThis.gate = new Promise(resolve => { resume = resolve; });
			const entered = new Promise(resolve => { globalThis.entered = resolve; });
			const first = import('./paused.js');
			await entered;
			const second = import('./paused.js');
			const third = import('./paused.js');
			await import('./checkpoint.js');
			resume();
			const values = await Promise.all([
				first.then(result => { mark(1); return result; }),
				second.then(result => { mark(2); return result; }),
				third.then(result => { mark(3); return result; })
			]);
			if (values[0] !== values[1] || values[1] !== values[2]) throw 900;
			throw values[0].answer;
			",
		)
		.unwrap();
	for _ in 0..3 {
		let request = waiting(run(&mut interpreter, &mut effects, 1));
		assert!(
			interpreter
				.pending_module_load()
				.unwrap()
				.specifier_bytes()
				.eq("./paused.js".bytes())
		);
		interpreter
			.provide_module(
				request,
				ModuleId(2),
				"entered(); export const answer = await gate.then(() => 42);",
			)
			.unwrap();
	}
	let checkpoint = waiting(run(&mut interpreter, &mut effects, 1));
	assert!(
		interpreter
			.pending_module_load()
			.unwrap()
			.specifier_bytes()
			.eq("./checkpoint.js".bytes())
	);
	assert!(effects.is_empty());
	let mut image = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut image).unwrap();
	let mut restored = Interpreter::restore(&mut destination, &image).unwrap();
	restored
		.provide_module(checkpoint, ModuleId(3), "")
		.unwrap();
	assert_eq!(
		run(&mut restored, &mut effects, 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	assert_eq!(
		effects,
		[Value::Number(1.0), Value::Number(2.0), Value::Number(3.0)]
	);
}

#[test]
fn dynamic_load_rejection_and_evaluation_failure_reach_await() {
	let mut memory = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();

	interpreter
		.start_module("await import('rejected'); throw 100;")
		.unwrap();
	let rejected = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter.reject_module(rejected).unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::ModuleLoad { offset: 13 })
	);

	interpreter
		.start_module("await import('throws'); throw 100;")
		.unwrap();
	let thrown = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(thrown, ModuleId(7), "throw 42;")
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn restoring_reissues_every_waiting_import_then_uses_normal_mode_for_new_requests()
 {
	struct RecordingLoader(Vec<Request>);

	impl ModuleLoader for RecordingLoader {
		fn load(&mut self, request: ModuleRequest<'_, '_>) -> ModuleLoad<'_> {
			let specifier =
				String::from_utf8(request.specifier_bytes().collect()).unwrap();
			let id = request.id;
			let mode = request.mode;
			self.0.push((id, request.referrer, mode, specifier));
			ModuleLoad::Ready {
				id: ModuleId(id.0 + 1),
				source: "export {};",
			}
		}
	}

	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"import('one'); await import('two'); await import('three');",
		)
		.unwrap();
	waiting(run(&mut interpreter, &mut Vec::new(), 1));
	let pending: Vec<_> = interpreter
		.pending_module_loads()
		.map(|request| request.id)
		.collect();
	assert_eq!(pending, [ModuleRequestId(1), ModuleRequestId(2)]);

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut loader = RecordingLoader(Vec::new());
	let mut restored =
		Interpreter::restore_with_loader(&mut other, &snapshot, &mut loader)
			.unwrap();
	assert_eq!(
		loader.0,
		[
			(
				pending[0],
				Some(ModuleId(1)),
				ModuleLoadMode::Restore,
				"one".into()
			),
			(
				pending[1],
				Some(ModuleId(1)),
				ModuleLoadMode::Restore,
				"two".into()
			),
		]
	);

	let next = waiting(run(&mut restored, &mut Vec::new(), 1));
	assert_eq!(next, ModuleRequestId(3));
	assert!(restored.dispatch_module_load(&mut loader).unwrap());
	assert_eq!(
		loader.0.last().unwrap(),
		&(
			next,
			Some(ModuleId(1)),
			ModuleLoadMode::Normal,
			"three".into()
		)
	);
	assert_eq!(run(&mut restored, &mut Vec::new(), 1), StepStatus::Complete);
}

#[test]
fn typescript_emitted_modules_run_with_a_small_shared_budget() {
	let entry = include_str!("fixtures/module-graph/emitted/entry.js");
	let dependency = include_str!("fixtures/module-graph/emitted/static.js");
	let dynamic = include_str!("fixtures/module-graph/emitted/dynamic.js");
	let mut memory = [0; 32 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter.start_named_module(ModuleId(1), entry).unwrap();

	let mut effects = Vec::new();
	assert_eq!(
		interpreter.step_with(1, &mut effects, &BINDINGS),
		StepStatus::BudgetExhausted
	);
	let request = waiting(run(&mut interpreter, &mut effects, 1));
	assert!(effects.is_empty());
	interpreter
		.provide_module(request, ModuleId(2), dependency)
		.unwrap();
	assert_eq!(
		interpreter.step_with(1, &mut effects, &BINDINGS),
		StepStatus::BudgetExhausted
	);

	let request = waiting(run(&mut interpreter, &mut effects, 1));
	assert_eq!(effects, [Value::Number(0.0), Value::Number(1.0)]);
	interpreter
		.provide_module(request, ModuleId(3), dynamic)
		.unwrap();
	assert_eq!(
		interpreter.step_with(1, &mut effects, &BINDINGS),
		StepStatus::BudgetExhausted
	);

	assert_eq!(run(&mut interpreter, &mut effects, 1), StepStatus::Complete);
	assert_eq!(
		effects,
		[
			Value::Number(0.0),
			Value::Number(1.0),
			Value::Number(2.0),
			Value::Number(3.0)
		]
	);
}

#[test]
fn a_namespace_method_receives_the_namespace_as_this() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_named_module(
		ModuleId(1),
		"import * as self from './self.js'; export function method() { return this === self; } throw self.method();"
	).unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(request, ModuleId(1), "")
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Boolean(true))),
	);
}

#[test]
fn star_exports_are_live_through_cycles_namespaces_and_snapshots() {
	let mut memory = [0; 160 * 1024];
	let mut destination = [0; 160 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"import { count, tick } from './barrel.js';
		 import * as ns from './barrel.js';
		 tick(); tick();
		 const keys = Object.keys(ns);
		 const entries = Object.entries(ns);
		 let enumerated = '';
		 for (const key in ns) enumerated += key;
		 if (keys.length === 3 && keys[0] === 'COUNT' && keys[1] === 'count'
		     && keys[2] === 'tick' && enumerated === 'COUNTcounttick' && ns.COUNT === count
		     && entries[0][0] === 'COUNT' && entries[1][1] === count && entries[2][1] === tick
		     && ns.count === count && ns.default === undefined) throw count;",
		)
		.unwrap();
	for (name, module, source) in [
		("./barrel.js", 2, "export * from './relay.js';"),
		(
			"./relay.js",
			3,
			"export * from './barrel.js'; export * from './leaf.js';",
		),
		("./barrel.js", 2, ""),
		(
			"./leaf.js",
			4,
			"export let count = 40; export function tick() { count++; } export { count as COUNT }; export default 900;",
		),
		("./barrel.js", 2, ""),
	] {
		let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
		assert!(
			interpreter
				.pending_module_load()
				.unwrap()
				.specifier_bytes()
				.eq(name.bytes())
		);
		interpreter
			.provide_module(request, ModuleId(module), source)
			.unwrap();
	}
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..400 {
		let status = interpreter.step(7);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			assert_eq!(
				interpreter.module_export(ModuleId(2), "count").unwrap(),
				Some(HostValue::Primitive(Value::Number(42.0))),
			);
			assert_eq!(
				interpreter.module_export(ModuleId(2), "default").unwrap(),
				None
			);
			return;
		}
		let mut image = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut image).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &image).unwrap();
		assert_eq!(run(&mut restored, &mut Vec::new(), 1), expected);
	}
	panic!("star exports did not finish linking and evaluating");
}

#[test]
fn quoted_module_names_link_empty_unicode_and_reexported_names_after_restore() {
	let mut memory = [0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_named_module(ModuleId(1), r#"
		import { "" as empty, "\uD83C\uDFAE" as emoji, "a space" as spaced } from './barrel.js';
		import * as ns from './barrel.js';
		const keys = Object.getOwnPropertyNames(ns);
		if (empty === 42 && emoji === empty && spaced === empty && ns["z name"][""] === empty
			&& ns["🎮"] === empty && Object.hasOwn(ns, "") && !Reflect.deleteProperty(ns, "")
			&& Reflect.defineProperty(ns, "", {value: empty}) && keys.length === 5
			&& keys[0] === "" && keys[1] === "a space" && keys[2] === "six points"
			&& keys[3] === "z name" && keys[4] === "🎮") throw empty;
	"#).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	let capture = |interpreter: Interpreter<'_>| {
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		snapshot
	};
	for boundary in 0..3000 {
		match interpreter.step(7) {
			StepStatus::BudgetExhausted => {
				let snapshot = capture(interpreter);
				interpreter = Interpreter::restore(&mut memory, &snapshot)
					.unwrap_or_else(|error| {
						panic!("restore at boundary {boundary}: {error:?}")
					});
			}
			StepStatus::WaitingForModule(request) => {
				let specifier: Vec<_> = interpreter
					.pending_module_load()
					.unwrap()
					.specifier_bytes()
					.collect();
				let (id, source) = match specifier.as_slice() {
					b"./barrel.js" => (
						2,
						r#"export * from './leaf.js';
						export { "six points" as "a space" } from './leaf.js';
						export * as "z name" from './leaf.js';"#,
					),
					b"./leaf.js" => (
						3,
						r#"const v = 42;
						export { v as "", v as "six points", v as "🎮" };"#,
					),
					_ => unreachable!(),
				};
				interpreter
					.provide_module(request, ModuleId(id), source)
					.unwrap();
			}
			outcome => {
				assert_eq!(outcome, expected);
				for id in [ModuleId(2), ModuleId(3)] {
					for name in ["", "🎮"] {
						assert_eq!(
							interpreter.module_export(id, name).unwrap(),
							Some(HostValue::Primitive(Value::Number(42.0)))
						);
					}
				}
				return;
			}
		}
	}
	panic!("quoted module names did not finish linking and evaluating");
}

#[test]
fn quoted_module_names_reject_lone_surrogates_duplicate_names_and_local_references()
 {
	for source in [
		r#"const a = 1; export { a as "\uD800" };"#,
		r#"export * as "\uDFFF" from "./missing.js";"#,
		r#"import { "\uD800a" as a } from "./missing.js";"#,
		r#"const a = 1; export { a as "", a as "" };"#,
		r#"const a = 1; export { "a" };"#,
		r#"import { "a" } from "./missing.js";"#,
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert!(
			matches!(
				run(&mut interpreter, &mut Vec::new(), 1),
				StepStatus::Failed(ScriptError::Syntax { .. })
			),
			"{source}"
		);
	}
}

#[test]
fn star_export_ambiguity_uses_binding_identity_and_respects_explicit_exports() {
	for (entry, barrel, success) in [
		(
			"import * as ns from './barrel.js'; const keys = Object.keys(ns);
			 if (keys.length === 1 && keys[0] === 'common') throw ns.shared;",
			"export * from './left.js'; export * from './right.js';",
			Some(Value::Undefined),
		),
		(
			"import { shared } from './barrel.js'; throw shared;",
			"export * from './left.js'; export * from './right.js';",
			None,
		),
		(
			"import { shared } from './barrel.js'; throw shared;",
			"export * from './left.js'; export * from './right.js'; export const shared = 42;",
			Some(Value::Number(42.0)),
		),
		(
			"import { common } from './barrel.js'; throw common;",
			"export * from './left.js'; export * from './right.js';",
			Some(Value::Number(42.0)),
		),
	] {
		let mut memory = [0; 128 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(entry).unwrap();
		loop {
			match run(&mut interpreter, &mut Vec::new(), 1) {
				StepStatus::WaitingForModule(request) => {
					let specifier: Vec<_> = interpreter
						.pending_module_load()
						.unwrap()
						.specifier_bytes()
						.collect();
					let (module, source) = match specifier.as_slice() {
						b"./barrel.js" => (2, barrel),
						b"./left.js" => (
							3,
							"export { common } from './origin.js'; export const shared = 900;",
						),
						b"./right.js" => (
							4,
							"export * from './origin.js'; export const shared = 900;",
						),
						b"./origin.js" => (5, "export const common = 42;"),
						_ => unreachable!(),
					};
					interpreter
						.provide_module(request, ModuleId(module), source)
						.unwrap();
				}
				outcome => {
					if let Some(value) = success {
						assert_eq!(
							outcome,
							StepStatus::Failed(ScriptError::Thrown(value)),
							"{entry}"
						);
					} else {
						assert!(
							matches!(
								outcome,
								StepStatus::Failed(
									ScriptError::ModuleLink { .. }
								)
							),
							"{outcome:?}"
						);
					}
					break;
				}
			}
		}
	}
}

#[test]
fn static_graph_loading_precedes_named_import_validation() {
	for invalid_source in [false, true] {
		let mut memory = [0; 64 * 1024];
		let mut destination = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter
			.start_module("import { absent } from './a.js'; import './b.js';")
			.unwrap();
		let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
		interpreter
			.provide_module(request, ModuleId(2), "export const a = 2;")
			.unwrap();
		let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
		assert!(
			interpreter
				.pending_module_load()
				.unwrap()
				.specifier_bytes()
				.eq("./b.js".bytes())
		);
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored =
			Interpreter::restore(&mut destination, &snapshot).unwrap();
		restored
			.provide_module(
				request,
				ModuleId(3),
				if invalid_source {
					"const = 0;"
				} else {
					"export {};"
				},
			)
			.unwrap();
		let StepStatus::Failed(error) = run(&mut restored, &mut Vec::new(), 1)
		else {
			panic!("expected the static graph to fail");
		};
		if invalid_source {
			assert!(matches!(error, ScriptError::Syntax { .. }));
		} else {
			assert!(matches!(error, ScriptError::ModuleLink { .. }));
		}
	}
}

#[test]
fn a_static_sibling_runs_while_a_cyclic_dependency_waits() {
	let mut memory = [0; 128 * 1024];
	let mut destination = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"import './a.js'; import './b.js'; mark(6);",
		)
		.unwrap();
	let mut effects = Vec::new();
	for (name, id, source) in [
		(
			"./a.js",
			2,
			"import './entry.js'; import './c.js'; mark(5);",
		),
		("./entry.js", 1, ""),
		("./c.js", 3, "mark(1); await import('./gate.js'); mark(4);"),
		("./b.js", 4, "mark(2);"),
	] {
		let request = waiting(run(&mut interpreter, &mut effects, 1));
		assert!(
			interpreter
				.pending_module_load()
				.unwrap()
				.specifier_bytes()
				.eq(name.bytes())
		);
		interpreter
			.provide_module(request, ModuleId(id), source)
			.unwrap();
	}
	let gate = waiting(run(&mut interpreter, &mut effects, 1));
	assert!(
		interpreter
			.pending_module_load()
			.unwrap()
			.specifier_bytes()
			.eq("./gate.js".bytes())
	);
	assert_eq!(effects, [Value::Number(1.0), Value::Number(2.0)]);

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut destination, &snapshot).unwrap();
	restored
		.provide_module(gate, ModuleId(5), "mark(3);")
		.unwrap();
	assert_eq!(run(&mut restored, &mut effects, 1), StepStatus::Complete);
	assert_eq!(effects, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0].map(Value::Number));
}

#[test]
fn a_rejected_sibling_propagates_while_another_dependency_is_pending() {
	let mut memory = [0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter
		.start_module(
			"try { await import('./parent.js'); } catch (reason) { mark(reason); }",
		)
		.unwrap();
	let mut effects = Vec::new();
	for (name, id, source) in [
		(
			"./parent.js",
			2,
			"import './slow.js'; import './bad.js'; mark(900);",
		),
		(
			"./slow.js",
			3,
			"mark(1); await import('./gate.js'); mark(4);",
		),
		("./bad.js", 4, "mark(2); await 0; throw 3;"),
	] {
		let request = waiting(run(&mut interpreter, &mut effects, 1));
		assert!(
			interpreter
				.pending_module_load()
				.unwrap()
				.specifier_bytes()
				.eq(name.bytes())
		);
		interpreter
			.provide_module(request, ModuleId(id), source)
			.unwrap();
	}
	let gate = waiting(run(&mut interpreter, &mut effects, 1));
	assert_eq!(effects, [1.0, 2.0, 3.0].map(Value::Number));
	interpreter.provide_module(gate, ModuleId(5), "").unwrap();
	assert_eq!(run(&mut interpreter, &mut effects, 1), StepStatus::Complete);
	assert_eq!(effects, [1.0, 2.0, 3.0, 4.0].map(Value::Number));
}

#[test]
fn a_blocked_background_module_does_not_hold_up_a_ready_await_continuation() {
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"import('background'); await import('fast'); mark(4);",
		)
		.unwrap();

	let mut effects = Vec::new();
	let background = waiting(run(&mut interpreter, &mut effects, 1));
	let fast = ModuleRequestId(background.0 + 1);
	interpreter
		.provide_module(
			background,
			ModuleId(2),
			"mark(1); await import('slow'); mark(5);",
		)
		.unwrap();
	assert_eq!(waiting(run(&mut interpreter, &mut effects, 1)), fast);
	assert_eq!(effects, [Value::Number(1.0)]);

	interpreter
		.provide_module(fast, ModuleId(3), "mark(2);")
		.unwrap();
	let slow = waiting(run(&mut interpreter, &mut effects, 1));
	assert_eq!(
		effects,
		[Value::Number(1.0), Value::Number(2.0), Value::Number(4.0)]
	);

	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored = Interpreter::restore(&mut other, &snapshot).unwrap();
	let request = restored.pending_module_load().unwrap();
	assert_eq!(request.id, slow);
	assert_eq!(request.mode, ModuleLoadMode::Restore);
	restored
		.provide_module(slow, ModuleId(4), "mark(3);")
		.unwrap();
	assert_eq!(run(&mut restored, &mut effects, 1), StepStatus::Complete);
	assert_eq!(
		effects,
		[
			Value::Number(1.0),
			Value::Number(2.0),
			Value::Number(4.0),
			Value::Number(3.0),
			Value::Number(5.0),
		]
	);
}

#[test]
fn named_imports_are_live_and_survive_a_linking_snapshot() {
	let mut memory = [0; 64 * 1024];
	let mut other = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"import { counter as n, increment, } from 'counter'; increment(); throw n;",
		)
		.unwrap();
	let id = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter.provide_module(
		id,
		ModuleId(2),
		"export let counter = 41; export const increment = function () { counter = counter + 1; };",
	).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));

	for boundary in 0..1800 {
		if boundary % 13 == 0 {
			let mut snapshot = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut snapshot).unwrap();
			let mut restored = Interpreter::restore(&mut other, &snapshot)
				.unwrap_or_else(|error| {
					panic!("restore at boundary {boundary}: {error:?}")
				});
			assert_eq!(
				run(&mut restored, &mut Vec::new(), 3),
				expected,
				"boundary {boundary}"
			);
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			outcome => {
				assert_eq!(outcome, expected);
				return;
			}
		}
	}
	panic!("the importing module did not finish");
}

#[test]
fn unexported_and_missing_bindings_fail_before_any_module_body() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("mark", BindingId(1)).unwrap();
	interpreter
		.start_module("mark(1); import { secret } from 'source';")
		.unwrap();
	let mut effects = Vec::new();
	let id = waiting(run(&mut interpreter, &mut effects, 1));
	interpreter
		.provide_module(id, ModuleId(1), "mark(2); const secret = 1;")
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut effects, 1),
		StepStatus::Failed(ScriptError::ModuleLink { offset: 18 })
	);
	assert!(effects.is_empty());
}

#[test]
fn cyclic_modules_link_live_cells_before_bodies_run() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_named_module(
			ModuleId(1),
			"import { read } from 'other'; export let n = 41; throw read();",
		)
		.unwrap();
	let id = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter.provide_module(id, ModuleId(2), "import { n } from 'entry'; export const read = function () { return n + 1; };").unwrap();
	let id = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(id, ModuleId(1), "throw 999;")
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn object_binding_declarations_export_each_name() {
	let mut memory = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module("import { x, y } from './values.js'; throw x + y;")
		.unwrap();
	let request = waiting(run(&mut interpreter, &mut Vec::new(), 1));
	interpreter
		.provide_module(
			request,
			ModuleId(2),
			"export const { left: x, right: { y } } = { left: 20, right: { y: 22 } };",
		)
		.unwrap();
	assert_eq!(
		run(&mut interpreter, &mut Vec::new(), 1),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}
