//! Logs: `tracing` to a file in `~/Library/Logs/Sprigphora/` (TDD §4).
//!
//! The app sends no telemetry. Logs stay on the user's Mac.
//!
//! Set `SPRIG_LOG` to change the filter (for example `SPRIG_LOG=debug`).
//! Debug builds also write the log to stderr.

use std::{
    fs::{self, File, OpenOptions},
    path::PathBuf,
    sync::Mutex,
};

use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt as _, util::SubscriberInitExt as _};

const FILTER_ENV: &str = "SPRIG_LOG";
const LOG_FILE: &str = "sprigphora.log";

/// Start logging. If the log file cannot be opened, log to stderr only.
pub fn init() {
    let filter = EnvFilter::try_from_env(FILTER_ENV).unwrap_or_else(|_| EnvFilter::new("info"));
    let (file, file_error) = match open_log_file() {
        Ok(file) => (Some(file), None),
        Err(err) => (None, Some(err)),
    };
    let file_layer = file.map(|file| fmt::layer().with_ansi(false).with_writer(Mutex::new(file)));
    let stderr_layer = (cfg!(debug_assertions) || file_error.is_some())
        .then(|| fmt::layer().with_writer(std::io::stderr));
    tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(stderr_layer)
        .init();
    if let Some(err) = file_error {
        tracing::warn!("cannot open the log file: {err:#}");
    }
}

fn log_dir() -> anyhow::Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("HOME is not set"))?;
    Ok(PathBuf::from(home).join("Library/Logs/Sprigphora"))
}

fn open_log_file() -> anyhow::Result<File> {
    let dir = log_dir()?;
    fs::create_dir_all(&dir)?;
    Ok(OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(LOG_FILE))?)
}
