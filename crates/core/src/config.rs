use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::RwLock;

pub const APP_NAME: &str = "Cinedrop";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Static configuration for a core instance.
#[derive(Clone)]
pub struct CoreConfig {
    /// Where the database, logs, cache and default downloads live.
    pub data_dir: PathBuf,
    /// 0 picks a free port.
    pub port: u16,
    /// Built UI directory to serve at `/`. None serves API only.
    pub ui_dir: Option<PathBuf>,
    /// Directory holding ffmpeg/ffprobe (bundled). None searches PATH.
    pub ffmpeg_dir: Option<PathBuf>,
    /// Use a known token (tests, dev). None generates one per launch.
    pub fixed_token: Option<String>,
    /// Allow requests from a dev server origin (Vite) — development only.
    pub dev_origin: Option<String>,
    pub bound_addr: Arc<RwLock<Option<SocketAddr>>>,
}

impl CoreConfig {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            port: 0,
            ui_dir: None,
            ffmpeg_dir: None,
            fixed_token: None,
            dev_origin: None,
            bound_addr: Arc::new(RwLock::new(None)),
        }
    }

    /// Platform default data directory (e.g. %APPDATA%\Cinedrop on Windows).
    pub fn default_data_dir() -> PathBuf {
        directories::ProjectDirs::from("app", "Cinedrop", APP_NAME)
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".cinedrop"))
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("cinedrop.db")
    }
    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir.join("cache")
    }
    pub fn log_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
    pub fn default_download_dir(&self) -> PathBuf {
        directories::UserDirs::new()
            .and_then(|u| u.video_dir().map(|p| p.join(APP_NAME)))
            .unwrap_or_else(|| self.data_dir.join("Downloads"))
    }
}
