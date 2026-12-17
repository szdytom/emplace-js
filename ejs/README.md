# ejs

Run `cargo run --release --bin ejs` at the repository root to start the
Emplace JS shell. Use `cargo install --path ejs` to install it on your PATH.

```sh
ejs -p 'await Promise.resolve(6 * 7)'
ejs -e 'console.log("hello", [1, 2, 3])'
ejs ejs/tests/fixtures/main.js
echo 'print(Date.now())' | ejs
```

With a terminal, enter one expression or statement group per line.
Use the arrow keys for history, Ctrl-C to interrupt, and Ctrl-D or
`.exit` to quit. Use `-i` to force this mode with redirected input.

```text
ejs> let x = 40
undefined
ejs> let x
Uncaught SyntaxError: Identifier 'x' has already been declared
ejs> function next() { return ++x; }
undefined
ejs> next()
41
ejs> next()
42
```

For syntax errors the shell shows the line and column, a caret, and a
short explanation when the parser can identify the cause. For errors
in imported modules the location includes the file path.

```text
ejs> const a
SyntaxError at 1:8: missing initializer in const declaration
const a
       ^
ejs> const a = 42
undefined
ejs> a
42
```

Top-level lexical declarations persist across submissions. Reusing a
`let`, `const`, or `class` name at the top level fails before the new code
runs. Expressions print their value and successful statement groups print
`undefined`. An uncaught error or interruption rolls
the VM back to the last successful submission. Output already printed
stays on screen.

Scripts run as strict ES modules with a 64 MiB interpreter heap.
Imports resolve as local files relative to the importing module, or to
the current directory for shell input. Only run trusted code, since
imports can read files accessible to this process. The shell provides
`print` and `console.log` and has no Node.js module resolution.
