import { ChevronLeft, FileVideo, Folder, HardDrive } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { api, q } from "../api/client";
import { Modal } from "./Modal";
import { InlineError, Spinner } from "./States";

interface Listing {
  path: string | null;
  parent: string | null;
  entries: { name: string; path: string; file?: boolean }[];
}

export function FolderPicker({
  title,
  initial,
  onPick,
  onClose,
  files,
}: {
  title: string;
  initial?: string;
  onPick: (p: string) => void;
  onClose: () => void;
  /// Pick a video file instead of a folder.
  files?: boolean;
}) {
  const [path, setPath] = useState<string | null>(initial || null);
  const [typed, setTyped] = useState(path ?? "");
  useEffect(() => setTyped(path ?? ""), [path]);
  const list = useQuery({ queryKey: ["fs", path, !!files], queryFn: () => api.get<Listing>(`/api/fs/list${q({ path: path ?? "", files: files ? 1 : undefined })}`), retry: false });
  return (
    <Modal title={title} onClose={onClose}>
      <div className="flex" style={{ marginBottom: 12 }}>
        <button className="icon-btn sm" disabled={!path} onClick={() => setPath(list.data?.parent ?? null)} aria-label="Up">
          <ChevronLeft size={16} />
        </button>
        <input
          className="input mono"
          style={{ flex: 1 }}
          value={typed}
          placeholder="Places — or type a path and press Enter"
          aria-label="Folder path"
          onChange={(e) => setTyped(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && setPath(typed.trim() || null)}
        />
      </div>
      {list.isLoading && <Spinner />}
      {list.error && <InlineError error={list.error} onRetry={() => setPath(null)} />}
      <div style={{ maxHeight: 360, overflow: "auto" }}>
        {list.data?.entries.map((e) => (
          <button key={e.path} className="menu-item" onClick={() => (e.file ? onPick(e.path) : setPath(e.path))}>
            {e.file ? <FileVideo size={16} /> : path ? <Folder size={16} /> : <HardDrive size={16} />}
            <span className="ellipsis">{e.name}</span>
          </button>
        ))}
        {list.data && list.data.entries.length === 0 && <p className="faint small">No folders here.</p>}
      </div>
      <div className="flex" style={{ marginTop: 16, justifyContent: "flex-end" }}>
        <button className="btn quiet" onClick={onClose}>
          Cancel
        </button>
        {!files && (
          <button className="btn accent" disabled={!path} onClick={() => path && onPick(path)}>
            Use this folder
          </button>
        )}
      </div>
    </Modal>
  );
}
