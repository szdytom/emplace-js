# Native work chunks

`Math.max` and `Math.min` process up to 1,024 primitive operands in a step.
The saved native frame holds the next argument and the running result.
Evaluation charges one work unit per operand or one unit for an empty
call. The host may observe a budget pause after a whole chunk has run.

The release-mode calibration is available through Cargo.

```sh
cargo test --release intrinsic::tests::calibrate_variadic_chunk -- --ignored --nocapture
```

An x86-64 run on an Intel Xeon Gold 5315Y averaged about 4.8 µs for a
full chunk with warm operands. This measures the scan and helps select
the chunk size. The runtime uses the logical operand count for accounting.
