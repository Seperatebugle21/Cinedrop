import { Play } from "lucide-react";
import { useNavigate } from "react-router-dom";
import { useHome, useSettings } from "../api/hooks";
import type { ContinueItem } from "../api/types";
import { Card, titleLink } from "../components/Card";
import { Hero } from "../components/Hero";
import { Img } from "../components/Img";
import { Row } from "../components/Row";
import { ErrorState, RowSkeleton } from "../components/States";
import { backdrop, img } from "../api/client";
import { clock, episodeCode } from "../lib/format";
import { play } from "../lib/play";
import { api } from "../api/client";
import type { MetaDetail } from "../api/types";

function ContinueCard({ item }: { item: ContinueItem }) {
  const nav = useNavigate();
  const settings = useSettings().data;
  const p = item.progress;
  const isEp = p.season != null && p.episode != null;
  const resume = async () => {
    if (!isEp) return play({ title: item.title }, settings);
    // Finished episode → continue with the next one.
    const meta = await api.get<MetaDetail>(`/api/meta/series/${encodeURIComponent(item.title.id)}`).catch(() => null);
    const eps = meta?.episodes.filter((e) => e.season > 0) ?? [];
    let idx = eps.findIndex((e) => e.season === p.season && e.episode === p.episode);
    if (p.completed && idx >= 0 && idx + 1 < eps.length) idx += 1;
    const ep = eps[idx];
    if (!ep) return nav(titleLink(item.title));
    play({ title: item.title, episode: ep, episodes: eps }, settings);
  };
  const fraction = p.duration > 0 ? p.position / p.duration : 0;
  const sub = isEp
    ? `${p.completed ? "Next after " : ""}${episodeCode(p.season, p.episode)}`
    : `${clock(Math.max(0, p.duration - p.position))} left`;
  return (
    <div className="card wide" tabIndex={0} data-focusable onClick={resume} onKeyDown={(e) => e.key === "Enter" && resume()}>
      <div className="card-art">
        <Img src={backdrop(item.title.background) ?? img(item.title.poster)} alt={item.title.name} fallback={<div className="card-fallback">{item.title.name}</div>} />
        <div className="card-overlay" style={{ opacity: 1, alignItems: "center", justifyContent: "center" }}>
          <Play size={34} fill="#fff" />
        </div>
        {!p.completed && (
          <div className="progress">
            <div style={{ width: `${fraction * 100}%` }} />
          </div>
        )}
      </div>
      <div className="card-name">{item.title.name}</div>
      <div className="card-sub">{sub}</div>
    </div>
  );
}

export function HomePage() {
  const home = useHome();
  if (home.error) return <ErrorState error={home.error} onRetry={() => home.refetch()} title="Couldn't load your home screen" />;
  if (!home.data)
    return (
      <div>
        <div className="hero skeleton" style={{ borderRadius: 0 }} />
        <div className="rows">
          <RowSkeleton />
          <RowSkeleton />
        </div>
      </div>
    );
  const d = home.data;
  return (
    <div>
      <Hero items={d.hero} />
      <div className="rows" style={d.hero.length === 0 ? { marginTop: 32 } : undefined}>
        {d.continueWatching.length > 0 && (
          <Row title="Continue Watching" more="/library">
            {d.continueWatching.map((c) => (
              <ContinueCard key={c.progress.videoId} item={c} />
            ))}
          </Row>
        )}
        {d.sections.map((s) => (
          <Row key={s.id} title={s.title} more={s.more}>
            {s.items.map((m) => (
              <Card key={m.id} item={m} />
            ))}
          </Row>
        ))}
        {d.warnings.length > 0 && d.sections.length === 0 && (
          <ErrorState error={new Error(d.warnings.join(" · "))} onRetry={() => home.refetch()} title="You seem to be offline" />
        )}
      </div>
    </div>
  );
}
