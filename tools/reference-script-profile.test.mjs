import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { deepStrictEqual, equal } from 'node:assert/strict';
import test from 'node:test';

test('Script evidence preserves observable assertions before probing Modules', () => {
  const directory = mkdtempSync(join(tmpdir(), 'emplace-test262-reference-'));
  const source = join(directory, 'test.js');
  const driver = fileURLToPath(new URL('./reference-script-profile.mjs', import.meta.url));
  try {
    writeFileSync(join(directory, 'sta.js'), 'function Test262Error() {}');
    writeFileSync(join(directory, 'assert.js'), `
      function assert(value) { if (!value) throw new Test262Error(); }
      assert.sameValue = (a, b) => assert(Object.is(a, b));
      assert.notSameValue = (a, b) => assert(!Object.is(a, b));
    `);
    writeFileSync(join(directory, 'doneprintHandle.js'), `
      function $DONE(error) {
        print(error ? 'Test262:AsyncTestFailure' : 'Test262:AsyncTestComplete');
      }
    `);
    writeFileSync(join(directory, 'propertyHelper.js'), `
      function verifyProperty(object, name, descriptor) {
        assert.sameValue(Object.getOwnPropertyDescriptor(object, name).value, descriptor.value);
      }
    `);
    const probe = (text, ...options) => {
      writeFileSync(source, text);
      return JSON.parse(execFileSync(process.execPath, [
        '--experimental-vm-modules', '--no-warnings', driver, source, directory, ...options,
      ], { encoding: 'utf8', timeout: 3000 }));
    };

    deepStrictEqual(probe('function f() { assert.sameValue(this, undefined); } f();'), {
      script: 'complete', module: 'complete', assertions: 'match', assertion_count: 2,
    });
    deepStrictEqual(probe('assert.sameValue(this, globalThis);'), {
      script: 'complete', module: 'throw',
    });
    deepStrictEqual(probe("verifyProperty(this, 'Infinity', { value: Infinity });", '--global-property', 'propertyHelper.js'), {
      script: 'complete', module: 'complete', assertions: 'match', assertion_count: 2,
    });
    equal(probe('if (this === globalThis) assert(true);').assertions, 'differ');
    equal(probe('const number = 42;').assertions, 'none');
    equal(probe('assert.sameValue(this === globalThis ? 1 : 2, this === globalThis ? 1 : 2);').assertions, 'differ');
    equal(probe('assert(true, String(this)); assert.sameValue(42, 42, String(this));').assertions, 'match');
    deepStrictEqual(probe('function f() { if (this !== undefined) { throw new Test262Error(); } } f();'), {
      script: 'complete', module: 'complete', assertions: 'none', guard_coverage: 'match',
    });
    equal(probe('if (this === globalThis) { if (false) throw new Test262Error(); }').guard_coverage, 'differ');
    equal(probe('if (false) { const message = "throw new Test262Error()"; }').guard_coverage, 'differ');
    equal(probe('function f() { if (this !== undefined) throw new Test262Error(); }').guard_coverage, 'differ');
    equal(probe('function f() { if (this === undefined) assert(true); } f.call(this);').assertions, 'differ');
    equal(probe('#!/usr/bin/env node\nif (globalThis === undefined) throw new Test262Error();').guard_coverage, 'match');
    equal(probe('if (Promise === undefined) { $DONE("missing"); } $DONE();', '--async').guard_coverage, 'match');

    deepStrictEqual(probe('Promise.resolve(1).then(n => assert.sameValue(n, 1)).then($DONE, $DONE);', '--async'), {
      script: 'complete', module: 'complete', assertions: 'match', assertion_count: 2,
    });
    deepStrictEqual(probe('assert(true); if (this === globalThis) $DONE();', '--async'), {
      script: 'complete', module: 'async-incomplete',
    });
    deepStrictEqual(probe('assert(true); $DONE(); $DONE();', '--async'), {
      script: 'async-failure', module: 'async-failure',
    });
    deepStrictEqual(probe('Promise.resolve().then(() => $DONE(new Test262Error()));', '--async'), {
      script: 'async-failure', module: 'async-failure',
    });
    deepStrictEqual(probe('#!/usr/bin/env node\nlet eval = 0;', '--parse-negative'), {
      script: 'SyntaxError', module: 'SyntaxError', syntax: 'match',
    });
    deepStrictEqual(probe('import.meta = 0;', '--parse-negative'), {
      script: 'SyntaxError', module: 'SyntaxError', syntax: 'differ',
    });
    deepStrictEqual(probe('const f = () => typeof import;', '--parse-negative', '--missing-import-arguments'), {
      script: 'SyntaxError', module: 'SyntaxError', syntax: 'match', syntax_control: 'parsed',
    });
    deepStrictEqual(probe('let await; typeof import;', '--parse-negative', '--missing-import-arguments'), {
      script: 'SyntaxError', module: 'SyntaxError', syntax: 'differ', syntax_control: 'rejected',
    });
    deepStrictEqual(probe('var await;', '--parse-negative'), {
      script: 'parsed', module: 'SyntaxError', syntax: 'differ',
    });
    deepStrictEqual(probe("import('',); throw 1;", '--parse-positive'), {
      script: 'parsed', module: 'parsed', syntax_positive: 'match',
    });
    deepStrictEqual(probe('var f; function f() {}', '--parse-positive'), {
      script: 'parsed', module: 'SyntaxError', syntax_positive: 'differ',
    });

    writeFileSync(join(directory, 'dep.js'), "import value from './value.json' with { type: 'json' }; await 0; export const answer = value.answer;");
    writeFileSync(join(directory, 'value.json'), '{"answer":42}');
    const imports = `
      Promise.all([import('./dep.js'), import('./dep.js')]).then(([first, second]) => {
        assert.sameValue(first, second);
        assert.sameValue(first.answer, 42);
        return import('./value.json', { with: { type: 'json' } });
      }).then(data => {
        assert.sameValue(Object.getPrototypeOf(data.default), Object.prototype);
        assert.sameValue(data.default.answer, 42);
      }).then($DONE, $DONE);
    `;
    deepStrictEqual(probe(imports, '--async', '--fixtures'), {
      script: 'complete', module: 'complete', assertions: 'match', assertion_count: 8,
    });
    const missing = `
      import('node:fs').then(() => { throw new Test262Error(); }, error => {
        assert.sameValue(error.constructor, TypeError);
      }).then($DONE, $DONE);
    `;
    deepStrictEqual(probe(missing, '--async', '--fixtures'), {
      script: 'complete', module: 'complete', assertions: 'match', assertion_count: 2,
    });
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
