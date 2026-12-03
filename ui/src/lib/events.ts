import { useEffect } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { token } from "../api/client";
import type { CoreEvent, Download } from "../api/types";
import { toast } from "../store/toast";

/// Subscribe to the core's event stream and keep caches in sync.
export function useCoreEvents() {
  const qc = useQueryClient();
  useEffect(() => {
    let es: EventSource | null = null;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let closed = false;
    const connect = () => {
      es = new EventSource(`/api/events?t=${encodeURIComponent(token)}`);
      es.onmessage = (m) => {
        let ev: CoreEvent;
        try {
          ev = JSON.parse(m.data);
        } catch {
          return;
        }
        if (ev.type === "download") {
          const prev = qc.getQueryData<Download[]>(["downloads"]);
          const before = prev?.find((d) => d.id === ev.download.id);
          qc.setQueryData<Download[]>(["downloads"], (list) => {
            if (!list) return list;
            const i = list.findIndex((d) => d.id === ev.download.id);
            if (i === -1) return [ev.download, ...list];
            const next = list.slice();
            next[i] = ev.download;
            return next;
          });
          if (before && before.state !== ev.download.state) {
            if (ev.download.state === "completed") toast.success(`Downloaded ${ev.download.title}`);
            if (ev.download.state === "failed") toast.error(`Download failed: ${ev.download.error ?? ev.download.title}`);
            qc.invalidateQueries({ queryKey: ["home"] });
          }
        } else if (ev.type === "downloadRemoved") {
          qc.setQueryData<Download[]>(["downloads"], (list) => list?.filter((d) => d.id !== ev.id));
        } else if (ev.type === "libraryScan") {
          qc.setQueryData(["library-scan"], ev);
          if (!ev.running) {
            qc.invalidateQueries({ queryKey: ["library-roots"] });
            qc.invalidateQueries({ queryKey: ["library-items"] });
            qc.invalidateQueries({ queryKey: ["library-overview"] });
            if (ev.message) toast.info(ev.message);
          }
        } else if (ev.type === "notice") {
          (ev.level === "error" ? toast.error : toast.info)(ev.message);
        }
      };
      es.onerror = () => {
        es?.close();
        if (!closed) retry = setTimeout(connect, 3000);
      };
    };
    connect();
    return () => {
      closed = true;
      clearTimeout(retry);
      es?.close();
    };
  }, [qc]);
}
