import { useQueryClient } from "@tanstack/react-query";
import type Hls from "hls.js";
import {
  AudioLines,
  Check,
  ChevronDown,
  ExternalLink,
  Gauge,
  Maximize,
  Maximize2,
  Minimize,
  Pause,
  PictureInPicture2,
  Play,
  RotateCcw,
  RotateCw,
  Search,
  Settings2,
  SkipForward,
  Subtitles as SubtitlesIcon,
  Volume1,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, errorMessage, img } from "../api/client";
import { useSettings } from "../api/hooks";
import type { Cue, Episode, PlaybackSession, Settings, StreamRequest, SubtitleRef, Track } from "../api/types";
import { Spinner } from "../components/States";
import { clientCaps } from "../lib/caps";
import { clock, episodeCode } from "../lib/format";
import { play as findAndPlay, playable, resolveSources, startWith, usePicker } from "../lib/play";
import { usePlayer, type PlayIntent } from "../store/player";
import { toast } from "../store/toast";

/// 0: as the core decided (direct / hls / stream), 1: remux through FFmpeg, 2: full transcode.
type Stage = 0 | 1 | 2;
type Menu = "audio" | "subs" | "quality" | "speed" | null;

const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];
const HEIGHTS = [2160, 1440, 1080, 720, 480, 360];
const STALL_MS = 30_000;
const SAVE_EVERY_MS = 10_000;

const videoIdOf = (r: StreamRequest) => (r.season != null && r.episode != null ? `${r.id}:${r.season}:${r.episode}` : r.id);

function nextEpisodeOf(episodes: Episode[] | undefined, current: Episode | undefined): Episode | undefined {
  if (!episodes || !current) return undefined;
  const sorted = episodes
    .filter((e) => e.season > 0)
    .slice()
    .sort((a, b) => a.season - b.season || a.episode - b.episode);
  const i = sorted.findIndex((e) => e.season === current.season && e.episode === current.episode);
  return i >= 0 ? sorted[i + 1] : undefined;
}

function loadVolume() {
  const v = parseFloat(localStorage.getItem("cinedrop.volume") ?? "1");
  return isFinite(v) ? Math.min(1, Math.max(0, v)) : 1;
}

export function Player() {
  const intent = usePlayer((s) => s.intent);
  const open = usePlayer((s) => s.open);
  const settings = useSettings().data;
  if (!settings || (!intent && !open)) return null;
  const key = intent ? `${videoIdOf(intent.request)}|${intent.sources[intent.index]?.key}` : `open|${open!.session.id}`;
  return <PlayerView key={key} intent={intent} initial={open?.session ?? null} settings={settings} />;
}

function PlayerView({ intent, initial, settings }: { intent: PlayIntent | null; initial: PlaybackSession | null; settings: Settings }) {
  const qc = useQueryClient();
  const mini = usePlayer((s) => s.mini);
  const setMini = usePlayer((s) => s.setMini);
  const closePlayer = usePlayer((s) => s.close);

  const rootRef = useRef<HTMLDivElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const hlsRef = useRef<Hls | null>(null);

  const [sourceIndex, setSourceIndex] = useState(intent?.index ?? 0);
  const [session, setSession] = useState<PlaybackSession | null>(initial);
  const [failure, setFailure] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [stage, setStage] = useState<Stage>(0);
  const [audio, setAudio] = useState(0);
  const [maxHeight, setMaxHeight] = useState<number | null>(null);
  /// Bumped to (re)load the media element; `startAt` says where.
  const [loadKey, setLoadKey] = useState(0);
  const startAt = useRef<number | null>(null);
  const [offset, setOffset] = useState(0);

  const [playing, setPlaying] = useState(false);
  const [waiting, setWaiting] = useState(true);
  const [time, setTime] = useState(0);
  const [bufferedTo, setBufferedTo] = useState(0);
  const [volume, setVolume] = useState(loadVolume);
  const [muted, setMuted] = useState(false);
  const [speed, setSpeed] = useState(settings.playback.defaultSpeed || 1);
  const [ui, setUi] = useState(true);
  const [menu, setMenu] = useState<Menu>(null);
  const [fullscreen, setFullscreen] = useState(false);
  const [flash, setFlash] = useState<{ icon: "play" | "pause" | "fwd" | "back"; n: number } | null>(null);

  const [subTrack, setSubTrack] = useState<string | null>(null);
  const [cues, setCues] = useState<Cue[] | null>(null);
  const [subDelay, setSubDelay] = useState(0);
  const [foundSubs, setFoundSubs] = useState<Track[]>([]);
  const [searchingSubs, setSearchingSubs] = useState(false);

  const [nextDismissed, setNextDismissed] = useState(false);
  const [countdown, setCountdown] = useState<number | null>(null);
  const [loadingNext, setLoadingNext] = useState(false);
  const introSkipped = useRef(false);
  const reported = useRef<string | null>(null);

  const source = intent ? intent.sources[sourceIndex] : session?.source;
  const request: StreamRequest | null = session?.request ?? intent?.request ?? null;
  const mode = session?.mode.mode;
  const isStream = !!session && (stage > 0 || mode === "remux" || mode === "transcode");
  const duration = session?.duration ?? (videoRef.current && isFinite(videoRef.current.duration) ? videoRef.current.duration : 0);
  const next = useMemo(() => nextEpisodeOf(intent?.episodes, intent?.episode), [intent]);

  const absTime = useCallback(() => {
    const v = videoRef.current;
    if (!v) return 0;
    return (isStream ? offset : 0) + v.currentTime;
  }, [isStream, offset]);

  // ---- session ------------------------------------------------------------

  const report = useCallback((providerId: string, ok: boolean) => {
    api.post("/api/sources/report", { providerId, ok }).catch(() => {});
  }, []);

  const initialStart = useCallback(
    (s: PlaybackSession) => {
      if (intent?.start != null) return intent.start;
      const r = s.resume;
      if (!r || r.completed || r.position < 15) return 0;
      if (r.duration && r.position > r.duration - 60) return 0;
      return r.position;
    },
    [intent],
  );

  // Open a playback session for the current source (catalogue playback).
  useEffect(() => {
    if (!intent) return;
    const src = intent.sources[sourceIndex];
    if (!src) return;
    let cancelled = false;
    setSession(null);
    setFailure(null);
    setWaiting(true);
    setStage(0);
    api
      .post<PlaybackSession>("/api/playback", { sourceKey: src.key, caps: clientCaps() })
      .then((s) => {
        if (cancelled) {
          api.del(`/api/playback/${s.id}`).catch(() => {});
          return;
        }
        setSession(s);
        startAt.current = initialStart(s);
        setLoadKey((k) => k + 1);
      })
      .catch((e) => {
        if (!cancelled) fail(errorMessage(e), src.providerId);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sourceIndex, attempt]);

  // Opened file / link: the session already exists.
  useEffect(() => {
    if (initial) {
      startAt.current = initialStart(initial);
      setLoadKey((k) => k + 1);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Pick a default subtitle once tracks are known.
  useEffect(() => {
    if (!session || subTrack !== null || !settings.subtitles.enabledByDefault) return;
    const want = settings.subtitles.preferredLanguage.toLowerCase();
    const t = session.subtitleTracks.find((t) => t.supported && (t.language ?? "").toLowerCase().startsWith(want));
    if (t) setSubTrack(t.id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session?.id]);

  // Close the session on unmount.
  const sessionId = session?.id;
  useEffect(() => {
    if (!sessionId) return;
    return () => {
      api.del(`/api/playback/${sessionId}`).catch(() => {});
    };
  }, [sessionId]);

  // ---- failures & fallback ----------------------------------------------

  /// Something went wrong: try FFmpeg, then the next source, then give up with a message.
  const fail = useCallback(
    (message: string, providerId?: string) => {
      const v = videoRef.current;
      const pos = session ? (stage > 0 || mode === "remux" || mode === "transcode" ? offset : 0) + (v?.currentTime ?? 0) : 0;
      if (session?.canTranscode && stage < 2 && !(stage === 0 && mode === "transcode")) {
        const nextStage = (stage === 0 && (mode === "direct" || mode === "hls") ? 1 : 2) as Stage;
        startAt.current = pos || startAt.current;
        setStage(nextStage);
        setLoadKey((k) => k + 1);
        return;
      }
      const pid = providerId ?? source?.providerId;
      if (pid && intent) report(pid, false);
      if (intent && settings.sources.autoFallback && sourceIndex + 1 < intent.sources.length) {
        const nextSrc = intent.sources[sourceIndex + 1];
        toast.info(`That source didn't work. Trying ${nextSrc.providerName}…`);
        setSourceIndex((i) => i + 1);
        return;
      }
      setWaiting(false);
      setFailure(message);
    },
    [session, stage, mode, offset, source, intent, settings.sources.autoFallback, sourceIndex, report],
  );

  const failRef = useRef(fail);
  failRef.current = fail;

  // ---- media element -----------------------------------------------------

  useEffect(() => {
    const v = videoRef.current;
    if (!v || !session || loadKey === 0) return;
    const start = Math.max(0, startAt.current ?? 0);
    startAt.current = null;
    hlsRef.current?.destroy();
    hlsRef.current = null;
    setWaiting(true);
    setFailure(null);
    let cancelled = false;

    if (isStream) {
      const qs = new URLSearchParams({ start: start.toFixed(2), audio: String(audio) });
      if (maxHeight) qs.set("maxHeight", String(maxHeight));
      if (stage === 2) qs.set("transcode", "true");
      setOffset(start);
      v.src = `${session.streamBase}&${qs}`;
    } else {
      setOffset(0);
      const seekWhenReady = () => {
        if (start > 0) v.currentTime = start;
      };
      v.addEventListener("loadedmetadata", seekWhenReady, { once: true });
      if (mode === "hls" && !v.canPlayType("application/vnd.apple.mpegurl")) {
        import("hls.js").then(({ default: HlsCtor }) => {
          if (cancelled) return;
          if (!HlsCtor.isSupported()) return failRef.current("This stream format isn't supported here.");
          const hls = new HlsCtor({ startPosition: start || -1 });
          hlsRef.current = hls;
          hls.on(HlsCtor.Events.ERROR, (_e, data) => {
            if (data.fatal) failRef.current(`Stream error: ${data.details}`);
          });
          hls.loadSource(session.url);
          hls.attachMedia(v);
        });
      } else {
        v.src = session.url;
      }
    }
    v.playbackRate = speed;
    v.play().catch(() => {
      /* autoplay can be refused before a user gesture; controls stay usable */
    });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loadKey]);

  useEffect(() => {
    const v = videoRef.current;
    if (!v) return;
    v.volume = volume;
    v.muted = muted;
    localStorage.setItem("cinedrop.volume", String(volume));
  }, [volume, muted]);

  useEffect(() => {
    if (videoRef.current) videoRef.current.playbackRate = speed;
  }, [speed]);

  // Never spin forever: a load that makes no progress for STALL_MS fails over.
  useEffect(() => {
    if (!waiting || failure || !session) return;
    const t = setTimeout(() => failRef.current("The video stopped loading. The source may be slow or offline."), STALL_MS);
    return () => clearTimeout(t);
  }, [waiting, failure, session, loadKey]);

  useEffect(
    () => () => {
      hlsRef.current?.destroy();
    },
    [],
  );

  // ---- progress -----------------------------------------------------------

  const saveProgress = useCallback(
    (completed = false) => {
      if (!request || !duration) return;
      const pos = absTime();
      if (pos < 5 && !completed) return;
      api
        .post("/api/progress", {
          videoId: videoIdOf(request),
          titleId: request.id,
          season: request.season ?? null,
          episode: request.episode ?? null,
          position: completed ? duration : pos,
          duration,
          completed,
          sourceKey: source?.key ?? null,
          updatedAt: 0,
        })
        .catch(() => {});
    },
    [request, duration, absTime, source],
  );

  useEffect(() => {
    if (!playing) return;
    const t = setInterval(() => saveProgress(), SAVE_EVERY_MS);
    return () => clearInterval(t);
  }, [playing, saveProgress]);

  const close = useCallback(() => {
    saveProgress();
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
    closePlayer();
    setTimeout(() => {
      qc.invalidateQueries({ queryKey: ["home"] });
      qc.invalidateQueries({ queryKey: ["title-state"] });
      qc.invalidateQueries({ queryKey: ["library-overview"] });
    }, 300);
  }, [saveProgress, closePlayer, qc]);

  // ---- subtitles ------------------------------------------------------------

  useEffect(() => {
    setCues(null);
    if (!subTrack || !session) return;
    let cancelled = false;
    api
      .get<{ cues: Cue[] }>(`/api/playback/${session.id}/subtitles?track=${encodeURIComponent(subTrack)}`)
      .then((r) => !cancelled && setCues(r.cues))
      .catch((e) => {
        if (cancelled) return;
        toast.error(errorMessage(e));
        setSubTrack(null);
      });
    return () => {
      cancelled = true;
    };
  }, [subTrack, session]);

  const searchSubs = async () => {
    if (!request) return;
    setSearchingSubs(true);
    try {
      const found = await api.post<SubtitleRef[]>("/api/subtitles/search", request);
      const known = new Set([...(session?.subtitleTracks ?? []), ...foundSubs].map((t) => t.id));
      const tracks: Track[] = found
        .map((f) => ({ id: `ext:${f.url}`, label: f.label || f.lang, language: f.lang, codec: f.format, default: false, origin: "search", supported: true }))
        .filter((t) => !known.has(t.id));
      setFoundSubs((prev) => [...prev, ...tracks]);
      toast.info(tracks.length ? `Found ${tracks.length} subtitle${tracks.length === 1 ? "" : "s"}` : "No more subtitles found. Install a subtitle add-on under Plugins.");
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSearchingSubs(false);
    }
  };

  // ---- controls -------------------------------------------------------------

  const togglePlay = useCallback(() => {
    const v = videoRef.current;
    if (!v) return;
    if (v.paused) {
      v.play().catch((e) => toast.error(errorMessage(e)));
      setFlash({ icon: "play", n: Date.now() });
    } else {
      v.pause();
      setFlash({ icon: "pause", n: Date.now() });
    }
  }, []);

  const seek = useCallback(
    (to: number) => {
      const v = videoRef.current;
      if (!v || !session) return;
      const t = Math.max(0, duration ? Math.min(to, duration - 1) : to);
      if (!isStream) {
        v.currentTime = t;
      } else {
        const local = t - offset;
        let inBuffer = false;
        for (let i = 0; i < v.buffered.length; i++) if (local >= v.buffered.start(i) && local <= v.buffered.end(i) - 0.5) inBuffer = true;
        if (inBuffer) v.currentTime = local;
        else {
          startAt.current = t;
          setLoadKey((k) => k + 1);
        }
      }
      setTime(t);
    },
    [session, duration, isStream, offset],
  );

  const reloadAt = (pos: number) => {
    startAt.current = pos;
    setLoadKey((k) => k + 1);
  };

  /// Change audio track or quality: ask the core how to play it now.
  const changeTrack = async (nextAudio: number, nextHeight: number | null) => {
    if (!session) return;
    const pos = absTime();
    try {
      const qs = new URLSearchParams({ audio: String(nextAudio) });
      if (nextHeight) qs.set("maxHeight", String(nextHeight));
      const s = await api.get<PlaybackSession>(`/api/playback/${session.id}?${qs}`);
      setAudio(nextAudio);
      setMaxHeight(nextHeight);
      setSession(s);
      setStage(0);
      reloadAt(pos);
    } catch (e) {
      toast.error(errorMessage(e));
    }
    setMenu(null);
  };

  const toggleFullscreen = useCallback(() => {
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
    else rootRef.current?.requestFullscreen().catch(() => toast.error("Full screen isn't available"));
  }, []);

  useEffect(() => {
    const on = () => setFullscreen(!!document.fullscreenElement);
    document.addEventListener("fullscreenchange", on);
    return () => document.removeEventListener("fullscreenchange", on);
  }, []);

  const pip = async () => {
    const v = videoRef.current;
    if (!v) return;
    try {
      if (document.pictureInPictureElement) await document.exitPictureInPicture();
      else await v.requestPictureInPicture();
    } catch {
      toast.error("Picture-in-picture isn't available for this video");
    }
  };

  const external = async () => {
    if (!session) return;
    try {
      const r = await api.post<{ player: string }>(`/api/playback/${session.id}/external`, { start: absTime() });
      videoRef.current?.pause();
      toast.success(`Opened in ${r.player}`);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };

  const playNext = useCallback(async () => {
    if (!intent || !next || loadingNext) return;
    setLoadingNext(true);
    saveProgress(true);
    const ctx = { title: intent.title, episode: next, episodes: intent.episodes };
    try {
      const result = await resolveSources(ctx);
      const best = result.sources.find(playable);
      if (best) startWith(ctx, result.sources, best);
      else {
        closePlayer();
        usePicker.getState().set({ ctx, result, loading: false });
      }
    } catch (e) {
      toast.error(errorMessage(e));
      setLoadingNext(false);
    }
  }, [intent, next, loadingNext, saveProgress, closePlayer]);

  const chooseOther = () => {
    if (!intent) return;
    const ctx = { title: intent.title, episode: intent.episode, episodes: intent.episodes, start: absTime() || undefined, choose: true };
    closePlayer();
    findAndPlay(ctx, settings);
  };

  // Auto-hide the controls.
  const hideTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const poke = useCallback(() => {
    setUi(true);
    clearTimeout(hideTimer.current);
    hideTimer.current = setTimeout(() => setUi(false), 3000);
  }, []);
  useEffect(() => () => clearTimeout(hideTimer.current), []);
  const showUi = ui || !playing || !!menu || !!failure;

  // Keyboard shortcuts.
  useEffect(() => {
    if (mini) return;
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement;
      if (el.tagName === "INPUT" || el.tagName === "SELECT" || el.tagName === "TEXTAREA") return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      let handled = true;
      switch (e.key) {
        case " ":
        case "k":
          togglePlay();
          break;
        case "ArrowRight":
        case "l":
          seek(absTime() + (e.shiftKey ? 30 : 10));
          setFlash({ icon: "fwd", n: Date.now() });
          break;
        case "ArrowLeft":
        case "j":
          seek(absTime() - (e.shiftKey ? 30 : 10));
          setFlash({ icon: "back", n: Date.now() });
          break;
        case "ArrowUp":
          setVolume((v) => Math.min(1, v + 0.05));
          setMuted(false);
          break;
        case "ArrowDown":
          setVolume((v) => Math.max(0, v - 0.05));
          break;
        case "m":
          setMuted((m) => !m);
          break;
        case "f":
          toggleFullscreen();
          break;
        case "p":
          pip();
          break;
        case "c":
          setSubTrack((t) => (t ? null : (session?.subtitleTracks.find((x) => x.supported)?.id ?? null)));
          break;
        case "n":
          playNext();
          break;
        case "]":
          setSpeed((s) => SPEEDS[Math.min(SPEEDS.length - 1, SPEEDS.indexOf(s) + 1)] ?? 1);
          break;
        case "[":
          setSpeed((s) => SPEEDS[Math.max(0, SPEEDS.indexOf(s) - 1)] ?? 1);
          break;
        case "z":
          setSubDelay((d) => +(d - 0.1).toFixed(1));
          break;
        case "x":
          setSubDelay((d) => +(d + 0.1).toFixed(1));
          break;
        case "Escape":
          if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
          else if (menu) setMenu(null);
          else setMini(true);
          break;
        default:
          handled = false;
      }
      if (handled) {
        e.preventDefault();
        poke();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mini, togglePlay, seek, absTime, toggleFullscreen, menu, session, playNext, poke]);

  // ---- markers: intro & next episode -------------------------------------

  const intro = session?.markers?.intro ?? null;
  const inIntro = !!intro && time >= intro[0] && time < intro[1] - 2;
  useEffect(() => {
    if (inIntro && settings.playback.skipIntroAuto && !introSkipped.current && intro) {
      introSkipped.current = true;
      seek(intro[1]);
      toast.info("Skipped the intro");
    }
  }, [inIntro, intro, settings.playback.skipIntroAuto, seek]);

  const creditsAt = session?.markers?.credits ?? null;
  const nearEnd =
    !!next &&
    duration > 300 &&
    (creditsAt != null ? time >= creditsAt : duration - time <= Math.max(settings.playback.nextEpisodeCountdown + 10, 25));
  const showNext = nearEnd && !nextDismissed && !failure;

  useEffect(() => {
    if (!showNext || !settings.playback.autoplayNext || !playing) {
      if (!showNext) setCountdown(null);
      return;
    }
    setCountdown((c) => c ?? settings.playback.nextEpisodeCountdown);
    const t = setInterval(() => setCountdown((c) => (c == null ? c : c - 1)), 1000);
    return () => clearInterval(t);
  }, [showNext, playing, settings.playback.autoplayNext, settings.playback.nextEpisodeCountdown]);

  useEffect(() => {
    if (countdown != null && countdown <= 0) playNext();
  }, [countdown, playNext]);

  // ---- video events -----------------------------------------------------

  const onTime = () => {
    const v = videoRef.current;
    if (!v) return;
    const t = absTime();
    setTime(t);
    let end = 0;
    for (let i = 0; i < v.buffered.length; i++) if (v.buffered.start(i) <= v.currentTime + 1) end = Math.max(end, v.buffered.end(i));
    setBufferedTo((isStream ? offset : 0) + end);
  };

  const onPlaying = () => {
    setWaiting(false);
    setPlaying(true);
    if (intent && source && reported.current !== source.key) {
      reported.current = source.key;
      report(source.providerId, true);
    }
  };

  const onEnded = () => {
    setPlaying(false);
    saveProgress(true);
    if (next && settings.playback.autoplayNext && !nextDismissed) playNext();
  };

  const onError = () => {
    const v = videoRef.current;
    if (!v?.error || !v.currentSrc) return;
    const msgs: Record<number, string> = {
      1: "Playback was aborted.",
      2: "A network error interrupted the video.",
      3: "The video couldn't be decoded.",
      4: "This video format can't be played here.",
    };
    fail(msgs[v.error.code] ?? "The video couldn't be played.");
  };

  // ---- render ----------------------------------------------------------------

  const title = intent ? intent.title.name : (initial?.title ?? source?.name ?? "Video");
  const subtitle = intent?.episode ? `${episodeCode(intent.episode.season, intent.episode.episode)} · ${intent.episode.name}` : intent?.title.year;
  const pct = duration ? (time / duration) * 100 : 0;
  const subTracks = [...(session?.subtitleTracks ?? []), ...foundSubs];
  const heights = HEIGHTS.filter((h) => h < (session?.height ?? 0));
  const VolIcon = muted || volume === 0 ? VolumeX : volume < 0.5 ? Volume1 : Volume2;

  return (
    <div
      ref={rootRef}
      className={mini ? "player mini" : `player ${showUi ? "ui" : ""}`}
      onMouseMove={mini ? undefined : poke}
      onClick={(e) => {
        if (mini) return;
        if (e.target === e.currentTarget || (e.target as HTMLElement).tagName === "VIDEO") {
          if (menu) setMenu(null);
          else togglePlay();
        }
      }}
      onDoubleClick={(e) => !mini && (e.target as HTMLElement).tagName === "VIDEO" && toggleFullscreen()}
      role="dialog"
      aria-label={`Playing ${title}`}
    >
      <video
        ref={videoRef}
        onTimeUpdate={onTime}
        onProgress={onTime}
        onPlaying={onPlaying}
        onPause={() => {
          setPlaying(false);
          saveProgress();
        }}
        onWaiting={() => setWaiting(true)}
        onCanPlay={() => setWaiting(false)}
        onSeeking={() => setWaiting(true)}
        onSeeked={() => setWaiting(false)}
        onEnded={onEnded}
        onError={onError}
        playsInline
      />
      <SubtitleLayer videoRef={videoRef} cues={cues} delay={subDelay} offset={isStream ? offset : 0} settings={settings} raised={showUi && !mini} small={mini} />
      {mini ? (
        <div className="mini-bar">
          <button className="ctl" onClick={togglePlay} aria-label={playing ? "Pause" : "Play"}>
            {playing ? <Pause size={22} fill="currentColor" /> : <Play size={22} fill="currentColor" />}
          </button>
          <button className="ctl" onClick={() => setMini(false)} aria-label="Expand player">
            <Maximize2 size={20} />
          </button>
          <button className="ctl close" onClick={close} aria-label="Close player">
            <X size={18} />
          </button>
          {failure && <div className="small" style={{ position: "absolute", top: 10, left: 12, right: 44 }}>Playback problem — expand for options</div>}
          <div className="progress">
            <div style={{ width: `${pct}%` }} />
          </div>
        </div>
      ) : (
        <>

      {flash && (
        <div className="flash" key={flash.n}>
          {flash.icon === "play" ? <Play size={34} fill="currentColor" /> : flash.icon === "pause" ? <Pause size={34} fill="currentColor" /> : flash.icon === "fwd" ? <RotateCw size={30} /> : <RotateCcw size={30} />}
        </div>
      )}

      {(waiting || !session || loadingNext) && !failure && (
        <div className="player-center">
          <div className="stack" style={{ alignItems: "center", gap: 14 }}>
            <Spinner large />
            <span className="muted small">
              {loadingNext ? "Finding the next episode…" : !session ? `Opening ${source?.providerName ?? "video"}…` : stage > 0 ? "Converting the video with FFmpeg…" : "Loading…"}
            </span>
          </div>
        </div>
      )}

      {failure && (
        <div className="player-center">
          <div className="player-overlay-card">
            <h3 style={{ marginBottom: 8 }}>This video can't be played</h3>
            <p className="muted" style={{ marginBottom: 18 }}>
              {failure}
            </p>
            <div className="flex wrap" style={{ justifyContent: "center" }}>
              <button
                className="btn accent"
                onClick={() => {
                  setFailure(null);
                  if (session) {
                    setStage(0);
                    reloadAt(time);
                  } else setAttempt((n) => n + 1);
                }}
              >
                <RotateCw size={15} /> Try again
              </button>
              {intent && (
                <button className="btn" onClick={chooseOther}>
                  Choose another source
                </button>
              )}
              {session && (
                <button className="btn" onClick={external}>
                  <ExternalLink size={15} /> External player
                </button>
              )}
              <button className="btn quiet" onClick={close}>
                Close
              </button>
            </div>
          </div>
        </div>
      )}

      <div className="player-top">
        <button className="ctl" onClick={() => setMini(true)} aria-label="Minimise player" title="Keep watching while you browse (Esc)">
          <ChevronDown size={24} />
        </button>
        <div className="player-title" style={{ flex: 1, minWidth: 0 }}>
          <span className="ellipsis" style={{ display: "block" }}>
            {title}
          </span>
          {subtitle && <small className="ellipsis">{subtitle}</small>}
        </div>
        {source && (
          <span className="badge" title={source.description ?? source.name}>
            {source.providerName}
            {source.quality ? ` · ${source.quality}` : ""}
            {isStream ? (stage === 2 || mode === "transcode" || maxHeight ? " · converting" : " · remuxing") : ""}
          </span>
        )}
        <button className="ctl" onClick={close} aria-label="Close player">
          <X size={22} />
        </button>
      </div>

      {inIntro && !settings.playback.skipIntroAuto && !showNext && !menu && (
        <button className="btn skip-btn" onClick={() => intro && seek(intro[1])}>
          <SkipForward size={16} /> Skip intro
        </button>
      )}

      {showNext && next && (
        <div className="next-card">
          {next.thumbnail && <img src={img(next.thumbnail)} alt="" style={{ width: "100%", aspectRatio: "16/9", objectFit: "cover", display: "block" }} />}
          <div style={{ padding: 14 }}>
            <div className="small faint">Next episode{countdown != null ? ` in ${Math.max(0, countdown)}s` : ""}</div>
            <strong className="ellipsis" style={{ display: "block", marginBottom: 12 }}>
              {episodeCode(next.season, next.episode)} · {next.name}
            </strong>
            <div className="flex">
              <button className="btn accent sm" onClick={playNext} disabled={loadingNext}>
                <Play size={14} fill="currentColor" /> Play now
              </button>
              <button
                className="btn quiet sm"
                onClick={() => {
                  setNextDismissed(true);
                  setCountdown(null);
                }}
              >
                Keep watching
              </button>
            </div>
          </div>
        </div>
      )}

      {menu && session && (
        <div className="player-menu" onClick={(e) => e.stopPropagation()}>
          {menu === "speed" && (
            <>
              <div className="menu-head">Playback speed</div>
              {SPEEDS.map((s) => (
                <button key={s} className="menu-item" onClick={() => (setSpeed(s), setMenu(null))}>
                  <span className="check">{speed === s && <Check size={16} />}</span>
                  {s === 1 ? "Normal" : `${s}×`}
                </button>
              ))}
            </>
          )}
          {menu === "audio" && (
            <>
              <div className="menu-head">Audio</div>
              {session.audioTracks.length === 0 && <div className="menu-item faint">Only one audio track</div>}
              {session.audioTracks.map((t, i) => (
                <button key={t.id} className="menu-item" onClick={() => changeTrack(i, maxHeight)} disabled={!t.supported && !session.canTranscode}>
                  <span className="check">{audio === i && <Check size={16} />}</span>
                  <span style={{ flex: 1 }}>{t.label}</span>
                  <span className="small faint">
                    {[t.codec, t.channels ? `${t.channels}ch` : null].filter(Boolean).join(" · ")}
                  </span>
                </button>
              ))}
            </>
          )}
          {menu === "quality" && (
            <>
              <div className="menu-head">Quality</div>
              <button className="menu-item" onClick={() => changeTrack(audio, null)}>
                <span className="check">{!maxHeight && <Check size={16} />}</span>
                Original{session.height ? ` (${session.height}p)` : ""}
              </button>
              {heights.map((h) => (
                <button key={h} className="menu-item" onClick={() => changeTrack(audio, h)} disabled={!session.canTranscode}>
                  <span className="check">{maxHeight === h && <Check size={16} />}</span>
                  {h}p
                </button>
              ))}
              <div className="small faint" style={{ padding: "6px 10px" }}>
                {session.canTranscode ? "Lower qualities are converted on this computer with FFmpeg." : "Install FFmpeg to choose a lower quality."}
              </div>
            </>
          )}
          {menu === "subs" && (
            <>
              <div className="menu-head">Subtitles</div>
              <button className="menu-item" onClick={() => setSubTrack(null)}>
                <span className="check">{!subTrack && <Check size={16} />}</span>
                Off
              </button>
              {subTracks.map((t) => (
                <button key={t.id} className="menu-item" onClick={() => setSubTrack(t.id)} disabled={!t.supported}>
                  <span className="check">{subTrack === t.id && <Check size={16} />}</span>
                  <span style={{ flex: 1 }} className="ellipsis">
                    {t.label}
                  </span>
                  <span className="small faint">{t.supported ? (t.origin === "embedded" ? "in file" : t.codec?.toUpperCase()) : "image — not supported"}</span>
                </button>
              ))}
              {request && (
                <button className="menu-item" onClick={searchSubs} disabled={searchingSubs}>
                  <span className="check">{searchingSubs ? <Spinner /> : <Search size={15} />}</span>
                  Find subtitles with add-ons
                </button>
              )}
              <div className="menu-head">Timing</div>
              <div className="flex" style={{ padding: "0 10px 8px" }}>
                <button className="btn sm" onClick={() => setSubDelay((d) => +(d - 0.1).toFixed(1))} aria-label="Subtitles earlier">
                  −0.1s
                </button>
                <span style={{ flex: 1, textAlign: "center" }} className="mono">
                  {subDelay > 0 ? "+" : ""}
                  {subDelay.toFixed(1)}s
                </span>
                <button className="btn sm" onClick={() => setSubDelay((d) => +(d + 0.1).toFixed(1))} aria-label="Subtitles later">
                  +0.1s
                </button>
              </div>
              <div className="small faint" style={{ padding: "0 10px 6px" }}>
                Z / X adjust timing. Size and position are in Settings → Playback.
              </div>
            </>
          )}
        </div>
      )}

      <div className="player-bottom" onClick={(e) => e.stopPropagation()}>
        <SeekBar time={time} duration={duration} buffered={bufferedTo} onSeek={seek} intro={intro} credits={creditsAt} />
        <div className="controls">
          <button className="ctl big" onClick={togglePlay} aria-label={playing ? "Pause" : "Play"} title={playing ? "Pause (space)" : "Play (space)"}>
            {playing ? <Pause size={26} fill="currentColor" /> : <Play size={26} fill="currentColor" />}
          </button>
          <button className="ctl" onClick={() => seek(absTime() - 10)} aria-label="Back 10 seconds" title="Back 10 s (←)">
            <RotateCcw size={20} />
          </button>
          <button className="ctl" onClick={() => seek(absTime() + 10)} aria-label="Forward 10 seconds" title="Forward 10 s (→)">
            <RotateCw size={20} />
          </button>
          <div className="volume">
            <button className="ctl" onClick={() => setMuted((m) => !m)} aria-label={muted ? "Unmute" : "Mute"} title="Mute (m)">
              <VolIcon size={21} />
            </button>
            <input
              type="range"
              min={0}
              max={1}
              step={0.01}
              value={muted ? 0 : volume}
              aria-label="Volume"
              onChange={(e) => {
                setVolume(+e.target.value);
                setMuted(false);
              }}
            />
          </div>
          <span className="time">
            {clock(time)} / {clock(duration)}
          </span>
          <div style={{ flex: 1 }} />
          {next && (
            <button className="ctl" onClick={playNext} aria-label="Next episode" title={`Next episode (n): ${next.name}`}>
              <SkipForward size={20} />
            </button>
          )}
          <button className={`ctl ${menu === "subs" ? "active" : ""}`} onClick={() => setMenu(menu === "subs" ? null : "subs")} aria-label="Subtitles" title="Subtitles (c)">
            <SubtitlesIcon size={20} />
          </button>
          <button className="ctl" onClick={() => setMenu(menu === "audio" ? null : "audio")} aria-label="Audio" title="Audio">
            <AudioLines size={20} />
          </button>
          <button className="ctl" onClick={() => setMenu(menu === "quality" ? null : "quality")} aria-label="Quality" title="Quality">
            <Settings2 size={20} />
          </button>
          <button className="ctl" onClick={() => setMenu(menu === "speed" ? null : "speed")} aria-label="Speed" title="Speed ([ and ])">
            <Gauge size={20} />
          </button>
          <button className="ctl" onClick={external} aria-label="Open in external player" title="Open in mpv / VLC">
            <ExternalLink size={19} />
          </button>
          <button className="ctl" onClick={pip} aria-label="Picture in picture" title="Picture-in-picture (p)">
            <PictureInPicture2 size={20} />
          </button>
          <button className="ctl" onClick={toggleFullscreen} aria-label={fullscreen ? "Exit full screen" : "Full screen"} title="Full screen (f)">
            {fullscreen ? <Minimize size={20} /> : <Maximize size={20} />}
          </button>
        </div>
      </div>
        </>
      )}
    </div>
  );
}

function SeekBar({
  time,
  duration,
  buffered,
  onSeek,
  intro,
  credits,
}: {
  time: number;
  duration: number;
  buffered: number;
  onSeek: (t: number) => void;
  intro: [number, number] | null;
  credits: number | null;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [hover, setHover] = useState<number | null>(null);
  const [drag, setDrag] = useState<number | null>(null);
  const at = (clientX: number) => {
    const r = ref.current!.getBoundingClientRect();
    return Math.min(1, Math.max(0, (clientX - r.left) / r.width)) * duration;
  };
  const shown = drag ?? time;
  const pct = (t: number) => (duration ? `${Math.min(100, (t / duration) * 100)}%` : "0%");
  return (
    <div
      ref={ref}
      className="seek"
      role="slider"
      aria-label="Seek"
      aria-valuemin={0}
      aria-valuemax={Math.round(duration)}
      aria-valuenow={Math.round(time)}
      tabIndex={0}
      onPointerMove={(e) => {
        if (!duration) return;
        setHover(at(e.clientX));
        if (drag != null) setDrag(at(e.clientX));
      }}
      onPointerLeave={() => setHover(null)}
      onPointerDown={(e) => {
        if (!duration) return;
        (e.target as HTMLElement).setPointerCapture(e.pointerId);
        setDrag(at(e.clientX));
      }}
      onPointerUp={(e) => {
        if (drag == null) return;
        onSeek(at(e.clientX));
        setDrag(null);
      }}
    >
      <div className="seek-rail">
        <div className="seek-buffer" style={{ width: pct(buffered) }} />
        {intro && <div style={{ position: "absolute", left: pct(intro[0]), width: `calc(${pct(intro[1])} - ${pct(intro[0])})`, top: 0, bottom: 0, background: "rgba(255,255,255,.25)" }} />}
        {credits != null && <div style={{ position: "absolute", left: pct(credits), right: 0, top: 0, bottom: 0, background: "rgba(255,255,255,.18)" }} />}
        <div className="seek-fill" style={{ width: pct(shown) }} />
        <div className="seek-thumb" style={{ left: pct(shown) }} />
      </div>
      {hover != null && (
        <div className="seek-tip" style={{ left: pct(hover) }}>
          {clock(hover)}
        </div>
      )}
    </div>
  );
}

/// Draws the active cue; runs its own animation loop so subtitle timing is
/// frame-accurate without re-rendering the whole player.
function SubtitleLayer({
  videoRef,
  cues,
  delay,
  offset,
  settings,
  raised,
  small,
}: {
  videoRef: React.RefObject<HTMLVideoElement | null>;
  cues: Cue[] | null;
  delay: number;
  offset: number;
  settings: Settings;
  raised?: boolean;
  small?: boolean;
}) {
  const [text, setText] = useState("");
  useEffect(() => {
    if (!cues?.length) {
      setText("");
      return;
    }
    let raf = 0;
    let last = "";
    let hint = 0;
    const tick = () => {
      const v = videoRef.current;
      if (v) {
        const t = offset + v.currentTime - delay;
        // Cues are sorted; start from the last position and move as needed.
        if (hint >= cues.length || cues[hint].start > t) hint = 0;
        while (hint < cues.length - 1 && cues[hint].end < t && cues[hint + 1].start <= t) hint++;
        const active: string[] = [];
        for (let i = Math.max(0, hint - 3); i < cues.length && cues[i].start <= t; i++) if (cues[i].end > t) active.push(cues[i].text);
        const now = active.join("\n");
        if (now !== last) {
          last = now;
          setText(now);
        }
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [cues, delay, offset, videoRef]);
  if (!text) return null;
  const s = settings.subtitles;
  const bottom = small ? 8 : Math.max(s.position, raised ? 16 : 0);
  return (
    <div className={`subs ${s.background ? "bg" : ""}`} style={{ bottom: `${bottom}%`, fontSize: small ? 13 : `calc(${(s.size / 100) * 2.2}vh + 10px)` }}>
      <span>{text}</span>
    </div>
  );
}
