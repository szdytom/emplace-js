# npm differential smoke suite

This suite compares the release `ejs` binary with Node.js on small ES module
scenarios that import eight real, version-pinned npm packages. It is a smoke
check over ordinary package behavior, not a substitute for the interpreter
conformance suite.

## Run

From the repository root:

```sh
cargo build --release --bin ejs
(cd tools/npm-smoke && npm ci --ignore-scripts && python3 compare.py)
```

The suite has no vendored packages and does not commit `node_modules/`.
`.npmrc` disables npm lifecycle scripts, and `--ignore-scripts` repeats that
explicitly. Requirements are a recent Rust toolchain, Node.js 20 or newer, and
Python 3.

`compare.py` defaults to `../../target/release/ejs`, runs every scenario under
both Node.js and `ejs` with `TZ=UTC` and a 15 second per-run timeout, and exits
nonzero on a regression or stale baseline. Pass an engine path, a subset of
scenario names, or a different timeout when needed:

```sh
cd tools/npm-smoke
python3 compare.py ../../target/release/ejs curryRaw.mjs immerLoad.mjs --timeout 30
```

To reproduce one expected difference directly:

```sh
cd tools/npm-smoke
TZ=UTC node scenarios/curryRaw.mjs
TZ=UTC ../../target/release/ejs scenarios/curryRaw.mjs
```

## Baseline and known differences

`baseline.json` lists every scenario with its package, purpose, and expected
result. A `match` scenario must have both engines exit successfully with the
same standard output. A known difference records its category, reason, and the
baseline `ejs` exit code, standard output, and first standard error line.

Known differences are still executed and printed on every run. A changed
failure or unexpected timeout is reported as a regression. If a known
difference changes its error or starts matching Node.js, the suite exits
nonzero so the baseline is updated deliberately rather than hiding the
change. The final summary reports matched scenarios, visible known differences
grouped by category, and regressions or unexpected results.

Current baseline categories:

| Category | Scenarios | Cause |
| --- | --- | --- |
| `lodash-host-global-fallback` | `curryRaw.mjs`, `lodashDeep.mjs` | Node.js provides `global`; Emplace JS provides neither `global` nor `self`. `lodash-es` falls back to `Function('return this')()`, which Emplace JS rejects as non-strict generated code with a `SyntaxError`. The separate raw and self-shim scenarios keep this visible: `curry.mjs`, `arity.mjs`, and `lodashDeepSelf.mjs` assign `globalThis.self = globalThis` before a dynamic import and pass. |
| `immer-module-evaluation` | `immer.mjs`, `immerLoad.mjs` | The release shell fails while evaluating Immer's production ESM bundle with an uncaught `TypeError` before exported `produce` can be used. |
| `node-process-global` | `immerESM.mjs` | Immer's development ESM entry reads Node's `process.env.NODE_ENV` at module top level, which Emplace JS does not define. |

## Scenarios

| Scenario | Package | Check | Baseline |
| --- | --- | --- | --- |
| `arity.mjs` | `lodash-es` | Curried function length with default and rest parameters, with self shim | Match |
| `curry.mjs` | `lodash-es` | Curried addition with self shim | Match |
| `curryRaw.mjs` | `lodash-es` | Raw static curry import without self shim | Known difference |
| `date.mjs` | `date-fns` | Direct month addition across leap day | Match |
| `dateRoot.mjs` | `date-fns` | Package index formatting and month addition in UTC | Match |
| `decimal.mjs` | `decimal.js` | Decimal addition and square root | Match |
| `decimalExtra.mjs` | `decimal.js` | Precision 40 `acos` and `ln` | Match |
| `immer.mjs` | `immer` | Production `produce` draft update | Known difference |
| `immerLoad.mjs` | `immer` | Production ESM entry import | Known difference |
| `immerESM.mjs` | `immer` | Development ESM entry import | Known difference |
| `lodashDeep.mjs` | `lodash-es` | Raw static `cloneDeep` of a cyclic value | Known difference |
| `lodashDeepSelf.mjs` | `lodash-es` | `cloneDeep` of a cyclic value with self shim | Match |
| `marked.mjs` | `marked` | Basic Markdown rendering | Match |
| `markedGfm.mjs` | `marked` | GFM table, task list, and strikethrough | Match |
| `mitt.mjs` | `mitt` | Wildcard events and handler removal | Match |
| `queueIter.mjs` | `yocto-queue` | Enqueue and drain iteration | Match |
| `zod.mjs` | `zod` | Object schema valid and invalid inputs | Match |
| `zodAsync.mjs` | `zod` | Async refinement and transformation | Match |
| `zodRich.mjs` | `zod` | Coercion and nested issue paths | Match |

## Limitations

- The pinned packages are exercised through direct local file imports because
  the Emplace JS shell has no Node.js package resolver.
- Successful scenarios compare standard output and exit status only; they do
  not compare standard error text or timing.
- The known-difference baseline is tied to release behavior with these exact
  package versions. Updating packages or fixing an interpreter difference
  requires intentionally updating `baseline.json`.
- The self-shim scenarios demonstrate a workaround for lodash-es; they do not
  change the raw scenarios or claim that the missing host globals are fixed.
