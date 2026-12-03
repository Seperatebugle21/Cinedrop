//! Desktop shell: starts the Cinedrop core in-process on 127.0.0.1 and shows
//! its UI in a native window. The same core can later serve other devices.

use std::path::PathBuf;
use std::sync::Mutex;

use cinedrop_core::{CoreConfig, ServerHandle};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_opener::OpenerExt;

const PREFERRED_PORT: u16 = 47630;

struct Core(Mutex<Option<ServerHandle>>);

/// HTML element fullscreen only fills the webview; make the window follow it.
#[tauri::command]
fn set_fullscreen(window: tauri::WebviewWindow, on: bool) -> Result<(), String> {
    window.set_fullscreen(on).map_err(|e| e.to_string())
}

/// Open a web link in the user's browser (only http/https).
#[tauri::command]
fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let parsed = url::Url::parse(&url).map_err(|e| e.to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("only web links can be opened".into());
    }
    app.opener().open_url(parsed.as_str(), None::<&str>).map_err(|e| e.to_string())
}

fn ui_dir(app: &tauri::App) -> Option<PathBuf> {
    let bundled = app.path().resource_dir().ok().map(|d| d.join("ui"));
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ui/dist");
    [bundled, Some(dev)].into_iter().flatten().find(|p| p.join("index.html").is_file())
}

fn ffmpeg_dir(app: &tauri::App) -> Option<PathBuf> {
    let dir = app.path().resource_dir().ok()?.join("ffmpeg");
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    dir.join(exe).is_file().then_some(dir)
}

async fn start_core(mut config: CoreConfig) -> anyhow::Result<ServerHandle> {
    config.port = PREFERRED_PORT;
    match cinedrop_core::start(config.clone()).await {
        Ok(h) => Ok(h),
        Err(e) => {
            tracing::warn!("port {PREFERRED_PORT} unavailable ({e}); using a free port");
            config.port = 0;
            cinedrop_core::start(config).await
        }
    }
}

pub fn run() {
    let data_dir = std::env::var_os("CINEDROP_DATA_DIR").map(PathBuf::from).unwrap_or_else(CoreConfig::default_data_dir);
    let log_guard = cinedrop_core::logging::init(&data_dir.join("logs"));

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // A second launch focuses the running window instead.
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![set_fullscreen, open_external])
        .setup(move |app| {
            let mut config = CoreConfig::new(data_dir.clone());
            config.ui_dir = ui_dir(app);
            config.ffmpeg_dir = ffmpeg_dir(app);
            if config.ui_dir.is_none() {
                return Err("the Cinedrop interface files are missing; reinstall the app".into());
            }
            let handle = tauri::async_runtime::block_on(start_core(config))?;
            let url = handle.url();
            let fullscreen = handle.state.settings.get().general.launch_fullscreen;
            tracing::info!("core listening on {url}");
            app.manage(Core(Mutex::new(Some(handle))));

            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url.parse()?))
                .title("Cinedrop")
                .inner_size(1440.0, 900.0)
                .min_inner_size(960.0, 600.0)
                .center()
                .fullscreen(fullscreen)
                .background_color(tauri::webview::Color(11, 11, 13, 255))
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                if window.label() == "main" {
                    let core = window.app_handle().state::<Core>().0.lock().ok().and_then(|mut c| c.take());
                    if let Some(h) = core {
                        tauri::async_runtime::block_on(h.shutdown());
                    }
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Cinedrop");
    drop(log_guard);
}
