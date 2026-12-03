//! Source integrations. Every provider — built-in or an installed add-on —
//! implements [`SourceProvider`]; the [`SourceRegistry`] keeps their state in
//! the `plugins` table, queries enabled providers in parallel and ranks results.

pub mod archive;
pub mod jellyfin;
pub mod local;
pub mod rank;
pub mod stremio;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;

use crate::db::{now, Db};
use crate::error::{CoreError, CoreResult};
use crate::http::HttpClient;
use crate::model::MediaType;
use crate::settings::SettingsStore;

/// What the user wants to watch.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamRequest {
    #[serde(rename = "type")]
    pub kind: MediaType,
    /// Title id: "tt…" or a provider id such as "ia:…".
    pub id: String,
    pub title: String,
    pub year: Option<i32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
}

impl StreamRequest {
    /// Video id used for progress: "tt1" or "tt1:1:2".
    pub fn video_id(&self) -> String {
        match (self.season, self.episode) {
            (Some(s), Some(e)) => format!("{}:{s}:{e}", self.id),
            _ => self.id.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// Progressive HTTP(S) file.
    Http,
    /// HLS playlist (adaptive).
    Hls,
    /// File on this computer.
    File,
    /// Opens in the browser or the provider's own app.
    External,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleRef {
    pub id: String,
    pub lang: String,
    pub label: String,
    /// http(s) URL or file path.
    pub url: String,
    /// srt | vtt | ass | ssa
    pub format: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StreamSource {
    /// Stable key: provider id + hash of the location.
    pub key: String,
    pub provider_id: String,
    pub provider_name: String,
    /// Short label, e.g. "1080p · H.264 · MP4".
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub kind: SourceKind,
    /// URL or file path. Hidden from the UI for files of remote add-ons? No:
    /// the UI is local and trusted; it needs it for "copy link".
    pub url: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// Display label: 2160p, 1080p, 720p, SD…
    pub quality: Option<String>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    #[serde(default)]
    pub audio_codecs: Vec<String>,
    #[serde(default)]
    pub audio_languages: Vec<String>,
    pub audio_channels: Option<u32>,
    #[serde(default)]
    pub subtitles: Vec<SubtitleRef>,
    /// Number of subtitle tracks known to exist (embedded included).
    pub subtitle_count: u32,
    /// Container/format: mp4, mkv, webm, hls…
    pub format: Option<String>,
    pub size: Option<u64>,
    pub can_stream: bool,
    pub can_download: bool,
    /// Ranking score (higher is better), filled in by the registry.
    #[serde(default)]
    pub score: f64,
    /// Works without internet.
    #[serde(default)]
    pub offline: bool,
}

impl StreamSource {
    pub fn make_key(provider: &str, location: &str) -> String {
        let h = sha2::Sha256::digest(location.as_bytes());
        format!("{provider}:{}", &hex::encode(h)[..16])
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigField {
    pub key: String,
    pub label: String,
    /// text | password | url | bool
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}

/// Plugin description shown in the Plugins page.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    /// builtin | stremio
    pub kind: String,
    pub types: Vec<String>,
    /// stream | download | subtitles | catalog
    pub capabilities: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default)]
    pub config_fields: Vec<ConfigField>,
    /// Network hosts this plugin talks to (shown as its permissions).
    #[serde(default)]
    pub permissions: Vec<String>,
}

#[async_trait]
pub trait SourceProvider: Send + Sync {
    fn info(&self) -> PluginInfo;
    /// Whether it needs the network (skipped in local-only mode).
    fn remote(&self) -> bool {
        true
    }
    async fn streams(&self, req: &StreamRequest, config: &Value) -> CoreResult<Vec<StreamSource>>;
    async fn subtitles(&self, _req: &StreamRequest, _config: &Value) -> CoreResult<Vec<SubtitleRef>> {
        Ok(vec![])
    }
    /// Check configuration (e.g. log in to a server). Default: nothing to check.
    async fn test(&self, _config: &Value) -> CoreResult<String> {
        Ok("OK".into())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginState {
    #[serde(flatten)]
    pub info: PluginInfo,
    pub enabled: bool,
    pub priority: i64,
    pub config: Value,
    pub manifest_url: Option<String>,
    pub installed_at: i64,
    pub updated_at: i64,
    pub last_error: Option<String>,
    pub removable: bool,
    pub successes: i64,
    pub failures: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderOutcome {
    pub provider_id: String,
    pub provider_name: String,
    pub count: usize,
    pub error: Option<String>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveResult {
    pub sources: Vec<StreamSource>,
    pub providers: Vec<ProviderOutcome>,
    /// Key of the source the automatic selector would pick.
    pub recommended: Option<String>,
}

struct Entry {
    provider: Arc<dyn SourceProvider>,
    builtin: bool,
}

#[derive(Clone)]
pub struct SourceRegistry {
    db: Db,
    http: HttpClient,
    settings: SettingsStore,
    providers: Arc<RwLock<Vec<Entry>>>,
    /// Recently resolved sources by key, so playback and downloads can refer
    /// to a source without the UI sending URLs back.
    known: Arc<RwLock<HashMap<String, (StreamSource, StreamRequest)>>>,
}

const PROVIDER_TIMEOUT: Duration = Duration::from_secs(25);

impl SourceRegistry {
    pub fn new(db: Db, http: HttpClient, settings: SettingsStore) -> Self {
        let builtins: Vec<Entry> = vec![
            Entry { provider: Arc::new(local::DownloadsProvider::new(db.clone())), builtin: true },
            Entry { provider: Arc::new(local::LibraryProvider::new(db.clone())), builtin: true },
            Entry { provider: Arc::new(archive::ArchiveProvider::new(http.clone())), builtin: true },
            Entry { provider: Arc::new(jellyfin::JellyfinProvider::new(http.clone())), builtin: true },
        ];
        Self {
            db,
            http,
            settings,
            providers: Arc::new(RwLock::new(builtins)),
            known: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn archive(&self) -> archive::ArchiveProvider {
        archive::ArchiveProvider::new(self.http.clone())
    }

    /// Register built-ins in the DB and load installed add-ons.
    pub async fn load_plugins(&self) {
        let infos: Vec<PluginInfo> = self.providers.read().iter().map(|e| e.provider.info()).collect();
        for (i, info) in infos.iter().enumerate() {
            let manifest = serde_json::to_string(info).unwrap_or_default();
            // Jellyfin stays off until configured.
            let enabled = info.id != jellyfin::ID;
            let _ = self.db.with(|c| {
                c.execute(
                    "INSERT INTO plugins(id,kind,manifest,enabled,priority,installed_at,updated_at) VALUES(?1,'builtin',?2,?3,?4,?5,?5)
                     ON CONFLICT(id) DO UPDATE SET manifest=excluded.manifest",
                    rusqlite::params![info.id, manifest, enabled as i64, (i as i64) * 10, now()],
                )
            });
        }
        let rows: Vec<(String, String, Option<String>)> = self
            .db
            .with(|c| {
                let mut st = c.prepare("SELECT id, manifest, manifest_url FROM plugins WHERE kind='stremio'")?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect()
            })
            .unwrap_or_default();
        for (id, manifest, url) in rows {
            match (serde_json::from_str::<stremio::Manifest>(&manifest), url) {
                (Ok(m), Some(url)) => {
                    let p = stremio::StremioAddon::new(self.http.clone(), url, m);
                    self.providers.write().push(Entry { provider: Arc::new(p), builtin: false });
                }
                _ => tracing::warn!("plugin {id} has an invalid manifest; skipping"),
            }
        }
    }

    fn row_state(&self, id: &str) -> CoreResult<(bool, i64, Value, Option<String>, i64, i64, Option<String>)> {
        self.db.with(|c| {
            c.query_row(
                "SELECT enabled, priority, config, manifest_url, installed_at, updated_at, last_error FROM plugins WHERE id=?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)? != 0,
                        r.get(1)?,
                        serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Object(Default::default())),
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
        })
    }

    fn stats(&self, id: &str) -> (i64, i64, Option<f64>) {
        self.db
            .with(|c| {
                c.query_row("SELECT successes, failures, avg_latency_ms FROM provider_stats WHERE provider_id=?1", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
            })
            .unwrap_or((0, 0, None))
    }

    pub fn list(&self) -> Vec<PluginState> {
        let entries: Vec<(PluginInfo, bool)> = self.providers.read().iter().map(|e| (e.provider.info(), e.builtin)).collect();
        let mut out: Vec<PluginState> = entries
            .into_iter()
            .filter_map(|(info, builtin)| {
                let (enabled, priority, config, manifest_url, installed_at, updated_at, last_error) = self.row_state(&info.id).ok()?;
                let (successes, failures, _) = self.stats(&info.id);
                Some(PluginState {
                    config: redact(&info, config),
                    info,
                    enabled,
                    priority,
                    manifest_url,
                    installed_at,
                    updated_at,
                    last_error,
                    removable: !builtin,
                    successes,
                    failures,
                })
            })
            .collect();
        out.sort_by_key(|p| p.priority);
        out
    }

    fn provider(&self, id: &str) -> CoreResult<Arc<dyn SourceProvider>> {
        self.providers
            .read()
            .iter()
            .find(|e| e.provider.info().id == id)
            .map(|e| e.provider.clone())
            .ok_or_else(|| CoreError::NotFound(format!("No plugin with id {id}")))
    }

    /// Install a Stremio-protocol add-on from its manifest URL.
    pub async fn install(&self, manifest_url: &str) -> CoreResult<PluginState> {
        let url = stremio::normalize_manifest_url(manifest_url)?;
        let manifest = stremio::fetch_manifest(&self.http, &url).await?;
        let addon = stremio::StremioAddon::new(self.http.clone(), url.clone(), manifest.clone());
        let info = addon.info();
        if self.provider(&info.id).is_ok() {
            return Err(CoreError::Conflict(format!("{} is already installed", info.name)));
        }
        let prio: i64 = self.db.with(|c| c.query_row("SELECT COALESCE(MAX(priority),0)+10 FROM plugins", [], |r| r.get(0)))?;
        self.db.with(|c| {
            c.execute(
                "INSERT INTO plugins(id,kind,manifest_url,manifest,enabled,priority,installed_at,updated_at) VALUES(?1,'stremio',?2,?3,1,?4,?5,?5)",
                rusqlite::params![info.id, url, serde_json::to_string(&manifest).unwrap_or_default(), prio, now()],
            )
        })?;
        self.providers.write().push(Entry { provider: Arc::new(addon), builtin: false });
        tracing::info!("installed plugin {} ({})", info.name, info.id);
        self.list().into_iter().find(|p| p.info.id == info.id).ok_or_else(|| CoreError::Internal("install failed".into()))
    }

    /// Re-fetch an add-on's manifest.
    pub async fn update(&self, id: &str) -> CoreResult<PluginState> {
        let (_, _, _, url, ..) = self.row_state(id)?;
        let Some(url) = url else { return Err(CoreError::BadRequest("Built-in plugins update with the app".into())) };
        let manifest = match stremio::fetch_manifest(&self.http, &url).await {
            Ok(m) => m,
            Err(e) => {
                let msg = e.to_string();
                let _ = self.db.with(|c| c.execute("UPDATE plugins SET last_error=?2 WHERE id=?1", rusqlite::params![id, msg]));
                return Err(e);
            }
        };
        if manifest.id != id {
            return Err(CoreError::Conflict("The add-on now reports a different id; remove and reinstall it".into()));
        }
        self.db.with(|c| {
            c.execute(
                "UPDATE plugins SET manifest=?2, updated_at=?3, last_error=NULL WHERE id=?1",
                rusqlite::params![id, serde_json::to_string(&manifest).unwrap_or_default(), now()],
            )
        })?;
        let addon = stremio::StremioAddon::new(self.http.clone(), url, manifest);
        let mut ps = self.providers.write();
        if let Some(e) = ps.iter_mut().find(|e| e.provider.info().id == id) {
            e.provider = Arc::new(addon);
        }
        drop(ps);
        self.list().into_iter().find(|p| p.info.id == id).ok_or_else(|| CoreError::Internal("update failed".into()))
    }

    pub fn remove(&self, id: &str) -> CoreResult<()> {
        let builtin = self.providers.read().iter().any(|e| e.builtin && e.provider.info().id == id);
        if builtin {
            return Err(CoreError::BadRequest("Built-in plugins can be disabled but not removed".into()));
        }
        self.provider(id)?;
        self.db.with(|c| c.execute("DELETE FROM plugins WHERE id=?1", [id]))?;
        self.providers.write().retain(|e| e.provider.info().id != id);
        Ok(())
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> CoreResult<()> {
        self.provider(id)?;
        self.db.with(|c| c.execute("UPDATE plugins SET enabled=?2 WHERE id=?1", rusqlite::params![id, enabled as i64]))?;
        Ok(())
    }

    /// Set the order: ids first-to-last.
    pub fn reorder(&self, ids: &[String]) -> CoreResult<()> {
        self.db.with(|c| {
            for (i, id) in ids.iter().enumerate() {
                c.execute("UPDATE plugins SET priority=?2 WHERE id=?1", rusqlite::params![id, (i as i64) * 10])?;
            }
            Ok(())
        })
    }

    /// Merge config; secret fields left as "••••" keep their stored value.
    pub fn set_config(&self, id: &str, patch: Value) -> CoreResult<()> {
        let p = self.provider(id)?;
        let (_, _, mut cfg, ..) = self.row_state(id)?;
        if let (Value::Object(cur), Value::Object(new)) = (&mut cfg, patch) {
            for (k, v) in new {
                if v.as_str() == Some(SECRET_MASK) {
                    continue;
                }
                cur.insert(k, v);
            }
        }
        let _ = p;
        self.db.with(|c| c.execute("UPDATE plugins SET config=?2, last_error=NULL WHERE id=?1", rusqlite::params![id, cfg.to_string()]))?;
        Ok(())
    }

    pub async fn test(&self, id: &str) -> CoreResult<String> {
        let p = self.provider(id)?;
        let (_, _, cfg, ..) = self.row_state(id)?;
        let r = p.test(&cfg).await;
        let err = r.as_ref().err().map(|e| e.to_string());
        let _ = self.db.with(|c| c.execute("UPDATE plugins SET last_error=?2 WHERE id=?1", rusqlite::params![id, err]));
        r
    }

    fn enabled_providers(&self) -> Vec<(Arc<dyn SourceProvider>, Value, i64)> {
        let entries: Vec<Arc<dyn SourceProvider>> = self.providers.read().iter().map(|e| e.provider.clone()).collect();
        let local_only = self.settings.get().privacy.local_only;
        entries
            .into_iter()
            .filter_map(|p| {
                let (enabled, prio, cfg, ..) = self.row_state(&p.info().id).ok()?;
                (enabled && (!local_only || !p.remote() || p.info().id == jellyfin::ID)).then_some((p, cfg, prio))
            })
            .collect()
    }

    /// Ask every enabled provider for sources, in parallel, with a timeout.
    pub async fn resolve(&self, req: &StreamRequest) -> ResolveResult {
        let providers = self.enabled_providers();
        let futs = providers.into_iter().map(|(p, cfg, prio)| {
            let req = req.clone();
            async move {
                let info = p.info();
                if !info.types.iter().any(|t| t == req.kind.as_str()) {
                    return (info, prio, Ok(vec![]), None);
                }
                let start = Instant::now();
                let r = match tokio::time::timeout(PROVIDER_TIMEOUT, p.streams(&req, &cfg)).await {
                    Ok(r) => r,
                    Err(_) => Err(CoreError::Network("timed out".into())),
                };
                (info, prio, r, Some(start.elapsed().as_millis() as u64))
            }
        });
        let results = futures::future::join_all(futs).await;
        let settings = self.settings.get();
        let mut sources = Vec::new();
        let mut outcomes = Vec::new();
        for (info, prio, r, elapsed) in results {
            // `None`: the provider doesn't handle this type and wasn't asked.
            let Some(ms) = elapsed else { continue };
            let (count, error) = match r {
                Ok(mut v) => {
                    let (succ, fail, lat) = self.stats(&info.id);
                    for s in &mut v {
                        s.score = rank::score(s, &settings, rank::ProviderStats { successes: succ, failures: fail, latency_ms: lat }, prio);
                    }
                    self.record_latency(&info.id, ms);
                    let n = v.len();
                    sources.extend(v);
                    (n, None)
                }
                Err(e) => {
                    tracing::info!("provider {} failed: {e}", info.id);
                    (0, Some(e.to_string()))
                }
            };
            outcomes.push(ProviderOutcome { provider_id: info.id, provider_name: info.name, count, error, elapsed_ms: ms });
        }
        rank::sort(&mut sources);
        // Drop exact duplicates (same URL from two providers).
        let mut seen = std::collections::HashSet::new();
        sources.retain(|s| seen.insert(s.url.clone()));
        let recommended = sources.iter().find(|s| s.can_stream && s.kind != SourceKind::External).map(|s| s.key.clone());
        {
            let mut known = self.known.write();
            if known.len() > 5000 {
                known.clear();
            }
            for s in &sources {
                known.insert(s.key.clone(), (s.clone(), req.clone()));
            }
        }
        ResolveResult { sources, providers: outcomes, recommended }
    }

    /// Subtitles from providers that offer them (add-ons).
    pub async fn subtitles(&self, req: &StreamRequest) -> Vec<SubtitleRef> {
        let futs = self.enabled_providers().into_iter().map(|(p, cfg, _)| {
            let req = req.clone();
            async move { tokio::time::timeout(PROVIDER_TIMEOUT, p.subtitles(&req, &cfg)).await.ok().and_then(|r| r.ok()).unwrap_or_default() }
        });
        futures::future::join_all(futs).await.into_iter().flatten().collect()
    }

    pub fn remember(&self, s: StreamSource, req: StreamRequest) {
        self.known.write().insert(s.key.clone(), (s, req));
    }

    pub fn lookup(&self, key: &str) -> Option<(StreamSource, StreamRequest)> {
        self.known.read().get(key).cloned()
    }

    /// Record whether playing a source worked; feeds the reliability score.
    pub fn report(&self, provider_id: &str, ok: bool) {
        let _ = self.db.with(|c| {
            c.execute(
                "INSERT INTO provider_stats(provider_id, successes, failures) VALUES(?1, ?2, ?3)
                 ON CONFLICT(provider_id) DO UPDATE SET successes=successes+?2, failures=failures+?3",
                rusqlite::params![provider_id, ok as i64, (!ok) as i64],
            )
        });
    }

    fn record_latency(&self, provider_id: &str, ms: u64) {
        let _ = self.db.with(|c| {
            c.execute(
                "INSERT INTO provider_stats(provider_id, avg_latency_ms) VALUES(?1, ?2)
                 ON CONFLICT(provider_id) DO UPDATE SET avg_latency_ms = CASE WHEN avg_latency_ms IS NULL THEN ?2 ELSE avg_latency_ms*0.7 + ?2*0.3 END",
                rusqlite::params![provider_id, ms as f64],
            )
        });
    }
}

pub const SECRET_MASK: &str = "••••••••";

fn redact(info: &PluginInfo, mut cfg: Value) -> Value {
    if let Value::Object(m) = &mut cfg {
        for f in &info.config_fields {
            if f.kind == "password" {
                if let Some(v) = m.get_mut(&f.key) {
                    if v.as_str().is_some_and(|s| !s.is_empty()) {
                        *v = Value::String(SECRET_MASK.into());
                    }
                }
            }
        }
    }
    cfg
}

/// Parse quality hints out of a free-text release/stream name.
pub fn parse_quality(text: &str) -> (Option<u32>, Option<String>) {
    let t = text.to_lowercase();
    let height = if t.contains("2160") || t.contains("4k") || t.contains("uhd") {
        Some(2160)
    } else if t.contains("1440") {
        Some(1440)
    } else if t.contains("1080") {
        Some(1080)
    } else if t.contains("720") {
        Some(720)
    } else if t.contains("576") {
        Some(576)
    } else if t.contains("480") {
        Some(480)
    } else if t.contains("360") {
        Some(360)
    } else {
        None
    };
    let codec = if t.contains("av1") {
        Some("AV1")
    } else if t.contains("x265") || t.contains("hevc") || t.contains("h265") || t.contains("h.265") {
        Some("HEVC")
    } else if t.contains("x264") || t.contains("h264") || t.contains("h.264") || t.contains("avc") {
        Some("H.264")
    } else if t.contains("vp9") {
        Some("VP9")
    } else {
        None
    };
    (height, codec.map(str::to_string))
}

pub fn quality_label(height: Option<u32>) -> Option<String> {
    height.map(|h| match h {
        h if h >= 2000 => "4K".to_string(),
        h if h >= 1400 => "1440p".into(),
        h if h >= 1000 => "1080p".into(),
        h if h >= 700 => "720p".into(),
        h if h >= 560 => "576p".into(),
        h if h >= 470 => "480p".into(),
        h => format!("{h}p"),
    })
}

/// Normalize a 3-letter or 2-letter language code to 2 letters where known.
pub fn lang2(code: &str) -> String {
    let c = code.to_lowercase();
    let m = match c.as_str() {
        "eng" | "en" | "english" => "en",
        "spa" | "es" | "spanish" => "es",
        "fre" | "fra" | "fr" | "french" => "fr",
        "ger" | "deu" | "de" | "german" => "de",
        "ita" | "it" | "italian" => "it",
        "por" | "pt" | "pob" | "portuguese" => "pt",
        "dut" | "nld" | "nl" | "dutch" => "nl",
        "jpn" | "ja" | "japanese" => "ja",
        "kor" | "ko" | "korean" => "ko",
        "chi" | "zho" | "zh" | "chinese" => "zh",
        "rus" | "ru" | "russian" => "ru",
        "ara" | "ar" | "arabic" => "ar",
        "hin" | "hi" | "hindi" => "hi",
        "pol" | "pl" | "polish" => "pl",
        "tur" | "tr" | "turkish" => "tr",
        "swe" | "sv" | "swedish" => "sv",
        "dan" | "da" | "danish" => "da",
        "nor" | "nob" | "no" | "norwegian" => "no",
        "fin" | "fi" | "finnish" => "fi",
        _ => return c,
    };
    m.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_parsing() {
        assert_eq!(parse_quality("Movie.2019.2160p.WEB.x265"), (Some(2160), Some("HEVC".into())));
        assert_eq!(parse_quality("720p H.264"), (Some(720), Some("H.264".into())));
        assert_eq!(parse_quality("whatever"), (None, None));
        assert_eq!(quality_label(Some(1080)).as_deref(), Some("1080p"));
        assert_eq!(quality_label(Some(2160)).as_deref(), Some("4K"));
        assert_eq!(lang2("ENG"), "en");
    }
}
