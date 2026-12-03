//! Local media library: watched folders, scanning, metadata matching.

pub mod parse;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::Serialize;

use crate::db::{now, Db};
use crate::error::{CoreError, CoreResult};
use crate::events::{Event, EventBus};
use crate::media::MediaService;
use crate::metadata::{fuzzy, MetadataService};
use crate::model::{MediaType, MetaPreview};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    pub path: String,
    pub root: String,
    pub size: u64,
    pub kind: String,
    pub parsed_title: String,
    pub year: Option<i32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub title_id: Option<String>,
    pub match_name: Option<String>,
    pub poster: Option<String>,
    pub added_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRoot {
    pub path: String,
    pub added_at: i64,
    pub last_scan: Option<i64>,
    pub exists: bool,
    pub items: i64,
}

#[derive(Clone)]
pub struct LibraryService {
    db: Db,
    metadata: MetadataService,
    media: MediaService,
    events: EventBus,
    scanning: Arc<AtomicBool>,
}

fn read_item(r: &rusqlite::Row) -> rusqlite::Result<LibraryItem> {
    Ok(LibraryItem {
        path: r.get(0)?,
        root: r.get(1)?,
        size: r.get::<_, i64>(2)? as u64,
        kind: r.get(3)?,
        parsed_title: r.get(4)?,
        year: r.get(5)?,
        season: r.get(6)?,
        episode: r.get(7)?,
        title_id: r.get(8)?,
        match_name: r.get(9)?,
        poster: r.get(10)?,
        added_at: r.get(11)?,
    })
}
const ITEM_COLS: &str = "path,root,size,kind,parsed_title,year,season,episode,title_id,match_name,poster,added_at";

impl LibraryService {
    pub fn new(db: Db, metadata: MetadataService, media: MediaService, events: EventBus) -> Self {
        Self { db, metadata, media, events, scanning: Arc::new(AtomicBool::new(false)) }
    }

    pub fn roots(&self) -> CoreResult<Vec<LibraryRoot>> {
        self.db.with(|c| {
            let mut st = c.prepare(
                "SELECT r.path, r.added_at, r.last_scan, (SELECT COUNT(*) FROM library_items i WHERE i.root=r.path) FROM library_roots r ORDER BY r.added_at",
            )?;
            let rows = st.query_map([], |r| {
                let path: String = r.get(0)?;
                Ok(LibraryRoot { exists: Path::new(&path).is_dir(), path, added_at: r.get(1)?, last_scan: r.get(2)?, items: r.get(3)? })
            })?;
            rows.collect()
        })
    }

    pub fn add_root(&self, path: &str) -> CoreResult<()> {
        let p = PathBuf::from(path.trim());
        if !p.is_dir() {
            return Err(CoreError::BadRequest("That folder does not exist".into()));
        }
        let p = p.canonicalize().unwrap_or(p);
        let s = p.to_string_lossy().into_owned();
        self.db.with(|c| c.execute("INSERT OR IGNORE INTO library_roots(path, added_at) VALUES(?1, ?2)", rusqlite::params![s, now()]))?;
        Ok(())
    }

    pub fn remove_root(&self, path: &str) -> CoreResult<()> {
        self.db.with(|c| {
            c.execute("DELETE FROM library_items WHERE root=?1", [path])?;
            c.execute("DELETE FROM library_roots WHERE path=?1", [path])
        })?;
        Ok(())
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::Relaxed)
    }

    pub fn items(&self) -> CoreResult<Vec<LibraryItem>> {
        self.db.with(|c| {
            let mut st = c.prepare(&format!("SELECT {ITEM_COLS} FROM library_items ORDER BY added_at DESC"))?;
            let rows = st.query_map([], read_item)?;
            rows.collect()
        })
    }

    /// Titles in the library, newest first (for "Recently Added").
    pub fn recent_titles(&self, limit: usize) -> Vec<MetaPreview> {
        let ids: Vec<String> = self
            .db
            .with(|c| {
                let mut st = c.prepare(
                    "SELECT title_id, MAX(added_at) m FROM library_items WHERE title_id IS NOT NULL GROUP BY title_id ORDER BY m DESC LIMIT ?1",
                )?;
                let rows = st.query_map([limit as i64], |r| r.get(0))?;
                rows.collect()
            })
            .unwrap_or_default();
        self.metadata.stored_previews(&ids)
    }

    /// Start a scan in the background. Returns false if one is running.
    pub fn scan(&self) -> bool {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return false;
        }
        let me = self.clone();
        tokio::spawn(async move {
            let r = me.scan_all().await;
            me.scanning.store(false, Ordering::SeqCst);
            let msg = match &r {
                Ok((n, m)) => format!("Library updated: {n} files, {m} matched"),
                Err(e) => format!("Library scan failed: {e}"),
            };
            let (n, m) = r.unwrap_or((0, 0));
            me.events.emit(Event::LibraryScan { running: false, scanned: n, matched: m, message: Some(msg) });
        });
        true
    }

    async fn scan_all(&self) -> CoreResult<(u64, u64)> {
        let roots = self.roots()?;
        let known: HashMap<String, (i64, i64)> = self.db.with(|c| {
            let mut st = c.prepare("SELECT path, mtime, size FROM library_items")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
            rows.collect()
        })?;
        let mut seen = std::collections::HashSet::new();
        let mut scanned = 0u64;
        let mut matched = 0u64;
        let mut match_cache: HashMap<(String, Option<i32>, bool), Option<MetaPreview>> = HashMap::new();
        for root in roots.iter().filter(|r| r.exists) {
            let root_path = root.path.clone();
            let files: Vec<(PathBuf, u64, i64)> = tokio::task::spawn_blocking(move || {
                walkdir::WalkDir::new(&root_path)
                    .follow_links(true)
                    .into_iter()
                    .filter_map(Result::ok)
                    .filter(|e| e.file_type().is_file() && parse::is_video(e.path()))
                    .filter(|e| !e.path().to_string_lossy().to_lowercase().contains("sample"))
                    .filter_map(|e| {
                        let md = e.metadata().ok()?;
                        let mtime = md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
                        Some((e.path().to_path_buf(), md.len(), mtime))
                    })
                    .collect()
            })
            .await
            .map_err(|e| CoreError::Internal(e.to_string()))?;
            for (path, size, mtime) in files {
                let key = path.to_string_lossy().into_owned();
                seen.insert(key.clone());
                scanned += 1;
                if known.get(&key) == Some(&(mtime, size as i64)) {
                    continue;
                }
                let parsed = parse::parse_path(&path);
                let ep = parsed.is_episode();
                let cache_key = (parsed.title.to_lowercase(), parsed.year, ep);
                let hit = match match_cache.get(&cache_key) {
                    Some(h) => h.clone(),
                    None => {
                        let h = self.match_title(&parsed).await;
                        match_cache.insert(cache_key, h.clone());
                        h
                    }
                };
                if hit.is_some() {
                    matched += 1;
                }
                let probe = self.media.probe_input(&key, &Default::default()).await.ok();
                let kind = match (&hit, ep) {
                    (_, true) => "episode",
                    (Some(_), false) => "movie",
                    (None, false) => "other",
                };
                let probe_json = probe.map(|p| serde_json::to_string(&p).unwrap_or_default());
                self.db.with(|c| {
                    c.execute(
                        &format!(
                            "INSERT INTO library_items({ITEM_COLS}, mtime, probe) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
                             ON CONFLICT(path) DO UPDATE SET size=excluded.size, mtime=excluded.mtime, kind=excluded.kind, parsed_title=excluded.parsed_title,
                               year=excluded.year, season=excluded.season, episode=excluded.episode, title_id=excluded.title_id,
                               match_name=excluded.match_name, poster=excluded.poster, probe=excluded.probe"
                        ),
                        rusqlite::params![
                            key,
                            root.path,
                            size as i64,
                            kind,
                            parsed.title,
                            parsed.year,
                            parsed.season,
                            parsed.episode,
                            hit.as_ref().map(|h| h.id.clone()),
                            hit.as_ref().map(|h| h.name.clone()),
                            hit.as_ref().and_then(|h| h.poster.clone()),
                            now(),
                            mtime,
                            probe_json
                        ],
                    )
                })?;
                if scanned % 10 == 0 {
                    self.events.emit(Event::LibraryScan { running: true, scanned, matched, message: None });
                }
            }
            self.db.with(|c| c.execute("UPDATE library_roots SET last_scan=?2 WHERE path=?1", rusqlite::params![root.path, now()]))?;
        }
        // Forget files that disappeared.
        let gone: Vec<String> = known.keys().filter(|k| !seen.contains(*k)).cloned().collect();
        self.db.with(|c| {
            for g in &gone {
                c.execute("DELETE FROM library_items WHERE path=?1", [g])?;
            }
            Ok(())
        })?;
        Ok((scanned, matched))
    }

    /// Find the IMDb title for a parsed file name.
    async fn match_title(&self, p: &parse::Parsed) -> Option<MetaPreview> {
        if p.title.trim().len() < 2 {
            return None;
        }
        let kind = if p.is_episode() { MediaType::Series } else { MediaType::Movie };
        let mut results = self.metadata.cinemeta.search(kind, &p.title).await.ok().unwrap_or_default();
        if results.is_empty() && kind == MediaType::Series {
            results = self.metadata.tvmaze.search_shows(&p.title).await.ok().unwrap_or_default();
        }
        let best = best_match(p, results);
        if let Some(b) = &best {
            self.metadata.remember(std::slice::from_ref(b));
        }
        best
    }
}

pub fn best_match(p: &parse::Parsed, results: Vec<MetaPreview>) -> Option<MetaPreview> {
    results
        .into_iter()
        .take(10)
        .map(|m| {
            let mut s = fuzzy::score(&p.title, &m.name);
            let my = m.year.as_deref().and_then(|y| y.get(..4)).and_then(|y| y.parse::<i32>().ok());
            match (p.year, my) {
                (Some(a), Some(b)) if a == b => s += 0.1,
                (Some(a), Some(b)) if (a - b).abs() == 1 => s += 0.03,
                (Some(_), Some(_)) => s -= 0.15,
                _ => {}
            }
            (s, m)
        })
        .filter(|(s, _)| *s >= 0.88)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, m)| m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mp(id: &str, name: &str, year: &str) -> MetaPreview {
        MetaPreview {
            id: id.into(),
            kind: MediaType::Movie,
            name: name.into(),
            year: Some(year.into()),
            poster: None,
            background: None,
            logo: None,
            genres: vec![],
            rating: None,
            description: None,
            runtime: None,
        }
    }

    #[test]
    fn year_disambiguates_remakes() {
        let p = parse::Parsed { title: "Dune".into(), year: Some(1984), season: None, episode: None };
        let r = best_match(&p, vec![mp("tt1", "Dune", "2021"), mp("tt2", "Dune", "1984")]).unwrap();
        assert_eq!(r.id, "tt2");
        let p = parse::Parsed { title: "Completely Different".into(), year: None, season: None, episode: None };
        assert!(best_match(&p, vec![mp("tt1", "Dune", "2021")]).is_none());
    }
}
