//! Cinedrop core: metadata, sources, playback, downloads and library behind a
//! local HTTP API that the desktop UI (and future clients) talk to.

pub mod api;
pub mod config;
pub mod db;
pub mod downloads;
pub mod error;
pub mod events;
pub mod http;
pub mod images;
pub mod library;
pub mod logging;
pub mod media;
pub mod metadata;
pub mod model;
pub mod recommend;
pub mod settings;
pub mod sources;
pub mod userdata;

use std::net::SocketAddr;
use std::sync::Arc;

pub use config::CoreConfig;

/// Shared application state handed to every API handler.
pub struct AppState {
    pub config: CoreConfig,
    pub token: String,
    pub db: db::Db,
    pub http: http::HttpClient,
    pub settings: settings::SettingsStore,
    pub events: events::EventBus,
    pub metadata: metadata::MetadataService,
    pub sources: sources::SourceRegistry,
    pub media: media::MediaService,
    pub downloads: downloads::DownloadManager,
    pub library: library::LibraryService,
    pub images: images::ImageCache,
}

pub type SharedState = Arc<AppState>;

/// A running core server.
pub struct ServerHandle {
    pub addr: SocketAddr,
    pub token: String,
    pub state: SharedState,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    join: tokio::task::JoinHandle<()>,
}

impl ServerHandle {
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        let _ = self.join.await;
    }
}

/// Build the application state (database, services) without starting HTTP.
pub async fn build_state(config: CoreConfig) -> anyhow::Result<SharedState> {
    std::fs::create_dir_all(&config.data_dir)?;
    std::fs::create_dir_all(config.cache_dir())?;
    let db = db::Db::open(&config.db_path())?;
    let token = config
        .fixed_token
        .clone()
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    let http = http::HttpClient::new(db.clone())?;
    let settings = settings::SettingsStore::new(db.clone(), &config);
    let events = events::EventBus::new();
    let metadata = metadata::MetadataService::new(http.clone(), settings.clone(), db.clone());
    let media = media::MediaService::new(config.ffmpeg_dir.clone(), settings.clone()).await;
    let sources = sources::SourceRegistry::new(db.clone(), http.clone(), settings.clone());
    let downloads = downloads::DownloadManager::new(db.clone(), http.clone(), settings.clone(), events.clone());
    let library = library::LibraryService::new(db.clone(), metadata.clone(), media.clone(), events.clone());
    let images = images::ImageCache::new(http.clone(), config.cache_dir().join("images"));

    let state = Arc::new(AppState {
        config,
        token,
        db,
        http,
        settings,
        events,
        metadata,
        sources,
        media,
        downloads,
        library,
        images,
    });
    state.sources.load_plugins().await;
    state.downloads.start(state.clone());
    Ok(state)
}

/// Start the core: build state and serve the API on loopback.
pub async fn start(config: CoreConfig) -> anyhow::Result<ServerHandle> {
    let port = config.port;
    let state = build_state(config).await?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    *state.config.bound_addr.write() = Some(addr);
    let app = api::router(state.clone());
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let join = tokio::spawn(async move {
        let server = axum::serve(listener, app).with_graceful_shutdown(async {
            let _ = rx.await;
        });
        if let Err(e) = server.await {
            tracing::error!("server error: {e}");
        }
    });
    tracing::info!("cinedrop core listening on http://{addr}");
    Ok(ServerHandle { addr, token: state.token.clone(), state, shutdown: Some(tx), join })
}
