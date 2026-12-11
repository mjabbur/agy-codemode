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

Run compact ES2023 scripts locally inside an isolated QuickJS VM (256 MiB heap, atomic timeout, linear-time regex, atomic staging) directly from the terminal sandbox — **no MCP server, no `BypassSandbox`**, workspace-scoped only (no `fs` global; use `lib.*` or `tools.*`).

```bash
# One-liner (dry-run by default; 4 KiB default output cap)
cm run 'return lib.rw.open("session recovery", "repos/octod", { top: 2 })'

# Multi-repo read-only git status + last commit in 1 call
cm run 'return lib.git.multiStatus(["repos/libai", "repos/octod"])'

# Read only matching sections of a large Markdown spec
cm run 'return lib.sections("docs/CLI_CONTRACT.md", /workflow|bbs/i)'

# Mechanical refactor (dry-run first, then --apply)
cm run --apply 'return lib.batchReplace("src/**/*.ts", "oldName", "newName")'

# Optional flags: --workspace|--cwd DIR | --max-output BYTES (up to 32768) | --timeout MS
```

## Core Idiom: Map → Locate → Open Exact Slice

1. **Map (1x per session):** `cm run 'return lib.rw.orient("path")'` (`maxTokens=2000`).
2. **Locate + Open in 1 shot:** `cm run 'return lib.rw.open("symbol or task", "path", { top: 3, maxLines: 80 })'` — runs Pass 1 (`--signatures-only`) and opens only the exact `line..endLine` slices.
3. **Or 2-step:** `lib.rw.locate("task", "path")` → open ranges via `lib.slices(...)` or native `read_file` (`StartLine`/`EndLine`) when preparing an `edit_file`.

## Built-in Standard Library (`lib.*`, `lib.rw.*`, `lib.git.*`)

### Filesystem, Markdown Docs, Search & Batch (`lib.*`)
- `lib.read(path, { start?, end? })` / `lib.readFile(...)` — read file or line range.
- `lib.readJson(path)` — read and parse a workspace JSON file.
- `lib.glob(patternOrDir, { cwd?, maxDepth?, limit? })` / `lib.listFiles(...)` — list files (plain dir auto-expands to `**/*`).
- `lib.tree(dir = ".", { maxDepth = 3, limit = 120 })` — compact bounded directory tree.
- `lib.toc(path)` / `lib.sections(path, headingQuery, { maxSections = 3, maxLines = 120 })` — Markdown outline and targeted section reader (skips code fences).
- `lib.slices([{ path|file, start|startLine?, end|endLine? }, ...])` or `lib.slices(path, start, end)` — numbered line ranges.
- `lib.aroundLine(path, line, radius = 15)` — numbered window around a line.
- `lib.grepSummary(query, { path?, isRegex?, maxFiles = 15 })` (also accepts `(dir, query, opts)`).
- `lib.grepContext(query, { path?, isRegex?, radius = 3, maxHits = 10 })` (also accepts `(dir, query, opts)`).
- `lib.scanFiles(pattern, (content, file) => result, { cwd?, limit = 20 })` — glob + read + filter.
- `lib.batchReplace(pattern, from, to, { cwd?, isRegex?, maxFiles = 50 })` — staged multi-file replacement (`--apply` to commit).

### Ripwire Code Intelligence (`lib.rw.*`) — XML Legends Stripped
- `lib.rw.orient(path = ".", maxTokens = 2000, limit = 20)` — bounded PageRank map.
- `lib.rw.locate(task, path = ".", limit = 15)` — Pass 1 (`--signatures-only`) ranked signatures (also accepts `(dir, task, opts)`).
- `lib.rw.open(task, path = ".", { top = 3, maxLines = 80 })` — 1-shot locate + exact source slices.
- `lib.rw.inspect(symbol, path = ".")` — Pass 2 (`--expand`) full body + callees.
- `lib.rw.blast(symbol, path = ".", limit = 20)` — 1-hop `callers` + transitive `impact` + importers.
- `lib.rw.grep(query, path = ".", limit = 15)` — search with enclosing symbols (also accepts `(dir, query, opts)`).
- `lib.rw.check(path = ".", symbols = [])` — post-edit gate (`qualityDelta` + `editCheck`).
- `lib.rw.multiCheck(dirs)` — batch `qualityDelta` across multiple repo directories.

### Read-Only Git (`lib.git.*`) — Uses `--no-optional-locks`
- `lib.git.status(dir = ".")` — `{ branch, clean, staged, unstaged, untracked, files }`.
- `lib.git.diffStat(dir = ".", { staged?, ref? })` — `{ empty, summary, lines }`.
- `lib.git.log(dir = ".", limit = 10)` — `{ commits: [{ hash, date, subject }] }`.
- `lib.git.changedFiles(dir = ".", { staged?, ref? })` — `{ files: [{ status, path }] }`.
- `lib.git.multiStatus(dirs, { log = 1 })` — status + recent commit(s) across multiple repos in one call.

## Low-Level `tools.*`
- FS/Staging: `tools.readFile`, `tools.glob`, `tools.grep`, `tools.writeFile`, `tools.editFile`, `tools.getStagedDiff`, `tools.discardStaged`
- Git (read-only): `tools.git.{status,diffStat,log,changedFiles}`
- Ripwire: `tools.ripwire.{map,for,callers,callees,uses,impact,around,expand,defs,grep,editCheck,qualityDelta}`
- Output: `return <value>`, `console.log(...)`, `text(...)` (plain ES2023; default cap 4 KiB).
