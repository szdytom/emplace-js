# TypeScript module graph fixture

Regenerate the JavaScript used by the Rust integration test with TypeScript
5.9.3 from the repository root.

```sh
npx --yes --package typescript@5.9.3 tsc --target es2022 --module es2022 \
  --outDir tests/fixtures/module-graph/emitted tests/fixtures/module-graph/entry.ts
```
