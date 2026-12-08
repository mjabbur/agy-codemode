use agy_codemode::mcp::{CodemodeServer, McpServerConfig};
use std::env;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        run_mcp(None);
        return;
    }

    match args[0].as_str() {
        "--version" | "-V" => {
            println!("cm {}", env!("CARGO_PKG_VERSION"));
        }
        "--help" | "-h" | "help" => {
            print_usage();
        }
        "mcp" => {
            let ws = parse_workspace_flag(&args[1..]);
            run_mcp(ws);
        }
        "run" => {
            run_cli(&args[1..]);
        }
        other => {
            eprintln!("Unknown subcommand: {other}");
            print_usage();
            process::exit(2);
        }
    }
}

fn print_usage() {
    eprintln!(
        "Usage:\n  cm [mcp] [--workspace DIR]\n  cm run [--workspace DIR] [--apply] <code | ->\n  cm --version"
    );
}

fn parse_workspace_flag(args: &[String]) -> Option<PathBuf> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--workspace" && i + 1 < args.len() {
            return Some(PathBuf::from(&args[i + 1]));
        }
        if let Some(val) = args[i].strip_prefix("--workspace=") {
            return Some(PathBuf::from(val));
        }
        i += 1;
    }
    None
}

fn resolve_workspace(flag: Option<PathBuf>) -> PathBuf {
    resolve_workspace_from(
        flag,
        env::var_os("CODEMODE_WORKSPACE").map(PathBuf::from),
        env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        env::var_os("PLUGIN_ROOT").map(PathBuf::from),
        env::var_os("PWD").map(PathBuf::from),
    )
}

fn canonical_or_owned(p: &std::path::Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

fn resolve_workspace_from(
    flag: Option<PathBuf>,
    env_workspace: Option<PathBuf>,
    current_dir: PathBuf,
    plugin_root: Option<PathBuf>,
    env_pwd: Option<PathBuf>,
) -> PathBuf {
    if let Some(ws) = flag {
        return ws;
    }
    if let Some(ws) = env_workspace.filter(|p| !p.as_os_str().is_empty()) {
        return ws;
    }

    // Antigravity launches plugin-bundled MCP servers with cwd = PLUGIN_ROOT
    // while preserving the user's active workspace in the inherited PWD env var.
    if let Some(pr) = plugin_root.filter(|p| !p.as_os_str().is_empty()) {
        let cur_c = canonical_or_owned(&current_dir);
        let pr_c = canonical_or_owned(&pr);
        if cur_c == pr_c || cur_c.starts_with(&pr_c) {
            if let Some(pwd) = env_pwd.filter(|p| !p.as_os_str().is_empty()) {
                if pwd.is_dir() && canonical_or_owned(&pwd) != pr_c {
                    return pwd;
                }
            }
        }
    }

    current_dir
}

fn run_mcp(ws_flag: Option<PathBuf>) {
    let ws = resolve_workspace(ws_flag);
    let mut server = match CodemodeServer::new(McpServerConfig::new(ws)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("agy-codemode fatal init error: {e}");
            process::exit(1);
        }
    };
    let stdin = io::stdin();
    let stdout = io::stdout();
    if let Err(e) = server.serve_stdio(stdin.lock(), stdout.lock()) {
        eprintln!("agy-codemode stdio error: {e}");
        process::exit(1);
    }
}

fn run_cli(args: &[String]) {
    let mut ws: Option<PathBuf> = None;
    let mut apply = false;
    let mut code_arg: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--workspace" if i + 1 < args.len() => {
                ws = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--apply" => {
                apply = true;
                i += 1;
            }
            other if other.starts_with("--workspace=") => {
                ws = Some(PathBuf::from(other.trim_start_matches("--workspace=")));
                i += 1;
            }
            other => {
                code_arg = Some(other.to_string());
                i += 1;
            }
        }
    }

    let code = match code_arg.as_deref() {
        Some("-") => {
            let mut buf = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut buf) {
                eprintln!("failed to read stdin: {e}");
                process::exit(1);
            }
            buf
        }
        Some(c) => c.to_string(),
        None => {
            eprintln!("Missing JS code argument (or '-' for stdin).");
            process::exit(2);
        }
    };

    let server = match CodemodeServer::new(McpServerConfig::new(resolve_workspace(ws))) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("init error: {e}");
            process::exit(1);
        }
    };

    let (out, is_err) = server.run_code(&code, None, None);
    println!("{out}");
    if is_err {
        process::exit(1);
    }
    if apply {
        let (apply_out, apply_err) = server.apply_staged();
        println!("{apply_out}");
        if apply_err {
            process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn resolve_workspace_prefers_pwd_when_spawned_inside_plugin_root() {
        let plugin_dir = TempDir::new().unwrap();
        let active_ws = TempDir::new().unwrap();

        let resolved = resolve_workspace_from(
            None,
            None,
            plugin_dir.path().to_path_buf(),
            Some(plugin_dir.path().to_path_buf()),
            Some(active_ws.path().to_path_buf()),
        );
        assert_eq!(resolved, active_ws.path());
    }

    #[test]
    fn resolve_workspace_flag_and_env_take_precedence() {
        let plugin_dir = TempDir::new().unwrap();
        let active_ws = TempDir::new().unwrap();
        let explicit_ws = TempDir::new().unwrap();

        let from_flag = resolve_workspace_from(
            Some(explicit_ws.path().to_path_buf()),
            Some(active_ws.path().to_path_buf()),
            plugin_dir.path().to_path_buf(),
            Some(plugin_dir.path().to_path_buf()),
            Some(active_ws.path().to_path_buf()),
        );
        assert_eq!(from_flag, explicit_ws.path());

        let from_env = resolve_workspace_from(
            None,
            Some(explicit_ws.path().to_path_buf()),
            plugin_dir.path().to_path_buf(),
            Some(plugin_dir.path().to_path_buf()),
            Some(active_ws.path().to_path_buf()),
        );
        assert_eq!(from_env, explicit_ws.path());
    }

    #[test]
    fn resolve_workspace_keeps_cwd_outside_plugin_root() {
        let cli_cwd = TempDir::new().unwrap();
        let other_pwd = TempDir::new().unwrap();

        let resolved = resolve_workspace_from(
            None,
            None,
            cli_cwd.path().to_path_buf(),
            None,
            Some(other_pwd.path().to_path_buf()),
        );
        assert_eq!(resolved, cli_cwd.path());
    }
}
