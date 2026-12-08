# agy-codemode

Native Rust + QuickJS (`rquickjs`) MCP server and Antigravity plugin for token-efficient multi-file exploration, Ripwire code-graph composition, and atomic staging refactors.

## Highlights

- **Single native binary** (~6–8 MB release build, ~2–5 ms startup, ~8–12 MB resident RAM per session, zero Node/Bun/Python host dependency).
- **Hardened QuickJS sandbox**: ES2023 + `async/await`, 256 MiB heap limit, atomic interrupt handler for infinite loops, immediate stalled-promise detection, and Levenshtein typo suggestions on `tools.*`.
- **Security & PathPolicy**: strict workspace containment (case-sensitive on POSIX, Win32 device/ADS/8.3 guards under `cfg(windows)`), symlink escape prevention, `.git`/`.ssh`/`.aws` and secret file (`.env*`, `*.pem`, `*.key`, `id_rsa*`) blocking.
- **Fast, ReDoS-immune FS tools**: `readFile` (byte offset/limit or `startLine`/`endLine`), `glob` (`ignore` + `globset`), `grep` (linear-time `regex` crate).
- **Atomic Staging-first writes**: `writeFile`, `editFile`, `getStagedDiff` (`similar` unified diff), `codemode_apply` (atomic temp+rename with rollback and POSIX permission preservation), and `codemode_discard`.
- **Full Ripwire integration (12 verbs)**: `map`, `for`, `callers`, `callees`, `uses`, `impact`, `around`, `expand`, `defs`, `grep`, `editCheck`, `qualityDelta`.
- **Bounded output**: 8 KiB default output cap on `codemode_run` to prevent accidental context bloat.

## Build & Install

```bash
cargo build --release
install -m 0755 target/release/agy-codemode ~/.local/bin/agy-codemode
```

## CLI Usage

```bash
# Run as MCP stdio server (default)
agy-codemode mcp --workspace /path/to/repo

# Run a one-shot JS script locally
agy-codemode run --workspace /path/to/repo 'return (await tools.glob({ pattern: "**/*.rs" })).length;'
```
