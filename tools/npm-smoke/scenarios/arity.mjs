globalThis.self = globalThis;

const { default: curry } = await import('../node_modules/lodash-es/curry.js');
const f = (a, b, c = 10, ...xs) => a + b + c + xs.length;
console.log(f.length, curry(f)(1)(2));
