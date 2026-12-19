# Interpreter performance experiment

The target was 100× faster execution across a mixed suite. The first run reached
11.90× and the independent repeat reached 11.91× by geometric mean.
Three of 12 workloads exceeded 100× in both runs.
The geometric mean across the three npm workloads was 2.63× in the first run.

## End-to-end time

Each sample uses a fresh `ejs` process. The table shows the first run
with median times in milliseconds.
[Individual measurements](performance-samples.tsv) include all five timed
samples per engine. One parallel prototype was still being developed
during the first run. The [repeat](performance-repeat.tsv) used the
same settings after the parallel experiments finished.

A separate [npm run](performance-npm.tsv) covered all 25 scenarios the
existing manifest expects to match Node. Its geometric mean was
2.26×, with a range of 1.20× for `mitt` to 16.40× for
`fractionArithmetic`. Four known differences are checked separately by
the smoke suite. This broader measurement overlaps the three npm cases
in the mixed suite and does not contribute to its score.

| Module | Work | Baseline | Candidate | Speedup |
| --- | --- | ---: | ---: | ---: |
| `array` | Sequential array reads | 186.181 | 10.384 | 17.93× |
| `bits` | Integer shifts and XOR | 1402.891 | 9.808 | 143.04× |
| `buffer` | Typed array read/write | 33.196 | 9.850 | 3.37× |
| `calls` | Recursive calls | 177.537 | 42.183 | 4.21× |
| `jobs` | Promise reactions | 59.064 | 22.025 | 2.68× |
| `json` | JSON round trips | 98.308 | 53.595 | 1.83× |
| `motion` | Floating-point integration | 1548.344 | 7.735 | 200.17× |
| `points` | Object fields | 212.412 | 2.861 | 74.25× |
| `text` | Sequential UTF-16 reads | 7699.322 | 46.044 | 167.22× |
| `markedGfm` | Markdown and GFM | 152.662 | 78.990 | 1.93× |
| `decimalExtra` | Decimal arithmetic | 271.537 | 59.823 | 4.54× |
| `immer` | Immutable updates | 14.640 | 7.078 | 2.07× |

The suite was fixed in `74bff3c` before changing the engine. It includes
nine focused modules and three existing package scenarios. Each module
has equal weight in the geometric mean. No application frequency data
was available. The npm subset measures loading, parsing and executing
real dependencies. The numeric loops are much more repetitive.

The comparison uses `068a156` and `3c49c5f`, both built with Rust 1.100.0
and the default release profile on an Intel Xeon Gold 5315Y. Both use
64 MiB and a budget of 10,000 units per tick. Each module runs once
per engine to warm filesystem caches, then five times in alternating
order, pinned to logical CPU 5. Timing includes startup, parsing,
execution, output and exit. Each run must terminate successfully with
empty stderr and stdout identical to Node.js v24.22.3. Node runs outside
the timed comparison. A short run is sensitive to process scheduling.
The median time for the candidate to run `ejs -e ''` was 1.916 ms over
21 samples. No startup time was subtracted.

## What changed

A baseline cycle profile of a 100,000-iteration integer sum attributed
35% of samples to heap reads and 28% to writes. A fixed-size slot view
and explicit decoding of the five edges help the compiler inline safe
access. Inlining alone slowed some trials while array construction still
used out-of-line helpers. The release executable grew from 3,972,616 to
4,133,032 bytes.

The [local evaluator](../src/evaluation/local.rs) batches instructions
that cannot switch tasks. It handles short lexical searches and direct
scalar data properties. The [loop translator](../src/evaluation/local/trace.rs)
uses fixed-size stack storage for up to 64 instructions and 16 distinct
cells, including aliased properties. It builds temporary register
operations when at least 256 units remain. Each trip charges the
instruction and lookup work, including the executed prefix on a guard
exit. Before returning, it publishes writes through the heap barrier.
Calls, user coercions, getters, proxies, unsupported control flow and
uncertain lexical environments use the general interpreter.

The collector, source processor, native continuations and array scans
can take multiple bounded steps within a tick. Array items, buffer pages
and UTF-16 text use optional cursors. Capture omits these hints. A
restored VM may have to traverse additional nodes. Faster algorithms
and avoided allocations can change total logical work and GC frequency.

## Tick budget sensitivity

The [embedding probe](../tools/perf/budgets.rs) sums 0 through 29,999,
checks the thrown value and measures from module submission through
completion, excluding VM creation. The same source was linked separately
against each release library. Each row uses one warmup and five timed
runs per binary in alternating order. Both engines made the same number
of `step` calls for each budget in this probe.

| Budget | Calls | Baseline ms | Candidate ms | Speedup |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 1,380,170 | 173.291 | 103.514 | 1.67× |
| 32 | 43,131 | 150.800 | 26.257 | 5.74× |
| 255 | 5,413 | 150.454 | 17.947 | 8.38× |
| 512 | 2,696 | 151.368 | 3.696 | 40.96× |
| 10,000 | 139 | 152.868 | 0.807 | 189.43× |
| 1,000,000 | 2 | 150.647 | 0.615 | 245.00× |

At small budgets, setup, yielding and resumption dominate. The register
tier cannot run below 256 remaining units. Larger budgets amortize
translation across many iterations of the same loop.

## Limits and other experiments

Cycle sampling of five candidate runs of `markedGfm` attributed about
20% to the evaluation and recovery dispatch function including inlined
work, 19% to native stepping and invocation, and 16% to the two main
regular expression steps. For `json`, about 24% landed in evaluation
and recovery dispatch. In `calls`, local execution, allocation, instruction
execution and name lookup all appeared in the top five. Optimizing only
the arithmetic loop cannot remove this work.

For example, a 100× improvement on `immer` would require the entire
process to finish in about 0.15 ms. Even an empty invocation of the
current shell costs more on this machine. That observation applies to
this CLI measurement. It does not bound a long-lived embedded VM.

The [hardware counter medians](performance-counters.tsv) show the
difference in work. Three runs on CPU 5 alternated the same
binaries and checked stdout against Node, using
`perf stat -e instructions:u,cycles:u,branch-misses:u`. The floating-point
loop fell from 14.27 billion retired instructions to 66.05 million.
JSON still retired 507 million of the original 806 million. The
object-field case reduced instructions by about 178×, but its wall
time also includes starting a process.

### Independent prototypes

Five DeepSeek Pi sessions worked in isolated worktrees from the same
baseline. The following diagnostic runs used one warmup and three
alternating timed runs per binary on CPU 5 with Node output checks.
Each row compares a standalone prototype to the full combined engine.
The difference between those columns cannot be attributed to an
individual change.

| Branch | Workload | Baseline ms | Prototype ms | Combined ms |
| --- | --- | ---: | ---: | ---: |
| `speed-heap` | JSON | 98.44 | 74.06 | 53.52 |
| `speed-calls` | Recursion | 176.75 | 63.27 | 42.24 |
| `speed-props` | Object fields | 211.19 | 136.02 | 2.88 |
| `speed-indexed` | Sequential array | 166.49 | 48.45 | 9.38 |
| `speed-text` | Sequential UTF-16 | 7669.87 | 123.94 | 45.22 |

* The heap prototype uses unchecked slot access. The separate safe
  slot-only experiment took 66.71 ms on JSON and 36.83 ms on `jobs`,
  compared to 74.06 and 42.17 ms for unchecked access. The checked
  version was retained.
* The calling convention prototype changed parameter binding and lazy
  `arguments` storage. The property cache introduced ownership links
  and invalidation on mutation. These branches overlap the local
  evaluator and need further integration testing. The combined version
  keeps the existing activation and property layouts.
* An AVL index makes distant array lookups logarithmic but adds tree
  maintenance to mutations. For 4,096 reads at stride 661 modulo 1,024,
  it took 44.23 ms. The combined engine took 20.23 ms. Its worst-case
  search remains linear. Before batching the list traversal, the cursor
  alone still took 171.78 ms in the otherwise optimized build, falling
  to 21.07 ms after batching.
* The text branch (`e949e95`) includes a larger index, bulk string
  operations and a snapshot format change from version 293 to 294.
  The combined engine passes the string ID and uses a single
  forward cursor. For 2,025 reads at stride 131 modulo 2,025 over mixed
  ASCII, BMP characters and surrogate pairs, the prototype took 30.16 ms
  and the combined build took 26.47 ms. Backward jumps can still rescan
  from the beginning.

The call prototype (`baa6de8`) retained 1,134 baseline passes in the
Function, argument and function/call expression subsets. The AVL branch
(`53d847b`) retained 2,968 in Array and array expressions. The property
branch (`859d6bc`) retained 3,684 in Object, property access and assignment.
The text prototype retained 1,165 in String. These were targeted
checks of individual branches, distinct from the full combined run.
The heap experiment is available at `b159c70`.

### Other controls

At adjacent development stages, batching collector steps reduced an
85,000-iteration allocation and call probe from 780.81 to 481.33 ms.
Reusing a page cursor reduced sequential writes and reads of a
12,288-byte typed array from 878.33 to 181.46 ms. These are separate
comparisons and the speedups should not be multiplied.

A separate build used `CARGO_PROFILE_RELEASE_LTO=fat` and
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` for both engines. Baseline and
candidate times were 156.40 and 40.67 ms for recursion, 86.30 and
47.73 ms for JSON, 125.20 and 68.29 ms for Markdown, and 1328.59 and
7.49 ms for floating-point integration. The default build settings
remain unchanged.

## Checks

* The debug and release workspace runs each passed 593 tests, including
  all 583 previous passes. Both retained the three ignored calibrations.
  Formatting, Clippy with warnings denied and the `wasm32v1-none`
  build without default features passed.
* The [snapshot transfer harness](target-validation.md) passed all
  18 return and throw combinations across x86-64 Linux, AArch64 Linux
  under QEMU and WebAssembly.
* The npm smoke comparison matched 25 of 29 scenarios on each engine.
  Four existing host/global differences remained identical.
* The [generated loop check](../tools/perf/differential.py) produced
  identical baseline and candidate stdout in all 4,800 cases across
  seeds 20261220, 41797, 190137, 271828, 90210 and 18903. Against Node,
  two cases differed on both shells. Seed 41797 case 636 and seed 90210
  case 691 reduce to `JSON.stringify([2**-25, -(2**-25)])`. Emplace prints
  `2.9802322387695313e-8` for its magnitude and Node prints
  `2.9802322387695312e-8`. The checker reports these as mismatches.
* Using the [pinned Test262 protocol](test262.md), 37,254 of 38,501
  candidates passed on the baseline and 37,255 passed on the candidate.
  All baseline passes remained passes. The only changed outcome was
  `built-ins/parseFloat/S15.1.2.3_A6.js`, which went from a work limit to
  completion. There were 862 remaining failures and 384 unverified cases.
  I used the archive for the revision in `tools/test262.rev` without Git
  metadata, invoked the inventory script's `inspect_file` with Script
  probes and Node reference checks, and replayed the same harness for
  each runnable case on the candidate. Both used standard limits and
  extended retries, without exhaustive retries.

## Reproduction and rollback

Run from this checkout with a free path for the baseline worktree.
Choose an available CPU on the host.

```sh
git worktree add --detach ../ejs-control 068a156
(cd ../ejs-control && cargo build --locked --release --bin ejs)
cargo build --locked --release --bin ejs
(cd tools/npm-smoke && npm ci --ignore-scripts)
base=../ejs-control/target/release/ejs
candidate=target/release/ejs
taskset -c 5 python3 tools/perf/compare.py "$base" "$candidate" --rounds 5
taskset -c 5 python3 tools/perf/compare.py "$base" "$candidate" --npm --rounds 5
python3 -B tools/perf/differential.py "$base" "$candidate"
(cd tools/npm-smoke && python3 compare.py)
cargo test --workspace --all-targets
cargo test --release --workspace --all-targets
```

To measure tick budgets on Linux, build a probe for each tree, then pass
the desired budget to each binary.

```sh
for tree in ../ejs-control .; do
    cargo build --manifest-path "$tree/Cargo.toml" --locked --release --lib
    t="$tree/target/release"
    rustc --edition=2024 -O tools/perf/budgets.rs \
      --extern emplace_js="$t/libemplace_js.rlib" \
      $(find "$t" -name '*.rlib' -printf '-Ldependency=%h\n' | sort -u) \
      -o "$t/budgets"
    taskset -c 5 "$t/budgets" 10000
done
```

The experiment is a linear series of local commits. For an exact rollback
use the detached baseline worktree. To retain the measurement tools on a
separate branch starting at the clean experiment tip, run
`git switch -c revert-performance` followed by
`git restore --source=068a156 --staged --worktree -- src tests`.
A temporary worktree verified both directories byte for byte against
the baseline. No existing integration test was changed.

A source-only rollback retains nine new integration tests. Seven pass on
the old engine. The two remaining tests exceed their tick limits there.
A separate diagnostic with the same memory, scripts and snapshot
frequencies measured 295 calls on the old engine and 39 on the new one
for the property loop (limit 256). The buffer probe (limit 1,001)
finished in 122 calls on the new engine. The old engine was still
yielding at 10,000 calls when restored every 23 ticks. With only the
first restore it finished in 281. This is a progress limitation under
frequent restoration and memory pressure. The improvements avoid it
on these inputs, without guaranteeing progress for arbitrary restore
schedules.
