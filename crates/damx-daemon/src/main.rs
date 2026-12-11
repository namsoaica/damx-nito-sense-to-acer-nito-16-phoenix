mod driver_mgr;
mod enek5130;
mod log_ring;
mod server;
mod state;
mod sysfs;

use anyhow::Result;
use clap::Parser;
use damx_common::{DAEMON_VERSION, SOCKET_PATH};
use log_ring::LogRing;
use server::{run_server, DaemonContext};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::watch;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(name = "damx-daemon", version = DAEMON_VERSION, about = "DAMX Rust Hardware Control Daemon for Acer Laptops")]
struct Args {
    /// Unix socket path to listen on
    #[arg(long, default_value = SOCKET_PATH)]
    socket: PathBuf,

    /// Optional custom path for persistent state TOML
    #[arg(long)]
    state: Option<PathBuf>,

    /// Log level filter (error, warn, info, debug, trace)
    #[arg(long, default_value = "info")]
    log_level: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(&args.log_level));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    let log = LogRing::new();
    log.info(format!("** Starting DAMX-Daemon v{DAEMON_VERSION} (Rust) **"));

    let ctx = Arc::new(DaemonContext::new(args.state, log.clone()));
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // Handle SIGINT & SIGTERM cleanly
    let sig_log = log.clone();
    tokio::spawn(async move {
        let mut sigterm =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("failed installing SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                sig_log.info("Received SIGINT, shutting down...");
            }
            _ = sigterm.recv() => {
                sig_log.info("Received SIGTERM, shutting down...");
            }
        }
        let _ = shutdown_tx.send(true);
    });

    run_server(&args.socket, ctx, shutdown_rx).await
}
