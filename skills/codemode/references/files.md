# Files, Markdown & Batch (`lib.*`)

All calls are synchronous. Line numbers are 1-based and inclusive.

| Call | Return fields |
| --- | --- |
| `lib.read(path, { start?, end? })` | Raw string (alias: `lib.readFile`) |
| `lib.readJson(path)` | Parsed JSON value |
| `lib.glob(patternOrDir, { cwd?, maxDepth?, limit? })` | String array of workspace paths (alias: `lib.listFiles`) |
| `lib.tree(dir = ".", { maxDepth = 3, limit = 120 })` | `{ root, total, truncated, tree }` |
| `lib.toc(path)` | Array of `{ level, line, endLine, title }` (skips code fences, CRLF-safe) |
| `lib.sections(path, /query/i, { maxSections = 3, maxLines = 120, maxBytes? })` | `{ path, matched, truncated, sections: [{ title, level, start, end, truncated, text }] }` |
| `lib.slices([{ path, start, end }])` or `lib.slices(path, start, end)` | Array of `{ path, start, end, text }` (numbered lines) |
| `lib.aroundLine(path, line, radius = 15)` | `{ path, line, start, end, text }` |
| `lib.scanFiles(pattern, (src, file) => val, { cwd?, limit = 20 })` | `{ scanned, matched, truncated, results }` |
| `lib.batchReplace(pattern, from, to, { cwd?, isRegex?, maxFiles = 50 })` | `{ filesChanged, replacements, files }` (dry-run unless `--apply`) |
| `lib.text(value)` | Raw unescaped text string (formats slices/sections/strings cleanly) |

```js
// Read matching Markdown sections within a strict UTF-8 byte budget
const res = lib.sections("docs/SPEC.md", /workflow|bbs/i, { maxBytes: 2400 });
return lib.text(res.sections);
```
