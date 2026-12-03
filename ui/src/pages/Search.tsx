import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Clock, Search as SearchIcon, SearchX, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { api, img, poster, q } from "../api/client";
import { useSearch } from "../api/hooks";
import type { MetaPreview, PersonHit } from "../api/types";
import { Card, titleLink } from "../components/Card";
import { Row } from "../components/Row";
import { Empty, ErrorState, RowSkeleton } from "../components/States";

export function PersonCard({ p }: { p: PersonHit }) {
  const nav = useNavigate();
  return (
    <div className="person-card" tabIndex={0} data-focusable onClick={() => nav(`/person/${encodeURIComponent(p.id)}`)} onKeyDown={(e) => e.key === "Enter" && nav(`/person/${encodeURIComponent(p.id)}`)}>
      <div className="person-photo" style={p.photo ? { backgroundImage: `url("${img(p.photo)}")` } : undefined}>
        {!p.photo && p.name.slice(0, 1)}
      </div>
      <div className="card-name" style={{ marginTop: 0 }}>
        {p.name}
      </div>
      {p.knownFor && <div className="card-sub">{p.knownFor}</div>}
    </div>
  );
}

export function SearchPage() {
  const [params, setParams] = useSearchParams();
  const committed = params.get("q") ?? "";
  const [text, setText] = useState(committed);
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const [debounced, setDebounced] = useState(text);
  const input = useRef<HTMLInputElement>(null);
  const nav = useNavigate();
  const qc = useQueryClient();

  useEffect(() => input.current?.focus(), []);
  useEffect(() => setText(committed), [committed]);
  useEffect(() => {
    const t = setTimeout(() => setDebounced(text), 180);
    return () => clearTimeout(t);
  }, [text]);

  const suggestions = useQuery({
    queryKey: ["suggest", debounced],
    queryFn: ({ signal }) => api.get<MetaPreview[]>(`/api/suggest${q({ q: debounced })}`, signal),
    enabled: debounced.trim().length >= 2 && open,
    staleTime: 60_000,
  });
  const history = useQuery({ queryKey: ["search-history"], queryFn: () => api.get<string[]>("/api/search/history") });
  const results = useSearch(committed);

  const commit = (v: string) => {
    setOpen(false);
    setActive(-1);
    if (v.trim()) setParams({ q: v.trim() });
    setTimeout(() => qc.invalidateQueries({ queryKey: ["search-history"] }), 800);
  };
  const sugg = suggestions.data ?? [];
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setOpen(true);
      setActive((a) => Math.min(sugg.length - 1, a + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActive((a) => Math.max(-1, a - 1));
    } else if (e.key === "Enter") {
      if (active >= 0 && sugg[active]) nav(titleLink(sugg[active]));
      else commit(text);
    } else if (e.key === "Escape") setOpen(false);
  };

  const r = results.data;
  const nothing = r && !r.movies.length && !r.series.length && !r.people.length;
  return (
    <div style={{ paddingTop: 32 }}>
      <div className="section" style={{ marginTop: 0 }}>
        <h1 className="page-title sr-only">Search</h1>
        <div className="search-box">
          <SearchIcon size={20} />
          <input
            ref={input}
            value={text}
            placeholder="Movies, series, actors, directors…"
            aria-label="Search"
            onChange={(e) => {
              setText(e.target.value);
              setOpen(true);
              setActive(-1);
            }}
            onFocus={() => setOpen(true)}
            onBlur={() => setTimeout(() => setOpen(false), 150)}
            onKeyDown={onKey}
          />
          {open && text.trim().length >= 2 && sugg.length > 0 && (
            <div className="suggest" role="listbox">
              {sugg.map((m, i) => (
                <button key={m.id} className={`suggest-item ${i === active ? "active" : ""}`} onMouseDown={() => nav(titleLink(m))} role="option" aria-selected={i === active}>
                  {m.poster ? <img src={poster(m.poster, "small")} alt="" /> : <div className="thumb" />}
                  <div className="ellipsis">
                    <div style={{ fontWeight: 600 }}>{m.name}</div>
                    <div className="small faint">{[m.year, m.type === "series" ? "Series" : "Movie"].filter(Boolean).join(" · ")}</div>
                  </div>
                </button>
              ))}
            </div>
          )}
        </div>
        {!committed && (history.data?.length ?? 0) > 0 && (
          <div style={{ marginTop: 22 }}>
            <div className="flex" style={{ marginBottom: 10 }}>
              <span className="faint small" style={{ fontWeight: 650, textTransform: "uppercase", letterSpacing: ".06em" }}>
                Recent searches
              </span>
              <button
                className="btn quiet sm"
                onClick={async () => {
                  await api.del("/api/search/history");
                  history.refetch();
                }}
              >
                <X size={14} /> Clear
              </button>
            </div>
            <div className="chips">
              {history.data!.map((h) => (
                <button key={h} className="chip" onClick={() => commit(h)}>
                  <Clock size={12} style={{ marginRight: 6, verticalAlign: -1 }} />
                  {h}
                </button>
              ))}
            </div>
          </div>
        )}
      </div>

      {results.isLoading && committed && (
        <>
          <RowSkeleton />
          <RowSkeleton />
        </>
      )}
      {results.error && <ErrorState error={results.error} onRetry={() => results.refetch()} />}
      {r?.didYouMean && (
        <div className="section">
          <p className="muted">
            Showing results for <strong style={{ color: "var(--text)" }}>{r.didYouMean}</strong>. Search instead for{" "}
            <button style={{ textDecoration: "underline" }} onClick={() => setParams({ q: committed + " " })}>
              {committed}
            </button>
          </p>
        </div>
      )}
      {nothing && (
        <Empty icon={SearchX} title={`Nothing found for “${committed}”`}>
          <p>Check the spelling or try the original title.</p>
        </Empty>
      )}
      {r && r.movies.length > 0 && (
        <Row title={`Movies (${r.movies.length})`}>
          {r.movies.map((m) => (
            <Card key={m.id} item={m} />
          ))}
        </Row>
      )}
      {r && r.series.length > 0 && (
        <Row title={`Series (${r.series.length})`}>
          {r.series.map((m) => (
            <Card key={m.id} item={m} />
          ))}
        </Row>
      )}
      {r && r.people.length > 0 && (
        <Row title="People">
          {r.people.map((p) => (
            <PersonCard key={p.id} p={p} />
          ))}
        </Row>
      )}
    </div>
  );
}
