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
