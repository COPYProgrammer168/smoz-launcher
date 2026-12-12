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

export interface WorkApp {
  id: string;
  name: string;
  exePath: string;
  args: string;
  iconPath: string | null;
  addedAt: string;
  lastLaunched: string | null;
  totalSeconds: number;
}

export interface WorkAppInput {
  name: string;
  exePath: string;
  args?: string | null;
  iconPath?: string | null;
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

export interface ProcessDiagnostic {
  pid: number;
  name: string;
  parentPid: number | null;
  isRoot: boolean;
  isChild: boolean;
  isPresenting: boolean;
  isChosen: boolean;
  presentCount: number;
}

export interface PresentMonDiagnostic {
  bundled: boolean;
  path: string | null;
  running: boolean;
  command: string | null;
  lastOutputLine: string | null;
  stderr: string | null;
  exitCode: number | null;
  status: string;
  statusMessage: string | null;
  etwPermissionOk: boolean;
  inPerfLogUsers: boolean;
  isElevated: boolean;
  requiresSignOut: boolean;
}

export interface PdhCounterDiagnostic {
  pid: number;
  luidHigh: number;
  luidLow: number;
  engineType: string;
  rawValue: number;
  instance: string;
  matchedGame: boolean;
}

export interface AdapterDiagnostic {
  name: string;
  luidHigh: number;
  luidLow: number;
  dxgiIndex: number | null;
  nvmlIndex: number | null;
  nvmlName: string | null;
  nvmlUtilizationPercent: number | null;
  nvmlVramUsedMb: number | null;
  nvmlVramTotalMb: number | null;
  nvmlTemperatureC: number | null;
  isIntegrated: boolean;
  isActive: boolean;
}

export interface MetricValueDiagnostic {
  raw: string | null;
  displayed: string | null;
  source: string;
}

export interface MetricsStatus {
  samplingActive: boolean;
  overlayEnabled: boolean;
  intervalMs: number;
  fpsStatus: "ok" | "needs_setup" | "failed";
  fpsStatusMessage: string | null;
  isElevated: boolean;
  inPerfLogUsers: boolean;
  requiresSignOut: boolean;
  samplerCpuPercent: number | null;
}

export interface EnableFpsCaptureResult {
  ok: boolean;
  requiresSignOut: boolean;
  message: string;
}

export interface MetricsDiagnostics {
  updatedAt: string;
  rootPid: number | null;
  rootName: string | null;
  targetProcess: string | null;
  chosenPid: number | null;
  chosenName: string | null;
  trackedProcesses: ProcessDiagnostic[];
  presentMon: PresentMonDiagnostic;
  pdhCollections: number;
  pdhCounters: PdhCounterDiagnostic[];
  adapters: AdapterDiagnostic[];
  fps: MetricValueDiagnostic;
  cpu: MetricValueDiagnostic;
  cpuGame: MetricValueDiagnostic;
  gpu: MetricValueDiagnostic;
  gpuGame: MetricValueDiagnostic;
  gpuSource: string;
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

  listApps: () => invoke<WorkApp[]>("list_apps"),
  createApp: (input: WorkAppInput) => invoke<WorkApp>("create_app", { input }),
  updateApp: (id: string, input: WorkAppInput) =>
    invoke<WorkApp>("update_app", { id, input }),
  deleteApp: (id: string) => invoke<void>("delete_app", { id }),
  launchApp: (id: string) => invoke<void>("launch_app", { id }),
  extractAppIcon: (exePath: string) =>
    invoke<string>("extract_app_icon", { exePath }),

  getStartupEnabled: () => invoke<boolean>("get_startup_enabled"),
  setStartupEnabled: (enabled: boolean) =>
    invoke<void>("set_startup_enabled", { enabled }),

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
  getMetricsDiagnostics: () =>
    invoke<MetricsDiagnostics | null>("get_metrics_diagnostics"),
  getMetricsStatus: () => invoke<MetricsStatus>("get_metrics_status"),
  enableFpsCapture: () =>
    invoke<EnableFpsCaptureResult>("enable_fps_capture"),
};
