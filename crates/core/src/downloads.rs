//! Download manager: persistent queue, concurrency limit, pause/resume via
//! HTTP Range, automatic retries, storage checks and tidy file organisation.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::db::{now, Db};
use crate::error::{CoreError, CoreResult};
use crate::events::{Event, EventBus};
use crate::http::HttpClient;
use crate::settings::SettingsStore;
use crate::SharedState;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: String,
    /// queued | downloading | paused | completed | failed | canceled
    pub state: String,
    pub url: String,
    pub file_path: String,
    pub title_id: Option<String>,
    pub video_id: Option<String>,
    /// movie | episode | other
    pub kind: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub poster: Option<String>,
    pub quality: Option<String>,
    pub provider: Option<String>,
    pub bytes_done: u64,
    pub bytes_total: Option<u64>,
    pub error: Option<String>,
    pub attempts: u32,
    pub created_at: i64,
    pub completed_at: Option<i64>,
    /// Bytes per second (live only).
    pub speed: Option<f64>,
    /// Seconds remaining (live only).
    pub eta: Option<f64>,
    pub file_exists: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewDownload {
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub title_id: Option<String>,
    pub video_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub year: Option<String>,
    pub subtitle: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub poster: Option<String>,
    pub quality: Option<String>,
    pub provider: Option<String>,
    /// File extension hint (mp4, mkv…).
    pub format: Option<String>,
    pub size: Option<u64>,
    /// Download even if this video is already downloaded or queued.
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum StopReason {
    Pause,
    Cancel,
}

#[derive(Default)]
struct Live {
    speed: f64,
    eta: Option<f64>,
}

#[derive(Clone)]
pub struct DownloadManager {
    db: Db,
    http: HttpClient,
    settings: SettingsStore,
    events: EventBus,
    active: Arc<Mutex<HashMap<String, (CancellationToken, Arc<Mutex<Option<StopReason>>>)>>>,
    live: Arc<Mutex<HashMap<String, Live>>>,
    wake: Arc<tokio::sync::Notify>,
}

const COLS: &str = "id,state,url,file_path,title_id,video_id,kind,title,subtitle,season,episode,poster,quality,provider,bytes_done,bytes_total,error,attempts,created_at,completed_at";

fn read_row(r: &rusqlite::Row) -> rusqlite::Result<Download> {
    let path: String = r.get(3)?;
    Ok(Download {
        id: r.get(0)?,
        state: r.get(1)?,
        url: r.get(2)?,
        file_exists: Path::new(&path).exists(),
        file_path: path,
        title_id: r.get(4)?,
        video_id: r.get(5)?,
        kind: r.get(6)?,
        title: r.get(7)?,
        subtitle: r.get(8)?,
        season: r.get(9)?,
        episode: r.get(10)?,
        poster: r.get(11)?,
        quality: r.get(12)?,
        provider: r.get(13)?,
        bytes_done: r.get::<_, i64>(14)? as u64,
        bytes_total: r.get::<_, Option<i64>>(15)?.map(|v| v as u64),
        error: r.get(16)?,
        attempts: r.get::<_, i64>(17)? as u32,
        created_at: r.get(18)?,
        completed_at: r.get(19)?,
        speed: None,
        eta: None,
    })
}

/// Make a string safe as a file or folder name on Windows, macOS and Linux.
pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2", "LPT3"];
    let cleaned = if reserved.contains(&cleaned.to_uppercase().as_str()) { format!("{cleaned}_") } else { cleaned };
    let cleaned: String = cleaned.chars().take(120).collect();
    if cleaned.is_empty() {
        "Untitled".into()
    } else {
        cleaned
    }
}

/// Where a download goes, relative to the download root.
pub fn organized_path(root: &Path, n: &NewDownload, organize: bool) -> PathBuf {
    let ext = n
        .format
        .clone()
        .filter(|e| !e.is_empty() && e.len() <= 5 && e != "hls")
        .or_else(|| {
            let path = n.url.split('?').next().unwrap_or_default();
            path.rsplit_once('.').map(|(_, e)| e.to_lowercase()).filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        })
        .unwrap_or_else(|| "mp4".into());
    let title = sanitize(&n.title);
    let q = n.quality.as_ref().map(|q| format!(" [{}]", sanitize(q))).unwrap_or_default();
    if !organize {
        return root.join(format!("{title}{q}.{ext}"));
    }
    match (n.kind.as_str(), n.season, n.episode) {
        ("episode", Some(s), Some(e)) => {
            let ep = n.subtitle.as_deref().map(|t| format!(" - {}", sanitize(t))).unwrap_or_default();
            root.join("TV Shows").join(&title).join(format!("Season {s:02}")).join(format!("{title} - S{s:02}E{e:02}{ep}.{ext}"))
        }
        ("movie", ..) => {
            let folder = match &n.year {
                Some(y) if !y.is_empty() => format!("{title} ({})", &y[..y.len().min(4)]),
                _ => title.clone(),
            };
            root.join("Movies").join(&folder).join(format!("{folder}{q}.{ext}"))
        }
        _ => root.join("Other").join(format!("{title}{q}.{ext}")),
    }
}

fn part_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

impl DownloadManager {
    pub fn new(db: Db, http: HttpClient, settings: SettingsStore, events: EventBus) -> Self {
        Self {
            db,
            http,
            settings,
            events,
            active: Arc::new(Mutex::new(HashMap::new())),
            live: Arc::new(Mutex::new(HashMap::new())),
            wake: Arc::new(tokio::sync::Notify::new()),
        }
    }

    /// Resume interrupted downloads and run the scheduler.
    pub fn start(&self, state: SharedState) {
        let _ = self.db.with(|c| c.execute("UPDATE downloads SET state='queued' WHERE state='downloading'", []));
        let mgr = self.clone();
        tokio::spawn(async move {
            loop {
                mgr.schedule(&state);
                tokio::select! {
                    _ = mgr.wake.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                }
            }
        });
    }

    fn schedule(&self, state: &SharedState) {
        let max = self.settings.get().downloads.max_concurrent as usize;
        let running = self.active.lock().len();
        if running >= max {
            return;
        }
        let queued: Vec<String> = self
            .db
            .with(|c| {
                let mut st = c.prepare("SELECT id FROM downloads WHERE state='queued' ORDER BY created_at LIMIT ?1")?;
                let rows = st.query_map([(max - running) as i64], |r| r.get(0))?;
                rows.collect()
            })
            .unwrap_or_default();
        for id in queued {
            let token = CancellationToken::new();
            let reason = Arc::new(Mutex::new(None));
            {
                let mut a = self.active.lock();
                if a.contains_key(&id) {
                    continue;
                }
                a.insert(id.clone(), (token.clone(), reason.clone()));
            }
            let mgr = self.clone();
            let state = state.clone();
            tokio::spawn(async move {
                mgr.run(&id, token, reason).await;
                mgr.active.lock().remove(&id);
                mgr.live.lock().remove(&id);
                let _ = state;
                mgr.wake.notify_one();
            });
        }
    }

    pub fn get(&self, id: &str) -> CoreResult<Download> {
        let mut d = self.db.with(|c| c.query_row(&format!("SELECT {COLS} FROM downloads WHERE id=?1"), [id], read_row))?;
        if let Some(l) = self.live.lock().get(id) {
            d.speed = Some(l.speed);
            d.eta = l.eta;
        }
        Ok(d)
    }

    pub fn list(&self) -> CoreResult<Vec<Download>> {
        let mut v: Vec<Download> = self.db.with(|c| {
            let mut st = c.prepare(&format!("SELECT {COLS} FROM downloads ORDER BY created_at DESC"))?;
            let rows = st.query_map([], read_row)?;
            rows.collect()
        })?;
        let live = self.live.lock();
        for d in &mut v {
            if let Some(l) = live.get(&d.id) {
                d.speed = Some(l.speed);
                d.eta = l.eta;
            }
        }
        Ok(v)
    }

    fn emit(&self, id: &str) {
        if let Ok(d) = self.get(id) {
            self.events.emit(Event::Download { download: serde_json::to_value(d).unwrap_or_default() });
        }
    }

    fn set_state(&self, id: &str, state: &str, error: Option<&str>) {
        let _ = self.db.with(|c| {
            c.execute(
                "UPDATE downloads SET state=?2, error=?3, completed_at=CASE WHEN ?2='completed' THEN ?4 ELSE completed_at END WHERE id=?1",
                rusqlite::params![id, state, error, now()],
            )
        });
        self.emit(id);
    }

    pub fn enqueue(&self, n: NewDownload) -> CoreResult<Download> {
        if !(n.url.starts_with("http://") || n.url.starts_with("https://")) {
            return Err(CoreError::BadRequest("Only web sources can be downloaded".into()));
        }
        let settings = self.settings.get();
        let root = PathBuf::from(&settings.downloads.folder);
        let path = organized_path(&root, &n, settings.downloads.organize);
        if !n.force {
            if let Some(vid) = &n.video_id {
                let dup: Option<(String, String)> = self
                    .db
                    .with(|c| {
                        c.query_row(
                            "SELECT title, state FROM downloads WHERE video_id=?1 AND state IN ('queued','downloading','paused','completed') LIMIT 1",
                            [vid],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                    })
                    .ok();
                if let Some((t, st)) = dup {
                    let what = if st == "completed" { "already downloaded" } else { "already in your downloads" };
                    return Err(CoreError::Conflict(format!("{t} is {what}")));
                }
            }
            if path.exists() {
                return Err(CoreError::Conflict(format!("A file already exists at {}", path.display())));
            }
        }
        if let (Some(size), Some(dir)) = (n.size, path.parent()) {
            check_space(dir, size)?;
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let headers = serde_json::to_string(&n.headers).unwrap_or_else(|_| "{}".into());
        self.db.with(|c| {
            c.execute(
                &format!("INSERT INTO downloads({COLS}, headers) VALUES(?1,'queued',?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,0,?14,NULL,0,?15,NULL,?16)"),
                rusqlite::params![
                    id,
                    n.url,
                    path.to_string_lossy(),
                    n.title_id,
                    n.video_id,
                    n.kind,
                    n.title,
                    n.subtitle,
                    n.season,
                    n.episode,
                    n.poster,
                    n.quality,
                    n.provider,
                    n.size.map(|s| s as i64),
                    now(),
                    headers
                ],
            )
        })?;
        tracing::info!("queued download {id}: {}", n.title);
        self.emit(&id);
        self.wake.notify_one();
        self.get(&id)
    }

    pub fn pause(&self, id: &str) -> CoreResult<()> {
        let d = self.get(id)?;
        match d.state.as_str() {
            "downloading" => self.stop(id, StopReason::Pause),
            "queued" => self.set_state(id, "paused", None),
            _ => return Err(CoreError::BadRequest("Only active downloads can be paused".into())),
        }
        Ok(())
    }

    pub fn resume(&self, id: &str) -> CoreResult<()> {
        let d = self.get(id)?;
        if !matches!(d.state.as_str(), "paused" | "failed" | "canceled") {
            return Err(CoreError::BadRequest("This download is not paused".into()));
        }
        let _ = self.db.with(|c| c.execute("UPDATE downloads SET state='queued', error=NULL, attempts=0 WHERE id=?1", [id]));
        self.emit(id);
        self.wake.notify_one();
        Ok(())
    }

    pub fn cancel(&self, id: &str) -> CoreResult<()> {
        let d = self.get(id)?;
        if d.state == "downloading" {
            self.stop(id, StopReason::Cancel);
        } else if matches!(d.state.as_str(), "queued" | "paused" | "failed") {
            let _ = std::fs::remove_file(part_path(Path::new(&d.file_path)));
            let _ = self.db.with(|c| c.execute("UPDATE downloads SET bytes_done=0 WHERE id=?1", [id]));
            self.set_state(id, "canceled", None);
        }
        Ok(())
    }

    /// Remove from the list; optionally delete the file.
    pub fn remove(&self, id: &str, delete_file: bool) -> CoreResult<()> {
        let d = self.get(id)?;
        if d.state == "downloading" {
            self.stop(id, StopReason::Cancel);
        }
        let _ = std::fs::remove_file(part_path(Path::new(&d.file_path)));
        if delete_file {
            let p = Path::new(&d.file_path);
            if p.exists() {
                std::fs::remove_file(p)?;
            }
            // Remove now-empty folders we created (poster stays with the film otherwise).
            if let Some(dir) = p.parent() {
                let poster = dir.join("poster.jpg");
                if poster.exists() && std::fs::read_dir(dir).map(|r| r.count()).unwrap_or(0) == 1 {
                    let _ = std::fs::remove_file(poster);
                }
                let _ = std::fs::remove_dir(dir);
                if let Some(pp) = dir.parent() {
                    let _ = std::fs::remove_dir(pp);
                }
            }
        }
        self.db.with(|c| c.execute("DELETE FROM downloads WHERE id=?1", [id]))?;
        self.events.emit(Event::DownloadRemoved { id: id.into() });
        Ok(())
    }

    fn stop(&self, id: &str, reason: StopReason) {
        if let Some((tok, r)) = self.active.lock().get(id) {
            *r.lock() = Some(reason);
            tok.cancel();
        }
    }

    async fn run(&self, id: &str, token: CancellationToken, reason: Arc<Mutex<Option<StopReason>>>) {
        let max_retries = self.settings.get().downloads.max_retries;
        let _ = self.db.with(|c| c.execute("UPDATE downloads SET state='downloading', error=NULL WHERE id=?1", [id]));
        self.emit(id);
        loop {
            let result = self.transfer(id, &token).await;
            match result {
                Ok(()) => {
                    self.set_state(id, "completed", None);
                    tracing::info!("download {id} completed");
                    self.after_complete(id).await;
                    return;
                }
                Err(_) if token.is_cancelled() => {
                    let r = *reason.lock();
                    match r {
                        Some(StopReason::Cancel) => {
                            if let Ok(d) = self.get(id) {
                                let _ = tokio::fs::remove_file(part_path(Path::new(&d.file_path))).await;
                            }
                            let _ = self.db.with(|c| c.execute("UPDATE downloads SET bytes_done=0 WHERE id=?1", [id]));
                            self.set_state(id, "canceled", None);
                        }
                        _ => self.set_state(id, "paused", None),
                    }
                    return;
                }
                Err(e) => {
                    let attempts: u32 = self
                        .db
                        .with(|c| {
                            c.execute("UPDATE downloads SET attempts=attempts+1 WHERE id=?1", [id])?;
                            c.query_row("SELECT attempts FROM downloads WHERE id=?1", [id], |r| r.get::<_, i64>(0))
                        })
                        .unwrap_or(99) as u32;
                    let retry = e.retryable() && attempts <= max_retries;
                    tracing::warn!("download {id} failed (attempt {attempts}): {e}");
                    if !retry {
                        self.set_state(id, "failed", Some(&e.to_string()));
                        return;
                    }
                    let _ = self.db.with(|c| c.execute("UPDATE downloads SET error=?2 WHERE id=?1", rusqlite::params![id, format!("Retrying: {e}")]));
                    self.emit(id);
                    tokio::select! {
                        _ = token.cancelled() => continue,
                        _ = tokio::time::sleep(Duration::from_secs(3 * attempts as u64)) => {}
                    }
                }
            }
        }
    }

    async fn transfer(&self, id: &str, token: &CancellationToken) -> CoreResult<()> {
        let (url, path, headers): (String, String, String) =
            self.db.with(|c| c.query_row("SELECT url, file_path, headers FROM downloads WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))))?;
        let headers: BTreeMap<String, String> = serde_json::from_str(&headers).unwrap_or_default();
        let final_path = PathBuf::from(&path);
        let part = part_path(&final_path);
        if let Some(dir) = final_path.parent() {
            tokio::fs::create_dir_all(dir).await.map_err(|e| CoreError::Internal(format!("Cannot create the download folder: {e}")))?;
        }
        let existing = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
        let mut req = self.http.streaming.get(&url);
        for (k, v) in &headers {
            req = req.header(k, v);
        }
        if existing > 0 {
            req = req.header("Range", format!("bytes={existing}-"));
        }
        let resp = tokio::select! {
            r = req.send() => r?,
            _ = token.cancelled() => return Err(CoreError::Internal("stopped".into())),
        };
        let status = resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing > 0 {
            // The part file is already complete.
            tokio::fs::rename(&part, &final_path).await?;
            return Ok(());
        }
        if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
            return Err(CoreError::NotFound("The source no longer has this file".into()));
        }
        if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(CoreError::BadRequest("The source refused the download".into()));
        }
        if !status.is_success() {
            return Err(CoreError::Upstream(format!("The source answered {status}")));
        }
        let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT && existing > 0;
        let start = if resumed { existing } else { 0 };
        let total = resp.content_length().map(|l| l + start);
        if let (Some(t), Some(dir)) = (total, final_path.parent()) {
            check_space(dir, t - start)?;
        }
        let _ = self.db.with(|c| {
            c.execute("UPDATE downloads SET bytes_total=COALESCE(?2, bytes_total), bytes_done=?3 WHERE id=?1", rusqlite::params![id, total.map(|t| t as i64), start as i64])
        });
        let mut file = if resumed {
            tokio::fs::OpenOptions::new().append(true).open(&part).await?
        } else {
            tokio::fs::File::create(&part).await?
        };
        let mut done = start;
        let mut stream = resp.bytes_stream();
        let mut last_emit = Instant::now();
        let mut window_start = Instant::now();
        let mut window_bytes = 0u64;
        let mut speed = 0.0f64;
        loop {
            let chunk = tokio::select! {
                c = stream.next() => c,
                _ = token.cancelled() => {
                    file.flush().await.ok();
                    let _ = self.db.with(|c| c.execute("UPDATE downloads SET bytes_done=?2 WHERE id=?1", rusqlite::params![id, done as i64]));
                    return Err(CoreError::Internal("stopped".into()));
                }
            };
            let Some(chunk) = chunk else { break };
            let chunk = chunk.map_err(|e| CoreError::Network(format!("connection lost: {e}")))?;
            file.write_all(&chunk).await.map_err(|e| {
                if e.raw_os_error() == Some(28) || e.raw_os_error() == Some(112) {
                    CoreError::InsufficientStorage { needed: chunk.len() as u64, available: 0 }
                } else {
                    CoreError::Internal(format!("writing the file failed: {e}"))
                }
            })?;
            done += chunk.len() as u64;
            window_bytes += chunk.len() as u64;
            let el = window_start.elapsed().as_secs_f64();
            if el >= 1.0 {
                let inst = window_bytes as f64 / el;
                speed = if speed == 0.0 { inst } else { speed * 0.6 + inst * 0.4 };
                window_start = Instant::now();
                window_bytes = 0;
            }
            if last_emit.elapsed() >= Duration::from_millis(500) {
                last_emit = Instant::now();
                let eta = total.filter(|_| speed > 0.0).map(|t| (t.saturating_sub(done)) as f64 / speed);
                self.live.lock().insert(id.to_string(), Live { speed, eta });
                let _ = self.db.with(|c| c.execute("UPDATE downloads SET bytes_done=?2 WHERE id=?1", rusqlite::params![id, done as i64]));
                self.emit(id);
            }
        }
        file.flush().await?;
        file.sync_all().await.ok();
        drop(file);
        if let Some(t) = total {
            if done < t {
                let _ = self.db.with(|c| c.execute("UPDATE downloads SET bytes_done=?2 WHERE id=?1", rusqlite::params![id, done as i64]));
                return Err(CoreError::Network(format!("the connection closed early ({done} of {t} bytes)")));
            }
        }
        tokio::fs::rename(&part, &final_path).await?;
        let _ = self.db.with(|c| {
            c.execute("UPDATE downloads SET bytes_done=?2, bytes_total=?2 WHERE id=?1", rusqlite::params![id, done as i64])
        });
        Ok(())
    }

    /// Save the poster next to the file for offline browsing.
    async fn after_complete(&self, id: &str) {
        let Ok(d) = self.get(id) else { return };
        if let (Some(poster), Some(dir)) = (d.poster.as_deref(), Path::new(&d.file_path).parent()) {
            let target = if d.kind == "episode" {
                dir.parent().map(|p| p.join("poster.jpg"))
            } else {
                Some(dir.join("poster.jpg"))
            };
            if let Some(target) = target.filter(|t| !t.exists()) {
                if poster.starts_with("http") {
                    if let Ok(r) = self.http.client.get(poster).send().await {
                        if let Ok(b) = r.bytes().await {
                            let _ = tokio::fs::write(target, &b).await;
                        }
                    }
                }
            }
        }
    }

    /// Bytes used by completed downloads and free space at the download root.
    pub fn storage(&self) -> serde_json::Value {
        let folder = self.settings.get().downloads.folder;
        let used: i64 = self
            .db
            .with(|c| c.query_row("SELECT COALESCE(SUM(bytes_done),0) FROM downloads WHERE state='completed'", [], |r| r.get(0)))
            .unwrap_or(0);
        let probe_dir = existing_ancestor(Path::new(&folder));
        let free = probe_dir.as_deref().and_then(|d| fs2::available_space(d).ok());
        let total = probe_dir.as_deref().and_then(|d| fs2::total_space(d).ok());
        serde_json::json!({ "folder": folder, "used": used, "free": free, "total": total })
    }
}

fn existing_ancestor(p: &Path) -> Option<PathBuf> {
    let mut cur = Some(p);
    while let Some(c) = cur {
        if c.exists() {
            return Some(c.to_path_buf());
        }
        cur = c.parent();
    }
    None
}

fn check_space(dir: &Path, needed: u64) -> CoreResult<()> {
    if let Some(d) = existing_ancestor(dir) {
        if let Ok(available) = fs2::available_space(&d) {
            // Keep 200 MB spare.
            if available < needed + 200 * 1024 * 1024 {
                return Err(CoreError::InsufficientStorage { needed, available });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nd(kind: &str) -> NewDownload {
        NewDownload {
            url: "https://x.org/a/film.mkv?sig=1".into(),
            headers: Default::default(),
            title_id: Some("tt1".into()),
            video_id: Some("tt1".into()),
            kind: kind.into(),
            title: "Film: The <Return>?".into(),
            year: Some("1950".into()),
            subtitle: Some("Pilot".into()),
            season: Some(1),
            episode: Some(2),
            poster: None,
            quality: Some("1080p".into()),
            provider: None,
            format: None,
            size: None,
            force: false,
        }
    }

    #[test]
    fn organizes_files() {
        let root = Path::new("/dl");
        assert_eq!(
            organized_path(root, &nd("movie"), true),
            Path::new("/dl/Movies/Film The Return (1950)/Film The Return (1950) [1080p].mkv")
        );
        assert_eq!(
            organized_path(root, &nd("episode"), true),
            Path::new("/dl/TV Shows/Film The Return/Season 01/Film The Return - S01E02 - Pilot.mkv")
        );
        assert_eq!(organized_path(root, &nd("movie"), false), Path::new("/dl/Film The Return [1080p].mkv"));
        assert_eq!(sanitize("CON"), "CON_");
        assert_eq!(sanitize("a. "), "a");
    }
}
