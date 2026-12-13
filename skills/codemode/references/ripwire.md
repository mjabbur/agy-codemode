# Ripwire Code Intelligence (`lib.rw.*`)

XML legends and comments are stripped automatically. Default `path` is `"."`.

| Call | Return fields |
| --- | --- |
| `lib.rw.orient(path = ".", maxTokens = 2000, limit = 20)` | `{ files, symbols, edges, estTokens, top: [{ file, symbols }] }` |
| `lib.rw.locate(task, path = ".", limit = 15)` | `{ task, path, total, items: [{ sym, file, line, endLine, sig }] }` |
| `lib.rw.open(task, path = ".", { top = 3, maxLines = 80 })` | `{ task, path, totalLocated, opened: [{ sym, file, line, endLine, sig, text }] }` |
| `lib.rw.inspect(symbol, path = ".")` | `{ symbol, bodies: [{ name, kind, file, line, body, callees }] }` |
| `lib.rw.blast(symbol, path = ".", limit = 20)` | `{ symbol, directCallersCount, directCallers, reaches, impacted, importers }` |
| `lib.rw.grep(query, path = ".", limit = 15)` | `{ query, path, hits: [{ file, line, sym, text }] }` |
| `lib.rw.connect(symbols, path = ".")` | `{ symbols, path, output }` (2 to 16 symbol names, `--connect`) |
| `lib.rw.check(path = ".", symbols = [])` | `{ ok, exitCode, gating, regressions, editChecks }` |
| `lib.rw.multiCheck(dirs)` | `{ ok, totalGating, repos: [{ dir, ok, gating, regressionsCount }] }` |

```js
// Map -> Locate -> Open in one shot, or check connections between two symbols
return lib.rw.connect(["exec_git", "run_git_diff"], "repos/agy-codemode");
```
