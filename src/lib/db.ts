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
  autoRecord: boolean;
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
  autoRecord?: boolean | null;
}

export type RecordingMode = "monitor" | "game" | "window";

export interface Recording {
  id: string;
  gameId: string | null;
  gameName: string | null;
  path: string;
  thumbPath: string | null;
  mode: RecordingMode;
  auto: boolean;
  audio: boolean;
  durationSeconds: number;
  sizeBytes: number;
  createdAt: string;
}

export interface RecordingStatus {
  id: string | null;
  gameId: string | null;
  auto: boolean;
  audio: boolean;
  active: boolean;
  path: string | null;
  mode: RecordingMode | null;
  startedAt: string | null;
  durationSeconds: number;
  sizeBytes: number;
  encoder: string | null;
  error: string | null;
}

/** Encoder health sample pushed every ~2 s while recording. */
export interface RecordingHealth {
  speed: number;
  drop: number;
  frames: number;
  warning: string | null;
}

export interface StartRecordingInput {
  mode: RecordingMode;
  gameId?: string | null;
  monitorIndex?: number | null;
  targetPid?: number | null;
  fps?: number | null;
  name?: string | null;
  auto?: boolean;
  includeAudio?: boolean | null;
  windowHwnd?: number | null;
  includeOverlay?: boolean | null;
}

export interface CaptureWindowInfo {
  hwnd: number;
  title: string;
  pid: number;
  processName: string;
  width: number;
  height: number;
  outputIndex: number;
  isForeground: boolean;
}

export type ClipEncoder = "auto" | "nvenc" | "quick_sync" | "amf" | "cpu";
export type ClipCaptureMode = "game_window" | "monitor";

export type ClipAudioMode = "off" | "system" | "game_only";
export type ClipFrameMode = "fit" | "crop" | "stretch";
export type ClipFitBackground = "blur" | "black";
export type ClipKind = "recording" | "clip";

export interface ClipEditSegment {
  clipId: string;
  startSeconds: number;
  endSeconds: number;
}

export interface ClipEditDecision {
  segments: ClipEditSegment[];
  fadeInSeconds: number;
  fadeOutSeconds: number;
  muted: boolean;
}

export interface ClipSettings {
  version: number;
  enabled: boolean;
  height: number;
  fps: number;
  bitrateMbps: number;
  encoder: ClipEncoder;
  saveLengthMinutes: number;
  postRollSeconds: number;
  clipsFolder: string;
  maxStorageGb: number;
  captureMode: ClipCaptureMode;
  includeOverlay: boolean;
  hotkey: string;
  save5MinHotkey: string;
  bookmarkHotkey: string;
  saveSound: boolean;
  audioMode: ClipAudioMode;
  microphone: boolean;
  microphoneLevel: number;
  frameMode: ClipFrameMode;
  fitBackground: ClipFitBackground;
}

export type ClipBufferState = "idle" | "starting" | "running" | "error";

export interface ClipBufferStatus {
  state: ClipBufferState;
  running: boolean;
  gameId: string | null;
  gameName: string | null;
  sessionId: string | null;
  segments: number;
  bufferedSeconds: number;
  bufferedBytes: number;
  encoder: string | null;
  message: string | null;
  hotkeyError: string | null;
  storageBytes: number;
  maxStorageBytes: number;
  saveLengthMinutes: number;
  frameMode: ClipFrameMode;
  fitBackground: ClipFitBackground;
}

export interface Clip {
  id: string;
  gameId: string | null;
  gameName: string | null;
  sessionId: string | null;
  path: string;
  thumbPath: string | null;
  durationS: number;
  sizeBytes: number;
  offsetInSessionS: number;
  favorite: boolean;
  createdAt: string;
  kind: ClipKind;
  parentId: string | null;
  sourceWidth: number | null;
  sourceHeight: number | null;
  frameMode: ClipFrameMode;
  markers: number[];
  edit: ClipEditDecision | null;
}

export interface WorkApp {  id: string;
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

  startRecording: (input: StartRecordingInput) =>
    invoke<RecordingStatus>("start_recording", { input }),
  stopRecording: () => invoke<RecordingStatus>("stop_recording"),
  getRecordingStatus: () => invoke<RecordingStatus>("get_recording_status"),
  listCaptureWindows: () => invoke<CaptureWindowInfo[]>("list_capture_windows"),
  listRecordings: () => invoke<Recording[]>("list_recordings"),
  deleteRecording: (id: string) => invoke<void>("delete_recording", { id }),
  openRecording: (path: string) => invoke<void>("open_recording", { path }),
  revealRecording: (path: string) => invoke<void>("reveal_recording", { path }),

  clipBufferStatus: () => invoke<ClipBufferStatus>("clip_buffer_status"),
  clipStorageUsage: () => invoke<[number, number]>("clip_storage_usage"),
  clipSave: (preSeconds?: number, postSeconds?: number) =>
    invoke<Clip>("clip_save", { preSeconds, postSeconds }),
  clipSetSaveLength: (minutes: number) =>
    invoke<ClipBufferStatus>("clip_set_save_length", { minutes }),
  getClipSettings: () => invoke<ClipSettings>("get_clip_settings"),
  setClipSettings: (settings: ClipSettings) =>
    invoke<ClipBufferStatus>("set_clip_settings", { settings }),
  listClips: () => invoke<Clip[]>("list_clips"),
  deleteClip: (id: string) => invoke<void>("delete_clip", { id }),
  toggleClipFavorite: (id: string) => invoke<boolean>("toggle_clip_favorite", { id }),
  openClip: (path: string) => invoke<void>("open_clip", { path }),
  trimClip: (request: {
    clipId: string;
    startS: number;
    endS: number;
    mode: "lossless" | "precise";
  }) => invoke<Clip>("trim_clip", { request }),
  saveClipEdit: (id: string, edit: ClipEditDecision | null) =>
    invoke<Clip>("save_clip_edit", { id, edit }),
  exportClipEdit: (id: string, mode: "lossless" | "precise") =>
    invoke<Clip>("export_clip_edit", { id, mode }),
  exportClip: (id: string, preset: "vertical" | "webm" | "gif") =>
    invoke<string>("export_clip", { id, preset }),
  renameClip: (id: string, name: string) => invoke<Clip>("rename_clip", { id, name }),
  recycleClip: (id: string) => invoke<void>("recycle_clip", { id }),
  copyClipFile: (path: string) => invoke<void>("copy_clip_file", { path }),
  cleanupClipStorage: () => invoke<number>("cleanup_clip_storage"),

  checkForUpdates: () => invoke<UpdateInfo | null>("check_for_updates"),
  installUpdate: () => invoke<string>("download_and_install_update"),
  getMetricsDiagnostics: () =>
    invoke<MetricsDiagnostics | null>("get_metrics_diagnostics"),
  getMetricsStatus: () => invoke<MetricsStatus>("get_metrics_status"),
  enableFpsCapture: () =>
    invoke<EnableFpsCaptureResult>("enable_fps_capture"),
};
