//! Jellyfin: stream and download from the user's own media server.

use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::metadata::fuzzy;

pub const ID: &str = "builtin.jellyfin";

pub struct JellyfinProvider {
    http: HttpClient,
}

#[derive(Debug, Clone)]
struct Conf {
    server: String,
    key: String,
    allow_download: bool,
}

fn conf(cfg: &Value) -> CoreResult<Conf> {
    let server = cfg["serverUrl"].as_str().unwrap_or_default().trim().trim_end_matches('/').to_string();
    let key = cfg["apiKey"].as_str().unwrap_or_default().trim().to_string();
    if server.is_empty() || key.is_empty() {
        return Err(CoreError::BadRequest("Jellyfin needs a server address and an API key".into()));
    }
    let parsed = reqwest::Url::parse(&server).map_err(|_| CoreError::BadRequest("The Jellyfin address is not a valid URL".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(CoreError::BadRequest("The Jellyfin address must start with http:// or https://".into()));
    }
    Ok(Conf { server, key, allow_download: cfg["allowDownloads"].as_bool().unwrap_or(true) })
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
struct Items {
    items: Vec<Item>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default, rename_all = "PascalCase")]
pub struct Item {
    pub id: String,
    pub name: String,
    pub production_year: Option<i32>,
    pub provider_ids: std::collections::HashMap<String, String>,
    pub index_number: Option<u32>,
    pub parent_index_number: Option<u32>,
    pub media_sources: Vec<MediaSource>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default, rename_all = "PascalCase")]
pub struct MediaSource {
    pub id: String,
    pub name: Option<String>,
    pub container: Option<String>,
    pub size: Option<u64>,
    pub media_streams: Vec<MediaStream>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default, rename_all = "PascalCase")]
pub struct MediaStream {
    #[serde(rename = "Type")]
    pub kind: String,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub height: Option<u32>,
    pub channels: Option<u32>,
    pub index: i64,
    pub is_external: bool,
    pub display_title: Option<String>,
}

impl Item {
    fn imdb(&self) -> Option<&str> {
        self.provider_ids.iter().find(|(k, _)| k.eq_ignore_ascii_case("imdb")).map(|(_, v)| v.as_str())
    }
}

pub fn item_sources(c_server: &str, key: &str, item: &Item, allow_download: bool) -> Vec<StreamSource> {
    item.media_sources
        .iter()
        .map(|ms| {
            let video = ms.media_streams.iter().find(|s| s.kind == "Video");
            let audio: Vec<&MediaStream> = ms.media_streams.iter().filter(|s| s.kind == "Audio").collect();
            let subs: Vec<&MediaStream> = ms.media_streams.iter().filter(|s| s.kind == "Subtitle").collect();
            let height = video.and_then(|v| v.height);
            let codec = video.and_then(|v| v.codec.as_deref()).map(crate::media::probe::codec_label);
            let container = ms.container.clone().map(|c| c.split(',').next().unwrap_or("").to_lowercase());
            let url = format!(
                "{c_server}/Videos/{}/stream?static=true&mediaSourceId={}&api_key={}",
                item.id,
                urlencoding::encode(&ms.id),
                urlencoding::encode(key)
            );
            let subtitles = subs
                .iter()
                .filter(|s| s.is_external || matches!(s.codec.as_deref(), Some("srt" | "subrip" | "ass" | "ssa" | "webvtt" | "vtt" | "mov_text")))
                .map(|s| SubtitleRef {
                    id: format!("jf:{}:{}", ms.id, s.index),
                    lang: s.language.as_deref().map(lang2).unwrap_or_else(|| "und".into()),
                    label: s.display_title.clone().unwrap_or_else(|| s.language.clone().unwrap_or_else(|| "Subtitles".into())),
                    url: format!(
                        "{c_server}/Videos/{}/{}/Subtitles/{}/Stream.srt?api_key={}",
                        item.id,
                        urlencoding::encode(&ms.id),
                        s.index,
                        urlencoding::encode(key)
                    ),
                    format: Some("srt".into()),
                })
                .collect();
            let mut name = vec![quality_label(height).unwrap_or_else(|| "Original".into())];
            if let Some(c) = &codec {
                name.push(c.clone());
            }
            if let Some(c) = &container {
                name.push(c.to_uppercase());
            }
            StreamSource {
                key: StreamSource::make_key(ID, &format!("{}:{}", item.id, ms.id)),
                provider_id: ID.into(),
                provider_name: "Jellyfin".into(),
                name: name.join(" · "),
                description: ms.name.clone(),
                kind: SourceKind::Http,
                url,
                headers: Default::default(),
                quality: quality_label(height),
                height,
                video_codec: codec,
                audio_codecs: audio.iter().filter_map(|a| a.codec.as_deref()).map(crate::media::probe::codec_label).collect(),
                audio_languages: audio.iter().filter_map(|a| a.language.as_deref()).map(lang2).collect(),
                audio_channels: audio.iter().filter_map(|a| a.channels).max(),
                subtitle_count: subs.len() as u32,
                subtitles,
                format: container,
                size: ms.size,
                can_stream: true,
                can_download: allow_download,
                score: 0.0,
                offline: false,
            }
        })
        .collect()
}

impl JellyfinProvider {
    pub fn new(http: HttpClient) -> Self {
        Self { http }
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, c: &Conf, path: &str) -> CoreResult<T> {
        let auth = format!("MediaBrowser Client=\"Cinedrop\", Device=\"Desktop\", DeviceId=\"cinedrop\", Version=\"{}\", Token=\"{}\"", env!("CARGO_PKG_VERSION"), c.key);
        let url = format!("{}{path}", c.server);
        self.http
            .get_json_cached(&url, &[("Authorization", &auth), ("X-Emby-Token", &c.key)], Duration::from_secs(60))
            .await
            .map_err(|e| match e {
                CoreError::Upstream(m) if m.contains("401") => CoreError::BadRequest("Jellyfin rejected the API key".into()),
                e => e,
            })
    }

    async fn find(&self, c: &Conf, req: &StreamRequest, item_type: &str) -> CoreResult<Option<Item>> {
        let fields = "Fields=ProviderIds,MediaSources,ProductionYear";
        if req.id.starts_with("tt") {
            let by_id: Items = self
                .get(c, &format!("/Items?Recursive=true&IncludeItemTypes={item_type}&AnyProviderIdEquals=imdb.{}&{fields}", req.id))
                .await?;
            if let Some(i) = by_id.items.into_iter().find(|i| i.imdb() == Some(req.id.as_str())) {
                return Ok(Some(i));
            }
        }
        let by_name: Items = self
            .get(c, &format!("/Items?Recursive=true&IncludeItemTypes={item_type}&SearchTerm={}&Limit=20&{fields}", urlencoding::encode(&req.title)))
            .await?;
        Ok(by_name.items.into_iter().find(|i| {
            if let Some(imdb) = i.imdb() {
                return imdb == req.id;
            }
            fuzzy::score(&req.title, &i.name) >= 0.95
                && match (req.year, i.production_year) {
                    (Some(a), Some(b)) => (a - b).abs() <= 1,
                    _ => true,
                }
        }))
    }
}

#[async_trait]
impl SourceProvider for JellyfinProvider {
    fn info(&self) -> PluginInfo {
        PluginInfo {
            id: ID.into(),
            name: "Jellyfin".into(),
            description: "Stream and download from your own Jellyfin media server.".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            author: "Cinedrop".into(),
            kind: "builtin".into(),
            types: vec!["movie".into(), "series".into()],
            capabilities: vec!["stream".into(), "download".into(), "subtitles".into()],
            logo: None,
            config_fields: vec![
                ConfigField { key: "serverUrl".into(), label: "Server address".into(), kind: "url".into(), required: true, help: Some("For example http://192.168.1.20:8096".into()) },
                ConfigField { key: "apiKey".into(), label: "API key".into(), kind: "password".into(), required: true, help: Some("Dashboard → API Keys in Jellyfin".into()) },
                ConfigField { key: "allowDownloads".into(), label: "Allow downloads".into(), kind: "bool".into(), required: false, help: None },
            ],
            permissions: vec!["your Jellyfin server".into()],
        }
    }

    async fn test(&self, config: &Value) -> CoreResult<String> {
        let c = conf(config)?;
        let info: Value = self.get(&c, "/System/Info").await?;
        Ok(format!(
            "Connected to {} (Jellyfin {})",
            info["ServerName"].as_str().unwrap_or("server"),
            info["Version"].as_str().unwrap_or("?")
        ))
    }

    async fn streams(&self, req: &StreamRequest, config: &Value) -> CoreResult<Vec<StreamSource>> {
        let c = conf(config)?;
        match (req.kind, req.season, req.episode) {
            (MediaType::Movie, ..) => {
                let Some(item) = self.find(&c, req, "Movie").await? else { return Ok(vec![]) };
                Ok(item_sources(&c.server, &c.key, &item, c.allow_download))
            }
            (MediaType::Series, Some(s), Some(e)) => {
                let Some(series) = self.find(&c, req, "Series").await? else { return Ok(vec![]) };
                let eps: Items = self
                    .get(&c, &format!("/Shows/{}/Episodes?Season={s}&Fields=MediaSources,ProviderIds", series.id))
                    .await?;
                Ok(eps
                    .items
                    .iter()
                    .filter(|i| i.index_number == Some(e) && i.parent_index_number.is_none_or(|p| p == s))
                    .flat_map(|i| item_sources(&c.server, &c.key, i, c.allow_download))
                    .collect())
            }
            _ => Ok(vec![]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_media_sources() {
        let item: Item = serde_json::from_value(serde_json::json!({
            "Id": "abc", "Name": "Film", "ProviderIds": {"Imdb": "tt1"},
            "MediaSources": [{"Id": "ms1", "Container": "mkv", "Size": 1000,
              "MediaStreams": [
                {"Type": "Video", "Codec": "hevc", "Height": 2160, "Index": 0},
                {"Type": "Audio", "Codec": "eac3", "Language": "eng", "Channels": 6, "Index": 1},
                {"Type": "Subtitle", "Codec": "subrip", "Language": "fre", "Index": 2, "DisplayTitle": "French"}
              ]}]
        }))
        .unwrap();
        assert_eq!(item.imdb(), Some("tt1"));
        let s = &item_sources("http://jf", "KEY", &item, true)[0];
        assert_eq!(s.height, Some(2160));
        assert_eq!(s.video_codec.as_deref(), Some("HEVC"));
        assert_eq!(s.audio_languages, vec!["en"]);
        assert_eq!(s.audio_channels, Some(6));
        assert_eq!(s.subtitles[0].lang, "fr");
        assert!(s.url.starts_with("http://jf/Videos/abc/stream?static=true"));
        assert!(conf(&serde_json::json!({"serverUrl": "ftp://x", "apiKey": "k"})).is_err());
    }
}
