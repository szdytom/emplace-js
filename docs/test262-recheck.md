# Targeted Test262 Script failure recheck

`tools/recheck-test262-script-failures.py` rechecks entries from the
historical pinned Script failure inventory in
[`test262-script-probe-failures.tsv`](test262-script-probe-failures.tsv)
against a local interpreter build. It is intended for a focused feedback
loop after a change. It does not regenerate the full inventory, change
scope, or modify the historical result files.

The tool runs each selected case with the `harness` and `expected` values
recorded in the inventory, using the same `test262_module` engine protocol
and standard, extended, and optional exhaustive resource limits as
`tools/inventory-test262.py`. The historical failure TSV is read-only, and
the report is written to standard output. Redirect it to a new file rather
than to any historical result file.

## Reproduce

Use the pinned checkout and build the release example from the repository
root:

```sh
cargo build --release --example test262_module
python3 tools/recheck-test262-script-failures.py test262-checkout \
  --engine target/release/examples/test262_module \
  --path language/statements/function \
  > /tmp/test262-recheck.tsv
```

`--path` is repeatable and matches an exact Test262 path, a directory
prefix, or a glob. Paths are relative to the corpus `test` directory, such as
`language/statements/function/length-dflt.js`. Without `--path`, every
row in the historical failure inventory is selected. A selection that
matches no historical failure exits with an error before running the
engine.

Add `--exhaustive` to retry cases that still reach a resource limit after
`--extended`, and `--jobs N` to run independent cases concurrently. The
default inventory is `docs/test262-script-probe-failures.tsv`; use
`--inventory` for another copy of that failure table.

When `.git` is present in the checkout, the tool verifies the pinned
revision from `tools/test262.rev` and requires a clean `test` and `harness`
tree. An archive checkout without `.git`, such as the pinned extracted
snapshot supplied for this task, is accepted without Git provenance
checks and is assumed to match the pinned revision.

## Report and outcomes

The TSV report includes the recorded `harness`, `expected`, and
`recorded_actual` fields. Its `outcome` column classifies each current
result:

| Outcome | Meaning |
| --- | --- |
| `recovered` | Current `actual` equals the recorded `expected` value |
| `persistent` | Current failure equals the recorded `actual` value |
| `changed-failure` | Current failure differs from the recorded `actual` value |
| `resource` | Current run ends at a `work-limit` or `memory-exhausted` limit |

The `actual` column is the final current result. `initial_actual` records
a standard-budget resource result before retries, and `extended_actual`
records a resource result before an enabled exhaustive retry. The
standard, extended, and exhaustive operations follow
`tools/inventory-test262.py`.

A JSON summary is printed to standard error with the pinned revision,
selected case count, counts for the four outcomes, and the number of
historical unverified cases matching the path selection. Unverified cases
come from `docs/test262-unverified.tsv` and are never run or mixed into
the failure outcomes. If the sibling unverified table is absent, that
count is zero. Overlap between the selected failure inventory and the
unverified table is rejected.

## Tests

Run the focused automated tests with:

```sh
python3 tools/test_recheck_test262.py
```

The tests use a synthetic pinned checkout and engine to verify recorded
harness/expected preservation, path selection, outcome classification,
resource retries, summary counts, unverified separation, and read-only
handling of the historical inventory.

## Limitations

The recheck covers only rows already present in the historical Script
failure inventory and preserves their recorded harness/expected values.
It does not reclassify candidates, rerun the static reference checks, or
recheck unverified cases. Without Git metadata in an archive checkout, the
tool cannot verify that archive against `tools/test262.rev`. A changed
failure reports only a different observed result, not its root cause.
