import { MAX, NIL, parse, stringify, validate, version } from '../node_modules/uuid/dist/index.js';

function assert(condition, message) {
    if (!condition) {
        throw new Error(message);
    }
}

const id = 'cfbff0d1-9375-5685-968c-48ce8b15ae17';
assert(validate(id), 'known UUID not valid');
assert(version(id) === 5, 'version extraction failed');
const bytes = parse(id.toUpperCase());
assert(bytes.length === 16 && bytes[0] === 0xcf && bytes[15] === 0x17, 'parse produced wrong bytes');
assert(stringify(bytes) === id, 'round trip changed UUID');
assert(validate(NIL) && validate(MAX), 'boundary UUIDs must validate');
assert(stringify(parse(NIL)) === NIL && stringify(parse(MAX)) === MAX, 'boundary round trip failed');
assert(version('00000000-0000-4000-8000-000000000000') === 4, 'version extraction failed');
assert(!validate('cfbff0d1-9375-5685-968c-48ce8b15ae1'), 'truncated UUID accepted');
console.log(id, bytes.length, version(id), stringify(bytes));
