//! Playback sessions and media streaming.

use std::io::SeekFrom;
use std::path::Path as FsPath;
use std::process::Stdio;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::error::{CoreError, CoreResult};
use crate::media::{ClientCaps, PlayMode, Session, SessionTrack};
use crate::sources::{SourceKind, StreamSource};
use crate::userdata::UserData;
use crate::SharedState;

const SUB_EXTS: &[&str] = &["srt", "vtt", "ass", "ssa"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBody {
    source_key: String,
    #[serde(default)]
    caps: ClientCaps,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenBody {
    path: Option<String>,
    url: Option<String>,
    #[serde(default)]
    caps: ClientCaps,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModeQ {
    #[serde(default)]
    audio: usize,
    max_height: Option<u32>,
}

fn sidecar_subtitles(path: &str) -> Vec<SessionTrack> {
    let p = FsPath::new(path);
    let (Some(dir), Some(stem)) = (p.parent(), p.file_stem().and_then(|s| s.to_str())) else { return vec![] };
    let stem_l = stem.to_lowercase();
    let mut out = Vec::new();
    let candidates = std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).map(|e| e.path());
    let subs_dir = ["Subs", "subs", "Subtitles"].iter().flat_map(|d| std::fs::read_dir(dir.join(d)).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()));
    for f in candidates.chain(subs_dir) {
        let ext = f.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
        if !SUB_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let name = f.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        let in_subs_dir = f.parent() != Some(dir);
        if !in_subs_dir && !name.to_lowercase().starts_with(&stem_l) {
            continue;
        }
        let tail = name[name.len().min(stem.len())..].trim_start_matches(['.', '_', '-', ' ']).to_string();
        let lang = tail.split(['.', '_', '-']).next().filter(|l| (2..=3).contains(&l.len())).map(crate::sources::lang2);
        out.push(SessionTrack {
            id: format!("ext:{}", f.to_string_lossy()),
            label: lang.as_deref().map(crate::media::language_name).unwrap_or_else(|| if tail.is_empty() { "External".into() } else { tail.clone() }),
            language: lang,
            codec: Some(ext),
            channels: None,
            default: false,
            origin: "external".into(),
            supported: true,
        });
    }
    out
}

fn mode_urls(state: &SharedState, s: &Session, mode: &PlayMode) -> (String, String) {
    let t = urlencoding::encode(&state.token).into_owned();
    let stream_base = format!("/media/{}/stream.mp4?t={t}", s.id);
    let url = match mode {
        PlayMode::Direct if s.source.kind == SourceKind::File || !s.source.headers.is_empty() => format!("/media/{}/direct?t={t}", s.id),
        PlayMode::Direct | PlayMode::Hls => s.source.url.clone(),
        _ => stream_base.clone(),
    };
    (url, stream_base)
}

fn session_json(state: &SharedState, s: &Session, q: &ModeQ) -> Value {
    let mode = state.media.decide(s, q.audio, q.max_height);
    let (url, stream_base) = mode_urls(state, s, &mode);
    let mut subtitles: Vec<SessionTrack> = state.media.embedded_subtitles(s);
    if s.source.kind == SourceKind::File {
        subtitles.extend(sidecar_subtitles(&s.source.url));
    }
    for sub in &s.source.subtitles {
        subtitles.push(SessionTrack {
            id: format!("ext:{}", sub.url),
            label: if sub.label.is_empty() { crate::media::language_name(&sub.lang) } else { sub.label.clone() },
            language: Some(sub.lang.clone()),
            codec: sub.format.clone(),
            channels: None,
            default: false,
            origin: "source".into(),
            supported: true,
        });
    }
    let resume = s.request.as_ref().and_then(|r| UserData::new(state.db.clone()).progress(&r.video_id()).ok().flatten());
    let height = s.probe.as_ref().and_then(|p| p.video.as_ref().map(|v| v.height)).or(s.source.height);
    json!({
        "id": s.id,
        "source": s.source,
        "request": s.request,
        "mode": mode,
        "url": url,
        "streamBase": stream_base,
        "duration": s.probe.as_ref().and_then(|p| p.duration),
        "height": height,
        "videoCodec": s.probe.as_ref().and_then(|p| p.video.as_ref().map(|v| crate::media::probe::codec_label(&v.codec))),
        "audioTracks": state.media.audio_tracks(s),
        "subtitleTracks": subtitles,
        "resume": resume,
        "markers": s.probe.as_ref().map(crate::media::probe::markers).unwrap_or_default(),
        "canTranscode": state.media.tools.read().ffmpeg.is_some(),
    })
}

pub async fn create(State(state): State<SharedState>, Json(b): Json<CreateBody>) -> CoreResult<Json<Value>> {
    let (source, req) = state
        .sources
        .lookup(&b.source_key)
        .ok_or_else(|| CoreError::NotFound("That source has expired; choose it again".into()))?;
    let s = state.media.create_session(source, Some(req), b.caps).await?;
    Ok(Json(session_json(&state, &s, &ModeQ::default())))
}

/// Play a file on this computer, or a direct link, without a catalogue entry.
pub async fn open_path(State(state): State<SharedState>, Json(b): Json<OpenBody>) -> CoreResult<Json<Value>> {
    let (kind, location) = match (b.path, b.url) {
        (Some(p), _) if !p.trim().is_empty() => (SourceKind::File, p),
        (_, Some(u)) if u.starts_with("http://") || u.starts_with("https://") => {
            (if u.contains(".m3u8") { SourceKind::Hls } else { SourceKind::Http }, u)
        }
        _ => return Err(CoreError::BadRequest("Give a file path or an http(s) link".into())),
    };
    let name = FsPath::new(location.split('?').next().unwrap_or(&location))
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| location.clone());
    let format = name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    let source = StreamSource {
        key: StreamSource::make_key("open", &location),
        provider_id: "open".into(),
        provider_name: if kind == SourceKind::File { "This computer".into() } else { "Link".into() },
        name: name.clone(),
        description: None,
        kind,
        url: location,
        headers: Default::default(),
        quality: None,
        height: None,
        video_codec: None,
        audio_codecs: vec![],
        audio_languages: vec![],
        audio_channels: None,
        subtitles: vec![],
        subtitle_count: 0,
        format,
        size: None,
        can_stream: true,
        can_download: false,
        score: 0.0,
        offline: kind == SourceKind::File,
    };
    let s = state.media.create_session(source, None, b.caps).await?;
    let mut v = session_json(&state, &s, &ModeQ::default());
    v["title"] = json!(name);
    Ok(Json(v))
}

pub async fn info(State(state): State<SharedState>, Path(id): Path<String>, Query(q): Query<ModeQ>) -> CoreResult<Json<Value>> {
    let s = state.media.session(&id)?;
    Ok(Json(session_json(&state, &s, &q)))
}

pub async fn close(State(state): State<SharedState>, Path(id): Path<String>) -> CoreResult<Json<Value>> {
    state.media.close_session(&id);
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct SubQ {
    track: String,
}

pub async fn subtitle_cues(State(state): State<SharedState>, Path(id): Path<String>, Query(q): Query<SubQ>) -> CoreResult<Json<Value>> {
    let s = state.media.session(&id)?;
    let (text, hint) = if let Some(idx) = q.track.strip_prefix("emb:") {
        let idx: u32 = idx.parse().map_err(|_| CoreError::BadRequest("bad track".into()))?;
        let known = s.probe.as_ref().is_some_and(|p| p.subtitles.iter().any(|t| t.index == idx && t.text));
        if !known {
            return Err(CoreError::Unsupported("Picture-based subtitles (PGS/VobSub) can't be shown yet".into()));
        }
        (state.media.extract_subtitle(&s, idx).await?, Some("vtt".to_string()))
    } else if let Some(loc) = q.track.strip_prefix("ext:") {
        let ext_hint = loc.split('?').next().and_then(|p| p.rsplit_once('.')).map(|(_, e)| e.to_lowercase());
        if loc.starts_with("http://") || loc.starts_with("https://") {
            let resp = state.http.client.get(loc).send().await?;
            if !resp.status().is_success() {
                return Err(CoreError::Upstream(format!("The subtitle server answered {}", resp.status())));
            }
            let bytes = resp.bytes().await?;
            if bytes.len() > 8 * 1024 * 1024 {
                return Err(CoreError::BadRequest("Subtitle file is too large".into()));
            }
            (crate::media::subtitles::decode(&bytes), ext_hint)
        } else {
            let p = FsPath::new(loc);
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
            if !SUB_EXTS.contains(&ext.as_str()) {
                return Err(CoreError::BadRequest("Not a subtitle file".into()));
            }
            let bytes = tokio::fs::read(p).await?;
            (crate::media::subtitles::decode(&bytes), Some(ext))
        }
    } else {
        return Err(CoreError::BadRequest("unknown subtitle track".into()));
    };
    let cues = crate::media::subtitles::parse(&text, hint.as_deref());
    if cues.is_empty() {
        return Err(CoreError::Unsupported("No readable subtitles in that track".into()));
    }
    Ok(Json(json!({"cues": cues})))
}

#[derive(Deserialize)]
pub struct ExternalBody {
    #[serde(default)]
    start: f64,
}

pub async fn external(State(state): State<SharedState>, Path(id): Path<String>, Json(b): Json<ExternalBody>) -> CoreResult<Json<Value>> {
    let s = state.media.session(&id)?;
    let player = state.media.open_external(&s.source, b.start)?;
    Ok(Json(json!({"player": player})))
}

// ---- streaming -------------------------------------------------------------

fn parse_range(h: &HeaderMap, len: u64) -> Option<(u64, u64)> {
    let v = h.get(header::RANGE)?.to_str().ok()?.strip_prefix("bytes=")?;
    let (a, b) = v.split(',').next()?.split_once('-')?;
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (len.saturating_sub(n), len - 1)
    } else {
        let s: u64 = a.parse().ok()?;
        let e: u64 = if b.is_empty() { len - 1 } else { b.parse::<u64>().ok()?.min(len - 1) };
        (s, e)
    };
    (start <= end && start < len).then_some((start, end))
}

/// Serve a local file with Range support, or proxy a remote one that needs headers.
pub async fn direct(State(state): State<SharedState>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    let s = match state.media.session(&id) {
        Ok(s) => s,
        Err(e) => return e.into_response(),
    };
    match s.source.kind {
        SourceKind::File => serve_file(&s.source.url, &headers).await.unwrap_or_else(|e| e.into_response()),
        SourceKind::Http => proxy(&state, &s.source, &headers).await.unwrap_or_else(|e| e.into_response()),
        _ => StatusCode::BAD_REQUEST.into_response(),
    }
}

async fn serve_file(path: &str, headers: &HeaderMap) -> CoreResult<Response> {
    let mut file = tokio::fs::File::open(path).await?;
    let len = file.metadata().await?.len();
    let mime = mime_guess::from_path(path).first_or_octet_stream().to_string();
    let mime = if mime == "video/x-m4v" { "video/mp4".to_string() } else { mime };
    if len == 0 {
        return Ok(([(header::CONTENT_TYPE, mime)], Body::empty()).into_response());
    }
    match parse_range(headers, len) {
        Some((start, end)) => {
            file.seek(SeekFrom::Start(start)).await?;
            let n = end - start + 1;
            let body = Body::from_stream(ReaderStream::with_capacity(file.take(n), 256 * 1024));
            Ok((
                StatusCode::PARTIAL_CONTENT,
                [
                    (header::CONTENT_TYPE, mime),
                    (header::ACCEPT_RANGES, "bytes".into()),
                    (header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}")),
                    (header::CONTENT_LENGTH, n.to_string()),
                ],
                body,
            )
                .into_response())
        }
        None if headers.contains_key(header::RANGE) => {
            Ok((StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{len}"))]).into_response())
        }
        None => Ok((
            [(header::CONTENT_TYPE, mime), (header::ACCEPT_RANGES, "bytes".into()), (header::CONTENT_LENGTH, len.to_string())],
            Body::from_stream(ReaderStream::with_capacity(file, 256 * 1024)),
        )
            .into_response()),
    }
}

async fn proxy(state: &SharedState, src: &StreamSource, headers: &HeaderMap) -> CoreResult<Response> {
    let mut req = state.http.streaming.get(&src.url);
    for (k, v) in &src.headers {
        req = req.header(k, v);
    }
    if let Some(r) = headers.get(header::RANGE) {
        req = req.header(header::RANGE, r.clone());
    }
    let resp = req.send().await?;
    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut out = Response::builder().status(status);
    for h in [header::CONTENT_TYPE, header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ACCEPT_RANGES] {
        if let Some(v) = resp.headers().get(h.as_str()) {
            if let Ok(v) = HeaderValue::from_bytes(v.as_bytes()) {
                out = out.header(h, v);
            }
        }
    }
    out.body(Body::from_stream(resp.bytes_stream())).map_err(|e| CoreError::Internal(e.to_string()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamQ {
    #[serde(default)]
    start: f64,
    #[serde(default)]
    audio: usize,
    max_height: Option<u32>,
    #[serde(default)]
    transcode: bool,
}

/// Remuxed or transcoded fragmented MP4 from FFmpeg, starting at `start` seconds.
pub async fn stream(State(state): State<SharedState>, Path(id): Path<String>, Query(q): Query<StreamQ>) -> Response {
    let s = match state.media.session(&id) {
        Ok(s) => s,
        Err(e) => return e.into_response(),
    };
    let (ffmpeg, args) = match state.media.ffmpeg_args(&s, q.start.max(0.0), q.audio, q.max_height, q.transcode) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    tracing::debug!("ffmpeg {}", args.join(" "));
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return CoreError::Internal(format!("could not start FFmpeg: {e}")).into_response(),
    };
    let stdout = child.stdout.take().expect("piped");
    if let Some(stderr) = child.stderr.take() {
        let sid = s.id.clone();
        tokio::spawn(async move {
            use tokio::io::AsyncBufReadExt;
            let mut lines = tokio::io::BufReader::new(stderr).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                tracing::warn!("ffmpeg[{sid}]: {l}");
            }
        });
    }
    // The child lives as long as the response body; dropping it kills FFmpeg.
    let body = async_stream::stream! {
        let _child = child;
        let mut reader = ReaderStream::with_capacity(stdout, 256 * 1024);
        use futures::StreamExt;
        while let Some(chunk) = reader.next().await {
            yield chunk;
        }
    };
    (
        [(header::CONTENT_TYPE, "video/mp4"), (header::CACHE_CONTROL, "no-store")],
        Body::from_stream(body),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        let mut h = HeaderMap::new();
        h.insert(header::RANGE, HeaderValue::from_static("bytes=0-99"));
        assert_eq!(parse_range(&h, 1000), Some((0, 99)));
        h.insert(header::RANGE, HeaderValue::from_static("bytes=900-"));
        assert_eq!(parse_range(&h, 1000), Some((900, 999)));
        h.insert(header::RANGE, HeaderValue::from_static("bytes=-100"));
        assert_eq!(parse_range(&h, 1000), Some((900, 999)));
        h.insert(header::RANGE, HeaderValue::from_static("bytes=2000-"));
        assert_eq!(parse_range(&h, 1000), None);
    }

    #[test]
    fn finds_sidecar_subtitles() {
        let d = tempfile::tempdir().unwrap();
        let v = d.path().join("Film (1999).mkv");
        std::fs::write(&v, b"x").unwrap();
        std::fs::write(d.path().join("Film (1999).en.srt"), b"1").unwrap();
        std::fs::write(d.path().join("Other.srt"), b"1").unwrap();
        let t = sidecar_subtitles(&v.to_string_lossy());
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].language.as_deref(), Some("en"));
        assert_eq!(t[0].label, "English");
    }
}
