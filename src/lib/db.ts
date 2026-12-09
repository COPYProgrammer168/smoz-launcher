import { invoke } from "@tauri-apps/api/core";

export interface Game {
  id: string;
  name: string;
  exePath: string;
  args: string;
  coverPath: string | null;
  bannerPath: string | null;
  isFavorite: boolean;
  runAsAdmin: boolean;
  addedAt: string;
  lastPlayed: string | null;
  watchProcess: string | null;
  installFolder: string;
}

export interface GameInput {
  name: string;
  exePath: string;
  args?: string | null;
  coverPath?: string | null;
  bannerPath?: string | null;
  isFavorite?: boolean | null;
  runAsAdmin?: boolean | null;
  watchProcess?: string | null;
  installFolder?: string | null;
}

export interface Collection {
  id: string;
  name: string;
  description: string;
  createdAt: string;
}

export interface CollectionInput {
  name: string;
  description?: string | null;
}

export interface Session {
  id: string;
  gameId: string;
  startedAt: string;
  endedAt: string | null;
  durationSeconds: number;
  heartbeatAt: string | null;
}

export interface SessionInput {
  startedAt: string;
  endedAt: string | null;
  durationSeconds: number;
}

export interface ScannedExe {
  path: string;
  name: string;
}

export interface ArtworkGame {
  id: number;
  name: string;
}

export interface ArtworkImage {
  id: number;
  url: string;
  thumb: string;
}

export interface ArtworkOptions {
  cover: ArtworkImage[];
  banner: ArtworkImage[];
}

export interface GameStat {
  gameId: string;
  name: string;
  seconds: number;
  sessions: number;
}

export interface DayStat {
  date: string;
  seconds: number;
  sessions: number;
}

export interface HourStat {
  hour: number;
  seconds: number;
}

export interface StatsSnapshot {
  range: string;
  totalSeconds: number;
  sessionCount: number;
  activeDays: number;
  gamesPlayed: number;
  perGame: GameStat[];
  perDay: DayStat[];
  hours: HourStat[];
  longestSession: Session | null;
  streakDays: number;
}

export interface SessionEvent {
  gameId: string;
  sessionId: string;
  elapsedSeconds: number;
}

export interface UpdateInfo {
  currentVersion: string;
  version: string;
  body: string | null;
  date: string | null;
}

export const db = {
  listGames: () => invoke<Game[]>("list_games"),
  getGame: (id: string) => invoke<Game | null>("get_game", { id }),
  createGame: (input: GameInput) => invoke<Game>("create_game", { input }),
  updateGame: (id: string, input: GameInput) => invoke<Game>("update_game", { id, input }),
  setGameFavorite: (id: string, isFavorite: boolean) =>
    invoke<void>("set_game_favorite", { id, isFavorite }),
  deleteGame: (id: string) => invoke<void>("delete_game", { id }),
  openGameLocation: (id: string) => invoke<void>("open_game_location", { id }),

  listCollections: () => invoke<Collection[]>("list_collections"),
  getCollection: (id: string) => invoke<Collection | null>("get_collection", { id }),
  createCollection: (input: CollectionInput) =>
    invoke<Collection>("create_collection", { input }),
  updateCollection: (id: string, input: CollectionInput) =>
    invoke<Collection>("update_collection", { id, input }),
  deleteCollection: (id: string) => invoke<void>("delete_collection", { id }),
  addGameToCollection: (gameId: string, collectionId: string) =>
    invoke<void>("add_game_to_collection", { gameId, collectionId }),
  removeGameFromCollection: (gameId: string, collectionId: string) =>
    invoke<void>("remove_game_from_collection", { gameId, collectionId }),
  gamesInCollection: (collectionId: string) => invoke<Game[]>("games_in_collection", { collectionId }),
  collectionsForGame: (gameId: string) => invoke<Collection[]>("collections_for_game", { gameId }),

  listSessions: (gameId?: string | null) => invoke<Session[]>("list_sessions", { gameId: gameId ?? null }),
  getSession: (id: string) => invoke<Session | null>("get_session", { id }),
  startSession: (gameId: string) => invoke<Session>("start_session", { gameId }),
  endSession: (id: string) => invoke<Session>("end_session", { id }),
  updateSession: (id: string, input: SessionInput) => invoke<Session>("update_session", { id, input }),
  deleteSession: (id: string) => invoke<void>("delete_session", { id }),
  totalPlaytime: (gameId: string) => invoke<number>("total_playtime", { gameId }),

  importImage: (source: string, kind: "cover" | "banner") =>
    invoke<string>("import_image", { source, kind }),
  deleteImage: (path: string) => invoke<void>("delete_image", { path }),
  scanFolder: (folder: string) => invoke<ScannedExe[]>("scan_folder", { folder }),

  launchGame: (id: string) => invoke<Session>("launch_game", { id }),
  activeSessions: () => invoke<string[]>("active_sessions"),
  endActiveSession: (id: string) => invoke<void>("end_active_session", { id }),
  getStats: (range: "7d" | "30d" | "all") => invoke<StatsSnapshot>("get_stats", { range }),

  searchArtwork: (name: string, apiKey: string) =>
    invoke<ArtworkGame[]>("search_artwork", { name, apiKey }),
  artworkForGame: (id: number, apiKey: string) =>
    invoke<ArtworkOptions>("artwork_for_game", { id, apiKey }),
  downloadArtwork: (url: string, kind: "cover" | "banner", apiKey: string) =>
    invoke<string>("download_artwork", { url, kind, apiKey }),

  exportBackup: (path: string) => invoke<string>("export_backup", { path }),
  importBackup: (path: string) => invoke<string>("import_backup", { path }),

  checkForUpdates: () => invoke<UpdateInfo | null>("check_for_updates"),
  installUpdate: () => invoke<string>("download_and_install_update"),
};
