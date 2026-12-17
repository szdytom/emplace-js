globalThis.self = globalThis;

const { default: curry } = await import('../node_modules/lodash-es/curry.js');
const total = (a, b, c) => a + b + c;
console.log(total.length, curry(total)(1)(2)(3));
