globalThis.self = globalThis;

const { default: cloneDeep } = await import('../node_modules/lodash-es/cloneDeep.js');
const source = { values: [1, 2] };
source.self = source;
const clone = cloneDeep(source);
console.log(clone !== source, clone.self === clone, clone.values !== source.values, clone.values[1]);
