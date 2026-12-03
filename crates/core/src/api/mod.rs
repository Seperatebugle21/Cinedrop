//! HTTP API. Security: loopback Host check, per-launch token for every
//! /api, /media and /img request, and the token is only delivered inside the
//! served index.html.

mod media;
mod routes;

use std::convert::Infallible;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::Router;
use tower_http::compression::Predicate;
use futures::Stream;

use crate::SharedState;

pub fn router(state: SharedState) -> Router {
    let api = Router::new()
        .route("/api/health", get(|| async { "ok" }))
        .route("/api/bootstrap", get(routes::bootstrap))
        .route("/api/settings", get(routes::get_settings).patch(routes::patch_settings))
        .route("/api/home", get(routes::home))
        .route("/api/catalog", get(routes::catalog))
        .route("/api/archive", get(routes::archive_browse))
        .route("/api/search", get(routes::search))
        .route("/api/suggest", get(routes::suggest))
        .route("/api/search/history", get(routes::search_history).delete(routes::clear_search_history))
        .route("/api/meta/{kind}/{id}", get(routes::meta))
        .route("/api/meta/{kind}/{id}/similar", get(routes::similar))
        .route("/api/meta/{kind}/{id}/watch", get(routes::watch_options))
        .route("/api/meta/{kind}/{id}/collection", get(routes::collection))
        .route("/api/person/{id}", get(routes::person))
        .route("/api/title-state/{id}", get(routes::title_state))
        .route("/api/titles", post(routes::titles_by_id))
        .route("/api/streams", post(routes::streams))
        .route("/api/subtitles/search", post(routes::subtitle_search))
        .route("/api/sources/report", post(routes::report_source))
        .route("/api/lists/{list}", get(routes::list_get))
        .route("/api/lists/{list}/{id}", put(routes::list_put).delete(routes::list_delete))
        .route("/api/collections", get(routes::collections).post(routes::collection_create))
        .route("/api/collections/{id}", axum::routing::patch(routes::collection_update).delete(routes::collection_delete))
        .route("/api/collections/{id}/items/{title}", put(routes::collection_add).delete(routes::collection_remove))
        .route("/api/progress", post(routes::save_progress))
        .route("/api/progress/{title_id}", get(routes::title_progress))
        .route("/api/watched", post(routes::set_watched))
        .route("/api/library/overview", get(routes::library_overview))
        .route("/api/library/roots", get(routes::library_roots).post(routes::library_add_root).delete(routes::library_remove_root))
        .route("/api/library/scan", post(routes::library_scan))
        .route("/api/library/items", get(routes::library_items))
        .route("/api/fs/list", get(routes::fs_list))
        .route("/api/plugins", get(routes::plugins).post(routes::plugin_install))
        .route("/api/plugins/order", put(routes::plugin_order))
        .route("/api/plugins/{id}", axum::routing::patch(routes::plugin_patch).delete(routes::plugin_remove))
        .route("/api/plugins/{id}/update", post(routes::plugin_update))
        .route("/api/plugins/{id}/test", post(routes::plugin_test))
        .route("/api/downloads", get(routes::downloads).post(routes::download_create))
        .route("/api/downloads/storage", get(routes::download_storage))
        .route("/api/downloads/{id}", delete(routes::download_remove))
        .route("/api/downloads/{id}/{action}", post(routes::download_action))
        .route("/api/playback", post(media::create))
        .route("/api/playback/open", post(media::open_path))
        .route("/api/playback/{id}", get(media::info).delete(media::close))
        .route("/api/playback/{id}/subtitles", get(media::subtitle_cues))
        .route("/api/playback/{id}/external", post(media::external))
        .route("/api/privacy/clear", post(routes::privacy_clear))
        .route("/api/diagnostics", get(routes::diagnostics))
        .route("/api/tools/detect", post(routes::tools_detect))
        .route("/api/metadata/tmdb/test", post(routes::tmdb_test))
        .route("/api/events", get(events))
        .route("/media/{id}/direct", get(media::direct))
        .route("/media/{id}/stream.mp4", get(media::stream))
        .route("/img", get(routes::image));

    let ui = Router::new().fallback(get(static_ui));

    api.merge(ui)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .layer(tower_http::compression::CompressionLayer::new().gzip(true).compress_when(
            tower_http::compression::predicate::SizeAbove::new(1024)
                .and(tower_http::compression::predicate::NotForContentType::new("video/"))
                .and(tower_http::compression::predicate::NotForContentType::IMAGES)
                .and(tower_http::compression::predicate::NotForContentType::SSE),
        ))
        .with_state(state)
}

fn host_ok(state: &SharedState, host: Option<&str>) -> bool {
    let Some(host) = host else { return false };
    let Some(addr) = *state.config.bound_addr.read() else { return true };
    let port = addr.port();
    let h = host.to_ascii_lowercase();
    h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}") || state.config.dev_origin.as_deref().is_some_and(|d| d.ends_with(&h))
}

fn query_token(q: Option<&str>) -> Option<String> {
    q?.split('&').find_map(|kv| kv.strip_prefix("t=")).map(|t| urlencoding::decode(t).map(|c| c.into_owned()).unwrap_or_default())
}

async fn guard(State(state): State<SharedState>, req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok());
    if !host_ok(&state, host) {
        return (StatusCode::FORBIDDEN, "forbidden host").into_response();
    }
    let path = req.uri().path();
    let protected = path.starts_with("/api/") || path.starts_with("/media/") || path == "/img";
    if protected && path != "/api/health" {
        let header_token = req.headers().get("x-cinedrop-token").and_then(|v| v.to_str().ok()).map(str::to_string);
        let token = header_token.or_else(|| query_token(req.uri().query()));
        if token.as_deref() != Some(state.token.as_str()) {
            return (StatusCode::UNAUTHORIZED, axum::Json(serde_json::json!({"error": {"code": "unauthorized", "message": "Missing or wrong token", "retryable": false}}))).into_response();
        }
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    res
}

async fn static_ui(State(state): State<SharedState>, req: Request) -> Response {
    let Some(dir) = state.config.ui_dir.clone() else {
        return Html(format!(
            "<!doctype html><title>Cinedrop core</title><p>Cinedrop core {} is running. The UI is not bundled with this build.</p>",
            crate::config::APP_VERSION
        ))
        .into_response();
    };
    let path = req.uri().path().trim_start_matches('/');
    // No path traversal: only plain relative components.
    let safe = !path.split('/').any(|c| c == ".." || c.contains('\\') || c.contains(':'));
    if safe && !path.is_empty() {
        let file = dir.join(path);
        if file.is_file() {
            if let Ok(bytes) = tokio::fs::read(&file).await {
                let mime = mime_guess::from_path(&file).first_or_octet_stream();
                let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
                return ([(header::CONTENT_TYPE, mime.to_string()), (header::CACHE_CONTROL, cache.to_string())], bytes).into_response();
            }
        }
        if path.contains('.') && !path.ends_with(".html") {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    // SPA: everything else gets index.html with the token injected.
    match tokio::fs::read_to_string(dir.join("index.html")).await {
        Ok(html) => {
            let meta = format!("<meta name=\"cinedrop-token\" content=\"{}\">", state.token);
            let html = html.replacen("<head>", &format!("<head>{meta}"), 1);
            ([(header::CACHE_CONTROL, "no-store")], Html(html)).into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "UI files are missing").into_response(),
    }
}

async fn events(State(state): State<SharedState>) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let mut rx = state.events.subscribe();
    let stream = async_stream::stream! {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if let Ok(data) = serde_json::to_string(&ev) {
                        yield Ok(SseEvent::default().data(data));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    };
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

pub(crate) fn body_from_bytes(b: bytes::Bytes) -> Body {
    Body::from(b)
}
