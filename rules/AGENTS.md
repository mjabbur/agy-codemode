# Codemode Usage Policy (`cm` CLI — Zero-MCP)

> **Priority:** High for multi-file exploration, Ripwire queries (XML-stripped), read-only git inspection, and mechanical batch refactors. Runs inside the terminal sandbox (`cm run ...`, no `BypassSandbox`, workspace-scoped only).

## 1. When to Use `cm run` vs. Native Tools

Prefer `cm run` (built-in `lib.*`, `lib.rw.*`, `lib.git.*`; 4 KiB default cap) over sequential `read_file` / raw `ripwire` / multi-repo `git status` loops for:
1. **Multi-file / docs reading & grouped search (2+ files):** `lib.slices`, `lib.aroundLine`, `lib.grepSummary`, `lib.grepCount`, `lib.multiGrep`, `lib.grepContext`, `lib.sections`, `lib.toc`, `lib.tree`, `lib.readJson`.
2. **Ripwire code intelligence (Map → Locate → Open Exact Slice):** `lib.rw.orient()` (1x), `lib.rw.open(task, dir)` (1-shot locate + slice) or `lib.rw.locate()` / `lib.rw.grep()`, `lib.rw.blast()` / `lib.rw.connect([a,b])`, `lib.rw.check()` / `lib.rw.multiCheck(dirs)` after edits.
3. **Read-only git across 1+ repos:** `lib.git.status(dir)`, `lib.git.diffStat(dir)`, `lib.git.diff(dir, opts)`, `lib.git.worktrees(dir)`, `lib.git.log(dir, n)`, `lib.git.multiStatus(dirs)`.
4. **Mechanical multi-file refactors (3+ files):** `cm run --apply 'return lib.batchReplace(...)'` (dry-run without `--apply`).

**Quick signatures (plain ES2023, no TypeScript, no `fs` global — use `lib.*`/`tools.*`):**
- `lib.text(lib.slices(...))` (raw unescaped text) · `lib.slices([{path, start, end}])` or `lib.slices(path, start, end)` · `lib.read(path)` · `lib.readJson(path)` · `lib.glob(dirOrPattern, {maxDepth})` · `lib.toc(md)` · `lib.sections(md, /heading/i)`
- `lib.grepSummary(query, {path})` or `(dir, query)` · `lib.rw.open(task, dir, {top:3, maxLines:80})` · `lib.git.multiStatus(["repos/a","repos/b"])`

**Prefer native `edit_file` / `write_file`** for authoring new files or editing large code blocks (1–3 files).
