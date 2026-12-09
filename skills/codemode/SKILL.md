---
name: codemode
description: >-
  Execute async JavaScript (ES2023) inside a native Rust + QuickJS sandbox
  (`cm` / MCP `cm_js`: `run`, `apply`, `discard`) with workspace filesystem
  tools, atomic staging, and full Ripwire code-graph integration. Use for
  multi-file reads, filtered searches, Ripwire+FS pipelines, and programmatic
  multi-file refactors — with strict output budgeting to avoid context bloat.
---

# `cm` — Codemode (Rust + QuickJS)

Run compact async JavaScript scripts locally inside an isolated QuickJS VM with strict heap limits (256 MiB), atomic timeout interruption, linear-time regex (`regex` crate), and atomic staging.

## When to Use `cm_js` vs. Native Tools

| Task | Best Tool | Why |
|---|---|---|
| Read & filter 2+ files, cross-file grep, Ripwire + FS pipelines | **`cm_js` (`run`)** | Filters in QuickJS; keeps raw file contents out of context. |
| Mechanical/programmatic refactor across 3+ files (renames, regex/loop transforms, bulk imports) | **`cm_js` (`run` → `apply`)** | One atomic batch instead of N tool turns. |
| Write new files or edit large code blocks (1–3 files) | **Native `edit_file` / `write_file`** | Avoids JS-string escaping overhead and extra tool turns for large new code. |
| Single short file read or single surgical edit | **Native `read_file` / `edit_file`** | Lower overhead, no JS wrapper needed. |

## Context-Budget Rules (Mandatory)

1. **Target `<= 2 KiB` output for read scripts:** `run` caps output at 8 KiB by default (`maxOutputBytes` up to 32 KiB), but hitting 8 KiB adds ~2.5k–3k tokens per call. Return structured summaries (paths, line numbers, signatures, counts, short excerpts) — never raw file slices.
2. **Don't echo full diffs unnecessarily:** `run` automatically prints a compact staged stat summary; call `tools.getStagedDiff()` only when you genuinely need to inspect the full unified diff.
3. **Apply or discard promptly:** Do not leave staged edits hanging across subsequent `run` calls.
4. **Plain ES2023 only:** No TypeScript type annotations inside `run`.

## Tools Available Inside `run`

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

## Example: Compact Multi-file Inspection

```javascript
const files = await tools.glob({ pattern: "src/**/*.rs" });
const hits = [];
for (const f of files) {
  const src = await tools.readFile({ path: f });
  const count = src.split("TODO").length - 1;
  if (count > 0) hits.push({ file: f, count });
}
return { scanned: files.length, hits: hits.slice(0, 20) };
```

After staging mechanical edits with `tools.editFile` / `tools.writeFile`, review the staged stat summary (or call `tools.getStagedDiff()` if needed) and call `apply` (or `discard`) immediately before running further `cm_js` scripts.
