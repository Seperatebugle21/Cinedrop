import { Star } from "lucide-react";
import { useNavigate } from "react-router-dom";
import { poster } from "../api/client";
import type { MetaPreview } from "../api/types";
import { Img } from "./Img";

export function titleLink(m: Pick<MetaPreview, "id" | "type">) {
  return `/title/${m.type}/${encodeURIComponent(m.id)}`;
}

export function Card({ item, sub, progress }: { item: MetaPreview; sub?: string; progress?: number }) {
  const nav = useNavigate();
  const open = () => nav(titleLink(item));
  return (
    <div
      className="card"
      tabIndex={0}
      role="link"
      aria-label={item.name}
      data-focusable
      onClick={open}
      onKeyDown={(e) => e.key === "Enter" && open()}
    >
      <div className="card-art">
        <Img src={poster(item.poster)} alt={item.name} fallback={<div className="card-fallback">{item.name}</div>} />
        {item.rating && Number(item.rating) > 0 && (
          <div className="card-rating">
            <Star size={11} fill="currentColor" /> {item.rating}
          </div>
        )}
        <div className="card-overlay" />
        {progress != null && progress > 0 && (
          <div className="progress">
            <div style={{ width: `${Math.min(100, progress * 100)}%` }} />
          </div>
        )}
      </div>
      <div className="card-name">{item.name}</div>
      <div className="card-sub">{sub ?? [item.year?.slice(0, 4), item.type === "series" ? "Series" : null].filter(Boolean).join(" · ")}</div>
    </div>
  );
}
