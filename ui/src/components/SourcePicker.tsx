import { Download, ExternalLink, HardDrive, Play, Sparkles, Subtitles, Wifi } from "lucide-react";
import { useSettings } from "../api/hooks";
import type { StreamSource } from "../api/types";
import { bytes, episodeCode } from "../lib/format";
import { download, play, playable, startWith, usePicker } from "../lib/play";
import { Modal } from "./Modal";
import { Empty, InlineError, Spinner } from "./States";
import { SearchX } from "lucide-react";

function SourceRow({ s, best, onPlay, onDownload }: { s: StreamSource; best: boolean; onPlay: () => void; onDownload?: () => void }) {
  const tags: string[] = [];
  if (s.videoCodec) tags.push(s.videoCodec);
  if (s.format) tags.push(s.format.toUpperCase());
  if (s.audioLanguages.length) tags.push(`Audio: ${[...new Set(s.audioLanguages)].join(", ").toUpperCase()}`);
  if (s.audioChannels && s.audioChannels >= 6) tags.push(`${s.audioChannels === 8 ? "7.1" : "5.1"}`);
  return (
    <div className={`source ${best ? "best" : ""}`}>
      <div className="source-q">{s.quality ?? (s.offline ? "File" : "SD")}</div>
      <div className="source-main">
        <strong className="ellipsis">{s.providerName}</strong>
        <div className="small faint ellipsis" title={s.description ?? s.name}>
          {s.description ?? s.name}
        </div>
        <div className="source-tags">
          {best && (
            <span className="badge accent">
              <Sparkles size={11} style={{ marginRight: 4 }} /> Best match
            </span>
          )}
          {s.offline ? (
            <span className="badge good">
              <HardDrive size={11} style={{ marginRight: 4 }} /> Offline
            </span>
          ) : (
            <span className="badge">
              <Wifi size={11} style={{ marginRight: 4 }} /> Stream
            </span>
          )}
          {tags.map((t) => (
            <span key={t} className="badge">
              {t}
            </span>
          ))}
          {(s.subtitleCount > 0 || s.subtitles.length > 0) && (
            <span className="badge">
              <Subtitles size={11} style={{ marginRight: 4 }} /> {Math.max(s.subtitleCount, s.subtitles.length)}
            </span>
          )}
          {s.size ? <span className="badge">{bytes(s.size)}</span> : null}
        </div>
      </div>
      {onDownload && (
        <button className="icon-btn" onClick={onDownload} aria-label="Download" title="Download">
          <Download size={18} />
        </button>
      )}
      {s.kind === "external" ? (
        <a className="btn sm" href={s.url} target="_blank" rel="noreferrer">
          <ExternalLink size={15} /> Open
        </a>
      ) : (
        <button className="btn sm primary" onClick={onPlay} aria-label={`Play ${s.name}`}>
          <Play size={15} fill="currentColor" /> Play
        </button>
      )}
    </div>
  );
}

export function SourcePicker() {
  const { ctx, result, error, loading, close } = usePicker();
  const settings = useSettings().data;
  if (!ctx) return null;
  const sources = result?.sources ?? [];
  const streams = sources.filter(playable);
  const external = sources.filter((s) => !playable(s));
  const failed = result?.providers.filter((p) => p.error) ?? [];
  const label = ctx.episode ? `${ctx.title.name} · ${episodeCode(ctx.episode.season, ctx.episode.episode)}` : ctx.title.name;
  return (
    <Modal title={`Sources — ${label}`} onClose={close} wide>
      {loading && (
        <div className="state">
          <Spinner large />
          <p>Searching your sources…</p>
        </div>
      )}
      {error != null && <InlineError error={error} onRetry={() => play(ctx, settings)} />}
      {result && (
        <div className="stack">
          {streams.length === 0 && external.length === 0 && (
            <Empty icon={SearchX} title="No playable source found">
              <p>
                None of your sources has this title. Add your own files under Library, connect a Jellyfin server, or install an add-on under
                Plugins. The title page also shows where it is streaming.
              </p>
            </Empty>
          )}
          {streams.length > 0 && (
            <div className="source-list">
              {streams.map((s) => (
                <SourceRow
                  key={s.key}
                  s={s}
                  best={s.key === result.recommended}
                  onPlay={() => startWith(ctx, sources, s)}
                  onDownload={s.canDownload ? () => download(ctx, s).catch(() => {}) : undefined}
                />
              ))}
            </div>
          )}
          {external.length > 0 && (
            <>
              <div className="menu-head" style={{ paddingLeft: 0 }}>
                Opens outside Cinedrop
              </div>
              <div className="source-list">
                {external.map((s) => (
                  <SourceRow key={s.key} s={s} best={false} onPlay={() => {}} />
                ))}
              </div>
            </>
          )}
          {failed.length > 0 && (
            <p className="small faint">
              Not available right now: {failed.map((f) => `${f.providerName} (${f.error})`).join("; ")}
            </p>
          )}
        </div>
      )}
    </Modal>
  );
}
