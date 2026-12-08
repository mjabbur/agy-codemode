use agy_codemode::mcp::{CodemodeServer, McpServerConfig};
use serde_json::json;
use std::fs;
use tempfile::TempDir;

#[test]
fn mcp_roots_reconfigures_workspace() {
    let plugin_dir = TempDir::new().unwrap();
    fs::write(plugin_dir.path().join("plugin.json"), "{}\n").unwrap();

    let ws_parent = TempDir::new().unwrap();
    let ws_dir = ws_parent.path().join("my workspace");
    fs::create_dir_all(&ws_dir).unwrap();
    fs::write(ws_dir.join("target.txt"), "from active workspace\n").unwrap();

    let mut srv =
        CodemodeServer::new(McpServerConfig::new(plugin_dir.path().to_path_buf())).unwrap();

    let _ = srv
        .handle_jsonrpc(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "roots": { "listChanged": true } }
            }
        }))
        .unwrap();

    let roots_req = srv
        .handle_jsonrpc(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }))
        .expect("expected roots/list request");
    assert_eq!(roots_req["method"], "roots/list");
    let req_id = roots_req["id"].as_str().unwrap().to_string();

    let uri = format!("file://{}", ws_dir.to_string_lossy().replace(' ', "%20"));
    let ack = srv.handle_jsonrpc(&json!({
        "jsonrpc": "2.0",
        "id": req_id,
        "result": {
            "roots": [{ "uri": uri, "name": "active" }]
        }
    }));
    assert!(ack.is_none());

    let run = srv
        .handle_jsonrpc(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "run",
                "arguments": {
                    "code": "return await tools.readFile({ path: 'target.txt' });"
                }
            }
        }))
        .unwrap();
    assert_eq!(run["result"]["isError"], false);
    let text = run["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("from active workspace"));
}
