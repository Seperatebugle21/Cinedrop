//! Metadata service: combines Cinemeta (always), TVmaze (always) and TMDB
//! (when the user adds a key) behind one interface, and remembers every title
//! it shows in the local `titles` table for offline cards and fuzzy search.

pub mod cinemeta;
pub mod fuzzy;
pub mod tmdb;
pub mod tvmaze;

use serde::Serialize;

use crate::db::{now, Db};
use crate::error::{CoreError, CoreResult};
use crate::http::HttpClient;
use crate::model::*;
use crate::settings::SettingsStore;

pub use cinemeta::Catalog;

pub const GENRES: &[&str] = &[
    "Action", "Adventure", "Animation", "Biography", "Comedy", "Crime", "Documentary", "Drama", "Family", "Fantasy",
    "History", "Horror", "Mystery", "Romance", "Sci-Fi", "Sport", "Thriller", "War", "Western",
];

#[derive(Clone)]
pub struct MetadataService {
    pub cinemeta: cinemeta::Cinemeta,
    pub tvmaze: tvmaze::TvMaze,
    pub tmdb: tmdb::Tmdb,
    settings: SettingsStore,
    db: Db,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub query: String,
    pub movies: Vec<MetaPreview>,
    pub series: Vec<MetaPreview>,
    pub people: Vec<PersonHit>,
    /// Set when the query looked misspelt and results came from the correction.
    pub did_you_mean: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PersonHit {
    pub id: String,
    pub name: String,
    pub photo: Option<String>,
    pub known_for: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonPage {
    pub id: String,
    pub name: String,
    pub photo: Option<String>,
    pub biography: Option<String>,
    pub known_for: Option<String>,
    pub credits: Vec<MetaPreview>,
}

/// Lists the UI can ask for.
#[derive(Debug, Clone, Copy)]
pub enum ListKind {
    Trending,
    Popular,
    TopRated,
}

impl MetadataService {
    pub fn new(http: HttpClient, settings: SettingsStore, db: Db) -> Self {
        Self {
            cinemeta: cinemeta::Cinemeta::new(http.clone()),
            tvmaze: tvmaze::TvMaze::new(http.clone()),
            tmdb: tmdb::Tmdb::new(http),
            settings,
            db,
        }
    }

    fn tmdb_key(&self) -> Option<String> {
        let k = self.settings.get().metadata.tmdb_api_key;
        (!k.trim().is_empty()).then_some(k)
    }

    /// Store previews so they can be shown offline and searched fuzzily.
    pub fn remember(&self, items: &[MetaPreview]) {
        if items.is_empty() {
            return;
        }
        let items = items.to_vec();
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            let _ = db.with(|c| {
                let tx = c.unchecked_transaction()?;
                {
                    let mut st = tx.prepare_cached(
                        "INSERT INTO titles(id,type,name,year,poster,background,genres,rating,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
                         ON CONFLICT(id) DO UPDATE SET name=excluded.name, year=COALESCE(excluded.year,year),
                           poster=COALESCE(excluded.poster,poster), background=COALESCE(excluded.background,background),
                           genres=CASE WHEN excluded.genres='[]' THEN genres ELSE excluded.genres END,
                           rating=COALESCE(excluded.rating,rating), updated_at=excluded.updated_at",
                    )?;
                    for m in &items {
                        st.execute(rusqlite::params![
                            m.id,
                            m.kind.as_str(),
                            m.name,
                            m.year,
                            m.poster,
                            m.background,
                            serde_json::to_string(&m.genres).unwrap_or_else(|_| "[]".into()),
                            m.rating,
                            now()
                        ])?;
                    }
                }
                tx.commit()
            });
        });
    }

    /// Look up stored cards by id (for watchlist, history, downloads…).
    pub fn stored_previews(&self, ids: &[String]) -> Vec<MetaPreview> {
        if ids.is_empty() {
            return vec![];
        }
        self.db
            .with(|c| {
                let mut st = c.prepare_cached("SELECT id,type,name,year,poster,background,genres,rating FROM titles WHERE id=?1")?;
                let mut out = Vec::new();
                for id in ids {
                    if let Ok(p) = st.query_row([id], row_to_preview) {
                        out.push(p);
                    }
                }
                Ok(out)
            })
            .unwrap_or_default()
    }

    pub async fn list(&self, kind: MediaType, list: ListKind, genre: Option<&str>, skip: u32) -> CoreResult<Vec<MetaPreview>> {
        let items = match (list, genre, self.tmdb_key()) {
            (ListKind::Trending, None, Some(key)) if skip == 0 => match self.tmdb.trending(&key, kind).await {
                Ok(v) if !v.is_empty() => v,
                _ => self.cinemeta.catalog(kind, Catalog::Top, None, 0).await?,
            },
            (ListKind::Trending, g, _) => self.cinemeta.catalog(kind, Catalog::Top, g, skip).await?,
            (ListKind::Popular, None, _) => {
                let year = chrono::Utc::now().format("%Y").to_string();
                let mut v = self.cinemeta.catalog(kind, Catalog::Year, Some(&year), skip).await.unwrap_or_default();
                if v.len() < 10 {
                    let last = (chrono::Utc::now().format("%Y").to_string().parse::<i32>().unwrap_or(2025) - 1).to_string();
                    v.extend(self.cinemeta.catalog(kind, Catalog::Year, Some(&last), skip).await?);
                }
                v
            }
            (ListKind::Popular, g, _) => self.cinemeta.catalog(kind, Catalog::Top, g, skip).await?,
            (ListKind::TopRated, g, _) => self.cinemeta.catalog(kind, Catalog::ImdbRating, g, skip).await?,
        };
        let mut items = dedupe(items);
        if !self.settings.get().metadata.show_adult {
            items.retain(|m| !m.genres.iter().any(|g| g.eq_ignore_ascii_case("adult")));
        }
        self.remember(&items);
        Ok(items)
    }

    pub async fn search(&self, query: &str) -> CoreResult<SearchResults> {
        let q = query.trim();
        if q.is_empty() {
            return Err(CoreError::BadRequest("Type something to search".into()));
        }
        let mut res = self.search_once(q).await;
        let total = res.movies.len() + res.series.len();
        if total < 3 {
            if let Some(better) = fuzzy::suggest(&self.db, q) {
                if !better.eq_ignore_ascii_case(q) {
                    let alt = self.search_once(&better).await;
                    if alt.movies.len() + alt.series.len() > total {
                        res.movies = alt.movies;
                        res.series = alt.series;
                        res.did_you_mean = Some(better);
                    }
                }
            }
        }
        if res.movies.is_empty() && res.series.is_empty() && res.people.is_empty() && !res.warnings.is_empty() {
            return Err(CoreError::Network(res.warnings.join("; ")));
        }
        self.remember(&res.movies);
        self.remember(&res.series);
        res.query = q.to_string();
        Ok(res)
    }

    async fn search_once(&self, q: &str) -> SearchResults {
        let key = self.tmdb_key();
        let (movies, series, tvm, people_tvm, people_tmdb) = tokio::join!(
            self.cinemeta.search(MediaType::Movie, q),
            self.cinemeta.search(MediaType::Series, q),
            self.tvmaze.search_shows(q),
            async {
                if key.is_none() {
                    self.tvmaze.search_people(q).await.ok()
                } else {
                    None
                }
            },
            async {
                match &key {
                    Some(k) => self.tmdb.search_people(k, q).await.ok(),
                    None => None,
                }
            }
        );
        let mut warnings = Vec::new();
        let movies = movies.unwrap_or_else(|e| {
            warnings.push(format!("movie search failed: {e}"));
            vec![]
        });
        let mut series = series.unwrap_or_else(|e| {
            warnings.push(format!("series search failed: {e}"));
            vec![]
        });
        // TVmaze tolerates typos; merge its hits behind Cinemeta's.
        for s in tvm.unwrap_or_default() {
            if !series.iter().any(|x| x.id == s.id) {
                series.push(s);
            }
        }
        let ql = q.to_lowercase();
        let mut people: Vec<PersonHit> = match people_tmdb {
            Some(p) => p
                .into_iter()
                .map(|p| PersonHit { id: p.id, name: p.name, photo: p.photo, known_for: p.known_for })
                .collect(),
            None => people_tvm
                .unwrap_or_default()
                .into_iter()
                .map(|p| PersonHit { id: p.id, name: p.name, photo: p.photo, known_for: None })
                .collect(),
        };
        // Only show people whose name resembles the query, so a film title
        // search is not cluttered with loosely matching actors.
        people.retain(|p| {
            let n = p.name.to_lowercase();
            n.contains(&ql) || strsim::jaro_winkler(&n, &ql) > 0.88
        });
        people.truncate(10);
        SearchResults { query: q.to_string(), movies, series, people, did_you_mean: None, warnings }
    }

    /// Autocomplete: fast local matches from known titles, then remote.
    pub async fn suggest(&self, q: &str) -> Vec<MetaPreview> {
        let q = q.trim();
        if q.len() < 2 {
            return vec![];
        }
        let mut local = fuzzy::local_matches(&self.db, q, 8);
        if local.len() < 8 {
            let (m, s) = tokio::join!(self.cinemeta.search(MediaType::Movie, q), self.cinemeta.search(MediaType::Series, q));
            let mut remote: Vec<MetaPreview> = m.unwrap_or_default().into_iter().take(5).collect();
            remote.extend(s.unwrap_or_default().into_iter().take(4));
            self.remember(&remote);
            for r in remote {
                if local.len() >= 8 {
                    break;
                }
                if !local.iter().any(|l| l.id == r.id) {
                    local.push(r);
                }
            }
        }
        local
    }

    pub async fn detail(&self, kind: MediaType, id: &str) -> CoreResult<MetaDetail> {
        let mut d = self.cinemeta.meta(kind, id).await?;
        if kind == MediaType::Series && d.episodes.is_empty() {
            if let Ok(show) = self.tvmaze.lookup_imdb(id).await {
                d.tvmaze_id = Some(show.id);
                if let Ok(eps) = self.tvmaze.episodes(show.id, id).await {
                    d.episodes = eps;
                }
            }
        }
        if let Some(key) = self.tmdb_key() {
            if d.tmdb_id.is_none() {
                if let Ok(Some((_, tid))) = self.tmdb.find(&key, id).await {
                    d.tmdb_id = Some(tid);
                }
            }
            if let Some(tid) = d.tmdb_id {
                if let Ok((cast, directors)) = self.tmdb.credits(&key, kind, tid).await {
                    if !cast.is_empty() {
                        d.cast = cast;
                    }
                    if !directors.is_empty() {
                        d.directors = directors;
                    }
                }
            }
        }
        self.remember(std::slice::from_ref(&d.preview));
        Ok(d)
    }

    /// Similar titles: TMDB recommendations when available, otherwise the most
    /// popular titles sharing the first two genres.
    pub async fn similar(&self, kind: MediaType, id: &str) -> CoreResult<Vec<MetaPreview>> {
        if let Some(key) = self.tmdb_key() {
            if let Ok(Some((k, tid))) = self.tmdb.find(&key, id).await {
                if let Ok(v) = self.tmdb.recommendations(&key, k, tid).await {
                    if !v.is_empty() {
                        self.remember(&v);
                        return Ok(v);
                    }
                }
            }
        }
        let d = self.cinemeta.meta(kind, id).await?;
        let mut out: Vec<MetaPreview> = Vec::new();
        for g in d.preview.genres.iter().take(2) {
            if let Ok(v) = self.cinemeta.catalog(kind, Catalog::Top, Some(g), 0).await {
                out.extend(v);
            }
        }
        // Rank by genre overlap, then keep catalogue order.
        let genres = &d.preview.genres;
        let mut out = dedupe(out);
        out.retain(|m| m.id != id);
        out.sort_by_key(|m| std::cmp::Reverse(m.genres.iter().filter(|g| genres.contains(g)).count()));
        out.truncate(20);
        self.remember(&out);
        Ok(out)
    }

    pub async fn collection(&self, id: &str) -> CoreResult<Option<(String, Vec<MetaPreview>)>> {
        let Some(key) = self.tmdb_key() else { return Ok(None) };
        let Some((MediaType::Movie, tid)) = self.tmdb.find(&key, id).await? else { return Ok(None) };
        let r = self.tmdb.collection(&key, tid).await?;
        if let Some((_, v)) = &r {
            self.remember(v);
        }
        Ok(r)
    }

    pub async fn watch_options(&self, kind: MediaType, id: &str, title: &str) -> CoreResult<WatchOptions> {
        let key = self
            .tmdb_key()
            .ok_or_else(|| CoreError::BadRequest("Add a free TMDB API key in Settings to see where this is streaming".into()))?;
        let region = self.settings.get().metadata.region;
        let (k, tid) = self
            .tmdb
            .find(&key, id)
            .await?
            .ok_or_else(|| CoreError::NotFound("TMDB does not know this title".into()))?;
        let _ = kind;
        self.tmdb.watch_options(&key, k, tid, &region, title).await
    }

    pub async fn person(&self, id: &str) -> CoreResult<PersonPage> {
        if let Some(n) = id.strip_prefix("tmdb:").and_then(|n| n.parse().ok()) {
            let key = self.tmdb_key().ok_or_else(|| CoreError::BadRequest("Add a TMDB API key to browse people".into()))?;
            let (p, bio, credits) = self.tmdb.person(&key, n).await?;
            self.remember(&credits);
            return Ok(PersonPage { id: p.id, name: p.name, photo: p.photo, biography: bio, known_for: p.known_for, credits });
        }
        if let Some(n) = id.strip_prefix("tvmaze:").and_then(|n| n.parse::<u64>().ok()) {
            let credits = self.tvmaze.person_shows(n).await?;
            self.remember(&credits);
            #[derive(serde::Deserialize, Default)]
            #[serde(default)]
            struct P {
                name: String,
                image: Option<tvmaze::TmImage>,
            }
            let p: P = self.cinemeta_http_person(n).await.unwrap_or_default();
            return Ok(PersonPage {
                id: id.to_string(),
                name: p.name,
                photo: p.image.and_then(|i| i.medium),
                biography: None,
                known_for: Some("Acting".into()),
                credits,
            });
        }
        Err(CoreError::NotFound("Unknown person".into()))
    }

    async fn cinemeta_http_person<T: serde::de::DeserializeOwned>(&self, id: u64) -> CoreResult<T> {
        // Small helper kept here to avoid exposing HttpClient on TvMaze.
        let http = self.tmdb_http();
        http.get_json_cached(&format!("https://api.tvmaze.com/people/{id}"), &[], std::time::Duration::from_secs(7 * 86400))
            .await
    }

    fn tmdb_http(&self) -> HttpClient {
        self.tmdb.http.clone()
    }

    pub fn genres(&self) -> &'static [&'static str] {
        GENRES
    }
}

pub(crate) fn row_to_preview(r: &rusqlite::Row) -> rusqlite::Result<MetaPreview> {
    let kind: String = r.get(1)?;
    let genres: Option<String> = r.get(6)?;
    Ok(MetaPreview {
        id: r.get(0)?,
        kind: MediaType::parse(&kind).unwrap_or(MediaType::Movie),
        name: r.get(2)?,
        year: r.get(3)?,
        poster: r.get(4)?,
        background: r.get(5)?,
        logo: None,
        genres: genres.and_then(|g| serde_json::from_str(&g).ok()).unwrap_or_default(),
        rating: r.get(7)?,
        description: None,
        runtime: None,
    })
}

pub fn dedupe(items: Vec<MetaPreview>) -> Vec<MetaPreview> {
    let mut seen = std::collections::HashSet::new();
    items.into_iter().filter(|m| seen.insert(m.id.clone())).collect()
}
