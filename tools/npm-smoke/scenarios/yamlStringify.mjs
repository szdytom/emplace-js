import { stringify } from '../node_modules/yaml/browser/index.js';

function assert(condition, message) {
    if (!condition) {
        throw new Error(message);
    }
}

const data = {
    name: 'emplace',
    version: '1.2.0',
    flags: ['esm', true],
    nested: { count: 3, empty: null },
    quoted: 'yes: no',
};
const text = stringify(data);
assert(
    text === 'name: emplace\nversion: 1.2.0\nflags:\n  - esm\n  - true\nnested:\n  count: 3\n  empty: null\nquoted: "yes: no"\n',
    `unexpected block output: ${JSON.stringify(text)}`,
);
const indented = stringify({ outer: { inner: [1, 2] } }, { indent: 4 });
assert(indented === 'outer:\n    inner:\n        - 1\n        - 2\n', `unexpected indent output: ${JSON.stringify(indented)}`);
const seq = stringify([{ a: 1 }, { b: 'x y' }]);
assert(seq === '- a: 1\n- b: x y\n', `unexpected sequence output: ${JSON.stringify(seq)}`);
console.log(JSON.stringify({ text, indented, seq }));
