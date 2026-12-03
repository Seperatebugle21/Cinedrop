import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, FolderOpen, KeyRound, RefreshCw, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { api, errorMessage } from "../api/client";
import { useBootstrap, useSettings, useUpdateSettings } from "../api/hooks";
import type { Settings, Tools } from "../api/types";
import { FolderPicker } from "../components/FolderPicker";
import { ErrorState, Spinner } from "../components/States";
import { Switch } from "../components/Switch";
import { bytes } from "../lib/format";
import { toast } from "../store/toast";

type Patch = Parameters<ReturnType<typeof useUpdateSettings>["mutate"]>[0];

function RowItem({ label, help, children }: { label: string; help?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="setting-row">
      <div className="label">
        <strong>{label}</strong>
        {help && <span>{help}</span>}
      </div>
      {children}
    </div>
  );
}

function Select<T extends string | number>({ value, options, onChange, label }: { value: T; options: [T, string][]; onChange: (v: T) => void; label: string }) {
  return (
    <select
      className="input"
      style={{ width: "auto", minWidth: 180 }}
      aria-label={label}
      value={String(value)}
      onChange={(e) => {
        const o = options.find(([v]) => String(v) === e.target.value);
        if (o) onChange(o[0]);
      }}
    >
      {options.map(([v, l]) => (
        <option key={String(v)} value={String(v)}>
          {l}
        </option>
      ))}
    </select>
  );
}

/// Text field that saves on blur / Enter instead of on every keystroke.
function TextSetting({ value, onSave, placeholder, width = 260, type = "text" }: { value: string; onSave: (v: string) => void; placeholder?: string; width?: number; type?: string }) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  return (
    <input
      className="input"
      style={{ width }}
      type={type}
      value={v}
      placeholder={placeholder}
      onChange={(e) => setV(e.target.value)}
      onBlur={() => v !== value && onSave(v)}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
    />
  );
}

const LANGS: [string, string][] = [
  ["", "Original / any"],
  ["en", "English"],
  ["nl", "Dutch"],
  ["fr", "French"],
  ["de", "German"],
  ["es", "Spanish"],
  ["it", "Italian"],
  ["pt", "Portuguese"],
  ["ja", "Japanese"],
  ["ko", "Korean"],
  ["zh", "Chinese"],
];

function General({ s, set }: { s: Settings; set: (p: Patch) => void }) {
  return (
    <div className="panel">
      <RowItem label="Theme">
        <Select label="Theme" value={s.general.theme} options={[["dark", "Dark"], ["oled", "OLED black"]]} onChange={(theme) => set({ general: { theme } })} />
      </RowItem>
      <RowItem label="Accent colour">
        <div className="flex">
          {(["red", "purple", "blue"] as const).map((a) => (
            <button
              key={a}
              aria-label={a}
              title={a}
              onClick={() => set({ general: { accent: a } })}
              style={{
                width: 30,
                height: 30,
                borderRadius: "50%",
                background: { red: "#e50914", purple: "#8b5cf6", blue: "#3b82f6" }[a],
                outline: s.general.accent === a ? "2px solid #fff" : "none",
                outlineOffset: 2,
              }}
            />
          ))}
        </div>
      </RowItem>
      <RowItem label="Animations" help="Turn off for a calmer interface or slower computers.">
        <Switch on={s.general.animations} onChange={(animations) => set({ general: { animations } })} label="Animations" />
      </RowItem>
      <RowItem label="Start page">
        <Select
          label="Start page"
          value={s.general.startPage}
          options={[["/", "Home"], ["/discover", "Discover"], ["/library", "Library"], ["/downloads", "Downloads"]]}
          onChange={(startPage) => set({ general: { startPage } })}
        />
      </RowItem>
      <RowItem label="Collapsed sidebar">
        <Switch on={s.general.sidebarCollapsed} onChange={(sidebarCollapsed) => set({ general: { sidebarCollapsed } })} label="Collapsed sidebar" />
      </RowItem>
      <RowItem label="Start in full screen" help="Applies to the desktop app on next launch.">
        <Switch on={s.general.launchFullscreen} onChange={(launchFullscreen) => set({ general: { launchFullscreen } })} label="Start in full screen" />
      </RowItem>
    </div>
  );
}

function Playback({ s, set, tools }: { s: Settings; set: (p: Patch) => void; tools?: Tools }) {
  return (
    <>
      <div className="panel">
        <div className="panel-title">Player</div>
        <RowItem label="Play with" help={tools?.externalPlayers.length ? `Found: ${tools.externalPlayers.join(", ")}` : "No mpv or VLC found — the built-in player is used."}>
          <Select
            label="Player"
            value={s.playback.defaultPlayer}
            options={[["builtin", "Cinedrop player"], ["external", "External player"]]}
            onChange={(defaultPlayer) => set({ playback: { defaultPlayer } })}
          />
        </RowItem>
        {s.playback.defaultPlayer === "external" && (
          <RowItem label="External player path" help="Leave empty to use mpv or VLC automatically.">
            <TextSetting value={s.playback.externalPlayer} onSave={(externalPlayer) => set({ playback: { externalPlayer } })} placeholder="C:\\Program Files\\VideoLAN\\VLC\\vlc.exe" width={320} />
          </RowItem>
        )}
        <RowItem label="Preferred quality">
          <Select
            label="Preferred quality"
            value={s.playback.preferredQuality}
            options={[["auto", "Best available"], ["2160p", "4K"], ["1080p", "1080p"], ["720p", "720p"], ["480p", "480p (save data)"]]}
            onChange={(preferredQuality) => set({ playback: { preferredQuality } })}
          />
        </RowItem>
        <RowItem label="Preferred audio language">
          <Select label="Audio language" value={s.playback.preferredAudioLanguage} options={LANGS} onChange={(preferredAudioLanguage) => set({ playback: { preferredAudioLanguage } })} />
        </RowItem>
        <RowItem label="Default speed">
          <Select
            label="Default speed"
            value={s.playback.defaultSpeed}
            options={[0.75, 1, 1.25, 1.5, 2].map((v) => [v, `${v}×`] as [number, string])}
            onChange={(defaultSpeed) => set({ playback: { defaultSpeed } })}
          />
        </RowItem>
        <RowItem label="Hardware acceleration" help={tools?.videoEncoder ? `Converting uses ${tools.videoEncoder}.` : "Used when a video has to be converted."}>
          <Switch on={s.playback.hardwareAcceleration} onChange={(hardwareAcceleration) => set({ playback: { hardwareAcceleration } })} label="Hardware acceleration" />
        </RowItem>
        <RowItem label="Even out loud and quiet scenes" help="Applies when Cinedrop converts the audio.">
          <Switch on={s.playback.volumeNormalization} onChange={(volumeNormalization) => set({ playback: { volumeNormalization } })} label="Volume normalisation" />
        </RowItem>
      </div>
      <div className="panel">
        <div className="panel-title">Series</div>
        <RowItem label="Play next episode automatically">
          <Switch on={s.playback.autoplayNext} onChange={(autoplayNext) => set({ playback: { autoplayNext } })} label="Autoplay next" />
        </RowItem>
        <RowItem label="Countdown before next episode">
          <Select
            label="Countdown"
            value={s.playback.nextEpisodeCountdown}
            options={[5, 10, 15, 20, 30].map((v) => [v, `${v} seconds`] as [number, string])}
            onChange={(nextEpisodeCountdown) => set({ playback: { nextEpisodeCountdown } })}
          />
        </RowItem>
        <RowItem label="Skip intros automatically" help="Uses the chapter markers in the video when it has them.">
          <Switch on={s.playback.skipIntroAuto} onChange={(skipIntroAuto) => set({ playback: { skipIntroAuto } })} label="Skip intros" />
        </RowItem>
      </div>
      <div className="panel">
        <div className="panel-title">Subtitles</div>
        <RowItem label="Show subtitles by default">
          <Switch on={s.subtitles.enabledByDefault} onChange={(enabledByDefault) => set({ subtitles: { enabledByDefault } })} label="Subtitles by default" />
        </RowItem>
        <RowItem label="Preferred subtitle language">
          <Select label="Subtitle language" value={s.subtitles.preferredLanguage} options={LANGS.slice(1)} onChange={(preferredLanguage) => set({ subtitles: { preferredLanguage } })} />
        </RowItem>
        <RowItem label="Text size">
          <input type="range" min={60} max={200} step={10} value={s.subtitles.size} onChange={(e) => set({ subtitles: { size: +e.target.value } })} aria-label="Subtitle size" />
          <span className="small faint" style={{ width: 44 }}>
            {s.subtitles.size}%
          </span>
        </RowItem>
        <RowItem label="Height from bottom">
          <input type="range" min={0} max={40} step={1} value={s.subtitles.position} onChange={(e) => set({ subtitles: { position: +e.target.value } })} aria-label="Subtitle position" />
          <span className="small faint" style={{ width: 44 }}>
            {s.subtitles.position}%
          </span>
        </RowItem>
        <RowItem label="Dark box behind text">
          <Switch on={s.subtitles.background} onChange={(background) => set({ subtitles: { background } })} label="Subtitle background" />
        </RowItem>
        <div style={{ position: "relative", height: 120, background: "linear-gradient(135deg,#1c2433,#352030)", borderRadius: 12, marginTop: 12, overflow: "hidden" }}>
          <div className={`subs ${s.subtitles.background ? "bg" : ""}`} style={{ bottom: `${Math.min(s.subtitles.position, 30)}%`, fontSize: `${(22 * s.subtitles.size) / 100}px` }}>
            <span>This is how subtitles will look.</span>
          </div>
        </div>
      </div>
    </>
  );
}

function Downloads({ s, set }: { s: Settings; set: (p: Patch) => void }) {
  const [picker, setPicker] = useState(false);
  return (
    <div className="panel">
      <RowItem label="Download folder" help={<span className="mono">{s.downloads.folder}</span>}>
        <button className="btn sm" onClick={() => setPicker(true)}>
          <FolderOpen size={14} /> Change
        </button>
      </RowItem>
      <RowItem label="Organise into Movies and TV folders" help="Movies/Title (Year)/… and TV/Show/Season 01/…">
        <Switch on={s.downloads.organize} onChange={(organize) => set({ downloads: { organize } })} label="Organise downloads" />
      </RowItem>
      <RowItem label="Downloads at the same time">
        <Select label="Concurrent downloads" value={s.downloads.maxConcurrent} options={[1, 2, 3, 4, 5].map((v) => [v, String(v)] as [number, string])} onChange={(maxConcurrent) => set({ downloads: { maxConcurrent } })} />
      </RowItem>
      <RowItem label="Automatic retries" help="When a connection drops, the download continues where it stopped.">
        <Select label="Retries" value={s.downloads.maxRetries} options={[0, 1, 3, 5, 10].map((v) => [v, v ? `${v} times` : "Off"] as [number, string])} onChange={(maxRetries) => set({ downloads: { maxRetries } })} />
      </RowItem>
      {picker && (
        <FolderPicker
          title="Choose the download folder"
          onPick={(folder) => {
            setPicker(false);
            set({ downloads: { folder } });
          }}
          onClose={() => setPicker(false)}
        />
      )}
    </div>
  );
}

function Sources({ s, set }: { s: Settings; set: (p: Patch) => void }) {
  return (
    <div className="panel">
      <RowItem label="Choose the best source automatically" help="Ranks by reliability, then quality, audio, subtitles and speed. Turn off to always pick yourself.">
        <Switch on={s.sources.autoSelect} onChange={(autoSelect) => set({ sources: { autoSelect } })} label="Auto-select" />
      </RowItem>
      <RowItem label="Try the next source when one fails">
        <Switch on={s.sources.autoFallback} onChange={(autoFallback) => set({ sources: { autoFallback } })} label="Auto fallback" />
      </RowItem>
      <RowItem label="Prefer downloaded copies" help="Play from your disk when you have the title downloaded.">
        <Switch on={s.sources.preferDownloaded} onChange={(preferDownloaded) => set({ sources: { preferDownloaded } })} label="Prefer downloads" />
      </RowItem>
    </div>
  );
}

function Metadata({ s, set }: { s: Settings; set: (p: Patch) => void }) {
  const [key, setKey] = useState("");
  const [testing, setTesting] = useState(false);
  const save = async () => {
    setTesting(true);
    try {
      await api.post("/api/metadata/tmdb/test", { key: key.trim() });
      set({ metadata: { tmdbApiKey: key.trim() } });
      setKey("");
      toast.success("TMDB connected. Trending, recommendations and “where to watch” are now on.");
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setTesting(false);
    }
  };
  const connected = !!s.metadata.tmdbApiKey;
  return (
    <div className="panel">
      <div className="panel-title">TMDB (optional)</div>
      <p className="small faint" style={{ marginBottom: 12 }}>
        Cinedrop works without an account. Adding a free TMDB key unlocks real trending lists, personal recommendations, cast photos, franchises and “where to watch” links
        for your country. Get one at themoviedb.org → Settings → API.
      </p>
      <RowItem label="API key" help={connected ? "Connected" : "Not connected"}>
        <div className="flex">
          <input className="input" type="password" style={{ width: 280 }} placeholder={connected ? "•••••••• (saved)" : "API key or read access token"} value={key} onChange={(e) => setKey(e.target.value)} />
          <button className="btn sm accent" onClick={save} disabled={!key.trim() || testing}>
            {testing ? <Spinner /> : <KeyRound size={14} />} Connect
          </button>
          {connected && (
            <button className="btn sm quiet" onClick={() => set({ metadata: { tmdbApiKey: "" } })}>
              Disconnect
            </button>
          )}
        </div>
      </RowItem>
      <RowItem label="Country" help="Used for streaming availability.">
        <TextSetting value={s.metadata.region} onSave={(region) => set({ metadata: { region: region.toUpperCase().slice(0, 2) } })} width={80} placeholder="BE" />
      </RowItem>
    </div>
  );
}

function Privacy({ s, set }: { s: Settings; set: (p: Patch) => void }) {
  const qc = useQueryClient();
  const clear = async (what: { history?: boolean; searches?: boolean; cache?: boolean }, msg: string) => {
    try {
      await api.post("/api/privacy/clear", what);
      qc.invalidateQueries();
      toast.success(msg);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };
  return (
    <>
      <div className="panel">
        <RowItem label="Offline mode" help="Stop all internet requests. Only cached information, your library and downloads stay available.">
          <Switch on={s.privacy.localOnly} onChange={(localOnly) => set({ privacy: { localOnly } })} label="Offline mode" />
        </RowItem>
        <RowItem label="Remember what I watch" help="Needed for Continue Watching and recommendations. Everything stays on this computer.">
          <Switch on={s.privacy.saveWatchHistory} onChange={(saveWatchHistory) => set({ privacy: { saveWatchHistory } })} label="Watch history" />
        </RowItem>
        <RowItem label="Remember searches">
          <Switch on={s.privacy.saveSearchHistory} onChange={(saveSearchHistory) => set({ privacy: { saveSearchHistory } })} label="Search history" />
        </RowItem>
      </div>
      <div className="panel">
        <div className="panel-title">Clear data</div>
        <RowItem label="Watch history and progress">
          <button className="btn sm" onClick={() => clear({ history: true }, "Watch history cleared")}>
            <Trash2 size={14} /> Clear
          </button>
        </RowItem>
        <RowItem label="Search history">
          <button className="btn sm" onClick={() => clear({ searches: true }, "Search history cleared")}>
            <Trash2 size={14} /> Clear
          </button>
        </RowItem>
        <RowItem label="Cached artwork and catalogue data" help="It will be downloaded again when needed.">
          <button className="btn sm" onClick={() => clear({ cache: true }, "Cache cleared")}>
            <Trash2 size={14} /> Clear
          </button>
        </RowItem>
      </div>
    </>
  );
}

interface Diagnostics {
  version: string;
  os: string;
  arch: string;
  dataDir: string;
  logDir: string;
  databaseBytes: number;
  imageCacheBytes: number;
  tools: Tools;
  plugins: { id: string; enabled: boolean; lastError?: string; successes: number; failures: number }[];
  log: string[];
}

function About() {
  const diag = useQuery({ queryKey: ["diagnostics"], queryFn: () => api.get<Diagnostics>("/api/diagnostics") });
  const qc = useQueryClient();
  const [detecting, setDetecting] = useState(false);
  const detect = async () => {
    setDetecting(true);
    try {
      await api.post("/api/tools/detect");
      await diag.refetch();
      qc.invalidateQueries({ queryKey: ["bootstrap"] });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setDetecting(false);
    }
  };
  if (diag.error) return <ErrorState error={diag.error} onRetry={() => diag.refetch()} />;
  const d = diag.data;
  if (!d) return <Spinner large />;
  const copy = () => {
    navigator.clipboard?.writeText(JSON.stringify({ ...d, log: d.log.slice(-40) }, null, 2)).then(
      () => toast.success("Diagnostics copied"),
      () => toast.error("Could not copy to the clipboard"),
    );
  };
  return (
    <>
      <div className="panel">
        <div className="panel-title">Cinedrop {d.version}</div>
        <RowItem label="System">
          <span className="muted">
            {d.os} · {d.arch}
          </span>
        </RowItem>
        <RowItem label="Data folder" help={<span className="mono">{d.dataDir}</span>}>
          <span className="muted small">
            Database {bytes(d.databaseBytes)} · Artwork {bytes(d.imageCacheBytes)}
          </span>
        </RowItem>
        <RowItem
          label="FFmpeg"
          help={
            d.tools.ffmpeg
              ? `${d.tools.ffmpegVersion ?? ""} · encoder ${d.tools.videoEncoder ?? "none"}${d.tools.hardwareEncoders.length ? ` · hardware: ${d.tools.hardwareEncoders.join(", ")}` : ""}`
              : "Not found. Direct-play formats (MP4/H.264) still work; MKV, AC-3 and other formats need FFmpeg."
          }
        >
          <span className={d.tools.ffmpeg ? "" : "faint"}>{d.tools.ffmpeg ? <Check size={16} /> : "Missing"}</span>
          <button className="btn sm" onClick={detect} disabled={detecting}>
            {detecting ? <Spinner /> : <RefreshCw size={14} />} Detect again
          </button>
        </RowItem>
        <RowItem label="External players" help={d.tools.externalPlayers.join(", ") || "None found"}>
          <span />
        </RowItem>
      </div>
      <div className="panel">
        <div className="flex" style={{ marginBottom: 10 }}>
          <div className="panel-title" style={{ flex: 1, margin: 0 }}>
            Recent log
          </div>
          <button className="btn sm" onClick={() => diag.refetch()}>
            <RefreshCw size={14} /> Refresh
          </button>
          <button className="btn sm" onClick={copy}>
            Copy diagnostics
          </button>
        </div>
        <pre className="mono small" style={{ maxHeight: 320, overflow: "auto", background: "var(--surface-2)", padding: 12, borderRadius: 10, whiteSpace: "pre-wrap" }}>
          {d.log.join("\n") || "Log is empty."}
        </pre>
        <p className="small faint" style={{ marginTop: 8 }}>
          Full logs: <span className="mono">{d.logDir}</span>
        </p>
      </div>
      <p className="small faint">
        Catalogue data from Cinemeta, TVmaze and (when connected) TMDB. This product uses the TMDB API but is not endorsed or certified by TMDB. Streaming availability by
        JustWatch.
      </p>
    </>
  );
}

const TABS = [
  ["general", "General"],
  ["playback", "Playback & subtitles"],
  ["downloads", "Downloads"],
  ["sources", "Sources"],
  ["metadata", "Accounts"],
  ["privacy", "Privacy"],
  ["about", "About & diagnostics"],
] as const;

export function SettingsPage() {
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") ?? "general";
  const settings = useSettings();
  const tools = useBootstrap().data?.tools;
  const update = useUpdateSettings();
  const set = (p: Patch) => update.mutate(p, { onError: (e) => toast.error(errorMessage(e)) });
  const s = settings.data;
  return (
    <div className="page" style={{ maxWidth: 980 }}>
      <h1 className="page-title">Settings</h1>
      <div className="tabs" style={{ marginTop: 16 }}>
        {TABS.map(([id, label]) => (
          <button key={id} className={`tab ${tab === id ? "active" : ""}`} onClick={() => setParams({ tab: id })}>
            {label}
          </button>
        ))}
      </div>
      {settings.error && <ErrorState error={settings.error} onRetry={() => settings.refetch()} />}
      {s && (
        <div className="stack" style={{ gap: 18 }}>
          {tab === "general" && <General s={s} set={set} />}
          {tab === "playback" && <Playback s={s} set={set} tools={tools} />}
          {tab === "downloads" && <Downloads s={s} set={set} />}
          {tab === "sources" && <Sources s={s} set={set} />}
          {tab === "metadata" && <Metadata s={s} set={set} />}
          {tab === "privacy" && <Privacy s={s} set={set} />}
          {tab === "about" && <About />}
        </div>
      )}
    </div>
  );
}
