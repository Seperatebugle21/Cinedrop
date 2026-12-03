//! Subtitle parsing: SRT, WebVTT, ASS/SSA → cues the player renders.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Decode subtitle bytes: UTF-8 (with or without BOM), UTF-16 with BOM, or
/// Windows-1252 as the common legacy fallback.
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if bytes.len() >= 2 && (bytes[..2] == [0xFF, 0xFE] || bytes[..2] == [0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—',
        '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&b) {
        HIGH[(b - 0x80) as usize]
    } else {
        b as char
    }
}

/// "01:02:03,456", "02:03.456", "1:02:03.45" → seconds.
fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [h, m, s] => (h.parse::<f64>().ok()?, m.parse::<f64>().ok()?, s.parse::<f64>().ok()?),
        [m, s] => (0.0, m.parse::<f64>().ok()?, s.parse::<f64>().ok()?),
        _ => return None,
    };
    Some(h * 3600.0 + m * 60.0 + sec)
}

fn strip_tags(s: &str) -> String {
    static RE: once_cell::sync::Lazy<regex::Regex> =
        once_cell::sync::Lazy::new(|| regex::Regex::new(r"</?(?:[a-zA-Z][^>]*)>|\{\\[^}]*\}").unwrap());
    RE.replace_all(s, "").to_string()
}

/// SRT and WebVTT share a structure: blocks separated by blank lines with a
/// "start --> end" timing line.
pub fn parse_srt_vtt(text: &str) -> Vec<Cue> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(pos) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let mut it = lines[pos].split("-->");
        let start = it.next().and_then(parse_time);
        // VTT settings may follow the end time.
        let end = it.next().and_then(|e| e.split_whitespace().next()).and_then(parse_time);
        let (Some(start), Some(end)) = (start, end) else { continue };
        let body = lines[pos + 1..].join("\n");
        let body = strip_tags(&body).trim().to_string();
        if !body.is_empty() && end > start {
            cues.push(Cue { start, end, text: body });
        }
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}

pub fn parse_ass(text: &str) -> Vec<Cue> {
    let mut format: Vec<String> = Vec::new();
    let mut in_events = false;
    let mut cues = Vec::new();
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.starts_with('[') {
            in_events = line.eq_ignore_ascii_case("[events]");
            continue;
        }
        if !in_events {
            continue;
        }
        if let Some(f) = line.strip_prefix("Format:") {
            format = f.split(',').map(|s| s.trim().to_lowercase()).collect();
            continue;
        }
        let Some(rest) = line.strip_prefix("Dialogue:") else { continue };
        if format.is_empty() {
            format = ["layer", "start", "end", "style", "name", "marginl", "marginr", "marginv", "effect", "text"].map(String::from).to_vec();
        }
        let fields: Vec<&str> = rest.splitn(format.len(), ',').collect();
        let get = |name: &str| format.iter().position(|f| f == name).and_then(|i| fields.get(i)).map(|s| s.trim());
        let (Some(start), Some(end), Some(body)) = (get("start").and_then(parse_time), get("end").and_then(parse_time), get("text")) else {
            continue;
        };
        let body = strip_tags(&body.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " "));
        let body = body.trim();
        if !body.is_empty() && end > start {
            cues.push(Cue { start, end, text: body.to_string() });
        }
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Merge cues with identical timing (ASS often splits lines by style).
    let mut merged: Vec<Cue> = Vec::with_capacity(cues.len());
    for c in cues {
        match merged.last_mut() {
            Some(last) if (last.start - c.start).abs() < 0.01 && (last.end - c.end).abs() < 0.01 && last.text != c.text => {
                last.text = format!("{}\n{}", last.text, c.text)
            }
            Some(last) if last.start == c.start && last.end == c.end && last.text == c.text => {}
            _ => merged.push(c),
        }
    }
    merged
}

/// Parse by format hint, falling back to sniffing the content.
pub fn parse(text: &str, format_hint: Option<&str>) -> Vec<Cue> {
    let hint = format_hint.unwrap_or_default().to_lowercase();
    if hint == "ass" || hint == "ssa" || text.contains("[Script Info]") || text.contains("[Events]") {
        parse_ass(text)
    } else {
        parse_srt_vtt(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt() {
        let s = "1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>Hello</i>\r\nworld\r\n\r\n2\r\n00:01:00,000 --> 00:01:01,000\r\nBye\r\n";
        let c = parse(s, Some("srt"));
        assert_eq!(c.len(), 2);
        assert_eq!(c[0], Cue { start: 1.0, end: 2.5, text: "Hello\nworld".into() });
        assert_eq!(c[1].start, 60.0);
    }

    #[test]
    fn vtt_with_settings_and_short_times() {
        let s = "WEBVTT\n\nNOTE x\n\n00:05.000 --> 00:06.000 align:start\n<v Bob>Hi</v>\n";
        let c = parse(s, None);
        assert_eq!(c, vec![Cue { start: 5.0, end: 6.0, text: "Hi".into() }]);
    }

    #[test]
    fn ass() {
        let s = "[Script Info]\nTitle: x\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:03.50,Default,,0,0,0,,{\\i1}Hello{\\i0}\\Nthere, friend\n";
        let c = parse(s, None);
        assert_eq!(c, vec![Cue { start: 1.0, end: 3.5, text: "Hello\nthere, friend".into() }]);
    }

    #[test]
    fn decodes_legacy_encodings() {
        assert_eq!(decode(&[0xEF, 0xBB, 0xBF, b'h', b'i']), "hi");
        assert_eq!(decode(&[b'c', b'a', b'f', 0xE9]), "café");
        assert_eq!(decode(&[0x93, b'x', 0x94]), "“x”");
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
    }
}
