//! Stremio add-on protocol: an add-on is a remote HTTP service described by a
//! JSON manifest. No add-on code runs inside Cinedrop; we only fetch JSON.
//! Only direct HTTP(S) streams are playable; torrent streams are ignored.

use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub name: String,
    pub description: String,
    pub logo: Option<String>,
    pub types: Vec<String>,
    pub resources: Vec<Value>,
    pub id_prefixes: Option<Vec<String>>,
    pub catalogs: Vec<Value>,
    pub contact_email: Option<String>,
    pub behavior_hints: Value,
}

impl Manifest {
    /// Whether the add-on serves a resource for a type and id.
    pub fn supports(&self, resource: &str, kind: &str, id: &str) -> bool {
        self.resources.iter().any(|r| match r {
            Value::String(s) => s == resource && self.types.iter().any(|t| t == kind) && prefix_ok(&self.id_prefixes, id),
            Value::Object(o) => {
                o.get("name").and_then(Value::as_str) == Some(resource)
                    && o.get("types").and_then(Value::as_array).map_or(self.types.iter().any(|t| t == kind), |a| a.iter().any(|t| t.as_str() == Some(kind)))
                    && prefix_ok(
                        &o.get("idPrefixes").and_then(|p| serde_json::from_value(p.clone()).ok()).or(self.id_prefixes.clone()),
                        id,
                    )
            }
            _ => false,
        })
    }

    fn resource_names(&self) -> Vec<String> {
        self.resources
            .iter()
            .filter_map(|r| match r {
                Value::String(s) => Some(s.clone()),
                Value::Object(o) => o.get("name").and_then(Value::as_str).map(str::to_string),
                _ => None,
            })
            .collect()
    }
}

fn prefix_ok(prefixes: &Option<Vec<String>>, id: &str) -> bool {
    match prefixes {
        Some(p) if !p.is_empty() => p.iter().any(|x| id.starts_with(x.as_str())),
        _ => true,
    }
}

pub fn normalize_manifest_url(input: &str) -> CoreResult<String> {
    let mut s = input.trim().to_string();
    if let Some(rest) = s.strip_prefix("stremio://") {
        s = format!("https://{rest}");
    }
    let url = reqwest::Url::parse(&s).map_err(|_| CoreError::BadRequest("That is not a valid add-on link".into()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(CoreError::BadRequest("Add-on links must use http or https".into()));
    }
    let mut s = url.to_string();
    if !s.ends_with("/manifest.json") {
        s = format!("{}/manifest.json", s.trim_end_matches('/'));
    }
    Ok(s)
}

pub async fn fetch_manifest(http: &HttpClient, url: &str) -> CoreResult<Manifest> {
    let m: Manifest = http.get_json(url, &[]).await.map_err(|e| match e {
        CoreError::NotFound(_) => CoreError::BadRequest("No add-on manifest at that address".into()),
        e => e,
    })?;
    if m.id.trim().is_empty() || m.name.trim().is_empty() {
        return Err(CoreError::BadRequest("The manifest has no id or name".into()));
    }
    if m.resources.is_empty() {
        return Err(CoreError::BadRequest("The add-on offers no resources".into()));
    }
    if m.behavior_hints.get("configurationRequired").and_then(Value::as_bool) == Some(true) {
        return Err(CoreError::BadRequest("This add-on must be configured on its website first; install the configured link".into()));
    }
    Ok(m)
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct StreamsResp {
    streams: Vec<RawStream>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
struct RawStream {
    url: Option<String>,
    yt_id: Option<String>,
    external_url: Option<String>,
    info_hash: Option<String>,
    name: Option<String>,
    title: Option<String>,
    description: Option<String>,
    subtitles: Vec<RawSub>,
    behavior_hints: Value,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
struct RawSub {
    id: Option<String>,
    url: String,
    lang: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct SubsResp {
    subtitles: Vec<RawSub>,
}

pub struct StremioAddon {
    http: HttpClient,
    manifest_url: String,
    manifest: Manifest,
}

impl StremioAddon {
    pub fn new(http: HttpClient, manifest_url: String, manifest: Manifest) -> Self {
        Self { http, manifest_url, manifest }
    }

    fn base(&self) -> &str {
        self.manifest_url.trim_end_matches("/manifest.json")
    }

    fn video_id(req: &StreamRequest) -> String {
        req.video_id()
    }

    fn convert(&self, raw: RawStream, allow_download: bool) -> Option<StreamSource> {
        let text = [raw.name.clone(), raw.title.clone(), raw.description.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let (height, codec) = parse_quality(&text);
        let headers: BTreeMap<String, String> = raw.behavior_hints["proxyHeaders"]["request"]
            .as_object()
            .map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
            .unwrap_or_default();
        let filename = raw.behavior_hints["filename"].as_str().map(str::to_string);
        let size = raw.behavior_hints["videoSize"].as_u64();
        let label = raw.name.clone().unwrap_or_else(|| self.manifest.name.clone()).replace('\n', " ");
        let desc = raw.title.clone().or(raw.description.clone()).map(|d| d.replace('\n', " · "));
        let subtitles: Vec<SubtitleRef> = raw
            .subtitles
            .iter()
            .map(|s| SubtitleRef {
                id: s.id.clone().unwrap_or_else(|| s.url.clone()),
                lang: lang2(&s.lang),
                label: s.lang.clone(),
                url: s.url.clone(),
                format: None,
            })
            .collect();
        let (kind, url, can_stream) = if let Some(u) = raw.url.filter(|u| u.starts_with("http://") || u.starts_with("https://")) {
            let lower = u.to_lowercase();
            let kind = if lower.contains(".m3u8") { SourceKind::Hls } else { SourceKind::Http };
            (kind, u, true)
        } else if let Some(u) = raw.external_url.filter(|u| u.starts_with("http")) {
            (SourceKind::External, u, false)
        } else if let Some(y) = raw.yt_id {
            (SourceKind::External, format!("https://www.youtube.com/watch?v={y}"), false)
        } else {
            // infoHash (torrent) and anything else is not supported.
            let _ = raw.info_hash;
            return None;
        };
        let format = if kind == SourceKind::Hls {
            Some("hls".to_string())
        } else {
            filename
                .as_deref()
                .or_else(|| url.split('?').next())
                .and_then(|f| f.rsplit_once('.').map(|(_, e)| e.to_lowercase()))
                .filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        };
        Some(StreamSource {
            key: StreamSource::make_key(&self.manifest.id, &url),
            provider_id: self.manifest.id.clone(),
            provider_name: self.manifest.name.clone(),
            name: label,
            description: desc,
            kind,
            url,
            headers,
            quality: quality_label(height),
            height,
            video_codec: codec,
            audio_codecs: vec![],
            audio_languages: vec![],
            audio_channels: None,
            subtitle_count: subtitles.len() as u32,
            subtitles,
            format,
            size,
            can_stream,
            can_download: can_stream && kind == SourceKind::Http && allow_download,
            score: 0.0,
            offline: false,
        })
    }
}

#[async_trait]
impl SourceProvider for StremioAddon {
    fn info(&self) -> PluginInfo {
        let mut caps: Vec<String> = self.manifest.resource_names().into_iter().filter(|r| r != "meta").collect();
        if caps.iter().any(|c| c == "stream") {
            caps.push("download".into());
        }
        PluginInfo {
            id: self.manifest.id.clone(),
            name: self.manifest.name.clone(),
            description: self.manifest.description.clone(),
            version: self.manifest.version.clone(),
            author: self.manifest.contact_email.clone().unwrap_or_else(|| crate::http::host(&self.manifest_url)),
            kind: "stremio".into(),
            types: self.manifest.types.clone(),
            capabilities: caps,
            logo: self.manifest.logo.clone(),
            config_fields: vec![ConfigField {
                key: "allowDownloads".into(),
                label: "Allow downloading from this add-on".into(),
                kind: "bool".into(),
                required: false,
                help: Some("Only turn this on if you have the right to download what it offers.".into()),
            }],
            permissions: vec![crate::http::host(&self.manifest_url)],
        }
    }

    async fn test(&self, _config: &Value) -> CoreResult<String> {
        fetch_manifest(&self.http, &self.manifest_url).await?;
        Ok("The add-on is reachable".into())
    }

    async fn streams(&self, req: &StreamRequest, config: &Value) -> CoreResult<Vec<StreamSource>> {
        let vid = Self::video_id(req);
        if !self.manifest.supports("stream", req.kind.as_str(), &vid) {
            return Ok(vec![]);
        }
        let url = format!("{}/stream/{}/{}.json", self.base(), req.kind.as_str(), urlencoding::encode(&vid));
        let r: StreamsResp = self.http.get_json_cached(&url, &[], Duration::from_secs(1800)).await?;
        let allow = config["allowDownloads"].as_bool().unwrap_or(false);
        Ok(r.streams.into_iter().filter_map(|s| self.convert(s, allow)).collect())
    }

    async fn subtitles(&self, req: &StreamRequest, _config: &Value) -> CoreResult<Vec<SubtitleRef>> {
        let vid = Self::video_id(req);
        if !self.manifest.supports("subtitles", req.kind.as_str(), &vid) {
            return Ok(vec![]);
        }
        let url = format!("{}/subtitles/{}/{}.json", self.base(), req.kind.as_str(), urlencoding::encode(&vid));
        let r: SubsResp = self.http.get_json_cached(&url, &[], Duration::from_secs(6 * 3600)).await?;
        Ok(r.subtitles
            .into_iter()
            .filter(|s| s.url.starts_with("http"))
            .map(|s| SubtitleRef {
                id: s.id.unwrap_or_else(|| s.url.clone()),
                lang: lang2(&s.lang),
                label: format!("{} · {}", s.lang, self.manifest.name),
                url: s.url,
                format: None,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addon() -> StremioAddon {
        let m: Manifest = serde_json::from_value(serde_json::json!({
            "id": "org.example", "version": "1.0.0", "name": "Example", "types": ["movie", "series"],
            "resources": ["stream", {"name": "subtitles", "types": ["movie"], "idPrefixes": ["tt"]}],
            "idPrefixes": ["tt"], "catalogs": []
        }))
        .unwrap();
        StremioAddon::new(HttpClient::new(Db::open_in_memory().unwrap()).unwrap(), "https://example.org/manifest.json".into(), m)
    }

    #[test]
    fn manifest_support_rules() {
        let a = addon();
        assert!(a.manifest.supports("stream", "movie", "tt123"));
        assert!(a.manifest.supports("stream", "series", "tt123:1:2"));
        assert!(!a.manifest.supports("stream", "movie", "ia:abc"));
        assert!(a.manifest.supports("subtitles", "movie", "tt1"));
        assert!(!a.manifest.supports("subtitles", "series", "tt1:1:1"));
        assert!(!a.manifest.supports("catalog", "movie", "tt1"));
    }

    #[test]
    fn converts_streams_and_ignores_torrents() {
        let a = addon();
        let raw: StreamsResp = serde_json::from_value(serde_json::json!({"streams": [
            {"url": "https://cdn.example.org/film.mp4", "name": "Example\n1080p", "title": "Film x264",
             "behaviorHints": {"proxyHeaders": {"request": {"Referer": "https://example.org"}}}},
            {"infoHash": "abcdef", "name": "torrent"},
            {"externalUrl": "https://example.org/watch/1", "name": "Web"},
            {"url": "https://cdn.example.org/live/master.m3u8?token=1", "name": "HLS"}
        ]}))
        .unwrap();
        let v: Vec<_> = raw.streams.into_iter().filter_map(|s| a.convert(s, false)).collect();
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].height, Some(1080));
        assert_eq!(v[0].format.as_deref(), Some("mp4"));
        assert_eq!(v[0].headers.get("Referer").map(String::as_str), Some("https://example.org"));
        assert!(!v[0].can_download, "downloads are off unless enabled for the add-on");
        assert_eq!(v[1].kind, SourceKind::External);
        assert!(!v[1].can_stream);
        assert_eq!(v[2].kind, SourceKind::Hls);
    }

    #[test]
    fn normalizes_links() {
        assert_eq!(normalize_manifest_url("stremio://a.org/x").unwrap(), "https://a.org/x/manifest.json");
        assert_eq!(normalize_manifest_url("https://a.org/manifest.json").unwrap(), "https://a.org/manifest.json");
        assert!(normalize_manifest_url("file:///etc/passwd").is_err());
    }
}
