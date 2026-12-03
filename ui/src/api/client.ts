// Thin client for the Cinedrop core. The token is injected into index.html by
// the core (or by Vite in development).

export const token: string =
  document.querySelector<HTMLMetaElement>('meta[name="cinedrop-token"]')?.content ?? "";

export class ApiError extends Error {
  constructor(
    message: string,
    public code: string,
    public status: number,
    public retryable: boolean,
  ) {
    super(message);
  }
}

const TIMEOUT_MS = 45_000;

async function request<T>(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(new DOMException("timeout", "TimeoutError")), TIMEOUT_MS);
  signal?.addEventListener("abort", () => ctl.abort(signal.reason));
  let res: Response;
  try {
    res = await fetch(path, {
      method,
      headers: {
        "X-Cinedrop-Token": token,
        ...(body !== undefined ? { "Content-Type": "application/json" } : {}),
      },
      body: body !== undefined ? JSON.stringify(body) : undefined,
      signal: ctl.signal,
    });
  } catch (e) {
    if (signal?.aborted) throw e;
    const timeout = (e as Error)?.name === "TimeoutError" || ctl.signal.reason?.name === "TimeoutError";
    throw new ApiError(
      timeout ? "This is taking too long. Check your connection and try again." : "Cinedrop's core is not responding.",
      "network",
      0,
      true,
    );
  } finally {
    clearTimeout(timer);
  }
  if (!res.ok) {
    let msg = `Request failed (${res.status})`;
    let code = "http";
    let retryable = res.status >= 500;
    try {
      const j = await res.json();
      if (j?.error) {
        msg = j.error.message;
        code = j.error.code;
        retryable = j.error.retryable;
      }
    } catch {
      /* not JSON */
    }
    throw new ApiError(msg, code, res.status, retryable);
  }
  const text = await res.text();
  return (text ? JSON.parse(text) : null) as T;
}

export const api = {
  get: <T>(path: string, signal?: AbortSignal) => request<T>("GET", path, undefined, signal),
  post: <T>(path: string, body?: unknown) => request<T>("POST", path, body ?? {}),
  put: <T>(path: string, body?: unknown) => request<T>("PUT", path, body),
  patch: <T>(path: string, body?: unknown) => request<T>("PATCH", path, body),
  del: <T>(path: string) => request<T>("DELETE", path),
};

export const q = (params: Record<string, string | number | boolean | undefined | null>) => {
  const s = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== "") s.set(k, String(v));
  const out = s.toString();
  return out ? `?${out}` : "";
};

/// Route artwork through the core's disk cache.
export function img(url?: string | null): string | undefined {
  if (!url) return undefined;
  if (url.startsWith("/") || url.startsWith("data:")) return url;
  return `/img?u=${encodeURIComponent(url)}&t=${encodeURIComponent(token)}`;
}

/// Higher-resolution artwork where the CDN supports it.
export function poster(url?: string | null, size: "small" | "medium" | "large" = "medium") {
  if (!url) return undefined;
  return img(url.replace("/poster/small/", `/poster/${size}/`).replace("/w342/", size === "large" ? "/w780/" : "/w342/"));
}

export function backdrop(url?: string | null) {
  if (!url) return undefined;
  return img(url.replace("/background/medium/", "/background/large/").replace("/w1280/", "/original/"));
}

export function errorMessage(e: unknown): string {
  if (e instanceof ApiError) return e.message;
  if (e instanceof Error) return e.message;
  return String(e);
}
