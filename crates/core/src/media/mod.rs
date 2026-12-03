//! Media engine: FFmpeg discovery, hardware encoders, playback sessions and
//! the direct-play / remux / transcode decision.

pub mod probe;
pub mod subtitles;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::settings::SettingsStore;
use crate::sources::{SourceKind, StreamRequest, StreamSource};
use probe::ProbeInfo;

/// What the WebView can decode, reported by the UI.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ClientCaps {
    pub hevc: bool,
    pub av1: bool,
    pub vp9: bool,
    pub ac3: bool,
    pub eac3: bool,
    pub flac: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum PlayMode {
    /// The player loads the source itself (local file served with Range, or remote URL).
    Direct,
    /// HLS via hls.js.
    Hls,
    /// FFmpeg copies the video and converts audio/container.
    #[serde(rename_all = "camelCase")]
    Remux { transcode_audio: bool },
    /// FFmpeg re-encodes the video.
    #[serde(rename_all = "camelCase")]
    Transcode { reason: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTrack {
    pub id: String,
    pub label: String,
    pub language: Option<String>,
    pub codec: Option<String>,
    pub channels: Option<u32>,
    pub default: bool,
    /// Subtitle source: embedded | external | addon
    pub origin: String,
    pub supported: bool,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub source: StreamSource,
    pub request: Option<StreamRequest>,
    pub probe: Option<ProbeInfo>,
    pub caps: ClientCaps,
    pub created: Instant,
    pub last_used: Arc<RwLock<Instant>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tools {
    pub ffmpeg: Option<String>,
    pub ffprobe: Option<String>,
    pub ffmpeg_version: Option<String>,
    /// Encoder used for transcoding, e.g. h264_nvenc or libx264.
    pub video_encoder: Option<String>,
    pub hardware_encoders: Vec<String>,
    pub external_players: Vec<String>,
}

#[derive(Clone)]
pub struct MediaService {
    pub tools: Arc<RwLock<Tools>>,
    settings: SettingsStore,
    sessions: Arc<RwLock<HashMap<String, Session>>>,
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Find a program in a directory or on PATH.
pub fn find_program(name: &str, dir: Option<&Path>) -> Option<PathBuf> {
    let file = exe(name);
    if let Some(d) = dir {
        let p = d.join(&file);
        if p.is_file() {
            return Some(p);
        }
    }
    std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|p| p.join(&file)).find(|p| p.is_file()))
}

fn common_player_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for name in ["mpv", "vlc"] {
        if let Some(p) = find_program(name, None) {
            v.push(p);
        }
    }
    if cfg!(windows) {
        for p in [
            r"C:\Program Files\VideoLAN\VLC\vlc.exe",
            r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe",
            r"C:\Program Files\mpv\mpv.exe",
        ] {
            let p = PathBuf::from(p);
            if p.is_file() {
                v.push(p);
            }
        }
    }
    if cfg!(target_os = "macos") {
        for p in ["/Applications/VLC.app/Contents/MacOS/VLC", "/Applications/mpv.app/Contents/MacOS/mpv"] {
            let p = PathBuf::from(p);
            if p.is_file() {
                v.push(p);
            }
        }
    }
    v
}

fn quiet(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let _ = cmd;
}

impl MediaService {
    pub async fn new(ffmpeg_dir: Option<PathBuf>, settings: SettingsStore) -> Self {
        let svc = Self {
            tools: Arc::new(RwLock::new(Tools {
                ffmpeg: None,
                ffprobe: None,
                ffmpeg_version: None,
                video_encoder: None,
                hardware_encoders: vec![],
                external_players: vec![],
            })),
            settings,
            sessions: Arc::new(RwLock::new(HashMap::new())),
        };
        svc.detect(ffmpeg_dir.as_deref()).await;
        svc
    }

    /// Locate FFmpeg and pick the best working H.264 encoder.
    pub async fn detect(&self, dir: Option<&Path>) {
        let ffmpeg = find_program("ffmpeg", dir);
        let ffprobe = find_program("ffprobe", dir);
        let mut version = None;
        let mut hw = Vec::new();
        let mut encoder = None;
        if let Some(f) = &ffmpeg {
            let mut cmd = tokio::process::Command::new(f);
            cmd.arg("-version").stdout(Stdio::piped()).stderr(Stdio::null());
            quiet(&mut cmd);
            if let Ok(out) = cmd.output().await {
                version = String::from_utf8_lossy(&out.stdout).lines().next().map(|l| l.replace("ffmpeg version ", "").split(' ').next().unwrap_or("").to_string());
            }
            let mut cmd = tokio::process::Command::new(f);
            cmd.args(["-hide_banner", "-encoders"]).stdout(Stdio::piped()).stderr(Stdio::null());
            quiet(&mut cmd);
            let list = cmd.output().await.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            for cand in ["h264_nvenc", "h264_qsv", "h264_amf", "h264_videotoolbox"] {
                if list.contains(cand) && encoder_works(f, cand).await {
                    hw.push(cand.to_string());
                }
            }
            encoder = hw.first().cloned().or_else(|| list.contains("libx264").then(|| "libx264".to_string())).or_else(|| {
                list.contains(" h264 ").then(|| "h264".to_string())
            });
        }
        let players = common_player_paths().into_iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let mut t = self.tools.write();
        *t = Tools {
            ffmpeg: ffmpeg.map(|p| p.to_string_lossy().into_owned()),
            ffprobe: ffprobe.map(|p| p.to_string_lossy().into_owned()),
            ffmpeg_version: version,
            video_encoder: encoder,
            hardware_encoders: hw,
            external_players: players,
        };
        tracing::info!("media tools: ffmpeg={:?} encoder={:?} hw={:?}", t.ffmpeg, t.video_encoder, t.hardware_encoders);
    }

    fn ffmpeg(&self) -> Option<PathBuf> {
        self.tools.read().ffmpeg.clone().map(PathBuf::from)
    }
    fn ffprobe(&self) -> Option<PathBuf> {
        self.tools.read().ffprobe.clone().map(PathBuf::from)
    }

    pub async fn probe_input(&self, input: &str, headers: &std::collections::BTreeMap<String, String>) -> CoreResult<ProbeInfo> {
        let ffprobe = self.ffprobe().ok_or_else(|| CoreError::Unsupported("FFmpeg is not installed".into()))?;
        probe::probe(&ffprobe, input, headers).await
    }

    // ---- sessions -------------------------------------------------------

    pub async fn create_session(&self, source: StreamSource, request: Option<StreamRequest>, caps: ClientCaps) -> CoreResult<Session> {
        if !source.can_stream || source.kind == SourceKind::External {
            return Err(CoreError::Unsupported("This source opens outside Cinedrop".into()));
        }
        if source.kind == SourceKind::File && !Path::new(&source.url).is_file() {
            return Err(CoreError::NotFound("The file is no longer there. It may have been moved or deleted.".into()));
        }
        let probe = if source.kind == SourceKind::Hls || self.ffprobe().is_none() {
            None
        } else {
            match self.probe_input(&source.url, &source.headers).await {
                Ok(p) => Some(p),
                // Remote sources: let the player try directly; it may still work.
                Err(e @ CoreError::Network(_)) if source.kind == SourceKind::File => return Err(e),
                Err(e) => {
                    tracing::info!("probe failed for {}: {e}", source.provider_id);
                    if source.kind == SourceKind::File {
                        return Err(e);
                    }
                    None
                }
            }
        };
        let session = Session {
            id: uuid::Uuid::new_v4().simple().to_string(),
            source,
            request,
            probe,
            caps,
            created: Instant::now(),
            last_used: Arc::new(RwLock::new(Instant::now())),
        };
        let mut s = self.sessions.write();
        // Drop sessions idle for 6 hours.
        s.retain(|_, v| v.last_used.read().elapsed() < Duration::from_secs(6 * 3600));
        s.insert(session.id.clone(), session.clone());
        Ok(session)
    }

    pub fn session(&self, id: &str) -> CoreResult<Session> {
        let s = self.sessions.read().get(id).cloned().ok_or_else(|| CoreError::NotFound("Playback session expired".into()))?;
        *s.last_used.write() = Instant::now();
        Ok(s)
    }

    pub fn close_session(&self, id: &str) {
        self.sessions.write().remove(id);
    }

    pub fn audio_tracks(&self, s: &Session) -> Vec<SessionTrack> {
        s.probe
            .as_ref()
            .map(|p| {
                p.audio
                    .iter()
                    .enumerate()
                    .map(|(i, a)| SessionTrack {
                        id: i.to_string(),
                        label: a
                            .title
                            .clone()
                            .or_else(|| a.language.as_deref().map(language_name))
                            .unwrap_or_else(|| format!("Track {}", i + 1)),
                        language: a.language.as_deref().map(crate::sources::lang2),
                        codec: Some(probe::codec_label(&a.codec)),
                        channels: Some(a.channels),
                        default: i == 0,
                        origin: "embedded".into(),
                        supported: true,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn embedded_subtitles(&self, s: &Session) -> Vec<SessionTrack> {
        s.probe
            .as_ref()
            .map(|p| {
                p.subtitles
                    .iter()
                    .map(|t| SessionTrack {
                        id: format!("emb:{}", t.index),
                        label: {
                            let base = t.title.clone().or_else(|| t.language.as_deref().map(language_name)).unwrap_or_else(|| "Subtitles".into());
                            if t.forced {
                                format!("{base} (forced)")
                            } else {
                                base
                            }
                        },
                        language: t.language.as_deref().map(crate::sources::lang2),
                        codec: Some(t.codec.clone()),
                        channels: None,
                        default: false,
                        origin: "embedded".into(),
                        supported: t.text,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Decide how to play `s` with audio track `audio` (index into probe.audio)
    /// and an optional maximum height.
    pub fn decide(&self, s: &Session, audio: usize, max_height: Option<u32>) -> PlayMode {
        decide(&s.source, s.probe.as_ref(), &s.caps, audio, max_height)
    }

    /// FFmpeg arguments for a remuxed or transcoded fragmented-MP4 stream.
    pub fn ffmpeg_args(&self, s: &Session, start: f64, audio: usize, max_height: Option<u32>, force_transcode: bool) -> CoreResult<(PathBuf, Vec<String>)> {
        let ffmpeg = self.ffmpeg().ok_or_else(|| CoreError::Unsupported("Install FFmpeg to play this format".into()))?;
        let mode = if force_transcode {
            PlayMode::Transcode { reason: "requested".into() }
        } else {
            self.decide(s, audio, max_height)
        };
        let settings = self.settings.get();
        let tools = self.tools.read().clone();
        let probe = s.probe.as_ref();
        let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-nostdin".into()];
        let transcode_video = matches!(mode, PlayMode::Transcode { .. });
        if transcode_video && settings.playback.hardware_acceleration && !tools.hardware_encoders.is_empty() {
            a.extend(["-hwaccel".into(), "auto".into()]);
        }
        if start > 0.5 {
            a.extend(["-ss".into(), format!("{start:.3}")]);
        }
        a.extend(probe::input_args(&s.source.url, &s.source.headers));
        a.extend(["-i".into(), s.source.url.clone()]);
        let v_index = probe.and_then(|p| p.video.as_ref().map(|v| v.index));
        match v_index {
            Some(i) => a.extend(["-map".into(), format!("0:{i}")]),
            None => a.extend(["-map".into(), "0:v:0?".into()]),
        }
        let audio_info = probe.and_then(|p| p.audio.get(audio));
        match audio_info {
            Some(ai) => a.extend(["-map".into(), format!("0:{}", ai.index)]),
            None => a.extend(["-map".into(), "0:a:0?".into()]),
        }
        a.extend(["-sn".into(), "-dn".into()]);

        if transcode_video {
            let enc = if settings.playback.hardware_acceleration {
                tools.video_encoder.clone()
            } else {
                Some("libx264".into())
            }
            .unwrap_or_else(|| "libx264".into());
            let src_h = probe.and_then(|p| p.video.as_ref().map(|v| v.height)).unwrap_or(1080);
            let target_h = max_height.map(|m| m.min(src_h)).unwrap_or(src_h).max(144);
            let mut filters = Vec::new();
            if target_h < src_h {
                filters.push(format!("scale=-2:{target_h}"));
            }
            if enc == "libx264" || enc == "h264" {
                filters.push("format=yuv420p".into());
            }
            if !filters.is_empty() {
                a.extend(["-vf".into(), filters.join(",")]);
            }
            let bitrate = match target_h {
                h if h >= 2000 => "20M",
                h if h >= 1400 => "12M",
                h if h >= 1000 => "8M",
                h if h >= 700 => "4M",
                h if h >= 470 => "2M",
                _ => "1M",
            };
            a.extend(["-c:v".into(), enc.clone()]);
            match enc.as_str() {
                "libx264" => a.extend(["-preset", "veryfast", "-crf", "21", "-maxrate", bitrate, "-bufsize", "16M"].map(String::from)),
                "h264_nvenc" => a.extend(["-preset", "p4", "-b:v", bitrate, "-pix_fmt", "yuv420p"].map(String::from)),
                "h264_qsv" | "h264_amf" => a.extend(["-b:v", bitrate, "-pix_fmt", "nv12"].map(String::from)),
                _ => a.extend(["-b:v".to_string(), bitrate.to_string()]),
            }
            a.extend(["-g".into(), "48".into()]);
        } else {
            a.extend(["-c:v".into(), "copy".into()]);
        }

        let audio_ok = audio_info.map(|ai| audio_supported(&ai.codec, &s.caps)).unwrap_or(false);
        let transcode_audio = transcode_video || !audio_ok || settings.playback.volume_normalization;
        if transcode_audio {
            a.extend(["-c:a", "aac", "-b:a", "192k", "-ac", "2"].map(String::from));
            if settings.playback.volume_normalization {
                a.extend(["-af".into(), "dynaudnorm=f=250:g=15".into()]);
            }
        } else {
            a.extend(["-c:a".into(), "copy".into()]);
        }
        a.extend(
            ["-movflags", "frag_keyframe+empty_moov+default_base_moof", "-frag_duration", "2000000", "-f", "mp4", "pipe:1"].map(String::from),
        );
        Ok((ffmpeg, a))
    }

    /// Extract an embedded subtitle track as WebVTT text.
    pub async fn extract_subtitle(&self, s: &Session, stream_index: u32) -> CoreResult<String> {
        let ffmpeg = self.ffmpeg().ok_or_else(|| CoreError::Unsupported("FFmpeg is needed for embedded subtitles".into()))?;
        let mut cmd = tokio::process::Command::new(ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
        cmd.args(probe::input_args(&s.source.url, &s.source.headers));
        cmd.arg("-i").arg(&s.source.url);
        cmd.args(["-map", &format!("0:{stream_index}"), "-f", "webvtt", "pipe:1"]);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        quiet(&mut cmd);
        let out = tokio::time::timeout(Duration::from_secs(180), cmd.output())
            .await
            .map_err(|_| CoreError::Network("Extracting subtitles took too long".into()))?
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        if !out.status.success() {
            return Err(CoreError::Unsupported(format!(
                "These subtitles could not be read: {}",
                String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Open a source in the configured (or detected) external player.
    pub fn open_external(&self, source: &StreamSource, start: f64) -> CoreResult<String> {
        let configured = self.settings.get().playback.external_player;
        let player = if configured.trim().is_empty() {
            self.tools.read().external_players.first().cloned()
        } else {
            Some(configured)
        }
        .ok_or_else(|| CoreError::NotFound("No external player found. Install mpv or VLC, or set its path in Settings → Playback.".into()))?;
        let name = Path::new(&player).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut cmd = std::process::Command::new(&player);
        if name.contains("mpv") {
            if start > 1.0 {
                cmd.arg(format!("--start={start:.0}"));
            }
            if !source.headers.is_empty() {
                let h: Vec<String> = source.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect();
                cmd.arg(format!("--http-header-fields={}", h.join(",")));
            }
        } else if name.contains("vlc") {
            if start > 1.0 {
                cmd.arg(format!("--start-time={start:.0}"));
            }
            if let Some(r) = source.headers.get("Referer") {
                cmd.arg(format!("--http-referrer={r}"));
            }
        }
        cmd.arg(&source.url);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        cmd.spawn().map_err(|e| CoreError::Internal(format!("Could not start {player}: {e}")))?;
        Ok(player)
    }
}

async fn encoder_works(ffmpeg: &Path, enc: &str) -> bool {
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=black:s=256x144:d=0.1", "-frames:v", "1", "-c:v", enc, "-f", "null", "-"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    quiet(&mut cmd);
    matches!(tokio::time::timeout(Duration::from_secs(8), cmd.status()).await, Ok(Ok(s)) if s.success())
}

pub fn video_supported(codec: &str, caps: &ClientCaps) -> bool {
    match codec {
        "h264" => true,
        "vp8" => true,
        "vp9" => caps.vp9 || true,
        "av1" => caps.av1,
        "hevc" => caps.hevc,
        _ => false,
    }
}

pub fn audio_supported(codec: &str, caps: &ClientCaps) -> bool {
    match codec {
        "aac" | "mp3" | "opus" | "vorbis" => true,
        "flac" => caps.flac,
        "ac3" => caps.ac3,
        "eac3" => caps.eac3,
        _ => false,
    }
}

/// The playback decision, kept pure for testing.
pub fn decide(source: &StreamSource, probe: Option<&ProbeInfo>, caps: &ClientCaps, audio: usize, max_height: Option<u32>) -> PlayMode {
    if source.kind == SourceKind::Hls {
        return PlayMode::Hls;
    }
    let Some(p) = probe else {
        // Unknown: let the player try; on failure the UI asks for a transcode.
        return PlayMode::Direct;
    };
    let Some(v) = &p.video else {
        return PlayMode::Remux { transcode_audio: true };
    };
    let src_h = v.height;
    let needs_scale = max_height.is_some_and(|m| src_h > m + 16);
    // 10-bit H.264 is not decodable by browsers.
    let ten_bit = v.pix_fmt.as_deref().is_some_and(|f| f.contains("10")) && v.codec == "h264";
    if !video_supported(&v.codec, caps) || needs_scale || ten_bit {
        let reason = if needs_scale {
            format!("scaling to {}p", max_height.unwrap_or(0))
        } else {
            format!("{} video", probe::codec_label(&v.codec))
        };
        return PlayMode::Transcode { reason };
    }
    let audio_ok = p.audio.get(audio).map(|a| audio_supported(&a.codec, caps)).unwrap_or(true);
    let fmt = p.format.as_str();
    let ext = source.url.rsplit('.').next().unwrap_or_default().to_lowercase();
    let ext = ext.split('?').next().unwrap_or_default();
    let mp4_like = fmt.contains("mp4") && !matches!(ext, "mkv" | "avi");
    let webm = fmt.contains("webm") && (ext == "webm" || matches!(v.codec.as_str(), "vp8" | "vp9" | "av1")) && ext != "mkv";
    let container_ok = (mp4_like && matches!(v.codec.as_str(), "h264" | "hevc" | "av1" | "vp9")) || webm;
    if container_ok && audio_ok && audio == 0 {
        PlayMode::Direct
    } else {
        PlayMode::Remux { transcode_audio: !audio_ok }
    }
}

pub fn language_name(code: &str) -> String {
    match crate::sources::lang2(code).as_str() {
        "en" => "English",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "it" => "Italian",
        "pt" => "Portuguese",
        "nl" => "Dutch",
        "ja" => "Japanese",
        "ko" => "Korean",
        "zh" => "Chinese",
        "ru" => "Russian",
        "ar" => "Arabic",
        "hi" => "Hindi",
        "pl" => "Polish",
        "tr" => "Turkish",
        "sv" => "Swedish",
        "da" => "Danish",
        "no" => "Norwegian",
        "fi" => "Finnish",
        _ => return code.to_uppercase(),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use probe::*;

    fn src(url: &str) -> StreamSource {
        StreamSource {
            key: "k".into(),
            provider_id: "p".into(),
            provider_name: "p".into(),
            name: "n".into(),
            description: None,
            kind: SourceKind::File,
            url: url.into(),
            headers: Default::default(),
            quality: None,
            height: None,
            video_codec: None,
            audio_codecs: vec![],
            audio_languages: vec![],
            audio_channels: None,
            subtitles: vec![],
            subtitle_count: 0,
            format: None,
            size: None,
            can_stream: true,
            can_download: false,
            score: 0.0,
            offline: true,
        }
    }

    fn probe(fmt: &str, vcodec: &str, h: u32, acodecs: &[&str]) -> ProbeInfo {
        ProbeInfo {
            format: fmt.into(),
            duration: Some(100.0),
            bit_rate: None,
            video: Some(VideoInfo { index: 0, codec: vcodec.into(), width: h * 16 / 9, height: h, pix_fmt: Some("yuv420p".into()), profile: None }),
            audio: acodecs
                .iter()
                .enumerate()
                .map(|(i, c)| AudioInfo { index: i as u32 + 1, codec: c.to_string(), channels: 2, language: None, title: None, default: i == 0 })
                .collect(),
            subtitles: vec![],
            chapters: vec![],
        }
    }

    #[test]
    fn playback_decisions() {
        let caps = ClientCaps::default();
        let mp4 = "mov,mp4,m4a,3gp,3g2,mj2";
        assert_eq!(decide(&src("a.mp4"), Some(&probe(mp4, "h264", 1080, &["aac"])), &caps, 0, None), PlayMode::Direct);
        assert_eq!(
            decide(&src("a.mkv"), Some(&probe("matroska,webm", "h264", 1080, &["aac"])), &caps, 0, None),
            PlayMode::Remux { transcode_audio: false }
        );
        assert_eq!(
            decide(&src("a.mkv"), Some(&probe("matroska,webm", "h264", 1080, &["ac3"])), &caps, 0, None),
            PlayMode::Remux { transcode_audio: true }
        );
        assert!(matches!(decide(&src("a.mkv"), Some(&probe("matroska,webm", "hevc", 2160, &["aac"])), &caps, 0, None), PlayMode::Transcode { .. }));
        let hevc_caps = ClientCaps { hevc: true, ..caps };
        assert_eq!(decide(&src("a.mp4"), Some(&probe(mp4, "hevc", 2160, &["aac"])), &hevc_caps, 0, None), PlayMode::Direct);
        assert!(matches!(decide(&src("a.avi"), Some(&probe("avi", "mpeg4", 480, &["mp3"])), &caps, 0, None), PlayMode::Transcode { .. }));
        // Second audio track or a lower quality needs FFmpeg.
        assert_eq!(decide(&src("a.mp4"), Some(&probe(mp4, "h264", 1080, &["aac", "aac"])), &caps, 1, None), PlayMode::Remux { transcode_audio: false });
        assert!(matches!(decide(&src("a.mp4"), Some(&probe(mp4, "h264", 1080, &["aac"])), &caps, 0, Some(720)), PlayMode::Transcode { .. }));
        assert_eq!(decide(&src("a.webm"), Some(&probe("matroska,webm", "vp9", 1080, &["opus"])), &caps, 0, None), PlayMode::Direct);
        assert_eq!(decide(&src("x"), None, &caps, 0, None), PlayMode::Direct);
    }
}
