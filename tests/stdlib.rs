use agy_codemode::mcp::{CodemodeServer, McpServerConfig, DEFAULT_MAX_OUTPUT_BYTES};
use std::fs;
use std::process::Command;
use tempfile::TempDir;

fn assert_eval(server: &CodemodeServer, code: &str, expected: &[&str]) -> String {
    let (out, is_err) = server.run_code(code, None, None);
    assert!(!is_err, "unexpected error: {out}");
    for needle in expected {
        assert!(out.contains(needle), "missing {needle:?} in {out}");
    }
    out
}

#[test]
fn stdlib_fs_and_batch_helpers_work() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("a.txt"), "line1\nTODO alpha\nline3\nline4\nTODO beta\nline6\n").unwrap();
    fs::write(dir.path().join("b.txt"), "hello\nTODO gamma\nworld\n").unwrap();
    fs::write(dir.path().join("cfg.json"), r#"{"name":"demo","v":2}"#).unwrap();
    let server = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();

    let code = r#"
        const sl = lib.slices([{ file: "a.txt", startLine: 2, endLine: 3 }, { path: "b.txt", start: 1, end: 2 }]);
        const slPos = lib.slices("b.txt", 1, 2);
        const around = lib.aroundLine("a.txt", 2, 1);
        const gs = lib.grepSummary("TODO");
        const gsSwap = lib.grepSummary(".", "TODO");
        const gc = lib.grepContext("TODO", { radius: 1, maxHits: 2 });
        const sc = lib.scanFiles("*.txt", (src, f) => src.includes("TODO") ? f : null);
        return {
            slicesCount: sl.length, slice0: sl[0].text, slPosLen: slPos.length,
            aroundStart: around.start, gsTotal: gs.totalHits, gsSwapTotal: gsSwap.totalHits,
            gcLen: gc.length, scMatched: sc.matched,
            cfgV: lib.readJson("cfg.json").v, treeTotal: lib.tree(".", { maxDepth: 2 }).total,
            lfLen: lib.listFiles(".").length,
        };
    "#;
    assert_eval(
        &server,
        code,
        &[
            "\"slicesCount\": 2", "2: TODO alpha", "\"slPosLen\": 1",
            "\"gsTotal\": 3", "\"gsSwapTotal\": 3", "\"cfgV\": 2", "\"treeTotal\": 3",
        ],
    );

    assert_eval(
        &server,
        r#"return lib.batchReplace("*.txt", "TODO", "DONE");"#,
        &["\"filesChanged\": 2", "\"replacements\": 3"],
    );
    assert!(fs::read_to_string(dir.path().join("a.txt")).unwrap().contains("TODO"));
    let (apply_out, apply_err) = server.apply_staged();
    assert!(!apply_err, "apply error: {apply_out}");
    assert!(fs::read_to_string(dir.path().join("a.txt")).unwrap().contains("DONE alpha"));
}

#[test]
fn stdlib_markdown_and_git_tools_work() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("SPEC.md"),
        "# Title\nIntro\n## Arch\n```md\n## Fake\n```\nBody\n## Workflows\nWorkflow details\n",
    )
    .unwrap();
    let run_git = |args: &[&str]| {
        let st = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .status()
            .unwrap();
        assert!(st.success(), "git {:?} failed", args);
    };
    run_git(&["init", "-q"]);
    run_git(&["add", "SPEC.md"]);
    run_git(&["commit", "-q", "-m", "initial commit"]);
    fs::write(dir.path().join("untracked.txt"), "new\n").unwrap();

    let server = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();
    let out = assert_eval(
        &server,
        r#"
        const headings = lib.toc("SPEC.md");
        const sec = lib.sections("SPEC.md", /workflow/i);
        const st = lib.git.status(".");
        const lg = lib.git.log(".", 5);
        const ms = lib.git.multiStatus(["."], { log: 1 });
        return {
            hCount: headings.length, secText: sec.sections[0].text,
            clean: st.clean, untracked: st.untracked,
            firstSubj: lg.commits[0].subject, msLen: ms.length,
        };
        "#,
        &[
            "\"hCount\": 3", "Workflow details",
            "\"clean\": false", "\"untracked\": 1",
            "\"firstSubj\": \"initial commit\"", "\"msLen\": 1",
        ],
    );
    assert!(!out.contains("Fake"), "fenced heading leaked: {out}");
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
