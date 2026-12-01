# Native work chunks

`Math.max`, `Math.min`, and `Math.hypot` process up to 1,024 numeric
operands in a step. Evaluation charges one unit per operand or one unit
for an empty call. Strings and boxed strings use the incremental numeric
parser, with one unit per conversion step. The native frame saves the
argument cursor, accumulator, and any active string conversion.

The release-mode calibration is available through Cargo.

```sh
cargo test --release intrinsic::tests::calibrate_variadic_chunk -- --ignored --nocapture
```

An x86-64 run averaged 4.6 µs for a full `max` chunk and 5.1 µs for a
full `hypot` chunk with warm operands. The runtime uses logical work units
for accounting.
