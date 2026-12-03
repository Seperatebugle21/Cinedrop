import { Bookmark, BookmarkCheck, Info, Play, Star } from "lucide-react";
import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { backdrop, img } from "../api/client";
import { useSettings, useTitleState, useToggleList } from "../api/hooks";
import type { MetaPreview } from "../api/types";
import { play } from "../lib/play";
import { titleLink } from "./Card";

export function Hero({ items }: { items: MetaPreview[] }) {
  const [i, setI] = useState(0);
  const [paused, setPaused] = useState(false);
  const [badLogos, setBadLogos] = useState<Set<string>>(() => new Set());
  const nav = useNavigate();
  const settings = useSettings().data;
  const item = items[i % Math.max(1, items.length)];
  const state = useTitleState(item?.id ?? "");
  const toggle = useToggleList("watchlist");

  useEffect(() => {
    if (paused || items.length < 2) return;
    const t = setTimeout(() => setI((n) => (n + 1) % items.length), 9000);
    return () => clearTimeout(t);
  }, [i, paused, items.length]);

  if (!item) return null;
  const inList = state.data?.watchlist ?? false;
  return (
    <div className="hero" onMouseEnter={() => setPaused(true)} onMouseLeave={() => setPaused(false)}>
      <div key={item.id} className="hero-bg" style={{ backgroundImage: `url("${backdrop(item.background)}")` }} />
      <div className="hero-content" key={`c-${item.id}`}>
        {item.logo && !badLogos.has(item.id) ? (
          <img className="hero-logo" src={img(item.logo)} alt={item.name} onError={() => setBadLogos((s) => new Set(s).add(item.id))} />
        ) : (
          <h1 className="hero-title">{item.name}</h1>
        )}
        <div className="hero-meta">
          {item.rating && (
            <span className="rating">
              <Star size={14} fill="currentColor" /> {item.rating}
            </span>
          )}
          {item.year && <span>{item.year}</span>}
          {item.runtime && <span className="dot-sep" />}
          {item.runtime && <span>{item.runtime}</span>}
          {item.genres?.slice(0, 3).map((g) => (
            <span key={g} className="badge">
              {g}
            </span>
          ))}
          <span className="badge">{item.type === "series" ? "Series" : "Movie"}</span>
        </div>
        <p className="hero-desc">{item.description}</p>
        <div className="hero-actions">
          <button
            className="btn primary lg"
            onClick={() => (item.type === "series" ? nav(titleLink(item)) : play({ title: item }, settings))}
          >
            <Play size={18} fill="currentColor" /> {item.type === "series" ? "Episodes" : "Play"}
          </button>
          <button className="btn ghost lg" onClick={() => nav(titleLink(item))}>
            <Info size={18} /> More info
          </button>
          <button
            className={`icon-btn ${inList ? "active" : ""}`}
            style={{ width: 48, height: 48 }}
            aria-label={inList ? "Remove from watchlist" : "Add to watchlist"}
            title={inList ? "In your watchlist" : "Add to watchlist"}
            onClick={() => toggle.mutate({ title: item, on: !inList })}
          >
            {inList ? <BookmarkCheck size={20} /> : <Bookmark size={20} />}
          </button>
        </div>
      </div>
      <div className="hero-dots">
        {items.map((m, n) => (
          <button key={m.id} className={`hero-dot ${n === i ? "active" : ""}`} onClick={() => setI(n)} aria-label={`Show ${m.name}`} />
        ))}
      </div>
    </div>
  );
}
