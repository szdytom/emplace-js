#![cfg_attr(target_arch = "wasm32", no_std)]
#![cfg_attr(target_arch = "wasm32", no_main)]

use core::num::NonZeroU64;

use emplace_js::{
	BindingId, Interpreter, NativeAction, NativeBinding, NativeFrame,
	NativeResume, NativeStep, ScriptError, StepStatus, Value,
};

// Capturing the return scenario needs 2775 slots; keep modest headroom.
const MEMORY_BYTES: usize = 176 * 1024;
const SNAPSHOT_BYTES: usize = MEMORY_BYTES + 16;
const TICK_LIMIT: usize = 64;
const RESUME_TICK_LIMIT: usize = 96;
const BRIDGE: BindingId = BindingId(1);
const CHECKPOINT: BindingId = BindingId(2);
const CHECKPOINT_COST: NonZeroU64 = NonZeroU64::new(2000).unwrap();

const BINDINGS: [NativeBinding<u32>; 2] = [
	NativeBinding {
		id: BRIDGE,
		max_step_work: NonZeroU64::MIN,
		step: bridge,
	},
	NativeBinding {
		id: CHECKPOINT,
		max_step_work: CHECKPOINT_COST,
		step: checkpoint,
	},
];

fn bridge(context: &mut u32, frame: NativeFrame<'_, '_>) -> NativeStep {
	*context += 1;
	let mut state = frame.state();
	let action = match frame.resume() {
		None if state[0] == 0 => {
			state[0] = 41;
			NativeAction::CallArgument { index: 0, state }
		}
		Some(NativeResume::Return(Value::Number(number))) if state[0] == 41 => {
			NativeAction::Return(Value::Number(number + f64::from(state[0])))
		}
		Some(NativeResume::Throw(Value::Number(number))) if state[0] == 41 => {
			NativeAction::Throw(Value::Number(number - f64::from(state[0])))
		}
		_ => NativeAction::IncompatibleContinuation,
	};
	NativeStep {
		action,
		work: NonZeroU64::MIN,
	}
}

fn checkpoint(context: &mut u32, _: NativeFrame<'_, '_>) -> NativeStep {
	*context += 1;
	NativeStep {
		action: NativeAction::Return(Value::Undefined),
		work: CHECKPOINT_COST,
	}
}

fn capture(throws: bool, snapshot: &mut [u8]) -> usize {
	let mut memory = [0; MEMORY_BYTES];
	let mut interpreter =
		Interpreter::new_seeded(&mut memory, 0x0123_4567_89ab_cdef).unwrap();
	interpreter.define_native("bridge", BRIDGE).unwrap();
	interpreter.define_native("checkpoint", CHECKPOINT).unwrap();
	let source = if throws {
		"async function* execute() {
		   yield* (async function*() {
		     yield 100 + bridge(function () {
		       const iterable = { [Symbol.iterator]() {
		         return {
		           next() { return { value: undefined }; },
		           return() { checkpoint(); throw 99; }
		         };
		       } };
		       function fail() { throw 83; }
		       const target = {};
		       [, target.value = fail()] = iterable;
		     });
		   })();
		 }
		 throw (await execute().next()).value;"
	} else {
		"const root = globalThis.Object.prototype;
		 const functionPrototype = Object.getPrototypeOf(bridge);
		 const arrayPrototype = Array.prototype;
		 const ready = Symbol.for('ready');
		 const marker = { [ready]: 42, [Symbol.iterator]: ready };
		 const iterator = [0, 42].values();
		 class BaseBox {
		   constructor(...values) { this.value = values[0]; }
		   readValue(value) { return value; }
		 }
		 class Box extends BaseBox {
		   static initial = 0;
		   static { this.initial = 1; }
		   origin = this.value;
		   constructor(...values) {
		     const read = () => this;
		     const initialize = () => super(...values);
		     initialize();
		     read().isBox = () => new.target === Box;
		   }
		   ['read'](value = this.current + arguments.length - 1) {
		     super.value = this.value;
		     return super.readValue(value);
		   }
		 }
		 const object = new Box(...[JSON.parse('1') + Box.initial - 1]);
		 globalThis.saved = object;
		 Math.random();
		 throw 100 + bridge(function readResult() {
		   for (const [value] of [[object]]) {
		     const read = value?.['read']?.bind(value, undefined);
		     if (iterator.next().value !== 0) throw 0;
		     const descriptor = {
		       get() { return this.value; },
		       get configurable() {
		         for (const key in { enabled: true }) {
		           const { excluded, ...labels } = { excluded: 0, get text() {
		             const entries = Object.entries({ get text() {
		             return String({ toString() {
		               return '' + { [Symbol.toPrimitive](hint) {
		                 const tag = Object.prototype.toString.call({
		                   get [Symbol.toStringTag]() {
		                     return [{ toString() {
		                       const parts = [, 'unused'];
		                       Object.defineProperty(parts, '1', { enumerable: false });
		                       Object.defineProperty(Array.prototype, '0', { configurable: true, get() {
		                         let conversions = 0;
		                         const length = { valueOf() {
		                           const position = { valueOf() {
		                             class View extends DataView {}
		                             const backing = new ArrayBuffer(40, {maxByteLength: 96});
		                             const view = new View(backing);
		                             const bytes = new Uint8Array(backing);
		                             view.setUint32(31, 1);
		                             view.setUint32(31, {valueOf() {
		                               const extra = new ArrayBuffer({valueOf() {
		                                 return [0].concat({[Symbol.isConcatSpreadable]: true,
		                                   length: 1, get 0() {
		                                     return new Uint8Array(backing, {valueOf() {
		                                       return new Uint8Array({[Symbol.iterator]() {
		                                         function* offsets() {
		                                           yield* (function*() {
		                                             yield Array.prototype.at.call({length: 1, get 0() {
		                                               return Function({toString() {
		                                                 if (++conversions === 1) checkpoint();
		                                                 return \"'use strict'; return 1;\";
		                                               }})();
		                                             }}, 0);
		                                           })();
		                                         }
		                                         return offsets();
		                                       }})[0];
		                                     }}, 0).byteOffset;
		                                   }
		                                 })[1];
		                               }}).byteLength;
		                               backing.resize(64 + extra);
		                               return bytes.byteLength - 65;
		                             }});
		                             return new DataView(backing.transfer().slice(31, 35)).getUint32(0);
		                           } };
		                           return Number(`${String.raw({raw: [{toString() {
		                             switch ('1') {
		                               default: return '';
		                               case '1'.slice(0, {valueOf() {
		                                 return ''.concat({toString() { return '1'.at(position); }});
		                               }}):
		                                 return '1';
		                             }
		                           }}]})}`);
		                         } };
		                         Object.defineProperty(parts, 'length', { value: length });
		                         return key;
		                       } });
		                       const view = Object.create(parts);
		                       view.length = 2;
	                       let part;
	                       [view].forEach(source => {
	                         Promise.resolve({get then() {
	                           part = Array.prototype.values.call(source).next().value;
	                         }});
	                       });
		                       delete Array.prototype[0];
		                       return part;
		                     } }].join();
		                   }
		                 });
		                 return hint === 'default' && tag === '[object enabled]' ? key : '';
		               } };
		             } });
		             } });
		             return entries[0][1];
		           } };
		           return labels.text === 'enabled';
		         }
		       }
		     };
		     Object.defineProperties(Box.prototype, { [{ toString() { return 'current'; } }]: descriptor });
		     if (!(saved instanceof Box) || !(saved instanceof BaseBox) || !('value' in object)
		         || !saved.isBox() || saved.origin !== 1
		         || Object.getPrototypeOf(Box.prototype) !== BaseBox.prototype
		         || Object.getPrototypeOf(BaseBox.prototype) !== root
		         || functionPrototype !== Function.prototype || Object.getPrototypeOf([]) !== arrayPrototype
		         || Object.getOwnPropertyNames(Box.prototype)[1] !== 'read' || value !== object
		         || marker[Symbol.for('ready')] !== 42 || marker[Symbol.iterator] !== ready
		         || iterator.next().value !== 42 || !iterator.next().done) throw 0;
		     return Math.imul({ valueOf() { return '0xffffffff'; } }, -read());
		   }
		 }) + Math.random();"
	};
	interpreter.start_module(source).unwrap();
	let mut calls = 0;
	let status = (0..TICK_LIMIT).find_map(|_| {
		let status = interpreter.step_with(1800, &mut calls, &BINDINGS);
		(status != StepStatus::BudgetExhausted || calls == 2).then_some(status)
	});
	assert_eq!(
		status,
		Some(StepStatus::BudgetExhausted),
		"host calls before capture: {calls}"
	);
	assert_eq!(calls, 2);
	interpreter.capture(snapshot).unwrap()
}

fn verify(throws: bool, snapshot: &[u8]) {
	let mut memory = [0; MEMORY_BYTES];
	let mut interpreter = Interpreter::restore(&mut memory, snapshot).unwrap();
	let mut calls = 0;
	let expected = if throws {
		42.0
	} else {
		142.0 + f64::from_bits(0x3fc0_9930_b59a_ab28)
	};
	let result = (0..RESUME_TICK_LIMIT)
		.map(|_| interpreter.step_with(1000, &mut calls, &BINDINGS))
		.find(|&status| status != StepStatus::BudgetExhausted);
	assert_eq!(
		result,
		Some(StepStatus::Failed(ScriptError::Thrown(Value::Number(
			expected
		))))
	);
	assert_eq!(calls, 1);
}

fn capabilities() {
	let mut memory = [0; MEMORY_BYTES];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.define_native("checkpoint", CHECKPOINT).unwrap();
	interpreter
		.start_module("checkpoint(); readFile();")
		.unwrap();
	let mut calls = 0;
	assert_eq!(
		interpreter.step_with(1000, &mut calls, &BINDINGS),
		StepStatus::BudgetExhausted
	);
	assert_eq!(
		interpreter.step_with(1000, &mut calls, &BINDINGS),
		StepStatus::Failed(ScriptError::Reference { offset: 14 })
	);
	assert_eq!(calls, 1);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
	let args: Vec<_> = std::env::args().skip(1).collect();
	if let [command] = args.as_slice() {
		assert_eq!(command, "capabilities");
		capabilities();
		return;
	}
	let [command, scenario, path] = args.as_slice() else {
		panic!("expected capture/verify, return/throw and a snapshot path");
	};
	let throws = match scenario.as_str() {
		"return" => false,
		"throw" => true,
		_ => panic!("unknown scenario: {scenario}"),
	};
	match command.as_str() {
		"capture" => {
			let mut bytes = [0; SNAPSHOT_BYTES];
			let size = capture(throws, &mut bytes);
			std::fs::write(path, &bytes[..size]).unwrap();
		}
		"verify" => verify(throws, &std::fs::read(path).unwrap()),
		_ => panic!("unknown command: {command}"),
	}
}

#[cfg(target_arch = "wasm32")]
mod wasm {
	use super::*;

	static mut BUFFER: [u8; SNAPSHOT_BYTES] = [0; SNAPSHOT_BYTES];

	#[panic_handler]
	fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
		core::arch::wasm32::unreachable()
	}

	#[unsafe(no_mangle)]
	extern "C" fn snapshot_data() -> *mut u8 {
		(&raw mut BUFFER).cast()
	}

	#[unsafe(no_mangle)]
	extern "C" fn snapshot_capacity() -> usize {
		SNAPSHOT_BYTES
	}

	#[unsafe(no_mangle)]
	extern "C" fn snapshot_capture(throws: u32) -> usize {
		// SAFETY: The single-threaded fixture has no imports or reentrant
		// entry points. The host accesses the buffer only between calls.
		capture(throws != 0, unsafe { &mut *(&raw mut BUFFER) })
	}

	#[unsafe(no_mangle)]
	extern "C" fn snapshot_verify(throws: u32, length: usize) {
		// SAFETY: The single-threaded fixture has no imports or reentrant
		// entry points. The host accesses the buffer only between calls.
		let snapshot = unsafe { &*(&raw const BUFFER) };
		verify(throws != 0, &snapshot[..length]);
	}

	#[unsafe(no_mangle)]
	extern "C" fn verify_capabilities() {
		capabilities();
	}
}
