---
name: codemode
description: >-
  Execute async JavaScript (ES2023) inside a native Rust + QuickJS sandbox
  (`agy-codemode`) with workspace filesystem tools, atomic staging, and full
  Ripwire code-graph integration. Use for multi-file reads, filtered searches,
  Ripwire+FS pipelines, and atomic batch refactors.
---

# `agy-codemode` (Rust + QuickJS)

Run compact async JavaScript scripts locally inside an isolated QuickJS VM with strict heap limits (256 MiB), atomic timeout interruption, linear-time regex (`regex` crate), and atomic staging.

## Tools Available Inside `codemode_run`

Both flat (`tools["ripwire.map"]`) and namespaced (`tools.ripwire.map`) forms work.

### Filesystem & Staging
- `await tools.readFile({ path, offset?, limit?, startLine?, endLine? })`
- `await tools.glob({ pattern, cwd?, ignore? })`
- `await tools.grep({ query, path?, isRegex?, caseSensitive?, maxResults? })`
- `await tools.writeFile({ path, content })` *(stages in memory)*
- `await tools.editFile({ path, oldText, newText })` *(exact unique match, stages in memory)*
- `await tools.getStagedDiff()`
- `await tools.discardStaged()`

### Ripwire Code Intelligence
- `await tools.ripwire.map({ path?, topK?, maxTokens?, json? })`
- `await tools.ripwire.for({ task, path?, signaturesOnly?, json? })`
- `await tools.ripwire.callers({ symbol, path? })`
- `await tools.ripwire.callees({ symbol, path? })`
- `await tools.ripwire.uses({ symbol, path? })`
- `await tools.ripwire.impact({ symbol, path? })`
- `await tools.ripwire.around({ symbol, depth?, path? })`
- `await tools.ripwire.expand({ symbol, path? })`
- `await tools.ripwire.defs({ symbol, path? })`
- `await tools.ripwire.grep({ query, path? })`
- `await tools.ripwire.editCheck({ symbol, path? })`
- `await tools.ripwire.qualityDelta({ path? })` *(returns `{ exitCode, output }`)*

### Output Helpers
- `console.log(...)` / `text(...)` and `return <value>`.
- Output is capped at 8 KiB by default (`maxOutputBytes` up to 32 KiB). Always filter and aggregate inside the script.

## Example: Multi-file Inspection + Atomic Staging

```javascript
const files = await tools.glob({ pattern: "src/**/*.rs" });
const hits = [];
for (const f of files) {
  const src = await tools.readFile({ path: f });
  if (src.includes("TODO")) {
    hits.push({ file: f, count: src.split("TODO").length - 1 });
  }
}
return { scanned: files.length, hits };
```

After staging edits with `tools.editFile` / `tools.writeFile`, review the unified diff returned by `codemode_run` and call `codemode_apply` (or `codemode_discard`).
