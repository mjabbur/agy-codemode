use crate::security::{AccessMode, PathPolicy};
use crate::tools::{bool_arg, opt_str_arg, str_arg, u64_arg, CodemodeTool, ToolContext};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_RIPWIRE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RIPWIRE_OUTPUT: usize = 10 * 1024 * 1024; // 10 MiB

#[derive(Clone, Default)]
pub struct RipwireConfig {
    pub binary_path: Option<PathBuf>,
    pub timeout: Option<Duration>,
}

pub fn resolve_ripwire_binary(custom: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = custom {
        return p.exists().then(|| p.to_path_buf());
    }
    if let Ok(env_p) = std::env::var("RIPWIRE_PATH") {
        let p = PathBuf::from(env_p);
        if p.exists() {
            return Some(p);
        }
    }
    find_in_path("ripwire")
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    for dir in std::env::split_paths(&path_var) {
        for ext in exts {
            let candidate = dir.join(format!("{bin}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn validate_symbol(val: Option<&str>, field: &str) -> Result<String, String> {
    let s = val.ok_or_else(|| format!("parameter '{field}' is required and must be a string"))?;
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(format!("parameter '{field}' must not be empty"));
    }
    if trimmed.contains(['\r', '\n', '\0']) {
        return Err(format!(
            "invalid {field}: contains forbidden control characters"
        ));
    }
    Ok(trimmed.to_string())
}

fn resolve_target_dir(policy: &PathPolicy, target: Option<&str>) -> Result<PathBuf, String> {
    match target {
        Some(p) if !p.is_empty() => policy
            .resolve_path(p, AccessMode::Read)
            .map_err(|e| e.to_string()),
        _ => Ok(policy.workspace_root().to_path_buf()),
    }
}

struct ExecOutput {
    exit_code: i32,
    stdout: String,
    stderr: String,
}

fn run_ripwire(
    cli_args: &[String],
    cwd: &Path,
    ctx: &ToolContext,
    cfg: &RipwireConfig,
) -> Result<ExecOutput, String> {
    let binary = resolve_ripwire_binary(cfg.binary_path.as_deref()).ok_or_else(|| {
        "ripwire binary not found; set RIPWIRE_PATH or add 'ripwire' to PATH".to_string()
    })?;

    let mut child = Command::new(&binary)
        .args(cli_args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn ripwire: {e}"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = stdout_pipe {
            let _ = r.take((MAX_RIPWIRE_OUTPUT + 1) as u64).read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = stderr_pipe {
            let _ = r.take(256 * 1024).read_to_end(&mut buf);
        }
        buf
    });

    let timeout = cfg.timeout.unwrap_or(DEFAULT_RIPWIRE_TIMEOUT);
    let started = Instant::now();

    let status = loop {
        if ctx.is_cancelled() || started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err("ripwire execution timed out or was cancelled".to_string());
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(e) => {
                let _ = child.kill();
                return Err(format!("failed waiting for ripwire: {e}"));
            }
        }
    };

    let stdout_bytes = out_handle.join().unwrap_or_default();
    if stdout_bytes.len() > MAX_RIPWIRE_OUTPUT {
        return Err("ripwire output exceeded 10 MiB limit".to_string());
    }
    let stderr_bytes = err_handle.join().unwrap_or_default();

    Ok(ExecOutput {
        exit_code: status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
    })
}

fn parse_json_or_string(raw: String) -> Value {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            return v;
        }
    }
    Value::String(raw)
}

pub fn create_ripwire_tools(
    policy: Arc<PathPolicy>,
    config: RipwireConfig,
) -> Vec<Arc<dyn CodemodeTool>> {
    vec![
        Arc::new(RwTool {
            name: "ripwire.map",
            description: "Personalized PageRank codebase map of symbols and file relations.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Map,
        }),
        Arc::new(RwTool {
            name: "ripwire.for",
            description: "Task Lens: priority signatures and symbols for a natural-language task.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::For,
        }),
        Arc::new(RwTool {
            name: "ripwire.callers",
            description: "Direct 1-hop callers of a symbol.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Callers,
        }),
        Arc::new(RwTool {
            name: "ripwire.callees",
            description: "Direct 1-hop callees of a symbol.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Callees,
        }),
        Arc::new(RwTool {
            name: "ripwire.uses",
            description: "All reads, writes, imports, and calls of a symbol.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Uses,
        }),
        Arc::new(RwTool {
            name: "ripwire.impact",
            description: "Transitive blast radius and importing files for a symbol or path.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Impact,
        }),
        Arc::new(RwTool {
            name: "ripwire.around",
            description: "Local ego-graph around a symbol.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Around,
        }),
        Arc::new(RwTool {
            name: "ripwire.expand",
            description: "Full body and callee signatures of a named symbol.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Expand,
        }),
        Arc::new(RwTool {
            name: "ripwire.defs",
            description: "Disambiguate definitions of a symbol name across the codebase.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Defs,
        }),
        Arc::new(RwTool {
            name: "ripwire.grep",
            description: "Literal/regex search enriched with enclosing symbols.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Grep,
        }),
        Arc::new(RwTool {
            name: "ripwire.editCheck",
            description: "Check callers and contract compatibility after editing a symbol.",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::EditCheck,
        }),
        Arc::new(RwTool {
            name: "ripwire.connect",
            description: "Show call-graph connections among 2 to 16 symbol names (--connect).",
            policy: Arc::clone(&policy),
            config: config.clone(),
            kind: RwKind::Connect,
        }),
        Arc::new(RwTool {
            name: "ripwire.qualityDelta",
            description: "Measure code quality regressions vs HEAD (--quality-delta --legend=compact).",
            policy,
            config,
            kind: RwKind::QualityDelta,
        }),
    ]
}

#[derive(Clone, Copy)]
enum RwKind {
    Map,
    For,
    Callers,
    Callees,
    Uses,
    Impact,
    Around,
    Expand,
    Defs,
    Grep,
    Connect,
    EditCheck,
    QualityDelta,
}

fn parse_connect_symbols(args: &Value) -> Result<Vec<String>, String> {
    let arr = args
        .get("symbols")
        .and_then(Value::as_array)
        .ok_or_else(|| "parameter 'symbols' must be an array of 2 to 16 symbol names".to_string())?;
    if !(2..=16).contains(&arr.len()) {
        return Err("parameter 'symbols' must contain between 2 and 16 symbol names".to_string());
    }
    let mut symbols = Vec::with_capacity(arr.len());
    for item in arr {
        let sym = validate_symbol(item.as_str(), "symbols")?;
        if sym.contains(',') || symbols.contains(&sym) {
            return Err(format!("invalid or duplicate symbol '{sym}' in 'symbols'"));
        }
        symbols.push(sym);
    }
    Ok(symbols)
}

struct RwTool {
    name: &'static str,
    description: &'static str,
    policy: Arc<PathPolicy>,
    config: RipwireConfig,
    kind: RwKind,
}

impl CodemodeTool for RwTool {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        self.description
    }

    fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value, String> {
        let dir = resolve_target_dir(&self.policy, opt_str_arg(&args, &["path", "dir", "cwd"]))?;
        let mut cli = vec![dir.to_string_lossy().into_owned()];
        let mut want_json = true;

        let sym_arg = || validate_symbol(str_arg(&args, &["symbol", "name", "sym"]), "symbol");

        match self.kind {
            RwKind::Map => {
                let top_k = u64_arg(&args, &["topK", "top_k"]).unwrap_or(100);
                if top_k > 0 {
                    cli.push(format!("--top-k={top_k}"));
                }
                if let Some(mt) = u64_arg(&args, &["maxTokens", "max_tokens"]) {
                    if mt > 0 {
                        cli.push(format!("--max-tokens={mt}"));
                    }
                }
                want_json = bool_arg(&args, &["json"]).unwrap_or(true);
                if want_json {
                    cli.push("--json".to_string());
                }
            }
            RwKind::For => {
                let task = validate_symbol(str_arg(&args, &["task", "query"]), "task")?;
                cli.push(format!("--for={task}"));
                if bool_arg(&args, &["signaturesOnly", "signatures_only"]).unwrap_or(false) {
                    cli.push("--signatures-only".to_string());
                }
                want_json = bool_arg(&args, &["json"]).unwrap_or(true);
                if want_json {
                    cli.push("--json".to_string());
                }
            }
            RwKind::Callers => {
                cli.push(format!("--callers={}", sym_arg()?));
                cli.push("--json".to_string());
            }
            RwKind::Callees => {
                cli.push(format!("--callees={}", sym_arg()?));
                cli.push("--json".to_string());
            }
            RwKind::Uses => {
                cli.push(format!("--uses={}", sym_arg()?));
                cli.push("--json".to_string());
            }
            RwKind::Impact => {
                cli.push(format!("--impact={}", sym_arg()?));
                cli.push("--json".to_string());
            }
            RwKind::Around => {
                let depth = u64_arg(&args, &["depth"]).unwrap_or(1).clamp(1, 5);
                cli.push(format!("--around={}", sym_arg()?));
                cli.push(format!("--around-depth={depth}"));
                want_json = false;
            }
            RwKind::Expand => {
                cli.push(format!("--expand={}", sym_arg()?));
                want_json = false;
            }
            RwKind::Defs => {
                cli.push(format!("--defs={}", sym_arg()?));
                want_json = false;
            }
            RwKind::Grep => {
                let query = validate_symbol(
                    str_arg(&args, &["query", "pattern", "search", "text"]),
                    "query",
                )?;
                cli.push(format!("--grep={query}"));
                want_json = false;
            }
            RwKind::Connect => {
                let symbols = parse_connect_symbols(&args)?;
                cli.push(format!("--connect={}", symbols.join(",")));
                want_json = false;
            }
            RwKind::EditCheck => {
                cli.push(format!("--edit-check={}", sym_arg()?));
                want_json = false;
            }
            RwKind::QualityDelta => {
                cli.push("--quality-delta".to_string());
                cli.push("--legend=compact".to_string());
                let res = run_ripwire(&cli, self.policy.workspace_root(), ctx, &self.config)?;
                if res.stdout.trim().is_empty() && res.exit_code != 0 {
                    return Err(format!("ripwire --quality-delta failed: {}", res.stderr.trim()));
                }
                return Ok(json!({
                    "exitCode": res.exit_code,
                    "output": res.stdout,
                }));
            }
        }

        let res = run_ripwire(&cli, self.policy.workspace_root(), ctx, &self.config)?;
        if res.exit_code != 0 {
            if want_json {
                if let Ok(value) = serde_json::from_str::<Value>(&res.stdout) {
                    if value.get("found").and_then(Value::as_u64) == Some(0) {
                        return Ok(value);
                    }
                }
            }
            if res.stdout.trim().is_empty() {
                return Err(format!(
                    "ripwire failed (exit {}): {}",
                    res.exit_code,
                    res.stderr.trim()
                ));
            }
        }

        if want_json {
            Ok(parse_json_or_string(res.stdout))
        } else {
            Ok(Value::String(res.stdout))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use tempfile::TempDir;

    #[test]
    fn rejects_invalid_symbols_and_paths() {
        let dir = TempDir::new().unwrap();
        let policy = Arc::new(PathPolicy::new(dir.path()).unwrap());
        let tools = create_ripwire_tools(policy, RipwireConfig::default());
        let ctx = ToolContext::new(Arc::new(AtomicBool::new(false)), None);

        let callers = tools.iter().find(|t| t.name() == "ripwire.callers").unwrap();
        assert!(callers.execute(json!({"symbol": "foo\nbar"}), &ctx).is_err());
        assert!(callers
            .execute(json!({"symbol": "foo", "path": "../../etc"}), &ctx)
            .is_err());
    }
}
