use crate::sandbox::{CodemodeSandbox, SandboxOptions};
use crate::security::PathPolicy;
use crate::tools::fs_read::create_fs_read_tools;
use crate::tools::fs_write::{create_fs_write_tools, StagingStore};
use crate::tools::git::create_git_tools;
use crate::tools::ripwire::{create_ripwire_tools, RipwireConfig};
use crate::tools::CodemodeTool;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 4 * 1024; // 4 KiB
pub const MAX_ALLOWED_OUTPUT_BYTES: usize = 32 * 1024; // 32 KiB
const SERVER_NAME: &str = "cm";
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
    config: McpServerConfig,
    sandbox: CodemodeSandbox,
    staging: StagingStore,
    max_output_bytes: usize,
    client_supports_roots: bool,
    next_server_req_id: u64,
    pending_roots_req_id: Option<String>,
}

impl CodemodeServer {
    pub fn new(config: McpServerConfig) -> Result<Self, String> {
        let (sandbox, staging) = Self::build_runtime(&config)?;
        let max_output_bytes = config.max_output_bytes;

        Ok(Self {
            config,
            sandbox,
            staging,
            max_output_bytes,
            client_supports_roots: false,
            next_server_req_id: 1,
            pending_roots_req_id: None,
        })
    }

    fn build_runtime(config: &McpServerConfig) -> Result<(CodemodeSandbox, StagingStore), String> {
        let policy = Arc::new(
            PathPolicy::new(&config.workspace_root).map_err(|e| e.to_string())?,
        );
        let staging = StagingStore::new(Arc::clone(&policy));

        // Note: applyStaged is intentionally NOT exposed inside the QuickJS sandbox (Staging-first).
        let mut tools: Vec<Arc<dyn CodemodeTool>> = Vec::new();
        tools.extend(create_fs_read_tools(Arc::clone(&policy)));
        tools.extend(create_fs_write_tools(staging.clone()));
        tools.extend(create_git_tools(Arc::clone(&policy)));
        tools.extend(create_ripwire_tools(
            policy,
            RipwireConfig {
                binary_path: config.ripwire_binary.clone(),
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
        Ok((sandbox, staging))
    }

    pub fn reconfigure_workspace(&mut self, new_root: PathBuf) -> Result<(), String> {
        if !new_root.is_dir() {
            return Err(format!("workspace root is not a directory: {}", new_root.display()));
        }
        let mut next_config = McpServerConfig {
            workspace_root: new_root,
            ripwire_binary: self.config.ripwire_binary.clone(),
            default_timeout_ms: self.config.default_timeout_ms,
            max_output_bytes: self.config.max_output_bytes,
        };
        let (sandbox, staging) = Self::build_runtime(&next_config)?;
        std::mem::swap(&mut self.config, &mut next_config);
        self.sandbox = sandbox;
        self.staging = staging;
        Ok(())
    }

    pub fn run_code(
        &self,
        code: &str,
        timeout_ms: Option<u64>,
        max_output_override: Option<usize>,
    ) -> (String, bool) {
        self.run_code_with_options(code, timeout_ms, max_output_override, false)
    }

    pub fn run_code_with_options(
        &self,
        code: &str,
        timeout_ms: Option<u64>,
        max_output_override: Option<usize>,
        verbose: bool,
    ) -> (String, bool) {
        let res = self.sandbox.execute(code, timeout_ms);
        let mut parts: Vec<String> = Vec::new();
        let mut structure_outline: Option<String> = None;

        if !res.output.is_empty() {
            parts.push(format!("=== Output ===\n{}", res.output.join("\n")));
        }

        if res.ok {
            if let Some(val) = res.value {
                structure_outline = summarize_value_structure(&val);
                let formatted = match val {
                    Value::String(s) => s,
                    other => serde_json::to_string(&other).unwrap_or_else(|_| other.to_string()),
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

        if let Ok(stat) = self.staging.get_stat() {
            if !stat.trim().is_empty() {
                parts.push(format!(
                    "=== Staged Changes (Pending Approval) ===\n{stat}\n[HINT] Call 'apply' to write staged changes to disk, 'discard' to abort, or tools.getStagedDiff() for full diff."
                ));
            }
        }

        if !res.calls.is_empty() {
            if verbose {
                let summary: Vec<String> = res
                    .calls
                    .iter()
                    .map(|c| format!("  - {}: {:?} ({:.1}ms)", c.name, c.status, c.duration_ms))
                    .collect();
                parts.push(format!("=== Calls ({}) ===\n{}", res.calls.len(), summary.join("\n")));
            } else {
                let failed: Vec<&str> = res
                    .calls
                    .iter()
                    .filter(|c| !matches!(c.status, crate::sandbox::CallStatus::Ok))
                    .map(|c| c.name.as_str())
                    .collect();
                if !failed.is_empty() {
                    let names = failed.into_iter().take(5).collect::<Vec<_>>().join(", ");
                    parts.push(format!("[calls: {} total, failed: {}]", res.calls.len(), names));
                }
            }
        }

        let joined = if parts.is_empty() {
            "Execution completed with no output.".to_string()
        } else {
            parts.join("\n\n")
        };

        let cap = max_output_override
            .unwrap_or(self.max_output_bytes)
            .clamp(512, MAX_ALLOWED_OUTPUT_BYTES);
        let bounded = truncate_utf8_bytes(&joined, cap, structure_outline.as_deref());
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

    fn handle_client_response(&mut self, req: &Value) {
        let Some(resp_id) = req.get("id").and_then(Value::as_str) else {
            return;
        };
        if self.pending_roots_req_id.as_deref() == Some(resp_id) {
            self.pending_roots_req_id = None;
            if let Some(root_path) = extract_first_file_root(req) {
                let _ = self.reconfigure_workspace(root_path);
            }
        }
    }

    fn handle_notification(&mut self, method: &str) -> Option<Value> {
        if !self.client_supports_roots {
            return None;
        }
        if !matches!(
            method,
            "notifications/initialized" | "notifications/roots/list_changed"
        ) {
            return None;
        }
        let req_id = format!("agy-roots-{}", self.next_server_req_id);
        self.next_server_req_id += 1;
        self.pending_roots_req_id = Some(req_id.clone());
        Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "roots/list",
            "params": {}
        }))
    }

    fn handle_initialize(&mut self, req: &Value, id: Value) -> Value {
        let params = req.get("params");
        self.client_supports_roots = params
            .and_then(|p| p.get("capabilities"))
            .and_then(|c| c.get("roots"))
            .is_some();
        let client_ver = params
            .and_then(|p| p.get("protocolVersion"))
            .and_then(Value::as_str)
            .unwrap_or("2024-11-05");
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": client_ver,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION }
            }
        })
    }

    fn handle_tools_call(&self, req: &Value, id: Value) -> Value {
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

        let (text, is_error) = match name {
            "run" | "codemode_run" => match args.get("code").and_then(Value::as_str) {
                Some(code) => {
                    let timeout_ms = args.get("timeoutMs").and_then(Value::as_u64);
                    let max_out = args
                        .get("maxOutputBytes")
                        .and_then(Value::as_u64)
                        .map(|v| v as usize);
                    self.run_code(code, timeout_ms, max_out)
                }
                None => ("Missing required string parameter 'code'.".to_string(), true),
            },
            "apply" | "codemode_apply" => self.apply_staged(),
            "discard" | "codemode_discard" => self.discard_staged(),
            other => (format!("Unknown tool: {other}"), true),
        };

        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "content": [{ "type": "text", "text": text }],
                "isError": is_error
            }
        })
    }

    pub fn handle_jsonrpc(&mut self, req: &Value) -> Option<Value> {
        let Some(method) = req.get("method").and_then(Value::as_str) else {
            self.handle_client_response(req);
            return None;
        };
        let Some(id) = req.get("id").cloned() else {
            return self.handle_notification(method);
        };

        let resp = match method {
            "initialize" => self.handle_initialize(req, id),
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": tool_definitions() } }),
            "tools/call" => self.handle_tools_call(req, id),
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };
        Some(resp)
    }

    pub fn serve_stdio<R: Read, W: Write>(&mut self, input: R, mut output: W) -> std::io::Result<()> {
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
            "name": "run",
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
            "name": "apply",
            "description": "Atomically write all staged changes from run to disk (with automatic rollback on failure and POSIX permission preservation).",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "discard",
            "description": "Discard all pending staged changes without modifying disk.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }
    ])
}

fn extract_first_file_root(resp: &Value) -> Option<PathBuf> {
    let roots = resp.get("result")?.get("roots")?.as_array()?;
    for root in roots {
        let uri = root.get("uri").and_then(Value::as_str)?;
        if let Some(path) = file_uri_to_path(uri) {
            if path.is_dir() {
                return Some(path);
            }
        }
    }
    None
}

fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = if let Some(after_localhost) = rest.strip_prefix("localhost") {
        after_localhost
    } else {
        rest
    };
    let decoded = percent_decode(path_part)?;
    #[cfg(windows)]
    let decoded = {
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3 && bytes[0] == b'/' && bytes[2] == b':' {
            decoded[1..].to_string()
        } else {
            decoded
        }
    };
    if decoded.is_empty() {
        return None;
    }
    Some(PathBuf::from(decoded))
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn format_compact_bytes(bytes: usize) -> String {
    if bytes >= 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes}B")
    }
}

fn summarize_value_structure(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) if !map.is_empty() => {
            let mut items: Vec<String> = Vec::new();
            for (k, v) in map.iter().take(8) {
                let sz = serde_json::to_string(v).map(|s| s.len()).unwrap_or(0);
                let desc = match v {
                    Value::Array(a) => format!("{k}(arr[{}],{})", a.len(), format_compact_bytes(sz)),
                    Value::Object(o) => format!("{k}(obj{{{}}},{})", o.len(), format_compact_bytes(sz)),
                    Value::String(_) => format!("{k}(str,{})", format_compact_bytes(sz)),
                    _ => format!("{k}({})", format_compact_bytes(sz)),
                };
                items.push(desc);
            }
            if map.len() > 8 {
                items.push(format!("+{} more", map.len() - 8));
            }
            Some(items.join(", "))
        }
        Value::Array(arr) => {
            let sz = serde_json::to_string(val).map(|s| s.len()).unwrap_or(0);
            Some(format!("arr[{}] ({})", arr.len(), format_compact_bytes(sz)))
        }
        _ => None,
    }
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize, structure: Option<&str>) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    match structure {
        Some(outline) => {
            let bounded_outline = if outline.len() > 220 {
                let mut oend = 220;
                while oend > 0 && !outline.is_char_boundary(oend) {
                    oend -= 1;
                }
                format!("{}...", &outline[..oend])
            } else {
                outline.to_string()
            };
            format!(
                "{}\n\n[Output truncated at {} / {} bytes | structure: {} — narrow query or format with lib.text()]",
                &s[..end],
                end,
                s.len(),
                bounded_outline
            )
        }
        None => format!(
            "{}\n\n[Output truncated at {} / {} bytes — filter or aggregate data inside your script to return compact summaries.]",
            &s[..end],
            end,
            s.len()
        ),
    }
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

        let mut srv = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();

        // M01: initialize + tools/list
        let init = srv
            .handle_jsonrpc(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}))
            .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "cm");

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
                    "name": "run",
                    "arguments": {
                        "code": "const txt = await tools.readFile({ path: 'demo.txt' }); await tools.editFile({ path: 'demo.txt', oldText: 'world', newText: 'rust' }); return txt.trim();"
                    }
                }
            }))
            .unwrap();
        assert_eq!(run["result"]["isError"], false);
        let text = run["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("hello world"));
        assert!(text.contains("M demo.txt (+1/-1)"));
        assert_eq!(fs::read_to_string(dir.path().join("demo.txt")).unwrap(), "hello world\n");

        // M05: codemode_apply persists atomically
        let apply = srv
            .handle_jsonrpc(&json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "apply", "arguments": {} }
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
                "params": { "name": "discard", "arguments": {} }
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
                    "name": "run",
                    "arguments": { "code": "return 'a'.repeat(20000);", "maxOutputBytes": 1024 }
                }
            }))
            .unwrap();
        let big_text = big["result"]["content"][0]["text"].as_str().unwrap();
        assert!(big_text.contains("Output truncated"));
    }

    #[test]
    fn compact_json_hides_calls_by_default_and_shows_structural_truncation() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("sub/nested")).unwrap();
        fs::write(dir.path().join("sub/a.txt"), "alpha\nbeta\ngamma\n").unwrap();
        fs::write(dir.path().join("sub/nested/b.txt"), "delta\n").unwrap();

        let srv = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();

        // 1. Compact JSON (single line, no pretty indent) & no === Calls trailer by default
        let (out, is_err) = srv.run_code("return { a: 1, b: [2, 3], c: lib.read('sub/a.txt') };", None, None);
        assert!(!is_err);
        assert!(out.contains("{\"a\":1,\"b\":[2,3]"), "expected compact JSON, got: {out}");
        assert!(!out.contains("=== Calls"), "expected Calls trailer omitted by default, got: {out}");

        // 2. Verbose flag restores === Calls trailer
        let (vout, is_err) = srv.run_code_with_options("return lib.read('sub/a.txt');", None, None, true);
        assert!(!is_err);
        assert!(vout.contains("=== Calls (1) ==="), "expected Calls trailer in verbose mode, got: {vout}");

        // 3. Structural truncation includes key names and sizes
        let (tout, is_err) = srv.run_code("return { big: 'x'.repeat(2000), items: [1,2,3] };", None, Some(512));
        assert!(!is_err);
        assert!(tout.contains("Output truncated at"));
        assert!(tout.contains("structure:"), "expected structural outline, got: {tout}");
        assert!(tout.contains("big(str,"), "expected key summary for big, got: {tout}");
        assert!(tout.contains("items(arr[3]"), "expected key summary for items, got: {tout}");

        // 4. lib.text() formats slices as raw unescaped text
        let (txt, is_err) = srv.run_code("return lib.text(lib.slices('sub/a.txt', 1, 2));", None, None);
        assert!(!is_err);
        assert!(txt.contains("--- sub/a.txt:1-2 ---\n1: alpha\n2: beta"), "got: {txt}");

        // 5. lib.grepSummary adds regex hint on 0-hit regex-like string
        let (gout, is_err) = srv.run_code("return lib.grepSummary('alpha|beta', {path: 'sub'});", None, None);
        assert!(!is_err);
        assert!(gout.contains("looks like a regex"), "expected regex hint, got: {gout}");

        // 6. lib.glob with static prefix + wildcard respects maxDepth relative to prefix
        let (glout, is_err) = srv.run_code("return lib.glob('sub/**/*.txt', {maxDepth: 0});", None, None);
        assert!(!is_err);
        assert!(glout.contains("sub/a.txt"), "expected sub/a.txt, got: {glout}");
        assert!(!glout.contains("sub/nested/b.txt"), "expected nested excluded, got: {glout}");
    }
}
