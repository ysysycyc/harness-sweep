use clap::{Parser, Subcommand};
use harness_sweep::adapters::AdapterRegistry;
use harness_sweep::server::{run_server, ServerOptions};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Parser, Debug)]
#[command(
    name = "harness-sweep",
    version,
    about = "CLI + local Web UI cleaner for AI coding agent harnesses (Antigravity & more)"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Harness adapter ID (auto-detects installed harness if omitted)
    #[arg(long, global = true)]
    harness: Option<String>,

    /// Override data root directory (e.g. ~/.gemini/antigravity or a test copy)
    #[arg(long, global = true)]
    dir: Option<String>,

    /// Port for the local Web UI (default: 0 = random available port)
    #[arg(short, long, default_value_t = 0)]
    port: u16,

    /// Do not automatically open the browser when starting the Web UI
    #[arg(long)]
    no_open: bool,

    /// Disable per-session auth token (useful for Vite dev server proxy)
    #[arg(long, hide = true)]
    no_auth: bool,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Start the local Web UI server and open it in your browser (default)
    Ui {
        /// Port for the local Web UI (0 = random available port)
        #[arg(short, long, default_value_t = 0)]
        port: u16,

        /// Do not automatically open the browser
        #[arg(long)]
        no_open: bool,

        /// Disable per-session auth token (for frontend dev proxy)
        #[arg(long, hide = true)]
        no_auth: bool,
    },
    /// Run a read-only terminal scan and print disk usage summary
    Scan {
        /// Output full ScanReport as JSON
        #[arg(long)]
        json: bool,

        /// Number of largest sessions to display in summary table
        #[arg(long, default_value_t = 10)]
        top: usize,
    },
}

fn main() {
    let cli = Cli::parse();

    match cli.command {
        Some(Commands::Scan { json, top }) => {
            let target_harness = resolve_cli_harness(cli.harness.as_deref());
            if let Err(err) = run_cli_scan(&target_harness, cli.dir.as_deref(), json, top) {
                eprintln!("Error: {err}");
                std::process::exit(1);
            }
        }
        Some(Commands::Ui {
            port,
            no_open,
            no_auth,
        }) => {
            let opts = ServerOptions {
                host: "127.0.0.1".to_string(),
                port,
                initial_dir: cli.dir,
                initial_harness: cli.harness,
                open_browser: !no_open,
                auth_token: if no_auth {
                    None
                } else {
                    Some(Uuid::new_v4().simple().to_string())
                },
            };
            if let Err(err) = run_server(opts) {
                eprintln!("Error: {err}");
                std::process::exit(1);
            }
        }
        None => {
            let opts = ServerOptions {
                host: "127.0.0.1".to_string(),
                port: cli.port,
                initial_dir: cli.dir,
                initial_harness: cli.harness,
                open_browser: !cli.no_open,
                auth_token: if cli.no_auth {
                    None
                } else {
                    Some(Uuid::new_v4().simple().to_string())
                },
            };
            if let Err(err) = run_server(opts) {
                eprintln!("Error: {err}");
                std::process::exit(1);
            }
        }
    }
}

fn resolve_cli_harness(explicit: Option<&str>) -> String {
    if let Some(h) = explicit.filter(|s| !s.trim().is_empty()) {
        return h.to_string();
    }
    let list = AdapterRegistry::new().list_descriptors();
    list.into_iter()
        .find(|h| h.implemented && h.detected)
        .map(|h| h.id)
        .unwrap_or_else(|| "antigravity".to_string())
}

fn run_cli_scan(
    harness_id: &str,
    custom_dir: Option<&str>,
    as_json: bool,
    top: usize,
) -> Result<(), String> {
    let registry = AdapterRegistry::new();
    let adapter = registry.get(harness_id).map_err(|e| e.to_string())?;
    let root = match custom_dir.filter(|s| !s.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => adapter
            .default_data_root()
            .ok_or_else(|| "Unable to determine default data directory".to_string())?,
    };

    let report = adapter.scan(&root).map_err(|e| e.to_string())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    println!("HarnessSweep Scan Report ({})", report.harness_id);
    println!("  Data Root:        {}", report.data_root);
    println!("  Scan Duration:    {} ms", report.scan_duration_ms);
    println!(
        "  Process Guard:    {}",
        if report.process_guard.is_running {
            format!(
                "RUNNING ({} processes — session delete & VACUUM locked)",
                report.process_guard.blocking_processes.len()
            )
        } else {
            "OFFLINE (full cleanup unlocked)".to_string()
        }
    );
    println!("  Total Footprint:  {}", fmt_bytes(report.totals.total_size));
    println!(
        "  Brain Files:      {} ({} files)",
        fmt_bytes(report.totals.brain_attachments_size),
        report.totals.total_attachment_files
    );
    println!(
        "  Session DBs:      {} (est. VACUUM reclaimable: {})",
        fmt_bytes(report.totals.conversations_db_size),
        fmt_bytes(report.totals.db_reclaimable_estimate)
    );
    println!(
        "  Orphan Leftovers: {} ({} items)",
        fmt_bytes(report.totals.orphans_size),
        report.orphans.len()
    );
    println!(
        "  Sessions:         {} root / {} subagents / {} running",
        report.totals.top_level_sessions,
        report.totals.subagent_sessions,
        report.totals.running_sessions
    );
    println!();
    println!("Top {} Sessions:", top.min(report.sessions.len()));
    for s in report.sessions.iter().take(top) {
        let short_id = &s.id[..s.id.len().min(8)];
        println!(
            "  {:>9}  [{}] {} (db {}, att {}, frag ~{}, subagents {})",
            fmt_bytes(s.tree_total_size),
            short_id,
            s.title,
            fmt_bytes(s.tree_db_size),
            fmt_bytes(s.tree_attachments_size),
            fmt_bytes(s.tree_db_reclaimable_estimate),
            s.children.len()
        );
    }

    Ok(())
}

fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else if val >= 100.0 {
        format!("{val:.0} {}", UNITS[idx])
    } else if val >= 10.0 {
        format!("{val:.1} {}", UNITS[idx])
    } else {
        format!("{val:.2} {}", UNITS[idx])
    }
}
