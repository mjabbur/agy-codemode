use agy_codemode::mcp::{CodemodeServer, McpServerConfig, DEFAULT_MAX_OUTPUT_BYTES};
use std::fs;
use tempfile::TempDir;

#[test]
fn stdlib_fs_and_batch_helpers_work() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("a.txt"),
        "line1\nTODO alpha\nline3\nline4\nTODO beta\nline6\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("b.txt"),
        "hello\nTODO gamma\nworld\n",
    )
    .unwrap();

    let server = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();

    // 1. slices + aroundLine + grepSummary + grepContext + scanFiles
    let code = r#"
        const sl = lib.slices([{ path: "a.txt", start: 2, end: 3 }, { path: "b.txt", start: 1, end: 2 }]);
        const around = lib.aroundLine("a.txt", 2, 1);
        const gs = lib.grepSummary("TODO");
        const gc = lib.grepContext("TODO", { radius: 1, maxHits: 2 });
        const sc = lib.scanFiles("*.txt", (src, f) => {
            const n = src.split("TODO").length - 1;
            return n > 0 ? { f, n } : null;
        });
        return {
            slicesCount: sl.length,
            slice0: sl[0].text,
            aroundStart: around.start,
            aroundEnd: around.end,
            gsTotal: gs.totalHits,
            gsFiles: gs.totalFiles,
            gcLen: gc.length,
            scMatched: sc.matched,
        };
    "#;
    let (out, is_err) = server.run_code(code, None, None);
    assert!(!is_err, "unexpected error: {out}");
    assert!(out.contains("\"slicesCount\": 2"), "{out}");
    assert!(out.contains("2: TODO alpha"), "{out}");
    assert!(out.contains("\"gsTotal\": 3"), "{out}");
    assert!(out.contains("\"gsFiles\": 2"), "{out}");
    assert!(out.contains("\"gcLen\": 2"), "{out}");
    assert!(out.contains("\"scMatched\": 2"), "{out}");

    // 2. batchReplace stages without touching disk until apply
    let (rep_out, rep_err) = server.run_code(
        r#"return lib.batchReplace("*.txt", "TODO", "DONE");"#,
        None,
        None,
    );
    assert!(!rep_err, "batchReplace error: {rep_out}");
    assert!(rep_out.contains("\"filesChanged\": 2"), "{rep_out}");
    assert!(rep_out.contains("\"replacements\": 3"), "{rep_out}");
    assert!(fs::read_to_string(dir.path().join("a.txt")).unwrap().contains("TODO"));

    let (apply_out, apply_err) = server.apply_staged();
    assert!(!apply_err, "apply error: {apply_out}");
    let after_a = fs::read_to_string(dir.path().join("a.txt")).unwrap();
    assert!(after_a.contains("DONE alpha") && !after_a.contains("TODO"));
}

#[test]
fn default_output_cap_is_4kib() {
    assert_eq!(DEFAULT_MAX_OUTPUT_BYTES, 4 * 1024);
    let dir = TempDir::new().unwrap();
    let server = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();
    let (out, is_err) = server.run_code(r#"return "x".repeat(10000);"#, None, None);
    assert!(!is_err);
    assert!(out.len() <= DEFAULT_MAX_OUTPUT_BYTES + 128, "len={}", out.len());
}
