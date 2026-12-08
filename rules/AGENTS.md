# Codemode Usage Policy (`cm` / `cm_js`)

> **Priority:** High for multi-file exploration, structural queries combined with filtering, and batch refactors.

## 1. When to Prefer `cm_js` (`run`)

Use the `cm_js` MCP tool `run` instead of sequential `read_file` / `edit_file` / `run_command` loops whenever a task involves:
1. **Multi-file reading or filtering (2+ files):** read, slice, regex-filter, or aggregate in QuickJS and return only the compact summary (never dump full files into conversation context).
2. **Ripwire + FS composition:** combine `tools.ripwire.{map,for,callers,callees,uses,impact,around,expand,defs,grep,editCheck,qualityDelta}` with `tools.readFile` / `tools.grep` in a single turn.
3. **Coordinated multi-file edits (2+ files):** stage all edits with `tools.editFile` / `tools.writeFile`, inspect the unified diff, then call `apply` (or `discard`).

For a single short file read or single surgical edit, native tools (`read_file`, `edit_file`) remain fine.

## 2. Mandatory Rules

- **Write plain modern JavaScript (ES2023):** do **not** write TypeScript type annotations inside `run`.
- **Return compact summaries:** `run` enforces an 8 KiB default output cap; filter and aggregate inside the script.
- **Staging-first:** `tools.writeFile` and `tools.editFile` never touch disk until you explicitly call `apply` after reviewing the diff.
- **Harmonized with Ripwire CLI:** calling `tools.ripwire.*` inside `run` satisfies the Ripwire-first rule for source code analysis.

## 3. Quick Tool Signatures

- FS: `readFile({ path, startLine?, endLine? } | path)`, `glob({ pattern, cwd?, ignore? } | pattern)`, `grep({ query, path?, isRegex?, maxResults? } | query)`
- Staging: `writeFile({ path, content })`, `editFile({ path, oldText, newText })`, `getStagedDiff()`, `discardStaged()`
- Ripwire: `ripwire.map({ path? })`, `ripwire.for({ task, path? })`, `ripwire.grep({ query, path? })`, `ripwire.{callers,callees,uses,impact,around,expand,defs,editCheck}({ symbol, path? })`, `ripwire.qualityDelta({ path? })`
