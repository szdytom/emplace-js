import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { join } from 'node:path';
import { Script, SourceTextModule, createContext } from 'node:vm';

const [filename, harnessDirectory, ...requested] = process.argv.slice(2);
const asynchronous = requested[0] === '--async';
const includes = asynchronous ? requested.slice(1) : requested;
const source = readFileSync(filename, 'utf8');
const hashbang = /^#![^\n\r\u2028\u2029]*/.exec(source)?.[0].length ?? 0;
const strictScript = source.slice(0, hashbang) + '\n"use strict";\n' + source.slice(hashbang);
if (requested[0] === '--parse-negative') {
  const parse = module => {
    try {
      if (module) new SourceTextModule(source, { identifier: filename });
      else new Script(strictScript, { filename });
      return { name: 'parsed' };
    } catch (error) {
      return { name: error.name, message: error.message };
    }
  };
  const script = parse(false);
  const module = parse(true);
  const matched = script.name === 'SyntaxError' && module.name === 'SyntaxError'
    && script.message === module.message;
  const evidence = { script: script.name, module: module.name, syntax: matched ? 'match' : 'differ' };
  await new Promise(resolve => process.stdout.write(`${JSON.stringify(evidence)}\n`, resolve));
  process.exit(0);
}

const harnessFiles = ['sta.js', 'assert.js'];
if (asynchronous) harnessFiles.push('doneprintHandle.js');
const harness = [...harnessFiles, ...includes]
  .map(name => readFileSync(join(harnessDirectory, name), 'utf8'))
  .join('\n');
const setup = new Script(harness, { filename: 'test262-harness.js' });
const traceSetup = new Script(`
  ((report) => {
    const apply = Reflect.apply;
    const track = (name, target) => new Proxy(target, {
      apply(target, receiver, args) {
        report(name, args);
        return apply(target, receiver, args);
      }
    });
    for (const key of ['sameValue', 'notSameValue', 'throws', 'throwsAsync', 'compareArray', 'compareIterator']) {
      if (typeof assert[key] === 'function') assert[key] = track(key, assert[key]);
    }
    assert = track('assert', assert);
  })($referenceTrace);
`);
const options = { timeout: 250 };
const traceLimit = 4096;
let rejection;
process.on('unhandledRejection', () => { rejection = true; });

function reportValue(identities, value) {
  if (value === null) return 'null';
  const type = typeof value;
  if (type === 'object' || type === 'function' || type === 'symbol') {
    if (!identities.has(value)) identities.set(value, identities.size);
    return `${type}:${identities.get(value)}`;
  }
  if (Object.is(value, -0)) return 'number:-0';
  const text = String(value);
  if (text.length <= 512) return `${type}:${text}`;
  const digest = createHash('sha256').update(text, 'utf16le').digest('hex');
  return `${type}:digest:${digest}:${text.length}`;
}

async function run(module, traced) {
  const context = createContext();
  const assertions = [];
  const identities = new Map();
  let traceOverflow = false;
  let done;
  rejection = false;
  try {
    if (asynchronous) {
      context.print = message => {
        done = done === undefined && message === 'Test262:AsyncTestComplete';
      };
    }
    setup.runInContext(context, options);
    if (traced) {
      context.$referenceTrace = (name, args) => {
        if (assertions.length === traceLimit) {
          traceOverflow = true;
        } else {
          const assertion = [name];
          for (let index = 0; index < args.length; index++) {
            assertion.push(reportValue(identities, args[index]));
          }
          assertions.push(assertion);
        }
      };
      traceSetup.runInContext(context, options);
      delete context.$referenceTrace;
    }
    if (module) {
      const entry = new SourceTextModule(source, { context, identifier: filename });
      await entry.link(() => { throw new Error('Unexpected module dependency'); });
      await entry.evaluate(options);
    } else {
      new Script(strictScript, { filename }).runInContext(context, options);
    }
    await new Promise(resolve => setImmediate(resolve));
    if (rejection) return { result: 'unhandled-rejection' };
    if (asynchronous && done !== true) {
      return { result: done === undefined ? 'async-incomplete' : 'async-failure' };
    }
    if (traceOverflow) return { result: 'assertion-limit' };
    return { result: 'complete', assertions };
  } catch (error) {
    return { result: error?.code === 'ERR_SCRIPT_EXECUTION_TIMEOUT' ? 'timeout' : 'throw' };
  }
}

const script = await run(false, false);
const module = await run(true, false);
const evidence = { script: script.result, module: module.result };
if (script.result === 'complete' && module.result === 'complete') {
  const original = await run(false, true);
  const adapted = await run(true, true);
  if (original.result !== 'complete' || adapted.result !== 'complete') {
    evidence.assertions = 'incomplete';
  } else if (!original.assertions.length) {
    evidence.assertions = 'none';
  } else if (JSON.stringify(original.assertions) === JSON.stringify(adapted.assertions)) {
    evidence.assertions = 'match';
    evidence.assertion_count = original.assertions.length;
  } else {
    evidence.assertions = 'differ';
  }
}
process.stdout.write(`${JSON.stringify(evidence)}\n`);
