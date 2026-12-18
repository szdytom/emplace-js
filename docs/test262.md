# Test262 release validation

The pinned Test262 revision is recorded in `tools/test262.rev`. The
compatibility baseline is ECMA-262, 16th edition. The Test262 metadata
and execution protocol come from the pinned suite. [Pinned Test262
interpretation guide](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/INTERPRETING.md)
[ECMAScript 2025](https://262.ecma-international.org/16.0/)

## Standard and extended run (2026-12-18)

At commit `ef74055`, the standard and extended run without exhaustive retries
passed **37,254 of 38,501 cases (96.76%)**. It used Rust 1.100.0, Node.js
v24.22.3, and a local extracted archive pinned to the revision in
`tools/test262.rev` without Git metadata.

| Counted cases | Passed | Known failures | Unverified | Total |
| --- | ---: | ---: | ---: | ---: |
| Module | 684 | 0 | 0 | 684 |
| Strict Script candidates | 36,570 | 863 | 384 | 37,817 |
| Total | 37,254 | 863 | 384 | 38,501 |

Known failures include the 530 cases that reached a resource limit. Compared
with `efb2b4d`, 318 Script candidates moved from failure to pass, with no
regressions. The resource-limited and unverified sets are unchanged. The
historical release results below, individual TSVs, exhaustive retry table, and
detailed module, expression, and Script probe sections remain tied to
`d6cdfc8`.

## Release results

The release build at interpreter and inventory runner commit `d6cdfc8`
passed **36,595 of 38,501 cases (95.05%)** on the pinned
Test262 revision. The run used Rust 1.100.0 and Node.js 24.22.2 on x86-64 Linux.

| Counted cases | Passed | Known failures | Unverified | Total |
| --- | ---: | ---: | ---: | ---: |
| Module | 684 | 0 | 0 | 684 |
| Strict Script candidates | 35,911 | 1,522 | 384 | 37,817 |
| Total | 36,595 | 1,522 | 384 | 38,501 |

This is a conservative rate. Each candidate file counts once, and the
denominator includes every known failure and all 384 unverified cases.
The 12,341 excluded files, including fixtures, are described below.
The strict expression probes overlap the Script candidates.

The standard and extended run reached a resource limit on 530 distinct
cases. Exhaustive retries against the same release build recovered
192 of the 196 cases retried. The other 4 retries and the
334 cases at their last observed resource limit remain in the failure
count. The retry table records each extended and exhaustive outcome.
[Individual Script failures](test262-script-probe-failures.tsv),
[individual unverified cases](test262-unverified.tsv),
[exhaustive retry results](test262-exhaustive-retries.tsv)

All six designated core release scenarios passed, including the 18
cross-target snapshot transfers. [Core release checks](target-validation.md)

## Scope

Use Git, Python 3, and PyYAML to reproduce the file inventory from the
repository root.

```sh
git init test262-checkout
git -C test262-checkout fetch --depth=1 https://github.com/tc39/test262.git "$(cat tools/test262.rev)"
git -C test262-checkout checkout --detach FETCH_HEAD
python3 tools/inventory-test262.py test262-checkout --manifest /tmp/emplace-test262.jsonl
```

| Disposition | Files | Meaning |
| --- | ---: | --- |
| Module candidates | 684 | Declared module tests remaining after the explicit exclusions |
| Script candidates | 37,817 | Tests whose behavior needs review before adapting to strict module entry |
| Annex B | 1,162 | Dedicated directories or metadata for deferred legacy web features |
| ECMA-402 | 1,584 | Dedicated directory or explicit internationalization metadata |
| Shared memory | 603 | SharedArrayBuffer or Atomics directory or feature metadata |
| Beyond ES2025 | 5,349 | Later feature metadata or an identified ES2026 behavior change |
| Requires non-strict code | 3,061 | The suite marks most `noStrict`. Fourteen additional tests require non-strict receiver substitution. |
| Requires Script entry | 73 | Dynamic import, grammar, and global declaration cases that depend on Script semantics |
| Requires multiple realms | 162 | Realm tests that call the `$262.createRealm()` host hook |
| Harness self-tests | 116 | Tests of the Test262 harness rather than language conformance |
| Fixtures | 231 | Dependency files marked `_FIXTURE` by the suite |
| Total | 50,842 | JavaScript files in the pinned corpus |

The tool assigns each file one disposition in the order defined by its
classifier. It writes the path, flags, and features for each file to the
optional manifest. Published feature years inform the edition filter.
[TC39 finished proposals](https://github.com/tc39/proposals/blob/main/finished-proposals.md)

The Script-entry group includes 37 generated dynamic import cases that
require duplicate top-level `var` and function declarations, one test
that starts as a Script and imports the same source as a Module, and 30
grammar tests that exercise `await` as an identifier or label. The scope
review moved 47 pending candidates into this group and preserved every
previously run case. It also identified five tests of global declaration
instantiation. These exercise declaration collisions with existing global
bindings or duplicate global function declarations across Script entries.

The receiver substitution cases invoke generated functions through
`Function.prototype.call` or `Function.prototype.apply`. They check that
a null or undefined receiver is replaced by the global object in
non-strict code. A strict function preserves the supplied receiver.

The realm cases compare values, constructors, prototypes, errors, or
evaluation environments from distinct realms in one JavaScript program.
Each Emplace JS interpreter has its own realm, and object handles cannot
cross interpreter boundaries. The harness cannot use a second interpreter
to preserve those observations.
[Pinned Test262 host requirements](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/INTERPRETING.md)

The ES2026 exclusion covers 24 tests for primitive arguments to
`String.prototype.match`, `matchAll`, `replace`, `replaceAll`, `search`,
and `split`. The pinned tests use existing symbol feature tags and
check the ES2026 requirement to skip symbol lookup for primitive
arguments. The inventory identifies these files by path.
[ES2025 String search](https://262.ecma-international.org/16.0/#sec-string.prototype.search),
[ES2026 String search](https://tc39.es/ecma262/2026/multipage/text-processing.html#sec-string.prototype.search)

## Module checks

Run the checks with the Rust example and write individual results to
the inventory manifest.

```sh
cargo build --release --example test262_module
python3 tools/inventory-test262.py test262-checkout \
  --engine target/release/examples/test262_module \
  --manifest /tmp/emplace-test262-module-checks.jsonl
```

The driver supplies unmodified entry sources and loads same-directory
fixtures, including JSON loaded with the `type: "json"` attribute.
The fixtures for `update-to-dynamic-import.js`,
`eval-gtbndng-indirect-update.js`, `eval-gtbndng-indirect-update-as.js`,
`eval-rqstd-once.js`, `eval-rqstd-order.js`, and `instn-same-global.js`
use `globalThis` for setup. The pinned fixtures discover the same object
through a non-strict generated function. The original and adapted
fixtures produced identical assertion traces in Node.js.
Early-error cases use `$DONOTEVALUATE()` or the legacy thrown-message
sentinel in raw cases. For assertion checks, the
driver loads the pinned `assert.js` and installs its `assert` binding
through the Rust embedding API. [Pinned assertion harness](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/assert.js)

Cases that request `compareArray.js` load the pinned helper, which
provides `compareArray` and `assert.compareArray`. [Pinned compareArray helper](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/compareArray.js)
Cases requesting `propertyHelper.js` use the source from the pinned
suite. The driver exposes its bindings in the test realm, so checks of
assignments, enumeration, and deletion exercise the interpreter.
[Pinned property helper](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/propertyHelper.js)
The runner loads `Test262Error` from the pinned `sta.js`, so tests can
construct, catch, and compare instances of the same error type that the
assertion helpers use. [Pinned startup harness](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/sta.js)
Asynchronous cases use the pinned `doneprintHandle.js`. The driver
checks its completion message and rejects duplicate signals. Tests that
request `asyncHelpers.js` can call `asyncTest` and
`assert.throwsAsync`. [Pinned async completion handler](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/doneprintHandle.js), [pinned async helpers](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/asyncHelpers.js)
The runner provides `$262.detachArrayBuffer` through the interpreter's
buffer transfer operation and loads the pinned detachment helper for
cases that request it. [Pinned detachment helper](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/detachArrayBuffer.js)
The runner loads the pinned helpers for Number and BigInt typed-array
constructors, byte conversion cases, and NaN samples when requested.
[Typed-array helper](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/testTypedArray.js),
[BigInt typed-array helper](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/testBigIntTypedArray.js),
[byte conversion values](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/byteConversionValues.js),
[NaN samples](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/nans.js)
Cases requesting constructor checks, decimal-to-hex formatting, promise
comparisons, iterator comparisons, relative-date assertions, date constants,
the tail-call iteration limit, RegExp validation, or native-function source
validation use the corresponding helpers from the pinned suite. The driver
also loads the proxy trap, deep equality, and intrinsic lookup helpers.
The global lookup helper uses `globalThis`, and the intrinsic lookup helper
adds a strict directive to its generated function bodies.
[Pinned Test262 harness](https://github.com/tc39/test262/tree/6a73fa8f114611269ce4442e8f19a31239cb3827/harness)
The runner also loads the SpiderMonkey assertion, iterator, and JSON
helpers for cases that request them. The diagnostics distinguish cases
that need unavailable SpiderMonkey host hooks.
[Pinned SpiderMonkey helpers](https://github.com/tc39/test262/tree/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/sm)
The resizable buffer helper gets a strict directive in its generated
subclass factory so it can construct the same typed-array subclasses
through the strict-only dynamic function API.
[Pinned resizable buffer helper](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/harness/resizableArrayBufferUtils.js)
The runner also checks synchronous runtime negatives for `RangeError`,
`ReferenceError`, `TypeError`, and `Test262Error`. It compares the uncaught
error class with the test metadata. For `Test262Error` it retains the
uncaught object and compares its constructor with the pinned harness
constructor.
The runner supplies a simulated clock that advances one millisecond on
each read.
The example starts with 2 MiB of interpreter memory and up to two
million logical work units per case. If the interpreter reports memory
or work exhaustion, the Python runner retries once with `--extended`,
which uses 8 MiB and up to 20 million work units. It records the first
attempt's outcome as `initial_actual` in the manifest. The standard and
extended attempts each have a ten-second timeout.
Add `--exhaustive` to retry cases that reach either resource limit again.
This tier uses 256 MiB, up to 500 million work units, and a 120-second
timeout. The manifest records the second attempt as `extended_actual`.
The inventory tool accepts `--jobs N` to run separate cases concurrently
and writes the manifest in path order.

The standard and extended diagnostic covers all 684 module candidates
using interpreter and inventory runner commit `d6cdfc8`.

| Check | Passed | Failed |
| --- | ---: | ---: |
| Parse and resolution negatives with the sentinel | 232 | 0 |
| Synchronous positives with basic assertions | 354 | 0 |
| Synchronous positives with the property helper | 3 | 0 |
| Synchronous positives with the global lookup helper | 19 | 0 |
| Asynchronous positives with basic assertions | 67 | 0 |
| Asynchronous positives with array comparison | 2 | 0 |
| Asynchronous positives with the global lookup helper | 1 | 0 |
| Synchronous positives with the SpiderMonkey helpers | 3 | 0 |
| Synchronous raw positives | 1 | 0 |
| Synchronous runtime negatives | 8 | 0 |
| Total run | 684 | 0 |

The manifest records each result and the expected and observed outcome.
[Individual module failures](test262-module-failures.tsv)

The driver reports a resolution failure for an early-error probe that
reaches module loading and then encounters a syntax error in a JavaScript
or JSON fixture. The sentinel detects unexpected entry evaluation.

## Strict expression probes

Add `--expression-probes` to the command above to run the selected
arithmetic, bitwise, comparison, equality, and logical expression tests.
The runner uses the strict Module entry point with their original source.
The manifest records any case whose source refers to Script context, such
as top-level `this` or `eval`, for manual review.

The expression probes use the same interpreter and runner commits as
the module checks.

| Expression probes | Standard and extended | After exhaustive retries |
| --- | ---: | ---: |
| Passed | 879 | 881 |
| Failed | 3 | 1 |
| Total selected | 882 | 882 |

The probe manifest includes individual outcomes and reasons for unrun
cases. [Individual expression failures](test262-expression-failures.tsv)

## Strict Script probes

Add `--script-probes` to inventory all Script candidates with the same
diagnostic entry point and harness rules. The manifest includes a
`script_probe` result or an unrun reason for each candidate. The static
source filter checks for references to Script context after leading comments
and whitespace. The reference checks below verify whether strict Module
entry preserves the behavior under test for additional candidates.

The standard and extended diagnostic covered 37,817 Script candidates
using the same interpreter and runner commits as the module checks.

| Script probe outcome | Cases |
| --- | ---: |
| Passed | 35,719 |
| Failed | 1,714 |
| Unrun pending Script context review | 379 |
| Unrun pending runtime harness support | 5 |

The pass count includes 4,030 early-error probes and 34 passes on the
extended resource limits. The manifest retains the harness and
expected and actual outcomes for each case.

Compared with `b33e668`, the Script diagnostic recovered 73 failures
and retained all 35,627 prior passes. Scope review added 19 passing
dynamic import parse negatives and 34 failing global descriptor probes.
The 19 new exclusions were all previously unverified.

The extended work limit was reached by 431 generated RegExp code-point
property probes. In total, 530 distinct cases reached an extended
resource limit.

Use `--script-reference-node "$(command -v node)"` with the probe command
to run additional Script candidates when their assertions survive Module
entry. The reference driver tries positive cases that use
the supported harness and do not need additional host hooks. It
runs each source under strict Script and Module semantics in Node.js,
then repeats both runs and compares the observed assertion traces.
The traces record the arguments under test and omit diagnostic messages.
Asynchronous cases must also signal successful completion exactly once
through the pinned completion handler in every reference run.
Dynamic imports can load same-directory fixtures with the same
specifier and attribute rules as the Emplace JS driver. Each reference
run uses its own module cache and realm.
Matching nonempty traces allow the original source to run against Emplace
JS. The manifest records the reference outcome for each attempted case.
The 34 built-in global descriptor checks use `globalThis` as the receiver
of their top-level `verifyProperty` call. Their original strict Script and
adapted Module runs produce identical assertion traces. Emplace JS runs
the same adaptation and reports its observed outcomes.
For positive tests that signal failure with a guarded `Test262Error` or
`$DONE(error)`, the reference driver can compare V8's precise block
coverage. Both runs must finish successfully, record the same execution
counts at the same source ranges, and leave a recognized failure branch
untaken inside an executed function or the entry body. The driver records
the comparison under `guard_coverage`. [V8 code coverage](https://v8.dev/blog/javascript-code-coverage)
For parse-negative cases with the early-error sentinel, the reference
driver compares the parser diagnostics without evaluating the source.
It probes the Module conversion when both parsers report the same syntax
error. For the generated cases testing `typeof import` with missing
arguments, the reference driver also checks that adding an argument list
makes both programs parse. All 19 applicable cases passed against the
interpreter. The probes execute the original negative source.
For generated positive dynamic import syntax tests, the current driver
checks that both reference parsers accept the source. The Emplace JS
probe then runs the original source through Module entry.
The run above used Node.js v24.22.2 with `--jobs 8`. Assertion matching
admitted 7,118 probes. Emplace JS passed 6,734 of these and failed 384.
Failure-branch coverage admitted 296 additional cases. Emplace JS passed
269 of these and failed 27.
All 854 matched early-error probes and all 76 matched positive syntax
probes passed.
The reference check left 348 attempted cases pending because a run did
not complete, the tests recorded no assertions, or the results differed.
[Node.js VM documentation](https://nodejs.org/download/release/v24.0.0/docs/api/vm.html)

## Earlier exhaustive resource retries

The earlier diagnostic at commit `e45cbeb` reached its extended budget
in 530 distinct cases. An exhaustive retry against the same binary
recovered 524 cases, bringing that commit to 35,453 passing Script
probes and 1,607 failures, with 985 still pending. The 660 passing
module checks were unchanged. Both expression probes that had reached
the extended memory limit passed after retrying.

A separate exhaustive retry at commit `bfe0494` recovered the same 524
cases. That commit finished with 35,785 passing Script probes, 1,571
failures, and 527 pending cases. It passed 678 module checks and 881
expression probes. Both of the diagnostics above reached the exhaustive
work limit on these six cases.

| Test262 path | Exhaustive outcome |
| --- | --- |
| `built-ins/RegExp/property-escapes/generated/General_Category_-_Control.js` | `work-limit` |
| `built-ins/RegExp/property-escapes/generated/General_Category_-_Decimal_Number.js` | `work-limit` |
| `built-ins/RegExp/property-escapes/generated/General_Category_-_Mark.js` | `work-limit` |
| `built-ins/RegExp/property-escapes/generated/General_Category_-_Punctuation.js` | `work-limit` |
| `built-ins/decodeURI/S15.1.3.1_A2.5_T1.js` | `work-limit` |
| `built-ins/decodeURIComponent/S15.1.3.2_A2.5_T1.js` | `work-limit` |

A parse-negative pass records the expected error in the expected phase
and checks that the body sentinel was never evaluated. Related positive
probes provide independent evidence that the interpreter accepts valid
uses of the tested syntax.
