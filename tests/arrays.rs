use emplace_js::{Interpreter, ScriptError, StepStatus, Value};

fn check_traversal_snapshots(source: &str, scenario: &str) {
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..2000 {
		let status = interpreter.step(19);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("{scenario} did not finish");
}

#[test]
fn sequential_index_writes_finish_with_linear_work() {
	let mut memory = vec![0; 512 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			"const values = [];
			for (let index = 0; index < 2000; index++) values[index * 2] = index;
			if (values.length !== 3999 || values[3998] !== 1999 ||
			    values[100] !== 50 || 3997 in values) throw 1;
			let writes = 0;
			Object.setPrototypeOf(values, {set 4000(value) { writes += value; }});
			values[4000] = 42;
			if (values.length !== 3999 || Object.hasOwn(values, 4000)) throw 2;
			throw writes;",
		)
		.unwrap();
	assert_eq!(
		interpreter.step(400_000),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn array_reversal_and_copy_keep_property_order_and_holes_across_snapshots() {
	let source = r#"
		const array = [, 2, , 4];
		if (array.reverse() !== array || array.length !== 4 || array[0] !== 4 ||
		    1 in array || array[2] !== 2 || 3 in array) throw 1;
		const dense = array.toReversed();
		if (dense.length !== 4 || dense[1] !== 2 || dense[3] !== 4 ||
		    !Object.hasOwn(dense, 0) || !Object.hasOwn(dense, 2) ||
		    dense[0] !== undefined || dense[2] !== undefined) throw 2;
		if (Array.prototype.toReversed.call('abc').join('') !== 'cba') throw 3;
		let trace = '';
		const accessor = {
			get length() { trace += 'length;'; return 2; },
			get 0() { trace += 'get0;'; return 'zero'; },
			get 1() { trace += 'get1;'; return 'one'; },
			set 0(x) { if (x !== 'one') throw 4; trace += 'set0;'; },
			set 1(x) { if (x !== 'zero') throw 5; trace += 'set1;'; },
		};
		if (Array.prototype.reverse.call(accessor) !== accessor ||
		    trace !== 'length;get0;get1;set0;set1;') throw 6;
		const fixedUpper = { length: 2 };
		Object.defineProperty(fixedUpper, '1', { value: 24 });
		try { Array.prototype.reverse.call(fixedUpper); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (fixedUpper[0] !== 24 || fixedUpper[1] !== 24) throw 8;
		const fixedLower = { length: 2 };
		Object.defineProperty(fixedLower, '0', { value: 24 });
		try { Array.prototype.reverse.call(fixedLower); throw 9; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (1 in fixedLower) throw 10;
		const inherited = Object.create({ 0: 'inherited' });
		inherited.length = 2;
		Array.prototype.reverse.call(inherited);
		if (inherited[1] !== 'inherited' || Object.hasOwn(inherited, 0)) throw 11;
		trace = '';
		const marker = {};
		const receiver = {
			get length() { trace += 'length;'; return 3; },
			get 0() { trace += 'get0;'; return 40; },
			get 1() { throw 12; },
			get 2() { trace += 'get2;'; return 42; },
			get constructor() { throw 13; },
		};
		const index = { valueOf() { trace += 'index;'; return -2.4; } };
		const modified = Array.prototype.with.call(receiver, index, marker);
		if (trace !== 'length;index;get0;get2;' || modified.length !== 3 ||
		    modified[0] !== 40 || modified[1] !== marker ||
		    modified[2] !== 42 || Object.getPrototypeOf(modified) !== Array.prototype) throw 14;
		if ([1].with()[0] !== undefined || !Object.hasOwn([, 1].with(1, 2), 0)) throw 15;
		for (const check of [
			() => [1].with(1, 2),
			() => [1].with(-2, 2),
			() => [1].with(Infinity, 2),
			() => Array.prototype.toReversed.call({length: 4294967296}),
			() => Array.prototype.with.call({length: 4294967296}, 0, 1),
		]) {
			try { check(); throw 16; }
			catch (error) { if (!(error instanceof RangeError)) throw error; }
		}
		throw 42;
	"#;
	check_traversal_snapshots(source, "array reversal and copy");
}

#[test]
fn array_to_spliced_copies_live_elements_and_resumes_at_insertions() {
	let source = r#"
		const copy = Array.prototype.toSpliced;
		const sparse = [, 1, , 3];
		const unchanged = sparse.toSpliced();
		if (unchanged === sparse || unchanged.length !== 4 ||
		    !Object.hasOwn(unchanged, 0) || !Object.hasOwn(unchanged, 2) ||
		    unchanged[0] !== undefined || 0 in sparse || 2 in sparse) throw 1;
		const omitted = sparse.toSpliced(1);
		const explicit = sparse.toSpliced(1, undefined, 42);
		if (omitted.length !== 1 || !Object.hasOwn(omitted, 0) ||
		    explicit.length !== 5 || explicit[1] !== 42 || explicit[2] !== 1 ||
		    explicit[3] !== undefined || explicit[4] !== 3) throw 2;
		let trace = '';
		const marker = {};
		const receiver = {
			get length() { trace += 'length;'; return {valueOf() { trace += 'size;'; return 4; }}; },
			get 0() { trace += 'get0;'; return 40; },
			get 1() { throw 3; },
			get 2() { throw 4; },
			get 3() { trace += 'get3;'; return 43; },
			get constructor() { throw 5; },
		};
		const start = { valueOf() { trace += 'start;'; return -3.1; } };
		const count = { valueOf() { trace += 'count;'; return 2.8; } };
		const result = copy.call(receiver, start, count, 41, marker);
		if (trace !== 'length;size;start;count;get0;get3;' ||
		    result.length !== 4 || result[0] !== 40 || result[1] !== 41 ||
		    result[2] !== marker || result[3] !== 43) throw 6;
		if ([40].toSpliced(Infinity, 1, 41, 42).join(',') !== '40,41,42' ||
		    [40, 41].toSpliced(-Infinity, 1, 42).join(',') !== '42,41') throw 7;
		const huge = { length: 9007199254740991, 9007199254740990: 42 };
		const reduced = copy.call(huge, 0, 9007199254740990);
		if (reduced.length !== 1 || reduced[0] !== 42) throw 8;
		try { copy.call(huge, 0, 0, true); throw 9; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { copy.call({ length: 4294967296 }); throw 10; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		throw 42;
	"#;
	check_traversal_snapshots(source, "array splice copy");
}

#[test]
fn array_splice_resumes_species_copy_and_mutation_in_separate_steps() {
	let source = r#"
		const array = [0, , 2, 3, , 5];
		const removed = array.splice(1, 2, 11, 12, 13);
		if (removed.length !== 2 || 0 in removed || removed[1] !== 2 ||
		    array.length !== 7 || array[1] !== 11 || array[3] !== 13 ||
		    array[4] !== 3 || 5 in array || array[6] !== 5) throw 1;
		const shorter = array.splice(-5, 4, 42);
		if (shorter.length !== 4 || shorter[0] !== 12 || shorter[2] !== 3 ||
		    3 in shorter || array.length !== 4 || array[2] !== 42 ||
		    array[3] !== 5 || 4 in array) throw 2;
		if (array.splice().length !== 0 || array.length !== 4 ||
		    array.splice(2, undefined).length !== 0 ||
		    array.splice(2).join(',') !== '42,5' || array.length !== 2) throw 3;
		let trace = '';
		let length = 4;
		const source = {
			get length() { trace += 'length;'; return length; },
			set length(n) { trace += 'setLength;'; length = n; },
			get 1() { trace += 'get1;'; return 41; },
			set 1(x) { if (x !== 43) throw 4; trace += 'set1;'; },
			get 2() { trace += 'get2;'; return 42; },
			get 3() { trace += 'get3;'; return 43; },
		};
		const fromObject = Array.prototype.splice.call(source, 1, 2);
		if (trace !== 'length;get1;get2;get3;set1;setLength;' ||
		    fromObject.join(',') !== '41,42' || length !== 2 || 3 in source || 2 in source) throw 5;
		trace = '';
		const backwards = { length: 3,
			get 0() { trace += '0'; return 40; }, set 0(v) { if (v !== 'a') throw 6; },
			get 1() { trace += '1'; return 41; }, set 1(v) { if (v !== 'b') throw 7; },
			get 2() { trace += '2'; return 42; }, set 2(v) { if (v !== 'c') throw 8; },
		};
		Array.prototype.splice.call(backwards, 0, 0, 'a', 'b', 'c', 'd');
		if (trace !== '210' || backwards.length !== 7 || backwards[3] !== 'd' ||
		    backwards[4] !== 40 || backwards[6] !== 42) throw 9;
		trace = '';
		const speciesArray = [20, 21, 22];
		Object.defineProperty(speciesArray, 'constructor', { get() {
			trace += 'constructor;';
			return { get [Symbol.species]() {
				trace += 'species;';
				return function Custom(len) {
					if (len !== 2) throw 10;
					trace += 'construct;';
					this.saved = true;
				};
			} };
		} });
		const custom = speciesArray.splice(1, 2);
		if (trace !== 'constructor;species;construct;' || !custom.saved ||
		    custom.length !== 2 || custom[0] !== 21 || custom[1] !== 22 ||
		    Array.isArray(custom) || speciesArray.length !== 1) throw 11;
		try { Array.prototype.splice.call({length: 9007199254740991}, 0, 0, 1); throw 12; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	check_traversal_snapshots(source, "array splice mutation");
}

#[test]
fn array_shifts_resume_gets_writes_deletions_and_length_changes() {
	let source = r#"
		const array = [, 41, , 43];
		if (array.shift() !== undefined || array.length !== 3 ||
		    array[0] !== 41 || 1 in array || array[2] !== 43 || 3 in array) throw 1;
		if (array.unshift(39, 40) !== 5 || array[0] !== 39 || array[2] !== 41 ||
		    3 in array || array[4] !== 43) throw 2;
		let trace = '';
		let length = 3;
		const object = {
			get length() { trace += 'length;'; return length; },
			set length(value) { trace += 'setLength;'; length = value; },
			get 0() { trace += 'get0;'; return 40; },
			set 0(value) { trace += 'set0;'; if (value !== 41) throw 3; },
			get 1() { trace += 'get1;'; return 41; },
			set 1(value) { trace += 'set1;'; if (value !== 42) throw 4; },
			get 2() { trace += 'get2;'; return 42; },
			get constructor() { throw 5; },
		};
		if (Array.prototype.shift.call(object) !== 40 || length !== 2 || 2 in object ||
		    trace !== 'length;get0;get1;set0;get2;set1;setLength;') throw 6;
		trace = '';
		if (Array.prototype.unshift.call(object) !== 2 ||
		    trace !== 'length;setLength;') throw 7;
		const empty = { set length(value) { if (value !== 0) throw 8; trace += 'empty;'; },
			get 0() { throw 9; },
		};
		if (Array.prototype.shift.call(empty) !== undefined ||
		    trace !== 'length;setLength;empty;') throw 10;
		try { Array.prototype.unshift.call({ length: 9007199254740991 }, 1); throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	check_traversal_snapshots(source, "array shifts");
}

#[test]
fn array_sort_resumes_stable_comparisons_and_preserves_hole_semantics() {
	let source = r#"
		const numbers = [10, 2, 1, 11];
		if (numbers.sort() !== numbers || numbers.join(',') !== '1,10,11,2') throw 1;
		if (['\ue000', '𠮷', 'alpha', 'alphabet'].sort().join('|') !== 'alpha|alphabet|𠮷|\ue000') throw 2;
		const sparse = [3, , undefined, 1, , 2];
		const compare = function (a, b) {
			if (this !== undefined || a === undefined || b === undefined) throw 3;
			return { valueOf() { return a - b; } };
		};
		const copied = sparse.toSorted(compare);
		if (copied.length !== 6 || copied[0] !== 1 || copied[2] !== 3 ||
		    copied[3] !== undefined || !Object.hasOwn(copied, 5) || 1 in sparse) throw 4;
		sparse.sort(compare);
		if (sparse.length !== 6 || sparse[0] !== 1 || sparse[2] !== 3 ||
		    sparse[3] !== undefined || !Object.hasOwn(sparse, 3) || 4 in sparse || 5 in sparse) throw 5;
		const entries = [
			{k: 2, id: 'a'}, {k: 1, id: 'b'}, {k: 2, id: 'c'}, {k: 1, id: 'd'},
			{k: 2, id: 'e'}, {k: 1, id: 'f'}, {k: 2, id: 'g'},
		];
		const stable = entries.toSorted((a, b) => a.k === b.k ? NaN : a.k - b.k);
		if (stable.map(x => x.id).join('') !== 'bdfaceg' ||
		    entries[0].id !== 'a') throw 6;
		let events = '';
		const receiver = {
			get length() { events += 'length;'; return 3; },
			get 0() { events += 'get0;'; return 42; },
			set 0(v) { if (v !== 40) throw 7; events += 'set0;'; },
			get 2() { events += 'get2;'; return 40; },
		};
		if (Array.prototype.sort.call(receiver, (a, b) => {
			events += 'compare;';
			return a - b;
		}) !== receiver || events !== 'length;get0;get2;compare;set0;' ||
		    receiver[1] !== 42 || 2 in receiver) throw 8;
		const original = [2, 1];
		const marker = {};
		try { original.sort(() => { throw marker; }); throw 9; }
		catch (error) { if (error !== marker || original[0] !== 2) throw error; }
		try { Array.prototype.toSorted.call({length: 4294967296, get 0() { throw 10; }}); throw 11; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		try { Array.prototype.sort.call({get length() { throw 12; }}, 3); throw 13; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	check_traversal_snapshots(source, "array stable sort");
}

#[test]
fn array_sort_updates_indexed_cursors_after_guest_callbacks() {
	let source = r#"
		const original = [2, 1];
		const changing = [7, 8, 9];
		Object.defineProperty(changing, '1', { get() {
			delete changing[2];
			changing[3] = 10;
			return 3;
		} });
		const read = changing.toSorted();
		if (read.length !== 3 || read[0] !== 3 || read[1] !== 7 ||
		    !Object.hasOwn(read, 2) || read[2] !== undefined) throw 14;
		let stored = 0;
		original.sort((a, b) => {
			Object.defineProperty(original, '0', { set(value) { stored = value; } });
			return a - b;
		});
		if (stored !== 1 || original[1] !== 2) throw 15;
		const fixed = Object.freeze([2, 1]);
		try { fixed.sort(); throw 16; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	check_traversal_snapshots(source, "array sort and indexed callbacks");
}

#[test]
fn array_flat_flattens_nested_sources_across_snapshots() {
	let source = r#"
		const inner = [1, , [2, [3]]];
		const values = [, inner, 4];
		const shallow = values.flat();
		if (shallow.length !== 3 || shallow[0] !== 1 ||
		    shallow[1] !== inner[2] || shallow[2] !== 4) throw 1;
		const keep = values.flat(-1);
		if (keep.length !== 2 || keep[0] !== inner || keep[1] !== 4) throw 2;
		let reads = '';
		const proto = {get 0() { reads += 'g'; return values; }};
		const generic = Object.create(proto);
		Object.defineProperty(generic, 'length', {get() { reads += 'l'; return 2; }});
		const flat = Array.prototype.flat.call(generic, {
			valueOf() { reads += 'd'; return Infinity; }
		});
		if (reads !== 'ldg' || flat.join(',') !== '1,2,3,4') throw 3;
		const cycle = [];
		cycle[0] = cycle;
		if (cycle.flat(20)[0] !== cycle) throw 4;
		throw 42;
	"#;
	check_traversal_snapshots(source, "array flattening");
}

#[test]
fn array_flat_map_preserves_species_and_mapper_order_across_snapshots() {
	let source = r#"
		let trace = '';
		const target = Object.create({set 0(value) { throw 1; }});
		const values = [11, , 20];
		Object.defineProperty(values, 'constructor', {
			get() {
				trace += 'c';
				return {get [Symbol.species]() {
					trace += 's';
					return function (length) {
						if (length !== 0) throw 2;
						trace += 'n';
						return target;
					};
				}};
			}
		});
		const result = values.flatMap(function (value, index, source) {
			if (this !== target || source !== values) throw 3;
			trace += index;
			if (index === 0) {
				delete values[2];
				values[3] = 100;
				return [value, , [12]];
			}
			throw 4;
		}, target);
		if (result !== target || trace !== 'csn0' || target[0] !== 11 ||
		    target[1][0] !== 12 || '2' in target || 'length' in target) throw 5;
		try {
			Array.prototype.flatMap.call({get length() { throw 19; }}, null);
			throw 6;
		} catch (e) { if (e !== 19) throw e; }
		throw 42;
	"#;
	check_traversal_snapshots(source, "array mapped flattening");
}

#[test]
fn array_at_uses_captured_length_and_reads_one_live_property() {
	let source = r#"
		const at = Array.prototype.at;
		let order = '';
		const source = {
			get length() { order += 'l'; return { valueOf() { order += 'n'; return 2; } }; },
			get 1() { order += 'g'; return this.marker; },
			marker: 42
		};
		const index = { valueOf() { order += 'i'; Object.defineProperty(source, 'length', {value: 0}); return -1; } };
		if (at.call(source, index) !== 42 || order !== 'lnig') throw 1;
		const arr = [40,,42];
		let effects = 0;
		Object.defineProperty(Array.prototype, '1', {configurable: true, get() { effects++; return this[0] + 1; }});
		if (arr.at(-2) !== 41 || effects !== 1 || arr.at(-1) !== 42) throw 2;
		delete Array.prototype[1];
		if (arr.at(1) !== undefined || arr.at(-4) !== undefined || arr.at(Infinity) !== undefined) throw 3;
		if (arr.at(-0.8) !== 40 || arr.at() !== 40 || at.call('ABC', -1) !== 'C') throw 4;
		if (at.call({length: Infinity, 9007199254740990: 42}, -1) !== 42) throw 5;
		if ([].at({valueOf() { effects++; return 0; }}) !== undefined || effects !== 2) throw 6;
		try { at.call({length: Symbol()}, index); throw 7; }
		catch (error) { if (!(error instanceof TypeError) || order !== 'lnig') throw error; }
		try { [].at(Symbol()); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const method = { read() { if (this !== undefined) throw 9; return 42; } }.read;
		throw [method].at(0)();
	"#;
	check_traversal_snapshots(source, "array at");
}

#[test]
fn map_preserves_holes_and_filter_packs_the_original_values() {
	let source = r#"
		let calls = '';
		const input = [,20,,22];
		const context = {};
		Object.defineProperty(Array.prototype, '0', {
			configurable: true,
			get() { calls += 'g'; return 19; },
			set(value) { throw 1; }
		});
		const mapped = input.map(function (value, index, source) {
			if (this !== context || source !== input) throw 2;
			calls += index;
			if (index === 0) delete input[1];
			return value + 1;
		}, context);
		if (calls !== 'g03' || mapped.length !== 4 || mapped[0] !== 20 || mapped[3] !== 23) throw 3;
		if (Object.hasOwn(mapped, '1') || Object.hasOwn(mapped, '2')) throw 4;
		const filtered = input.filter(function (value, index, source) {
			if (this !== context || source !== input) throw 5;
			if (index === 3) source[3] = 1;
			return index > 0;
		}, context);
		delete Array.prototype[0];
		if (filtered.length !== 1 || filtered[0] !== 22 || input[3] !== 1) throw 6;
		const like = {0: 20, 2: 22, length: 3, get constructor() { throw 7; }};
		const dense = Array.prototype.filter.call(like, () => true);
		if (dense.length !== 2 || dense[0] + dense[1] !== 42) throw 8;
		try { Array.prototype.map.call({length: 4294967296}, () => { throw 9; }); throw 10; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		throw dense[0] + dense[1];
	"#;
	check_traversal_snapshots(source, "map and filter traversal");
}

#[test]
fn map_and_filter_respect_species_and_define_own_result_properties() {
	let source = r#"
		let calls = '';
		function Result(length) {
			calls += 'c';
			this.requested = length;
			Object.defineProperty(this, '0', {configurable: true, set(value) { throw 1; }});
		}
		const ctor = { get [Symbol.species]() { if (this !== ctor) throw 2; calls += 's'; return Result; } };
		const input = [20,,22];
		Object.defineProperty(input, 'constructor', {configurable: true, get() { calls += 'r'; return ctor; }});
		try { input.map(null); throw 3; }
		catch (error) { if (!(error instanceof TypeError) || calls !== '') throw error; }
		const mapped = input.map(value => { calls += 'm'; return value + 1; });
		if (calls !== 'rscmm' || !(mapped instanceof Result) || mapped.requested !== 3 || mapped[0] !== 21 || mapped[2] !== 23) throw 4;
		if (Object.hasOwn(mapped, '1') || Object.hasOwn(mapped, 'length')) throw 5;
		const desc = Object.getOwnPropertyDescriptor(mapped, '0');
		if (!desc.writable || !desc.enumerable || !desc.configurable) throw 6;
		const filtered = input.filter(() => true);
		if (!(filtered instanceof Result) || filtered.requested !== 0 || filtered[0] + filtered[1] !== 42) throw 7;
		Object.defineProperty(input, 'constructor', {value: 4, configurable: true});
		try { input.map(x => x); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		Object.defineProperty(input, 'constructor', {value: {[Symbol.species]: null}, configurable: true});
		if (!Array.isArray(input.map(x => x))) throw 9;
		let transformed = 0;
		function Locked() { return Object.preventExtensions({}); }
		Object.defineProperty(input, 'constructor', {value: {[Symbol.species]: Locked}});
		try { input.map(x => { transformed++; return x; }); throw 10; }
		catch (error) { if (!(error instanceof TypeError) || transformed !== 1) throw error; }
		throw filtered[0] + filtered[1];
	"#;
	check_traversal_snapshots(source, "array species creation");
}

#[test]
fn concat_preserves_sparse_indices_and_observes_spreadability() {
	let source = "
		let order = '';
		const inherited = {get 1() { order += 'i'; return 2; }};
		const spread = Object.create(inherited);
		Object.defineProperties(spread, {
			[Symbol.isConcatSpreadable]: {get() { order += 's'; return true; }},
			length: {get() { order += 'l'; return {
				valueOf() { order += 'n'; return 3.9; }
			}; }},
			0: {get() { order += 'a'; return 4; }}
		});
		const single = [9, 10];
		single[Symbol.isConcatSpreadable] = false;
		const head = [30, , 6];
		const result = head.concat(spread, single, 0, [,]);
		if (order !== 'slnai' || result.length !== 9 ||
		    1 in result || 5 in result || 8 in result ||
		    result[6] !== single || result[7] !== 0 ||
		    head.length !== 3 || !Array.isArray(result) ||
		    Array.prototype.concat.length !== 1) throw 1;
		const boxed = Array.prototype.concat.call('x', 7);
		if (typeof boxed[0] !== 'object' || boxed[0].valueOf() !== 'x' ||
		    boxed[1] !== 7) throw 2;
		try { Array.prototype.concat.call(null); throw 3; }
		catch (e) { if (e.constructor !== TypeError) throw e; }
		try {
			[0].concat({[Symbol.isConcatSpreadable]: 1, length: Infinity});
			throw 4;
		} catch (e) { if (e.constructor !== TypeError) throw e; }
		throw result[0] + result[2] + result[3] + result[4];
	";
	check_traversal_snapshots(source, "sparse concat");
}

#[test]
fn concat_constructs_species_before_accessing_elements_and_sets_final_length() {
	let source = "
		let trace = '';
		let targetLength;
		const proto = {
			set 0(value) { throw 1; },
			set length(value) { trace += 'l'; targetLength = value; }
		};
		const target = Object.create(proto);
		function Result(initialLength) {
			trace += 'c';
			if (initialLength !== 0) throw 2;
			return target;
		}
		const input = [40, 2, ,];
		Object.defineProperty(input, 'constructor', {
			configurable: true,
			get() { trace += 'n'; return {
				get [Symbol.species]() { trace += 'p'; return Result; }
			}; }
		});
		Object.defineProperty(input, Symbol.isConcatSpreadable, {
			get() { trace += 's'; return undefined; }
		});
		Object.defineProperty(input, '0', {
			get() { trace += 'a'; delete input[2]; return 40; }
		});
		const result = input.concat();
		if (result !== target || trace !== 'npcsal' || targetLength !== 3 ||
		    !Object.hasOwn(result, '0') || Object.hasOwn(result, '2')) throw 3;
		const locked = Object.defineProperty({}, 'length', {value: 0});
		Object.defineProperty(input, 'constructor', {value: {
			[Symbol.species]: function () { return locked; }
		}});
		try { input.concat(); throw 4; }
		catch (e) {
			if (e.constructor !== TypeError || locked[0] !== 40) throw e;
		}
		throw result[0] + result[1];
	";
	check_traversal_snapshots(source, "concat species");
}

#[test]
fn array_traversal_preserves_callback_order_across_snapshots() {
	let source = r#"
		const trace = [];
		const parent = {get 1() { trace.push("get:1"); return 11; }};
		const input = Object.create(parent);
		Object.defineProperty(input, "length", {get() {
			trace.push("length");
			return {valueOf() { trace.push("convert"); return 4; }};
		}});
		input[0] = 10;
		input[2] = 12;
		const result = Array.prototype.forEach.call(input, function(value, index, receiver) {
			if (this !== 17 || receiver !== input || arguments.length !== 3) throw 1;
			trace.push(index + ":" + value);
			delete input[2];
			input[3] = 13;
			input[4] = 14;
		}, 17);
		if (result !== undefined || trace.join() !== "length,convert,0:10,get:1,1:11,3:13") throw 2;

		try {
			Array.prototype.some.call(input, 7);
			throw 3;
		} catch (error) {
			if (!(error instanceof TypeError) || trace.join() !== "length,convert,0:10,get:1,1:11,3:13,length,convert") throw error;
		}
		if (![, 42, 7].some((v, i) => { if (i !== 1) throw 4; return v; })) throw 5;
		if ([, 0, 7].every((v, i) => { if (i !== 1) throw 6; return v; })) throw 7;
		if ([,].some(() => {throw 8;}) || ![,].every(() => {throw 9;})) throw 10;
		if (!Array.prototype.some.call({length: 4294967296, 0: 10}, v => v === 10)) throw 15;

		const array = [1, , 3];
		Object.defineProperty(Array.prototype, "1", {configurable: true, value: 42});
		if (!array.some((v, i) => i === 1 && v === 42)) throw 11;
		delete Array.prototype[1];
		const visits = [];
		Array.prototype.forEach.call("abc", function(value, index, receiver) {
			if (this !== undefined || typeof receiver !== "object" || String(receiver) !== "abc") throw 12;
			visits.push(value + index);
		});
		if (visits.join() !== "a0,b1,c2") throw 13;
		try { [1].every(() => {throw 42;}); } catch (error) { throw error; }
		throw 14;
	"#;
	check_traversal_snapshots(source, "array traversal");
}

#[test]
fn array_reduction_preserves_accumulators_and_direction_across_snapshots() {
	let source = r#"
		const array = [, 1, , 3];
		const order = [];
		Object.defineProperty(array, "2", {configurable: true, get() {
			order.push("get:2");
			return 2;
		}});
		const sum = array.reduce(function(accumulator, value, index, source) {
			if (this !== undefined || source !== array || arguments.length !== 4) throw 1;
			order.push(index + ":" + value);
			source[4] = 5;
			return accumulator + value;
		});
		if (sum !== 6 || order.join() !== "get:2,2:2,3:3") throw 2;

		const parent = {get 1() { return "b"; }};
		const input = Object.create(parent);
		input[0] = "a";
		input[2] = "c";
		input.length = 3;
		const seed = {text: ""};
		if (Array.prototype.reduceRight.call(input, (acc, value, index) => {
			acc.text += value + index;
			return acc;
		}, seed) !== seed || seed.text !== "c2b1a0") throw 3;
		if ([,].reduce(() => {throw 4;}, undefined) !== undefined) throw 5;
		if ([, seed].reduceRight(() => {throw 6;}) !== seed) throw 7;
		const changing = [1, 2, 3, 4];
		if (changing.reduceRight((acc, value, index) => {
			if (index === 3) {
				delete changing[2];
				delete changing[0];
				changing[1] = 6;
				changing[0] = 7;
			}
			return acc + value;
		}, 0) !== 17) throw 12;
		try { [,,].reduce(() => {}); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { [].reduceRight(3, seed); throw 9; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }

		const large = {length: 4294967298, 4294967297: seed};
		Array.prototype.reduceRight.call(large, (acc, value, index) => {
			if (acc !== 42 || value !== seed || index !== 4294967297) throw 10;
			throw acc;
		}, 42);
		throw 11;
	"#;
	check_traversal_snapshots(source, "array reduction");
}

#[test]
fn dense_array_traversal_reuses_its_index_cursor_in_both_directions() {
	let source = r#"
		const values = [];
		for (let i = 0; i < 256; i++) values.push(i);
		const left = values.reduce((a, v) => a + v, 0);
		const right = values.reduceRight((a, v) => a + v, 0);
		if (left !== 32640 || right !== 32640) throw 1;
		throw 42;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		interpreter.step(120_000),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn array_searches_preserve_coercion_and_comparison_progress() {
	let source = r#"
		const needle = {};
		const values = [needle, , 0 / 0, -0, undefined, needle];
		if (!values.includes(0 / 0) || values.indexOf(0 / 0) !== -1 ||
				values.lastIndexOf(0 / 0) !== -1) throw 1;
		if (!values.includes(0) || values.indexOf(0) !== 3 || values.lastIndexOf(0) !== 3) throw 2;
		if (![,,].includes(undefined) || [,,].indexOf(undefined) !== -1 ||
				[,,].lastIndexOf(undefined) !== -1) throw 3;
		if (values.indexOf(undefined) !== 4 || values.lastIndexOf(needle) !== 5 ||
				values.lastIndexOf(needle, undefined) !== 0 || values.indexOf({}) !== -1) throw 4;
		if (values.lastIndexOf(needle, -0.5) !== 0 || values.lastIndexOf(needle, -7) !== -1 ||
				values.lastIndexOf(needle, 1 / 0) !== 5 || values.indexOf(needle, 1 / 0) !== -1 ||
				values.indexOf(needle, -1 / 0) !== 0 || values.lastIndexOf(needle, -1 / 0) !== -1) throw 5;
		if (!values.includes(needle, -1.9) || values.indexOf(needle, -2.9) !== 5 ||
				values.lastIndexOf(needle, -2.9) !== 0) throw 6;
		if ([].indexOf(needle, Symbol()) !== -1 || [].lastIndexOf(needle, Symbol()) !== -1 ||
				[].includes(needle, Symbol())) throw 7;

		let order = "";
		const parent = {get 4294967297() { order += "G"; return needle; }};
		const input = Object.create(parent);
		Object.defineProperty(input, "length", {get() {
			order += "L";
			return {valueOf() { order += "V"; return 4294967298; }};
		}});
		const start = {valueOf() { order += "S"; return -1; }};
		if (Array.prototype.lastIndexOf.call(input, needle, start) !== 4294967297 ||
				order !== "LVSG") throw 8;
		if (Array.prototype.indexOf.call(input, needle, start) !== 4294967297 ||
				order !== "LVSGLVSG") throw 9;

		const mutated = [0, 0, 0];
		if (mutated.indexOf(needle, {valueOf() {
			mutated[2] = needle;
			mutated[3] = needle;
			return 2;
		}}) !== 2) throw 10;
		if (mutated.includes(1, {valueOf() { mutated[4] = 1; return 4; }})) throw 11;
		const text = "a string whose comparison is long enough to survive multiple ticks of byte checks";
		if (![text].includes("a string whose comparison is " + "long enough to survive multiple ticks of byte checks") ||
				[text].indexOf("a string whose comparison is " + "long enough to survive multiple ticks of byte check?") !== -1) throw 12;
		try { [0].includes(0, {valueOf() {throw 42;}}); } catch (error) { throw error; }
		throw 13;
	"#;
	check_traversal_snapshots(source, "array search");
}

#[test]
fn array_find_methods_read_holes_and_return_the_original_match() {
	let source = r#"
		const a = [1, , 3];
		const trace = [];
		const object = {};
		if (a.find(function(value, index, receiver) {
			if (this !== 17 || receiver !== a) throw 1;
			trace.push(index);
			if (index === 0) delete a[2];
			if (index === 1) {
				if (value !== undefined) throw 2;
				a[1] = object;
				return true;
			}
			return false;
		}, 17) !== undefined || trace.join() !== "0,1") throw 3;
		if (a.findIndex(value => value === undefined) !== 2 ||
				a.findLastIndex(value => value === undefined) !== 2 ||
				a.findLast(value => value === 0) !== undefined ||
				a.findIndex(() => false) !== -1) throw 4;
		if (a.findLast((value, index) => {
			if (index === 1) {
				a[1] = {};
				return true;
			}
			return false;
		}) !== object) throw 5;
		const parent = {get 4294967297() { return object; }};
		const input = Object.create(parent);
		input.length = 4294967298;
		if (Array.prototype.findLastIndex.call(input, (value) => value === object) !== 4294967297) throw 6;
		try { [].findLastIndex(1); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		[,].find(() => {throw 42;});
		throw 8;
	"#;
	check_traversal_snapshots(source, "array predicate search");
}

#[test]
fn array_length_descriptors_coerce_values_and_preserve_writability() {
	let source = r#"
		const a = [0, 1, 2, 3, 4, 5, 6, 7];
		let calls = 0;
		const length = {valueOf() { calls++; return 3; }};
		Object.defineProperty(a, "length", {value: length, writable: false});
		const desc = Object.getOwnPropertyDescriptor(a, "length");
		if (calls !== 2 || desc.value !== 3 || desc.writable || desc.enumerable || desc.configurable) throw 1;
		if (a.length !== 3 || a[3] !== undefined || a[2] !== 2) throw 2;
		if (!Reflect.defineProperty(a, "length", {value: "3"}) ||
				Reflect.defineProperty(a, "length", {value: 4}) ||
				Reflect.defineProperty(a, "length", {writable: true})) throw 3;
		try { a.length = length; throw 4; }
		catch (error) { if (!(error instanceof TypeError) || calls !== 2) throw error; }
		try { a[3] = 99; throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { a.push(); throw 6; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { a.pop(); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (a.length !== 3 || 2 in a) throw 8;
		a[2] = 10;

		const b = [0, 1, 2, 3];
		if ((b["length"] = length) !== length || calls !== 4 || b.length !== 3) throw 9;
		let phase = 0;
		try {
			Reflect.defineProperty(b, "length", {value: {valueOf() { return ++phase; }}});
			throw 10;
		} catch (error) {
			if (!(error instanceof RangeError) || b.length !== 3 || phase !== 2) throw error;
		}
		Object.defineProperties(b, {length: {value: "2", writable: false}});
		const all = Object.getOwnPropertyDescriptors(b);
		if (b.length !== 2 || b[2] !== undefined || all.length.writable) throw 11;
		throw a[2] + calls * 8;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("array length definition did not finish");
}

#[test]
fn array_index_descriptors_control_writes_enumeration_and_shrinking() {
	let source = r#"
		const arr = [10, "unchangeable", 24, 18];
		Object.defineProperty(arr, "1", {writable: false, configurable: false, enumerable: false});
		const desc = Object.getOwnPropertyDescriptor(arr, "1");
		if (desc.value !== "unchangeable" || desc.writable || desc.enumerable || desc.configurable) throw 1;
		if (!Reflect.defineProperty(arr, "1", {value: "un" + "changeable"}) ||
		    Reflect.defineProperty(arr, "1", {value: "other"})) throw 2;
		if (Object.keys(arr).join() !== "0,2,3" ||
		    Object.getOwnPropertyNames(arr).join() !== "0,1,2,3,length" ||
		    Object.values(arr).join() !== "10,24,18") throw 3;
		const copied = Object.assign({}, arr);
		if ("1" in copied || copied[3] !== 18) throw 4;
		let enumerated = "";
		for (const key in arr) enumerated += key;
		if (enumerated !== "023") throw 5;
		try { arr[1] = "other"; throw 6; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (Reflect.deleteProperty(arr, "1")) throw 7;
		if (Reflect.defineProperty(arr, "length", {value: 0, writable: false})) throw 8;
		if (arr.length !== 2 || 2 in arr || 3 in arr || Object.getOwnPropertyDescriptor(arr, "length").writable) throw 9;
		try { arr.pop(); throw 10; }
		catch (error) { if (!(error instanceof TypeError) || arr[1] !== "unchangeable") throw error; }
		const fresh = [];
		Object.defineProperties(fresh, {"2": {value: 32, writable: true}});
		if (fresh.length !== 3 || Object.keys(fresh).length !== 0 ||
		    Object.getOwnPropertyDescriptor(fresh, "2").configurable) throw 11;
		Object.defineProperty(fresh, "length", {writable: false});
		if (Reflect.defineProperty(fresh, "3", {value: 99})) throw 12;
		throw arr[0] + fresh[2];
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("array index definition did not finish");
}

#[test]
fn array_accessors_participate_in_property_operations_and_live_iteration() {
	let source = r#"
		let stored = 10;
		let reads = 0;
		let reentrant;
		const items = [0, 22];
		function get() {
			if (this !== items) throw 1;
			reads++;
			if (reentrant) {
				try { reentrant.next(); throw 2; }
				catch (err) { if (!(err instanceof TypeError)) throw err; }
			}
			return stored;
		}
		function set(value) { if (this !== items) throw 3; stored = value; }
		Object.defineProperty(items, "0", {get, set, configurable: false});
		const descriptor = Object.getOwnPropertyDescriptors(items)["0"];
		if (reads !== 0 || descriptor.get !== get || descriptor.set !== set || "value" in descriptor) throw 4;
		if (!Reflect.defineProperty(items, "0", {get}) ||
		    Reflect.defineProperty(items, "0", {get() { return 0; }})) throw 5;
		items[0] = 20;
		if (items[0] !== 20 || Object.values(items)[0] !== 20 || Object.assign({}, items)[0] !== 20) throw 6;
		const iterator = items.entries();
		reentrant = iterator;
		const first = iterator.next().value;
		reentrant = undefined;
		if (first[0] !== 0 || first[1] !== 20 || iterator.next().value[1] !== 22 || !iterator.next().done) throw 7;
		const sink = [];
		Object.defineProperty(sink, "0", {set});
		if (sink[0] !== undefined || sink.length !== 1) throw 8;
		const failing = [0, 1];
		Object.defineProperty(failing, "0", {get() { throw 99; }});
		const stopped = failing.values();
		try { stopped.next(); throw 9; } catch (err) { if (err !== 99) throw err; }
		if (!stopped.next().done || reads !== 4) throw 10;
		const values = [...items];
		if (reads !== 5) throw 11;
		throw values[0] + values[1];
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(29);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("array accessor evaluation did not finish");
}

#[test]
fn array_indices_search_prototypes_and_keep_the_original_receiver() {
	let source = r#"
		let reads = 0;
		let writes = 0;
		Object.defineProperty(Array.prototype, "0", {value: 10, configurable: true});
		Object.defineProperty(Array.prototype, "2", {
			get() { reads++; return this.marker; },
			set(value) { writes++; this.marker = value; },
			configurable: true
		});
		const array = new Array(3);
		array.marker = 1;
		if (!(0 in array) || !Reflect.has(array, "2") || Object.hasOwn(array, "2")) throw 1;
		try { array[0] = 20; throw 2; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		array[2] = 31;
		if (array.marker !== 31 || writes !== 1 || Object.hasOwn(array, "2")) throw 3;
		const child = Object.create(array);
		child.marker = 32;
		if (child[2] !== 32 || child[0] !== 10 || array[2] !== 31) throw 4;
		child[2] = 1;
		if (child.marker !== 1 || array.marker !== 31 || writes !== 2 || reads !== 2) throw 5;
		const iterator = array.entries();
		if (iterator.next().value[1] !== 10 || iterator.next().value[1] !== undefined ||
		    iterator.next().value[1] !== 31 || !iterator.next().done) throw 6;
		Object.defineProperty(Object.prototype, "11", {value: 32});
		if (array[11] !== 32 || !(11 in array) || Object.hasOwn(array, "11")) throw 7;
		Object.defineProperty(array, "0", {value: 11});
		if (array[0] !== 11 || child[0] !== 11 || Array.prototype[0] !== 10 || reads !== 3) throw 8;
		throw array[0] + array.marker;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1000 {
		let status = interpreter.step(29);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("inherited array access did not finish");
}

#[test]
fn pop_reads_the_element_then_deletes_and_sets_length_across_restores() {
	let source = r#"
		const pop = Array.prototype.pop;
		let order = "";
		const object = {
			get length() {
				order += "L";
				return {valueOf() { order += "C"; return "2.9"; }};
			},
			set length(value) {
				if (this !== object || value !== 1 || 1 in this) throw 1;
				order += "S";
			},
			get 1() { order += "G"; return 11; }
		};
		const first = pop.call(object);
		if (order !== "LCGS" || Object.hasOwn(object, "1")) throw 2;
		const large = {length: 4294967297, "4294967296": 9};
		const second = pop.call(large);
		if (large.length !== 4294967296 || "4294967296" in large) throw 3;

		const array = [5, 0];
		Object.defineProperty(array, "1", {
			configurable: true,
			get() { array[2] = 99; return 22; }
		});
		const third = array.pop();
		if (array.length !== 1 || 2 in array || array[0] !== 5) throw 4;
		Object.defineProperty(Array.prototype, "0", {value: 12, configurable: true});
		const inherited = new Array(1);
		if (inherited.pop() !== 12 || inherited.length !== 0) throw 5;
		delete Array.prototype[0];
		try { pop.call("abc"); throw 6; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { pop.call(null); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (pop.call(3) !== undefined) throw 8;
		throw first + second + third;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("array pop did not finish");
}

#[test]
fn apply_and_join_resume_array_like_getters_and_length_coercion() {
	let source = r#"
		let log = "";
		const receiver = {base: 1};
		const source = {
			get length() {
				log += "L";
				return {[Symbol.toPrimitive](hint) {
					if (hint !== "number") throw 1;
					log += "C";
					return "2.9";
				}};
			},
			get 0() { log += "A"; return 2; },
			get 1() { log += "B"; return 3; }
		};
		function sum(a, b) { return this.base + a + b; }
		if (Reflect.apply(sum, receiver, source) !== 6 || log !== "LCAB") throw 2;
		log = "";
		if (Array.prototype.join.call(source, "|") !== "2|3" || log !== "LCAB") throw 3;
		const list = [0, 99];
		let inherited = 0;
		Object.defineProperty(Array.prototype, "1", {
			configurable: true,
			get() { if (this !== list) throw 4; inherited++; return 21; }
		});
		Object.defineProperty(list, "0", {
			get() { if (this !== list) throw 5; list.length = 1; return 20; }
		});
		const result = sum.apply(receiver, list);
		if (inherited !== 1 || list.length !== 1) throw 6;
		delete Array.prototype[1];
		try { sum.apply(receiver, {length: 1, get 0() { throw 91; }}); throw 7; }
		catch (error) { if (error !== 91) throw error; }
		throw result;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("array-like reads did not finish");
}

#[test]
fn join_coerces_the_separator_after_length_and_each_element_after_get() {
	let source = r#"
		let log = "";
		const source = {
			get length() { log += "L"; return 2; },
			get 0() { log += "A"; return {toString() { log += "a"; return "one"; }}; },
			get 1() {
				log += "B";
				return {[Symbol.toPrimitive](hint) {
					if (hint !== "string") throw 1;
					log += "b";
					return "two";
				}};
			}
		};
		const separator = {[Symbol.toPrimitive](hint) {
			if (hint !== "string") throw 2;
			log += "S";
			return "|";
		}};
		const join = Array.prototype.join;
		if (join.call(source, separator) !== "one|two" || log !== "LSAaBb") throw 3;
		const wrapped = Object(Symbol("original"));
		Object.defineProperty(wrapped, Symbol.toPrimitive, {value() { return "wrapped"; }});
		if ([wrapped, null, undefined].join() !== "wrapped,,") throw 4;
		let lengths = 0;
		try { join.call({get length() { lengths++; return 0; }}, Symbol()); throw 5; }
		catch (error) { if (!(error instanceof TypeError) || lengths !== 1) throw error; }
		try { join.call({get length() { throw 42; }}, Symbol()); throw 6; }
		catch (error) { throw error; }
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("array join coercion did not finish");
}

#[test]
fn arrays_stringify_through_live_join_methods_and_release_recursive_guards() {
	let source = r#"
		if (String([1, [2, 3], null]) !== "1,2,3," || +[42] !== 42) throw 1;
		const actual = [0];
		let accesses = 0;
		Object.defineProperty(actual, "join", {configurable: true, get() {
			accesses++;
			return function () {
				if (this !== actual || arguments.length !== 0) throw 2;
				return 37;
			};
		}});
		if (actual.toString() !== 37 || accesses !== 1) throw 3;
		const method = Array.prototype.toString;
		if (method.call({join: null, [Symbol.toStringTag]: "Sample"}) !== "[object Sample]") throw 4;
		actual[0] = Symbol();
		delete actual.join;
		try { actual.join(); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		actual[0] = 4;
		actual[1] = actual;
		if (actual.join("|") !== "4|" || actual.join() !== "4,") throw 6;
		const nested = [actual, 2];
		if (nested.join(";") !== "4,;2") throw 7;
		const plain = [1, 2];
		const separator = {toString() {
			if (plain.join() !== "1,2") throw 8;
			return "-";
		}};
		if (plain.join(separator) !== "1-2") throw 9;
		throw 42;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("array stringification did not finish");
}

#[test]
fn generic_array_iterators_read_live_lengths_and_suspend_in_callbacks() {
	let source = r#"
		let reads = 0, lengths = 0, coercions = 0, bound = 2;
		let active;
		const proto = {get 0() { if (this !== source) throw 1; reads++; return 20; }};
		const source = Object.create(proto);
		source[1] = 22;
		Object.defineProperty(source, "length", {get() {
			lengths++;
			if (active) {
				try { active.next(); throw 2; }
				catch (error) { if (!(error instanceof TypeError)) throw error; }
			}
			return {valueOf() { coercions++; return bound; }};
		}});
		const keys = Array.prototype.keys.call(source);
		active = keys;
		if (keys.next().value !== 0 || reads !== 0) throw 3;
		active = undefined;
		bound = 1;
		if (!keys.next().done) throw 4;
		bound = 2;
		if (!keys.next().done || lengths !== 2 || coercions !== 2) throw 5;
		const entries = Array.prototype.entries.call(source);
		const first = entries.next().value;
		const second = entries.next().value;
		if (first[0] !== 0 || first[1] !== 20 || second[0] !== 1 || second[1] !== 22 ||
		    !entries.next().done || reads !== 1 || lengths !== 5) throw 6;
		const text = Array.prototype.values.call("\uD83D\uDE00");
		if (text.next().value !== "\uD83D" || text.next().value !== "\uDE00" || !text.next().done) throw 7;
		const failing = Array.prototype.keys.call({get length() { throw 90; }});
		try { failing.next(); throw 8; }
		catch (error) { if (error !== 90) throw error; }
		if (!failing.next().done) throw 9;
		throw first[1] + second[1];
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..1200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("array-like iteration did not finish");
}

fn run(interpreter: &mut Interpreter<'_>) -> StepStatus {
	for _ in 0..20_000 {
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			outcome => return outcome,
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn join_reads_array_like_values_and_formats_separators() {
	let source = r#"
		const join = Function.prototype.call.bind(Array.prototype.join);
		if ([null, , undefined, 4].join() !== ',,,4') throw 1;
		if ([0, -0, NaN, Infinity, true].join('|') !== '0|0|NaN|Infinity|true') throw 2;
		if (join({ __proto__: null, length: '3', 0: 'a', 2: 'b' }, '--') !== 'a----b') throw 3;
		const base = { 1: 2 };
		const input = Object.create(base);
		input[0] = 40;
		input.length = 2;
		if (join(input, new String(' / ')) !== '40 / 2') throw 4;
		if (join('xyz', null) !== 'xnullynullz') throw 5;
		if (join(new Uint8Array(3), '') !== '000' || [].join('x') !== '') throw 6;
		if (join({ length: -1, 0: 99 }) !== '' || !Object.hasOwn(Array.prototype, 'join')) throw 7;
		if (Array.prototype.join.name !== 'join' || Array.prototype.join.length !== 1) throw 8;
		try { join(null); throw 9; } catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	let mut memory = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		run(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn join_resumes_copying_long_elements_and_utf16_separators() {
	let word = "ab".repeat(350);
	let source = format!(
		r#"const value = ['{word}', , 'xy'].join('\uD83D\uDE00');
		if (value.length === {length} && value[{first}] === '\uD83D' && value[{second}] === '\uDE00'
		&& value[{last}] === 'y') throw 42;"#,
		length = word.len() + 6,
		first = word.len(),
		second = word.len() + 3,
		last = word.len() + 5
	);
	let mut memory = vec![0; 96 * 1024];
	let mut destination = vec![0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(&source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..200 {
		let status = interpreter.step(31);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("array join did not finish");
}

#[test]
fn shared_array_prototype_exposes_methods_and_inherited_properties() {
	let mut memory = [0; 96 * 1024];
	let mut destination = [0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module("
		const proto = Array.prototype;
		const list = [];
		const push = proto.push;
		if (!Array.isArray(proto) || proto instanceof Array || !(list instanceof Array)
			|| Object.getPrototypeOf(list) !== proto || Object.getPrototypeOf(proto) !== Object.prototype
			|| proto.constructor !== Array || proto.length !== 0
			|| Object.hasOwn(list, 'push') || !('push' in list)) throw 0;
		const descriptor = Object.getOwnPropertyDescriptor(proto, 'push');
		if (descriptor.value !== push || descriptor.enumerable || !descriptor.writable || !descriptor.configurable)
			throw 1;
		proto.answer = function () { return this[0]; };
		const child = Object.create(proto);
		if (!(child instanceof Array) || Array.isArray(child) || Object.getPrototypeOf(child) !== proto) throw 2;
		if (push.call(list, 42) !== 1 || list.answer() !== 42) throw 3;
		try { push(1); } catch (error) {
			if (error instanceof TypeError) throw list.pop();
		}
	").unwrap();
	assert_eq!(
		run(&mut interpreter),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
	while interpreter.collect_step() != emplace_js::Collection::Complete {}
	let mut snapshot = vec![0; interpreter.snapshot_size()];
	interpreter.capture(&mut snapshot).unwrap();
	let mut restored =
		Interpreter::restore(&mut destination, &snapshot).unwrap();
	restored
		.start_module(
			"if (Object.getPrototypeOf([]) === Array.prototype) throw [42].answer();",
		)
		.unwrap();
	assert_eq!(
		run(&mut restored),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn spread_copies_arrays_in_evaluation_order_and_materializes_holes() {
	for source in [
		"const source = [20,,22]; const result = [0, ...source, source[0] = 900]; if (result.length === 5 && result[2] === undefined) throw result[1] + result[3];",
		"function f(a, b, c, d) { if (b === undefined && d === 900) return a + c; } const values = [20,,22]; throw f(...values, values[0] = 900);",
		"const f = (...values) => values[0] + values[1] + values[2] + values[3]; throw f(...[], 8, ...[10, 12], ...[12]);",
		"function F(a, b) { this.n = a + b; } throw (new F(...[20, 22])).n;",
		"const values = [...'a🎮b']; if (values.length === 3 && values[1] === '🎮' && values[1].length === 2) throw 42;",
		"function f(a, b, c) { if (a === '\\uD800' && b === 'x' && c === '\\uDC00') return 42; } throw f(...'\\uD800x\\uDC00');",
		"try { const value = [...42]; } catch (err) { if (err instanceof TypeError) throw 42; }",
		"try { Math.max(...null); } catch (err) { if (err instanceof TypeError) throw 42; }",
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0))),
			"{source}"
		);
	}
}

#[test]
fn spread_array_copy_and_argument_gather_survive_restoration() {
	let mut bytes = [0; 64 * 1024];
	let mut destination = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module("function total(a, b, c, d, symbol, f) { return a + b + c + d + symbol.length + f; } const parts = [0, ...[10, 10, 10]]; throw total(...parts, ...'🎮', 10);").unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..1000 {
		let status = interpreter.step(1);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		let mut restored = Interpreter::restore(&mut destination, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
		assert_eq!(run(&mut restored), expected);
	}
	panic!("spread operation did not finish");
}

#[test]
fn arrays_keep_holes_and_sparse_indices_separate_from_length() {
	for (source, expected) in [
		(
			"const a = [1,,3,]; if (a.length === 3 && a[1] === undefined) throw a[2];",
			Value::Number(3.0),
		),
		(
			"const a = new Array(20); a[10] = 41; a[3] = 1; a[5] = a[3] + a[10]; if (Array.isArray(a) && a.length === 20) throw a[5];",
			Value::Number(42.0),
		),
		(
			"const a = Array(1, 2); a.push(3, 4); const last = a.pop(); a.length = 1; if (a.length === 1 && a[1] === undefined) throw last;",
			Value::Number(4.0),
		),
		(
			"const a = []; a.push = function (x) { return x + 1; }; throw a.push(41);",
			Value::Number(42.0),
		),
		(
			"const f = function (x) { return x; }; f.value = 42; throw f.value;",
			Value::Number(42.0),
		),
	] {
		let mut memory = [0; 64 * 1024];
		let mut interpreter = Interpreter::new(&mut memory).unwrap();
		interpreter.start_module(source).unwrap();
		assert_eq!(
			run(&mut interpreter),
			StepStatus::Failed(ScriptError::Thrown(expected)),
			"{source}"
		);
	}
}

#[test]
fn array_append_and_shrink_resume_at_snapshot_boundaries() {
	let source = "const a = [1,,3,]; a[40] = 40; a.push(41, 42); const n = a.pop(); a.length = 2; if (a[41] === undefined && a[0] === 1) throw n;";
	let mut bytes = [0; 64 * 1024];
	let mut second_bytes = [0; 64 * 1024];
	let mut interpreter = Interpreter::new(&mut bytes).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..3000 {
		if boundary % 19 == 0 {
			let mut image = vec![0; interpreter.snapshot_size()];
			interpreter.capture(&mut image).unwrap();
			let mut restored = Interpreter::restore(&mut second_bytes, &image)
				.unwrap_or_else(|error| {
					panic!("restore at work step {boundary}: {error:?}")
				});
			assert_eq!(run(&mut restored), expected, "work step {boundary}");
		}
		match interpreter.step(1) {
			StepStatus::BudgetExhausted => {}
			outcome => {
				assert_eq!(outcome, expected);
				return;
			}
		}
	}
	panic!("evaluation did not finish");
}

#[test]
fn array_slice_captures_length_and_defines_properties_on_species_results() {
	let source = r#"
		const slice = Array.prototype.slice;
		let effects = '';
		const inherited = {get '2'() { effects += 'g'; return this.value; }};
		const like = Object.create(inherited);
		like.value = 40;
		like[3] = 2;
		Object.defineProperty(like, 'length', {
			configurable: true,
			get() { effects += 'l'; return {valueOf() { effects += 'n'; return 5; }}; }
		});
		const start = {valueOf() {
			Object.defineProperty(like, 'length', {value: 0});
			effects += 's';
			return -4;
		}};
		const end = {valueOf() { effects += 'e'; return Infinity; }};
		const copied = slice.call(like, start, end);
		if (effects !== 'lnseg' || copied.length !== 4 || copied[1] !== 40 || copied[2] !== 2 ||
		    Object.hasOwn(copied, 0) || Object.hasOwn(copied, 3)) throw 1;
		const wide = slice.call({length: Infinity, 9007199254740990: 42}, -1);
		if (wide.length !== 1 || wide[0] !== 42 || slice.call('a😀', 1, 2)[0] !== '\ud83d') throw 2;

		const array = [0, , 22, 24];
		let finalLength;
		const target = Object.create({
			set 0(value) { throw 3; },
			set length(value) { effects += 'w'; finalLength = value; }
		});
		function Result(count) {
			if (count !== 3) throw 4;
			effects += 'C';
			return target;
		}
		Object.defineProperty(array, 'constructor', {configurable: true, get() {
			effects += 'c';
			return {get [Symbol.species]() { effects += 'p'; return Result; }};
		}});
		Object.defineProperty(array, 1, {get() {
			effects += 'a';
			delete array[3];
			return 20;
		}});
		const result = array.slice(
			{valueOf() { effects += 'S'; return 1.8; }},
			{valueOf() { effects += 'E'; return 4; }}
		);
		if (effects !== 'lnsegSEcpCaw' || result !== target || finalLength !== 3 ||
		    result[0] !== 20 || result[1] !== 22 || Object.hasOwn(result, 2) ||
		    Object.hasOwn(result, 'length')) throw 5;
		const desc = Object.getOwnPropertyDescriptor(result, '0');
		if (!desc.writable || !desc.enumerable || !desc.configurable || slice.length !== 2) throw 6;
		Object.defineProperty(array, 'constructor', {value: {[Symbol.species]: null}});
		if (!Array.isArray(array.slice(3, 1)) || array.slice(3, 1).length !== 0) throw 7;
		try { slice.call({length: 4294967296}); throw 8; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		throw result[0] + result[1];
	"#;
	check_traversal_snapshots(source, "array slice");
}

#[test]
fn array_from_builds_iterables_with_ordered_callbacks_and_iterator_close() {
	let source = r#"
		let trace = '';
		const context = {};
		const output = Object.create({set 0(v) { throw 1; },
			set length(v) { trace += 'length' + v + ';'; }});
		function Custom() {
			if (arguments.length !== 0) throw 2;
			trace += 'construct;';
			return output;
		}
		let index = 0;
		const iterable = { get [Symbol.iterator]() {
			trace += 'method;';
			return function () {
				if (this !== iterable) throw 3;
				trace += 'iterator;';
				return { next() { trace += 'next;'; return { value: index++, done: index > 2 }; },
					return() { trace += 'close;'; return {}; } };
			};
		} };
		const result = Array.from.call(Custom, iterable, function (value, i) {
			if (this !== context || arguments.length !== 2 || value !== i) throw 4;
			trace += 'map' + i + ';';
			return value + 20;
		}, context);
		if (result !== output || result[0] !== 20 || result[1] !== 21 ||
		    trace !== 'method;construct;iterator;next;map0;next;map1;next;length2;') throw 5;
		if (Array.from('a💩b').join(',') !== 'a,💩,b' ||
		    Array.from.call(null, new Set([2, 5])).join(',') !== '2,5') throw 6;
		const sentinel = {};
		index = 0;
		try { Array.from(iterable, () => { throw sentinel; }); throw 7; }
		catch (error) { if (error !== sentinel || !trace.endsWith('iterator;next;close;')) throw error; }
		function Locked() { return Object.defineProperty({}, '0', {value: 0}); }
		index = 0;
		try { Array.from.call(Locked, iterable); throw 8; }
		catch (error) { if (!(error instanceof TypeError) || !trace.endsWith('iterator;next;close;')) throw error; }
		const prior = trace;
		try { Array.from(iterable, null); throw 9; }
		catch (error) { if (!(error instanceof TypeError) || trace !== prior) throw error; }
		throw result[1] * 2;
	"#;
	check_traversal_snapshots(source, "iterable Array.from");
}

#[test]
fn array_from_and_of_resume_custom_construction_for_indexed_inputs() {
	let source = r#"
		let trace = '';
		const input = { [Symbol.iterator]: null,
			get length() { trace += 'length;'; return { valueOf() { trace += 'convert;'; return 2.7; } }; },
			get 0() { trace += 'get;'; return 40; }
		};
		function Result(length) {
			if (arguments.length !== 1 || length !== 2) throw 1;
			trace += 'construct;';
		}
		const result = Array.from.call(Result, input, function (value, i) {
			if (this !== undefined) throw 2;
			trace += i + ';';
			return value === undefined ? 2 : value;
		});
		if (!(result instanceof Result) || result.length !== 2 ||
		    trace !== 'length;convert;construct;get;0;1;' || result[0] !== 40 || result[1] !== 2) throw 3;
		const other = Array.of.call(Result, 40, 2);
		if (!(other instanceof Result) || other.length !== 2 || other[0] !== 40 || other[1] !== 2 ||
		    trace !== 'length;convert;construct;get;0;1;construct;') throw 4;
		const dense = Array.from({ length: 2, 1: 1 });
		if (!Object.hasOwn(dense, 0) || dense[0] !== undefined || dense[1] !== 1 ||
		    Array.from(19).length !== 0 || Array.of().length !== 0 ||
		    !Array.isArray(Array.of.call(undefined, 42))) throw 5;
		try { Array.from({length: 4294967296}); throw 6; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		throw other[0] + other[1];
	"#;
	check_traversal_snapshots(source, "array-like Array.from and Array.of");
}

#[test]
fn derived_arrays_and_mutated_prototypes_preserve_indexed_and_named_state() {
	let source = r#"
		class Custom extends Array {
			constructor(...items) { super(...items); this.extra = 2; }
			get total() { return this[0] + this.extra; }
		}
		class Derived extends Custom {}
		const values = new Derived(40, 9);
		if (!Array.isArray(values) || !(values instanceof Custom) || !(values instanceof Array) ||
		    values.total !== 42 || values.length !== 2 || values[1] !== 9 ||
		    Object.getPrototypeOf(values) !== Derived.prototype) throw 1;
		const source = {length: 2, 0: 40, 1: 2};
		const from = Array.from.call(Custom, source);
		const of = Array.of.call(Custom, 40, 2);
		if (!(from instanceof Custom) || !(of instanceof Custom) ||
		    from[0] !== 40 || of[1] !== 2 || from.length !== 2 || of.length !== 2) throw 2;
		const array = new Array(2);
		array.label = 'own';
		const parent = { get 1() { return this.label + '!'; } };
		if (Object.setPrototypeOf(array, parent) !== array || Object.getPrototypeOf(array) !== parent ||
		    array.label !== 'own' || array[1] !== 'own!' || array.length !== 2) throw 3;
		Object.setPrototypeOf(array, null);
		if (Object.getPrototypeOf(array) !== null || array[1] !== undefined ||
		    array.label !== 'own' || Reflect.setPrototypeOf(array, array) !== false) throw 4;
		throw values.total;
	"#;
	check_traversal_snapshots(source, "array prototypes");
}

#[test]
fn array_fill_and_copy_within_resume_ordered_mutations_and_overlap() {
	let source = r#"
		const sparse = [4, , 8, 9];
		if (sparse.copyWithin(1, 0, 3) !== sparse || sparse[0] !== 4 ||
		    sparse[1] !== 4 || Object.hasOwn(sparse, 2) || sparse[3] !== 8) throw 1;
		const locked = [, 4];
		Object.defineProperty(locked, 1, {configurable: false});
		try { locked.copyWithin(1, 0, 1); throw 2; }
		catch (error) { if (!(error instanceof TypeError) || locked[1] !== 4) throw error; }
		let trace = '';
		const input = Object.create({get 0() { trace += 'read;'; return 42; }});
		Object.defineProperty(input, 'length', {get() {
			trace += 'length;'; return { valueOf() { trace += 'number;'; return 4; } };
		}});
		Object.defineProperty(input, 2, {set(value) { trace += 'write' + value + ';'; }});
		const to = {valueOf() { trace += 'target;'; return -2.5; }};
		const from = {valueOf() { trace += 'start;'; return 0; }};
		const end = {valueOf() { trace += 'end;'; return 1; }};
		if (Array.prototype.copyWithin.call(input, to, from, end) !== input ||
		    trace !== 'length;number;target;start;end;read;write42;') throw 3;
		const value = {valueOf() { throw 4; }};
		const fill = {get length() { trace += 'size;'; return 3; },
			set 1(v) { if (v !== value) throw 5; trace += 'set;'; }};
		if (Array.prototype.fill.call(fill, value, -2) !== fill || fill[2] !== value ||
		    Object.hasOwn(fill, 0) || !trace.endsWith('size;set;')) throw 6;
		if ([1, 2, 3].fill(42, -Infinity, 1).join(',') !== '42,2,3') throw 7;
		const huge = { length: 9007199254740991, 0: 42 };
		Array.prototype.copyWithin.call(huge, -1, 0, 1);
		if (huge[9007199254740990] !== 42) throw 8;
		try { Array.prototype.fill.call('a', 'b'); throw 9; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	check_traversal_snapshots(source, "Array.fill and copyWithin");
}

#[test]
fn array_is_array_follows_proxy_targets_and_rejects_revoked_proxies() {
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter
		.start_module(
			r#"
		const array = [1];
		let chain = array;
		for (let index = 0; index < 48; index++) {
			chain = new Proxy(chain, {});
		}
		const objectChain = new Proxy(new Proxy({}, {}), {});
		const revokedArray = Proxy.revocable(array, {});
		const revokedObject = Proxy.revocable({}, {});
		revokedArray.revoke();
		revokedObject.revoke();
		const revokedOuter = Proxy.revocable(chain, {});
		revokedOuter.revoke();
		const revived = Proxy.revocable(array, {});
		const outer = new Proxy(revived.proxy, {});
		revived.revoke();
		const throwsTypeError = (callback) => {
			try {
				callback();
				throw 1;
			} catch (error) {
				if (!(error instanceof TypeError)) throw error;
			}
		};
		if (Array.isArray() !== false ||
		    Array.isArray(array) !== true ||
		    Array.isArray(Array.prototype) !== true ||
		    Array.isArray(new Proxy(array, {})) !== true ||
		    Array.isArray(chain) !== true ||
		    Array.isArray(objectChain) !== false ||
		    Array.isArray(new Proxy(function () {}, {})) !== false ||
		    Array.isArray(new Proxy(new Uint8Array(1), {})) !== false) throw 2;
		throwsTypeError(() => Array.isArray(revokedArray.proxy));
		throwsTypeError(() => Array.isArray(revokedObject.proxy));
		throwsTypeError(() => Array.isArray(revokedOuter.proxy));
		throwsTypeError(() => Array.isArray(outer));
		const descriptor = Object.getOwnPropertyDescriptor(Array, "isArray");
		if (Array.isArray.name !== "isArray" ||
		    Array.isArray.length !== 1 ||
		    !descriptor.writable || descriptor.enumerable ||
		    !descriptor.configurable) throw 3;
		throw 42;
	"#,
		)
		.unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for _ in 0..4000 {
		let status = interpreter.step(97);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected);
			return;
		}
	}
	panic!("Array.isArray proxy test did not finish");
}

#[test]
fn array_is_array_nested_proxy_walk_survives_tiny_budget_snapshots() {
	let source = r#"
		const array = [];
		let chain = array;
		for (let index = 0; index < 24; index++) {
			chain = new Proxy(chain, {});
		}
		const object = {};
		const objectChain = new Proxy(new Proxy(object, {}), {});
		const revoked = Proxy.revocable(array, {});
		const nestedRevoked = Proxy.revocable(array, {});
		const outer = new Proxy(nestedRevoked.proxy, {});
		revoked.revoke();
		nestedRevoked.revoke();
		if (Array.isArray(chain) !== true ||
		    Array.isArray(objectChain) !== false ||
		    Array.isArray(new Proxy(array, {})) !== true) throw 1;
		try { Array.isArray(revoked.proxy); throw 2; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { Array.isArray(outer); throw 3; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut destination = vec![0; memory.len()];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..12_000 {
		let status = interpreter.step(1);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("tiny-budget Array.isArray snapshot test did not finish");
}

#[test]
fn generic_push_coerces_length_and_runs_accessors_against_non_arrays() {
	let source = r#"
		const push = Array.prototype.push;
		const trace = [];
		const receiver = {
			get length() { trace.push('getLength'); return { valueOf() { trace.push('coerce'); return 1.9; } }; },
			set length(value) { trace.push('setLength:' + value); this._length = value; },
			set 1(value) { trace.push('set1:' + value); this.one = value; },
			set 2(value) { trace.push('set2:' + value); this.two = value; },
		};
		if (push.call(receiver, 'a', 'b') !== 3 ||
		    trace.join(',') !== 'getLength,coerce,set1:a,set2:b,setLength:3' ||
		    receiver.one !== 'a' || receiver.two !== 'b' || receiver._length !== 3) throw 1;
		trace.length = 0;
		const proto = { set 0(value) { trace.push('inherited:' + value); } };
		const child = Object.create(proto);
		child.length = { valueOf() { trace.push('valueOf'); return -0.7; } };
		if (push.call(child, 40) !== 1 || trace.join(',') !== 'valueOf,inherited:40' ||
		    child.length !== 1 || Object.hasOwn(child, 0)) throw 2;
		const dynamic = { length: 0, calls: 0,
			set 0(value) { this.calls++; this.length = 99; },
		};
		if (push.call(dynamic, 42) !== 1 || dynamic.calls !== 1 || dynamic.length !== 1) throw 3;
		const clamped = {};
		for (const length of [2 ** 53 - 1, 2 ** 53, 2 ** 53 + 2, Infinity]) {
			clamped.length = length;
			if (push.call(clamped) !== 2 ** 53 - 1 || clamped.length !== 2 ** 53 - 1) throw 4;
		}
		const fixed = { length: 1 };
		Object.defineProperty(fixed, 2, { value: 33, writable: false, configurable: true });
		try { push.call(fixed, 'a', 'b'); throw 5; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (fixed[1] !== 'a' || fixed[2] !== 33 || fixed.length !== 1) throw 6;
		const near = { length: 2 ** 53 - 2 };
		try { push.call(near, 1, 2); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (Object.hasOwn(near, 9007199254740990) || Object.hasOwn(near, 9007199254740991)) throw 8;
		if (push.call(true) !== 0 || push.call(false) !== 0 || push.call(42, 'x') !== 1) throw 9;
		try { push.call('abc'); throw 10; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { push.call(Object.freeze({ length: 0 })); throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { push.call({ get length() { throw 12; } }, 1); throw 13; }
		catch (error) { if (error !== 12) throw error; }
		try { push.call(null); throw 14; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const model = {};
		const expected = {};
		for (let length = 0; length < 4; length++) {
			for (let count = 0; count < 3; count++) {
				const key = length + ':' + count;
				model.length = length;
				expected.length = length;
				const args = [];
				for (let index = 0; index < count; index++) {
					const value = key + index;
					args.push(value);
					expected[length + index] = value;
				}
				expected.length = length + count;
				if (push.apply(model, args) !== expected.length ||
				    model.length !== expected.length) throw 15;
				for (const name of Object.keys(expected)) {
					if (model[name] !== expected[name]) throw 16;
				}
			}
		}
		throw 42;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		interpreter.step(2_000_000),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn generic_push_snapshots_at_every_work_step_without_replaying_effects() {
	let source = r#"
		const trace = [];
		const target = {
			get length() { trace.push('get'); return { valueOf() { trace.push('coerce'); return 0; } }; },
			set 0(value) { trace.push('set0:' + value); },
			set 1(value) { trace.push('set1:' + value); },
			set length(value) { trace.push('length:' + value); },
		};
		if (Array.prototype.push.call(target, 'a', 'b') !== 2) throw 1;
		if (trace.join(',') !== 'get,coerce,set0:a,set1:b,length:2') throw 2;
		const limit = { length: 2 ** 53 - 1, get 9007199254740991() { trace.push('getHigh'); throw 3; } };
		try { Array.prototype.push.call(limit, null); throw 4; }
		catch (error) { if (!(error instanceof TypeError) || trace.includes('getHigh')) throw error; }
		throw 42;
	"#;
	let mut memory = vec![0; 128 * 1024];
	let mut destination = vec![0; 128 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..20000 {
		let status = interpreter.step(1);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected, "boundary {boundary}");
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("generic push did not finish");
}

#[test]
fn native_push_handles_frozen_readonly_nonextensible_and_inherited_cases() {
	let source = r#"
		const plain = [1, 2];
		if (plain.push(3, 4) !== 4 || plain[2] !== 3 || plain[3] !== 4) throw 1;

		const high = [];
		high.length = 4294967295;
		if (high.push() !== 4294967295 || high.length !== 4294967295) throw 2;
		try { high.push("x"); throw 3; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		if (high.length !== 4294967295 || high[4294967295] !== "x" ||
		    !Object.hasOwn(high, "4294967295")) throw 4;

		const near = [];
		near.length = 4294967294;
		try { near.push("x", "y"); throw 5; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		if (near.length !== 4294967295 || near[4294967294] !== "x" ||
		    near[4294967295] !== "y") throw 6;

		const frozen = Object.freeze([1, 2]);
		try { frozen.push(3); throw 7; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (frozen.length !== 2 || Object.hasOwn(frozen, 2)) throw 8;
		const frozenEmpty = Object.freeze([]);
		try { frozenEmpty.push(); throw 9; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (frozenEmpty.length !== 0 || Object.hasOwn(frozenEmpty, 0)) throw 10;

		const readonly = [1, 2];
		Object.defineProperty(readonly, "length", { writable: false });
		try { readonly.push(3); throw 11; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (readonly.length !== 2 || Object.hasOwn(readonly, 2)) throw 12;
		try { readonly.push(); throw 13; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }

		const sealed = Object.preventExtensions([1, 2]);
		try { sealed.push(3); throw 14; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (sealed.push() !== 2 || sealed.length !== 2 ||
		    Object.hasOwn(sealed, 2)) throw 15;

		let objectCalls = 0;
		Object.defineProperty(Object.prototype, "0", {
			set(value) { objectCalls += value; }, configurable: true,
		});
		const fromObject = [];
		if (fromObject.push(7) !== 1 || objectCalls !== 7 ||
		    fromObject.length !== 1 || Object.hasOwn(fromObject, 0)) {
			delete Object.prototype[0];
			throw 16;
		}
		delete Object.prototype[0];

		let setterCalls = 0;
		const frozenSetter = [];
		Object.defineProperty(Array.prototype, "0", {
			set() { setterCalls++; Object.freeze(frozenSetter); },
			configurable: true,
		});
		try { frozenSetter.push(1); throw 17; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		delete Array.prototype[0];
		if (setterCalls !== 1 || frozenSetter.length !== 0 ||
		    Object.hasOwn(frozenSetter, 0)) throw 18;

		let readonlyCalls = 0;
		const readonlySetter = [];
		Object.defineProperty(Array.prototype, "0", {
			set() {
				readonlyCalls++;
				Object.defineProperty(readonlySetter, "length", { writable: false });
			},
			configurable: true,
		});
		try { readonlySetter.push(1); throw 19; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		delete Array.prototype[0];
		if (readonlyCalls !== 1 || readonlySetter.length !== 0 ||
		    Object.hasOwn(readonlySetter, 0)) throw 20;

		let partialCalls = 0;
		const partial = [];
		Object.defineProperty(Array.prototype, "1", {
			set() { partialCalls++; Object.freeze(partial); },
			configurable: true,
		});
		try { partial.push("a", "b"); throw 21; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		delete Array.prototype[1];
		if (partialCalls !== 1 || partial.length !== 1 || partial[0] !== "a" ||
		    Object.hasOwn(partial, 1)) throw 22;

		Object.defineProperty(Array.prototype, "0", {
			value: 9, writable: false, configurable: true,
		});
		const blocked = [];
		try { blocked.push(1); throw 23; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		if (blocked.length !== 0 || Object.hasOwn(blocked, 0)) throw 24;
		delete Array.prototype[0];

		Object.defineProperty(Array.prototype, "0", {
			value: 9, writable: true, configurable: true,
		});
		const shadow = [];
		if (shadow.push(2) !== 1 || shadow[0] !== 2 ||
		    Array.prototype[0] !== 9 || !Object.hasOwn(shadow, 0)) {
			delete Array.prototype[0];
			throw 25;
		}
		delete Array.prototype[0];
		throw 42;
	"#;
	let mut memory = vec![0; 256 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		interpreter.step(2_000_000),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn native_push_edges_snapshot_at_tiny_budgets() {
	let source = r#"
		let inheritedValue = 0;
		const plain = [1, 2];
		if (plain.push(3, 4) !== 4) throw 1;
		const frozen = Object.freeze([1, 2]);
		try { frozen.push(3); throw 2; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const readonly = [];
		Object.defineProperty(readonly, "length", { writable: false });
		try { readonly.push(); throw 3; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const sealed = [1];
		Object.preventExtensions(sealed);
		try { sealed.push(2); throw 4; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const near = [];
		near.length = 4294967294;
		try { near.push("x", "y"); throw 5; }
		catch (error) { if (!(error instanceof RangeError)) throw error; }
		if (near[4294967294] !== "x" || near[4294967295] !== "y" ||
		    near.length !== 4294967295) throw 6;
		Object.defineProperty(Object.prototype, "0", {
			set(value) { inheritedValue = value; }, configurable: true,
		});
		const inherited = [];
		if (inherited.push(7) !== 1 || inheritedValue !== 7 ||
		    inherited.length !== 1 || Object.hasOwn(inherited, 0)) {
			delete Object.prototype[0];
			throw 7;
		}
		delete Object.prototype[0];
		let calls = 0;
		const setterFrozen = [];
		Object.defineProperty(Array.prototype, "0", {
			set() { calls++; Object.freeze(setterFrozen); },
			configurable: true,
		});
		try { setterFrozen.push(9); throw 8; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		delete Array.prototype[0];
		if (calls !== 1 || setterFrozen.length !== 0 ||
		    Object.hasOwn(setterFrozen, 0)) throw 9;
		throw 42;
	"#;
	let mut memory = vec![0; 192 * 1024];
	let mut destination = vec![0; 192 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..50000 {
		let status = interpreter.step(1);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected, "boundary {boundary}");
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("native push edges did not finish");
}

#[test]
fn array_to_localestring_invokes_element_methods_generically() {
	let source = r#"
		const method = Array.prototype.toLocaleString;
		if (method.name !== 'toLocaleString' || method.length !== 0 ||
		    !Object.hasOwn(Array.prototype, 'toLocaleString')) throw 1;
		if ([1, 2, 3].toLocaleString() !== '1,2,3' ||
		    [null, , undefined, 4].toLocaleString() !== ',,,4' ||
		    [].toLocaleString() !== '') throw 2;
		const descriptor = Object.getOwnPropertyDescriptor(Array.prototype, 'toLocaleString');
		if (!descriptor.writable || descriptor.enumerable || !descriptor.configurable) throw 3;
		const spy = { toLocaleString(...args) { if (args.length !== 0) throw 4; return 'ok'; } };
		if ([spy].toLocaleString('ar', {}) !== 'ok') throw 5;
		let touched = '';
		if (method.call([1, 2], { valueOf() { touched += 'S'; return '|'; } },
		    { toString() { touched += 'X'; return ''; } }) !== '1,2' || touched !== '') throw 6;
		let inherited = 0;
		Array.prototype[1] = { toLocaleString() { inherited++; return 'I'; } };
		const sparse = [,];
		sparse.length = 2;
		if (sparse.toLocaleString() !== ',I' || inherited !== 1) throw 7;
		delete Array.prototype[1];
		let log = '';
		const generic = {
			get length() { log += 'L'; return 2; },
			get 0() {
				log += '0';
				return { toLocaleString() {
					log += 'a';
					return { toString() { log += 'A'; return 'x'; } };
				} };
			},
			get 1() { log += '1'; return null; },
		};
		if (method.call(generic) !== 'x,' || log !== 'L0aA1') throw 8;
		let proxyLog = '';
		const proxy = new Proxy(['a', 'b'], {
			get(target, key, receiver) {
				proxyLog += String(key) + ';';
				return Reflect.get(target, key, receiver);
			},
		});
		if (method.call(proxy) !== 'a,b' || proxyLog !== 'length;0;1;') throw 9;
		Boolean.prototype.toString = function() { return typeof this; };
		if ([true, false].toLocaleString() !== 'boolean,boolean') throw 10;
		delete Boolean.prototype.toString;
		const oldLocale = Object.prototype.toLocaleString;
		if (typeof oldLocale !== 'function' || oldLocale.name !== 'toLocaleString' ||
		    oldLocale.length !== 0) throw 11;
		Object.defineProperty(Object.prototype, 'toLocaleString', {
			configurable: true,
			value: function() { return this === 's' ? 'S' : oldLocale.call(this); },
		});
		if (method.call(['s']) !== 'S') throw 12;
		Object.defineProperty(Object.prototype, 'toLocaleString', {
			configurable: true, value: oldLocale,
		});
		try { method.call({ length: 1, 0: { toLocaleString: 1 } }); throw 13; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		try { method.call(null); throw 14; }
		catch (error) { if (!(error instanceof TypeError)) throw error; }
		const error = {};
		try { method.call({ get length() { throw error; } }); throw 15; }
		catch (caught) { if (caught !== error) throw caught; }
		if (oldLocale.call({ toString() { return 42; } }) !== 42) throw 16;
		try { oldLocale.call(null); throw 17; }
		catch (caught) { if (!(caught instanceof TypeError)) throw caught; }
		try { oldLocale.call({ toString: 1 }); throw 18; }
		catch (caught) { if (!(caught instanceof TypeError)) throw caught; }
		const rab = new ArrayBuffer(16, { maxByteLength: 32 });
		const fixed = new Uint8Array(rab, 0, 4);
		fixed.set([1, 2, 3, 4]);
		if (method.call(fixed) !== '1,2,3,4') throw 19;
		rab.resize(2);
		if (method.call(fixed) !== '') throw 20;
		if (method.call(new Uint8Array(rab)) !== '1,2') throw 21;
		Array.prototype.toLocaleString = undefined;
		if ([1].toLocaleString !== undefined) throw 22;
		throw 42;
	"#;
	let mut memory = vec![0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	assert_eq!(
		interpreter.step(2_000_000),
		StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
	);
}

#[test]
fn array_to_localestring_resumes_method_lookup_and_calls_at_tiny_budgets() {
	let source = r#"
		let log = '';
		const receiver = {
			get length() { log += 'L'; return 2; },
			get 0() {
				log += '0';
				return { toLocaleString() {
					log += 'a';
					return { toString() { log += 'A'; return 'x'; } };
				} };
			},
			get 1() { log += '1'; return null; },
		};
		if (Array.prototype.toLocaleString.call(receiver) !== 'x,' ||
		    log !== 'L0aA1') throw 1;
		const proxy = new Proxy(['a'], {
			get(target, key, receiver) {
				log += String(key) + ';';
				return Reflect.get(target, key, receiver);
			},
		});
		if (Array.prototype.toLocaleString.call(proxy) !== 'a') throw 2;
		throw 42;
	"#;
	let mut memory = vec![0; 96 * 1024];
	let mut destination = vec![0; 96 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	let expected = StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)));
	for boundary in 0..4000 {
		let status = interpreter.step(1);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(status, expected, "boundary {boundary}");
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("Array.prototype.toLocaleString snapshots did not finish");
}

#[test]
fn inherited_array_indices_species_and_descriptors_resume_across_snapshots() {
	let source = r#"
		const parent = [1, 2];
		const child = Object.create(parent);
		if (child.length !== 2 || child[0] !== 1 || !("1" in child)) throw 1;
		if (child.reduce((a, b) => a + b) !== 3 ||
		    child.reduceRight((a, b) => a + b, 10) !== 13) throw 2;
		const mapped = child.map((value, index) => value + index);
		if (mapped.length !== 2 || mapped[0] !== 1 || mapped[1] !== 3 ||
		    !Object.hasOwn(mapped, 1)) throw 3;
		const filtered = child.filter((value) => value === 2);
		if (filtered.length !== 1 || filtered[0] !== 2) throw 4;
		if (Array.prototype.slice.call(child, 0).join(",") !== "1,2") throw 5;

		const species = Object.getOwnPropertyDescriptor(Array, Symbol.species);
		if (species === undefined || typeof species.get !== "function" ||
		    species.get.length !== 0 || species.get.name !== "get [Symbol.species]" ||
		    species.set !== undefined || species.enumerable || !species.configurable ||
		    species.get.call(17) !== 17 || Array[Symbol.species] !== Array) throw 6;
		for (const name of ["length", "name", "from", "of", "isArray"]) {
			const descriptor = Object.getOwnPropertyDescriptor(Array, name);
			if (descriptor === undefined || descriptor.enumerable) throw 7;
		}
		if (Array.name !== "Array" || Array.length !== 1 ||
		    typeof Array.from !== "function" || typeof Array.of !== "function" ||
		    typeof Array.isArray !== "function") throw 8;

		const unscopables = Array.prototype[Symbol.unscopables];
		if (Object.getPrototypeOf(unscopables) !== null ||
		    unscopables.copyWithin !== true || unscopables.entries !== true ||
		    unscopables.fill !== true || unscopables.find !== true ||
		    unscopables.findIndex !== true || unscopables.findLast !== true ||
		    unscopables.findLastIndex !== true || unscopables.flat !== true ||
		    unscopables.flatMap !== true || unscopables.includes !== true ||
		    unscopables.keys !== true || unscopables.values !== true ||
		    unscopables.toReversed !== true || unscopables.toSorted !== true ||
		    unscopables.toSpliced !== true || Object.hasOwn(unscopables, "with")) throw 9;
		const unscopablesDescriptor = Object.getOwnPropertyDescriptor(
			Array.prototype, Symbol.unscopables);
		if (unscopablesDescriptor.writable || unscopablesDescriptor.enumerable ||
		    !unscopablesDescriptor.configurable) throw 10;
		throw 42;
	"#;
	check_traversal_snapshots(source, "inherited array descriptors");
}

#[test]
fn proxy_array_species_traps_and_define_semantics_resume_across_snapshots() {
	let source = r#"
		const getLog = [];
		const hasLog = [];
		const handler = {
			get(target, key, receiver) {
				getLog.push(String(key));
				return Reflect.get(target, key, receiver);
			},
			has(target, key, receiver) {
				hasLog.push(String(key));
				return Reflect.has(target, key, receiver);
			},
		};
		const tier2 = new Proxy([4, 3], handler);
		const tier1 = new Proxy([2, [3, [4, 2], 2], 5, tier2, 6], handler);
		Array.prototype.flat.call(tier1, 3);
		if (getLog.join(",") !== "length,constructor,0,1,2,3,length,0,1,4") throw 1;
		if (hasLog.join(",") !== "0,1,2,3,0,1,4") throw 2;
		getLog.length = 0;
		hasLog.length = 0;
		Array.prototype.flatMap.call(tier1, (value) => value);
		if (getLog.join(",") !== "length,constructor,0,1,2,3,length,0,1,4") throw 3;
		if (hasLog.join(",") !== "0,1,2,3,0,1,4") throw 4;

		const target = [];
		const nestedProxy = new Proxy(new Proxy(target, {}), {});
		const Ctor = function() {};
		target.constructor = function() {};
		target.constructor[Symbol.species] = Ctor;
		for (const [method, args] of [
			[Array.prototype.map, [function() {}]],
			[Array.prototype.filter, [function() {}]],
			[Array.prototype.slice, []],
			[Array.prototype.concat, []],
		]) {
			const result = method.call(nestedProxy, ...args);
			if (Object.getPrototypeOf(result) !== Ctor.prototype) throw 5;
		}
		if ([].concat(new Proxy([], {})).length !== 0) throw 6;
		const spreadable = {};
		spreadable[Symbol.isConcatSpreadable] = true;
		spreadable.length = 0;
		if ([].concat(new Proxy(spreadable, {})).length !== 0) throw 7;
		const revoked = Proxy.revocable([], {
			get(target, key, receiver) {
				if (key === Symbol.isConcatSpreadable) revoked.revoke();
				return Reflect.get(target, key, receiver);
			},
		});
		let concatRevoked = false;
		try { [].concat(revoked.proxy); } catch (error) {
			concatRevoked = error instanceof TypeError;
		}
		if (!concatRevoked) throw 8;

		const marker = {};
		let defined = false;
		function DefiningConstructor() {
			return new Proxy({}, {
				defineProperty(target, key, descriptor) {
					if (key === "0" && descriptor.value === marker) defined = true;
					return Reflect.defineProperty(target, key, descriptor);
				},
			});
		}
		Array.of.call(DefiningConstructor, marker);
		if (!defined) throw 9;
		function ThrowingConstructor() {
			return new Proxy({}, {
				defineProperty() { throw marker; },
			});
		}
		let abrupt = false;
		try { Array.of.call(ThrowingConstructor, 1); } catch (error) {
			abrupt = error === marker;
		}
		if (!abrupt) throw 10;

		const log = [];
		const source = [0, 1];
		source.constructor = {
			[Symbol.species]: function(length) {
				return new Proxy(new Array(length), new Proxy({}, {
					get(target, key, receiver) {
						log.push(String(key));
						return Reflect.get(target, key, receiver);
					},
				}));
			},
		};
		const removed = source.splice(0);
		if (log.join(",") !==
		    "defineProperty,defineProperty,set,getOwnPropertyDescriptor,defineProperty") throw 11;
		if (removed.length !== 2 || removed[0] !== 0 || removed[1] !== 1) throw 12;

		const noJoin = [];
		noJoin.join = undefined;
		if (Array.prototype.toString.call(new Proxy(noJoin, {})) !== "[object Array]") throw 13;
		const toStringRevoked = Proxy.revocable([], {
			get(target, key, receiver) {
				toStringRevoked.revoke();
				return Reflect.get(target, key, receiver);
			},
		});
		let toStringThrew = false;
		try { Array.prototype.toString.call(toStringRevoked.proxy); } catch (error) {
			toStringThrew = error instanceof TypeError;
		}
		if (!toStringThrew) throw 14;
		if (Object.prototype.toString.call(new Proxy([], {})) !== "[object Array]") throw 15;
		const objectTagRevoked = Proxy.revocable([], {
			get(target, key, receiver) {
				objectTagRevoked.revoke();
				return Reflect.get(target, key, receiver);
			},
		});
		if (Object.prototype.toString.call(objectTagRevoked.proxy) !== "[object Array]") throw 16;
		const objectTagGone = Proxy.revocable([], {});
		objectTagGone.revoke();
		let objectTagThrew = false;
		try { Object.prototype.toString.call(objectTagGone.proxy); } catch (error) {
			objectTagThrew = error instanceof TypeError;
		}
		if (!objectTagThrew) throw 17;
		throw 42;
	"#;
	let mut memory = vec![0; 1024 * 1024];
	let mut destination = vec![0; 1024 * 1024];
	let mut interpreter = Interpreter::new(&mut memory).unwrap();
	interpreter.start_module(source).unwrap();
	for boundary in 0..4000 {
		let status = interpreter.step(53);
		if status != StepStatus::BudgetExhausted {
			assert_eq!(
				status,
				StepStatus::Failed(ScriptError::Thrown(Value::Number(42.0)))
			);
			return;
		}
		let mut snapshot = vec![0; interpreter.snapshot_size()];
		interpreter.capture(&mut snapshot).unwrap();
		core::mem::swap(&mut memory, &mut destination);
		interpreter = Interpreter::restore(&mut memory, &snapshot)
			.unwrap_or_else(|error| {
				panic!("restore at boundary {boundary}: {error:?}")
			});
	}
	panic!("proxy array species and traps did not finish");
}
