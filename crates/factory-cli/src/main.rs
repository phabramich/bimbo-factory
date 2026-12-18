mod mcp;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use factory_server::{seed_demo_repo, serve_with_shutdown, FactoryServerConfig, FactoryState};
use serde_json::{json, Value};
use tracing::info;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "bimbo-factory",
    version,
    about = "BIM Design Factory — repository, branching, 3D MR review & CI gates on top of bimbo-core"
)]
struct Cli {
    /// Server base URL for remote commands
    #[arg(long, global = true, default_value = "http://127.0.0.1:4100")]
    server: String,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start the unified HTTP + WebSocket server (Factory UI + BIMbo Studio + API)
    Serve {
        #[arg(long, default_value = "127.0.0.1:4100")]
        addr: SocketAddr,
        #[arg(long, default_value = ".factory-data")]
        data_dir: PathBuf,
        #[arg(long)]
        web_dir: Option<PathBuf>,
        #[arg(long)]
        studio_dir: Option<PathBuf>,
        #[arg(long)]
        seed_demo: bool,
        /// Open the Swiss Dwellings water supply and drainage review.
        #[arg(long, conflicts_with = "seed_demo")]
        seed_plumbing: bool,
        /// Run engineering checks automatically and enforce blocking gates at merge.
        #[arg(long)]
        automatic_checks: bool,
    },
    /// Seed (or reset) the "jk-rechnoy" demonstration repository
    SeedDemo {
        #[arg(long)]
        reset: bool,
    },
    /// List repositories
    Repos,
    /// Create a new repository
    CreateRepo {
        slug: String,
        name: String,
        #[arg(long, default_value = "")]
        description: String,
    },
    /// List branches of a repository
    Branches { slug: String },
    /// Create a branch from an existing ref
    Branch {
        slug: String,
        name: String,
        #[arg(long, default_value = "main")]
        from: String,
    },
    /// Commit live workspace changes on a branch
    Commit {
        slug: String,
        #[arg(long)]
        branch: String,
        #[arg(short, long)]
        message: String,
        #[arg(long, default_value = "architect")]
        author: String,
    },
    /// List merge requests in a repository
    Mrs { slug: String },
    /// Create a merge request
    MrCreate {
        slug: String,
        #[arg(long)]
        source: String,
        #[arg(long, default_value = "main")]
        target: String,
        #[arg(long)]
        title: String,
        #[arg(long, default_value = "")]
        description: String,
        #[arg(long, default_value = "architect")]
        author: String,
    },
    /// Re-run CI + AI gates on a merge request
    MrCheck { slug: String, number: u64 },
    /// Merge an approved merge request
    MrMerge {
        slug: String,
        number: u64,
        #[arg(long, default_value = "lead-architect")]
        author: String,
    },
    /// Run Factory MCP JSON-RPC 2.0 server over stdio
    Mcp {
        /// Optional local Factory data directory (runs embedded without HTTP server).
        /// When omitted, forwards calls to --server.
        #[arg(long)]
        data_dir: Option<PathBuf>,
    },
}

fn discover_dir(explicit: Option<PathBuf>, candidates: &[&str]) -> Option<PathBuf> {
    if let Some(dir) = explicit {
        return Some(dir);
    }
    for cand in candidates {
        let p = PathBuf::from(cand);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn send_http(method: &str, url: &str, body: Option<Value>) -> Result<Value, String> {
    let agent = ureq::Agent::new();
    let resp = match (method, body) {
        ("GET", _) => agent.get(url).call(),
        ("POST", Some(val)) => agent.post(url).send_json(val),
        ("POST", None) => agent.post(url).call(),
        _ => return Err(format!("unsupported HTTP method: {method}")),
    };
    match resp {
        Ok(ok) => ok
            .into_json::<Value>()
            .map_err(|e| format!("failed to parse JSON response: {e}")),
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            Err(format!("HTTP {code}: {text}"))
        }
        Err(err) => Err(err.to_string()),
    }
}

fn run_remote(server: &str, cmd: Command) -> Result<(), String> {
    let base = server.trim_end_matches('/');
    let out = match cmd {
        Command::SeedDemo { reset } => send_http(
            "POST",
            &format!("{base}/factory/api/v1/demo/seed"),
            Some(json!({ "reset": reset })),
        )?,
        Command::Repos => send_http("GET", &format!("{base}/factory/api/v1/repos"), None)?,
        Command::CreateRepo {
            slug,
            name,
            description,
        } => send_http(
            "POST",
            &format!("{base}/factory/api/v1/repos"),
            Some(json!({ "slug": slug, "name": name, "description": description })),
        )?,
        Command::Branches { slug } => send_http(
            "GET",
            &format!("{base}/factory/api/v1/repos/{slug}/branches"),
            None,
        )?,
        Command::Branch { slug, name, from } => send_http(
            "POST",
            &format!("{base}/factory/api/v1/repos/{slug}/branches"),
            Some(json!({ "name": name, "fromRef": from })),
        )?,
        Command::Commit {
            slug,
            branch,
            message,
            author,
        } => send_http(
            "POST",
            &format!("{base}/factory/api/v1/repos/{slug}/commits"),
            Some(json!({ "branch": branch, "message": message, "author": author })),
        )?,
        Command::Mrs { slug } => send_http(
            "GET",
            &format!("{base}/factory/api/v1/repos/{slug}/mrs"),
            None,
        )?,
        Command::MrCreate {
            slug,
            source,
            target,
            title,
            description,
            author,
        } => send_http(
            "POST",
            &format!("{base}/factory/api/v1/repos/{slug}/mrs"),
            Some(json!({
                "sourceBranch": source,
                "targetBranch": target,
                "title": title,
                "description": description,
                "author": author,
            })),
        )?,
        Command::MrCheck { slug, number } => send_http(
            "POST",
            &format!("{base}/factory/api/v1/repos/{slug}/mrs/{number}/check"),
            None,
        )?,
        Command::MrMerge {
            slug,
            number,
            author,
        } => send_http(
            "POST",
            &format!("{base}/factory/api/v1/repos/{slug}/mrs/{number}/merge"),
            Some(json!({ "author": author })),
        )?,
        Command::Serve { .. } | Command::Mcp { .. } => return Ok(()),
    };
    let pretty = serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?;
    println!("{pretty}");
    Ok(())
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Serve {
            addr,
            data_dir,
            web_dir,
            studio_dir,
            seed_demo,
            seed_plumbing,
            automatic_checks,
        } => {
            let resolved_web = discover_dir(web_dir, &["web/dist", "./dist"]);
            let resolved_studio = discover_dir(
                studio_dir,
                &[
                    "vendor/bimbo-core/clients/viewer/dist",
                    "../bimbo-core/clients/viewer/dist",
                    "../../bimbo-core/clients/viewer/dist",
                ],
            );

            let state = match FactoryState::open(&data_dir) {
                Ok(s) => s.with_automatic_checks(automatic_checks),
                Err(err) => {
                    eprintln!("failed to open factory store: {}", err.body.message);
                    return ExitCode::FAILURE;
                }
            };

            if seed_demo || seed_plumbing {
                let demo = if seed_plumbing {
                    factory_server::seed_plumbing_demo(&state)
                } else {
                    seed_demo_repo(&state, false)
                };
                match demo {
                    Ok(res) => info!("{}", res.message),
                    Err(err) => {
                        eprintln!("failed to seed demo repo: {}", err.body.message);
                        return ExitCode::FAILURE;
                    }
                }
            }

            info!("BIMbo Design Factory listening on http://{addr}");
            if let Some(ref w) = resolved_web {
                info!("Factory Web UI: {} -> http://{addr}/", w.display());
            } else {
                info!("Factory Web UI dist not found (API-only mode; pass --web-dir)");
            }
            if let Some(ref s) = resolved_studio {
                info!("BIMbo 3D Studio: {} -> http://{addr}/studio/", s.display());
            } else {
                info!("BIMbo 3D Studio dist not found (pass --studio-dir)");
            }

            let rt = match tokio::runtime::Runtime::new() {
                Ok(rt) => rt,
                Err(err) => {
                    eprintln!("failed to build tokio runtime: {err}");
                    return ExitCode::FAILURE;
                }
            };

            let cfg = FactoryServerConfig {
                web_dir: resolved_web,
                studio_dir: resolved_studio,
            };

            let res = rt.block_on(async move {
                serve_with_shutdown(state, addr, cfg, async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await
            });
            if let Err(err) = res {
                eprintln!("server error: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Command::Mcp { data_dir } => {
            if let Err(err) = mcp::run_stdio(data_dir, &cli.server) {
                eprintln!("mcp error: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        other => {
            if let Err(err) = run_remote(&cli.server, other) {
                eprintln!("error: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
    }
}
