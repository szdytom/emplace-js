import { readFileSync, writeFileSync } from 'node:fs';
import assert from 'node:assert/strict';

const [binary, command, scenario, path] = process.argv.slice(2);
const { instance } = await WebAssembly.instantiate(readFileSync(binary));
const wasm = instance.exports;
if (command === 'capabilities') {
	wasm.verify_capabilities();
} else {
	assert.ok(scenario === 'return' || scenario === 'throw');
	const throws = Number(scenario === 'throw');
	const address = wasm.snapshot_data();
	const capacity = wasm.snapshot_capacity();
	const buffer = new Uint8Array(wasm.memory.buffer, address, capacity);
	if (command === 'capture') {
		const size = wasm.snapshot_capture(throws);
		assert.ok(size > 16 && size <= buffer.length);
		writeFileSync(path, buffer.subarray(0, size));
	} else {
		assert.equal(command, 'verify');
		const bytes = readFileSync(path);
		buffer.set(bytes);
		wasm.snapshot_verify(throws, bytes.length);
	}
}
