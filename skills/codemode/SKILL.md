---
name: codemode
description: >-
  Run compact ES2023 JavaScript scripts via the zero-MCP `cm run` CLI (Rust +
  QuickJS sandbox) with built-in `lib.*` FS/docs/grep/batch helpers, `lib.rw.*`
  Ripwire helpers (XML-legend-stripped), and `lib.git.*` read-only git helpers
  (4 KiB cap). Use for multi-file reads, filtered searches, Ripwire+FS pipelines,
  multi-repo git status, and mechanical refactors without context bloat.
---

# `cm` — Zero-MCP Codemode CLI (Rust + QuickJS)

Run synchronous ES2023 scripts inside an isolated QuickJS VM directly from the terminal sandbox — **no MCP, no `BypassSandbox`, no `await`, no `fs` global**. Always use workspace-relative paths.

```bash
# Multi-file slice formatted as raw unescaped text (default 4 KiB cap)
cm run 'return lib.text(lib.slices([{ path: "src/a.ts", start: 1, end: 20 }]))'

# Ripwire 1-shot locate + exact source slices
cm run 'return lib.rw.open("session recovery", "packages/core", { top: 2 })'

# Mechanical refactor (dry-run by default; pass --apply to commit)
cm run --apply 'return lib.batchReplace("src/**/*.ts", "oldName", "newName")'
```

Flags: `--workspace DIR` · `--apply` · `--verbose|-v` · `--max-output BYTES` (up to 32768) · `--timeout MS`.

## Reference Index (Consult Only What You Need)

- [Files, Markdown & Batch](references/files.md) — `lib.slices`, `lib.sections`, `lib.toc`, `lib.text`, `lib.batchReplace`
- [Text Search & Counts](references/search.md) — `lib.grepSummary`, `lib.grepCount`, `lib.multiGrep`, `lib.grepContext`
- [Ripwire Code Intelligence](references/ripwire.md) — `lib.rw.{orient,locate,open,inspect,blast,grep,connect,check,multiCheck}`
- [Read-Only Git](references/git.md) — `lib.git.{status,diffStat,diff,log,changedFiles,worktrees,multiStatus}`

Low-level `tools.*` (`readFile`, `glob`, `grep`, `writeFile`, `editFile`, `getStagedDiff`, `discardStaged`, `git.*`, `ripwire.*`) are also available when custom shaping is needed.
