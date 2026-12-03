import { create } from "zustand";
import type { Episode, MetaPreview, PlaybackSession, StreamRequest, StreamSource } from "../api/types";

/// Everything the player needs to start, fall back and continue to the next episode.
export interface PlayIntent {
  request: StreamRequest;
  title: MetaPreview;
  episode?: Episode;
  episodes?: Episode[];
  /// Ranked candidates; the player starts at `index` and falls back down the list.
  sources: StreamSource[];
  index: number;
  /// Start position override (seconds); otherwise resume from saved progress.
  start?: number;
}

/// Play a file or link without catalogue info.
export interface OpenIntent {
  session: PlaybackSession;
}

interface PlayerState {
  intent: PlayIntent | null;
  open: OpenIntent | null;
  mini: boolean;
  play: (i: PlayIntent) => void;
  playOpen: (o: OpenIntent) => void;
  setMini: (m: boolean) => void;
  close: () => void;
}

export const usePlayer = create<PlayerState>((set) => ({
  intent: null,
  open: null,
  mini: false,
  play: (intent) => set({ intent, open: null, mini: false }),
  playOpen: (open) => set({ open, intent: null, mini: false }),
  setMini: (mini) => set({ mini }),
  close: () => set({ intent: null, open: null, mini: false }),
}));
