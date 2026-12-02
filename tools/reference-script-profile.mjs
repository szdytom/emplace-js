import { readFileSync, realpathSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { Session } from 'node:inspector/promises';
import { basename, dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { Script, SourceTextModule, SyntheticModule, createContext } from 'node:vm';

const [filename, harnessDirectory, ...requested] = process.argv.slice(2);
const asynchronous = requested.includes('--async');
const fixtures = requested.includes('--fixtures');
const includes = requested.filter(option => !option.startsWith('--'));
const source = readFileSync(filename, 'utf8');
const globalProperty = requested.includes('--global-property');
const moduleSource = globalProperty
  ? source.replace(/^verifyProperty\(this, /m, 'verifyProperty(globalThis, ')
  : source;
const hashbang = /^#![^\n\r\u2028\u2029]*/.exec(source)?.[0].length ?? 0;
const strictDirective = '\n"use strict";\n';
const makeStrictScript = input => input.slice(0, hashbang) + strictDirective + input.slice(hashbang);
const strictScript = makeStrictScript(source);
if (requested[0] === '--parse-negative' || requested[0] === '--parse-positive') {
  const parse = (module, input = source) => {
    try {
      if (module) new SourceTextModule(input, { identifier: filename });
      else new Script(makeStrictScript(input), { filename });
      return { name: 'parsed' };
    } catch (error) {
      return { name: error.name, message: error.message };
    }
  };
  const script = parse(false);
  const module = parse(true);
  const positive = requested[0] === '--parse-positive';
  const bothReject = script.name === 'SyntaxError' && module.name === 'SyntaxError';
  const useImportControl = requested.includes('--missing-import-arguments');
  const missingArguments = /\btypeof\s+import(?=\s*[;})])/g;
  const checkImport = bothReject && useImportControl
    && [...source.matchAll(missingArguments)].length === 1;
  const corrected = checkImport ? source.replace(missingArguments, "typeof import('./control.js')") : null;
  const controlParses = checkImport && parse(false, corrected).name === 'parsed'
    && parse(true, corrected).name === 'parsed';
  const matched = positive ? script.name === 'parsed' && module.name === 'parsed'
    : bothReject && (useImportControl ? controlParses : script.message === module.message);
  const evidence = {
    script: script.name,
    module: module.name,
    [positive ? 'syntax_positive' : 'syntax']: matched ? 'match' : 'differ',
  };
  if (checkImport) evidence.syntax_control = controlParses ? 'parsed' : 'rejected';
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
    for (const key of ['sameValue', 'notSameValue', 'throws', 'throwsAsync', 'compareArray', 'compareIterator', 'deepEqual']) {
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

function fixtureLoader(context) {
  const entryPath = realpathSync(filename);
  const directory = dirname(entryPath);
  const [TypeError, GuestSyntaxError, parseJson] =
    new Script('[TypeError, SyntaxError, JSON.parse]').runInContext(context, options);
  const modules = new Map();
  const evaluations = new Map();
  let linkQueue = Promise.resolve();

  function load(specifier, attributes) {
    const entries = Object.entries(attributes);
    if (entries.some(([key, value]) => key !== 'type' || value !== 'json')) {
      throw new TypeError('Unsupported import attributes');
    }
    const relative = specifier.slice(2);
    if (!specifier.startsWith('./') || !relative || basename(relative) !== relative) {
      throw new TypeError('Invalid fixture specifier');
    }
    let path;
    try {
      path = realpathSync(join(directory, relative));
    } catch {
      throw new TypeError('Fixture not found');
    }
    if (dirname(path) !== directory) throw new TypeError('Invalid fixture path');
    const json = entries.length !== 0;
    const id = json ? `json:${path}` : path;
    if (!modules.has(id)) {
      const content = readFileSync(path, 'utf8');
      let fixture;
      if (json) {
        const value = parseJson(content);
        fixture = new SyntheticModule(['default'], () => {
          fixture.setExport('default', value);
        }, { context, identifier: id });
      } else {
        try {
          fixture = new SourceTextModule(content, {
            context, identifier: path, importModuleDynamically,
          });
        } catch (error) {
          if (error instanceof SyntaxError) throw new GuestSyntaxError(error.message);
          throw error;
        }
      }
      modules.set(id, fixture);
    }
    return modules.get(id);
  }

  function link(module) {
    const result = linkQueue.then(() => {
      if (module.status === 'unlinked') {
        return module.link((specifier, _, { attributes }) => load(specifier, attributes));
      }
      if (module.status === 'errored') throw module.error;
    });
    linkQueue = result.catch(() => {});
    return result;
  }

  function evaluate(module) {
    if (!evaluations.has(module)) evaluations.set(module, module.evaluate(options));
    return evaluations.get(module);
  }

  async function importModuleDynamically(specifier, _, attributes, phase) {
    if (phase === 'source') throw new TypeError('Unsupported import phase');
    const module = load(specifier, attributes);
    try {
      await link(module);
    } catch (error) {
      if (error instanceof SyntaxError) throw new GuestSyntaxError(error.message);
      throw error;
    }
    await evaluate(module);
    return module;
  }

  return {
    importModuleDynamically,
    async evaluateEntry(entry) {
      modules.set(entryPath, entry);
      await link(entry);
      await evaluate(entry);
    },
  };
}

async function run(module, traced, identifier = filename) {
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
          const operands = name === 'assert' ? 1 : 2;
          for (let index = 0; index < Math.min(args.length, operands); index++) {
            assertion.push(reportValue(identities, args[index]));
          }
          assertions.push(assertion);
        }
      };
      traceSetup.runInContext(context, options);
      delete context.$referenceTrace;
    }
    const loader = fixtures ? fixtureLoader(context) : undefined;
    const importModuleDynamically = loader?.importModuleDynamically;
    if (module) {
      const entry = new SourceTextModule(moduleSource, { context, identifier, importModuleDynamically });
      if (loader) {
        await loader.evaluateEntry(entry);
      } else {
        await entry.link(() => { throw new Error('Unexpected module dependency'); });
        await entry.evaluate(options);
      }
    } else {
      new Script(strictScript, { filename: identifier, importModuleDynamically }).runInContext(context, options);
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

async function guardCoverage(module, guards) {
  const session = new Session();
  session.connect();
  try {
    await session.post('Profiler.enable');
    await session.post('Profiler.startPreciseCoverage', { callCount: true, detailed: true });
    // Use a fresh script origin so V8 recompiles with block counters.
    const identifier = `${filename}.coverage`;
    const outcome = await run(module, false, identifier);
    if (outcome.result !== 'complete') return null;
    const { result } = await session.post('Profiler.takePreciseCoverage');
    const url = pathToFileURL(resolve(identifier)).href;
    const entries = result.filter(script => script.url === url);
    if (entries.length !== 1) return null;
    const position = offset => module || offset <= hashbang ? offset : offset - strictDirective.length;
    let guarded = false;
    const coverage = entries[0].functions.map(({ ranges }) => {
      const normalized = ranges.map(({ startOffset, endOffset, count }) => [
        position(startOffset), position(endOffset), count,
      ]);
      const [body, ...blocks] = normalized;
      guarded ||= body[2] > 0 && blocks.some(([start, end, count]) =>
        count === 0 && guards.some(guard => guard >= start && guard < end
          && /^\s*\{?\s*$/.test(source.slice(start, guard))));
      return normalized;
    });
    return guarded ? coverage : null;
  } finally {
    session.disconnect();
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
    evidence.assertions = adapted.assertions.length ? 'differ' : 'none';
    if (evidence.assertions === 'none' && !globalProperty) {
      const guards = [...source.matchAll(/\bthrow\s+new\s+Test262Error\s*\(/g)];
      if (asynchronous) guards.push(...source.matchAll(/\$DONE\s*\(\s*[^\s)]/g));
      if (guards.length) {
        const offsets = guards.map(guard => guard.index);
        const scriptCoverage = await guardCoverage(false, offsets);
        const moduleCoverage = await guardCoverage(true, offsets);
        evidence.guard_coverage = scriptCoverage && moduleCoverage
          && JSON.stringify(scriptCoverage) === JSON.stringify(moduleCoverage) ? 'match' : 'differ';
      }
    }
  } else if (JSON.stringify(original.assertions) === JSON.stringify(adapted.assertions)) {
    evidence.assertions = 'match';
    evidence.assertion_count = original.assertions.length;
  } else {
    evidence.assertions = 'differ';
  }
}
process.stdout.write(`${JSON.stringify(evidence)}\n`);
