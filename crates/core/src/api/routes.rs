use std::collections::HashMap;
use std::path::PathBuf;

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::downloads::NewDownload;
use crate::error::{CoreError, CoreResult};
use crate::metadata::ListKind;
use crate::model::{MediaType, MetaPreview};
use crate::sources::{SourceKind, StreamRequest};
use crate::userdata::{Progress, UserData};
use crate::SharedState;

type R<T> = CoreResult<Json<T>>;

fn kind(s: &str) -> CoreResult<MediaType> {
    MediaType::parse(s).ok_or_else(|| CoreError::BadRequest(format!("unknown type {s}")))
}

fn user(state: &SharedState) -> UserData {
    UserData::new(state.db.clone())
}

// ---- app ---------------------------------------------------------------

pub async fn bootstrap(State(s): State<SharedState>) -> R<Value> {
    Ok(Json(json!({
        "app": crate::config::APP_NAME,
        "version": crate::config::APP_VERSION,
        "settings": s.settings.get(),
        "tools": s.media.tools.read().clone(),
        "genres": s.metadata.genres(),
        "platform": std::env::consts::OS,
        "tmdb": !s.settings.get().metadata.tmdb_api_key.is_empty(),
    })))
}

pub async fn get_settings(State(s): State<SharedState>) -> R<crate::settings::Settings> {
    Ok(Json(s.settings.get()))
}

pub async fn patch_settings(State(s): State<SharedState>, Json(patch): Json<Value>) -> R<crate::settings::Settings> {
    let next = s.settings.patch(patch)?;
    s.http.set_local_only(next.privacy.local_only);
    Ok(Json(next))
}

pub async fn diagnostics(State(s): State<SharedState>) -> R<Value> {
    let db_size = std::fs::metadata(s.config.db_path()).map(|m| m.len()).unwrap_or(0);
    Ok(Json(json!({
        "version": crate::config::APP_VERSION,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "dataDir": s.config.data_dir,
        "logDir": s.config.log_dir(),
        "databaseBytes": db_size,
        "imageCacheBytes": s.images.size(),
        "tools": s.media.tools.read().clone(),
        "plugins": s.sources.list().iter().map(|p| json!({"id": p.info.id, "enabled": p.enabled, "lastError": p.last_error, "successes": p.successes, "failures": p.failures})).collect::<Vec<_>>(),
        "log": crate::logging::tail(&s.config.log_dir(), 80).lines().map(strip_ansi).collect::<Vec<_>>(),
    })))
}

pub async fn tools_detect(State(s): State<SharedState>) -> R<Value> {
    s.media.detect(s.config.ffmpeg_dir.as_deref()).await;
    Ok(Json(serde_json::to_value(s.media.tools.read().clone()).unwrap_or_default()))
}

#[derive(Deserialize)]
pub struct KeyBody {
    key: String,
}

pub async fn tmdb_test(State(s): State<SharedState>, Json(b): Json<KeyBody>) -> R<Value> {
    s.metadata.tmdb.validate(&b.key).await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct ClearBody {
    #[serde(default)]
    history: bool,
    #[serde(default)]
    searches: bool,
    #[serde(default)]
    cache: bool,
}

pub async fn privacy_clear(State(s): State<SharedState>, Json(b): Json<ClearBody>) -> R<Value> {
    let u = user(&s);
    if b.history {
        u.clear_history()?;
    }
    if b.searches {
        u.clear_searches()?;
    }
    if b.cache {
        s.http.clear_cache()?;
        s.images.clear();
    }
    Ok(Json(json!({"ok": true})))
}

// ---- discovery -----------------------------------------------------------

pub async fn home(State(s): State<SharedState>) -> R<crate::recommend::Home> {
    Ok(Json(crate::recommend::home(&s).await))
}

#[derive(Deserialize)]
pub struct CatalogQ {
    #[serde(rename = "type")]
    kind: String,
    list: Option<String>,
    genre: Option<String>,
    #[serde(default)]
    skip: u32,
}

pub async fn catalog(State(s): State<SharedState>, Query(q): Query<CatalogQ>) -> R<Vec<MetaPreview>> {
    let list = match q.list.as_deref().unwrap_or("trending") {
        "popular" => ListKind::Popular,
        "top_rated" | "toprated" => ListKind::TopRated,
        _ => ListKind::Trending,
    };
    let genre = q.genre.as_deref().filter(|g| !g.is_empty());
    Ok(Json(s.metadata.list(kind(&q.kind)?, list, genre, q.skip).await?))
}

#[derive(Deserialize)]
pub struct ArchiveQ {
    q: Option<String>,
    genre: Option<String>,
    sort: Option<String>,
    #[serde(default)]
    page: u32,
}

pub async fn archive_browse(State(s): State<SharedState>, Query(q): Query<ArchiveQ>) -> R<Value> {
    let (total, items) = s.sources.archive().browse(q.q.as_deref(), q.genre.as_deref(), q.sort.as_deref().unwrap_or("popular"), q.page.max(1)).await?;
    s.metadata.remember(&items);
    Ok(Json(json!({"total": total, "items": items})))
}

#[derive(Deserialize)]
pub struct SearchQ {
    q: String,
}

pub async fn search(State(s): State<SharedState>, Query(q): Query<SearchQ>) -> R<crate::metadata::SearchResults> {
    let r = s.metadata.search(&q.q).await?;
    if s.settings.get().privacy.save_search_history {
        let _ = user(&s).add_search(&q.q);
    }
    Ok(Json(r))
}

pub async fn suggest(State(s): State<SharedState>, Query(q): Query<SearchQ>) -> R<Vec<MetaPreview>> {
    Ok(Json(s.metadata.suggest(&q.q).await))
}

pub async fn search_history(State(s): State<SharedState>) -> R<Vec<String>> {
    Ok(Json(user(&s).searches()?))
}

pub async fn clear_search_history(State(s): State<SharedState>) -> R<Value> {
    user(&s).clear_searches()?;
    Ok(Json(json!({"ok": true})))
}

pub async fn meta(State(s): State<SharedState>, Path((k, id)): Path<(String, String)>) -> R<crate::model::MetaDetail> {
    if let Some(ident) = id.strip_prefix("ia:") {
        let d = s.sources.archive().detail(ident).await?;
        s.metadata.remember(std::slice::from_ref(&d.preview));
        return Ok(Json(d));
    }
    Ok(Json(s.metadata.detail(kind(&k)?, &id).await?))
}

pub async fn similar(State(s): State<SharedState>, Path((k, id)): Path<(String, String)>) -> R<Vec<MetaPreview>> {
    if id.starts_with("ia:") {
        let (_, items) = s.sources.archive().browse(None, None, "popular", 1).await?;
        return Ok(Json(items.into_iter().filter(|m| m.id != id).take(20).collect()));
    }
    Ok(Json(s.metadata.similar(kind(&k)?, &id).await?))
}

#[derive(Deserialize)]
pub struct TitleQ {
    title: Option<String>,
}

pub async fn watch_options(State(s): State<SharedState>, Path((k, id)): Path<(String, String)>, Query(q): Query<TitleQ>) -> R<crate::model::WatchOptions> {
    if !id.starts_with("tt") {
        return Err(CoreError::NotFound("No streaming availability for this title".into()));
    }
    Ok(Json(s.metadata.watch_options(kind(&k)?, &id, q.title.as_deref().unwrap_or_default()).await?))
}

pub async fn collection(State(s): State<SharedState>, Path((_k, id)): Path<(String, String)>) -> R<Value> {
    Ok(Json(match s.metadata.collection(&id).await? {
        Some((name, items)) => json!({"name": name, "items": items}),
        None => Value::Null,
    }))
}

pub async fn person(State(s): State<SharedState>, Path(id): Path<String>) -> R<crate::metadata::PersonPage> {
    Ok(Json(s.metadata.person(&id).await?))
}

pub async fn title_state(State(s): State<SharedState>, Path(id): Path<String>) -> R<Value> {
    let u = user(&s);
    let collections: Vec<i64> = u.collections()?.into_iter().filter(|c| c.title_ids.contains(&id)).map(|c| c.id).collect();
    let downloads: Vec<_> = s.downloads.list()?.into_iter().filter(|d| d.title_id.as_deref() == Some(id.as_str())).collect();
    Ok(Json(json!({
        "watchlist": u.in_list("watchlist", &id)?,
        "favorite": u.in_list("favorites", &id)?,
        "collections": collections,
        "progress": u.title_progress(&id)?,
        "downloads": downloads,
    })))
}

#[derive(Deserialize)]
pub struct IdsBody {
    ids: Vec<String>,
}

pub async fn titles_by_id(State(s): State<SharedState>, Json(b): Json<IdsBody>) -> R<Vec<MetaPreview>> {
    Ok(Json(s.metadata.stored_previews(&b.ids)))
}

// ---- sources -------------------------------------------------------------

pub async fn streams(State(s): State<SharedState>, Json(req): Json<StreamRequest>) -> R<crate::sources::ResolveResult> {
    Ok(Json(s.sources.resolve(&req).await))
}

pub async fn subtitle_search(State(s): State<SharedState>, Json(req): Json<StreamRequest>) -> R<Vec<crate::sources::SubtitleRef>> {
    Ok(Json(s.sources.subtitles(&req).await))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportBody {
    provider_id: String,
    ok: bool,
}

pub async fn report_source(State(s): State<SharedState>, Json(b): Json<ReportBody>) -> R<Value> {
    s.sources.report(&b.provider_id, b.ok);
    Ok(Json(json!({"ok": true})))
}

// ---- lists & collections ---------------------------------------------------

pub async fn list_get(State(s): State<SharedState>, Path(list): Path<String>) -> R<Vec<MetaPreview>> {
    let ids = user(&s).list_ids(&list)?;
    Ok(Json(s.metadata.stored_previews(&ids)))
}

/// Body: the title's preview, so it can be shown later without a lookup.
pub async fn list_put(State(s): State<SharedState>, Path((list, id)): Path<(String, String)>, body: Option<Json<MetaPreview>>) -> R<Value> {
    if let Some(Json(p)) = body {
        if p.id == id {
            s.metadata.remember(&[p]);
        }
    }
    user(&s).set_in_list(&list, &id, true)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn list_delete(State(s): State<SharedState>, Path((list, id)): Path<(String, String)>) -> R<Value> {
    user(&s).set_in_list(&list, &id, false)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn collections(State(s): State<SharedState>) -> R<Value> {
    let cols = user(&s).collections()?;
    let out: Vec<Value> = cols
        .into_iter()
        .map(|c| {
            let items = s.metadata.stored_previews(&c.title_ids);
            json!({"id": c.id, "name": c.name, "description": c.description, "createdAt": c.created_at, "items": items})
        })
        .collect();
    Ok(Json(Value::Array(out)))
}

#[derive(Deserialize)]
pub struct CollectionBody {
    name: String,
    description: Option<String>,
}

pub async fn collection_create(State(s): State<SharedState>, Json(b): Json<CollectionBody>) -> R<Value> {
    let id = user(&s).create_collection(&b.name, b.description.as_deref())?;
    Ok(Json(json!({"id": id})))
}

pub async fn collection_update(State(s): State<SharedState>, Path(id): Path<i64>, Json(b): Json<CollectionBody>) -> R<Value> {
    user(&s).rename_collection(id, &b.name, b.description.as_deref())?;
    Ok(Json(json!({"ok": true})))
}

pub async fn collection_delete(State(s): State<SharedState>, Path(id): Path<i64>) -> R<Value> {
    user(&s).delete_collection(id)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn collection_add(State(s): State<SharedState>, Path((id, title)): Path<(i64, String)>, body: Option<Json<MetaPreview>>) -> R<Value> {
    if let Some(Json(p)) = body {
        if p.id == title {
            s.metadata.remember(&[p]);
        }
    }
    user(&s).set_in_collection(id, &title, true)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn collection_remove(State(s): State<SharedState>, Path((id, title)): Path<(i64, String)>) -> R<Value> {
    user(&s).set_in_collection(id, &title, false)?;
    Ok(Json(json!({"ok": true})))
}

// ---- progress --------------------------------------------------------------

pub async fn save_progress(State(s): State<SharedState>, Json(p): Json<Progress>) -> R<Progress> {
    let record = s.settings.get().privacy.save_watch_history;
    if !record {
        return Ok(Json(p));
    }
    Ok(Json(user(&s).save_progress(p, true)?))
}

pub async fn title_progress(State(s): State<SharedState>, Path(id): Path<String>) -> R<Vec<Progress>> {
    Ok(Json(user(&s).title_progress(&id)?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedBody {
    title_id: String,
    /// Episodes to mark; empty marks the title itself (movie).
    #[serde(default)]
    episodes: Vec<(u32, u32)>,
    watched: bool,
}

pub async fn set_watched(State(s): State<SharedState>, Json(b): Json<WatchedBody>) -> R<Value> {
    let u = user(&s);
    if b.episodes.is_empty() {
        u.set_watched(&b.title_id, &b.title_id, None, None, b.watched)?;
    } else {
        for (season, ep) in b.episodes {
            u.set_watched(&format!("{}:{season}:{ep}", b.title_id), &b.title_id, Some(season), Some(ep), b.watched)?;
        }
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn library_overview(State(s): State<SharedState>) -> R<Value> {
    let u = user(&s);
    let md = &s.metadata;
    Ok(Json(json!({
        "continueWatching": crate::recommend::continue_watching(&s, &u, 50),
        "watchlist": md.stored_previews(&u.list_ids("watchlist")?),
        "favorites": md.stored_previews(&u.list_ids("favorites")?),
        "watched": md.stored_previews(&u.watched_title_ids()?),
        "history": md.stored_previews(&u.recently_played(100)?),
        "recentlyAdded": s.library.recent_titles(50),
    })))
}

// ---- local library -------------------------------------------------------

pub async fn library_roots(State(s): State<SharedState>) -> R<Value> {
    Ok(Json(json!({"roots": s.library.roots()?, "scanning": s.library.is_scanning()})))
}

#[derive(Deserialize)]
pub struct PathBody {
    path: String,
}

pub async fn library_add_root(State(s): State<SharedState>, Json(b): Json<PathBody>) -> R<Value> {
    s.library.add_root(&b.path)?;
    s.library.scan();
    Ok(Json(json!({"ok": true})))
}

pub async fn library_remove_root(State(s): State<SharedState>, Query(b): Query<PathBody>) -> R<Value> {
    s.library.remove_root(&b.path)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn library_scan(State(s): State<SharedState>) -> R<Value> {
    let started = s.library.scan();
    Ok(Json(json!({"started": started})))
}

pub async fn library_items(State(s): State<SharedState>) -> R<Vec<crate::library::LibraryItem>> {
    Ok(Json(s.library.items()?))
}

#[derive(Deserialize)]
pub struct FsQ {
    path: Option<String>,
    /// Also list video files.
    #[serde(default)]
    files: bool,
}

/// Folder browser for choosing library and download folders.
pub async fn fs_list(Query(q): Query<FsQ>) -> R<Value> {
    let Some(p) = q.path.filter(|p| !p.is_empty()) else {
        let mut places: Vec<Value> = Vec::new();
        if let Some(u) = directories::UserDirs::new() {
            places.push(json!({"name": "Home", "path": u.home_dir()}));
            for (name, d) in [("Videos", u.video_dir()), ("Downloads", u.download_dir()), ("Desktop", u.desktop_dir())] {
                if let Some(d) = d {
                    places.push(json!({"name": name, "path": d}));
                }
            }
        }
        if cfg!(windows) {
            for l in b'A'..=b'Z' {
                let d = format!("{}:\\", l as char);
                if std::path::Path::new(&d).exists() {
                    places.push(json!({"name": d.clone(), "path": d}));
                }
            }
        } else {
            places.push(json!({"name": "/", "path": "/"}));
            for m in ["/media", "/mnt", "/Volumes"] {
                if std::path::Path::new(m).is_dir() {
                    places.push(json!({"name": m, "path": m}));
                }
            }
        }
        return Ok(Json(json!({"path": null, "parent": null, "entries": places})));
    };
    let path = PathBuf::from(&p);
    let rd = std::fs::read_dir(&path).map_err(|e| CoreError::BadRequest(format!("Cannot open {p}: {e}")))?;
    let mut entries: Vec<Value> = rd
        .filter_map(Result::ok)
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| {
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            let is_video = !is_dir && q.files && crate::library::parse::is_video(&e.path());
            (is_dir || is_video).then(|| json!({"name": e.file_name().to_string_lossy(), "path": e.path(), "file": is_video}))
        })
        .collect();
    entries.sort_by_key(|e| (e["file"].as_bool().unwrap_or(false), e["name"].as_str().unwrap_or_default().to_lowercase()));
    Ok(Json(json!({"path": path, "parent": path.parent(), "entries": entries})))
}

// ---- plugins ---------------------------------------------------------------

pub async fn plugins(State(s): State<SharedState>) -> R<Vec<crate::sources::PluginState>> {
    Ok(Json(s.sources.list()))
}

#[derive(Deserialize)]
pub struct InstallBody {
    url: String,
}

pub async fn plugin_install(State(s): State<SharedState>, Json(b): Json<InstallBody>) -> R<crate::sources::PluginState> {
    Ok(Json(s.sources.install(&b.url).await?))
}

pub async fn plugin_update(State(s): State<SharedState>, Path(id): Path<String>) -> R<crate::sources::PluginState> {
    Ok(Json(s.sources.update(&id).await?))
}

pub async fn plugin_remove(State(s): State<SharedState>, Path(id): Path<String>) -> R<Value> {
    s.sources.remove(&id)?;
    Ok(Json(json!({"ok": true})))
}

pub async fn plugin_test(State(s): State<SharedState>, Path(id): Path<String>) -> R<Value> {
    let msg = s.sources.test(&id).await?;
    Ok(Json(json!({"message": msg})))
}

#[derive(Deserialize)]
pub struct PluginPatch {
    enabled: Option<bool>,
    config: Option<Value>,
}

pub async fn plugin_patch(State(s): State<SharedState>, Path(id): Path<String>, Json(b): Json<PluginPatch>) -> R<Value> {
    if let Some(c) = b.config {
        s.sources.set_config(&id, c)?;
    }
    if let Some(e) = b.enabled {
        s.sources.set_enabled(&id, e)?;
    }
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct OrderBody {
    ids: Vec<String>,
}

pub async fn plugin_order(State(s): State<SharedState>, Json(b): Json<OrderBody>) -> R<Value> {
    s.sources.reorder(&b.ids)?;
    Ok(Json(json!({"ok": true})))
}

// ---- downloads ---------------------------------------------------------------

pub async fn downloads(State(s): State<SharedState>) -> R<Vec<crate::downloads::Download>> {
    Ok(Json(s.downloads.list()?))
}

pub async fn download_storage(State(s): State<SharedState>) -> R<Value> {
    Ok(Json(s.downloads.storage()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadBody {
    source_key: String,
    /// Display info the UI already has.
    title: String,
    year: Option<String>,
    episode_title: Option<String>,
    poster: Option<String>,
    #[serde(default)]
    force: bool,
}

pub async fn download_create(State(s): State<SharedState>, Json(b): Json<DownloadBody>) -> R<crate::downloads::Download> {
    let (src, req) = s
        .sources
        .lookup(&b.source_key)
        .ok_or_else(|| CoreError::NotFound("That source has expired; open the title again".into()))?;
    if !src.can_download || src.kind != SourceKind::Http {
        return Err(CoreError::Unsupported("This source does not allow downloading".into()));
    }
    let episode = req.season.is_some() && req.episode.is_some();
    let n = NewDownload {
        url: src.url.clone(),
        headers: src.headers.clone(),
        title_id: Some(req.id.clone()),
        video_id: Some(req.video_id()),
        kind: if episode { "episode".into() } else { "movie".into() },
        title: b.title,
        year: b.year,
        subtitle: b.episode_title,
        season: req.season,
        episode: req.episode,
        poster: b.poster,
        quality: src.quality.clone(),
        provider: Some(src.provider_name.clone()),
        format: src.format.clone(),
        size: src.size,
        force: b.force,
    };
    Ok(Json(s.downloads.enqueue(n)?))
}

pub async fn download_action(State(s): State<SharedState>, Path((id, action)): Path<(String, String)>) -> R<crate::downloads::Download> {
    match action.as_str() {
        "pause" => s.downloads.pause(&id)?,
        "resume" | "retry" => s.downloads.resume(&id)?,
        "cancel" => s.downloads.cancel(&id)?,
        "reveal" => {
            let d = s.downloads.get(&id)?;
            reveal(&d.file_path)?;
        }
        _ => return Err(CoreError::BadRequest("unknown action".into())),
    }
    Ok(Json(s.downloads.get(&id)?))
}

fn reveal(path: &str) -> CoreResult<()> {
    let p = std::path::Path::new(path);
    let target = if p.exists() { p.to_path_buf() } else { p.parent().map(|d| d.to_path_buf()).unwrap_or_default() };
    let r = if cfg!(windows) {
        std::process::Command::new("explorer").arg(format!("/select,{}", target.display())).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-R").arg(&target).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(target.parent().unwrap_or(&target)).spawn()
    };
    r.map(|_| ()).map_err(|e| CoreError::Internal(format!("Could not open the folder: {e}")))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveQ {
    #[serde(default)]
    delete_file: bool,
}

pub async fn download_remove(State(s): State<SharedState>, Path(id): Path<String>, Query(q): Query<RemoveQ>) -> R<Value> {
    s.downloads.remove(&id, q.delete_file)?;
    Ok(Json(json!({"ok": true})))
}

// ---- images -----------------------------------------------------------------

pub async fn image(State(s): State<SharedState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(u) = q.get("u") else { return CoreError::BadRequest("missing u".into()).into_response() };
    match s.images.get(u).await {
        Ok((ct, bytes)) => (
            [(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "public, max-age=604800".to_string())],
            super::body_from_bytes(bytes),
        )
            .into_response(),
        Err(e) => e.into_response(),
    }
}

/// Log files are written without colour, but strip escape codes defensively.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}
