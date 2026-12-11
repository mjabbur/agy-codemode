# Codemode Benchmark Suite

Two-layer benchmark suite to quantify context-token, tool-call, and latency savings under full `cm run` adoption (`lib.*`, `lib.rw.*`, `lib.git.*`).

## Layer 1 — Deterministic 8-Scenario Payload Benchmark

Runs 8 realistic developer tasks side-by-side (native tools vs. `cm run`) against any real workspace:

```bash
# Against the antigravity multi-repo workspace
bun bench/codemode-bench.ts --workspace /home/mjabbur/dev/antigravity

# Against the octo multi-repo workspace (large Go codebase)
bun bench/codemode-bench.ts --workspace /home/mjabbur/dev/octo

# Machine-readable JSON output
bun bench/codemode-bench.ts --workspace /home/mjabbur/dev/octo --json
```

Scenarios measured:
- **S1:** Cold repo orientation (`ripwire --max-tokens=2000` vs `lib.rw.orient`)
- **S2:** Locate + open target function (`ripwire --for` + full file read vs `lib.rw.open`)
- **S3:** Blast radius (`ripwire --callers` + `--impact` vs `lib.rw.blast`)
- **S4:** Multi-file grep + inspect (`rg` + top-3 full file reads vs `lib.grepSummary` + `lib.grepContext`)
- **S5:** Large Markdown spec lookup (full doc read vs `lib.sections`)
- **S6:** Multi-repo git status + log (`2×N` git calls vs `lib.git.multiStatus`)
- **S7:** Multi-repo quality-delta gate (`N` raw `ripwire --quality-delta` vs `lib.rw.multiCheck`)
- **S8:** Batch refactor dry-run (`rg -l` + full file reads vs `lib.batchReplace` dry-run)

## Layer 2 — Real End-to-End A/B Transcript Benchmark

Measures true LLM token compounding (`turns`, `peakCtx`, `totalGrowth`, `avgDeltaPerTurn`, cumulative `input_tokens` + `cache_read_tokens` + `output_tokens`) across two fresh `agy` sessions:

1. **Session A (Baseline):** Temporarily run `agy plugin disable cm`, open a fresh `agy` session in `/home/mjabbur/dev/octo`, and run the 4 prompts below. Note the conversation ID.
2. **Session B (Full Codemode):** Run `agy plugin enable cm`, open a fresh `agy` session in `/home/mjabbur/dev/octo`, and run the exact same 4 prompts. Note the conversation ID.
3. **Compare transcripts:**
   ```bash
   bun bench/compare-ab.ts <baseline_conv_id> <codemode_conv_id>
   ```

### Standardized A/B Prompts (for `/home/mjabbur/dev/octo`)

1. **Multi-repo status & orientation:**
   > Check git status and latest commit across `repos/libai`, `repos/libagent`, `repos/octod`, and `repos/octo-cli`, and map the main subsystems of `repos/octod`.
2. **Trace a cross-module feature:**
   > Locate `ApplyReload` in `repos/octod`, inspect its implementation, and compute its callers and transitive blast radius.
3. **Spec + code cross-check:**
   > Read the `workflow` and `bbs` sections of `repos/octo-cli/docs/CLI_CONTRACT.md` and verify where `service_draining` is handled in `repos/octod`.
4. **Multi-repo quality gate:**
   > Run a quality-delta check across `repos/libai`, `repos/libagent`, `repos/octod`, and `repos/octo-cli` and report only repos with `gating > 0`.
