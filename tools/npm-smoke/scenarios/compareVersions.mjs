import {
    compare,
    compareVersions,
    satisfies,
    validate,
    validateStrict,
} from '../node_modules/compare-versions/lib/esm/index.js';

function assert(condition, message) {
    if (!condition) {
        throw new Error(message);
    }
}

const versions = [
    '2.0.0',
    '1.10.0',
    '1.2.0',
    '1.2.0-rc.1',
    '1.2.0-beta.11',
    '1.2.0-beta.2',
];
const sorted = [...versions].sort(compareVersions);
assert(
    JSON.stringify(sorted) === JSON.stringify([
        '1.2.0-beta.2',
        '1.2.0-beta.11',
        '1.2.0-rc.1',
        '1.2.0',
        '1.10.0',
        '2.0.0',
    ]),
    `unexpected version order: ${JSON.stringify(sorted)}`,
);
assert(compareVersions('1.2.0+build.5', '1.2.0+build.9') === 0, 'build metadata must not affect order');
assert(compare('1.4.2', '1.4.0', '>'), 'operator comparison failed');
assert(compare('1.4.2', '1.4.2', '='), 'equality comparison failed');
assert(!compare('1.4.2', '1.5.0', '>='), '>= should be false');
assert(validateStrict('1.2.0-beta.11+build.7'), 'strict valid version rejected');
assert(!validateStrict('1.2'), 'incomplete version must not be strict');
assert(validate('1.2'), 'loose validation accepts partial version');
assert(!validate('not-a-version'), 'invalid version accepted');
assert(satisfies('1.4.2', '^1.2.0'), 'caret range failed');
assert(!satisfies('2.0.0', '^1.2.0'), 'caret range crossed major');
assert(satisfies('1.2.9', '~1.2.0'), 'tilde range failed');
assert(!satisfies('1.3.0', '~1.2.0'), 'tilde range crossed minor');
assert(satisfies('1.5.0', '>=1.2.0 <2.0.0 || >=3.0.0'), 'compound range failed');
assert(satisfies('3.1.0', '>=1.2.0 <2.0.0 || >=3.0.0'), 'range alternative failed');
console.log(JSON.stringify(sorted), compareVersions('1.2.0-beta.2', '1.2.0-beta.11'));
