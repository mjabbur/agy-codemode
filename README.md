# agy-codemode (`cm`)

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Architecture: CLI-First](https://img.shields.io/badge/architecture-CLI--first%20(zero%20MCP)-indigo.svg)](https://antigravity.google)
[![Runtime: Rust + QuickJS](https://img.shields.io/badge/runtime-Rust%20%2B%20QuickJS-orange.svg)](https://github.com/mjabbur/agy-codemode)

Native zero-MCP Rust + QuickJS (`rquickjs`) CLI (`cm run`) and [Google Antigravity](https://antigravity.google) plugin (`cm`) with built-in `lib.*` FS/search/batch helpers, `lib.rw.*` Ripwire code-intelligence helpers, and `lib.git.*` read-only git helpers for token-efficient multi-file exploration and atomic mechanical refactors.

## Highlights

- **Single native binary (`cm`)**: ~2.8 MB release build, ~2–5 ms startup, ~8–12 MB resident RAM per session, zero Node/Bun/Python host dependency.
- **Hardened QuickJS sandbox**: ES2023 + `async/await`, 256 MiB heap limit, atomic interrupt handler for infinite loops, immediate stalled-promise detection, and Levenshtein typo suggestions on `tools.*`.
- **Security & `PathPolicy`**: strict workspace containment (case-sensitive on POSIX, Win32 device/ADS/8.3 guards under `cfg(windows)`), symlink escape prevention, `.git`/`.ssh`/`.aws` and secret file (`.env*`, `*.pem`, `*.key`, `id_rsa*`) blocking.
- **Fast, ReDoS-immune FS tools**: `readFile` (byte offset/limit or `startLine`/`endLine`), `glob` (`ignore` + `globset`), `grep` (linear-time `regex` crate).
- **Atomic staging-first writes**: `writeFile`, `editFile`, `getStagedDiff` (`similar` unified diff), `apply` (atomic temp+rename with rollback and POSIX permission preservation), and `discard`.
- **Built-in `lib.*`, `lib.rw.*`, and `lib.git.*` stdlib**:
  - `lib.*`: `slices`, `aroundLine`, `grepSummary`, `grepCount`, `multiGrep`, `grepContext`, `sections`, `toc`, `tree`, `scanFiles`, `batchReplace`.
  - `lib.rw.*`: Ripwire two-pass & gate helpers (`orient`, `open`, `locate`, `inspect`, `blast`, `connect`, `grep`, `check`, `multiCheck`) that strip XML legend comments automatically.
  - `lib.git.*`: read-only git helpers (`status`, `diffStat`, `diff`, `worktrees`, `log`, `multiStatus`).
- **Bounded output**: 4 KiB default output cap on `run` (`--max-output` up to 32 KiB) to prevent context bloat.

## Installation

### 1. Install the Antigravity Plugin

```bash
agy plugin install https://github.com/mjabbur/agy-codemode
```

### 2. Build & Install the `cm` Binary

Requires a Rust toolchain (edition 2024; see [`mise.toml`](mise.toml)):

```bash
git clone https://github.com/mjabbur/agy-codemode.git
cd agy-codemode
cargo build --release
install -m 0755 target/release/cm ~/.local/bin/cm
```

Ensure `~/.local/bin` is on your `PATH`.

> [!NOTE]
> `lib.rw.*` helpers invoke the `ripwire` CLI when available (for example via [`agy-ripwire`](https://github.com/mjabbur/agy-ripwire)). All `lib.*` and `lib.git.*` helpers work standalone without Ripwire.

## CLI Usage

```bash
# Run a one-shot JS script locally (4 KiB default output cap)
cm run --workspace /path/to/repo 'return lib.rw.orient()'

# Multi-line script via stdin + apply staged edits atomically
cm run --apply - <<'EOF'
return lib.batchReplace("src/**/*.rs", "old_fn", "new_fn");
EOF

# Inspect git status across multiple repositories in one call
cm run 'return lib.git.multiStatus(["repos/a", "repos/b"])'

# Optional flags: --max-output BYTES | --timeout MS
```

## Testing & Validation

```bash
# Run the Rust test suite
cargo test

# Validate the Antigravity plugin manifest strictly
agy plugin validate --strict .
```

See [`bench/README.md`](bench/README.md) for the optional benchmark suite.

## License

Licensed under the [MIT](LICENSE) License. Copyright (c) 2026 Marlon Jabbur.
