//! Sources on this computer: completed downloads and the scanned library.

use async_trait::async_trait;
use serde_json::Value;

use super::*;
use crate::media::probe::ProbeInfo;

pub const DOWNLOADS_ID: &str = "builtin.downloads";
pub const LIBRARY_ID: &str = "builtin.library";

fn file_source(provider_id: &str, provider_name: &str, path: &str, size: Option<u64>, probe: Option<ProbeInfo>, label_hint: &str) -> StreamSource {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    let (hint_h, hint_codec) = parse_quality(label_hint);
    let height = probe.as_ref().and_then(|p| p.video.as_ref().map(|v| v.height)).filter(|h| *h > 0).or(hint_h);
    let codec = probe.as_ref().and_then(|p| p.video.as_ref().map(|v| crate::media::probe::codec_label(&v.codec))).or(hint_codec);
    let audio = probe.as_ref().map(|p| p.audio.clone()).unwrap_or_default();
    let subs = probe.as_ref().map(|p| p.subtitles.len() as u32).unwrap_or(0);
    let mut parts = vec![quality_label(height).unwrap_or_else(|| "Original".into())];
    if let Some(c) = &codec {
        parts.push(c.clone());
    }
    parts.push(ext.to_uppercase());
    StreamSource {
        key: StreamSource::make_key(provider_id, path),
        provider_id: provider_id.into(),
        provider_name: provider_name.into(),
        name: parts.join(" · "),
        description: std::path::Path::new(path).file_name().map(|f| f.to_string_lossy().into_owned()),
        kind: SourceKind::File,
        url: path.to_string(),
        headers: Default::default(),
        quality: quality_label(height),
        height,
        video_codec: codec,
        audio_codecs: audio.iter().map(|a| crate::media::probe::codec_label(&a.codec)).collect(),
        audio_languages: audio.iter().filter_map(|a| a.language.clone()).map(|l| lang2(&l)).collect(),
        audio_channels: audio.iter().map(|a| a.channels).max(),
        subtitles: vec![],
        subtitle_count: subs,
        format: Some(if ext == "m4v" { "mp4".into() } else { ext }),
        size,
        can_stream: true,
        can_download: false,
        score: 0.0,
        offline: true,
    }
}

pub struct DownloadsProvider {
    db: Db,
}

impl DownloadsProvider {
    pub fn new(db: Db) -> Self {
        Self { db }
    }
}

#[async_trait]
impl SourceProvider for DownloadsProvider {
    fn info(&self) -> PluginInfo {
        PluginInfo {
            id: DOWNLOADS_ID.into(),
            name: "Downloads".into(),
            description: "Plays titles you downloaded, without an internet connection.".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            author: "Cinedrop".into(),
            kind: "builtin".into(),
            types: vec!["movie".into(), "series".into()],
            capabilities: vec!["stream".into()],
            logo: None,
            config_fields: vec![],
            permissions: vec!["local files".into()],
        }
    }
    fn remote(&self) -> bool {
        false
    }

    async fn streams(&self, req: &StreamRequest, _config: &Value) -> CoreResult<Vec<StreamSource>> {
        let vid = req.video_id();
        let rows: Vec<(String, Option<i64>, Option<String>, Option<String>)> = self
            .db
            .run(move |c| {
                let mut st = c.prepare("SELECT file_path, bytes_total, quality, meta FROM downloads WHERE state='completed' AND video_id=?1")?;
                let rows = st.query_map([vid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
                rows.collect()
            })
            .await?;
        Ok(rows
            .into_iter()
            .filter(|(p, ..)| std::path::Path::new(p).exists())
            .map(|(p, size, quality, meta)| {
                let probe = meta.and_then(|m| serde_json::from_str::<Value>(&m).ok()).and_then(|m| serde_json::from_value(m["probe"].clone()).ok());
                file_source(DOWNLOADS_ID, "Downloaded", &p, size.map(|s| s as u64), probe, quality.as_deref().unwrap_or(""))
            })
            .collect())
    }
}

pub struct LibraryProvider {
    db: Db,
}

impl LibraryProvider {
    pub fn new(db: Db) -> Self {
        Self { db }
    }
}

#[async_trait]
impl SourceProvider for LibraryProvider {
    fn info(&self) -> PluginInfo {
        PluginInfo {
            id: LIBRARY_ID.into(),
            name: "Local Library".into(),
            description: "Movies and episodes in the folders you add under Library → Folders.".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            author: "Cinedrop".into(),
            kind: "builtin".into(),
            types: vec!["movie".into(), "series".into()],
            capabilities: vec!["stream".into()],
            logo: None,
            config_fields: vec![],
            permissions: vec!["local files".into()],
        }
    }
    fn remote(&self) -> bool {
        false
    }

    async fn streams(&self, req: &StreamRequest, _config: &Value) -> CoreResult<Vec<StreamSource>> {
        let id = req.id.clone();
        let (s, e) = (req.season, req.episode);
        let rows: Vec<(String, i64, Option<String>)> = self
            .db
            .run(move |c| {
                let mut st = c.prepare(
                    "SELECT path, size, probe FROM library_items WHERE title_id=?1 AND (?2 IS NULL OR season=?2) AND (?3 IS NULL OR episode=?3)",
                )?;
                let rows = st.query_map(rusqlite::params![id, s, e], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect()
            })
            .await?;
        Ok(rows
            .into_iter()
            .filter(|(p, ..)| std::path::Path::new(p).exists())
            .map(|(p, size, probe)| {
                let probe = probe.and_then(|j| serde_json::from_str(&j).ok());
                let name = p.clone();
                file_source(LIBRARY_ID, "Local Library", &p, Some(size as u64), probe, &name)
            })
            .collect())
    }
}
