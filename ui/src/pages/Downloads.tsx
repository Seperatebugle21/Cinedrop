import { useQuery } from "@tanstack/react-query";
import { Download as DownloadIcon, FolderOpen, Pause, Play, RotateCw, Trash2, X } from "lucide-react";
import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { api, errorMessage, img } from "../api/client";
import { useDownloads } from "../api/hooks";
import type { Download } from "../api/types";
import { titleLink } from "../components/Card";
import { Img } from "../components/Img";
import { Modal } from "../components/Modal";
import { Empty, ErrorState } from "../components/States";
import { bytes, duration, episodeCode, timeAgo } from "../lib/format";
import { playKnownFile } from "../lib/play";
import { toast } from "../store/toast";
import { openLocal } from "./Library";

async function act(id: string, action: string) {
  try {
    await api.post(`/api/downloads/${id}/${action}`);
  } catch (e) {
    toast.error(errorMessage(e));
  }
}

function Item({ d, onRemove }: { d: Download; onRemove: (d: Download) => void }) {
  const nav = useNavigate();
  const pct = d.bytesTotal ? (d.bytesDone / d.bytesTotal) * 100 : 0;
  const active = d.state === "downloading";
  const status = (() => {
    switch (d.state) {
      case "downloading":
        return [d.bytesTotal ? `${bytes(d.bytesDone)} of ${bytes(d.bytesTotal)}` : bytes(d.bytesDone), d.speed ? `${bytes(d.speed)}/s` : null, d.eta != null ? `${duration(d.eta)} left` : null]
          .filter(Boolean)
          .join(" · ");
      case "queued":
        return "Waiting…";
      case "paused":
        return `Paused · ${bytes(d.bytesDone)}${d.bytesTotal ? ` of ${bytes(d.bytesTotal)}` : ""}`;
      case "completed":
        return `${bytes(d.bytesTotal ?? d.bytesDone)} · ${d.quality ?? ""} · downloaded ${timeAgo(d.completedAt)}${d.fileExists ? "" : " · file missing"}`;
      case "failed":
        return d.error ?? "Failed";
      case "canceled":
        return "Canceled";
    }
  })();
  return (
    <div className="dl">
      <Img className="dl-poster" src={img(d.poster)} alt="" fallback={<div className="dl-poster" />} />
      <div className="dl-main">
        <div className="flex">
          <strong className="ellipsis" style={{ cursor: d.titleId ? "pointer" : undefined }} onClick={() => d.titleId && nav(titleLink({ id: d.titleId, type: d.kind === "episode" ? "series" : "movie" }))}>
            {d.title}
          </strong>
          {d.kind === "episode" && (
            <span className="faint ellipsis">
              {episodeCode(d.season, d.episode)}
              {d.subtitle ? ` · ${d.subtitle}` : ""}
            </span>
          )}
          {d.provider && <span className="badge">{d.provider}</span>}
        </div>
        {(active || d.state === "paused" || d.state === "queued") && (
          <div className="progress">
            <div style={{ width: `${pct}%`, transition: "width .5s" }} />
          </div>
        )}
        <div className={`small ${d.state === "failed" ? "" : "faint"}`} style={d.state === "failed" ? { color: "var(--bad)" } : undefined}>
          {status}
          {active && d.error ? ` · ${d.error}` : ""}
        </div>
      </div>
      {d.state === "completed" && d.fileExists && (
        <button
          className="btn sm primary"
          onClick={() =>
            d.titleId
              ? playKnownFile({ id: d.titleId, type: d.kind === "episode" ? "series" : "movie", name: d.title, poster: d.poster }, d.filePath, d.season, d.episode)
              : openLocal({ path: d.filePath })
          }
        >
          <Play size={14} fill="currentColor" /> Play
        </button>
      )}
      {d.state === "completed" && (
        <button className="icon-btn sm" title="Show in folder" aria-label="Show in folder" onClick={() => act(d.id, "reveal")}>
          <FolderOpen size={15} />
        </button>
      )}
      {active && (
        <button className="icon-btn sm" title="Pause" aria-label="Pause" onClick={() => act(d.id, "pause")}>
          <Pause size={15} />
        </button>
      )}
      {(d.state === "paused" || d.state === "queued") && d.state === "paused" && (
        <button className="icon-btn sm" title="Resume" aria-label="Resume" onClick={() => act(d.id, "resume")}>
          <Play size={15} />
        </button>
      )}
      {(d.state === "failed" || d.state === "canceled") && (
        <button className="icon-btn sm" title="Retry" aria-label="Retry" onClick={() => act(d.id, "retry")}>
          <RotateCw size={15} />
        </button>
      )}
      {(active || d.state === "queued" || d.state === "paused") && (
        <button className="icon-btn sm" title="Cancel" aria-label="Cancel" onClick={() => act(d.id, "cancel")}>
          <X size={15} />
        </button>
      )}
      {!active && (
        <button className="icon-btn sm" title="Remove" aria-label="Remove" onClick={() => onRemove(d)}>
          <Trash2 size={15} />
        </button>
      )}
    </div>
  );
}

const GROUPS = [
  { id: "active", label: "In progress" },
  { id: "movie", label: "Movies" },
  { id: "episode", label: "TV episodes" },
  { id: "other", label: "Other media" },
  { id: "problem", label: "Failed & canceled" },
] as const;

export function DownloadsPage() {
  const list = useDownloads();
  const storage = useQuery({
    queryKey: ["download-storage"],
    queryFn: () => api.get<{ folder: string; used: number; free?: number; total?: number }>("/api/downloads/storage"),
    refetchInterval: 30_000,
  });
  const [removing, setRemoving] = useState<Download | null>(null);
  const all = list.data ?? [];
  const groups: Record<string, Download[]> = {
    active: all.filter((d) => ["downloading", "queued", "paused"].includes(d.state)),
    movie: all.filter((d) => d.state === "completed" && d.kind === "movie"),
    episode: all.filter((d) => d.state === "completed" && d.kind === "episode").sort((a, b) => a.title.localeCompare(b.title) || (a.season ?? 0) - (b.season ?? 0) || (a.episode ?? 0) - (b.episode ?? 0)),
    other: all.filter((d) => d.state === "completed" && d.kind === "other"),
    problem: all.filter((d) => d.state === "failed" || d.state === "canceled"),
  };
  const s = storage.data;
  const usedPct = s?.total ? ((s.total - (s.free ?? 0)) / s.total) * 100 : 0;
  const oursPct = s?.total ? (s.used / s.total) * 100 : 0;
  const remove = async (deleteFile: boolean) => {
    if (!removing) return;
    try {
      await api.del(`/api/downloads/${removing.id}?deleteFile=${deleteFile}`);
      list.refetch();
      storage.refetch();
    } catch (e) {
      toast.error(errorMessage(e));
    }
    setRemoving(null);
  };
  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1 className="page-title">Downloads</h1>
          <p className="page-sub">Watch offline. Only sources that allow downloading can be saved.</p>
        </div>
      </div>
      {s && (
        <div className="panel" style={{ marginBottom: 24 }}>
          <div className="flex" style={{ marginBottom: 10 }}>
            <strong>Storage</strong>
            <span className="faint small mono ellipsis" style={{ flex: 1 }}>
              {s.folder}
            </span>
            <span className="small muted">
              {bytes(s.used)} used by Cinedrop{s.free != null ? ` · ${bytes(s.free)} free` : ""}
            </span>
          </div>
          {s.total ? (
            <div className="meter" aria-label="Disk usage">
              <div style={{ width: `${oursPct}%` }} />
              <div style={{ width: `${Math.max(0, usedPct - oursPct)}%`, background: "var(--surface-3)", filter: "brightness(1.6)" }} />
            </div>
          ) : null}
        </div>
      )}
      {list.error && <ErrorState error={list.error} onRetry={() => list.refetch()} />}
      {list.data && all.length === 0 && (
        <Empty icon={DownloadIcon} title="No downloads yet">
          <p>Open a title, choose “Sources”, and use the download button on any source that allows it — for example the free public-domain films under Discover.</p>
        </Empty>
      )}
      {GROUPS.map((g) =>
        groups[g.id].length ? (
          <section key={g.id} style={{ marginBottom: 30 }}>
            <h2 className="section-title">
              {g.label} <span className="faint">({groups[g.id].length})</span>
            </h2>
            {groups[g.id].map((d) => (
              <Item key={d.id} d={d} onRemove={setRemoving} />
            ))}
          </section>
        ) : null,
      )}
      {removing && (
        <Modal title={`Remove “${removing.title}”?`} onClose={() => setRemoving(null)}>
          <p className="muted" style={{ marginBottom: 18 }}>
            {removing.state === "completed" ? "Keep the video file on disk, or delete it too?" : "Remove this entry from the list."}
          </p>
          <div className="flex" style={{ justifyContent: "flex-end" }}>
            <button className="btn quiet" onClick={() => setRemoving(null)}>
              Cancel
            </button>
            <button className="btn" onClick={() => remove(false)}>
              {removing.state === "completed" ? "Keep file" : "Remove"}
            </button>
            {removing.state === "completed" && (
              <button className="btn danger" onClick={() => remove(true)}>
                <Trash2 size={15} /> Delete file
              </button>
            )}
          </div>
        </Modal>
      )}
    </div>
  );
}
