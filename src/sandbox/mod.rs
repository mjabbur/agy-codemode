use crate::tools::{CodemodeTool, ToolContext};
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_TIMEOUT_MS: u64 = 60_000;
pub const MAX_TIMEOUT_MS: u64 = 300_000;
pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 256 * 1024 * 1024; // 256 MiB
const MAX_STACK_BYTES: usize = 1024 * 1024; // 1 MiB
const MAX_INTERNAL_LOG_BYTES: usize = 512 * 1024; // 512 KiB

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CallStatus {
    Ok,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodemodeCall {
    pub name: String,
    pub status: CallStatus,
    pub duration_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ErrorKind {
    Script,
    Timeout,
    Aborted,
    Sandbox,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodemodeError {
    pub kind: ErrorKind,
    pub name: Option<String>,
    pub message: String,
    pub stack: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SandboxResult {
    pub ok: bool,
    pub value: Option<Value>,
    pub error: Option<CodemodeError>,
    pub output: Vec<String>,
    pub calls: Vec<CodemodeCall>,
}

pub struct SandboxOptions {
    pub timeout_ms: u64,
    pub memory_limit_bytes: usize,
}

impl Default for SandboxOptions {
    fn default() -> Self {
        Self {
            timeout_ms: DEFAULT_TIMEOUT_MS,
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
        }
    }
}

pub struct CodemodeSandbox {
    tools: HashMap<String, Arc<dyn CodemodeTool>>,
    tool_names: Vec<String>,
    options: SandboxOptions,
}

impl CodemodeSandbox {
    pub fn new(tools: Vec<Arc<dyn CodemodeTool>>, options: SandboxOptions) -> Self {
        let mut map = HashMap::with_capacity(tools.len());
        let mut names = Vec::with_capacity(tools.len());
        for t in tools {
            let n = t.name().to_string();
            names.push(n.clone());
            map.insert(n, t);
        }
        names.sort();
        Self {
            tools: map,
            tool_names: names,
            options,
        }
    }

    pub fn execute(&self, code: &str, timeout_override_ms: Option<u64>) -> SandboxResult {
        let timeout_ms = timeout_override_ms
            .unwrap_or(self.options.timeout_ms)
            .clamp(10, MAX_TIMEOUT_MS);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let cancelled = Arc::new(AtomicBool::new(false));
        let timed_out = Arc::new(AtomicBool::new(false));

        let output: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let output_bytes: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
        let calls: Arc<Mutex<Vec<CodemodeCall>>> = Arc::new(Mutex::new(Vec::new()));

        let rt = match Runtime::new() {
            Ok(r) => r,
            Err(e) => {
                return SandboxResult {
                    ok: false,
                    value: None,
                    error: Some(CodemodeError {
                        kind: ErrorKind::Sandbox,
                        name: Some("RuntimeInitError".into()),
                        message: format!("failed to initialize QuickJS runtime: {e}"),
                        stack: None,
                    }),
                    output: Vec::new(),
                    calls: Vec::new(),
                };
            }
        };

        rt.set_memory_limit(self.options.memory_limit_bytes);
        rt.set_max_stack_size(MAX_STACK_BYTES);

        {
            let cancelled_c = Arc::clone(&cancelled);
            let timed_out_c = Arc::clone(&timed_out);
            rt.set_interrupt_handler(Some(Box::new(move || {
                if cancelled_c.load(Ordering::Relaxed) {
                    return true;
                }
                if Instant::now() >= deadline {
                    timed_out_c.store(true, Ordering::Relaxed);
                    return true;
                }
                false
            })));
        }

        let ctx = match Context::full(&rt) {
            Ok(c) => c,
            Err(e) => {
                return SandboxResult {
                    ok: false,
                    value: None,
                    error: Some(CodemodeError {
                        kind: ErrorKind::Sandbox,
                        name: Some("ContextInitError".into()),
                        message: format!("failed to create QuickJS context: {e}"),
                        stack: None,
                    }),
                    output: Vec::new(),
                    calls: Vec::new(),
                };
            }
        };

        let tools_map = self.tools.clone();
        let tool_names_json = serde_json::to_string(&self.tool_names).unwrap_or_else(|_| "[]".into());
        let tool_ctx = ToolContext::new(Arc::clone(&cancelled), Some(deadline));

        let exec_outcome: Result<Option<String>, String> = ctx.with(|js| {
            let globals = js.globals();

            // Register __codemode_emit
            let out_ref = Arc::clone(&output);
            let out_bytes_ref = Arc::clone(&output_bytes);
            let emit_fn = Function::new(js.clone(), move |msg: String| {
                if let (Ok(mut buf), Ok(mut total)) = (out_ref.lock(), out_bytes_ref.lock()) {
                    if *total + msg.len() <= MAX_INTERNAL_LOG_BYTES {
                        *total += msg.len();
                        buf.push(msg);
                    }
                }
            })
            .map_err(|e| format!("failed to bind __codemode_emit: {e}"))?;
            globals
                .set("__codemode_emit", emit_fn)
                .map_err(|e| format!("failed to set __codemode_emit: {e}"))?;

            // Register __codemode_call
            let calls_ref = Arc::clone(&calls);
            let call_fn = Function::new(js.clone(), move |name: String, args_json: String| -> String {
                let start = Instant::now();
                if tool_ctx.is_cancelled() {
                    if let Ok(mut c) = calls_ref.lock() {
                        c.push(CodemodeCall {
                            name,
                            status: CallStatus::Cancelled,
                            duration_ms: 0.0,
                        });
                    }
                    return json!({ "ok": false, "error": "execution timed out or cancelled" })
                        .to_string();
                }

                let tool = match tools_map.get(&name) {
                    Some(t) => Arc::clone(t),
                    None => {
                        return json!({ "ok": false, "error": format!("unknown tool: {name}") })
                            .to_string();
                    }
                };

                let parsed_args: Value = if args_json.trim().is_empty() {
                    json!({})
                } else {
                    match serde_json::from_str(&args_json) {
                        Ok(v) => v,
                        Err(e) => {
                            return json!({ "ok": false, "error": format!("invalid tool arguments JSON: {e}") }).to_string();
                        }
                    }
                };

                match tool.execute(parsed_args, &tool_ctx) {
                    Ok(val) => {
                        let dur = start.elapsed().as_secs_f64() * 1000.0;
                        if let Ok(mut c) = calls_ref.lock() {
                            c.push(CodemodeCall {
                                name,
                                status: CallStatus::Ok,
                                duration_ms: dur,
                            });
                        }
                        json!({ "ok": true, "value": val }).to_string()
                    }
                    Err(err_msg) => {
                        let dur = start.elapsed().as_secs_f64() * 1000.0;
                        let st = if tool_ctx.is_cancelled() {
                            CallStatus::Cancelled
                        } else {
                            CallStatus::Error
                        };
                        if let Ok(mut c) = calls_ref.lock() {
                            c.push(CodemodeCall {
                                name,
                                status: st,
                                duration_ms: dur,
                            });
                        }
                        json!({ "ok": false, "error": err_msg }).to_string()
                    }
                }
            })
            .map_err(|e| format!("failed to bind __codemode_call: {e}"))?;
            globals
                .set("__codemode_call", call_fn)
                .map_err(|e| format!("failed to set __codemode_call: {e}"))?;

            // Load prelude (tools proxy, console, text) + embedded stdlib (lib, lib.rw)
            let prelude = build_prelude(&tool_names_json);
            js.eval::<(), _>(prelude.as_bytes())
                .catch(&js)
                .map_err(|e| format!("prelude error: {e}"))?;
            js.eval::<(), _>(include_str!("stdlib.js").as_bytes())
                .catch(&js)
                .map_err(|e| format!("stdlib error: {e}"))?;

            // Wrap user script preserving line 1 for accurate error line numbers
            let wrapped = format!(
                "globalThis.__cm_fn = (async (tools, console, text, lib) => {{{code}\n}});"
            );
            let mut eval_opts = rquickjs::context::EvalOptions::default();
            eval_opts.global = true;
            eval_opts.strict = false;
            js.eval_with_options::<(), _>(wrapped.as_bytes(), eval_opts)
                .catch(&js)
                .map_err(|e| format_caught_error(e))?;

            // Start execution and capture promise settlement
            let runner = r#"
                globalThis.__cm_done = false;
                globalThis.__cm_result = null;
                Promise.resolve()
                  .then(() => globalThis.__cm_fn(globalThis.__cm_tools, globalThis.__cm_console, globalThis.__cm_text, globalThis.__cm_lib))
                  .then(
                    (v) => {
                      globalThis.__cm_done = true;
                      globalThis.__cm_result = JSON.stringify({
                        ok: true,
                        hasValue: v !== undefined,
                        value: v === undefined ? null : v
                      });
                    },
                    (e) => {
                      globalThis.__cm_done = true;
                      globalThis.__cm_result = JSON.stringify({
                        ok: false,
                        name: (e && e.name) ? String(e.name) : "Error",
                        message: (e && e.message) ? String(e.message) : String(e),
                        stack: (e && e.stack) ? String(e.stack) : null
                      });
                    }
                  );
            "#;

            js.eval::<(), _>(runner.as_bytes())
                .catch(&js)
                .map_err(format_caught_error)?;

            if let Err(job_err) = js.drain_jobs() {
                if timed_out.load(Ordering::Relaxed) || Instant::now() >= deadline {
                    return Err("__TIMEOUT__".to_string());
                }
                return Err(format!("script job error: {job_err:?}"));
            }

            let done: bool = globals.get("__cm_done").unwrap_or(false);
            if !done {
                return Err("__STALLED__".to_string());
            }
            let raw: Option<String> = globals.get("__cm_result").unwrap_or(None);
            Ok(raw)
        });

        // Clear interrupt handler before dropping Context/Runtime so QuickJS GC runs cleanly
        rt.set_interrupt_handler(None);
        drop(ctx);
        drop(rt);

        let collected_output = output.lock().map(|g| g.clone()).unwrap_or_default();
        let collected_calls = calls.lock().map(|g| g.clone()).unwrap_or_default();

        if timed_out.load(Ordering::Relaxed) {
            return SandboxResult {
                ok: false,
                value: None,
                error: Some(CodemodeError {
                    kind: ErrorKind::Timeout,
                    name: Some("TimeoutError".into()),
                    message: format!("script execution timed out after {timeout_ms}ms"),
                    stack: None,
                }),
                output: collected_output,
                calls: collected_calls,
            };
        }

        match exec_outcome {
            Err(e) if e == "__TIMEOUT__" => SandboxResult {
                ok: false,
                value: None,
                error: Some(CodemodeError {
                    kind: ErrorKind::Timeout,
                    name: Some("TimeoutError".into()),
                    message: format!("script execution timed out after {timeout_ms}ms"),
                    stack: None,
                }),
                output: collected_output,
                calls: collected_calls,
            },
            Err(e) if e == "__STALLED__" => SandboxResult {
                ok: false,
                value: None,
                error: Some(CodemodeError {
                    kind: ErrorKind::Script,
                    name: Some("StalledPromiseError".into()),
                    message: "script returned an unresolved Promise (timers/async I/O are not available in sandbox)".into(),
                    stack: None,
                }),
                output: collected_output,
                calls: collected_calls,
            },
            Err(e) => SandboxResult {
                ok: false,
                value: None,
                error: Some(CodemodeError {
                    kind: ErrorKind::Script,
                    name: Some("ScriptError".into()),
                    message: e,
                    stack: None,
                }),
                output: collected_output,
                calls: collected_calls,
            },
            Ok(None) => SandboxResult {
                ok: true,
                value: None,
                error: None,
                output: collected_output,
                calls: collected_calls,
            },
            Ok(Some(raw_json)) => match serde_json::from_str::<Value>(&raw_json) {
                Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(true) => {
                    let has_val = v.get("hasValue").and_then(Value::as_bool).unwrap_or(false);
                    SandboxResult {
                        ok: true,
                        value: if has_val { v.get("value").cloned() } else { None },
                        error: None,
                        output: collected_output,
                        calls: collected_calls,
                    }
                }
                Ok(v) => SandboxResult {
                    ok: false,
                    value: None,
                    error: Some(CodemodeError {
                        kind: ErrorKind::Script,
                        name: v.get("name").and_then(Value::as_str).map(String::from),
                        message: v
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown script error")
                            .to_string(),
                        stack: v.get("stack").and_then(Value::as_str).map(String::from),
                    }),
                    output: collected_output,
                    calls: collected_calls,
                },
                Err(e) => SandboxResult {
                    ok: false,
                    value: None,
                    error: Some(CodemodeError {
                        kind: ErrorKind::Sandbox,
                        name: Some("SerializationError".into()),
                        message: format!("failed to parse script result: {e}"),
                        stack: None,
                    }),
                    output: collected_output,
                    calls: collected_calls,
                },
            },
        }
    }
}

fn format_caught_error(err: rquickjs::CaughtError<'_>) -> String {
    match err {
        rquickjs::CaughtError::Exception(exc) => {
            let msg = exc.message().unwrap_or_else(|| format!("{exc:?}"));
            if let Some(stack) = exc.stack() {
                if !stack.is_empty() {
                    return format!("{msg}\n{stack}");
                }
            }
            msg
        }
        other => format!("{other}"),
    }
}

fn build_prelude(tool_names_json: &str) -> String {
    format!(
        r#"
        (function() {{
          const TOOL_NAMES = {tool_names_json};
          const TOOL_SET = new Set(TOOL_NAMES);

          function levenshtein(a, b) {{
            const m = a.length, n = b.length;
            const dp = Array.from({{ length: m + 1 }}, () => new Array(n + 1).fill(0));
            for (let i = 0; i <= m; i++) dp[i][0] = i;
            for (let j = 0; j <= n; j++) dp[0][j] = j;
            for (let i = 1; i <= m; i++) {{
              for (let j = 1; j <= n; j++) {{
                const cost = a[i - 1] === b[j - 1] ? 0 : 1;
                dp[i][j] = Math.min(dp[i - 1][j] + 1, dp[i][j - 1] + 1, dp[i - 1][j - 1] + cost);
              }}
            }}
            return dp[m][n];
          }}

          function suggest(name, candidates) {{
            let best = null, bestDist = 4;
            for (const c of candidates) {{
              const d = levenshtein(name.toLowerCase(), c.toLowerCase());
              if (d < bestDist) {{ bestDist = d; best = c; }}
            }}
            return best;
          }}

          function invokeTool(name, args) {{
            const payload = args === undefined ? "{{}}" : JSON.stringify(args);
            const raw = __codemode_call(name, payload);
            const res = JSON.parse(raw);
            if (!res.ok) {{
              throw new Error(res.error || ("Tool failed: " + name));
            }}
            return res.value;
          }}

          const baseTools = Object.create(null);
          const namespaces = Object.create(null);

          for (const fullName of TOOL_NAMES) {{
            const fn = (args) => invokeTool(fullName, args);
            baseTools[fullName] = fn;
            const dot = fullName.indexOf(".");
            if (dot > 0) {{
              const ns = fullName.slice(0, dot);
              const sub = fullName.slice(dot + 1);
              if (!namespaces[ns]) namespaces[ns] = Object.create(null);
              namespaces[ns][sub] = fn;
            }}
          }}

          for (const ns of Object.keys(namespaces)) {{
            const nsObj = namespaces[ns];
            const nsKeys = Object.keys(nsObj);
            baseTools[ns] = new Proxy(nsObj, {{
              get(target, prop) {{
                if (typeof prop === "symbol") return undefined;
                if (prop in target) return target[prop];
                const s = suggest(String(prop), nsKeys);
                const hint = s ? ` Did you mean tools.${{ns}}.${{s}}?` : "";
                throw new TypeError(`tools.${{ns}}.${{String(prop)}} does not exist.${{hint}}`);
              }}
            }});
          }}

          globalThis.__cm_tools = new Proxy(baseTools, {{
            get(target, prop) {{
              if (typeof prop === "symbol") return undefined;
              if (prop in target) return target[prop];
              const p = String(prop);
              if (p === "then") return undefined;
              const s = suggest(p, TOOL_NAMES);
              const hint = s ? ` Did you mean tools.${{s.includes(".") ? `["${{s}}"]` : s}}?` : "";
              throw new TypeError(`tools.${{p}} does not exist.${{hint}}`);
            }}
          }});

          function formatArg(a) {{
            if (typeof a === "string") return a;
            try {{ return JSON.stringify(a); }} catch (_) {{ return String(a); }}
          }}

          globalThis.__cm_text = function(msg) {{
            __codemode_emit(formatArg(msg));
          }};

          const logFn = (...args) => __codemode_emit(args.map(formatArg).join(" "));
          globalThis.__cm_console = {{
            log: logFn,
            info: logFn,
            warn: logFn,
            error: logFn,
          }};
        }})();
        "#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct EchoTool;
    impl CodemodeTool for EchoTool {
        fn name(&self) -> &str {
            "echo"
        }
        fn description(&self) -> &str {
            "Echoes input"
        }
        fn execute(&self, args: Value, _ctx: &ToolContext) -> Result<Value, String> {
            Ok(args.get("v").cloned().unwrap_or(Value::Null))
        }
    }

    #[test]
    fn t01_basic_execution() {
        let sb = CodemodeSandbox::new(vec![], SandboxOptions::default());
        let res = sb.execute("return 40 + 2;", None);
        assert!(res.ok, "{:?}", res.error);
        assert_eq!(res.value, Some(json!(42)));
    }

    #[test]
    fn t02_tool_call_with_await() {
        let sb = CodemodeSandbox::new(vec![Arc::new(EchoTool)], SandboxOptions::default());
        let res = sb.execute(r#"const r = await tools.echo({ v: "hi" }); return r;"#, None);
        assert!(res.ok, "{:?}", res.error);
        assert_eq!(res.value, Some(json!("hi")));
        assert_eq!(res.calls.len(), 1);
        assert_eq!(res.calls[0].status, CallStatus::Ok);
    }

    #[test]
    fn t03_infinite_loop_timeout() {
        let sb = CodemodeSandbox::new(vec![], SandboxOptions::default());
        let start = Instant::now();
        let res = sb.execute("while (true) {}", Some(200));
        assert!(!res.ok);
        assert_eq!(res.error.as_ref().unwrap().kind, ErrorKind::Timeout);
        assert!(start.elapsed() < Duration::from_millis(1000));
    }

    #[test]
    fn t04_memory_limit_enforced() {
        let sb = CodemodeSandbox::new(
            vec![],
            SandboxOptions {
                timeout_ms: 5000,
                memory_limit_bytes: 16 * 1024 * 1024, // 16 MiB
            },
        );
        let res = sb.execute("return 'x'.repeat(32 * 1024 * 1024);", None);
        assert!(!res.ok);
        assert_eq!(res.error.as_ref().unwrap().kind, ErrorKind::Script);
    }

    #[test]
    fn t06_output_helpers() {
        let sb = CodemodeSandbox::new(vec![], SandboxOptions::default());
        let res = sb.execute(r#"text("Line 1"); console.log("Line 2"); return "ok";"#, None);
        assert!(res.ok, "{:?}", res.error);
        assert_eq!(res.output, vec!["Line 1", "Line 2"]);
    }

    #[test]
    fn t07_stalled_promise_fails_immediately() {
        let sb = CodemodeSandbox::new(vec![], SandboxOptions::default());
        let start = Instant::now();
        let res = sb.execute("await new Promise(() => {});", Some(5000));
        assert!(!res.ok);
        assert_eq!(res.error.as_ref().unwrap().kind, ErrorKind::Script);
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn t08_typo_suggestion() {
        let sb = CodemodeSandbox::new(vec![Arc::new(EchoTool)], SandboxOptions::default());
        let res = sb.execute("return tools.ech({ v: 1 });", None);
        assert!(!res.ok);
        let msg = &res.error.as_ref().unwrap().message;
        assert!(msg.contains("Did you mean tools.echo?"), "got: {msg}");
    }
}
