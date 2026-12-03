import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, q } from "./client";
import type {
  Bootstrap,
  ContinueItem,
  Download,
  Home,
  LibraryItem,
  LibraryRoot,
  MediaType,
  MetaDetail,
  MetaPreview,
  PersonPage,
  PluginState,
  Progress,
  SearchResults,
  Settings,
  WatchOptions,
} from "./types";

export const useBootstrap = () =>
  useQuery({ queryKey: ["bootstrap"], queryFn: () => api.get<Bootstrap>("/api/bootstrap"), staleTime: Infinity });

export const useSettings = () =>
  useQuery({ queryKey: ["settings"], queryFn: () => api.get<Settings>("/api/settings"), staleTime: Infinity });

type DeepPartial<T> = { [K in keyof T]?: T[K] extends object ? DeepPartial<T[K]> : T[K] };

export function useUpdateSettings() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (patch: DeepPartial<Settings>) => api.patch<Settings>("/api/settings", patch),
    onSuccess: (s) => {
      qc.setQueryData(["settings"], s);
      qc.invalidateQueries({ queryKey: ["bootstrap"] });
    },
  });
}

export const useHome = () => useQuery({ queryKey: ["home"], queryFn: () => api.get<Home>("/api/home"), staleTime: 5 * 60_000 });

export const useCatalog = (type: MediaType, list: string, genre?: string) =>
  useQuery({
    queryKey: ["catalog", type, list, genre ?? ""],
    queryFn: () => api.get<MetaPreview[]>(`/api/catalog${q({ type, list, genre })}`),
    staleTime: 30 * 60_000,
  });

export const useMeta = (type: MediaType, id: string) =>
  useQuery({
    queryKey: ["meta", type, id],
    queryFn: () => api.get<MetaDetail>(`/api/meta/${type}/${encodeURIComponent(id)}`),
    staleTime: 30 * 60_000,
  });

export const useSimilar = (type: MediaType, id: string) =>
  useQuery({
    queryKey: ["similar", type, id],
    queryFn: () => api.get<MetaPreview[]>(`/api/meta/${type}/${encodeURIComponent(id)}/similar`),
    staleTime: 30 * 60_000,
  });

export const useWatchOptions = (type: MediaType, id: string, title: string, enabled: boolean) =>
  useQuery({
    queryKey: ["watch", type, id],
    queryFn: () => api.get<WatchOptions>(`/api/meta/${type}/${encodeURIComponent(id)}/watch${q({ title })}`),
    enabled,
    staleTime: 6 * 3600_000,
    retry: false,
  });

export const useFranchise = (type: MediaType, id: string, enabled: boolean) =>
  useQuery({
    queryKey: ["franchise", id],
    queryFn: () => api.get<{ name: string; items: MetaPreview[] } | null>(`/api/meta/${type}/${encodeURIComponent(id)}/collection`),
    enabled,
    staleTime: 24 * 3600_000,
    retry: false,
  });

export const usePerson = (id: string) =>
  useQuery({ queryKey: ["person", id], queryFn: () => api.get<PersonPage>(`/api/person/${encodeURIComponent(id)}`), staleTime: 3600_000 });

export const useSearch = (query: string) =>
  useQuery({
    queryKey: ["search", query],
    queryFn: ({ signal }) => api.get<SearchResults>(`/api/search${q({ q: query })}`, signal),
    enabled: query.trim().length > 0,
    staleTime: 10 * 60_000,
  });

export interface TitleState {
  watchlist: boolean;
  favorite: boolean;
  collections: number[];
  progress: Progress[];
  downloads: Download[];
}

export const useTitleState = (id: string) =>
  useQuery({ queryKey: ["title-state", id], queryFn: () => api.get<TitleState>(`/api/title-state/${encodeURIComponent(id)}`), enabled: !!id });

export function useToggleList(list: "watchlist" | "favorites") {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ title, on }: { title: MetaPreview; on: boolean }) =>
      on
        ? api.put(`/api/lists/${list}/${encodeURIComponent(title.id)}`, stripPreview(title))
        : api.del(`/api/lists/${list}/${encodeURIComponent(title.id)}`),
    onSuccess: (_, { title }) => {
      qc.invalidateQueries({ queryKey: ["title-state", title.id] });
      qc.invalidateQueries({ queryKey: ["list", list] });
      qc.invalidateQueries({ queryKey: ["home"] });
      qc.invalidateQueries({ queryKey: ["library-overview"] });
    },
  });
}

/// Only the fields the core stores for a card.
export function stripPreview(m: MetaPreview): MetaPreview {
  return {
    id: m.id,
    type: m.type,
    name: m.name,
    year: m.year,
    poster: m.poster,
    background: m.background,
    genres: m.genres,
    rating: m.rating,
  };
}

export const useList = (list: "watchlist" | "favorites") =>
  useQuery({ queryKey: ["list", list], queryFn: () => api.get<MetaPreview[]>(`/api/lists/${list}`) });

export interface CollectionWithItems {
  id: number;
  name: string;
  description?: string;
  createdAt: number;
  items: MetaPreview[];
}

export const useCollections = () =>
  useQuery({ queryKey: ["collections"], queryFn: () => api.get<CollectionWithItems[]>("/api/collections") });

export interface LibraryOverview {
  continueWatching: ContinueItem[];
  watchlist: MetaPreview[];
  favorites: MetaPreview[];
  watched: MetaPreview[];
  history: MetaPreview[];
  recentlyAdded: MetaPreview[];
}

export const useLibraryOverview = () =>
  useQuery({ queryKey: ["library-overview"], queryFn: () => api.get<LibraryOverview>("/api/library/overview") });

export const useLibraryRoots = () =>
  useQuery({
    queryKey: ["library-roots"],
    queryFn: () => api.get<{ roots: LibraryRoot[]; scanning: boolean }>("/api/library/roots"),
  });

export const useLibraryItems = () =>
  useQuery({ queryKey: ["library-items"], queryFn: () => api.get<LibraryItem[]>("/api/library/items") });

export const useDownloads = () =>
  useQuery({ queryKey: ["downloads"], queryFn: () => api.get<Download[]>("/api/downloads"), refetchInterval: 15_000 });

export const usePlugins = () => useQuery({ queryKey: ["plugins"], queryFn: () => api.get<PluginState[]>("/api/plugins") });
