---
name: codemode
description: >-
  Run compact ES2023 JavaScript scripts via the zero-MCP `cm run` CLI (Rust +
  QuickJS sandbox) with built-in `lib.*` FS/grep/batch helpers and `lib.rw.*`
  Ripwire code-intelligence helpers (two-pass, XML-legend-stripped, 4 KiB cap).
  Use for multi-file reads, filtered searches, Ripwire+FS pipelines, and
  mechanical multi-file refactors without context bloat.
---

# `cm` — Zero-MCP Codemode CLI (Rust + QuickJS)

Run compact async ES2023 scripts locally inside an isolated QuickJS VM (256 MiB heap limit, atomic timeout, linear-time regex, atomic staging) directly from the terminal sandbox — **no MCP server, no `BypassSandbox`**.

```bash
# One-liner (dry-run by default; 4 KiB default output cap)
cm run 'return lib.rw.locate("session recovery", "repos/octod")'

# Multi-line script via stdin
cm run - <<'EOF'
return lib.grepSummary("allowlist", { path: "repos/octod" });
EOF

# Mechanical refactor (dry-run first, then --apply)
cm run --apply 'return lib.batchReplace("src/**/*.ts", "oldName", "newName")'

# Optional flags: --workspace DIR | --max-output BYTES (up to 32768) | --timeout MS
```

## Core Idiom: Map → Locate → Open Exact Slice

Never read whole source files blindly and never dump raw Ripwire XML. Follow this 3-step loop:

1. **Map (once per session):** `cm run 'return lib.rw.orient("path")'` — get the bounded topological map (`maxTokens=2000`).
2. **Locate (signatures + line numbers):** `cm run 'return lib.rw.locate("symbol or task", "path")'` — get exact `{ file, line, endLine, sig }`.
3. **Open directly at the exact range:** open only `line..endLine` with `lib.slices(...)` / `lib.aroundLine(...)`, or native `read_file` with `StartLine`/`EndLine` when preparing an `edit_file`.

You can also chain steps 2 + 3 in a single sandboxed call:

```bash
cm run - <<'EOF'
const loc = lib.rw.locate("handleRecovery", "repos/octod", 3);
const top = loc.items[0];
return {
  matches: loc.items,
  slice: top ? lib.slices([{ path: top.file, start: top.line, end: top.endLine || top.line + 60 }]) : null,
};
EOF
```

## When to Use `cm run` vs. Native Tools

| Task | Best Tool | Why |
|---|---|---|
| Read & filter 2+ files, grouped grep, Ripwire + FS pipelines | **`cm run` (`lib.*` / `lib.rw.*`)** | Filters in QuickJS; strips ~500-tok Ripwire XML legends; 4 KiB cap. |
| Mechanical/programmatic refactor across 3+ files | **`cm run --apply` (`lib.batchReplace`)** | One atomic batch instead of N tool turns. |
| Author new files or edit large code blocks (1–3 files) | **Native `edit_file` / `write_file`** | Avoids JS-string escaping overhead for large new code. |
| Single short file read or single surgical edit | **Native `read_file` / `edit_file`** | Direct, minimal overhead. |

## Built-in Standard Library (`lib.*` and `lib.rw.*`)

Always prefer `lib.*` and `lib.rw.*` over hand-writing `Promise.all` / `split("\n").slice` / XML-parsing boilerplate.

### Filesystem, Search & Batch (`lib.*`)
- `lib.slices([{ path, start?, end? }, ...])` — read multiple line ranges with `lineNum: text`.
- `lib.aroundLine(path, line, radius = 15)` — extract a numbered window around a specific line.
- `lib.grepSummary(query, { path?, isRegex?, maxFiles = 15, maxPerFile = 3 })` — group matches by file with counts + short samples.
- `lib.grepContext(query, { path?, isRegex?, radius = 3, maxHits = 10 })` — matches with `±radius` lines of numbered context.
- `lib.scanFiles(pattern, (content, file) => result, { cwd?, limit = 20 })` — glob + read + filter/aggregate with cap.
- `lib.batchReplace(pattern, from, to, { cwd?, isRegex?, maxFiles = 50 })` — mechanical multi-file replacement via staging (dry-run without `--apply`).

### Ripwire Code Intelligence (`lib.rw.*`) — XML Legends Stripped Automatically
- `lib.rw.orient(path = ".", maxTokens = 2000, limit = 20)` — bounded PageRank map (never dumps `--top-k=200`).
- `lib.rw.locate(task, path = ".", limit = 15)` — Pass 1 (`--signatures-only`): ranked symbol signatures without bodies.
- `lib.rw.inspect(symbol, path = ".")` — Pass 2 (`--expand`): full body + callees without XML legend comments.
- `lib.rw.blast(symbol, path = ".", limit = 20)` — combined 1-hop `callers` + transitive `impact` + importers.
- `lib.rw.grep(query, path = ".", limit = 15)` — literal/regex search enriched with enclosing symbols.
- `lib.rw.check(path = ".", symbols = [])` — post-edit gate (`qualityDelta` + `editCheck` per modified symbol; returns `{ ok, exitCode, gating, regressions, editChecks }`).

## Low-Level `tools.*` (Available When Needed)
- FS/Staging: `tools.readFile`, `tools.glob`, `tools.grep`, `tools.writeFile`, `tools.editFile`, `tools.getStagedDiff`, `tools.discardStaged`
- Ripwire: `tools.ripwire.{map,for,callers,callees,uses,impact,around,expand,defs,grep,editCheck,qualityDelta}`
- Output: `return <value>`, `console.log(...)`, `text(...)` (plain ES2023 — no TypeScript annotations; default cap 4 KiB).
