# Codemode Usage Policy (`cm` / `cm_js`)

> **Priority:** High for multi-file exploration, structural queries combined with filtering, and mechanical batch refactors.

## 1. When to Use `cm_js` (`run`) vs. Native Tools

Prefer `cm_js` (`run`) over sequential `read_file` / `run_command` loops for:
1. **Multi-file reading or filtering (2+ files):** read, slice, regex-filter, or aggregate in QuickJS and return a compact summary (`<= 2 KiB` target; never dump raw files into context).
2. **Ripwire + FS composition:** combine `tools.ripwire.*` with `tools.readFile` / `tools.grep` in a single turn.
3. **Mechanical/programmatic refactors (3+ files):** small or regex/loop-driven edits staged atomically and applied immediately (`apply` / `discard`).

**Prefer native `edit_file` / `write_file`** for authoring new files or editing large code blocks (1–3 files) to avoid JS-string escaping overhead and extra tool turns. Never leave staged edits pending across subsequent `run` calls.

## 2. Mandatory Rules

- **Plain ES2023:** no TypeScript type annotations inside `run`.
- **Compact summaries (`<= 2 KiB` target, 8 KiB hard cap):** filter and aggregate inside the script.
- **Staging-first:** `run` returns a compact staged stat summary; call `tools.getStagedDiff()` only when full diff inspection is needed, then `apply` or `discard`.
- **Ripwire-first harmonized:** calling `tools.ripwire.*` inside `run` satisfies the Ripwire-first rule for source code analysis.

## 3. Quick Tool Signatures

- FS: `readFile({ path, startLine?, endLine? } | path)`, `glob({ pattern, cwd?, ignore? } | pattern)`, `grep({ query, path?, isRegex?, maxResults? } | query)`
- Staging: `writeFile({ path, content })`, `editFile({ path, oldText, newText })`, `getStagedDiff()`, `discardStaged()`
- Ripwire: `ripwire.map({ path? })`, `ripwire.for({ task, path? })`, `ripwire.grep({ query, path? })`, `ripwire.{callers,callees,uses,impact,around,expand,defs,editCheck}({ symbol, path? })`, `ripwire.qualityDelta({ path? })`
