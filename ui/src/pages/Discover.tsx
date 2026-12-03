import { useInfiniteQuery } from "@tanstack/react-query";
import { Landmark, Search } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { api, q } from "../api/client";
import { useBootstrap, useCatalog } from "../api/hooks";
import type { MetaPreview } from "../api/types";
import { Card } from "../components/Card";
import { Row } from "../components/Row";
import { ErrorState, GridSkeleton, RowSkeleton, Spinner } from "../components/States";

function GenreRow({ genre }: { genre: string }) {
  const movies = useCatalog("movie", "trending", genre);
  if (movies.isLoading) return <RowSkeleton />;
  if (!movies.data?.length) return null;
  return (
    <Row title={genre} more={`/movies?genre=${encodeURIComponent(genre)}`}>
      {movies.data.map((m) => (
        <Card key={m.id} item={m} />
      ))}
    </Row>
  );
}

const ARCHIVE_GENRES = ["", "Comedy", "Drama", "Horror", "Film Noir", "Western", "Sci-Fi", "Silent", "Documentary", "Animation", "Crime", "Romance"];

/// Public-domain films that play right away (Internet Archive).
function FreeToWatch() {
  const [genre, setGenre] = useState("");
  const [sort, setSort] = useState("popular");
  const [text, setText] = useState("");
  const [query, setQuery] = useState("");
  useEffect(() => {
    const t = setTimeout(() => setQuery(text.trim()), 400);
    return () => clearTimeout(t);
  }, [text]);
  const list = useInfiniteQuery({
    queryKey: ["archive", genre, sort, query],
    queryFn: ({ pageParam }) => api.get<{ total: number; items: MetaPreview[] }>(`/api/archive${q({ genre, sort, q: query, page: pageParam })}`),
    initialPageParam: 1,
    getNextPageParam: (last, pages) => (last.items.length >= 30 ? pages.length + 1 : undefined),
    staleTime: 3600_000,
  });
  const sentinel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = sentinel.current;
    if (!el) return;
    const io = new IntersectionObserver((e) => {
      if (e[0].isIntersecting && list.hasNextPage && !list.isFetchingNextPage) list.fetchNextPage();
    }, { rootMargin: "800px" });
    io.observe(el);
    return () => io.disconnect();
  }, [list]);
  const seen = new Set<string>();
  const items = (list.data?.pages.flatMap((p) => p.items) ?? []).filter((m) => !seen.has(m.id) && seen.add(m.id));
  const total = list.data?.pages[0]?.total;
  return (
    <div>
      <div className="notice" style={{ marginBottom: 20 }}>
        <Landmark size={20} style={{ flex: "none", marginTop: 2 }} />
        <div>
          <strong style={{ color: "var(--text)" }}>Public-domain cinema from the Internet Archive</strong>
          <div>
            {total ? `${total.toLocaleString()} films` : "Thousands of films"} that are in the public domain or under a Creative Commons licence — free to
            stream and to download.
          </div>
        </div>
      </div>
      <div className="flex wrap" style={{ marginBottom: 22 }}>
        <div className="search-box" style={{ flex: "1 1 280px", maxWidth: 360 }}>
          <Search size={18} style={{ top: 11 }} />
          <input style={{ height: 40, fontSize: 14, paddingLeft: 44 }} placeholder="Search classics…" value={text} onChange={(e) => setText(e.target.value)} />
        </div>
        <select className="select" value={sort} onChange={(e) => setSort(e.target.value)} aria-label="Sort">
          <option value="popular">Most watched</option>
          <option value="newest">Newest</option>
          <option value="oldest">Oldest</option>
          <option value="title">A–Z</option>
        </select>
        <div className="chips">
          {ARCHIVE_GENRES.map((g) => (
            <button key={g || "all"} className={`chip ${genre === g ? "active" : ""}`} onClick={() => setGenre(g)}>
              {g || "All"}
            </button>
          ))}
        </div>
      </div>
      {list.error && <ErrorState error={list.error} onRetry={() => list.refetch()} />}
      {list.isLoading && <GridSkeleton />}
      <div className="grid">
        {items.map((m) => (
          <Card key={m.id} item={m} sub={[m.year, "Free"].filter(Boolean).join(" · ")} />
        ))}
      </div>
      {list.data && items.length === 0 && <p className="muted">No films match.</p>}
      <div ref={sentinel} style={{ height: 40, display: "grid", placeItems: "center", marginTop: 20 }}>
        {list.isFetchingNextPage && <Spinner />}
      </div>
    </div>
  );
}

export function DiscoverPage() {
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") ?? "genres";
  const genres = useBootstrap().data?.genres ?? [];
  if (!genres.length && tab === "genres") return <div className="page"><GridSkeleton /></div>;
  return (
    <div className={tab === "genres" ? "" : "page"} style={tab === "genres" ? { paddingTop: 32 } : undefined}>
      <div className={tab === "genres" ? "section" : ""} style={tab === "genres" ? { marginTop: 0 } : undefined}>
        <h1 className="page-title">Discover</h1>
        <div className="tabs" style={{ marginTop: 16 }}>
          <button className={`tab ${tab === "genres" ? "active" : ""}`} onClick={() => setParams({ tab: "genres" })}>
            By genre
          </button>
          <button className={`tab ${tab === "free" ? "active" : ""}`} onClick={() => setParams({ tab: "free" })}>
            Free to watch
          </button>
        </div>
      </div>
      {tab === "free" ? <FreeToWatch /> : genres.map((g) => <GenreRow key={g} genre={g} />)}
    </div>
  );
}

export { ErrorState };
