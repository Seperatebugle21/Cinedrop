//! TMDB (optional, needs the user's free API key): trending, recommendations,
//! people, collections, cast photos and "where to watch" (data by JustWatch).

use std::time::Duration;

use futures::StreamExt;
use serde::Deserialize;
use serde_json::Value;

use crate::error::{CoreError, CoreResult};
use crate::http::HttpClient;
use crate::model::*;

const BASE: &str = "https://api.themoviedb.org/3";
pub const IMG: &str = "https://image.tmdb.org/t/p";

#[derive(Clone)]
pub struct Tmdb {
    pub(crate) http: HttpClient,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
pub struct TItem {
    pub id: u64,
    pub media_type: Option<String>,
    pub title: Option<String>,
    pub name: Option<String>,
    pub release_date: Option<String>,
    pub first_air_date: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub overview: Option<String>,
    pub vote_average: Option<f64>,
    pub genre_ids: Vec<u64>,
    pub character: Option<String>,
    pub job: Option<String>,
    pub popularity: Option<f64>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct Page {
    results: Vec<TItem>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TPerson {
    pub id: String,
    pub name: String,
    pub photo: Option<String>,
    pub known_for: Option<String>,
}

fn genre_name(id: u64) -> Option<&'static str> {
    Some(match id {
        28 => "Action",
        12 => "Adventure",
        16 => "Animation",
        35 => "Comedy",
        80 => "Crime",
        99 => "Documentary",
        18 => "Drama",
        10751 => "Family",
        14 => "Fantasy",
        36 => "History",
        27 => "Horror",
        10402 => "Music",
        9648 => "Mystery",
        10749 => "Romance",
        878 => "Sci-Fi",
        53 => "Thriller",
        10752 => "War",
        37 => "Western",
        10759 => "Action",
        10765 => "Sci-Fi",
        10768 => "War",
        10762 => "Kids",
        10764 => "Reality",
        10767 => "Talk-Show",
        _ => return None,
    })
}

pub fn img(path: &Option<String>, size: &str) -> Option<String> {
    path.as_ref().filter(|p| !p.is_empty()).map(|p| format!("{IMG}/{size}{p}"))
}

/// A search page on the provider's own site, so a click lands on the title.
pub fn provider_search_url(provider: &str, title: &str) -> Option<String> {
    let q = urlencoding::encode(title);
    let p = provider.to_lowercase();
    let url = if p.contains("tubi") {
        format!("https://tubitv.com/search/{q}")
    } else if p.contains("pluto") {
        format!("https://pluto.tv/search/details?query={q}")
    } else if p.contains("plex") {
        format!("https://watch.plex.tv/search?q={q}")
    } else if p.contains("roku") {
        format!("https://therokuchannel.roku.com/search/{q}")
    } else if p.contains("crackle") {
        format!("https://www.crackle.com/search?query={q}")
    } else if p.contains("kanopy") {
        format!("https://www.kanopy.com/search?query={q}")
    } else if p.contains("hoopla") {
        format!("https://www.hoopladigital.com/search?q={q}")
    } else if p.contains("youtube") {
        format!("https://www.youtube.com/results?search_query={q}")
    } else if p.contains("netflix") {
        format!("https://www.netflix.com/search?q={q}")
    } else if p.contains("prime video") || p.contains("amazon") {
        format!("https://www.primevideo.com/search?phrase={q}")
    } else if p.contains("disney") {
        format!("https://www.disneyplus.com/search?q={q}")
    } else if p.contains("apple tv") {
        format!("https://tv.apple.com/search?term={q}")
    } else if p.contains("max") {
        format!("https://play.max.com/search?q={q}")
    } else if p.contains("hulu") {
        format!("https://www.hulu.com/search?q={q}")
    } else if p.contains("paramount") {
        format!("https://www.paramountplus.com/search/?q={q}")
    } else if p.contains("peacock") {
        format!("https://www.peacocktv.com/search?q={q}")
    } else {
        return None;
    };
    Some(url)
}

impl Tmdb {
    pub fn new(http: HttpClient) -> Self {
        Self { http }
    }

    fn auth(key: &str) -> (String, Option<String>) {
        // v4 read access tokens are JWTs; v3 keys are 32 hex characters.
        if key.len() > 40 {
            (String::new(), Some(format!("Bearer {key}")))
        } else {
            (format!("api_key={key}"), None)
        }
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, key: &str, path: &str, ttl: Duration) -> CoreResult<T> {
        if key.trim().is_empty() {
            return Err(CoreError::BadRequest("Add a TMDB API key in Settings → Metadata".into()));
        }
        let (q, bearer) = Self::auth(key.trim());
        let sep = if path.contains('?') { '&' } else { '?' };
        let url = if q.is_empty() { format!("{BASE}{path}") } else { format!("{BASE}{path}{sep}{q}") };
        let headers: Vec<(&str, &str)> = bearer.as_deref().map(|b| vec![("Authorization", b)]).unwrap_or_default();
        self.http.get_json_cached(&url, &headers, ttl).await.map_err(|e| match e {
            CoreError::Upstream(m) if m.contains("401") => CoreError::BadRequest("TMDB rejected the API key".into()),
            other => other,
        })
    }

    /// Check a key works.
    pub async fn validate(&self, key: &str) -> CoreResult<()> {
        let _: Value = self.get(key, "/configuration", Duration::from_secs(60)).await?;
        Ok(())
    }

    /// TMDB id → IMDb id (cached for a month).
    async fn imdb_id(&self, key: &str, kind: MediaType, id: u64) -> Option<String> {
        let path = format!("/{}/{id}/external_ids", tmdb_kind(kind));
        let v: Value = self.get(key, &path, Duration::from_secs(30 * 86400)).await.ok()?;
        v.get("imdb_id").and_then(Value::as_str).filter(|s| s.starts_with("tt")).map(str::to_string)
    }

    /// Convert TMDB results to previews keyed by IMDb id, dropping ones without.
    pub async fn to_previews(&self, key: &str, items: Vec<TItem>, default_kind: Option<MediaType>) -> Vec<MetaPreview> {
        let futs = items.into_iter().filter_map(|it| {
            let kind = match it.media_type.as_deref() {
                Some("movie") => MediaType::Movie,
                Some("tv") => MediaType::Series,
                Some(_) => return None,
                None => default_kind?,
            };
            Some(async move {
                let id = self.imdb_id(key, kind, it.id).await?;
                Some(MetaPreview {
                    id,
                    kind,
                    name: it.title.clone().or(it.name.clone()).unwrap_or_default(),
                    year: it.release_date.clone().or(it.first_air_date.clone()).and_then(|d| d.get(..4).map(str::to_string)),
                    poster: img(&it.poster_path, "w342"),
                    background: img(&it.backdrop_path, "w1280"),
                    logo: None,
                    genres: it.genre_ids.iter().filter_map(|g| genre_name(*g)).map(str::to_string).collect(),
                    rating: it.vote_average.filter(|v| *v > 0.0).map(|v| format!("{v:.1}")),
                    description: it.overview.clone().filter(|s| !s.is_empty()),
                    runtime: None,
                })
            })
        });
        let results: Vec<Option<MetaPreview>> = futures::stream::iter(futs).buffered(8).collect().await;
        let mut out: Vec<MetaPreview> = Vec::new();
        for p in results.into_iter().flatten() {
            if !p.name.is_empty() && !out.iter().any(|o| o.id == p.id) {
                out.push(p);
            }
        }
        out
    }

    pub async fn trending(&self, key: &str, kind: MediaType) -> CoreResult<Vec<MetaPreview>> {
        let page: Page = self.get(key, &format!("/trending/{}/week", tmdb_kind(kind)), Duration::from_secs(6 * 3600)).await?;
        Ok(self.to_previews(key, page.results, Some(kind)).await)
    }

    pub async fn find(&self, key: &str, imdb: &str) -> CoreResult<Option<(MediaType, u64)>> {
        let v: Value =
            self.get(key, &format!("/find/{imdb}?external_source=imdb_id"), Duration::from_secs(30 * 86400)).await?;
        for (field, kind) in [("movie_results", MediaType::Movie), ("tv_results", MediaType::Series)] {
            if let Some(id) = v.get(field).and_then(|a| a.get(0)).and_then(|m| m.get("id")).and_then(Value::as_u64) {
                return Ok(Some((kind, id)));
            }
        }
        Ok(None)
    }

    pub async fn recommendations(&self, key: &str, kind: MediaType, tmdb_id: u64) -> CoreResult<Vec<MetaPreview>> {
        let page: Page = self
            .get(key, &format!("/{}/{tmdb_id}/recommendations", tmdb_kind(kind)), Duration::from_secs(7 * 86400))
            .await?;
        Ok(self.to_previews(key, page.results.into_iter().take(20).collect(), Some(kind)).await)
    }

    /// Cast with photos, directors.
    pub async fn credits(&self, key: &str, kind: MediaType, tmdb_id: u64) -> CoreResult<(Vec<Person>, Vec<Person>)> {
        let path = match kind {
            MediaType::Movie => format!("/movie/{tmdb_id}/credits"),
            MediaType::Series => format!("/tv/{tmdb_id}/aggregate_credits"),
        };
        let v: Value = self.get(key, &path, Duration::from_secs(7 * 86400)).await?;
        let cast = v["cast"]
            .as_array()
            .map(|a| {
                a.iter()
                    .take(20)
                    .map(|c| Person {
                        name: c["name"].as_str().unwrap_or_default().to_string(),
                        role: c["character"]
                            .as_str()
                            .or_else(|| c["roles"].get(0).and_then(|r| r["character"].as_str()))
                            .map(str::to_string)
                            .filter(|s| !s.is_empty()),
                        photo: img(&c["profile_path"].as_str().map(str::to_string), "w185"),
                        id: c["id"].as_u64().map(|i| format!("tmdb:{i}")),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let directors = v["crew"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|c| {
                        c["job"].as_str() == Some("Director")
                            || c["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["job"].as_str() == Some("Director")))
                    })
                    .take(4)
                    .map(|c| Person {
                        name: c["name"].as_str().unwrap_or_default().to_string(),
                        role: Some("Director".into()),
                        photo: img(&c["profile_path"].as_str().map(str::to_string), "w185"),
                        id: c["id"].as_u64().map(|i| format!("tmdb:{i}")),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok((cast, directors))
    }

    pub async fn search_people(&self, key: &str, q: &str) -> CoreResult<Vec<TPerson>> {
        let v: Value = self
            .get(key, &format!("/search/person?query={}", urlencoding::encode(q)), Duration::from_secs(86400))
            .await?;
        Ok(v["results"]
            .as_array()
            .map(|a| {
                a.iter()
                    .take(12)
                    .map(|p| TPerson {
                        id: format!("tmdb:{}", p["id"].as_u64().unwrap_or(0)),
                        name: p["name"].as_str().unwrap_or_default().to_string(),
                        photo: img(&p["profile_path"].as_str().map(str::to_string), "w185"),
                        known_for: p["known_for_department"].as_str().map(str::to_string),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn person(&self, key: &str, id: u64) -> CoreResult<(TPerson, Option<String>, Vec<MetaPreview>)> {
        let v: Value = self.get(key, &format!("/person/{id}"), Duration::from_secs(7 * 86400)).await?;
        let person = TPerson {
            id: format!("tmdb:{id}"),
            name: v["name"].as_str().unwrap_or_default().to_string(),
            photo: img(&v["profile_path"].as_str().map(str::to_string), "h632"),
            known_for: v["known_for_department"].as_str().map(str::to_string),
        };
        let bio = v["biography"].as_str().map(str::to_string).filter(|s| !s.is_empty());
        let credits: Value = self.get(key, &format!("/person/{id}/combined_credits"), Duration::from_secs(7 * 86400)).await?;
        let mut items: Vec<TItem> = Vec::new();
        for field in ["cast", "crew"] {
            if let Some(a) = credits[field].as_array() {
                for c in a {
                    if let Ok(it) = serde_json::from_value::<TItem>(c.clone()) {
                        if field == "crew" && it.job.as_deref() != Some("Director") {
                            continue;
                        }
                        if !items.iter().any(|i| i.id == it.id && i.media_type == it.media_type) {
                            items.push(it);
                        }
                    }
                }
            }
        }
        items.sort_by(|a, b| b.popularity.unwrap_or(0.0).total_cmp(&a.popularity.unwrap_or(0.0)));
        items.truncate(40);
        let previews = self.to_previews(key, items, None).await;
        Ok((person, bio, previews))
    }

    /// Movies in the same collection (franchise).
    pub async fn collection(&self, key: &str, tmdb_movie_id: u64) -> CoreResult<Option<(String, Vec<MetaPreview>)>> {
        let v: Value = self.get(key, &format!("/movie/{tmdb_movie_id}"), Duration::from_secs(7 * 86400)).await?;
        let Some(cid) = v["belongs_to_collection"]["id"].as_u64() else { return Ok(None) };
        let c: Value = self.get(key, &format!("/collection/{cid}"), Duration::from_secs(7 * 86400)).await?;
        let mut parts: Vec<TItem> =
            c["parts"].as_array().map(|a| a.iter().filter_map(|p| serde_json::from_value(p.clone()).ok()).collect()).unwrap_or_default();
        parts.sort_by(|a, b| a.release_date.cmp(&b.release_date));
        let name = c["name"].as_str().unwrap_or("Collection").to_string();
        Ok(Some((name, self.to_previews(key, parts, Some(MediaType::Movie)).await)))
    }

    pub async fn watch_options(&self, key: &str, kind: MediaType, tmdb_id: u64, region: &str, title: &str) -> CoreResult<WatchOptions> {
        let v: Value = self
            .get(key, &format!("/{}/{tmdb_id}/watch/providers", tmdb_kind(kind)), Duration::from_secs(24 * 3600))
            .await?;
        let r = &v["results"][region.to_uppercase()];
        let link = r["link"].as_str().map(str::to_string);
        let mut options = Vec::new();
        for offer in ["free", "ads", "flatrate", "rent", "buy"] {
            if let Some(list) = r[offer].as_array() {
                for p in list {
                    let name = p["provider_name"].as_str().unwrap_or_default().to_string();
                    let pid = p["provider_id"].as_u64().unwrap_or(0);
                    if options.iter().any(|o: &WatchOption| o.provider_id == pid && o.offer == offer) {
                        continue;
                    }
                    let url = provider_search_url(&name, title).or_else(|| link.clone()).unwrap_or_default();
                    options.push(WatchOption {
                        provider_id: pid,
                        provider_name: name,
                        logo: img(&p["logo_path"].as_str().map(str::to_string), "w92"),
                        offer: offer.to_string(),
                        url,
                    });
                }
            }
        }
        Ok(WatchOptions { region: region.to_uppercase(), options, link, attribution: "Availability data by JustWatch via TMDB".into() })
    }
}

fn tmdb_kind(k: MediaType) -> &'static str {
    match k {
        MediaType::Movie => "movie",
        MediaType::Series => "tv",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_links_target_their_own_search() {
        assert_eq!(provider_search_url("Tubi TV", "Heat").unwrap(), "https://tubitv.com/search/Heat");
        assert!(provider_search_url("Pluto TV", "A B").unwrap().contains("A%20B"));
        assert!(provider_search_url("Some Unknown Service", "x").is_none());
    }
}
