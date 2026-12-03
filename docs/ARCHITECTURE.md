# Cinedrop architecture

Cinedrop is a desktop media platform: discover movies and series, play them from
legally accessible sources, download where a source permits it, and keep
everything organised in one library.

## Shape

```
┌──────────────────────────── Desktop shell (Tauri 2) ────────────────────────────┐
│  window, installer, single instance; starts the core in-process and opens the   │
│  WebView at http://127.0.0.1:<port>/                                            │
└───────────────┬─────────────────────────────────────────────────────────────────┘
                │ same-origin HTTP + Server-Sent Events
┌───────────────▼──────────────── cinedrop-core (Rust) ───────────────────────────┐
│ api/        axum router: REST + SSE + media streaming; token + host checks      │
│ metadata/   Cinemeta (default, no key), TVmaze, TMDB (optional key) + cache     │
│ sources/    SourceProvider trait, registry, ranking, fallback                   │
│   local · archive (public domain) · jellyfin · stremio add-ons · downloads      │
│ media/      ffprobe/ffmpeg: direct play / remux / transcode, subtitles, hwaccel │
│ downloads/  queue, concurrency, resume (HTTP Range), retry, organisation        │
│ library/    folder scanner, filename parser, metadata matching                  │
│ userdata/   watchlist, favourites, collections, progress, history               │
│ db/         SQLite (WAL) + migrations      settings/  typed settings            │
│ images      artwork proxy with disk cache  events     broadcast → SSE           │
└─────────────────────────────────────────────────────────────────────────────────┘
                ▲
┌───────────────┴──────────────── ui/ (React + TypeScript + Vite) ────────────────┐
│ pages · components · player · api client (TanStack Query) · spatial navigation  │
└─────────────────────────────────────────────────────────────────────────────────┘
```

Why a local server rather than IPC: the UI talks to the core over plain HTTP, so
the same UI runs in the Tauri WebView, in a browser during development and in
end-to-end tests, and the core can later serve other clients (macOS, iOS, iPadOS,
tvOS) as a Plex/Jellyfin-style home server. Rust compiles for all of those.

## Security

* The core binds to 127.0.0.1 only and rejects requests whose `Host` is not the
  loopback address (DNS-rebinding protection).
* Every `/api` call needs the per-launch token, which is injected into the
  served `index.html`; other web pages cannot read it. Media URLs carry it as a
  query parameter because `<video>` cannot send headers.
* Plugins are Stremio-protocol add-ons: remote HTTP services described by a JSON
  manifest. No third-party code executes inside Cinedrop.
* No DRM, paywall or authentication bypass. Third-party add-on streams are not
  downloadable unless the user turns that on for that add-on.

## Playback pipeline

1. A playback session is created for a chosen source.
2. `ffprobe` inspects it (when FFmpeg is installed). The decision:
   * **direct** – container and codecs the WebView plays natively (MP4/WebM with
     H.264, VP9, AV1, AAC, Opus, MP3) – served with HTTP Range;
   * **remux** – compatible codecs in another container (MKV, MOV, AVI…) or a
     non-default audio track – `ffmpeg -c:v copy` to fragmented MP4;
   * **transcode** – HEVC (when unsupported), MPEG-4 ASP, AC-3/DTS etc. – H.264/AAC
     using a hardware encoder when one is available (NVENC, QSV, AMF, VideoToolbox).
   HLS sources play through hls.js with adaptive quality.
3. Seeking in a remuxed/transcoded stream restarts FFmpeg at the requested
   offset; the player keeps an absolute timeline.
4. Subtitles (SRT, ASS/SSA, WebVTT, embedded) are converted to cues in the core
   and rendered by the player, which applies size, position and sync offset.
5. Progress is saved every few seconds; failures fall back to the next ranked
   source.

## Content library size

Cinemeta, TVmaze and TMDB cover practically every released movie and series, so
the catalogue is complete. Playable sources come from the user's own files and
servers, public-domain archives and add-ons the user installs. For everything
else, the TMDB "where to watch" data (from JustWatch) lists the free,
ad-supported and subscription services that carry the title in the user's region.

## Status

| Phase | Scope | State |
|---|---|---|
| 1 Foundation | workspace, core server, DB, settings, UI shell, theme, navigation | done |
| 2 Discovery | metadata providers, caching, search, details, home sections, where to watch | done |
| 3 Playback | player, direct/remux/transcode, subtitles, audio tracks, progress, external player | done |
| 4 Sources | plugin system, providers, ranking, automatic fallback | done |
| 5 Downloads | manager, queue, resume, offline library, storage | done |
| 6 Library | watchlist, favourites, collections, continue watching, recommendations, local library | done |
| 7 Polish | controller navigation, error handling, tests, Windows installer (CI) | done |

### Desktop shell

`src-tauri` starts the core inside the app process (port 47630, or a free port
if that is taken), then opens a window on it. The UI is a "remote" origin to
Tauri, so the capability in `src-tauri/capabilities/main.json` grants it exactly
two app commands: `set_fullscreen` (element fullscreen → window fullscreen) and
`open_external` (http/https links open in the system browser). A second launch
focuses the running window.

### Next steps

* macOS build (the shell and core already compile for it; needs signing/notarisation in CI).
* Home-server mode: let other devices on the network use the core (needs pairing
  instead of the per-launch token).
* Apple clients (iOS/iPadOS/tvOS) talking to the same HTTP API.
