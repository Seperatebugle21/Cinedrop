export function clock(sec?: number | null): string {
  if (sec == null || !isFinite(sec) || sec < 0) return "0:00";
  const s = Math.floor(sec % 60);
  const m = Math.floor((sec / 60) % 60);
  const h = Math.floor(sec / 3600);
  const ss = s.toString().padStart(2, "0");
  return h > 0 ? `${h}:${m.toString().padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

export function bytes(n?: number | null): string {
  if (n == null || !isFinite(n)) return "—";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = n;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 || i === 0 ? v.toFixed(0) : v.toFixed(1)} ${units[i]}`;
}

export function duration(sec?: number | null): string {
  if (sec == null || !isFinite(sec)) return "";
  if (sec < 60) return `${Math.ceil(sec)}s`;
  const m = Math.round(sec / 60);
  if (m < 60) return `${m} min`;
  return `${Math.floor(m / 60)}h ${m % 60}m`;
}

export function timeAgo(unix?: number | null): string {
  if (!unix) return "";
  const d = Date.now() / 1000 - unix;
  if (d < 60) return "just now";
  if (d < 3600) return `${Math.floor(d / 60)} min ago`;
  if (d < 86400) return `${Math.floor(d / 3600)} h ago`;
  if (d < 86400 * 30) return `${Math.floor(d / 86400)} days ago`;
  return new Date(unix * 1000).toLocaleDateString();
}

export function yearOf(y?: string | null): number | null {
  const n = y ? parseInt(y.slice(0, 4), 10) : NaN;
  return isNaN(n) ? null : n;
}

export function episodeCode(s?: number | null, e?: number | null) {
  if (s == null || e == null) return "";
  return `S${String(s).padStart(2, "0")}E${String(e).padStart(2, "0")}`;
}
