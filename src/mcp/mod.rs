use crate::sandbox::{CodemodeSandbox, SandboxOptions};
use crate::security::PathPolicy;
use crate::tools::fs_read::create_fs_read_tools;
use crate::tools::fs_write::{create_fs_write_tools, StagingStore};
use crate::tools::ripwire::{create_ripwire_tools, RipwireConfig};
use crate::tools::CodemodeTool;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 8 * 1024; // 8 KiB
pub const MAX_ALLOWED_OUTPUT_BYTES: usize = 32 * 1024; // 32 KiB
const SERVER_NAME: &str = "agy-codemode";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct McpServerConfig {
    pub workspace_root: PathBuf,
    pub ripwire_binary: Option<PathBuf>,
    pub default_timeout_ms: u64,
    pub max_output_bytes: usize,
}

impl McpServerConfig {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self {
            workspace_root,
            ripwire_binary: None,
            default_timeout_ms: crate::sandbox::DEFAULT_TIMEOUT_MS,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        }
    }
}

pub struct CodemodeServer {
    sandbox: CodemodeSandbox,
    staging: StagingStore,
    max_output_bytes: usize,
}

impl CodemodeServer {
    pub fn new(config: McpServerConfig) -> Result<Self, String> {
        let policy = Arc::new(
            PathPolicy::new(&config.workspace_root).map_err(|e| e.to_string())?,
        );
        let staging = StagingStore::new(Arc::clone(&policy));

        // Note: applyStaged is intentionally NOT exposed inside the QuickJS sandbox (Staging-first).
        let mut tools: Vec<Arc<dyn CodemodeTool>> = Vec::new();
        tools.extend(create_fs_read_tools(Arc::clone(&policy)));
        tools.extend(create_fs_write_tools(staging.clone()));
        tools.extend(create_ripwire_tools(
            policy,
            RipwireConfig {
                binary_path: config.ripwire_binary,
                timeout: None,
            },
        ));

        let sandbox = CodemodeSandbox::new(
            tools,
            SandboxOptions {
                timeout_ms: config.default_timeout_ms,
                ..Default::default()
            },
        );

        Ok(Self {
            sandbox,
            staging,
            max_output_bytes: config.max_output_bytes,
        })
    }

    pub fn run_code(
        &self,
        code: &str,
        timeout_ms: Option<u64>,
        max_output_override: Option<usize>,
    ) -> (String, bool) {
        let res = self.sandbox.execute(code, timeout_ms);
        let mut parts: Vec<String> = Vec::new();

        if !res.output.is_empty() {
            parts.push(format!("=== Output ===\n{}", res.output.join("\n")));
        }

        if res.ok {
            if let Some(val) = res.value {
                let formatted = match val {
                    Value::String(s) => s,
                    other => serde_json::to_string_pretty(&other).unwrap_or_else(|_| other.to_string()),
                };
                parts.push(format!("=== Return ===\n{formatted}"));
            }
        } else if let Some(err) = res.error {
            let mut msg = format!("=== Error ===\n[{:?}] {}", err.kind, err.message);
            if let Some(stack) = err.stack {
                if !stack.trim().is_empty() {
                    msg.push('\n');
                    msg.push_str(stack.trim());
                }
            }
            parts.push(msg);
        }

        if let Ok(diff) = self.staging.get_diff() {
            if !diff.trim().is_empty() {
                parts.push(format!(
                    "=== Staged Diff (Pending Approval) ===\n{diff}\n[HINT] Call 'codemode_apply' to write staged changes to disk, or 'codemode_discard' to abort."
                ));
            }
        }

        if !res.calls.is_empty() {
            let summary: Vec<String> = res
                .calls
                .iter()
                .map(|c| format!("  - {}: {:?} ({:.1}ms)", c.name, c.status, c.duration_ms))
                .collect();
            parts.push(format!("=== Calls ({}) ===\n{}", res.calls.len(), summary.join("\n")));
        }

        let joined = if parts.is_empty() {
            "Execution completed with no output.".to_string()
        } else {
            parts.join("\n\n")
        };

        let cap = max_output_override
            .unwrap_or(self.max_output_bytes)
            .clamp(512, MAX_ALLOWED_OUTPUT_BYTES);
        let bounded = truncate_utf8_bytes(&joined, cap);
        (bounded, !res.ok)
    }

    pub fn apply_staged(&self) -> (String, bool) {
        match self.staging.apply() {
            Ok(files) if files.is_empty() => {
                ("No pending staged changes to apply.".to_string(), false)
            }
            Ok(files) => {
                let list = files
                    .iter()
                    .map(|f| format!("  - {f}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                (
                    format!("Applied {} file(s) atomically:\n{list}", files.len()),
                    false,
                )
            }
            Err(e) => (format!("Failed to apply staged changes: {e}"), true),
        }
    }

    pub fn discard_staged(&self) -> (String, bool) {
        match self.staging.discard() {
            Ok(()) => ("Staged changes discarded.".to_string(), false),
            Err(e) => (format!("Failed to discard staged changes: {e}"), true),
        }
    }

    pub fn handle_jsonrpc(&self, req: &Value) -> Option<Value> {
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let id = req.get("id").cloned();

        // Notifications have no id and expect no response
        if id.is_none() {
            return None;
        }
        let id = id.unwrap();

        match method {
            "initialize" => {
                let client_ver = req
                    .get("params")
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(Value::as_str)
                    .unwrap_or("2024-11-05");
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": client_ver,
                        "capabilities": {
                            "tools": {}
                        },
                        "serverInfo": {
                            "name": SERVER_NAME,
                            "version": SERVER_VERSION
                        }
                    }
                }))
            }
            "ping" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": tool_definitions()
                }
            })),
            "tools/call" => {
                let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

                let (text, is_error) = match name {
                    "codemode_run" => {
                        match args.get("code").and_then(Value::as_str) {
                            Some(code) => {
                                let timeout_ms = args.get("timeoutMs").and_then(Value::as_u64);
                                let max_out = args
                                    .get("maxOutputBytes")
                                    .and_then(Value::as_u64)
                                    .map(|v| v as usize);
                                self.run_code(code, timeout_ms, max_out)
                            }
                            None => ("Missing required string parameter 'code'.".to_string(), true),
                        }
                    }
                    "codemode_apply" => self.apply_staged(),
                    "codemode_discard" => self.discard_staged(),
                    other => (format!("Unknown tool: {other}"), true),
                };

                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": text }],
                        "isError": is_error
                    }
                }))
            }
            _ => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {method}")
                }
            })),
        }
    }

    pub fn serve_stdio<R: Read, W: Write>(&self, input: R, mut output: W) -> std::io::Result<()> {
        let reader = BufReader::new(input);
        for line in reader.lines() {
            let line = line?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let response = match serde_json::from_str::<Value>(trimmed) {
                Ok(req) => self.handle_jsonrpc(&req),
                Err(e) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {e}")
                    }
                })),
            };
            if let Some(resp) = response {
                let encoded = serde_json::to_string(&resp).unwrap_or_default();
                writeln!(output, "{encoded}")?;
                output.flush()?;
            }
        }
        Ok(())
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "codemode_run",
            "description": "Execute async JavaScript (ES2023) inside a native QuickJS sandbox with workspace FS (readFile, glob, grep, writeFile, editFile) and Ripwire code-graph tools (ripwire.map/for/callers/callees/uses/impact/around/expand/defs/grep/editCheck/qualityDelta). Mutations are staged in memory; return compact summaries.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "code": {
                        "type": "string",
                        "description": "Async JavaScript body to execute (tools, console, and text() are in scope)."
                    },
                    "timeoutMs": {
                        "type": "integer",
                        "minimum": 10,
                        "maximum": 300000,
                        "description": "Optional execution timeout in milliseconds (default: 60000)."
                    },
                    "maxOutputBytes": {
                        "type": "integer",
                        "minimum": 512,
                        "maximum": 32768,
                        "description": "Optional max response size in bytes (default: 8192)."
                    }
                },
                "required": ["code"]
            }
        },
        {
            "name": "codemode_apply",
            "description": "Atomically write all staged changes from codemode_run to disk (with automatic rollback on failure and POSIX permission preservation).",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "codemode_discard",
            "description": "Discard all pending staged changes without modifying disk.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }
    ])
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n\n[Output truncated at {} / {} bytes — filter or aggregate data inside your script to return compact summaries.]",
        &s[..end],
        end,
        s.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn mcp_lifecycle_and_staging_invariants() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("demo.txt"), "hello world\n").unwrap();

        let srv = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();

        // M01: initialize + tools/list
        let init = srv
            .handle_jsonrpc(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}))
            .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "agy-codemode");

        let list = srv
            .handle_jsonrpc(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
            .unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 3);

        // M02 + M03 + M04: readFile + editFile stages without writing disk
        let run = srv
            .handle_jsonrpc(&json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "codemode_run",
                    "arguments": {
                        "code": "const txt = await tools.readFile({ path: 'demo.txt' }); await tools.editFile({ path: 'demo.txt', oldText: 'world', newText: 'rust' }); return txt.trim();"
                    }
                }
            }))
            .unwrap();
        assert_eq!(run["result"]["isError"], false);
        let text = run["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("hello world"));
        assert!(text.contains("+hello rust"));
        assert_eq!(fs::read_to_string(dir.path().join("demo.txt")).unwrap(), "hello world\n");

        // M05: codemode_apply persists atomically
        let apply = srv
            .handle_jsonrpc(&json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "codemode_apply", "arguments": {} }
            }))
            .unwrap();
        assert_eq!(apply["result"]["isError"], false);
        assert_eq!(fs::read_to_string(dir.path().join("demo.txt")).unwrap(), "hello rust\n");

        // M06: codemode_discard clears staged write
        let _ = srv.handle_jsonrpc(&json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "codemode_run",
                "arguments": { "code": "await tools.writeFile({ path: 'temp.txt', content: 'discard me' });" }
            }
        }));
        let disc = srv
            .handle_jsonrpc(&json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": { "name": "codemode_discard", "arguments": {} }
            }))
            .unwrap();
        assert_eq!(disc["result"]["isError"], false);
        assert!(!dir.path().join("temp.txt").exists());

        // Output truncation guard
        let big = srv
            .handle_jsonrpc(&json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": {
                    "name": "codemode_run",
                    "arguments": { "code": "return 'a'.repeat(20000);", "maxOutputBytes": 1024 }
                }
            }))
            .unwrap();
        let big_text = big["result"]["content"][0]["text"].as_str().unwrap();
        assert!(big_text.contains("Output truncated"));
    }
}
