# Native work chunks

## `Symbol.hasInstance`

`instanceof` fetches `Symbol.hasInstance` through ordinary property
semantics, validates the handler, invokes it with the constructor as `this`,
and coerces the result to boolean. `Function.prototype[Symbol.hasInstance]`
checks callable receivers, unwraps bound targets through `instanceof`, reads
`prototype`, and walks object prototypes while resuming across proxy
getPrototypeOf traps. Each property read, handler call, or prototype level is
one resumable step. State is retained in Kind 243 and resumed by opcode 241.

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

Number formatting handles one binary64 value per step. Evaluation charges
one unit for invocation and one unit per UTF-16 code unit produced. For
nondecimal formatting, binary64 bounds the integer part to 1,024 digits and
the fractional part to 1,074 digits. Power-of-two radices derive fractional
digits directly from the significand.

On an x86-64 Intel Xeon Gold 5315Y, a release build averaged 9.1 µs for the
largest finite value in radix 2, 8.8 µs in radix 3, and 1.3 µs for the
smallest positive subnormal in radix 2.

```sh
cargo test --release --lib calibrate_radix_conversion -- --ignored --nocapture
```

The URI functions process one character or preserved escape per step
and charge one work unit. Encoding a supplementary character writes
twelve ASCII bytes. Decoding one reads four percent escapes and writes
two UTF-16 code units.

On an x86-64 Intel Xeon Gold 5315Y, a release build measured 99th-percentile
step times of 282 ns for encoding and 360 ns for decoding 8,192
supplementary characters.

```sh
cargo test --release --lib calibrate_uri_steps -- --ignored --nocapture
```

String concatenation copies one source chunk of up to 35 bytes per work
unit, then links the immutable right operand in one step.
