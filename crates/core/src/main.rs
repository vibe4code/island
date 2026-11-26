//! island-core: the background service.
//!
//! ```text
//! island-core console [--mock]   run in the foreground (development)
//! island-core install [--mock]   register as Windows service (admin)
//! island-core uninstall          remove the service (admin)
//! island-core start | stop       control the installed service (admin)
//! island-core service [--mock]   entry point used by the Service Control Manager
//! ```

mod engine;
mod pipe;
#[cfg(windows)]
mod service;

use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use tokio::sync::watch;

pub const SERVICE_NAME: &str = "IslandCore";
pub const SERVICE_DISPLAY_NAME: &str = "Island System Monitor";

#[derive(Parser)]
#[command(name = "island-core", version, about = "Island background service")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run in the foreground (development). Ctrl+C quits.
    Console {
        /// Test data instead of real hardware (incl. demo alerts)
        #[arg(long)]
        mock: bool,
    },
    /// Register as Windows service (admin rights required)
    Install {
        #[arg(long)]
        mock: bool,
    },
    /// Remove the Windows service (admin rights required)
    Uninstall,
    /// Start the installed service
    Start,
    /// Stop the installed service
    Stop,
    /// Entry point for the Service Control Manager (do not call manually)
    #[command(hide = true)]
    Service {
        #[arg(long)]
        mock: bool,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Console { mock } => {
            init_logging(false);
            let (tx, rx) = watch::channel(false);
            run(mock, rx, async move {
                let _ = tokio::signal::ctrl_c().await;
                tracing::info!("Ctrl+C – shutting down");
                let _ = tx.send(true);
            })
        }
        #[cfg(windows)]
        Cmd::Install { mock } => service::install(mock),
        #[cfg(windows)]
        Cmd::Uninstall => service::uninstall(),
        #[cfg(windows)]
        Cmd::Start => service::start(),
        #[cfg(windows)]
        Cmd::Stop => service::stop(),
        #[cfg(windows)]
        Cmd::Service { .. } => {
            let _guard = init_logging(true);
            service::run_dispatcher()
        }
        #[cfg(not(windows))]
        _ => anyhow::bail!("Service commands are only available on Windows"),
    }
}

/// Run engine + pipe server until `shutdown` flips to true.
/// `extra` runs alongside (used for Ctrl+C handling in console mode).
pub fn run(
    mock: bool,
    shutdown: watch::Receiver<bool>,
    extra: impl std::future::Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let engine = Arc::new(engine::Engine::start(
            mock,
            data_dir().join("rules.toml"),
            shutdown.clone(),
        ));
        tracing::info!(
            "island-core {} running (backend: {}), pipe: {}",
            env!("CARGO_PKG_VERSION"),
            engine.backend(),
            island_proto::PIPE_NAME
        );
        tokio::spawn(extra);
        pipe::serve(engine, shutdown).await
    })
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("Island")
}

/// Console: human-readable logs on stdout.
/// Service: daily-rotated files in `%ProgramData%\Island\logs`.
fn init_logging(to_file: bool) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_env("ISLAND_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    if to_file {
        let dir = data_dir().join("logs");
        let _ = std::fs::create_dir_all(&dir);
        let appender = tracing_appender::rolling::Builder::new()
            .rotation(tracing_appender::rolling::Rotation::DAILY)
            .filename_prefix("core")
            .filename_suffix("log")
            .max_log_files(7)
            .build(&dir)
            .ok()?;
        let (writer, guard) = tracing_appender::non_blocking(appender);
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(writer)
            .init();
        Some(guard)
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
        None
    }
}

/// Windows display language is German (LANGID primary language 0x07).
/// Picks the language of texts the service writes for the user.
pub fn system_is_german() -> bool {
    #[cfg(windows)]
    {
        let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        id & 0x3ff == 0x07
    }
    #[cfg(not(windows))]
    {
        false
    }
}
