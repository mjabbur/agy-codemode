# Codemode Usage Policy (`cm` CLI — Zero-MCP)

> **Priority:** High for multi-file exploration, Ripwire queries (XML-stripped), and mechanical batch refactors. Runs inside the terminal sandbox (`cm run ...`, no `BypassSandbox`).

## 1. When to Use `cm run` vs. Native Tools

Prefer `cm run` (with built-in `lib.*` and `lib.rw.*`, 4 KiB default cap) over sequential `read_file` / raw `ripwire` dumps for:
1. **Multi-file reading or grouped search (2+ files):** `lib.slices`, `lib.aroundLine`, `lib.grepSummary`, `lib.grepContext`, `lib.scanFiles` (target `<= 2 KiB` summary).
2. **Ripwire code intelligence (Map → Locate → Open Exact Slice):** start with `lib.rw.orient()` (1x), find exact `file:line..endLine` via `lib.rw.locate()` / `lib.rw.grep()`, then open only that exact range via `lib.slices()` / `lib.aroundLine()` or `read_file` (`StartLine`/`EndLine`) — satisfies the Ripwire-first rule while cutting ~40–60% of XML boilerplate tokens. Use `lib.rw.blast()` before refactors and `lib.rw.check()` after edits.
3. **Mechanical multi-file refactors (3+ files):** `cm run --apply 'return lib.batchReplace(...)'` (dry-run without `--apply`).

**Prefer native `edit_file` / `write_file`** for authoring new files or editing large code blocks (1–3 files). Write plain ES2023 (no TypeScript types) inside `cm run`.
