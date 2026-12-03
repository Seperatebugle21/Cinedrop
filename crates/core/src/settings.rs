//! Typed user settings stored as one JSON document.

use std::sync::Arc;

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::config::CoreConfig;
use crate::db::Db;
use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub general: GeneralSettings,
    pub playback: PlaybackSettings,
    pub subtitles: SubtitleSettings,
    pub downloads: DownloadSettings,
    pub sources: SourceSettings,
    pub privacy: PrivacySettings,
    pub metadata: MetadataSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct GeneralSettings {
    pub language: String,
    /// dark | oled
    pub theme: String,
    /// red | purple | blue
    pub accent: String,
    pub animations: bool,
    /// home | discover | library | downloads
    pub start_page: String,
    pub sidebar_collapsed: bool,
    pub launch_fullscreen: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybackSettings {
    /// builtin | external
    pub default_player: String,
    /// Path or command of the external player (mpv, vlc).
    pub external_player: String,
    /// auto | 2160 | 1440 | 1080 | 720 | 480 | 360 | original
    pub preferred_quality: String,
    pub preferred_audio_language: String,
    pub hardware_acceleration: bool,
    pub default_speed: f64,
    pub autoplay_next: bool,
    pub skip_intro_auto: bool,
    pub volume_normalization: bool,
    /// Seconds of credits before the end at which "next episode" appears.
    pub next_episode_countdown: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct SubtitleSettings {
    pub preferred_language: String,
    pub enabled_by_default: bool,
    /// Percent of default size.
    pub size: u32,
    /// Percent from the bottom.
    pub position: u32,
    pub background: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DownloadSettings {
    pub folder: String,
    pub max_concurrent: u32,
    /// best | 1080 | 720 | 480 | smallest
    pub quality: String,
    pub organize: bool,
    pub max_retries: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct SourceSettings {
    pub auto_select: bool,
    pub auto_fallback: bool,
    pub prefer_downloaded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PrivacySettings {
    /// No network requests except to user-configured local sources.
    pub local_only: bool,
    pub save_search_history: bool,
    pub save_watch_history: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct MetadataSettings {
    /// Optional TMDB API key (v3) or read access token (v4). Enables trending,
    /// people search, similar titles and "where to watch".
    pub tmdb_api_key: String,
    /// ISO 3166-1 country for "where to watch".
    pub region: String,
    pub show_adult: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            language: "en".into(),
            theme: "dark".into(),
            accent: "red".into(),
            animations: true,
            start_page: "home".into(),
            sidebar_collapsed: false,
            launch_fullscreen: false,
        }
    }
}
impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            default_player: "builtin".into(),
            external_player: String::new(),
            preferred_quality: "auto".into(),
            preferred_audio_language: "en".into(),
            hardware_acceleration: true,
            default_speed: 1.0,
            autoplay_next: true,
            skip_intro_auto: false,
            volume_normalization: false,
            next_episode_countdown: 30,
        }
    }
}
impl Default for SubtitleSettings {
    fn default() -> Self {
        Self { preferred_language: "en".into(), enabled_by_default: false, size: 100, position: 8, background: false }
    }
}
impl Default for DownloadSettings {
    fn default() -> Self {
        Self { folder: String::new(), max_concurrent: 2, quality: "best".into(), organize: true, max_retries: 3 }
    }
}
impl Default for SourceSettings {
    fn default() -> Self {
        Self { auto_select: false, auto_fallback: true, prefer_downloaded: true }
    }
}
impl Default for PrivacySettings {
    fn default() -> Self {
        Self { local_only: false, save_search_history: true, save_watch_history: true }
    }
}
impl Default for MetadataSettings {
    fn default() -> Self {
        Self { tmdb_api_key: String::new(), region: "US".into(), show_adult: false }
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            general: Default::default(),
            playback: Default::default(),
            subtitles: Default::default(),
            downloads: Default::default(),
            sources: Default::default(),
            privacy: Default::default(),
            metadata: Default::default(),
        }
    }
}

#[derive(Clone)]
pub struct SettingsStore {
    db: Db,
    current: Arc<RwLock<Settings>>,
}

const KEY: &str = "settings";

impl SettingsStore {
    pub fn new(db: Db, config: &CoreConfig) -> Self {
        let mut s: Settings = db
            .with(|c| c.query_row("SELECT value FROM settings WHERE key=?1", [KEY], |r| r.get::<_, String>(0)))
            .ok()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        if s.downloads.folder.is_empty() {
            s.downloads.folder = config.default_download_dir().to_string_lossy().into_owned();
        }
        Self { db, current: Arc::new(RwLock::new(s)) }
    }

    pub fn get(&self) -> Settings {
        self.current.read().clone()
    }

    pub fn update(&self, mut next: Settings) -> CoreResult<Settings> {
        next.downloads.max_concurrent = next.downloads.max_concurrent.clamp(1, 8);
        next.downloads.max_retries = next.downloads.max_retries.min(10);
        next.playback.default_speed = next.playback.default_speed.clamp(0.25, 4.0);
        next.subtitles.size = next.subtitles.size.clamp(50, 250);
        next.subtitles.position = next.subtitles.position.min(80);
        if next.downloads.folder.trim().is_empty() {
            return Err(CoreError::BadRequest("Choose a download folder".into()));
        }
        let json = serde_json::to_string(&next).map_err(|e| CoreError::Internal(e.to_string()))?;
        self.db.with(|c| {
            c.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [KEY, &json])
        })?;
        *self.current.write() = next.clone();
        Ok(next)
    }

    /// Apply a partial JSON patch (deep merge) to the settings.
    pub fn patch(&self, patch: serde_json::Value) -> CoreResult<Settings> {
        let mut base = serde_json::to_value(self.get()).map_err(|e| CoreError::Internal(e.to_string()))?;
        merge(&mut base, patch);
        let next: Settings = serde_json::from_value(base).map_err(|e| CoreError::BadRequest(format!("invalid settings: {e}")))?;
        self.update(next)
    }
}

fn merge(a: &mut serde_json::Value, b: serde_json::Value) {
    match (a, b) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            for (k, v) in b {
                merge(a.entry(k).or_insert(serde_json::Value::Null), v);
            }
        }
        (a, b) => *a = b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_persists_and_clamps() {
        let db = Db::open_in_memory().unwrap();
        let cfg = CoreConfig::new(std::env::temp_dir());
        let store = SettingsStore::new(db.clone(), &cfg);
        let s = store.patch(serde_json::json!({"downloads": {"maxConcurrent": 50}, "general": {"accent": "purple"}})).unwrap();
        assert_eq!(s.downloads.max_concurrent, 8);
        assert_eq!(s.general.accent, "purple");
        let again = SettingsStore::new(db, &cfg);
        assert_eq!(again.get().general.accent, "purple");
    }
}
