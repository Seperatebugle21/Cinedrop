//! ffprobe wrapper.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub index: u32,
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub pix_fmt: Option<String>,
    pub profile: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioInfo {
    /// Absolute stream index in the file.
    pub index: u32,
    pub codec: String,
    pub channels: u32,
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleInfo {
    pub index: u32,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub forced: bool,
    /// Text subtitles can be converted; image ones (PGS, VobSub) cannot.
    pub text: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProbeInfo {
    /// ffprobe format_name, e.g. "matroska,webm" or "mov,mp4,m4a,3gp,3g2,mj2".
    pub format: String,
    pub duration: Option<f64>,
    pub bit_rate: Option<u64>,
    pub video: Option<VideoInfo>,
    pub audio: Vec<AudioInfo>,
    pub subtitles: Vec<SubtitleInfo>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub start: f64,
    pub end: f64,
    pub title: Option<String>,
}

/// Intro / credits ranges found in chapter titles.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Markers {
    pub intro: Option<(f64, f64)>,
    pub credits: Option<f64>,
}

pub fn markers(info: &ProbeInfo) -> Markers {
    let mut m = Markers::default();
    let word = |t: &str, words: &[&str]| {
        let t = t.to_lowercase();
        t.split(|c: char| !c.is_alphanumeric()).any(|w| words.contains(&w))
    };
    for c in &info.chapters {
        let Some(t) = c.title.as_deref() else { continue };
        if m.intro.is_none() && word(t, &["intro", "opening", "op", "recap"]) && c.end > c.start && c.end - c.start < 300.0 {
            m.intro = Some((c.start, c.end));
        } else if m.credits.is_none() && word(t, &["credits", "ending", "ed", "outro", "endcredits"]) {
            m.credits = Some(c.start);
        }
    }
    m
}

pub fn codec_label(codec: &str) -> String {
    match codec.to_lowercase().as_str() {
        "h264" | "avc" | "avc1" => "H.264".into(),
        "hevc" | "h265" | "hvc1" | "hev1" => "HEVC".into(),
        "av1" => "AV1".into(),
        "vp9" => "VP9".into(),
        "vp8" => "VP8".into(),
        "mpeg4" | "xvid" | "divx" => "MPEG-4".into(),
        "mpeg2video" => "MPEG-2".into(),
        "aac" => "AAC".into(),
        "ac3" => "AC-3".into(),
        "eac3" => "E-AC-3".into(),
        "dts" | "dca" => "DTS".into(),
        "truehd" => "TrueHD".into(),
        "opus" => "Opus".into(),
        "mp3" => "MP3".into(),
        "flac" => "FLAC".into(),
        "vorbis" => "Vorbis".into(),
        "theora" => "Theora".into(),
        other => other.to_uppercase(),
    }
}

fn tag(s: &Value, key: &str) -> Option<String> {
    s["tags"][key].as_str().or_else(|| s["tags"][key.to_uppercase()].as_str()).map(str::to_string).filter(|x| !x.is_empty())
}

pub fn parse(json: &Value) -> ProbeInfo {
    let mut info = ProbeInfo {
        format: json["format"]["format_name"].as_str().unwrap_or_default().to_string(),
        duration: json["format"]["duration"].as_str().and_then(|d| d.parse().ok()),
        bit_rate: json["format"]["bit_rate"].as_str().and_then(|d| d.parse().ok()),
        ..Default::default()
    };
    for s in json["streams"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let index = s["index"].as_u64().unwrap_or(0) as u32;
        let codec = s["codec_name"].as_str().unwrap_or("unknown").to_string();
        let default = s["disposition"]["default"].as_i64() == Some(1);
        match s["codec_type"].as_str() {
            Some("video") if s["disposition"]["attached_pic"].as_i64() != Some(1) && info.video.is_none() => {
                info.video = Some(VideoInfo {
                    index,
                    codec,
                    width: s["width"].as_u64().unwrap_or(0) as u32,
                    height: s["height"].as_u64().unwrap_or(0) as u32,
                    pix_fmt: s["pix_fmt"].as_str().map(str::to_string),
                    profile: s["profile"].as_str().map(str::to_string),
                })
            }
            Some("audio") => info.audio.push(AudioInfo {
                index,
                codec,
                channels: s["channels"].as_u64().unwrap_or(2) as u32,
                language: tag(s, "language").filter(|l| l != "und"),
                title: tag(s, "title"),
                default,
            }),
            Some("subtitle") => {
                let text = matches!(codec.as_str(), "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text");
                info.subtitles.push(SubtitleInfo {
                    index,
                    codec,
                    language: tag(s, "language").filter(|l| l != "und"),
                    title: tag(s, "title"),
                    forced: s["disposition"]["forced"].as_i64() == Some(1),
                    text,
                })
            }
            _ => {}
        }
    }
    for c in json["chapters"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let num = |k: &str| c[k].as_str().and_then(|v| v.parse::<f64>().ok());
        if let (Some(start), Some(end)) = (num("start_time"), num("end_time")) {
            info.chapters.push(Chapter { start, end, title: tag(c, "title") });
        }
    }
    // Default audio first, so index 0 of `audio` is what a browser would play.
    if let Some(pos) = info.audio.iter().position(|a| a.default) {
        let a = info.audio.remove(pos);
        info.audio.insert(0, a);
    }
    info
}

/// Input arguments for a source: headers for HTTP, reconnect options.
pub fn input_args(input: &str, headers: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    let mut args = Vec::new();
    if input.starts_with("http://") || input.starts_with("https://") {
        if !headers.is_empty() {
            let h: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
            args.push("-headers".into());
            args.push(h);
        }
        args.extend(["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "5"].map(String::from));
    }
    args
}

pub async fn probe(ffprobe: &Path, input: &str, headers: &std::collections::BTreeMap<String, String>) -> CoreResult<ProbeInfo> {
    let mut cmd = tokio::process::Command::new(ffprobe);
    cmd.args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", "-show_chapters"]);
    if !headers.is_empty() && (input.starts_with("http://") || input.starts_with("https://")) {
        let h: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
        cmd.arg("-headers").arg(h);
    }
    cmd.arg("-i").arg(input).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let out = tokio::time::timeout(Duration::from_secs(30), cmd.output())
        .await
        .map_err(|_| CoreError::Network("Reading the video's details took too long".into()))?
        .map_err(|e| CoreError::Internal(format!("could not run ffprobe: {e}")))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = err.lines().last().unwrap_or("unknown error").to_string();
        return Err(if msg.contains("403") || msg.contains("404") || msg.contains("Connection") || msg.contains("resolve") {
            CoreError::Network(format!("The source could not be opened ({msg})"))
        } else {
            CoreError::Unsupported(format!("This file could not be read ({msg})"))
        });
    }
    let json: Value = serde_json::from_slice(&out.stdout)?;
    Ok(parse(&json))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffprobe_json() {
        let j = serde_json::json!({
            "format": {"format_name": "matroska,webm", "duration": "5400.5"},
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "hevc", "width": 3840, "height": 2160, "pix_fmt": "yuv420p10le"},
                {"index": 1, "codec_type": "audio", "codec_name": "ac3", "channels": 6, "tags": {"language": "fre"}},
                {"index": 2, "codec_type": "audio", "codec_name": "aac", "channels": 2, "tags": {"language": "eng"}, "disposition": {"default": 1}},
                {"index": 3, "codec_type": "subtitle", "codec_name": "subrip", "tags": {"language": "eng"}},
                {"index": 4, "codec_type": "subtitle", "codec_name": "hdmv_pgs_subtitle"}
            ]
        });
        let p = parse(&j);
        assert_eq!(p.duration, Some(5400.5));
        assert_eq!(p.video.as_ref().unwrap().height, 2160);
        assert_eq!(p.audio[0].index, 2, "default audio first");
        assert!(p.subtitles[0].text && !p.subtitles[1].text);
        assert_eq!(codec_label("hevc"), "HEVC");
    }

    #[test]
    fn finds_intro_and_credits_chapters() {
        let j = serde_json::json!({
            "format": {"format_name": "matroska"},
            "streams": [],
            "chapters": [
                {"start_time": "0.000", "end_time": "62.5", "tags": {"title": "Opening"}},
                {"start_time": "62.5", "end_time": "1300.0", "tags": {"title": "Part A"}},
                {"start_time": "1300.0", "end_time": "1400.0", "tags": {"title": "End Credits"}}
            ]
        });
        let m = markers(&parse(&j));
        assert_eq!(m.intro, Some((0.0, 62.5)));
        assert_eq!(m.credits, Some(1300.0));
        let none = markers(&ProbeInfo::default());
        assert_eq!(none, Markers::default());
    }
}
