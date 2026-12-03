# Cinedrop

A free, ad-free desktop app to discover, play and download movies and series from
sources you're allowed to use: your own files, your own media server, public-domain
films, and add-ons you choose to install. Windows first; the core is portable to
macOS, iOS, iPadOS and tvOS.

Cinedrop doesn't host or scrape content, doesn't bypass DRM, logins or paywalls, and
ignores torrent links. For titles you can only watch on a streaming service, it shows
**where to watch** them and opens that service.

## What's in it

| Area | Details |
|---|---|
| **Discover** | Trending, popular and top-rated movies and series, genres, "Free to watch" (about 13,000 public-domain films from the Internet Archive), people pages, franchises. Search tolerates typos ("intersteller" finds *Interstellar*). |
| **Title pages** | Cast and crew, seasons and episodes, trailers, similar titles, watched state, collections, and where to watch in your country (with a TMDB key). |
| **Sources** | Plugin system: local library, downloads, Internet Archive (public domain), Jellyfin, and Stremio-protocol add-ons (direct HTTP streams only). Sources are ranked by reliability, quality, audio, subtitles and speed. If one fails, playback falls back to the next. |
| **Player** | Direct play, HLS, or FFmpeg remux/transcode for MKV, AC-3, HEVC and similar. Resume, speed, audio tracks, quality, subtitles (SRT/VTT/ASS/SSA/embedded) with timing offset, size and position, skip intro (from chapter markers), next-episode countdown, picture-in-picture, external player (mpv/VLC), and a mini player that keeps playing while you browse. |
| **Downloads** | Queue, concurrency limit, pause/resume (HTTP Range), automatic retry, speed and ETA, duplicate detection, storage check, `Movies/Title (Year)` and `TV/Show/Season 01` folders. Downloaded copies play offline first. Add-on downloads stay off until you allow them per add-on. |
| **Library** | Watched folders with automatic matching, watchlist, favourites, collections, continue watching, history, and recommendations based on what you watch. |
| **Everything else** | Collapsible sidebar, keyboard and game-controller navigation, dark/OLED themes and accent colours, offline mode, privacy controls, diagnostics with logs. |

## Getting content

* **Your files:** Library → Folders → Add folder. Files are matched to the catalogue automatically.
* **Your Jellyfin server:** Plugins → Jellyfin → configure the server URL and an API key.
* **Public domain:** Discover → Free to watch, or any title that has an Internet Archive copy.
* **Add-ons:** Plugins → paste a Stremio-compatible `manifest.json` link. Only install add-ons whose content you have the right to watch.
* **Streaming services:** Settings → Accounts → add a free [TMDB](https://www.themoviedb.org/settings/api) key. Title pages then list Netflix, Prime Video, Tubi, Pluto TV and others available in your country.

## Keyboard and controller

| Key | In the player | Elsewhere |
|---|---|---|
| Space / K | play / pause | |
| ← → (J / L) | seek 10 s (Shift: 30 s) | move focus |
| ↑ ↓ | volume | move focus |
| F · M · P · C · N | fullscreen · mute · picture-in-picture · subtitles · next episode | |
| [ ] · Z X | speed · subtitle timing | |
| Esc | exit fullscreen / mini player | close dialogs |

Controller: D-pad or left stick moves, A selects, B goes back.

## Development

Requirements: Rust (stable), Node 22, and FFmpeg on PATH (optional; needed for MKV, AC-3 and other non-browser formats).

```bash
npm ci && npm ci --prefix ui
```

```bash
npm --prefix ui run build && cargo run -p cinedrop-server
```

Then open http://127.0.0.1:47630. For hot reload, run `npm --prefix ui run dev` alongside the server and open the Vite URL.

Desktop app (Tauri; on Linux needs WebKitGTK 4.1):

```bash
npx tauri dev
```

Windows installer (place `ffmpeg.exe` and `ffprobe.exe` in `src-tauri/ffmpeg/` to bundle them):

```bash
npx tauri build
```

CI (`.github/workflows/build.yml`) runs every test and produces the Windows NSIS installer with FFmpeg bundled, as the `Cinedrop-Windows-installer` artifact.

### Tests

```bash
cargo test -p cinedrop-core
```

```bash
npm --prefix ui run typecheck && npm --prefix ui test
```

```bash
npm --prefix ui run e2e
```

The end-to-end suite starts a real core on a throwaway data folder, generates test videos with FFmpeg and runs a local Stremio-protocol add-on. It covers:

* installing an add-on and playing its stream
* the mini player
* saved progress
* library scanning and matching
* sidecar subtitles and skip intro
* AC-3 remuxing and seeking
* downloads with pause/resume and checksum verification
* offline-first ranking
* keyboard navigation

## Layout

```
crates/core     Rust core: API server, metadata, sources, media, downloads, library, SQLite
crates/server   headless core (development, tests, future home-server mode)
src-tauri       desktop shell: starts the core in-process and opens its UI in a window
ui              React + TypeScript interface (also served by the core)
docs            architecture notes
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for design, security and the playback pipeline.

## Data and privacy

Everything is stored on your computer: `%APPDATA%\Cinedrop\Cinedrop\data` on Windows. That includes the database, logs and the artwork cache. Downloads go to `Videos\Cinedrop` by default. The API listens only on 127.0.0.1 and requires a per-launch token. There is no account, telemetry or advertising.

FFmpeg, bundled in the Windows installer, is licensed under the GPL; its license is included next to the executables.
