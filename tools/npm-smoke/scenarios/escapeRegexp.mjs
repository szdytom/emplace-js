import escapeStringRegexp from '../node_modules/escape-string-regexp/index.js';

function assert(condition, message) {
    if (!condition) {
        throw new Error(message);
    }
}

const samples = ['a.b', '[foo]+(bar)?', 'x-y', '^$|\\{}', 'line1\nline2'];
const escaped = samples.map(escapeStringRegexp);
assert(escaped[0] === 'a\\.b', `dot escape mismatch: ${escaped[0]}`);
assert(escaped[1] === '\\[foo\\]\\+\\(bar\\)\\?', `group escape mismatch: ${escaped[1]}`);
assert(escaped[2] === 'x\\x2dy', `hyphen escape mismatch: ${escaped[2]}`);
for (let i = 0; i < samples.length; i++) {
    const pattern = new RegExp(`^${escaped[i]}$`);
    assert(pattern.test(samples[i]), `escaped sample ${i} does not match itself`);
    assert(!pattern.test(`${samples[i]}!`), `escaped sample ${i} matched an extension`);
}

const tokens = ['v1.2', 'a+b', 'x-y', '[ok]'];
const tokenizer = new RegExp(tokens.map(escapeStringRegexp).join('|'), 'g');
const found = 'v1.2 a+b x-y [ok] v1X2'.match(tokenizer);
assert(JSON.stringify(found) === JSON.stringify(tokens), `tokenizer mismatch: ${JSON.stringify(found)}`);

let threw = false;
try {
    escapeStringRegexp(42);
} catch (error) {
    threw = error instanceof TypeError;
}
assert(threw, 'non-string input must raise TypeError');
console.log(JSON.stringify(escaped), JSON.stringify(found));
