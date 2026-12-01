# Test262 release validation

The pinned Test262 revision is recorded in `tools/test262.rev`. The
compatibility baseline is ECMA-262, 16th edition. The Test262 metadata
and execution protocol come from the pinned suite. [Pinned Test262
interpretation guide](https://github.com/tc39/test262/blob/6a73fa8f114611269ce4442e8f19a31239cb3827/INTERPRETING.md)
[ECMAScript 2025](https://262.ecma-international.org/16.0/)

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
| Script candidates | 38,087 | Tests whose behavior needs review before adapting to strict module entry |
| Annex B | 1,165 | Dedicated directory or metadata for deferred legacy web features |
| ECMA-402 | 1,584 | Dedicated directory or explicit internationalization metadata |
| Shared memory | 603 | SharedArrayBuffer or Atomics directory or feature metadata |
| Beyond ES2025 | 5,325 | Feature metadata for proposals outside the pinned edition |
| Requires non-strict code | 3,047 | The suite marks these tests `noStrict` |
| Harness self-tests | 116 | Tests of the Test262 harness rather than language conformance |
| Fixtures | 231 | Dependency files marked `_FIXTURE` by the suite |
| Total | 50,842 | JavaScript files in the pinned corpus |

The tool assigns each file one disposition in the order defined by its
classifier. It writes the path, flags, and features for each file to the
optional manifest. Published feature years inform the edition filter.
[TC39 finished proposals](https://github.com/tc39/proposals/blob/main/finished-proposals.md)

## Initial module checks

Run the checks with the Rust example and write individual results to
the inventory manifest.

```sh
cargo build --release --example test262_module
python3 tools/inventory-test262.py test262-checkout \
  --engine target/release/examples/test262_module \
  --manifest /tmp/emplace-test262-module-checks.jsonl
```

The driver supplies unmodified module sources and same-directory
fixtures. It checks parse and resolution negatives with
`$DONOTEVALUATE()` and synchronous positive raw modules. The example
uses 2 MiB of interpreter memory and up to two million logical work
units per case. The Python runner imposes a ten-second timeout.

The baseline at interpreter commit `8f715a8` ran 232 checks. Of the 199
passes, 197 were parse negatives and two were resolution negatives.
The manifest records the 33 failures individually, including the
expected and observed error phases. Another 452 module candidates
are awaiting runtime harness support or lack the early-error sentinel.
[Baseline failures](test262-module-failures.tsv)

The release report is pending. Unsupported syntax can satisfy a parse
negative, and the baseline does not verify ordinary Script adaptation
or the runtime harness. The eventual pass-rate denominator includes
every applicable case, including failures from unsupported language
features.
