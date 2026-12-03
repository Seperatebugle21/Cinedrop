import { useInfiniteQuery } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { useSearchParams } from "react-router-dom";
import { api, q } from "../api/client";
import { useBootstrap } from "../api/hooks";
import type { MediaType, MetaPreview } from "../api/types";
import { Card } from "../components/Card";
import { ErrorState, GridSkeleton, Spinner } from "../components/States";

const LISTS = [
  { id: "trending", label: "Trending" },
  { id: "popular", label: "Popular" },
  { id: "top_rated", label: "Top rated" },
];

/// Infinite grid of a catalogue (Movies / Series pages).
export function BrowsePage({ type }: { type: MediaType }) {
  const [params, setParams] = useSearchParams();
  const list = params.get("list") ?? "trending";
  const genre = params.get("genre") ?? "";
  const genres = useBootstrap().data?.genres ?? [];
  const query = useInfiniteQuery({
    queryKey: ["browse", type, list, genre],
    queryFn: ({ pageParam }) => api.get<MetaPreview[]>(`/api/catalog${q({ type, list, genre, skip: pageParam })}`),
    initialPageParam: 0,
    getNextPageParam: (last, pages) => (last.length >= 20 ? pages.reduce((n, p) => n + p.length, 0) : undefined),
    staleTime: 30 * 60_000,
  });
  const sentinel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = sentinel.current;
    if (!el) return;
    const io = new IntersectionObserver((e) => {
      if (e[0].isIntersecting && query.hasNextPage && !query.isFetchingNextPage) query.fetchNextPage();
    }, { rootMargin: "800px" });
    io.observe(el);
    return () => io.disconnect();
  }, [query]);
  const set = (k: string, v: string) => {
    const p = new URLSearchParams(params);
    if (v) p.set(k, v);
    else p.delete(k);
    setParams(p, { replace: true });
  };
  const seen = new Set<string>();
  const items = (query.data?.pages.flat() ?? []).filter((m) => !seen.has(m.id) && seen.add(m.id));
  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1 className="page-title">{type === "movie" ? "Movies" : "Series"}</h1>
          <p className="page-sub">{type === "movie" ? "Every film, from the newest releases to the classics." : "Shows, docuseries and miniseries."}</p>
        </div>
        <div className="chips">
          {LISTS.map((l) => (
            <button key={l.id} className={`chip ${list === l.id ? "active" : ""}`} onClick={() => set("list", l.id)}>
              {l.label}
            </button>
          ))}
        </div>
      </div>
      <div className="chips" style={{ marginBottom: 26 }}>
        <button className={`chip ${!genre ? "active" : ""}`} onClick={() => set("genre", "")}>
          All genres
        </button>
        {genres.map((g) => (
          <button key={g} className={`chip ${genre === g ? "active" : ""}`} onClick={() => set("genre", g)}>
            {g}
          </button>
        ))}
      </div>
      {query.error && <ErrorState error={query.error} onRetry={() => query.refetch()} />}
      {query.isLoading && <GridSkeleton />}
      <div className="grid">
        {items.map((m) => (
          <Card key={m.id} item={m} />
        ))}
      </div>
      <div ref={sentinel} style={{ height: 40, display: "grid", placeItems: "center", marginTop: 20 }}>
        {query.isFetchingNextPage && <Spinner />}
      </div>
    </div>
  );
}
