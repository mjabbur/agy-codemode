use crate::security::{AccessMode, PathPolicy};
use crate::tools::{bool_arg, opt_str_arg, u64_arg, CodemodeTool, ToolContext};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const GIT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUT: usize = 1024 * 1024;

#[derive(Clone, Copy)]
enum GitOp {
    Status,
    DiffStat,
    Log,
    ChangedFiles,
}

impl GitOp {
    const ALL: [Self; 4] = [Self::Status, Self::DiffStat, Self::Log, Self::ChangedFiles];

    fn tool_name(self) -> &'static str {
        match self {
            Self::Status => "git.status",
            Self::DiffStat => "git.diffStat",
            Self::Log => "git.log",
            Self::ChangedFiles => "git.changedFiles",
        }
    }

    fn tool_desc(self) -> &'static str {
        match self {
            Self::Status => "Read-only git status (--porcelain=v1 -b)",
            Self::DiffStat => "Read-only git diff --stat",
            Self::Log => "Read-only compact git log",
            Self::ChangedFiles => "Read-only git diff --name-status",
        }
    }
}

fn safe_git_token(val: &str, field: &str) -> Result<String, String> {
    let t = val.trim();
    if t.is_empty() || t.len() > 128 || t.starts_with('-') || t.bytes().any(|b| b < 0x20) {
        return Err(format!("invalid '{field}'"));
    }
    Ok(t.to_string())
}

fn await_child(child: &mut Child, ctx: &ToolContext) -> Result<std::process::ExitStatus, String> {
    let started = Instant::now();
    loop {
        if ctx.is_cancelled() || started.elapsed() >= GIT_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err("git command cancelled or timed out".into());
        }
        match child.try_wait() {
            Ok(Some(st)) => return Ok(st),
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(e) => {
                let _ = child.kill();
                return Err(format!("git wait failed: {e}"));
            }
        }
    }
}

fn exec_git(args: &[String], cwd: &Path, ctx: &ToolContext) -> Result<String, String> {
    let mut child = Command::new("git")
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn git: {e}"))?;

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_t = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = out_pipe {
            let _ = r.take(MAX_OUT as u64).read_to_end(&mut buf);
        }
        buf
    });
    let err_t = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = err_pipe {
            let _ = r.take(64 * 1024).read_to_end(&mut buf);
        }
        buf
    });

    let status = await_child(&mut child, ctx)?;
    let out = out_t.join().unwrap_or_default();
    let err = err_t.join().unwrap_or_default();
    if !status.success() {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(if msg.is_empty() {
            format!("git exited with {}", status.code().unwrap_or(1))
        } else {
            msg
        });
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn parse_status(raw: &str) -> Value {
    let mut branch = String::new();
    let (mut staged, mut unstaged, mut untracked) = (0usize, 0usize, 0usize);
    let mut files = Vec::new();
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            branch = rest.trim().to_string();
            continue;
        }
        let b = line.as_bytes();
        if b.len() < 3 {
            continue;
        }
        if b[0] == b'?' && b[1] == b'?' {
            untracked += 1;
        } else {
            staged += usize::from(b[0] != b' ');
            unstaged += usize::from(b[1] != b' ');
        }
        if files.len() < 50 {
            files.push(line.to_string());
        }
    }
    json!({
        "branch": branch,
        "clean": staged + unstaged + untracked == 0,
        "staged": staged,
        "unstaged": unstaged,
        "untracked": untracked,
        "files": files
    })
}

fn diff_cli(flag: &str, args: &Value) -> Result<Vec<String>, String> {
    let mut cli = vec!["diff".into(), flag.into()];
    if bool_arg(args, &["staged", "cached"]).unwrap_or(false) {
        cli.push("--cached".into());
    }
    if let Some(r) = opt_str_arg(args, &["ref", "base", "rev"]) {
        cli.push(safe_git_token(r, "ref")?);
    }
    Ok(cli)
}

struct GitTool {
    policy: Arc<PathPolicy>,
    op: GitOp,
}

impl CodemodeTool for GitTool {
    fn name(&self) -> &str {
        self.op.tool_name()
    }
    fn description(&self) -> &str {
        self.op.tool_desc()
    }
    fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value, String> {
        let dir = opt_str_arg(&args, &["path", "dir", "cwd"])
            .filter(|p| !p.is_empty())
            .map(|p| self.policy.resolve_path(p, AccessMode::Read).map_err(|e| e.to_string()))
            .transpose()?
            .unwrap_or_else(|| self.policy.workspace_root().to_path_buf());
        match self.op {
            GitOp::Status => {
                let raw = exec_git(&["status".into(), "--porcelain=v1".into(), "-b".into()], &dir, ctx)?;
                Ok(parse_status(&raw))
            }
            GitOp::DiffStat => {
                let raw = exec_git(&diff_cli("--stat", &args)?, &dir, ctx)?;
                let lines: Vec<String> = raw.lines().map(String::from).collect();
                let summary = lines.last().cloned().unwrap_or_default();
                Ok(json!({ "empty": lines.is_empty(), "summary": summary, "lines": lines }))
            }
            GitOp::ChangedFiles => {
                let raw = exec_git(&diff_cli("--name-status", &args)?, &dir, ctx)?;
                let files: Vec<Value> = raw
                    .lines()
                    .filter_map(|l| {
                        let (st, p) = l.split_once('\t')?;
                        Some(json!({ "status": st, "path": p }))
                    })
                    .collect();
                Ok(json!({ "files": files }))
            }
            GitOp::Log => {
                let limit = u64_arg(&args, &["limit", "n"]).unwrap_or(10).clamp(1, 50);
                let mut cli = vec![
                    "log".into(),
                    format!("-n{limit}"),
                    "--pretty=format:%h\t%ad\t%s".into(),
                    "--date=short".into(),
                ];
                if let Some(since) = opt_str_arg(&args, &["since"]) {
                    cli.push(format!("--since={}", safe_git_token(since, "since")?));
                }
                if let Some(file) = opt_str_arg(&args, &["file"]) {
                    cli.push("--".into());
                    cli.push(safe_git_token(file, "file")?);
                }
                let raw = exec_git(&cli, &dir, ctx)?;
                let commits: Vec<Value> = raw
                    .lines()
                    .filter_map(|l| {
                        let mut p = l.splitn(3, '\t');
                        Some(json!({ "hash": p.next()?, "date": p.next()?, "subject": p.next().unwrap_or("") }))
                    })
                    .collect();
                Ok(json!({ "commits": commits }))
            }
        }
    }
}

pub fn create_git_tools(policy: Arc<PathPolicy>) -> Vec<Arc<dyn CodemodeTool>> {
    GitOp::ALL
        .into_iter()
        .map(|op| {
            Arc::new(GitTool {
                policy: Arc::clone(&policy),
                op,
            }) as Arc<dyn CodemodeTool>
        })
        .collect()
}
