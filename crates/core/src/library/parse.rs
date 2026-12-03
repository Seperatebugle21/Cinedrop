//! Filename parsing: "The.Matrix.1999.1080p.BluRay.x264.mkv" → title + year,
//! "Show.Name.S02E05.720p.mkv" → show + season/episode.

use std::path::Path;

use once_cell::sync::Lazy;
use regex::Regex;

#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub title: String,
    pub year: Option<i32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
}

impl Parsed {
    pub fn is_episode(&self) -> bool {
        self.season.is_some() && self.episode.is_some()
    }
}

pub const VIDEO_EXTS: &[&str] = &["mp4", "m4v", "mkv", "avi", "mov", "webm", "wmv", "mpg", "mpeg", "ts", "m2ts", "flv", "ogv", "3gp"];

pub fn is_video(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| VIDEO_EXTS.contains(&e.to_lowercase().as_str()))
}

static EP: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])s(\d{1,2})[ ._-]?e(\d{1,3})(?:[^0-9]|$)").unwrap());
static EP_X: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(?:^|[^0-9])(\d{1,2})x(\d{2,3})(?:[^0-9]|$)").unwrap());
static EP_WORDS: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)season[ ._-]?(\d{1,2})[ ._-]*episode[ ._-]?(\d{1,3})").unwrap());
static YEAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:^|[ ._(\[-])((?:19|20)\d{2})(?:[ ._)\]-]|$)").unwrap());
static JUNK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:^|[ ._\[(-])(2160p|1080p|1080i|720p|576p|480p|4k|uhd|hdr|hdr10|dv|bluray|blu-ray|bdrip|brrip|web-?dl|web-?rip|webrip|web|hdtv|dvdrip|dvd|x264|x265|h\.?264|h\.?265|hevc|avc|aac|ac3|dts|ddp?5\.1|proper|repack|extended|unrated|remastered|multi|subbed|dubbed)(?:[ ._\])-]|$)").unwrap()
});
static SEASON_DIR: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^(season|series|staffel|saison|s)[ ._-]?\d{1,2}$").unwrap());

fn clean(s: &str) -> String {
    let s = s.replace(['.', '_'], " ");
    let s = s.trim_matches(|c: char| c == '-' || c == ' ' || c == '(' || c == '[' || c.is_whitespace());
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_brackets(s: &str) -> String {
    static RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\[[^\]]*\]\s*").unwrap());
    RE.replace(s, "").to_string()
}

fn title_and_year(stem: &str) -> (String, Option<i32>) {
    let stem = strip_brackets(stem);
    // Title ends at the last plausible year before junk, or at the first junk token.
    let junk_at = JUNK.find(&stem).map(|m| m.start()).unwrap_or(stem.len());
    let mut year = None;
    let mut cut = junk_at;
    for c in YEAR.captures_iter(&stem[..junk_at.min(stem.len())]) {
        let m = c.get(1).unwrap();
        // A year at the very start is part of the title ("2001 A Space Odyssey").
        if m.start() == 0 {
            continue;
        }
        year = m.as_str().parse().ok();
        cut = m.start();
    }
    let title = clean(&stem[..cut]);
    (title, year)
}

pub fn parse_path(path: &Path) -> Parsed {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let ep = EP.captures(stem).or_else(|| EP_WORDS.captures(stem)).or_else(|| EP_X.captures(stem));
    if let Some(c) = ep {
        let whole = c.get(0).unwrap();
        let season = c[1].parse().ok();
        let episode = c[2].parse().ok();
        let (mut title, mut year) = title_and_year(&stem[..whole.start()]);
        if title.is_empty() {
            // "S01E01.mkv" inside "Show Name/Season 1/".
            let mut dirs = path.ancestors().skip(1).filter_map(|a| a.file_name().and_then(|n| n.to_str()));
            if let Some(d) = dirs.find(|d| !SEASON_DIR.is_match(d)) {
                let (t, y) = title_and_year(d);
                title = t;
                year = y;
            }
        }
        return Parsed { title, year, season, episode };
    }
    let (mut title, mut year) = title_and_year(stem);
    // Generic file names: use the folder ("Movie (1999)/movie.mkv").
    let generic = title.len() < 3 || ["movie", "video", "film", "feature"].contains(&title.to_lowercase().as_str());
    if generic {
        if let Some(d) = path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
            let (t, y) = title_and_year(d);
            if !t.is_empty() {
                title = t;
                year = year.or(y);
            }
        }
    }
    Parsed { title, year, season: None, episode: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Parsed {
        parse_path(Path::new(s))
    }

    #[test]
    fn movies() {
        assert_eq!(p("/m/The.Matrix.1999.1080p.BluRay.x264.mkv"), Parsed { title: "The Matrix".into(), year: Some(1999), season: None, episode: None });
        assert_eq!(p("/m/Blade Runner 2049 (2017) [2160p].mkv").title, "Blade Runner 2049");
        assert_eq!(p("/m/Blade Runner 2049 (2017) [2160p].mkv").year, Some(2017));
        assert_eq!(p("/m/2001.A.Space.Odyssey.1968.mkv"), Parsed { title: "2001 A Space Odyssey".into(), year: Some(1968), season: None, episode: None });
        assert_eq!(p("/m/Heat (1995)/movie.mkv").title, "Heat");
        assert_eq!(p("/m/Night_of_the_Living_Dead.avi"), Parsed { title: "Night of the Living Dead".into(), year: None, season: None, episode: None });
        assert_eq!(p("/m/[Group] Akira 1988 720p.mkv").title, "Akira");
    }

    #[test]
    fn episodes() {
        let e = p("/tv/Breaking.Bad.S02E05.720p.HDTV.mkv");
        assert_eq!((e.title.as_str(), e.season, e.episode), ("Breaking Bad", Some(2), Some(5)));
        let e = p("/tv/The Office (US)/Season 3/S03E01.mkv");
        assert_eq!((e.title.as_str(), e.season, e.episode), ("The Office (US)", Some(3), Some(1)));
        let e = p("/tv/Show/Doctor.Who.2005.1x03.avi");
        assert_eq!((e.title.as_str(), e.year, e.season, e.episode), ("Doctor Who", Some(2005), Some(1), Some(3)));
        let e = p("/tv/Lost - Season 1 Episode 4.mkv");
        assert_eq!((e.title.as_str(), e.season, e.episode), ("Lost", Some(1), Some(4)));
        assert!(is_video(Path::new("a.MKV")) && !is_video(Path::new("a.srt")));
    }
}
