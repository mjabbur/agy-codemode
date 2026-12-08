use crate::security::{AccessMode, PathPolicy};
use crate::tools::{CodemodeTool, ToolContext};
use globset::{Glob, GlobSetBuilder};
use ignore::WalkBuilder;
use regex::RegexBuilder;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

const DEFAULT_READ_LIMIT: usize = 512 * 1024; // 512 KiB
const MAX_READ_LIMIT: usize = 5 * 1024 * 1024; // 5 MiB
const DEFAULT_GREP_LIMIT: usize = 500;
const MAX_GREP_LIMIT: usize = 1000;
const MAX_GREP_FILE_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB

pub fn create_fs_read_tools(policy: Arc<PathPolicy>) -> Vec<Arc<dyn CodemodeTool>> {
    vec![
        Arc::new(ReadFileTool {
            policy: Arc::clone(&policy),
        }),
        Arc::new(GlobTool {
            policy: Arc::clone(&policy),
        }),
        Arc::new(GrepTool { policy }),
    ]
}

struct ReadFileTool {
    policy: Arc<PathPolicy>,
}

impl CodemodeTool for ReadFileTool {
    fn name(&self) -> &str {
        "readFile"
    }

    fn description(&self) -> &str {
        "Safely reads a file inside the workspace with optional byte offset/limit or line range."
    }

    fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value, String> {
        if ctx.is_cancelled() {
            return Err("cancelled".to_string());
        }
        let path_str = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| "parameter 'path' is required and must be a string".to_string())?;

        let resolved = self
            .policy
            .resolve_path(path_str, AccessMode::Read)
            .map_err(|e| e.to_string())?;

        let meta = fs::metadata(&resolved)
            .map_err(|e| format!("failed to stat \"{path_str}\": {e}"))?;
        if meta.is_dir() {
            return Err(format!("cannot read \"{path_str}\": path is a directory"));
        }

        let start_line = args.get("startLine").and_then(Value::as_u64);
        let end_line = args.get("endLine").and_then(Value::as_u64);

        if start_line.is_some() || end_line.is_some() {
            if meta.len() > MAX_READ_LIMIT as u64 {
                return Err(format!(
                    "file \"{path_str}\" exceeds 5 MiB limit for line-range reading"
                ));
            }
            let content = fs::read_to_string(&resolved)
                .map_err(|e| format!("failed to read \"{path_str}\": {e}"))?;
            let start = start_line.unwrap_or(1).max(1) as usize;
            let end = end_line.map(|e| e as usize).unwrap_or(usize::MAX);
            let sliced: Vec<&str> = content
                .lines()
                .enumerate()
                .filter_map(|(idx, line)| {
                    let ln = idx + 1;
                    if ln >= start && ln <= end {
                        Some(line)
                    } else {
                        None
                    }
                })
                .collect();
            return Ok(Value::String(sliced.join("\n")));
        }

        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map(|v| (v as usize).min(MAX_READ_LIMIT))
            .unwrap_or(DEFAULT_READ_LIMIT);

        let mut file = File::open(&resolved)
            .map_err(|e| format!("failed to open \"{path_str}\": {e}"))?;
        if offset > 0 {
            file.seek(SeekFrom::Start(offset))
                .map_err(|e| format!("failed to seek \"{path_str}\": {e}"))?;
        }

        let mut buf = Vec::new();
        file.take(limit as u64)
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed to read \"{path_str}\": {e}"))?;

        let text = String::from_utf8_lossy(&buf).into_owned();
        Ok(Value::String(text))
    }
}

struct GlobTool {
    policy: Arc<PathPolicy>,
}

impl CodemodeTool for GlobTool {
    fn name(&self) -> &str {
        "glob"
    }

    fn description(&self) -> &str {
        "Finds files matching a glob pattern inside the workspace (ignores .git and node_modules)."
    }

    fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value, String> {
        let pattern = args
            .get("pattern")
            .and_then(Value::as_str)
            .ok_or_else(|| "parameter 'pattern' is required and must be a string".to_string())?;

        let base_dir = match args.get("cwd").and_then(Value::as_str) {
            Some(c) if !c.is_empty() => self
                .policy
                .resolve_path(c, AccessMode::Read)
                .map_err(|e| e.to_string())?,
            _ => self.policy.workspace_root().to_path_buf(),
        };

        let glob = Glob::new(pattern)
            .map_err(|e| format!("invalid glob pattern \"{pattern}\": {e}"))?
            .compile_matcher();

        let mut ignore_builder = GlobSetBuilder::new();
        if let Some(arr) = args.get("ignore").and_then(Value::as_array) {
            for item in arr {
                if let Some(pat) = item.as_str() {
                    if let Ok(g) = Glob::new(pat) {
                        ignore_builder.add(g);
                    }
                }
            }
        }
        let extra_ignores = ignore_builder
            .build()
            .map_err(|e| format!("invalid ignore patterns: {e}"))?;

        let mut results: Vec<String> = Vec::new();
        let walker = WalkBuilder::new(&base_dir)
            .hidden(false)
            .git_ignore(true)
            .git_global(false)
            .git_exclude(true)
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                name != ".git" && name != "node_modules" && name != "target"
            })
            .build();

        for entry in walker {
            if ctx.is_cancelled() {
                return Err("cancelled".to_string());
            }
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let path = entry.path();
            if self
                .policy
                .resolve_path(&path.to_string_lossy(), AccessMode::Read)
                .is_err()
            {
                continue;
            }
            let rel_from_base = path
                .strip_prefix(&base_dir)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");

            if extra_ignores.is_match(&rel_from_base) {
                continue;
            }

            if glob.is_match(&rel_from_base) {
                results.push(self.policy.relative_posix(path));
            }
        }

        results.sort();
        Ok(Value::Array(results.into_iter().map(Value::String).collect()))
    }
}

struct GrepTool {
    policy: Arc<PathPolicy>,
}

impl CodemodeTool for GrepTool {
    fn name(&self) -> &str {
        "grep"
    }

    fn description(&self) -> &str {
        "Searches files inside the workspace using linear-time regex or literal matching."
    }

    fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value, String> {
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .ok_or_else(|| "parameter 'query' is required and must be a string".to_string())?;
        if query.is_empty() {
            return Err("parameter 'query' must not be empty".to_string());
        }

        let is_regex = args.get("isRegex").and_then(Value::as_bool).unwrap_or(false);
        let case_sensitive = args
            .get("caseSensitive")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let max_results = args
            .get("maxResults")
            .and_then(Value::as_u64)
            .map(|v| (v as usize).min(MAX_GREP_LIMIT))
            .unwrap_or(DEFAULT_GREP_LIMIT);

        let pattern = if is_regex {
            query.to_string()
        } else {
            regex::escape(query)
        };
        let re = RegexBuilder::new(&pattern)
            .case_insensitive(!case_sensitive)
            .build()
            .map_err(|e| format!("invalid regex \"{query}\": {e}"))?;

        let target = match args.get("path").and_then(Value::as_str) {
            Some(p) if !p.is_empty() => self
                .policy
                .resolve_path(p, AccessMode::Read)
                .map_err(|e| e.to_string())?,
            _ => self.policy.workspace_root().to_path_buf(),
        };

        let mut matches: Vec<Value> = Vec::new();

        if target.is_file() {
            grep_file(&self.policy, &target, &re, max_results, &mut matches);
            return Ok(Value::Array(matches));
        }

        let walker = WalkBuilder::new(&target)
            .hidden(false)
            .git_ignore(true)
            .git_global(false)
            .git_exclude(true)
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                name != ".git" && name != "node_modules" && name != "target"
            })
            .build();

        for entry in walker {
            if ctx.is_cancelled() {
                return Err("cancelled".to_string());
            }
            if matches.len() >= max_results {
                break;
            }
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let path = entry.path();
            if self
                .policy
                .resolve_path(&path.to_string_lossy(), AccessMode::Read)
                .is_err()
            {
                continue;
            }
            grep_file(&self.policy, path, &re, max_results, &mut matches);
        }

        Ok(Value::Array(matches))
    }
}

fn grep_file(
    policy: &PathPolicy,
    path: &std::path::Path,
    re: &regex::Regex,
    max_results: usize,
    out: &mut Vec<Value>,
) {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return,
    };
    if meta.len() > MAX_GREP_FILE_BYTES {
        return;
    }
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(_) => return,
    };
    // Skip binary files (null byte in first 8 KiB)
    let probe_len = bytes.len().min(8192);
    if bytes[..probe_len].contains(&0) {
        return;
    }
    let text = String::from_utf8_lossy(&bytes);
    let rel = policy.relative_posix(path);

    for (idx, line) in text.lines().enumerate() {
        if out.len() >= max_results {
            break;
        }
        if re.is_match(line) {
            out.push(json!({
                "file": rel,
                "line": idx + 1,
                "text": line,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use tempfile::TempDir;

    fn dummy_ctx() -> ToolContext {
        ToolContext::new(Arc::new(AtomicBool::new(false)), None)
    }

    #[test]
    fn read_glob_and_grep_work_within_workspace() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/main.rs"), "fn alpha() {}\nfn beta() {}\n").unwrap();
        fs::write(dir.path().join(".env"), "SECRET=123\n").unwrap();

        let policy = Arc::new(PathPolicy::new(dir.path()).unwrap());
        let tools = create_fs_read_tools(policy);
        let ctx = dummy_ctx();

        let read = tools.iter().find(|t| t.name() == "readFile").unwrap();
        let glob = tools.iter().find(|t| t.name() == "glob").unwrap();
        let grep = tools.iter().find(|t| t.name() == "grep").unwrap();

        let content = read
            .execute(json!({"path": "src/main.rs", "startLine": 2, "endLine": 2}), &ctx)
            .unwrap();
        assert_eq!(content, json!("fn beta() {}"));

        // .env must be blocked
        assert!(read.execute(json!({"path": ".env"}), &ctx).is_err());

        let files = glob.execute(json!({"pattern": "**/*.rs"}), &ctx).unwrap();
        assert_eq!(files, json!(["src/main.rs"]));

        // grep must not leak .env
        let hits = grep.execute(json!({"query": "SECRET"}), &ctx).unwrap();
        assert_eq!(hits, json!([]));

        let hits = grep.execute(json!({"query": "fn (alpha|beta)", "isRegex": true}), &ctx).unwrap();
        assert_eq!(hits.as_array().unwrap().len(), 2);
    }
}
