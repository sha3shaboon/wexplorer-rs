//! wex-search: the file name index behind wexplorer's instant search.
//!
//! - `--service`: run by the Service Control Manager as LocalSystem (setup
//!   installs it for an everyone-install). Lists every fixed NTFS volume's
//!   file table, follows each change journal, and answers on
//!   `\\.\pipe\wexplorer-search` with only what the asking user can see.
//! - `--user`: without the service, the shell starts one per user. It walks
//!   the user's own folders and follows them with change notifications, and
//!   answers on a pipe only that user can open.
//! - `--query TEXT [--scope DIR] [--limit N] [--out FILE]`: ask, print the
//!   answer as JSON. `--status`: how the index is doing.
//!   `--wait-ready SECONDS`: wait until it has listed everything.
//! - `--install` and `--uninstall`: the service (as administrator).

#[cfg(windows)]
mod server;
#[cfg(windows)]
mod shared;
#[cfg(windows)]
mod svc;
#[cfg(windows)]
mod volumes;
#[cfg(windows)]
mod walker;

#[cfg(windows)]
#[derive(Debug, Default)]
struct Args {
    service: bool,
    user: bool,
    roots: Vec<String>,
    query: Option<String>,
    scope: Option<String>,
    limit: usize,
    out: Option<std::path::PathBuf>,
    status: bool,
    wait_ready: Option<f64>,
    install: bool,
    uninstall: bool,
    crash_test: Option<String>,
}

#[cfg(windows)]
fn parse_args() -> Result<Args, String> {
    let mut a = Args { limit: 50, ..Default::default() };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--service" => a.service = true,
            "--user" => a.user = true,
            "--roots" => a.roots = value("--roots")?.split(';').filter(|s| !s.is_empty()).map(str::to_owned).collect(),
            "--query" => a.query = Some(value("--query")?),
            "--scope" => a.scope = Some(value("--scope")?),
            "--limit" => a.limit = value("--limit")?.parse().map_err(|_| "--limit needs a number")?,
            "--out" => a.out = Some(value("--out")?.into()),
            "--status" => a.status = true,
            "--wait-ready" => a.wait_ready = Some(value("--wait-ready")?.parse().map_err(|_| "--wait-ready needs seconds")?),
            "--install" => a.install = true,
            "--uninstall" => a.uninstall = true,
            "--crash-test" => a.crash_test = Some(value("--crash-test")?),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(a)
}

#[cfg(windows)]
fn print_answer(r: &wex_core::findex::proto::Response, out: Option<&std::path::Path>) -> i32 {
    let line = r.to_line();
    match out {
        Some(p) => {
            if let Err(e) = std::fs::write(p, &line) {
                eprintln!("cannot write {}: {e}", p.display());
                return 1;
            }
        }
        None => print!("{line}"),
    }
    if r.error.is_some() {
        1
    } else {
        0
    }
}

#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};
    use wex_core::findex::proto::{self, Request, Response};

    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("wex-search: {e}");
            std::process::exit(2);
        }
    };
    let role = if args.service {
        "service"
    } else if args.user {
        "user"
    } else {
        "client"
    };
    wex_win::crash::install("wex-search", role, shared::log);
    if let Some(how) = &args.crash_test {
        wex_win::crash::crash_test(how);
        std::process::exit(3);
    }
    let code = if args.install {
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        let command = format!("\"{exe}\" --service");
        let spec = wex_win::service::Spec {
            name: proto::SERVICE_NAME,
            display: proto::SERVICE_DISPLAY,
            description: proto::SERVICE_DESCRIPTION,
            command: &command,
            privileges: svc::PRIVILEGES,
        };
        // An update: the running one stops, and the new exe starts.
        let _ = wex_win::service::stop(proto::SERVICE_NAME, Duration::from_secs(20));
        match wex_win::service::install(&spec).and_then(|_| wex_win::service::start(proto::SERVICE_NAME, Duration::from_secs(20))) {
            Ok(()) => {
                println!("installed and started {}", proto::SERVICE_NAME);
                0
            }
            Err(e) => {
                eprintln!("cannot install the search service: {}", e.message());
                1
            }
        }
    } else if args.uninstall {
        match wex_win::service::uninstall(proto::SERVICE_NAME) {
            Ok(()) => {
                // Its index, in LocalSystem's profile.
                let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
                let data = std::path::Path::new(&root).join(r"System32\config\systemprofile\AppData\Local\wexplorer\search");
                let _ = std::fs::remove_dir_all(&data);
                println!("removed {}", proto::SERVICE_NAME);
                0
            }
            Err(e) => {
                eprintln!("cannot remove the search service: {}", e.message());
                1
            }
        }
    } else if args.service {
        match svc::dispatch() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("wex-search --service is started by Windows: {e}");
                1
            }
        }
    } else if args.user {
        walker::run_user(args.roots.clone())
    } else if let Some(secs) = args.wait_ready {
        let t0 = Instant::now();
        let mut last = Response { error: Some("no answer".into()), ..Default::default() };
        while t0.elapsed().as_secs_f64() < secs {
            match wex_win::search::query(&Request::default(), Duration::from_secs(5)) {
                Ok(r) if r.ready => {
                    last = r;
                    last.ms = t0.elapsed().as_secs_f64() * 1000.0;
                    break;
                }
                Ok(r) => last = r,
                Err(e) => last = Response { error: Some(e), ..Default::default() },
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !last.ready && last.error.is_none() {
            last.error = Some(format!("not ready after {secs} s"));
        }
        print_answer(&last, args.out.as_deref())
    } else if args.status || args.query.is_some() {
        let req = Request::new(args.query.as_deref().unwrap_or(""), args.scope.as_deref(), args.limit);
        let r = wex_win::search::query(&req, Duration::from_secs(10)).unwrap_or_else(|e| Response { error: Some(e), ..Default::default() });
        print_answer(&r, args.out.as_deref())
    } else {
        eprintln!("wex-search: --service, --user, --query TEXT, --status, --wait-ready SECONDS, --install or --uninstall");
        2
    };
    std::process::exit(code);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("wex-search runs on Windows.");
}
