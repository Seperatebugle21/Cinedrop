//! Automatic source selection. Priorities, in order of weight:
//! reliability, video quality, audio quality, subtitles, loading speed.

use super::{SourceKind, StreamSource};
use crate::settings::Settings;

#[derive(Debug, Clone, Copy, Default)]
pub struct ProviderStats {
    pub successes: i64,
    pub failures: i64,
    pub latency_ms: Option<f64>,
}

fn preferred_height(s: &Settings) -> Option<u32> {
    s.playback.preferred_quality.parse().ok()
}

pub fn score(src: &StreamSource, settings: &Settings, stats: ProviderStats, priority: i64) -> f64 {
    if !src.can_stream || src.kind == SourceKind::External {
        return -1000.0;
    }
    let mut score = 0.0;

    // 1. Reliability (0–40): observed success rate with a neutral prior, plus
    //    local files that cannot fail for network reasons.
    let ok = stats.successes as f64 + 2.0;
    let total = (stats.successes + stats.failures) as f64 + 3.0;
    score += 30.0 * (ok / total);
    // A copy on this computer always wins when the user prefers downloads;
    // otherwise it only gets the reliability bonus of not needing a network.
    if src.offline {
        score += if settings.sources.prefer_downloaded { 100.0 } else { 6.0 };
    }

    // 2. Video quality (0–30), honouring a preferred maximum.
    let h = src.height.unwrap_or(0);
    let q = match h {
        0 => 12.0,
        h if h >= 2000 => 30.0,
        h if h >= 1400 => 27.0,
        h if h >= 1000 => 24.0,
        h if h >= 700 => 18.0,
        h if h >= 470 => 10.0,
        _ => 6.0,
    };
    score += match preferred_height(settings) {
        Some(pref) if h > pref => 24.0f64.min(q) - 2.0,
        _ => q,
    };
    // Formats the player handles without conversion start faster.
    match src.format.as_deref() {
        Some("mp4") | Some("webm") | Some("hls") | Some("m4v") => score += 3.0,
        _ => {}
    }

    // 3. Audio (0–8).
    let pref_audio = settings.playback.preferred_audio_language.to_lowercase();
    if src.audio_languages.iter().any(|l| l.to_lowercase() == pref_audio) {
        score += 5.0;
    }
    if src.audio_channels.unwrap_or(2) >= 6 {
        score += 3.0;
    }

    // 4. Subtitles (0–5).
    let pref_sub = settings.subtitles.preferred_language.to_lowercase();
    if src.subtitles.iter().any(|s| s.lang.to_lowercase() == pref_sub) {
        score += 5.0;
    } else if src.subtitle_count > 0 {
        score += 2.0;
    }

    // 5. Speed (0–4).
    if let Some(ms) = stats.latency_ms {
        score += 4.0 * (1.0 - (ms / 8000.0).min(1.0));
    }

    // User priority as a tie-breaker (lower number = preferred).
    score - (priority as f64) * 0.01
}

pub fn sort(sources: &mut [StreamSource]) {
    sources.sort_by(|a, b| b.score.total_cmp(&a.score));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(height: Option<u32>, offline: bool, format: &str) -> StreamSource {
        StreamSource {
            key: "k".into(),
            provider_id: "p".into(),
            provider_name: "P".into(),
            name: "n".into(),
            description: None,
            kind: if offline { SourceKind::File } else { SourceKind::Http },
            url: "u".into(),
            headers: Default::default(),
            quality: None,
            height,
            video_codec: None,
            audio_codecs: vec![],
            audio_languages: vec![],
            audio_channels: None,
            subtitles: vec![],
            subtitle_count: 0,
            format: Some(format.into()),
            size: None,
            can_stream: true,
            can_download: false,
            score: 0.0,
            offline,
        }
    }

    #[test]
    fn prefers_reliable_then_quality() {
        let s = Settings::default();
        let good = ProviderStats { successes: 20, failures: 0, latency_ms: Some(500.0) };
        let bad = ProviderStats { successes: 1, failures: 20, latency_ms: Some(500.0) };
        let hd_unreliable = score(&src(Some(1080), false, "mp4"), &s, bad, 0);
        let sd_reliable = score(&src(Some(480), false, "mp4"), &s, good, 0);
        assert!(sd_reliable > hd_unreliable);
        let a = score(&src(Some(1080), false, "mp4"), &s, good, 0);
        let b = score(&src(Some(720), false, "mp4"), &s, good, 0);
        assert!(a > b);
    }

    #[test]
    fn offline_wins_and_preference_caps_quality() {
        let mut s = Settings::default();
        let st = ProviderStats::default();
        assert!(score(&src(Some(720), true, "mp4"), &s, st, 0) > score(&src(Some(1080), false, "mp4"), &s, st, 0));
        // Even a very reliable 4K stream loses to the copy on disk.
        let reliable = ProviderStats { successes: 200, failures: 0, latency_ms: Some(50.0) };
        assert!(score(&src(Some(480), true, "mkv"), &s, st, 0) > score(&src(Some(2160), false, "mp4"), &s, reliable, 0));
        s.playback.preferred_quality = "1080".into();
        assert!(score(&src(Some(1080), false, "mp4"), &s, st, 0) > score(&src(Some(2160), false, "mp4"), &s, st, 0));
        let mut ext = src(Some(2160), false, "mp4");
        ext.kind = SourceKind::External;
        assert!(score(&ext, &s, st, 0) < 0.0);
    }
}
