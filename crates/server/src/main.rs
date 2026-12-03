//! Headless Cinedrop core: used for development, end-to-end tests and as a
//! home media server for other devices in the future.
//!
//! Environment:
//!   CINEDROP_DATA_DIR  data directory (default: platform app data)
//!   CINEDROP_PORT      port (default 47630; 0 = any free port)
//!   CINEDROP_UI_DIR    built UI to serve (default ./ui/dist when present)
//!   CINEDROP_TOKEN     fixed API token (development/testing only)
//!   CINEDROP_FFMPEG_DIR folder with ffmpeg/ffprobe (default: PATH)

use std::path::PathBuf;

use cinedrop_core::CoreConfig;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let data_dir = std::env::var_os("CINEDROP_DATA_DIR").map(PathBuf::from).unwrap_or_else(CoreConfig::default_data_dir);
    let mut config = CoreConfig::new(data_dir);
    let _log = cinedrop_core::logging::init(&config.log_dir());
    config.port = std::env::var("CINEDROP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(47630);
    config.ui_dir = std::env::var_os("CINEDROP_UI_DIR").map(PathBuf::from).or_else(|| {
        let p = PathBuf::from("ui/dist");
        p.join("index.html").is_file().then_some(p)
    });
    config.fixed_token = std::env::var("CINEDROP_TOKEN").ok().filter(|t| !t.is_empty());
    config.ffmpeg_dir = std::env::var_os("CINEDROP_FFMPEG_DIR").map(PathBuf::from);
    config.dev_origin = std::env::var("CINEDROP_DEV_ORIGIN").ok();

    let handle = cinedrop_core::start(config).await?;
    println!("Cinedrop core running at {}", handle.url());
    if std::env::var("CINEDROP_TOKEN").is_err() {
        println!("Open {}/ in a browser (the token is embedded in the page).", handle.url());
    }
    tokio::signal::ctrl_c().await?;
    handle.shutdown().await;
    Ok(())
}
