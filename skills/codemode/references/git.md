# Read-Only Git (`lib.git.*`)

All operations run with `--no-optional-locks`, `--literal-pathspecs`, isolated config, and `GIT_CEILING_DIRECTORIES` bounded to the workspace. Default `dir` is `"."`.

| Call | Return fields |
| --- | --- |
| `lib.git.status(dir)` | `{ branch, clean, staged, unstaged, untracked, files, truncated? }` |
| `lib.git.diffStat(dir, { staged?, ref? })` | `{ empty, summary, lines, truncated? }` |
| `lib.git.diff(dir, { staged?, ref?, paths? })` | `{ empty, diff, truncated }` (policy-checked; denies protected files like `.env`) |
| `lib.git.log(dir, limit = 10)` | `{ commits: [{ hash, date, subject }], truncated? }` |
| `lib.git.changedFiles(dir, { staged?, ref? })` | `{ files: [{ status, path }], truncated? }` |
| `lib.git.worktrees(dir)` | `{ worktrees: [{ path, head, branch, bare, locked, prunable }], truncated? }` |
| `lib.git.multiStatus(dirs, { log = 1 })` | Array of `{ dir, branch, clean, staged, unstaged, untracked, recent? }` |

```js
// Inspect worktrees and staged diff for specific files
return {
  wts: lib.git.worktrees("repos/agy-codemode").worktrees.map(w => [w.branch, w.path]),
  diff: lib.git.diff("repos/agy-codemode", { staged: true, paths: ["src/tools/git.rs"] }),
};
```
