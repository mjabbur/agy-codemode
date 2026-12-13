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
    Diff,
    Log,
    ChangedFiles,
    Worktrees,
}

impl GitOp {
    const ALL: [Self; 6] = [
        Self::Status,
        Self::DiffStat,
        Self::Diff,
        Self::Log,
        Self::ChangedFiles,
        Self::Worktrees,
    ];

    fn tool_name(self) -> &'static str {
        match self {
            Self::Status => "git.status",
            Self::DiffStat => "git.diffStat",
            Self::Diff => "git.diff",
            Self::Log => "git.log",
            Self::ChangedFiles => "git.changedFiles",
            Self::Worktrees => "git.worktrees",
        }
    }

    fn tool_desc(self) -> &'static str {
        match self {
            Self::Status => "Read-only git status (--porcelain=v1 -b)",
            Self::DiffStat => "Read-only git diff --stat",
            Self::Diff => "Read-only git diff patch with path policy checks",
            Self::Log => "Read-only compact git log",
            Self::ChangedFiles => "Read-only git diff --name-status",
            Self::Worktrees => "Read-only git worktree list (--porcelain -z)",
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

fn read_capped_stdout(mut pipe: Option<std::process::ChildStdout>) -> (Vec<u8>, bool) {
    let Some(ref mut r) = pipe else {
        return (Vec::new(), false);
    };
    let mut buf = Vec::new();
    let mut overflow = false;
    let mut chunk = [0u8; 8192];
    while let Ok(n) = r.read(&mut chunk) {
        if n == 0 {
            break;
        }
        let keep = n.min(MAX_OUT.saturating_sub(buf.len()));
        buf.extend_from_slice(&chunk[..keep]);
        overflow |= keep < n;
    }
    (buf, overflow)
}

fn exec_git(
    args: &[String],
    cwd: &Path,
    workspace_root: &Path,
    ctx: &ToolContext,
) -> Result<(String, bool), String> {
    let mut child = Command::new("git")
        .arg("--no-optional-locks")
        .arg("--literal-pathspecs")
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .current_dir(cwd)
        .env(
            "GIT_CEILING_DIRECTORIES",
            workspace_root.parent().unwrap_or(workspace_root),
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn git: {e}"))?;

    let out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_t = thread::spawn(move || read_capped_stdout(out_pipe));
    let err_t = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = err_pipe {
            let _ = r.take(64 * 1024).read_to_end(&mut buf);
        }
        buf
    });

    let status = await_child(&mut child, ctx)?;
    let (out, overflow) = out_t.join().unwrap_or_default();
    let err = err_t.join().unwrap_or_default();
    if !status.success() {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(if msg.is_empty() {
            format!("git exited with {}", status.code().unwrap_or(1))
        } else {
            msg
        });
    }
    Ok((String::from_utf8_lossy(&out).into_owned(), overflow))
}

fn check_repo_path(policy: &PathPolicy, top: &Path, path: &str) -> Result<(), String> {
    let p = Path::new(path);
    if p.is_absolute()
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!("SecurityError: invalid repo path '{path}'"));
    }
    policy
        .resolve_path(&top.join(p).to_string_lossy(), AccessMode::Read)
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn parse_status(raw: &str, truncated: bool) -> Value {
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
    let mut out = json!({
        "branch": branch,
        "clean": staged + unstaged + untracked == 0,
        "staged": staged,
        "unstaged": unstaged,
        "untracked": untracked,
        "files": files
    });
    if truncated {
        out["truncated"] = json!(true);
    }
    out
}

fn diff_cli(flag: Option<&str>, args: &Value) -> Result<Vec<String>, String> {
    let mut cli = vec![
        "diff".into(),
        "--no-ext-diff".into(),
        "--no-textconv".into(),
    ];
    if let Some(f) = flag {
        cli.push(f.into());
    }
    if bool_arg(args, &["staged", "cached"]).unwrap_or(false) {
        cli.push("--cached".into());
    }
    if let Some(r) = opt_str_arg(args, &["ref", "base", "rev"]) {
        cli.push(safe_git_token(r, "ref")?);
    }
    Ok(cli)
}

fn extract_filter_paths(
    policy: &PathPolicy,
    top: &Path,
    args: &Value,
) -> Result<Option<Vec<String>>, String> {
    if let Some(arr) = args.get("paths").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let p = item
                .as_str()
                .ok_or_else(|| "invalid 'paths' entry: expected string".to_string())?;
            check_repo_path(policy, top, p)?;
            out.push(p.to_string());
        }
        return Ok(Some(out));
    }
    if let Some(file) = opt_str_arg(args, &["file", "target"]) {
        check_repo_path(policy, top, file)?;
        return Ok(Some(vec![file.to_string()]));
    }
    Ok(None)
}

fn parse_worktree_block(policy: &PathPolicy, block: &str) -> Result<Option<Value>, String> {
    let (mut wt_path, mut head, mut branch) = (None, None, None);
    let (mut bare, mut locked, mut prunable) = (false, false, false);
    for field in block.split('\0') {
        if let Some(x) = field.strip_prefix("worktree ") {
            wt_path = Some(x);
        } else if let Some(x) = field.strip_prefix("HEAD ") {
            head = (!x.bytes().all(|b| b == b'0')).then_some(x);
        } else if let Some(x) = field.strip_prefix("branch refs/heads/") {
            branch = Some(x);
        } else if field == "bare" {
            bare = true;
        } else if field.starts_with("locked") {
            locked = true;
        } else if field.starts_with("prunable") {
            prunable = true;
        }
    }
    let Some(p) = wt_path else {
        return Ok(None);
    };
    let resolved = policy
        .resolve_path(p, AccessMode::Read)
        .map_err(|e| e.to_string())?;
    Ok(Some(json!({
        "path": policy.relative_posix(&resolved),
        "head": head,
        "branch": branch,
        "bare": bare,
        "locked": locked,
        "prunable": prunable
    })))
}

fn run_git_diff(
    policy: &PathPolicy,
    top: &Path,
    root: &Path,
    args: &Value,
    ctx: &ToolContext,
) -> Result<Value, String> {
    let base = diff_cli(None, args)?;
    let filter_paths = extract_filter_paths(policy, top, args)?;
    if filter_paths.as_ref().is_some_and(Vec::is_empty) {
        return Ok(json!({ "empty": true, "diff": "", "truncated": false }));
    }
    let mut check = base.clone();
    check.extend(["--name-only".into(), "-z".into(), "--no-renames".into(), "--".into()]);
    if let Some(ref p) = filter_paths {
        check.extend(p.iter().cloned());
    }
    let (names_raw, _) = exec_git(&check, top, root, ctx)?;
    let mut verified = Vec::new();
    for p in names_raw.split_terminator('\0') {
        check_repo_path(policy, top, p)?;
        verified.push(p.to_owned());
    }
    if verified.is_empty() {
        return Ok(json!({ "empty": true, "diff": "", "truncated": false }));
    }
    let mut cli = base;
    cli.extend(["--no-renames".into(), "--".into()]);
    cli.extend(verified);
    let (raw, truncated) = exec_git(&cli, top, root, ctx)?;
    Ok(json!({ "empty": raw.is_empty(), "diff": raw, "truncated": truncated }))
}

fn run_git_worktrees(
    policy: &PathPolicy,
    top: &Path,
    root: &Path,
    ctx: &ToolContext,
) -> Result<Value, String> {
    let (raw, truncated) = exec_git(
        &["worktree".into(), "list".into(), "--porcelain".into(), "-z".into()],
        top,
        root,
        ctx,
    )?;
    let mut items = Vec::new();
    for block in raw.split("\0\0").filter(|s| !s.is_empty()) {
        if let Some(item) = parse_worktree_block(policy, block)? {
            items.push(item);
        }
    }
    let mut out = json!({ "worktrees": items });
    if truncated {
        out["truncated"] = json!(true);
    }
    Ok(out)
}

fn run_git_log(dir: &Path, root: &Path, args: &Value, ctx: &ToolContext) -> Result<Value, String> {
    let limit = u64_arg(args, &["limit", "n"]).unwrap_or(10).clamp(1, 50);
    let mut cli = vec![
        "log".into(),
        format!("-n{limit}"),
        "--pretty=format:%h\t%ad\t%s".into(),
        "--date=short".into(),
    ];
    if let Some(since) = opt_str_arg(args, &["since"]) {
        cli.push(format!("--since={}", safe_git_token(since, "since")?));
    }
    if let Some(file) = opt_str_arg(args, &["file"]) {
        cli.push("--".into());
        cli.push(safe_git_token(file, "file")?);
    }
    let (raw, truncated) = exec_git(&cli, dir, root, ctx)?;
    let commits: Vec<Value> = raw
        .lines()
        .filter_map(|l| {
            let mut p = l.splitn(3, '\t');
            Some(json!({ "hash": p.next()?, "date": p.next()?, "subject": p.next().unwrap_or("") }))
        })
        .collect();
    let mut out = json!({ "commits": commits });
    if truncated {
        out["truncated"] = json!(true);
    }
    Ok(out)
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
        let root = self.policy.workspace_root();
        let dir = opt_str_arg(&args, &["path", "dir", "cwd", "repo"])
            .filter(|p| !p.is_empty())
            .map(|p| self.policy.resolve_path(p, AccessMode::Read).map_err(|e| e.to_string()))
            .transpose()?
            .unwrap_or_else(|| root.to_path_buf());
        let (top_raw, _) = exec_git(&["rev-parse".into(), "--show-toplevel".into()], &dir, root, ctx)?;
        let top = self
            .policy
            .resolve_path(top_raw.trim_end_matches(['\r', '\n']), AccessMode::Read)
            .map_err(|e| e.to_string())?;

        match self.op {
            GitOp::Status => {
                let (raw, truncated) = exec_git(
                    &["status".into(), "--porcelain=v1".into(), "-b".into()],
                    &dir,
                    root,
                    ctx,
                )?;
                Ok(parse_status(&raw, truncated))
            }
            GitOp::DiffStat => {
                let (raw, truncated) = exec_git(&diff_cli(Some("--stat"), &args)?, &dir, root, ctx)?;
                let lines: Vec<String> = raw.lines().map(String::from).collect();
                let summary = lines.last().cloned().unwrap_or_default();
                let mut out = json!({ "empty": lines.is_empty(), "summary": summary, "lines": lines });
                if truncated {
                    out["truncated"] = json!(true);
                }
                Ok(out)
            }
            GitOp::Diff => run_git_diff(&self.policy, &top, root, &args, ctx),
            GitOp::ChangedFiles => {
                let (raw, truncated) =
                    exec_git(&diff_cli(Some("--name-status"), &args)?, &dir, root, ctx)?;
                let files: Vec<Value> = raw
                    .lines()
                    .filter_map(|l| {
                        let (st, p) = l.split_once('\t')?;
                        Some(json!({ "status": st, "path": p }))
                    })
                    .collect();
                let mut out = json!({ "files": files });
                if truncated {
                    out["truncated"] = json!(true);
                }
                Ok(out)
            }
            GitOp::Log => run_git_log(&dir, root, &args, ctx),
            GitOp::Worktrees => run_git_worktrees(&self.policy, &top, root, ctx),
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
