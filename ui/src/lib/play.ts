import { create } from "zustand";
import { api, errorMessage } from "../api/client";
import type { Download, Episode, MetaDetail, MetaPreview, ResolveResult, Settings, StreamRequest, StreamSource } from "../api/types";
import { usePlayer } from "../store/player";
import { toast } from "../store/toast";
import { yearOf } from "./format";

export interface PlayContext {
  title: MetaPreview;
  episode?: Episode;
  episodes?: Episode[];
  start?: number;
  /// Always show the source list, even with automatic selection on.
  choose?: boolean;
}

interface PickerState {
  ctx: PlayContext | null;
  result: ResolveResult | null;
  error: unknown;
  loading: boolean;
  set: (p: Partial<PickerState>) => void;
  close: () => void;
}

export const usePicker = create<PickerState>((set) => ({
  ctx: null,
  result: null,
  error: null,
  loading: false,
  set: (p) => set(p),
  close: () => set({ ctx: null, result: null, error: null, loading: false }),
}));

export function requestFor(ctx: PlayContext): StreamRequest {
  return {
    type: ctx.title.type,
    id: ctx.title.id,
    title: ctx.title.name,
    year: yearOf(ctx.title.year),
    season: ctx.episode?.season ?? null,
    episode: ctx.episode?.episode ?? null,
  };
}

export const playable = (s: StreamSource) => s.canStream && s.kind !== "external";

export function startWith(ctx: PlayContext, sources: StreamSource[], chosen: StreamSource) {
  const rest = sources.filter((s) => playable(s) && s.key !== chosen.key);
  usePlayer.getState().play({
    request: requestFor(ctx),
    title: ctx.title,
    episode: ctx.episode,
    episodes: ctx.episodes,
    sources: [chosen, ...rest],
    index: 0,
    start: ctx.start,
  });
  usePicker.getState().close();
}

export async function resolveSources(ctx: PlayContext): Promise<ResolveResult> {
  return api.post<ResolveResult>("/api/streams", requestFor(ctx));
}

/// Find sources and either play the best one or let the user choose.
export async function play(ctx: PlayContext, settings?: Settings) {
  const auto = settings?.sources.autoSelect && !ctx.choose;
  const picker = usePicker.getState();
  if (!auto) picker.set({ ctx, loading: true, result: null, error: null });
  try {
    const result = await resolveSources(ctx);
    const best = result.sources.find(playable);
    if (auto && best) {
      startWith(ctx, result.sources, best);
      return;
    }
    if (usePicker.getState().ctx !== ctx && !auto) return; // closed meanwhile
    usePicker.getState().set({ ctx, result, loading: false });
  } catch (e) {
    if (auto) toast.error(errorMessage(e));
    else usePicker.getState().set({ ctx, error: e, loading: false });
  }
}

export async function download(ctx: PlayContext, source: StreamSource, force = false) {
  try {
    const d = await api.post<Download>("/api/downloads", {
      sourceKey: source.key,
      title: ctx.title.name,
      year: ctx.title.year?.slice(0, 4),
      episodeTitle: ctx.episode?.name,
      poster: ctx.title.poster,
      force,
    });
    toast.success(`Added to downloads: ${d.title}${ctx.episode ? ` · ${ctx.episode.name}` : ""}`);
    return d;
  } catch (e) {
    toast.error(errorMessage(e));
    throw e;
  }
}

/// Play a specific file of a known title (library item or download) through the
/// catalogue flow, so progress, resume and next-episode work. Falls back to
/// opening the file directly when the title can't be resolved.
export async function playKnownFile(
  base: { id: string; type: MetaPreview["type"]; name: string; poster?: string },
  path: string,
  season?: number | null,
  episode?: number | null,
) {
  let title: MetaPreview = { ...base };
  let ep: Episode | undefined =
    season != null && episode != null ? { id: `${base.id}:${season}:${episode}`, season, episode, name: `Episode ${episode}` } : undefined;
  let episodes: Episode[] | undefined;
  try {
    const m = await api.get<MetaDetail>(`/api/meta/${base.type}/${encodeURIComponent(base.id)}`);
    title = { id: m.id, type: m.type, name: m.name, year: m.year, poster: m.poster, background: m.background, genres: m.genres, rating: m.rating };
    if (ep) {
      episodes = m.episodes;
      ep = m.episodes.find((e) => e.season === season && e.episode === episode) ?? ep;
    }
  } catch {
    /* offline: keep what we have */
  }
  const ctx: PlayContext = { title, episode: ep, episodes };
  try {
    const r = await resolveSources(ctx);
    const chosen = r.sources.find((s) => s.url === path);
    if (chosen) return startWith(ctx, r.sources, chosen);
  } catch {
    /* fall through */
  }
  const { openLocal } = await import("../pages/Library");
  return openLocal({ path });
}
