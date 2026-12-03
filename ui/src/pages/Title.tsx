import { useQueryClient } from "@tanstack/react-query";
import {
  Bookmark,
  BookmarkCheck,
  Check,
  CheckCircle2,
  Circle,
  Download,
  ExternalLink,
  Heart,
  ListPlus,
  Play,
  Plus,
  RotateCcw,
  Star,
  MonitorPlay,
} from "lucide-react";
import { useMemo, useState } from "react";
import { Link, useParams } from "react-router-dom";
import { api, backdrop, errorMessage, img, poster } from "../api/client";
import {
  stripPreview,
  useCollections,
  useFranchise,
  useMeta,
  useSettings,
  useSimilar,
  useTitleState,
  useToggleList,
  useWatchOptions,
  useBootstrap,
} from "../api/hooks";
import type { Episode, MediaType, MetaDetail, Progress, WatchOption } from "../api/types";
import { Card } from "../components/Card";
import { Img } from "../components/Img";
import { Modal } from "../components/Modal";
import { Row } from "../components/Row";
import { ErrorState, Spinner } from "../components/States";
import { clock, episodeCode } from "../lib/format";
import { download, play, resolveSources } from "../lib/play";
import { toast } from "../store/toast";
import { PersonCard } from "./Search";

function CollectionsModal({ meta, onClose }: { meta: MetaDetail; onClose: () => void }) {
  const cols = useCollections();
  const state = useTitleState(meta.id);
  const qc = useQueryClient();
  const [name, setName] = useState("");
  const toggle = async (id: number, on: boolean) => {
    try {
      if (on) await api.put(`/api/collections/${id}/items/${encodeURIComponent(meta.id)}`, stripPreview(meta));
      else await api.del(`/api/collections/${id}/items/${encodeURIComponent(meta.id)}`);
      qc.invalidateQueries({ queryKey: ["collections"] });
      qc.invalidateQueries({ queryKey: ["title-state", meta.id] });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };
  const create = async () => {
    if (!name.trim()) return;
    try {
      const { id } = await api.post<{ id: number }>("/api/collections", { name });
      setName("");
      await toggle(id, true);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };
  return (
    <Modal title="Add to a collection" onClose={onClose}>
      <div className="stack">
        {cols.data?.map((c) => {
          const on = state.data?.collections.includes(c.id) ?? false;
          return (
            <button key={c.id} className="menu-item" onClick={() => toggle(c.id, !on)}>
              <span className="check">{on ? <CheckCircle2 size={18} /> : <Circle size={18} />}</span>
              <span style={{ flex: 1 }}>{c.name}</span>
              <span className="faint small">{c.items.length} titles</span>
            </button>
          );
        })}
        {cols.data?.length === 0 && <p className="muted">You have no collections yet.</p>}
        <div className="flex" style={{ marginTop: 8 }}>
          <input className="input" style={{ flex: 1 }} placeholder="New collection name" value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && create()} />
          <button className="btn accent" onClick={create} disabled={!name.trim()}>
            <Plus size={16} /> Create
          </button>
        </div>
      </div>
    </Modal>
  );
}

const OFFER_LABEL: Record<WatchOption["offer"], string> = {
  free: "Free",
  ads: "Free with ads",
  flatrate: "Subscription",
  rent: "Rent",
  buy: "Buy",
};

function WhereToWatch({ type, id, title }: { type: MediaType; id: string; title: string }) {
  const boot = useBootstrap().data;
  const hasKey = !!boot?.tmdb;
  const w = useWatchOptions(type, id, title, hasKey && id.startsWith("tt"));
  if (!id.startsWith("tt")) return null;
  if (!hasKey)
    return (
      <div className="section">
        <h2 className="section-title">Where to watch</h2>
        <div className="notice">
          <ExternalLink size={18} style={{ flex: "none", marginTop: 2 }} />
          <div>
            Add a free TMDB API key in <Link to="/settings?tab=metadata" style={{ textDecoration: "underline" }}>Settings → Metadata</Link> to see which free
            and subscription services carry this title in your country.
          </div>
        </div>
      </div>
    );
  if (w.isLoading) return null;
  if (w.error || !w.data || w.data.options.length === 0)
    return (
      <div className="section">
        <h2 className="section-title">Where to watch</h2>
        <p className="muted">{w.error ? errorMessage(w.error) : "No streaming service carries this title in your region right now."}</p>
      </div>
    );
  const groups = (["free", "ads", "flatrate", "rent", "buy"] as const)
    .map((o) => ({ offer: o, items: w.data!.options.filter((x) => x.offer === o) }))
    .filter((g) => g.items.length);
  return (
    <div className="section">
      <h2 className="section-title">Where to watch · {w.data.region}</h2>
      <div className="stack">
        {groups.map((g) => (
          <div key={g.offer} className="flex wrap" style={{ gap: 10 }}>
            <span className={`badge ${g.offer === "free" || g.offer === "ads" ? "good" : ""}`} style={{ width: 110, justifyContent: "center" }}>
              {OFFER_LABEL[g.offer]}
            </span>
            {g.items.map((o) => (
              <a key={`${g.offer}-${o.providerId}`} className="btn sm" href={o.url} target="_blank" rel="noreferrer" title={`Open ${o.providerName}`}>
                {o.logo && <img src={img(o.logo)} alt="" style={{ width: 20, height: 20, borderRadius: 5 }} />}
                {o.providerName}
              </a>
            ))}
          </div>
        ))}
        <p className="small faint">{w.data.attribution}</p>
      </div>
    </div>
  );
}

function Episodes({ meta, progress, onPlay }: { meta: MetaDetail; progress: Progress[]; onPlay: (e: Episode) => void }) {
  const qc = useQueryClient();
  const seasons = useMemo(() => [...new Set(meta.episodes.map((e) => e.season))].sort((a, b) => (a === 0 ? 1 : b === 0 ? -1 : a - b)), [meta.episodes]);
  const last = progress.find((p) => p.season != null);
  const [season, setSeason] = useState<number>(last?.season ?? seasons.find((s) => s > 0) ?? seasons[0] ?? 1);
  const [busy, setBusy] = useState(false);
  const eps = meta.episodes.filter((e) => e.season === season);
  const prog = (e: Episode) => progress.find((p) => p.season === e.season && p.episode === e.episode);
  const setWatched = async (episodes: Episode[], watched: boolean) => {
    await api.post("/api/watched", { titleId: meta.id, episodes: episodes.map((e) => [e.season, e.episode]), watched });
    qc.invalidateQueries({ queryKey: ["title-state", meta.id] });
    qc.invalidateQueries({ queryKey: ["home"] });
  };
  const downloadSeason = async () => {
    setBusy(true);
    let queued = 0;
    let missing = 0;
    for (const e of eps) {
      try {
        const r = await resolveSources({ title: meta, episode: e });
        const best = r.sources.find((s) => s.canDownload);
        if (!best) {
          missing++;
          continue;
        }
        await download({ title: meta, episode: e }, best);
        queued++;
      } catch {
        missing++;
      }
    }
    setBusy(false);
    if (queued === 0) toast.error("None of your sources allows downloading these episodes.");
    else if (missing) toast.info(`${queued} episodes queued; ${missing} have no downloadable source.`);
  };
  const today = new Date().toISOString().slice(0, 10);
  return (
    <div className="section">
      <div className="flex wrap" style={{ marginBottom: 16 }}>
        <h2 className="section-title" style={{ margin: 0 }}>
          Episodes
        </h2>
        <select className="select" value={season} onChange={(e) => setSeason(Number(e.target.value))} aria-label="Season">
          {seasons.map((s) => (
            <option key={s} value={s}>
              {s === 0 ? "Specials" : `Season ${s}`}
            </option>
          ))}
        </select>
        <div className="spacer" />
        <button className="btn sm quiet" onClick={() => setWatched(eps, true)}>
          <Check size={15} /> Mark season watched
        </button>
        <button className="btn sm" onClick={downloadSeason} disabled={busy}>
          {busy ? <Spinner /> : <Download size={15} />} Download season
        </button>
      </div>
      <div className="episodes">
        {eps.map((e) => {
          const p = prog(e);
          const unreleased = e.released && e.released.slice(0, 10) > today;
          return (
            <div
              key={e.id}
              className="episode"
              tabIndex={0}
              data-focusable
              onClick={() => !unreleased && onPlay(e)}
              onKeyDown={(ev) => ev.key === "Enter" && !unreleased && onPlay(e)}
              style={unreleased ? { opacity: 0.5, cursor: "default" } : undefined}
            >
              <div className="episode-num">{e.episode}</div>
              <div className="episode-thumb">
                <Img src={img(e.thumbnail)} alt="" />
                {p && !p.completed && p.duration > 0 && (
                  <div className="progress">
                    <div style={{ width: `${(p.position / p.duration) * 100}%` }} />
                  </div>
                )}
              </div>
              <div className="episode-info">
                <div className="flex">
                  <strong className="ellipsis">{e.name}</strong>
                  {p?.completed && <CheckCircle2 size={16} className="watched-mark" />}
                </div>
                <div className="small faint">
                  {[episodeCode(e.season, e.episode), e.released?.slice(0, 10), unreleased ? "Coming soon" : null, e.rating ? `★ ${e.rating}` : null].filter(Boolean).join(" · ")}
                </div>
                {e.overview && <p>{e.overview}</p>}
              </div>
              <button
                className="icon-btn sm"
                title={p?.completed ? "Mark unwatched" : "Mark watched"}
                aria-label={p?.completed ? "Mark unwatched" : "Mark watched"}
                onClick={(ev) => {
                  ev.stopPropagation();
                  setWatched([e], !p?.completed);
                }}
              >
                {p?.completed ? <RotateCcw size={15} /> : <Check size={15} />}
              </button>
            </div>
          );
        })}
        {eps.length === 0 && <p className="muted">No episodes listed for this season.</p>}
      </div>
    </div>
  );
}

export function TitlePage() {
  const { type = "movie", id = "" } = useParams();
  const kind = type as MediaType;
  const meta = useMeta(kind, id);
  const state = useTitleState(id);
  const similar = useSimilar(kind, id);
  const settings = useSettings().data;
  const boot = useBootstrap().data;
  const franchise = useFranchise(kind, id, kind === "movie" && !!boot?.tmdb && id.startsWith("tt"));
  const watchlist = useToggleList("watchlist");
  const favorites = useToggleList("favorites");
  const qc = useQueryClient();
  const [collections, setCollections] = useState(false);

  if (meta.error) return <ErrorState error={meta.error} onRetry={() => meta.refetch()} title="Couldn't load this title" />;
  if (!meta.data)
    return (
      <div className="detail-hero">
        <div className="detail-inner">
          <div className="detail-poster skeleton" />
          <div className="detail-info">
            <div className="skeleton" style={{ height: 44, width: "50%", marginBottom: 16 }} />
            <div className="skeleton" style={{ height: 16, width: "80%", marginBottom: 8 }} />
            <div className="skeleton" style={{ height: 16, width: "70%" }} />
          </div>
        </div>
      </div>
    );
  const m = meta.data;
  const progress = state.data?.progress ?? [];
  const isSeries = m.type === "series";
  const released = m.episodes.filter((e) => e.season > 0 && (!e.released || e.released.slice(0, 10) <= new Date().toISOString().slice(0, 10)));

  // Series: continue where the user left off, else the first episode.
  let nextEp: Episode | undefined;
  let resumeLabel = "Play";
  if (isSeries) {
    const last = progress.find((p) => p.season != null && p.episode != null);
    if (last) {
      const idx = released.findIndex((e) => e.season === last.season && e.episode === last.episode);
      nextEp = last.completed ? released[idx + 1] ?? released[idx] : released[idx];
      if (nextEp) resumeLabel = `${last.completed ? "Play" : "Resume"} ${episodeCode(nextEp.season, nextEp.episode)}`;
    } else {
      nextEp = released[0];
      if (nextEp) resumeLabel = `Play ${episodeCode(nextEp.season, nextEp.episode)}`;
    }
  }
  const movieProgress = !isSeries ? progress.find((p) => p.videoId === m.id) : undefined;
  if (movieProgress && !movieProgress.completed && movieProgress.position > 30) resumeLabel = `Resume ${clock(movieProgress.position)}`;
  const playMain = (choose = false) =>
    isSeries
      ? nextEp && play({ title: m, episode: nextEp, episodes: released, choose }, settings)
      : play({ title: m, choose }, settings);
  const inList = state.data?.watchlist ?? false;
  const fav = state.data?.favorite ?? false;
  const watched = !!movieProgress?.completed;
  const trailer = m.trailers[0];
  const downloaded = state.data?.downloads.filter((d) => d.state === "completed").length ?? 0;

  return (
    <div>
      <div className="detail-hero">
        <div className="detail-bg" style={{ backgroundImage: m.background ? `url("${backdrop(m.background)}")` : undefined }} />
        <div className="detail-inner">
          <Img className="detail-poster" src={poster(m.poster, "large")} alt={m.name} fallback={<div className="detail-poster" />} />
          <div className="detail-info">
            {m.logo ? (
              <img className="hero-logo" src={img(m.logo)} alt={m.name} onError={(e) => ((e.target as HTMLElement).style.display = "none")} />
            ) : (
              <h1 className="detail-title">{m.name}</h1>
            )}
            <div className="hero-meta">
              {m.rating && (
                <span className="rating">
                  <Star size={14} fill="currentColor" /> {m.rating}
                </span>
              )}
              {m.year && <span>{m.year}</span>}
              {m.runtime && <span>{m.runtime}</span>}
              {isSeries && <span>{new Set(m.episodes.filter((e) => e.season > 0).map((e) => e.season)).size} seasons</span>}
              {m.genres?.map((g) => (
                <span key={g} className="badge">
                  {g}
                </span>
              ))}
              {m.status && <span className="badge">{m.status}</span>}
              {downloaded > 0 && <span className="badge good">Downloaded</span>}
            </div>
            {m.description && <p className="detail-desc selectable">{m.description}</p>}
            <div className="hero-actions" style={{ flexWrap: "wrap" }}>
              <button className="btn primary lg" onClick={() => playMain()} disabled={isSeries && !nextEp}>
                <Play size={18} fill="currentColor" /> {resumeLabel}
              </button>
              <button className="btn ghost lg" onClick={() => playMain(true)} disabled={isSeries && !nextEp} title="See every source, choose quality, or download">
                {isSeries ? <ListPlus size={18} /> : <Download size={18} />} Sources
              </button>
              <button
                className={`icon-btn ${inList ? "active" : ""}`}
                style={{ width: 48, height: 48 }}
                title={inList ? "In your watchlist" : "Add to watchlist"}
                aria-label="Watchlist"
                onClick={() => watchlist.mutate({ title: m, on: !inList })}
              >
                {inList ? <BookmarkCheck size={20} /> : <Bookmark size={20} />}
              </button>
              <button className={`icon-btn ${fav ? "active" : ""}`} style={{ width: 48, height: 48 }} title="Favorite" aria-label="Favorite" onClick={() => favorites.mutate({ title: m, on: !fav })}>
                <Heart size={20} fill={fav ? "currentColor" : "none"} />
              </button>
              <button className="icon-btn" style={{ width: 48, height: 48 }} title="Add to collection" aria-label="Add to collection" onClick={() => setCollections(true)}>
                <Plus size={20} />
              </button>
              {!isSeries && (
                <button
                  className={`icon-btn ${watched ? "active" : ""}`}
                  style={{ width: 48, height: 48 }}
                  title={watched ? "Watched — click to mark unwatched" : "Mark as watched"}
                  aria-label="Watched"
                  onClick={async () => {
                    await api.post("/api/watched", { titleId: m.id, watched: !watched });
                    qc.invalidateQueries({ queryKey: ["title-state", m.id] });
                  }}
                >
                  <Check size={20} />
                </button>
              )}
              {trailer && (
                <a className="icon-btn" style={{ width: 48, height: 48 }} href={`https://www.youtube.com/watch?v=${trailer.youtubeId}`} target="_blank" rel="noreferrer" title="Watch trailer (YouTube)" aria-label="Trailer">
                  <MonitorPlay size={20} />
                </a>
              )}
            </div>
            <dl className="credits">
              {m.directors.length > 0 && (
                <>
                  <dt>Director</dt>
                  <dd>{m.directors.map((d) => d.name).join(", ")}</dd>
                </>
              )}
              {m.cast.length > 0 && (
                <>
                  <dt>Cast</dt>
                  <dd>
                    {m.cast
                      .slice(0, 6)
                      .map((c) => c.name)
                      .join(", ")}
                  </dd>
                </>
              )}
              {m.released && (
                <>
                  <dt>Released</dt>
                  <dd>{new Date(m.released).toLocaleDateString(undefined, { year: "numeric", month: "long", day: "numeric" })}</dd>
                </>
              )}
              {m.country && (
                <>
                  <dt>Country</dt>
                  <dd>{m.country}</dd>
                </>
              )}
              {m.awards && (
                <>
                  <dt>Awards</dt>
                  <dd>{m.awards}</dd>
                </>
              )}
            </dl>
          </div>
        </div>
      </div>

      {isSeries && <Episodes meta={m} progress={progress} onPlay={(e) => play({ title: m, episode: e, episodes: released }, settings)} />}

      <WhereToWatch type={kind} id={m.id} title={m.name} />

      {m.cast.some((c) => c.photo || c.id) && (
        <Row title="Cast">
          {m.cast
            .filter((c) => c.id)
            .map((c) => (
              <PersonCard key={c.id} p={{ id: c.id!, name: c.name, photo: c.photo, knownFor: c.role }} />
            ))}
        </Row>
      )}
      {franchise.data && franchise.data.items.length > 1 && (
        <Row title={franchise.data.name}>
          {franchise.data.items.map((x) => (
            <Card key={x.id} item={x} />
          ))}
        </Row>
      )}
      {similar.data && similar.data.length > 0 && (
        <Row title="More like this">
          {similar.data.map((x) => (
            <Card key={x.id} item={x} />
          ))}
        </Row>
      )}
      {collections && <CollectionsModal meta={m} onClose={() => setCollections(false)} />}
    </div>
  );
}

