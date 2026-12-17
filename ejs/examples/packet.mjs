const bytes = new Uint8Array([0xca, 0xfe, 0, 3, 0, 42, 255, 246, 0, 7]);
const view = new DataView(bytes.buffer);
if (view.getUint16(0) !== 0xcafe) throw new Error("bad magic");
const count = view.getUint16(2);
const samples = Array.from({ length: count }, (_, i) => view.getInt16(4 + i * 2));
console.log(JSON.stringify(samples), samples.reduce((a, b) => a + b, 0));
