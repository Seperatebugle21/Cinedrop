//! Home screen assembly and "Recommended for you".

use std::collections::HashMap;

use serde::Serialize;

use crate::metadata::{dedupe, Catalog, ListKind};
use crate::model::{MediaType, MetaPreview};
use crate::userdata::{Progress, UserData};
use crate::AppState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinueItem {
    pub title: MetaPreview,
    pub progress: Progress,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub id: String,
    pub title: String,
    /// Link to "see all", e.g. "/movies?list=trending".
    pub more: Option<String>,
    pub items: Vec<MetaPreview>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Home {
    pub hero: Vec<MetaPreview>,
    pub continue_watching: Vec<ContinueItem>,
    pub sections: Vec<Section>,
    pub warnings: Vec<String>,
}

fn section(id: &str, title: &str, more: Option<&str>, items: Vec<MetaPreview>) -> Option<Section> {
    (!items.is_empty()).then(|| Section { id: id.into(), title: title.into(), more: more.map(str::to_string), items })
}

pub fn continue_watching(state: &AppState, user: &UserData, limit: usize) -> Vec<ContinueItem> {
    let progress = user.continue_watching(limit).unwrap_or_default();
    let ids: Vec<String> = progress.iter().map(|p| p.title_id.clone()).collect();
    let titles: HashMap<String, MetaPreview> = state.metadata.stored_previews(&ids).into_iter().map(|t| (t.id.clone(), t)).collect();
    progress.into_iter().filter_map(|p| Some(ContinueItem { title: titles.get(&p.title_id)?.clone(), progress: p })).collect()
}

/// Genres weighted by what the user watched, saved and liked.
pub fn genre_affinity(state: &AppState, user: &UserData) -> Vec<(String, f64)> {
    let mut weights: HashMap<String, f64> = HashMap::new();
    let mut add = |ids: Vec<String>, w: f64| {
        for t in state.metadata.stored_previews(&ids) {
            for g in t.genres {
                *weights.entry(g).or_default() += w;
            }
        }
    };
    add(user.watched_title_ids().unwrap_or_default(), 1.0);
    add(user.recently_played(30).unwrap_or_default(), 1.0);
    add(user.list_ids("favorites").unwrap_or_default(), 2.0);
    add(user.list_ids("watchlist").unwrap_or_default(), 0.7);
    let mut v: Vec<(String, f64)> = weights.into_iter().collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v
}

pub async fn recommended(state: &AppState, user: &UserData) -> Vec<MetaPreview> {
    let genres = genre_affinity(state, user);
    if genres.is_empty() {
        return vec![];
    }
    let exclude: std::collections::HashSet<String> = user
        .watched_title_ids()
        .unwrap_or_default()
        .into_iter()
        .chain(user.list_ids("watchlist").unwrap_or_default())
        .chain(user.recently_played(100).unwrap_or_default())
        .collect();
    let top: Vec<String> = genres.iter().take(3).map(|g| g.0.clone()).collect();
    let futs = top.iter().flat_map(|g| {
        [MediaType::Movie, MediaType::Series].map(|k| {
            let g = g.clone();
            async move { state.metadata.cinemeta.catalog(k, Catalog::Top, Some(&g), 0).await.unwrap_or_default() }
        })
    });
    let lists: Vec<Vec<MetaPreview>> = futures::future::join_all(futs).await;
    // Interleave so the row mixes genres and types.
    let mut out = Vec::new();
    let max = lists.iter().map(Vec::len).max().unwrap_or(0);
    for i in 0..max {
        for l in &lists {
            if let Some(m) = l.get(i) {
                if !exclude.contains(&m.id) {
                    out.push(m.clone());
                }
            }
        }
    }
    let out: Vec<MetaPreview> = dedupe(out).into_iter().take(30).collect();
    state.metadata.remember(&out);
    out
}

pub async fn home(state: &AppState) -> Home {
    let user = UserData::new(state.db.clone());
    let mut warnings = Vec::new();
    let md = &state.metadata;
    let (tm, ts, pm, ps, tr, rec, pd) = tokio::join!(
        md.list(MediaType::Movie, ListKind::Trending, None, 0),
        md.list(MediaType::Series, ListKind::Trending, None, 0),
        md.list(MediaType::Movie, ListKind::Popular, None, 0),
        md.list(MediaType::Series, ListKind::Popular, None, 0),
        md.list(MediaType::Movie, ListKind::TopRated, None, 0),
        recommended(state, &user),
        async {
            if state.settings.get().privacy.local_only {
                return Ok((0, vec![]));
            }
            state.sources.archive().browse(None, None, "popular", 1).await
        },
    );
    let mut take = |r: crate::error::CoreResult<Vec<MetaPreview>>, what: &str| match r {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("{what}: {e}"));
            vec![]
        }
    };
    let trending_movies = take(tm, "Trending movies");
    let trending_series = take(ts, "Trending series");
    let popular_movies = take(pm, "Popular movies");
    let popular_series = take(ps, "Popular series");
    let top_rated = take(tr, "Top rated");
    let public_domain = match pd {
        Ok((_, v)) => v,
        Err(e) => {
            warnings.push(format!("Internet Archive: {e}"));
            vec![]
        }
    };
    state.metadata.remember(&public_domain);

    let mut hero: Vec<MetaPreview> = trending_movies
        .iter()
        .take(6)
        .chain(trending_series.iter().take(4))
        .filter(|m| m.background.is_some() && m.description.is_some())
        .cloned()
        .collect();
    hero.truncate(8);

    let watchlist = md.stored_previews(&user.list_ids("watchlist").unwrap_or_default());
    let played = md.stored_previews(&user.recently_played(20).unwrap_or_default());
    let downloaded: Vec<String> = state
        .downloads
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.state == "completed")
        .filter_map(|d| d.title_id)
        .collect();
    let downloads = md.stored_previews(&dedupe_ids(downloaded));
    let recently_added = state.library.recent_titles(20);

    let sections: Vec<Section> = [
        section("trending-movies", "Trending Movies", Some("/movies?list=trending"), trending_movies),
        section("trending-series", "Trending TV Shows", Some("/series?list=trending"), trending_series),
        section("recommended", "Recommended For You", None, rec),
        section("watchlist", "Your Watchlist", Some("/watchlist"), watchlist),
        section("popular-movies", "Popular Movies", Some("/movies?list=popular"), popular_movies),
        section("free", "Free to Watch · Public Domain", Some("/discover?tab=free"), public_domain),
        section("popular-series", "Popular Series", Some("/series?list=popular"), popular_series),
        section("recently-added", "Recently Added to Your Library", Some("/library"), recently_added),
        section("top-rated", "Top Rated", Some("/movies?list=top_rated"), top_rated),
        section("recently-played", "Recently Played", Some("/library?tab=history"), played),
        section("downloads", "Your Downloads", Some("/downloads"), downloads),
    ]
    .into_iter()
    .flatten()
    .collect();

    Home { hero, continue_watching: continue_watching(state, &user, 20), sections, warnings }
}

fn dedupe_ids(v: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    v.into_iter().filter(|x| seen.insert(x.clone())).collect()
}
