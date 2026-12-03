import { useQuery, useQueryClient } from "@tanstack/react-query";
import { FileVideo, Folder, FolderPlus, Library as LibraryIcon, Link2, Pencil, Play, RefreshCw, Trash2 } from "lucide-react";
import { useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { api, errorMessage } from "../api/client";
import { useCollections, useLibraryItems, useLibraryOverview, useLibraryRoots } from "../api/hooks";
import type { LibraryItem, MetaPreview, PlaybackSession } from "../api/types";
import { Card, titleLink } from "../components/Card";
import { FolderPicker } from "../components/FolderPicker";
import { Modal } from "../components/Modal";
import { Row } from "../components/Row";
import { Empty, ErrorState, GridSkeleton, Spinner } from "../components/States";
import { clientCaps } from "../lib/caps";
import { playKnownFile } from "../lib/play";
import { bytes, episodeCode, timeAgo } from "../lib/format";
import { usePlayer } from "../store/player";
import { toast } from "../store/toast";

export async function openLocal(body: { path?: string; url?: string }) {
  try {
    const session = await api.post<PlaybackSession>("/api/playback/open", { ...body, caps: clientCaps() });
    usePlayer.getState().playOpen({ session });
  } catch (e) {
    toast.error(errorMessage(e));
  }
}

function Overview() {
  const o = useLibraryOverview();
  if (o.error) return <ErrorState error={o.error} onRetry={() => o.refetch()} />;
  if (!o.data) return <GridSkeleton count={8} />;
  const d = o.data;
  const rows: [string, MetaPreview[]][] = [
    ["Continue watching", d.continueWatching.map((c) => c.title)],
    ["Favorites", d.favorites],
    ["Watchlist", d.watchlist],
    ["Recently added", d.recentlyAdded],
    ["Watched", d.watched],
    ["History", d.history],
  ];
  const any = rows.some(([, v]) => v.length);
  if (!any)
    return (
      <Empty icon={LibraryIcon} title="Your library is empty">
        <p>Titles you watch, save or favourite appear here. Add your own movie folders under the Folders tab.</p>
      </Empty>
    );
  return (
    <div style={{ margin: "0 -44px" }}>
      {rows.map(([title, items]) =>
        items.length ? (
          <Row key={title} title={title}>
            {items.map((m) => (
              <Card key={m.id} item={m} />
            ))}
          </Row>
        ) : null,
      )}
    </div>
  );
}

function Collections() {
  const cols = useCollections();
  const qc = useQueryClient();
  const [editing, setEditing] = useState<{ id?: number; name: string; description: string } | null>(null);
  const save = async () => {
    if (!editing) return;
    try {
      if (editing.id) await api.patch(`/api/collections/${editing.id}`, { name: editing.name, description: editing.description || null });
      else await api.post("/api/collections", { name: editing.name, description: editing.description || null });
      setEditing(null);
      qc.invalidateQueries({ queryKey: ["collections"] });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };
  const remove = async (id: number) => {
    await api.del(`/api/collections/${id}`);
    qc.invalidateQueries({ queryKey: ["collections"] });
  };
  return (
    <div>
      <button className="btn accent" style={{ marginBottom: 20 }} onClick={() => setEditing({ name: "", description: "" })}>
        <FolderPlus size={16} /> New collection
      </button>
      {cols.error && <ErrorState error={cols.error} onRetry={() => cols.refetch()} />}
      {cols.data?.length === 0 && (
        <Empty icon={Folder} title="No collections yet">
          <p>Group titles your way — “Sunday classics”, “Watch with the kids”… Use the + button on any title to add it.</p>
        </Empty>
      )}
      <div style={{ margin: "0 -44px" }}>
        {cols.data?.map((c) => (
          <section key={c.id} className="row">
            <div className="row-head">
              <div>
                <h2 className="row-title">{c.name}</h2>
                {c.description && <div className="small faint">{c.description}</div>}
              </div>
              <div className="flex">
                <button className="btn sm quiet" onClick={() => setEditing({ id: c.id, name: c.name, description: c.description ?? "" })}>
                  <Pencil size={14} /> Edit
                </button>
                <button className="btn sm quiet" onClick={() => remove(c.id)}>
                  <Trash2 size={14} /> Delete
                </button>
              </div>
            </div>
            <div className="row-track">
              {c.items.map((m) => (
                <Card key={m.id} item={m} />
              ))}
              {c.items.length === 0 && <p className="muted">Empty — add titles with the + button on a title page.</p>}
            </div>
          </section>
        ))}
      </div>
      {editing && (
        <Modal title={editing.id ? "Edit collection" : "New collection"} onClose={() => setEditing(null)}>
          <div className="stack">
            <input className="input" autoFocus placeholder="Name" value={editing.name} onChange={(e) => setEditing({ ...editing, name: e.target.value })} />
            <input className="input" placeholder="Description (optional)" value={editing.description} onChange={(e) => setEditing({ ...editing, description: e.target.value })} />
            <div className="flex" style={{ justifyContent: "flex-end" }}>
              <button className="btn quiet" onClick={() => setEditing(null)}>
                Cancel
              </button>
              <button className="btn accent" onClick={save} disabled={!editing.name.trim()}>
                Save
              </button>
            </div>
          </div>
        </Modal>
      )}
    </div>
  );
}

function ItemRow({ it }: { it: LibraryItem }) {
  const nav = useNavigate();
  const name = it.matchName ?? it.parsedTitle;
  return (
    <div className="dl">
      <FileVideo size={22} className="faint" />
      <div className="dl-main">
        <div className="flex">
          <strong className="ellipsis">
            {name}
            {it.season != null && ` · ${episodeCode(it.season, it.episode)}`}
          </strong>
          {it.year && <span className="faint">{it.year}</span>}
          {!it.titleId && <span className="badge">Not matched</span>}
        </div>
        <div className="small faint ellipsis mono" title={it.path}>
          {it.path}
        </div>
      </div>
      <span className="faint small">{bytes(it.size)}</span>
      {it.titleId && (
        <button className="btn sm quiet" onClick={() => nav(titleLink({ id: it.titleId!, type: it.kind === "episode" ? "series" : "movie" }))}>
          Details
        </button>
      )}
      <button
        className="btn sm primary"
        onClick={() =>
          it.titleId
            ? playKnownFile({ id: it.titleId, type: it.kind === "episode" ? "series" : "movie", name: name, poster: it.poster }, it.path, it.season, it.episode)
            : openLocal({ path: it.path })
        }
      >
        <Play size={14} fill="currentColor" /> Play
      </button>
    </div>
  );
}

function Folders() {
  const roots = useLibraryRoots();
  const items = useLibraryItems();
  const scan = useQuery<{ running: boolean; scanned: number; matched: number }>({ queryKey: ["library-scan"], queryFn: () => null as never, enabled: false });
  const qc = useQueryClient();
  const [picker, setPicker] = useState(false);
  const [filePicker, setFilePicker] = useState(false);
  const [link, setLink] = useState("");
  const [filter, setFilter] = useState<"all" | "movie" | "episode" | "other">("all");
  const add = async (path: string) => {
    setPicker(false);
    try {
      await api.post("/api/library/roots", { path });
      toast.info("Folder added. Scanning…");
      qc.invalidateQueries({ queryKey: ["library-roots"] });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };
  const remove = async (path: string) => {
    await api.del(`/api/library/roots?path=${encodeURIComponent(path)}`);
    qc.invalidateQueries({ queryKey: ["library-roots"] });
    qc.invalidateQueries({ queryKey: ["library-items"] });
  };
  const scanning = scan.data?.running || roots.data?.scanning;
  const list = (items.data ?? []).filter((i) => filter === "all" || i.kind === filter);
  return (
    <div className="stack" style={{ gap: 20 }}>
      <div className="panel">
        <div className="flex" style={{ marginBottom: 12 }}>
          <div style={{ flex: 1 }}>
            <div className="panel-title">Watched folders</div>
            <div className="small faint">Cinedrop scans these for movies and episodes and matches them to the catalogue.</div>
          </div>
          <button className="btn sm" onClick={() => api.post("/api/library/scan").then(() => qc.invalidateQueries({ queryKey: ["library-roots"] }))} disabled={!!scanning}>
            {scanning ? <Spinner /> : <RefreshCw size={14} />} {scanning ? `Scanning… ${scan.data?.scanned ?? ""}` : "Rescan"}
          </button>
          <button className="btn sm accent" onClick={() => setPicker(true)}>
            <FolderPlus size={14} /> Add folder
          </button>
        </div>
        {roots.data?.roots.map((r) => (
          <div key={r.path} className="setting-row">
            <Folder size={18} className="faint" />
            <div className="label">
              <strong className="mono">{r.path}</strong>
              <span>
                {r.exists ? `${r.items} files` : "Folder not found"} · {r.lastScan ? `scanned ${timeAgo(r.lastScan)}` : "not scanned yet"}
              </span>
            </div>
            <button className="btn sm quiet" onClick={() => remove(r.path)}>
              <Trash2 size={14} /> Remove
            </button>
          </div>
        ))}
        {roots.data?.roots.length === 0 && <p className="muted">No folders yet.</p>}
      </div>

      <div className="panel">
        <div className="panel-title">Play something directly</div>
        <div className="flex wrap" style={{ marginTop: 10 }}>
          <button className="btn sm" onClick={() => setFilePicker(true)}>
            <FileVideo size={14} /> Open a file…
          </button>
          <input className="input" style={{ flex: 1, minWidth: 240 }} placeholder="Or paste a video link (https://…)" value={link} onChange={(e) => setLink(e.target.value)} />
          <button className="btn sm" disabled={!/^https?:\/\//.test(link)} onClick={() => openLocal({ url: link })}>
            <Link2 size={14} /> Play link
          </button>
        </div>
      </div>

      {(items.data?.length ?? 0) > 0 && (
        <div>
          <div className="chips" style={{ marginBottom: 14 }}>
            {(["all", "movie", "episode", "other"] as const).map((f) => (
              <button key={f} className={`chip ${filter === f ? "active" : ""}`} onClick={() => setFilter(f)}>
                {{ all: "All files", movie: "Movies", episode: "TV episodes", other: "Other media" }[f]}
              </button>
            ))}
          </div>
          {list.map((it) => (
            <ItemRow key={it.path} it={it} />
          ))}
        </div>
      )}
      {picker && <FolderPicker title="Add a folder to your library" onPick={add} onClose={() => setPicker(false)} />}
      {filePicker && (
        <FolderPicker
          files
          title="Open a video file"
          onPick={(p) => {
            setFilePicker(false);
            openLocal({ path: p });
          }}
          onClose={() => setFilePicker(false)}
        />
      )}
    </div>
  );
}

export function LibraryPage() {
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") ?? "overview";
  const tabs = [
    ["overview", "Overview"],
    ["collections", "Collections"],
    ["folders", "Folders"],
  ];
  return (
    <div className="page">
      <h1 className="page-title">Library</h1>
      <div className="tabs" style={{ marginTop: 16 }}>
        {tabs.map(([id, label]) => (
          <button key={id} className={`tab ${tab === id || (id === "overview" && tab === "history") ? "active" : ""}`} onClick={() => setParams({ tab: id })}>
            {label}
          </button>
        ))}
      </div>
      {tab === "collections" ? <Collections /> : tab === "folders" ? <Folders /> : <Overview />}
    </div>
  );
}
