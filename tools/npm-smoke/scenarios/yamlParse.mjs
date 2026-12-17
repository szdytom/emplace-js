import {
    parse,
    parseAllDocuments,
    parseDocument,
    stringify,
} from '../node_modules/yaml/browser/index.js';

function assert(condition, message) {
    if (!condition) {
        throw new Error(message);
    }
}

const source = [
    'name: emplace',
    'version: 1.2',
    'enabled: true',
    'tags: [js, wasm]',
    'nested:',
    '  count: 3',
    '  items:',
    '    - one',
    '    - two',
    'quoted: "a b"',
].join('\n');
const value = parse(source);
assert(value.name === 'emplace' && value.version === 1.2, 'scalar parse failed');
assert(value.enabled === true && JSON.stringify(value.tags) === '["js","wasm"]', 'sequence parse failed');
assert(value.nested.count === 3 && value.nested.items[1] === 'two', 'nested map parse failed');
assert(value.quoted === 'a b', 'double-quoted scalar parse failed');

const doc = parseDocument(source);
assert(doc.errors.length === 0, `unexpected YAML parse errors: ${doc.errors[0]?.message}`);
assert(doc.get('name') === 'emplace', 'document get failed');
doc.set('enabled', false);
doc.setIn(['nested', 'items', 1], 'updated');
const edited = doc.toJS();
assert(edited.enabled === false && edited.nested.items[1] === 'updated', 'document edit failed');
assert(edited.nested.count === 3, 'unrelated nodes changed');

const roundTripped = parse(doc.toString());
assert(JSON.stringify(roundTripped) === JSON.stringify(edited), 'document stringify round trip failed');
const fromValue = parse(stringify(edited));
assert(JSON.stringify(fromValue) === JSON.stringify(edited), 'value stringify round trip failed');

const docs = parseAllDocuments('---\na: 1\n---\na: 2\n');
assert(docs.length === 2 && docs[0].toJS().a === 1 && docs[1].toJS().a === 2, 'multi-document parse failed');
console.log(JSON.stringify(fromValue), docs.length);
