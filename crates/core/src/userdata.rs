//! Watchlist, favourites, collections, playback progress and history.

use serde::{Deserialize, Serialize};

use crate::db::{now, Db};
use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub video_id: String,
    pub title_id: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub position: f64,
    pub duration: f64,
    pub completed: bool,
    pub source_key: Option<String>,
    pub updated_at: i64,
}

impl Progress {
    pub fn fraction(&self) -> f64 {
        if self.duration > 0.0 {
            (self.position / self.duration).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub created_at: i64,
    pub title_ids: Vec<String>,
}

/// Treat as watched past this fraction or with fewer than this many seconds left.
const COMPLETE_FRACTION: f64 = 0.92;
const COMPLETE_REMAINING: f64 = 120.0;

pub fn is_complete(position: f64, duration: f64) -> bool {
    duration > 0.0 && (position / duration >= COMPLETE_FRACTION || duration - position <= COMPLETE_REMAINING.min(duration * 0.15))
}

fn read_progress(r: &rusqlite::Row) -> rusqlite::Result<Progress> {
    Ok(Progress {
        video_id: r.get(0)?,
        title_id: r.get(1)?,
        season: r.get(2)?,
        episode: r.get(3)?,
        position: r.get(4)?,
        duration: r.get(5)?,
        completed: r.get::<_, i64>(6)? != 0,
        source_key: r.get(7)?,
        updated_at: r.get(8)?,
    })
}
const PROGRESS_COLS: &str = "video_id,title_id,season,episode,position,duration,completed,source_key,updated_at";

#[derive(Clone)]
pub struct UserData {
    db: Db,
}

impl UserData {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    // ---- simple lists ---------------------------------------------------

    fn list_table(table: &str) -> CoreResult<&'static str> {
        match table {
            "watchlist" => Ok("watchlist"),
            "favorites" => Ok("favorites"),
            _ => Err(CoreError::BadRequest("unknown list".into())),
        }
    }

    pub fn list_ids(&self, table: &str) -> CoreResult<Vec<String>> {
        let t = Self::list_table(table)?;
        self.db.with(|c| {
            let mut st = c.prepare(&format!("SELECT title_id FROM {t} ORDER BY added_at DESC"))?;
            let rows = st.query_map([], |r| r.get(0))?;
            rows.collect()
        })
    }

    pub fn set_in_list(&self, table: &str, title_id: &str, present: bool) -> CoreResult<()> {
        let t = Self::list_table(table)?;
        self.db.with(|c| {
            if present {
                c.execute(&format!("INSERT OR IGNORE INTO {t}(title_id, added_at) VALUES(?1, ?2)"), rusqlite::params![title_id, now()])
            } else {
                c.execute(&format!("DELETE FROM {t} WHERE title_id=?1"), [title_id])
            }
        })?;
        Ok(())
    }

    pub fn in_list(&self, table: &str, title_id: &str) -> CoreResult<bool> {
        let t = Self::list_table(table)?;
        self.db.with(|c| c.query_row(&format!("SELECT COUNT(*) FROM {t} WHERE title_id=?1"), [title_id], |r| r.get::<_, i64>(0)))
            .map(|n| n > 0)
    }

    // ---- collections ----------------------------------------------------

    pub fn collections(&self) -> CoreResult<Vec<Collection>> {
        self.db.with(|c| {
            let mut st = c.prepare("SELECT id,name,description,created_at FROM collections ORDER BY created_at DESC")?;
            let mut cols: Vec<Collection> = st
                .query_map([], |r| {
                    Ok(Collection { id: r.get(0)?, name: r.get(1)?, description: r.get(2)?, created_at: r.get(3)?, title_ids: vec![] })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut items = c.prepare("SELECT title_id FROM collection_items WHERE collection_id=?1 ORDER BY added_at DESC")?;
            for col in &mut cols {
                col.title_ids = items.query_map([col.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            }
            Ok(cols)
        })
    }

    pub fn create_collection(&self, name: &str, description: Option<&str>) -> CoreResult<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::BadRequest("Give the collection a name".into()));
        }
        self.db.with(|c| {
            c.execute("INSERT INTO collections(name,description,created_at) VALUES(?1,?2,?3)", rusqlite::params![name, description, now()])?;
            Ok(c.last_insert_rowid())
        })
    }

    pub fn rename_collection(&self, id: i64, name: &str, description: Option<&str>) -> CoreResult<()> {
        let n = self.db.with(|c| {
            c.execute("UPDATE collections SET name=?2, description=?3 WHERE id=?1", rusqlite::params![id, name.trim(), description])
        })?;
        if n == 0 {
            return Err(CoreError::NotFound("No such collection".into()));
        }
        Ok(())
    }

    pub fn delete_collection(&self, id: i64) -> CoreResult<()> {
        self.db.with(|c| c.execute("DELETE FROM collections WHERE id=?1", [id]))?;
        Ok(())
    }

    pub fn set_in_collection(&self, id: i64, title_id: &str, present: bool) -> CoreResult<()> {
        self.db.with(|c| {
            if present {
                c.execute(
                    "INSERT OR IGNORE INTO collection_items(collection_id,title_id,added_at) VALUES(?1,?2,?3)",
                    rusqlite::params![id, title_id, now()],
                )
            } else {
                c.execute("DELETE FROM collection_items WHERE collection_id=?1 AND title_id=?2", rusqlite::params![id, title_id])
            }
        })
        .map_err(|e| match e {
            CoreError::Internal(m) if m.contains("FOREIGN KEY") => CoreError::NotFound("No such collection".into()),
            e => e,
        })?;
        Ok(())
    }

    // ---- progress -------------------------------------------------------

    pub fn save_progress(&self, mut p: Progress, record_history: bool) -> CoreResult<Progress> {
        p.completed = p.completed || is_complete(p.position, p.duration);
        p.updated_at = now();
        self.db.with(|c| {
            c.execute(
                &format!(
                    "INSERT INTO progress({PROGRESS_COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
                     ON CONFLICT(video_id) DO UPDATE SET position=excluded.position, duration=excluded.duration,
                       completed=MAX(completed, excluded.completed), source_key=COALESCE(excluded.source_key, source_key),
                       updated_at=excluded.updated_at"
                ),
                rusqlite::params![p.video_id, p.title_id, p.season, p.episode, p.position, p.duration, p.completed as i64, p.source_key, p.updated_at],
            )?;
            if record_history {
                // One history entry per video per hour.
                let recent: i64 = c.query_row(
                    "SELECT COUNT(*) FROM play_history WHERE video_id=?1 AND played_at > ?2",
                    rusqlite::params![p.video_id, p.updated_at - 3600],
                    |r| r.get(0),
                )?;
                if recent == 0 {
                    c.execute(
                        "INSERT INTO play_history(video_id,title_id,played_at) VALUES(?1,?2,?3)",
                        rusqlite::params![p.video_id, p.title_id, p.updated_at],
                    )?;
                }
            }
            Ok(())
        })?;
        Ok(p)
    }

    pub fn progress(&self, video_id: &str) -> CoreResult<Option<Progress>> {
        match self.db.with(|c| c.query_row(&format!("SELECT {PROGRESS_COLS} FROM progress WHERE video_id=?1"), [video_id], read_progress)) {
            Ok(p) => Ok(Some(p)),
            Err(CoreError::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn title_progress(&self, title_id: &str) -> CoreResult<Vec<Progress>> {
        self.db.with(|c| {
            let mut st = c.prepare(&format!("SELECT {PROGRESS_COLS} FROM progress WHERE title_id=?1 ORDER BY updated_at DESC"))?;
            let rows = st.query_map([title_id], read_progress)?;
            rows.collect()
        })
    }

    /// Mark a video watched or unwatched explicitly.
    pub fn set_watched(&self, video_id: &str, title_id: &str, season: Option<u32>, episode: Option<u32>, watched: bool) -> CoreResult<()> {
        self.db.with(|c| {
            if watched {
                c.execute(
                    &format!(
                        "INSERT INTO progress({PROGRESS_COLS}) VALUES(?1,?2,?3,?4,0,0,1,NULL,?5)
                         ON CONFLICT(video_id) DO UPDATE SET completed=1, updated_at=excluded.updated_at"
                    ),
                    rusqlite::params![video_id, title_id, season, episode, now()],
                )
            } else {
                c.execute("DELETE FROM progress WHERE video_id=?1", [video_id])
            }
        })?;
        Ok(())
    }

    /// In-progress items, newest first, one per title. For series the most
    /// recent episode wins; a finished episode points to the next one (the UI
    /// resolves "next" from the episode list).
    pub fn continue_watching(&self, limit: usize) -> CoreResult<Vec<Progress>> {
        let all: Vec<Progress> = self.db.with(|c| {
            let mut st = c.prepare(&format!("SELECT {PROGRESS_COLS} FROM progress ORDER BY updated_at DESC LIMIT 500"))?;
            let rows = st.query_map([], read_progress)?;
            rows.collect()
        })?;
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for p in all {
            if !seen.insert(p.title_id.clone()) {
                continue;
            }
            let is_episode = p.season.is_some();
            // Movies that are finished drop out; finished episodes stay (next episode).
            if p.completed && !is_episode {
                continue;
            }
            if !p.completed && p.position < 30.0 && p.duration > 0.0 {
                continue;
            }
            out.push(p);
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    pub fn watched_title_ids(&self) -> CoreResult<Vec<String>> {
        self.db.with(|c| {
            let mut st = c.prepare("SELECT DISTINCT title_id FROM progress WHERE completed=1 ORDER BY updated_at DESC")?;
            let rows = st.query_map([], |r| r.get(0))?;
            rows.collect()
        })
    }

    pub fn recently_played(&self, limit: usize) -> CoreResult<Vec<String>> {
        self.db.with(|c| {
            let mut st = c.prepare("SELECT title_id, MAX(played_at) m FROM play_history GROUP BY title_id ORDER BY m DESC LIMIT ?1")?;
            let rows = st.query_map([limit as i64], |r| r.get(0))?;
            rows.collect()
        })
    }

    pub fn clear_history(&self) -> CoreResult<()> {
        self.db.with(|c| c.execute_batch("DELETE FROM play_history; DELETE FROM progress;"))?;
        Ok(())
    }

    // ---- search history -------------------------------------------------

    pub fn add_search(&self, q: &str) -> CoreResult<()> {
        let q = q.trim();
        if q.len() < 2 {
            return Ok(());
        }
        self.db.with(|c| {
            c.execute(
                "INSERT INTO search_history(query,searched_at) VALUES(?1,?2) ON CONFLICT(query) DO UPDATE SET searched_at=excluded.searched_at",
                rusqlite::params![q, now()],
            )?;
            c.execute("DELETE FROM search_history WHERE query NOT IN (SELECT query FROM search_history ORDER BY searched_at DESC LIMIT 30)", [])
        })?;
        Ok(())
    }

    pub fn searches(&self) -> CoreResult<Vec<String>> {
        self.db.with(|c| {
            let mut st = c.prepare("SELECT query FROM search_history ORDER BY searched_at DESC LIMIT 12")?;
            let rows = st.query_map([], |r| r.get(0))?;
            rows.collect()
        })
    }

    pub fn clear_searches(&self) -> CoreResult<()> {
        self.db.with(|c| c.execute("DELETE FROM search_history", []))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prog(video: &str, title: &str, pos: f64, dur: f64, s: Option<u32>) -> Progress {
        Progress {
            video_id: video.into(),
            title_id: title.into(),
            season: s,
            episode: s.map(|_| 1),
            position: pos,
            duration: dur,
            completed: false,
            source_key: None,
            updated_at: 0,
        }
    }

    #[test]
    fn progress_completion_and_continue_watching() {
        let u = UserData::new(Db::open_in_memory().unwrap());
        let p = u.save_progress(prog("tt1", "tt1", 600.0, 6000.0, None), true).unwrap();
        assert!(!p.completed);
        u.save_progress(prog("tt2", "tt2", 5900.0, 6000.0, None), true).unwrap();
        u.save_progress(prog("tt3:1:1", "tt3", 2600.0, 2640.0, Some(1)), true).unwrap();
        let cw = u.continue_watching(10).unwrap();
        let ids: Vec<_> = cw.iter().map(|p| p.title_id.as_str()).collect();
        assert!(ids.contains(&"tt1"));
        assert!(!ids.contains(&"tt2"), "finished movie leaves continue watching");
        assert!(ids.contains(&"tt3"), "finished episode stays for next episode");
        // Completion never regresses when re-watching from the start.
        u.save_progress(prog("tt2", "tt2", 10.0, 6000.0, None), true).unwrap();
        assert!(u.progress("tt2").unwrap().unwrap().completed);
        assert_eq!(u.recently_played(10).unwrap().len(), 3);
    }

    #[test]
    fn lists_and_collections() {
        let u = UserData::new(Db::open_in_memory().unwrap());
        u.set_in_list("watchlist", "tt1", true).unwrap();
        u.set_in_list("watchlist", "tt1", true).unwrap();
        assert_eq!(u.list_ids("watchlist").unwrap(), vec!["tt1"]);
        assert!(u.set_in_list("bogus", "tt1", true).is_err());
        let id = u.create_collection("Noir", None).unwrap();
        u.set_in_collection(id, "tt9", true).unwrap();
        assert_eq!(u.collections().unwrap()[0].title_ids, vec!["tt9"]);
        assert!(u.set_in_collection(999, "tt9", true).is_err());
        u.delete_collection(id).unwrap();
        assert!(u.collections().unwrap().is_empty());
    }
}
