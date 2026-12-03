//! Logging to stderr and a daily rolling file in the data directory.

use std::path::Path;

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

/// Initialise logging. Keep the returned guard alive for the program's lifetime.
pub fn init(log_dir: &Path) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let _ = std::fs::create_dir_all(log_dir);
    let filter = EnvFilter::try_from_env("CINEDROP_LOG").unwrap_or_else(|_| EnvFilter::new("info,hyper=warn,reqwest=warn"));
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("cinedrop")
        .filename_suffix("log")
        .max_log_files(7)
        .build(log_dir)
        .ok();
    match appender {
        Some(a) => {
            let (nb, guard) = tracing_appender::non_blocking(a);
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
                .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(nb))
                .try_init();
            Some(guard)
        }
        None => {
            let _ = tracing_subscriber::registry().with(filter).with(tracing_subscriber::fmt::layer()).try_init();
            None
        }
    }
}

/// Last `lines` lines of the newest log file.
pub fn tail(log_dir: &Path, lines: usize) -> String {
    let newest = std::fs::read_dir(log_dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("cinedrop"))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    let Some(f) = newest else { return String::new() };
    let text = std::fs::read_to_string(f.path()).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}
