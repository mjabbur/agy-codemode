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
            println!("agy-codemode {}", env!("CARGO_PKG_VERSION"));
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
        "Usage:\n  agy-codemode [mcp] [--workspace DIR]\n  agy-codemode run [--workspace DIR] [--apply] <code | ->\n  agy-codemode --version"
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
    flag.or_else(|| env::var_os("CODEMODE_WORKSPACE").map(PathBuf::from))
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

fn run_mcp(ws_flag: Option<PathBuf>) {
    let ws = resolve_workspace(ws_flag);
    let server = match CodemodeServer::new(McpServerConfig::new(ws)) {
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
