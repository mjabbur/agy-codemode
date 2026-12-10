# agy-codemode (`cm`)

Native zero-MCP Rust + QuickJS (`rquickjs`) CLI (`cm run`) and Antigravity plugin (`cm`) with built-in `lib.*` FS/search/batch helpers and `lib.rw.*` Ripwire code-intelligence helpers for token-efficient multi-file exploration and atomic mechanical refactors.

## Highlights

- **Single native binary (`cm`)** (~2.8 MB release build, ~2–5 ms startup, ~8–12 MB resident RAM per session, zero Node/Bun/Python host dependency).
- **Hardened QuickJS sandbox**: ES2023 + `async/await`, 256 MiB heap limit, atomic interrupt handler for infinite loops, immediate stalled-promise detection, and Levenshtein typo suggestions on `tools.*`.
- **Security & PathPolicy**: strict workspace containment (case-sensitive on POSIX, Win32 device/ADS/8.3 guards under `cfg(windows)`), symlink escape prevention, `.git`/`.ssh`/`.aws` and secret file (`.env*`, `*.pem`, `*.key`, `id_rsa*`) blocking.
- **Fast, ReDoS-immune FS tools**: `readFile` (byte offset/limit or `startLine`/`endLine`), `glob` (`ignore` + `globset`), `grep` (linear-time `regex` crate).
- **Atomic Staging-first writes**: `writeFile`, `editFile`, `getStagedDiff` (`similar` unified diff), `apply` (atomic temp+rename with rollback and POSIX permission preservation), and `discard`.
- **Built-in `lib.*` & `lib.rw.*` stdlib**: `slices`, `aroundLine`, `grepSummary`, `grepContext`, `scanFiles`, `batchReplace`, plus Ripwire two-pass & gate helpers (`orient`, `locate`, `inspect`, `blast`, `grep`, `check`) that strip XML legend comments automatically.
- **Bounded output**: 4 KiB default output cap on `run` (`--max-output` up to 32 KiB) to prevent context bloat.

## Build & Install

```bash
cargo build --release
install -m 0755 target/release/cm ~/.local/bin/cm
```

## CLI Usage

```bash
# Run a one-shot JS script locally (4 KiB default output cap)
cm run --workspace /path/to/repo 'return lib.rw.orient()'

# Multi-line script via stdin + apply staged edits atomically
cm run --apply - <<'EOF'
return lib.batchReplace("src/**/*.rs", "old_fn", "new_fn");
EOF

# Optional flags: --max-output BYTES | --timeout MS
```
