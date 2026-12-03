//! Spelling-tolerant matching over titles the app has already seen.

use crate::db::Db;
use crate::model::MetaPreview;

/// Lowercase, strip punctuation and leading articles.
pub fn normalize(s: &str) -> String {
    let lower: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect();
    let words: Vec<&str> = lower.split_whitespace().collect();
    let words = match words.first() {
        Some(&"the") | Some(&"a") | Some(&"an") if words.len() > 1 => &words[1..],
        _ => &words[..],
    };
    words.join(" ")
}

/// Similarity in 0..=1 between a query and a title: the better of whole-string
/// Jaro–Winkler and prefix matching (for autocomplete).
pub fn score(query: &str, title: &str) -> f64 {
    let q = normalize(query);
    let t = normalize(title);
    if q.is_empty() || t.is_empty() {
        return 0.0;
    }
    if t == q {
        return 1.0;
    }
    if t.starts_with(&q) {
        return 0.97;
    }
    let whole = strsim::jaro_winkler(&q, &t);
    // Compare the query against the title's leading words of equal length so
    // "dark knigt" still matches "the dark knight rises".
    let qn = q.split(' ').count();
    let head: Vec<&str> = t.split(' ').take(qn).collect();
    let partial = strsim::jaro_winkler(&q, &head.join(" ")) * 0.97;
    whole.max(partial)
}

fn candidates(db: &Db, query: &str) -> Vec<(MetaPreview, i64)> {
    let q = normalize(query);
    let first = q.chars().next().map(|c| c.to_string()).unwrap_or_default();
    db.with(|c| {
        // Narrow by first letter (typos rarely hit it) or substring, then rank in Rust.
        let mut st = c.prepare_cached(
            "SELECT id,type,name,year,poster,background,genres,rating, updated_at FROM titles
             WHERE lower(name) LIKE ?1 OR lower(name) LIKE ?2 OR lower(name) LIKE ?3
             ORDER BY updated_at DESC LIMIT 4000",
        )?;
        let rows = st.query_map(
            [format!("{first}%"), format!("the {first}%"), format!("%{q}%")],
            |r| Ok((super::row_to_preview(r)?, r.get::<_, i64>(8)?)),
        )?;
        rows.collect()
    })
    .unwrap_or_default()
}

pub fn local_matches(db: &Db, query: &str, limit: usize) -> Vec<MetaPreview> {
    let mut scored: Vec<(f64, MetaPreview)> = candidates(db, query)
        .into_iter()
        .map(|(m, _)| (score(query, &m.name), m))
        .filter(|(s, _)| *s >= 0.86)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(limit).map(|(_, m)| m).collect()
}

/// Best-guess correction for a misspelt query.
pub fn suggest(db: &Db, query: &str) -> Option<String> {
    candidates(db, query)
        .into_iter()
        .map(|(m, _)| (score(query, &m.name), m.name))
        .filter(|(s, _)| *s >= 0.88)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, n)| n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerates_typos_and_articles() {
        assert!(score("intersteller", "Interstellar") > 0.9);
        assert!(score("dark knigt", "The Dark Knight") > 0.9);
        assert!(score("godfather", "The Godfather") >= 0.97);
        assert!(score("batman", "Interstellar") < 0.7);
    }

    #[test]
    fn suggests_from_known_titles() {
        let db = Db::open_in_memory().unwrap();
        db.with(|c| {
            c.execute("INSERT INTO titles(id,type,name,updated_at) VALUES('tt0816692','movie','Interstellar',1)", [])?;
            c.execute("INSERT INTO titles(id,type,name,updated_at) VALUES('tt0468569','movie','The Dark Knight',1)", [])
        })
        .unwrap();
        assert_eq!(suggest(&db, "intrestellar").as_deref(), Some("Interstellar"));
        assert_eq!(local_matches(&db, "dark kni", 5)[0].id, "tt0468569");
        assert!(suggest(&db, "zzzz").is_none());
    }
}
