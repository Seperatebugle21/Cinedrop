export type MediaType = "movie" | "series";

export interface MetaPreview {
  id: string;
  type: MediaType;
  name: string;
  year?: string;
  poster?: string;
  background?: string;
  logo?: string;
  genres?: string[];
  rating?: string;
  description?: string;
  runtime?: string;
}

export interface Person {
  name: string;
  role?: string;
  photo?: string;
  id?: string;
}

export interface Episode {
  id: string;
  season: number;
  episode: number;
  name: string;
  overview?: string;
  thumbnail?: string;
  released?: string;
  rating?: string;
}

export interface MetaDetail extends MetaPreview {
  released?: string;
  cast: Person[];
  directors: Person[];
  writers: string[];
  episodes: Episode[];
  trailers: { youtubeId: string; name: string }[];
  country?: string;
  awards?: string;
  status?: string;
  tmdbId?: number;
}

export interface Progress {
  videoId: string;
  titleId: string;
  season?: number | null;
  episode?: number | null;
  position: number;
  duration: number;
  completed: boolean;
  sourceKey?: string | null;
  updatedAt: number;
}

export interface ContinueItem {
  title: MetaPreview;
  progress: Progress;
}

export interface Section {
  id: string;
  title: string;
  more?: string;
  items: MetaPreview[];
}

export interface Home {
  hero: MetaPreview[];
  continueWatching: ContinueItem[];
  sections: Section[];
  warnings: string[];
}

export interface PersonHit {
  id: string;
  name: string;
  photo?: string;
  knownFor?: string;
}

export interface SearchResults {
  query: string;
  movies: MetaPreview[];
  series: MetaPreview[];
  people: PersonHit[];
  didYouMean?: string;
  warnings: string[];
}

export interface PersonPage {
  id: string;
  name: string;
  photo?: string;
  biography?: string;
  knownFor?: string;
  credits: MetaPreview[];
}

export interface WatchOption {
  providerId: number;
  providerName: string;
  logo?: string;
  offer: "free" | "ads" | "flatrate" | "rent" | "buy";
  url: string;
}

export interface WatchOptions {
  region: string;
  options: WatchOption[];
  link?: string;
  attribution: string;
}

export type SourceKind = "http" | "hls" | "file" | "external";

export interface SubtitleRef {
  id: string;
  lang: string;
  label: string;
  url: string;
  format?: string;
}

export interface StreamSource {
  key: string;
  providerId: string;
  providerName: string;
  name: string;
  description?: string;
  kind: SourceKind;
  url: string;
  quality?: string;
  height?: number;
  videoCodec?: string;
  audioCodecs: string[];
  audioLanguages: string[];
  audioChannels?: number;
  subtitles: SubtitleRef[];
  subtitleCount: number;
  format?: string;
  size?: number;
  canStream: boolean;
  canDownload: boolean;
  score: number;
  offline: boolean;
}

export interface StreamRequest {
  type: MediaType;
  id: string;
  title: string;
  year?: number | null;
  season?: number | null;
  episode?: number | null;
}

export interface ProviderOutcome {
  providerId: string;
  providerName: string;
  count: number;
  error?: string;
  elapsedMs: number;
}

export interface ResolveResult {
  sources: StreamSource[];
  providers: ProviderOutcome[];
  recommended?: string;
}

export type PlayMode =
  | { mode: "direct" }
  | { mode: "hls" }
  | { mode: "remux"; transcodeAudio: boolean }
  | { mode: "transcode"; reason: string };

export interface Track {
  id: string;
  label: string;
  language?: string;
  codec?: string;
  channels?: number;
  default: boolean;
  origin: string;
  supported: boolean;
}

export interface PlaybackSession {
  id: string;
  source: StreamSource;
  request?: StreamRequest | null;
  mode: PlayMode;
  url: string;
  streamBase: string;
  duration?: number | null;
  height?: number | null;
  videoCodec?: string | null;
  audioTracks: Track[];
  subtitleTracks: Track[];
  resume?: Progress | null;
  canTranscode: boolean;
  title?: string;
  markers?: { intro?: [number, number] | null; credits?: number | null };
}

export interface Cue {
  start: number;
  end: number;
  text: string;
}

export interface ConfigField {
  key: string;
  label: string;
  type: "text" | "password" | "url" | "bool";
  required: boolean;
  help?: string;
}

export interface PluginState {
  id: string;
  name: string;
  description: string;
  version: string;
  author: string;
  kind: "builtin" | "stremio";
  types: string[];
  capabilities: string[];
  logo?: string;
  configFields: ConfigField[];
  permissions: string[];
  enabled: boolean;
  priority: number;
  config: Record<string, unknown>;
  manifestUrl?: string;
  installedAt: number;
  updatedAt: number;
  lastError?: string;
  removable: boolean;
  successes: number;
  failures: number;
}

export interface Download {
  id: string;
  state: "queued" | "downloading" | "paused" | "completed" | "failed" | "canceled";
  url: string;
  filePath: string;
  titleId?: string;
  videoId?: string;
  kind: "movie" | "episode" | "other";
  title: string;
  subtitle?: string;
  season?: number;
  episode?: number;
  poster?: string;
  quality?: string;
  provider?: string;
  bytesDone: number;
  bytesTotal?: number;
  error?: string;
  attempts: number;
  createdAt: number;
  completedAt?: number;
  speed?: number;
  eta?: number;
  fileExists: boolean;
}

export interface LibraryItem {
  path: string;
  root: string;
  size: number;
  kind: "movie" | "episode" | "other";
  parsedTitle: string;
  year?: number;
  season?: number;
  episode?: number;
  titleId?: string;
  matchName?: string;
  poster?: string;
  addedAt: number;
}

export interface LibraryRoot {
  path: string;
  addedAt: number;
  lastScan?: number;
  exists: boolean;
  items: number;
}

export interface Settings {
  general: {
    language: string;
    theme: "dark" | "oled";
    accent: "red" | "purple" | "blue";
    animations: boolean;
    startPage: string;
    sidebarCollapsed: boolean;
    launchFullscreen: boolean;
  };
  playback: {
    defaultPlayer: "builtin" | "external";
    externalPlayer: string;
    preferredQuality: string;
    preferredAudioLanguage: string;
    hardwareAcceleration: boolean;
    defaultSpeed: number;
    autoplayNext: boolean;
    skipIntroAuto: boolean;
    volumeNormalization: boolean;
    nextEpisodeCountdown: number;
  };
  subtitles: {
    preferredLanguage: string;
    enabledByDefault: boolean;
    size: number;
    position: number;
    background: boolean;
  };
  downloads: { folder: string; maxConcurrent: number; quality: string; organize: boolean; maxRetries: number };
  sources: { autoSelect: boolean; autoFallback: boolean; preferDownloaded: boolean };
  privacy: { localOnly: boolean; saveSearchHistory: boolean; saveWatchHistory: boolean };
  metadata: { tmdbApiKey: string; region: string; showAdult: boolean };
}

export interface Tools {
  ffmpeg?: string;
  ffprobe?: string;
  ffmpegVersion?: string;
  videoEncoder?: string;
  hardwareEncoders: string[];
  externalPlayers: string[];
}

export interface Bootstrap {
  app: string;
  version: string;
  settings: Settings;
  tools: Tools;
  genres: string[];
  platform: string;
  tmdb: boolean;
}

export type CoreEvent =
  | { type: "download"; download: Download }
  | { type: "downloadRemoved"; id: string }
  | { type: "libraryScan"; running: boolean; scanned: number; matched: number; message?: string }
  | { type: "notice"; level: string; message: string };
