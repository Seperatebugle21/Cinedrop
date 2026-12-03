//! TVmaze: free TV metadata. Used for typo-tolerant show search, people
//! search (actors), and as an episode source when Cinemeta has none.

use std::time::Duration;

use serde::Deserialize;

use crate::error::CoreResult;
use crate::http::HttpClient;
use crate::model::*;

const BASE: &str = "https://api.tvmaze.com";

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
pub struct TmShow {
    pub id: u64,
    pub name: String,
    pub genres: Vec<String>,
    pub premiered: Option<String>,
    pub summary: Option<String>,
    pub image: Option<TmImage>,
    pub rating: Option<TmRating>,
    pub externals: Option<TmExternals>,
    pub runtime: Option<u32>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
pub struct TmImage {
    pub medium: Option<String>,
    pub original: Option<String>,
}
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
pub struct TmRating {
    pub average: Option<f64>,
}
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
pub struct TmExternals {
    pub imdb: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ShowHit {
    show: TmShow,
}
#[derive(Debug, Deserialize)]
struct PersonHit {
    person: TmPerson,
}
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct TmPerson {
    id: u64,
    name: String,
    image: Option<TmImage>,
}
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct CastCredit {
    #[serde(rename = "_embedded")]
    embedded: Option<CreditEmbed>,
}
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct CreditEmbed {
    show: Option<TmShow>,
}
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct TmEpisode {
    name: Option<String>,
    season: Option<u32>,
    number: Option<u32>,
    airdate: Option<String>,
    summary: Option<String>,
    image: Option<TmImage>,
    rating: Option<TmRating>,
}

pub fn strip_html(s: &str) -> String {
    static RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| regex::Regex::new(r"<[^>]+>").unwrap());
    RE.replace_all(s, "").replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").trim().to_string()
}

impl TmShow {
    /// Only shows with an IMDb id can be used across the app.
    pub fn preview(&self) -> Option<MetaPreview> {
        let imdb = self.externals.as_ref()?.imdb.clone().filter(|s| s.starts_with("tt"))?;
        Some(MetaPreview {
            id: imdb,
            kind: MediaType::Series,
            name: self.name.clone(),
            year: self.premiered.as_ref().and_then(|p| p.get(..4)).map(str::to_string),
            poster: self.image.as_ref().and_then(|i| i.medium.clone().or(i.original.clone())),
            background: None,
            logo: None,
            genres: self.genres.clone(),
            rating: self.rating.as_ref().and_then(|r| r.average).map(|a| format!("{a:.1}")),
            description: self.summary.as_deref().map(strip_html),
            runtime: self.runtime.map(|r| format!("{r} min")),
        })
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonResult {
    pub id: String,
    pub name: String,
    pub photo: Option<String>,
}

#[derive(Clone)]
pub struct TvMaze {
    http: HttpClient,
}

impl TvMaze {
    pub fn new(http: HttpClient) -> Self {
        Self { http }
    }

    pub async fn search_shows(&self, q: &str) -> CoreResult<Vec<MetaPreview>> {
        let url = format!("{BASE}/search/shows?q={}", urlencoding::encode(q));
        let hits: Vec<ShowHit> = self.http.get_json_cached(&url, &[], Duration::from_secs(24 * 3600)).await?;
        Ok(hits.iter().filter_map(|h| h.show.preview()).collect())
    }

    pub async fn search_people(&self, q: &str) -> CoreResult<Vec<PersonResult>> {
        let url = format!("{BASE}/search/people?q={}", urlencoding::encode(q));
        let hits: Vec<PersonHit> = self.http.get_json_cached(&url, &[], Duration::from_secs(24 * 3600)).await?;
        Ok(hits
            .into_iter()
            .map(|h| PersonResult {
                id: format!("tvmaze:{}", h.person.id),
                name: h.person.name,
                photo: h.person.image.and_then(|i| i.medium),
            })
            .collect())
    }

    /// Shows a person appeared in.
    pub async fn person_shows(&self, id: u64) -> CoreResult<Vec<MetaPreview>> {
        let url = format!("{BASE}/people/{id}/castcredits?embed=show");
        let credits: Vec<CastCredit> = self.http.get_json_cached(&url, &[], Duration::from_secs(7 * 86400)).await?;
        let mut out: Vec<MetaPreview> = Vec::new();
        for c in credits {
            if let Some(p) = c.embedded.and_then(|e| e.show).and_then(|s| s.preview()) {
                if !out.iter().any(|o| o.id == p.id) {
                    out.push(p);
                }
            }
        }
        Ok(out)
    }

    pub async fn lookup_imdb(&self, imdb: &str) -> CoreResult<TmShow> {
        let url = format!("{BASE}/lookup/shows?imdb={}", urlencoding::encode(imdb));
        self.http.get_json_cached(&url, &[], Duration::from_secs(7 * 86400)).await
    }

    pub async fn episodes(&self, show_id: u64, imdb: &str) -> CoreResult<Vec<Episode>> {
        let url = format!("{BASE}/shows/{show_id}/episodes?specials=1");
        let eps: Vec<TmEpisode> = self.http.get_json_cached(&url, &[], Duration::from_secs(24 * 3600)).await?;
        let mut special_no = 0;
        Ok(eps
            .into_iter()
            .filter_map(|e| {
                let season = e.season?;
                let episode = match e.number {
                    Some(n) => n,
                    None => {
                        special_no += 1;
                        special_no
                    }
                };
                let season = if e.number.is_none() { 0 } else { season };
                Some(Episode {
                    id: format!("{imdb}:{season}:{episode}"),
                    season,
                    episode,
                    name: e.name.unwrap_or_else(|| format!("Episode {episode}")),
                    overview: e.summary.as_deref().map(strip_html).filter(|s| !s.is_empty()),
                    thumbnail: e.image.and_then(|i| i.original.or(i.medium)),
                    released: e.airdate.filter(|s| !s.is_empty()),
                    rating: e.rating.and_then(|r| r.average).map(|a| format!("{a:.1}")),
                })
            })
            .collect())
    }
}
