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
            "\"slicesCount\":2", "2: TODO alpha", "\"slPosLen\":1",
            "\"gsTotal\":3", "\"gsSwapTotal\":3", "\"cfgV\":2", "\"treeTotal\":3",
        ],
    );

    assert_eval(
        &server,
        r#"return lib.batchReplace("*.txt", "TODO", "DONE");"#,
        &["\"filesChanged\":2", "\"replacements\":3"],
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
            "\"hCount\":3", "Workflow details",
            "\"clean\":false", "\"untracked\":1",
            "\"firstSubj\":\"initial commit\"", "\"msLen\":1",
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

#[test]
fn markdown_edge_cases_crlf_regex_g_and_max_bytes() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("CRLF.md"),
        "# Top\r\nIntro\r\n## Item\r\nLine A\r\nLine B\r\n## Item\r\nCafé line\r\n",
    )
    .unwrap();
    fs::write(dir.path().join("NO_NL.md"), "# Only\nLast line").unwrap();
    let server = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();

    assert_eval(
        &server,
        r#"
        const toc = lib.toc("CRLF.md");
        const secG = lib.sections("CRLF.md", /Item/g);
        const secCap = lib.sections("CRLF.md", /Item/i, { maxBytes: 24 });
        const noNl = lib.toc("NO_NL.md");
        return {
            tocEnd: toc[2].endLine,
            hasCR: secG.sections[0].text.includes("\r"),
            matchedG: secG.matched,
            gotG: secG.sections.length,
            truncG: secG.truncated,
            capTrunc: secCap.truncated,
            capLen: secCap.sections.length,
            noNlEnd: noNl[0].endLine,
        };
        "#,
        &[
            "\"tocEnd\":7",
            "\"hasCR\":false",
            "\"matchedG\":2",
            "\"gotG\":2",
            "\"truncG\":false",
            "\"capTrunc\":true",
            "\"noNlEnd\":2",
        ],
    );
}

#[test]
fn grep_count_truncation_and_multi_grep() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("one.txt"),
        "ALPHA 1\nALPHA 2\nALPHA 3\nbeta 1\n",
    )
    .unwrap();
    fs::write(dir.path().join("two.txt"), "ALPHA 4\nBETA 2\n").unwrap();
    let server = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();

    assert_eval(
        &server,
        r#"
        const exact = lib.grepCount("ALPHA");
        const capped = lib.grepCount("ALPHA", { maxResults: 2 });
        const sumCap = lib.grepSummary("ALPHA", { maxResults: 2 });
        const multi = lib.multiGrep(["ALPHA", /beta/i]);
        return {
            exactCount: exact.count,
            exactFiles: exact.files,
            exactTrunc: exact.truncated,
            cappedCount: capped.count,
            cappedTrunc: capped.truncated,
            sumTrunc: sumCap.truncated,
            multiLen: multi.length,
            multi0: multi[0].totalHits,
            multi1: multi[1].totalHits,
        };
        "#,
        &[
            "\"exactCount\":4",
            "\"exactFiles\":2",
            "\"exactTrunc\":false",
            "\"cappedCount\":2",
            "\"cappedTrunc\":true",
            "\"sumTrunc\":true",
            "\"multiLen\":2",
            "\"multi0\":4",
            "\"multi1\":2",
        ],
    );
}

#[test]
fn git_ceiling_worktrees_and_diff_policy() {
    let parent = TempDir::new().unwrap();
    let run_git = |cwd: &std::path::Path, args: &[&str]| {
        let st = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .status()
            .unwrap();
        assert!(st.success(), "git {:?} failed in {:?}", args, cwd);
    };

    // Parent is a git repo; child_ws is NOT a git repo. Ceiling must block parent discovery.
    run_git(parent.path(), &["init", "-q"]);
    let child_ws = parent.path().join("child_ws");
    fs::create_dir(&child_ws).unwrap();
    let child_server = CodemodeServer::new(McpServerConfig::new(child_ws.clone())).unwrap();
    let (_out, is_err) = child_server.run_code(r#"return lib.git.status(".");"#, None, None);
    assert!(is_err, "git.status must not leak parent git repo outside workspace");

    // Now test worktrees and diff inside an authorized workspace repo.
    let ws = TempDir::new().unwrap();
    let repo = ws.path().join("repo");
    fs::create_dir(&repo).unwrap();
    fs::write(repo.join("tracked.txt"), "v1\n").unwrap();
    fs::write(repo.join("staged.txt"), "s1\n").unwrap();
    run_git(&repo, &["init", "-q", "-b", "main"]);
    run_git(&repo, &["add", "tracked.txt", "staged.txt"]);
    run_git(&repo, &["commit", "-q", "-m", "init"]);

    // Add a secondary worktree inside the workspace.
    let wt2 = ws.path().join("wt2");
    run_git(&repo, &["worktree", "add", "-q", "-b", "feat", wt2.to_str().unwrap()]);

    fs::write(repo.join("tracked.txt"), "v2\n").unwrap();
    fs::write(repo.join("staged.txt"), "s2\n").unwrap();
    run_git(&repo, &["add", "staged.txt"]);

    let server = CodemodeServer::new(McpServerConfig::new(ws.path().to_path_buf())).unwrap();
    assert_eval(
        &server,
        r#"
        const wts = lib.git.worktrees("repo");
        const dUnstaged = lib.git.diff("repo", { paths: ["tracked.txt"] });
        const dStaged = lib.git.diff("repo", { staged: true });
        return {
            wtCount: wts.worktrees.length,
            branches: wts.worktrees.map(w => w.branch).sort(),
            hasV2: dUnstaged.diff.includes("+v2"),
            hasS2: dStaged.diff.includes("+s2"),
        };
        "#,
        &[
            "\"wtCount\":2",
            "\"feat\"",
            "\"main\"",
            "\"hasV2\":true",
            "\"hasS2\":true",
        ],
    );

    // Protected .env modified in git must cause broad git.diff() to be denied.
    fs::write(repo.join(".env"), "SECRET=1\n").unwrap();
    run_git(&repo, &["add", "-f", ".env"]);
    run_git(&repo, &["commit", "-q", "-m", "add env"]);
    fs::write(repo.join(".env"), "SECRET=2\n").unwrap();
    let (err_out, is_err) = server.run_code(r#"return lib.git.diff("repo");"#, None, None);
    assert!(is_err, "broad git.diff must deny protected .env: {err_out}");
    assert!(!err_out.contains("SECRET=2"), "secret leaked in error: {err_out}");
}

#[test]
fn ripwire_connect_validates_arguments() {
    let dir = TempDir::new().unwrap();
    let server = CodemodeServer::new(McpServerConfig::new(dir.path().to_path_buf())).unwrap();
    let (_out, err1) = server.run_code(r#"return lib.rw.connect(["onlyOne"]);"#, None, None);
    assert!(err1, "connect with <2 symbols should fail");
    let (_out, err2) = server.run_code(r#"return lib.rw.connect(["dup", "dup"]);"#, None, None);
    assert!(err2, "connect with duplicate symbols should fail");
    let (_out, err3) = server.run_code(r#"return lib.rw.connect(["a,b", "c"]);"#, None, None);
    assert!(err3, "connect with comma in symbol should fail");
}
