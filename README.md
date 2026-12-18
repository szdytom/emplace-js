# Emplace JS

Emplace JS is an experimental JavaScript interpreter written in Rust for hosts
such as game engines. The host supplies memory and decides how much work the
interpreter can do on each tick. Even a script stuck in an infinite loop can
be paused, saved, and resumed on another machine.

## Try the shell

With a recent stable Rust toolchain, run these commands from the repository root.

```sh
cargo build --release --bin ejs
./target/release/ejs -p 'await Promise.resolve(6 * 7)'
./target/release/ejs ejs/examples/stream.mjs
./target/release/ejs
```

The first example prints `42`. The second aggregates transactions from an
async generator. The last opens the interactive shell. Press Ctrl-C to
interrupt a running script and Ctrl-D to quit.

The [CLI guide](ejs/README.md) covers installation, file imports, and REPL
behavior. The shell can load local files. Only run scripts you trust.

## Pause and resume from Rust

This example gives a loop 200 units of work, takes a snapshot, and resumes
it in a fresh memory region. The loop needs no explicit yield points.

```rust
use emplace_js::{Interpreter, StepStatus};

fn main() {
    let mut memory = vec![0; 64 * 1024];
    let mut vm = Interpreter::new(&mut memory).unwrap();
    vm.start_module("while (true) {}").unwrap();
    assert_eq!(vm.step(200), StepStatus::BudgetExhausted);

    let mut image = vec![0; vm.snapshot_size()];
    vm.capture(&mut image).unwrap();

    let mut destination = vec![0; 64 * 1024];
    let mut resumed = Interpreter::restore(&mut destination, &image).unwrap();
    assert_eq!(resumed.step(200), StepStatus::BudgetExhausted);
}
```

Work units measure logical progress. Individual native steps can exceed the
remaining budget, so a tick has no hard wall-clock deadline. See
[native work accounting](docs/native-work.md) for examples.

- The host can replace an exhausted memory region and resume the pending operation.
- Incremental garbage collection can run between ticks on a background thread.
- Snapshots preserve suspended JavaScript and native call frames. Use trusted
  snapshots and the same interpreter version on both ends. See the
  [snapshot format](docs/snapshot.md) and [transfer tests](docs/target-validation.md).
- The interpreter supports `no_std`. The `ejs` binary uses the standard library.

## Compatibility

Host entries run as strict ES modules. The target is ECMAScript 2025 with
some exclusions, including `Intl`, shared memory, and legacy web features.
`String.prototype.substr` is available for compatibility with existing
packages. The formal Test262 scope still excludes Annex B.

The [recorded Test262 run](docs/test262.md) at `ef74055` passed 37,254 of
38,501 in-scope cases (96.76%). The report lists exclusions, failures, and
unverified cases. Regular expression lookbehind is supported, including
variable-length patterns, captures, and backreferences.
Use the [targeted recheck tool](tools/recheck-test262-script-failures.py)
to rerun historical script failures against a local build.

To compare the [examples](ejs/examples/) with Node.js, build the shell as
above and run `./ejs/examples/compare.sh ./target/release/ejs`. The
[npm smoke suite](tools/npm-smoke/) compares scenarios from fourteen pinned
packages against Node.js and tracks known host differences.

## Development

```sh
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
rustup target add wasm32v1-none
cargo check --no-default-features --target wasm32v1-none
```

See [REQUIREMENTS.md](REQUIREMENTS.md) for the design goals and release criteria.

## License

Emplace JS is licensed under the [MIT License](LICENSE). Unicode data is
covered by the [Unicode License](docs/unicode-license.txt).
