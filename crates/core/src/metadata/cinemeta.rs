//! Cinemeta: the public Stremio metadata add-on. No API key; catalogues and
//! details for practically every IMDb-listed movie and series.

use std::time::Duration;

use serde::Deserialize;

use crate::error::CoreResult;
use crate::http::HttpClient;
use crate::model::*;

pub const BASE: &str = "https://v3-cinemeta.strem.io";

#[derive(Debug, Deserialize)]
struct CatalogResp {
    #[serde(default)]
    metas: Vec<CMeta>,
}

#[derive(Debug, Deserialize)]
struct MetaResp {
    meta: Option<CMeta>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub(crate) struct CMeta {
    id: String,
    imdb_id: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    name: String,
    year: Option<String>,
    #[serde(rename = "releaseInfo")]
    release_info: Option<String>,
    poster: Option<String>,
    background: Option<String>,
    logo: Option<String>,
    genres: Option<Vec<String>>,
    genre: Option<Vec<String>>,
    #[serde(rename = "imdbRating")]
    imdb_rating: Option<String>,
    description: Option<String>,
    runtime: Option<String>,
    released: Option<String>,
    cast: Option<Vec<String>>,
    director: Option<Vec<String>>,
    writer: Option<Vec<String>>,
    country: Option<String>,
    awards: Option<String>,
    status: Option<String>,
    moviedb_id: Option<u64>,
    trailers: Option<Vec<CTrailer>>,
    videos: Option<Vec<CVideo>>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct CTrailer {
    source: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct CVideo {
    id: String,
    name: Option<String>,
    title: Option<String>,
    season: Option<u32>,
    episode: Option<u32>,
    number: Option<u32>,
    overview: Option<String>,
    description: Option<String>,
    thumbnail: Option<String>,
    released: Option<String>,
    #[serde(rename = "firstAired")]
    first_aired: Option<String>,
    rating: Option<serde_json::Value>,
}

fn nonempty(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.trim().is_empty())
}

impl CMeta {
    pub(crate) fn preview(&self) -> Option<MetaPreview> {
        let kind = MediaType::parse(&self.kind)?;
        let id = self.imdb_id.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| self.id.clone());
        if id.is_empty() || self.name.is_empty() {
            return None;
        }
        let year = nonempty(self.year.clone())
            .or_else(|| nonempty(self.release_info.clone()))
            .map(|y| y.replace('–', "-"));
        Some(MetaPreview {
            id,
            kind,
            name: self.name.clone(),
            year,
            poster: nonempty(self.poster.clone()),
            background: nonempty(self.background.clone()),
            logo: nonempty(self.logo.clone()),
            genres: self.genres.clone().or_else(|| self.genre.clone()).unwrap_or_default(),
            rating: nonempty(self.imdb_rating.clone()),
            description: nonempty(self.description.clone()),
            runtime: nonempty(self.runtime.clone()),
        })
    }

    fn detail(self) -> Option<MetaDetail> {
        let preview = self.preview()?;
        let mut episodes: Vec<Episode> = self
            .videos
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| {
                let season = v.season?;
                let episode = v.episode.or(v.number)?;
                Some(Episode {
                    id: if v.id.is_empty() { format!("{}:{season}:{episode}", preview.id) } else { v.id },
                    season,
                    episode,
                    name: v.name.or(v.title).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("Episode {episode}")),
                    overview: nonempty(v.overview.or(v.description)),
                    thumbnail: nonempty(v.thumbnail),
                    released: nonempty(v.released.or(v.first_aired)),
                    rating: v.rating.and_then(|r| match r {
                        serde_json::Value::String(s) if !s.is_empty() && s != "0" => Some(s),
                        serde_json::Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    }),
                })
            })
            .collect();
        episodes.sort_by_key(|e| (e.season == 0, e.season, e.episode));
        let person = |n: String| Person { name: n, role: None, photo: None, id: None };
        Some(MetaDetail {
            released: nonempty(self.released),
            cast: self.cast.unwrap_or_default().into_iter().map(person).collect(),
            directors: self.director.unwrap_or_default().into_iter().map(person).collect(),
            writers: self.writer.unwrap_or_default(),
            episodes,
            trailers: self
                .trailers
                .unwrap_or_default()
                .into_iter()
                .filter(|t| !t.source.is_empty())
                .map(|t| Trailer { youtube_id: t.source, name: t.kind.unwrap_or_else(|| "Trailer".into()) })
                .collect(),
            country: nonempty(self.country),
            awards: nonempty(self.awards),
            status: nonempty(self.status),
            tmdb_id: self.moviedb_id,
            tvmaze_id: None,
            preview,
        })
    }
}

/// Catalogue names offered by Cinemeta.
#[derive(Debug, Clone, Copy)]
pub enum Catalog {
    /// Currently popular.
    Top,
    /// Highest IMDb rating.
    ImdbRating,
    /// Popular in a given year (pass the year as genre).
    Year,
}

impl Catalog {
    fn id(&self) -> &'static str {
        match self {
            Catalog::Top => "top",
            Catalog::ImdbRating => "imdbRating",
            Catalog::Year => "year",
        }
    }
}

#[derive(Clone)]
pub struct Cinemeta {
    http: HttpClient,
}

impl Cinemeta {
    pub fn new(http: HttpClient) -> Self {
        Self { http }
    }

    pub async fn catalog(
        &self,
        kind: MediaType,
        catalog: Catalog,
        genre: Option<&str>,
        skip: u32,
    ) -> CoreResult<Vec<MetaPreview>> {
        let mut extra = Vec::new();
        if let Some(g) = genre {
            extra.push(format!("genre={}", urlencoding::encode(g)));
        }
        if skip > 0 {
            extra.push(format!("skip={skip}"));
        }
        let url = if extra.is_empty() {
            format!("{BASE}/catalog/{}/{}.json", kind.as_str(), catalog.id())
        } else {
            format!("{BASE}/catalog/{}/{}/{}.json", kind.as_str(), catalog.id(), extra.join("&"))
        };
        let resp: CatalogResp = self.http.get_json_cached(&url, &[], Duration::from_secs(6 * 3600)).await?;
        Ok(resp.metas.iter().filter_map(CMeta::preview).collect())
    }

    pub async fn search(&self, kind: MediaType, query: &str) -> CoreResult<Vec<MetaPreview>> {
        let url = format!("{BASE}/catalog/{}/top/search={}.json", kind.as_str(), urlencoding::encode(query.trim()));
        let resp: CatalogResp = self.http.get_json_cached(&url, &[], Duration::from_secs(24 * 3600)).await?;
        Ok(resp.metas.iter().filter_map(CMeta::preview).collect())
    }

    pub async fn meta(&self, kind: MediaType, id: &str) -> CoreResult<MetaDetail> {
        let url = format!("{BASE}/meta/{}/{}.json", kind.as_str(), urlencoding::encode(id));
        let resp: MetaResp = self.http.get_json_cached(&url, &[], Duration::from_secs(24 * 3600)).await?;
        resp.meta
            .and_then(CMeta::detail)
            .ok_or_else(|| crate::error::CoreError::NotFound(format!("No details for {id}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_series_detail_with_episodes() {
        let json = r#"{"meta":{"id":"tt1","imdb_id":"tt1","type":"series","name":"Show","releaseInfo":"2008–2013",
          "genres":["Drama"],"imdbRating":"9.5","cast":["A","B"],"director":[],
          "videos":[{"id":"tt1:1:2","name":"Two","season":1,"episode":2},{"id":"tt1:0:1","name":"Special","season":0,"episode":1},{"id":"tt1:1:1","name":"","season":1,"number":1,"rating":"7.7"}]}}"#;
        let m: MetaResp = serde_json::from_str(json).unwrap();
        let d = m.meta.unwrap().detail().unwrap();
        assert_eq!(d.preview.year.as_deref(), Some("2008-2013"));
        assert_eq!(d.episodes.len(), 3);
        assert_eq!((d.episodes[0].season, d.episodes[0].episode), (1, 1));
        assert_eq!(d.episodes[0].name, "Episode 1");
        assert_eq!(d.episodes[0].rating.as_deref(), Some("7.7"));
        assert_eq!(d.episodes[2].season, 0, "specials sort last");
        assert_eq!(d.cast.len(), 2);
    }
}
