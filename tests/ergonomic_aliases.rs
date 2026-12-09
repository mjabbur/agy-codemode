use agy_codemode::mcp::{CodemodeServer, McpServerConfig};
use std::fs;
use tempfile::TempDir;

#[test]
fn ergonomic_parameter_aliases_and_positional_args_work() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("sample.txt"), "alpha beta
gamma delta
").unwrap();

    let srv = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();

    // Positional string args + aliases (pattern -> query, target/replacement -> oldText/newText, file -> path)
    let code = r#"
      const files = await tools.glob("*.txt");
      const raw = await tools.readFile("sample.txt");
      const sliced = await tools.readFile({ file: "sample.txt", start_line: 2, end_line: 2 });
      const hits = await tools.grep({ pattern: "gamma", path: "sample.txt" });
      await tools.editFile({ file_path: "sample.txt", target: "beta", replacement: "BETA" });
      return { files, rawLen: raw.length, sliced: sliced.trim(), hitCount: hits.length };
    "#;

    let (out, is_err) = srv.run_code(code, None, None);
    assert!(!is_err, "expected ok, got: {out}");
    assert!(out.contains(r#""hitCount": 1"#), "unexpected out: {out}");
    assert!(out.contains("M sample.txt (+1/-1)"), "expected staged stat: {out}");

    let (apply_out, apply_err) = srv.apply_staged();
    assert!(!apply_err, "apply failed: {apply_out}");
    assert_eq!(
        fs::read_to_string(dir.path().join("sample.txt")).unwrap(),
        "alpha BETA
gamma delta
"
    );
}
