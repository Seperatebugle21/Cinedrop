//! Internet Archive "Feature Films": thousands of public-domain and Creative
//! Commons films, free to stream and download. Only items with a public-domain
//! or CC licence, or published in 1930 or earlier, are used.

use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::metadata::fuzzy;
use crate::model::{MetaDetail, MetaPreview};

pub const ID: &str = "builtin.archive";
const SEARCH: &str = "https://archive.org/advancedsearch.php";

/// Licence filter applied to every query.
const PD_FILTER: &str = "collection:feature_films AND mediatype:movies AND (licenseurl:*publicdomain* OR licenseurl:*creativecommons* OR year:[1800 TO 1930])";

#[derive(Clone)]
pub struct ArchiveProvider {
    http: HttpClient,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Doc {
    pub identifier: String,
    pub title: Value,
    pub year: Value,
    pub description: Value,
    #[serde(rename = "external-identifier")]
    pub external_identifier: Value,
    pub downloads: Option<u64>,
    pub subject: Value,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct SearchResp {
    response: SearchInner,
}
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct SearchInner {
    #[serde(rename = "numFound")]
    num_found: u64,
    docs: Vec<Doc>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct ItemMeta {
    pub metadata: Value,
    pub files: Vec<IaFile>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
pub struct IaFile {
    pub name: String,
    pub format: Option<String>,
    pub size: Option<String>,
    pub height: Option<String>,
    pub width: Option<String>,
    pub length: Option<String>,
    pub source: Option<String>,
}

fn first_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => a.first().and_then(first_str),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn all_strs(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(first_str).collect(),
        _ => vec![],
    }
}

impl Doc {
    pub fn imdb(&self) -> Option<String> {
        all_strs(&self.external_identifier)
            .into_iter()
            .find_map(|s| s.strip_prefix("urn:imdb:").map(str::to_string))
            .filter(|s| s.len() > 3 && s.starts_with("tt"))
    }
    pub fn title(&self) -> String {
        first_str(&self.title).unwrap_or_else(|| self.identifier.clone())
    }
    pub fn year(&self) -> Option<String> {
        first_str(&self.year).and_then(|y| y.get(..4).map(str::to_string))
    }

    /// A browsable card. Items with an IMDb id use it, so details and
    /// artwork come from Cinemeta; others use "ia:<identifier>".
    pub fn preview(&self) -> MetaPreview {
        let thumb = format!("https://archive.org/services/img/{}", self.identifier);
        match self.imdb() {
            Some(imdb) => MetaPreview {
                poster: Some(format!("https://images.metahub.space/poster/small/{imdb}/img")),
                background: Some(format!("https://images.metahub.space/background/medium/{imdb}/img")),
                id: imdb,
                kind: MediaType::Movie,
                name: clean_title(&self.title()),
                year: self.year(),
                logo: None,
                genres: vec![],
                rating: None,
                description: None,
                runtime: None,
            },
            None => MetaPreview {
                id: format!("ia:{}", self.identifier),
                kind: MediaType::Movie,
                name: clean_title(&self.title()),
                year: self.year(),
                poster: Some(thumb),
                background: None,
                logo: None,
                genres: vec![],
                rating: None,
                description: first_str(&self.description).map(|d| crate::metadata::tvmaze::strip_html(&d)).map(|d| truncate(&d, 400)),
                runtime: None,
            },
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>().trim_end())
    }
}

/// Archive titles often carry release notes after a slash or in brackets.
pub fn clean_title(t: &str) -> String {
    let t = t.split(" / ").next().unwrap_or(t);
    static RE: once_cell::sync::Lazy<regex::Regex> =
        once_cell::sync::Lazy::new(|| regex::Regex::new(r"\s*[\(\[](19|20)\d\d[\)\]]\s*$").unwrap());
    RE.replace(t.trim(), "").trim().to_string()
}

fn is_video(f: &IaFile) -> bool {
    let n = f.name.to_lowercase();
    let fmt = f.format.clone().unwrap_or_default().to_lowercase();
    (n.ends_with(".mp4") || n.ends_with(".m4v") || n.ends_with(".webm") || n.ends_with(".mkv") || n.ends_with(".ogv") || n.ends_with(".avi") || n.ends_with(".mpeg") || n.ends_with(".mpg"))
        && !fmt.contains("thumb")
}

pub fn file_sources(identifier: &str, files: &[IaFile]) -> (Vec<StreamSource>, Vec<SubtitleRef>) {
    let subs: Vec<SubtitleRef> = files
        .iter()
        .filter(|f| {
            let n = f.name.to_lowercase();
            n.ends_with(".srt") || n.ends_with(".vtt")
        })
        .map(|f| {
            let lang = guess_lang(&f.name);
            SubtitleRef {
                id: format!("ia:{}", f.name),
                label: lang.clone().map(|l| l.to_uppercase()).unwrap_or_else(|| f.name.clone()),
                lang: lang.unwrap_or_else(|| "en".into()),
                url: download_url(identifier, &f.name),
                format: f.name.rsplit('.').next().map(str::to_lowercase),
            }
        })
        .collect();
    let mut out: Vec<StreamSource> = files
        .iter()
        .filter(|f| is_video(f))
        .map(|f| {
            let url = download_url(identifier, &f.name);
            let ext = f.name.rsplit('.').next().unwrap_or_default().to_lowercase();
            let height = f.height.as_deref().and_then(|h| h.parse::<u32>().ok()).filter(|h| *h > 0).or_else(|| parse_quality(&f.name).0);
            let fmt = f.format.clone().unwrap_or_default();
            let codec = if fmt.to_lowercase().contains("h.264") || ext == "mp4" {
                Some("H.264".to_string())
            } else if ext == "ogv" {
                Some("Theora".into())
            } else {
                parse_quality(&fmt).1
            };
            let format = if ext == "m4v" { "mp4".to_string() } else { ext.clone() };
            let mut name_parts = vec![quality_label(height).unwrap_or_else(|| "SD".into())];
            if let Some(c) = &codec {
                name_parts.push(c.clone());
            }
            name_parts.push(format.to_uppercase());
            StreamSource {
                key: StreamSource::make_key(ID, &url),
                provider_id: ID.into(),
                provider_name: "Internet Archive".into(),
                name: name_parts.join(" · "),
                description: Some(f.name.clone()),
                kind: SourceKind::Http,
                url,
                headers: Default::default(),
                quality: quality_label(height),
                height,
                video_codec: codec,
                audio_codecs: vec![],
                audio_languages: vec![],
                audio_channels: None,
                subtitle_count: subs.len() as u32,
                subtitles: subs.clone(),
                format: Some(format),
                size: f.size.as_deref().and_then(|s| s.parse().ok()),
                can_stream: true,
                can_download: true,
                score: 0.0,
                offline: false,
            }
        })
        .collect();
    // Theora is a fallback; drop it when an MP4 of the same height exists.
    let mp4_heights: Vec<Option<u32>> = out.iter().filter(|s| s.format.as_deref() == Some("mp4")).map(|s| s.height).collect();
    out.retain(|s| s.format.as_deref() != Some("ogv") || !mp4_heights.contains(&s.height));
    (out, subs)
}

fn guess_lang(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let stem = lower.rsplit_once('.').map(|(a, _)| a).unwrap_or(&lower);
    let tail = stem.rsplit(['.', '_', '-']).next()?;
    (tail.len() == 2 || tail.len() == 3).then(|| lang2(tail)).filter(|l| l.len() == 2)
}

pub fn download_url(identifier: &str, name: &str) -> String {
    let path: Vec<String> = name.split('/').map(|p| urlencoding::encode(p).into_owned()).collect();
    format!("https://archive.org/download/{}/{}", urlencoding::encode(identifier), path.join("/"))
}

impl ArchiveProvider {
    pub fn new(http: HttpClient) -> Self {
        Self { http }
    }

    async fn search_docs(&self, q: &str, rows: u32, page: u32, sort: &str, ttl: Duration) -> CoreResult<(u64, Vec<Doc>)> {
        let fields = ["identifier", "title", "year", "external-identifier", "downloads", "description", "subject"];
        let mut url = format!("{SEARCH}?q={}&rows={rows}&page={page}&output=json", urlencoding::encode(q));
        for f in fields {
            url.push_str(&format!("&fl%5B%5D={f}"));
        }
        if !sort.is_empty() {
            url.push_str(&format!("&sort%5B%5D={}", urlencoding::encode(sort)));
        }
        let r: SearchResp = self.http.get_json_cached(&url, &[], ttl).await?;
        Ok((r.response.num_found, r.response.docs))
    }

    /// Browse the public-domain catalogue. `sort`: popular | newest | oldest | title.
    pub async fn browse(&self, query: Option<&str>, genre: Option<&str>, sort: &str, page: u32) -> CoreResult<(u64, Vec<MetaPreview>)> {
        let mut q = PD_FILTER.to_string();
        if let Some(t) = query.filter(|s| !s.trim().is_empty()) {
            q = format!("{q} AND title:({})", escape(t));
        }
        if let Some(g) = genre.filter(|s| !s.trim().is_empty()) {
            q = format!("{q} AND subject:({})", escape(g));
        }
        let sort = match sort {
            "newest" => "year desc",
            "oldest" => "year asc",
            "title" => "titleSorter asc",
            _ => "downloads desc",
        };
        let (n, docs) = self.search_docs(&q, 40, page.max(1), sort, Duration::from_secs(24 * 3600)).await?;
        let mut seen = std::collections::HashSet::new();
        let items = docs.iter().map(Doc::preview).filter(|p| seen.insert(p.id.clone())).collect();
        Ok((n, items))
    }

    pub async fn item(&self, identifier: &str) -> CoreResult<ItemMeta> {
        let url = format!("https://archive.org/metadata/{}", urlencoding::encode(identifier));
        let m: ItemMeta = self.http.get_json_cached(&url, &[], Duration::from_secs(7 * 86400)).await?;
        if m.files.is_empty() {
            return Err(CoreError::NotFound("The Internet Archive has no files for this item".into()));
        }
        Ok(m)
    }

    /// Details page for "ia:" ids.
    pub async fn detail(&self, identifier: &str) -> CoreResult<MetaDetail> {
        let m = self.item(identifier).await?;
        let md = &m.metadata;
        let runtime = m
            .files
            .iter()
            .find(|f| is_video(f))
            .and_then(|f| f.length.as_deref())
            .and_then(parse_length)
            .map(|s| format!("{} min", (s / 60.0).round() as u64));
        let description = first_str(&md["description"]).map(|d| crate::metadata::tvmaze::strip_html(&d));
        let genres: Vec<String> = all_strs(&md["subject"])
            .into_iter()
            .flat_map(|s| s.split(';').map(|x| x.trim().to_string()).collect::<Vec<_>>())
            .filter(|s| !s.is_empty() && s.len() < 24)
            .take(4)
            .collect();
        let name = clean_title(&first_str(&md["title"]).unwrap_or_else(|| identifier.into()));
        Ok(MetaDetail {
            preview: MetaPreview {
                id: format!("ia:{identifier}"),
                kind: MediaType::Movie,
                name,
                year: first_str(&md["year"]).or_else(|| first_str(&md["date"])).and_then(|y| y.get(..4).map(str::to_string)),
                poster: Some(format!("https://archive.org/services/img/{identifier}")),
                background: None,
                logo: None,
                genres,
                rating: None,
                description,
                runtime,
            },
            released: first_str(&md["date"]),
            cast: vec![],
            directors: all_strs(&md["director"])
                .into_iter()
                .chain(all_strs(&md["creator"]).into_iter().take(1))
                .take(2)
                .map(|n| crate::model::Person { name: n, role: Some("Director".into()), photo: None, id: None })
                .collect(),
            writers: vec![],
            episodes: vec![],
            trailers: vec![],
            country: first_str(&md["country"]),
            awards: None,
            status: first_str(&md["licenseurl"]).map(|l| {
                if l.contains("publicdomain") {
                    "Public domain".to_string()
                } else {
                    "Creative Commons".to_string()
                }
            }),
            tmdb_id: None,
            tvmaze_id: None,
        })
    }

    async fn find_identifiers(&self, req: &StreamRequest) -> CoreResult<Vec<String>> {
        if let Some(ident) = req.id.strip_prefix("ia:") {
            return Ok(vec![ident.to_string()]);
        }
        // Exact IMDb match first.
        let q = format!("{PD_FILTER} AND external-identifier:\"urn:imdb:{}\"", req.id);
        let (_, docs) = self.search_docs(&q, 5, 1, "downloads desc", Duration::from_secs(7 * 86400)).await?;
        if !docs.is_empty() {
            return Ok(docs.into_iter().map(|d| d.identifier).take(3).collect());
        }
        // Then by title, checked for similarity and year.
        if req.title.trim().is_empty() {
            return Ok(vec![]);
        }
        let q = format!("{PD_FILTER} AND title:({})", escape(&req.title));
        let (_, docs) = self.search_docs(&q, 15, 1, "downloads desc", Duration::from_secs(7 * 86400)).await?;
        Ok(docs
            .into_iter()
            .filter(|d| {
                let title_ok = fuzzy::score(&req.title, &clean_title(&d.title())) >= 0.93;
                let year_ok = match (req.year, d.year().and_then(|y| y.parse::<i32>().ok())) {
                    (Some(a), Some(b)) => (a - b).abs() <= 1,
                    _ => true,
                };
                let imdb_ok = d.imdb().is_none_or(|i| i == req.id);
                title_ok && year_ok && imdb_ok
            })
            .map(|d| d.identifier)
            .take(3)
            .collect())
    }
}

fn parse_length(s: &str) -> Option<f64> {
    if let Ok(v) = s.parse::<f64>() {
        return Some(v);
    }
    let parts: Vec<f64> = s.split(':').filter_map(|p| p.parse().ok()).collect();
    match parts.as_slice() {
        [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
        [m, s] => Some(m * 60.0 + s),
        _ => None,
    }
}

fn escape(s: &str) -> String {
    s.chars()
        .map(|c| if "+-&|!(){}[]^\"~*?:\\/".contains(c) { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[async_trait]
impl SourceProvider for ArchiveProvider {
    fn info(&self) -> PluginInfo {
        PluginInfo {
            id: ID.into(),
            name: "Internet Archive".into(),
            description: "Public-domain and Creative Commons feature films from archive.org. Free to stream and download.".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            author: "Cinedrop".into(),
            kind: "builtin".into(),
            types: vec!["movie".into()],
            capabilities: vec!["stream".into(), "download".into(), "catalog".into(), "subtitles".into()],
            logo: None,
            config_fields: vec![],
            permissions: vec!["archive.org".into()],
        }
    }

    async fn streams(&self, req: &StreamRequest, _config: &Value) -> CoreResult<Vec<StreamSource>> {
        if req.kind != MediaType::Movie {
            return Ok(vec![]);
        }
        let ids = self.find_identifiers(req).await?;
        let items = futures::future::join_all(ids.iter().map(|id| self.item(id))).await;
        let mut out: Vec<StreamSource> = Vec::new();
        for (id, m) in ids.iter().zip(items) {
            match m {
                Ok(m) => out.extend(file_sources(id, &m.files).0),
                Err(e) => tracing::debug!("archive item {id}: {e}"),
            }
        }
        // Keep the best few per quality level: browser-friendly formats first, then larger files.
        out.sort_by_key(|s| (std::cmp::Reverse(s.height.unwrap_or(0)), s.format.as_deref() != Some("mp4"), std::cmp::Reverse(s.size.unwrap_or(0))));
        let mut per_height: std::collections::HashMap<u32, usize> = Default::default();
        out.retain(|s| {
            let n = per_height.entry(s.height.unwrap_or(0)).or_default();
            *n += 1;
            *n <= 2
        });
        out.truncate(10);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str, format: &str, h: Option<&str>) -> IaFile {
        IaFile { name: name.into(), format: Some(format.into()), size: Some("1000".into()), height: h.map(str::to_string), ..Default::default() }
    }

    #[test]
    fn builds_sources_from_files() {
        let files = vec![
            f("Film.mp4", "h.264", Some("480")),
            f("Film.ogv", "Ogg Video", Some("480")),
            f("Film_HD.mp4", "h.264 HD", Some("1080")),
            f("Film.gif", "Animated GIF", None),
            f("Film.en.srt", "SubRip", None),
            f("Film thumb.jpg", "JPEG", None),
        ];
        let (src, subs) = file_sources("film_1950", &files);
        assert_eq!(src.len(), 2, "ogv duplicate of an mp4 height is dropped");
        assert!(src.iter().all(|s| s.can_download && s.format.as_deref() == Some("mp4")));
        assert!(src.iter().any(|s| s.height == Some(1080) && s.quality.as_deref() == Some("1080p")));
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].lang, "en");
        assert_eq!(src[0].url, "https://archive.org/download/film_1950/Film.mp4");
    }

    #[test]
    fn cleans_titles_and_reads_imdb() {
        assert_eq!(clean_title("Night of the Living Dead (1968)"), "Night of the Living Dead");
        assert_eq!(clean_title("The Ten Commandments / Blu-ray / x264"), "The Ten Commandments");
        let d: Doc = serde_json::from_str(r#"{"identifier":"x","title":"T","external-identifier":["urn:imdb:tt0014532","urn:rt:1"]}"#).unwrap();
        assert_eq!(d.imdb().as_deref(), Some("tt0014532"));
        assert_eq!(d.preview().id, "tt0014532");
        let d: Doc = serde_json::from_str(r#"{"identifier":"x","title":"T","external-identifier":"urn:imdb:tt"}"#).unwrap();
        assert_eq!(d.preview().id, "ia:x");
        assert_eq!(parse_length("01:30:00"), Some(5400.0));
    }
}
