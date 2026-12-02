# Snapshot transfer tests

`tools/test-snapshot-targets.sh` builds the same fixture for
`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, and
`wasm32v1-none`. It needs all three Rust targets, an ARM64 Linux
cross-linker, an ARM64 userspace runner, and Node.js.

For example, on x86-64 Linux with the standard GNU cross toolchain and
QEMU installed, run it as follows.

```sh
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
AARCH64_RUNNER=qemu-aarch64 \
QEMU_LD_PREFIX=/usr/aarch64-linux-gnu \
tools/test-snapshot-targets.sh
```

The fixture captures snapshots after a Rust function has called back
into JavaScript and the inner call has reached a checkpoint. For both a
normal return and a throw, it restores each snapshot on every target and
checks the propagated value and the number of host calls on resumption.
The return case also verifies shared prototype identity, `instanceof`, a
constructor storing a value from `JSON.parse`, and the reference
`Math.random()` sequence for a host-supplied seed.
The bare WebAssembly build uses caller-supplied Rust storage and is
instantiated without host imports. A guest can call the explicitly
registered checkpoint and gets a reference error for an unregistered
name.

## Core release checks

All core scenarios passed for release candidate `d6cdfc8`. The transfer
harness passed all 18 combinations of source target, destination target,
and completion type. The WebAssembly build also passed
`cargo check --no-default-features --target wasm32v1-none`.

Run the native integration suite with `cargo test --all-targets` and the
three-target transfer harness above.

| Scenario | Test |
| --- | --- |
| TypeScript output with static imports, a delayed dynamic import, and top-level `await` | [`typescript_emitted_modules_run_with_a_small_shared_budget`](../tests/modules.rs) |
| Budget exhaustion inside a JavaScript infinite loop | [`an_infinite_loop_can_be_snapshotted_after_execution_starts`](../tests/evaluation.rs) |
| Budget exhaustion while a built-in allocates and copies | [`a_buffer_builder_can_be_moved_and_restored_mid_allocation`](../tests/buffers.rs), [`a_string_range_copies_across_chunks_after_restoration`](../tests/text.rs) |
| Memory replacement after a committed native effect | [`committed_native_effect_survives_later_exhaustion`](../tests/native.rs) |
| Background collection followed by return and throw through a live reentrant call | [`a_snapshot_inside_a_reentrant_call_preserves_returns_and_throws`](../tests/native.rs) |

The transfer harness verifies the cross-target reentrant call and runs
the capability check on all three targets.
