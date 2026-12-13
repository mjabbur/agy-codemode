# Text Search & Counts (`lib.*`)

All search helpers accept `(query, opts)` or `(dir, query, opts)`. Pass a `RegExp` literal (`/foo|bar/i`) or `{ isRegex: true }` for regex; strings default to case-sensitive literals.

| Call | Return fields |
| --- | --- |
| `lib.grepSummary(query, { path?, isRegex?, caseSensitive?, maxFiles = 15, maxPerFile = 3, maxResults = 200 })` | `{ query, totalHits, totalFiles, truncated, files: [{ file, count, samples: [{ line, text }] }] }` |
| `lib.grepCount(query, { path?, isRegex?, caseSensitive?, maxResults = 1000 })` | `{ query, count, files, truncated }` |
| `lib.multiGrep(queries, { path?, isRegex?, caseSensitive?, maxFiles?, maxPerFile?, maxResults? })` | Array of `grepSummary` results (one per query) |
| `lib.grepContext(query, { path?, isRegex?, radius = 3, maxHits = 10 })` | Array of `{ file, line, snippet }` |

Check `.truncated`: when `true`, the result hit `maxResults`, skipped an oversized file (>2 MiB), or omitted files beyond `maxFiles` — treat counts as lower bounds.

```js
// Count and sample multiple patterns in one call
return lib.multiGrep(["TODO", /FIXME|HACK/i], { path: "src", maxPerFile: 2 })
  .map(r => ({ q: r.query, hits: r.totalHits, truncated: r.truncated, top: r.files.slice(0, 3) }));
```
