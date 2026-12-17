import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  AppWindow,
  Circle,
  Clock,
  FolderOpen,
  Gamepad2,
  HardDrive,
  Layers,
  Loader2,
  Mic,
  MicOff,
  Monitor,
  Play,
  RefreshCw,
  Square,
  Trash2,
  TriangleAlert,
  Video,
  X,
} from "lucide-react";
import Button from "../components/ui/Button";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import { cn } from "../lib/cn";
import { db, type CaptureWindowInfo, type Clip, type ClipBufferStatus, type Game, type Recording, type RecordingHealth, type RecordingStatus } from "../lib/db";
import { formatClock, formatDate } from "../lib/format";

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 MB";
  const mb = bytes / (1024 * 1024);
  if (mb < 1) return `${(bytes / 1024).toFixed(0)} KB`;
  if (mb < 1024) return `${mb.toFixed(1)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

function formatDateTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function errorText(value: unknown): string {
  return value instanceof Error ? value.message : String(value);
}

function recordingLabel(recording: Recording): string {
  if (recording.gameName) return recording.gameName;
  if (recording.mode === "game") return "Game window";
  if (recording.mode === "window") return "Window recording";
  return "Screen recording";
}

function RecordingThumb({ recording, onOpen }: { recording: Recording; onOpen: () => void }) {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [recording.thumbPath]);

  const src = recording.thumbPath && !failed ? convertFileSrc(recording.thumbPath) : null;

  return (
    <button
      type="button"
      onClick={onOpen}
      className="group relative grid h-14 w-24 shrink-0 place-items-center overflow-hidden rounded-[6px] border border-[color:var(--border-gold)] bg-black/60"
      aria-label={`Preview ${recordingLabel(recording)}`}
    >
      {src ? (
        <>
          <img
            src={src}
            alt=""
            className="h-full w-full object-cover transition group-hover:scale-105"
            loading="lazy"
            onError={() => setFailed(true)}
          />
          <span className="absolute inset-0 grid place-items-center bg-black/0 opacity-0 transition group-hover:bg-black/25 group-hover:opacity-100">
            <Play size={18} className="text-white drop-shadow" />
          </span>
        </>
      ) : (
        <Play
          size={18}
          className="text-[color:var(--accent-soft)] transition group-hover:scale-110"
        />
      )}
    </button>
  );
}

export default function CapturesPage() {
  const [status, setStatus] = useState<RecordingStatus | null>(null);
  const [recordings, setRecordings] = useState<Recording[]>([]);
  const [games, setGames] = useState<Game[]>([]);
  const [activeIds, setActiveIds] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [preview, setPreview] = useState<Recording | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const [includeAudio, setIncludeAudio] = useState(true);
  const [includeOverlay, setIncludeOverlay] = useState(true);
  const [windowPickerOpen, setWindowPickerOpen] = useState(false);
  const [captureWindows, setCaptureWindows] = useState<CaptureWindowInfo[]>([]);
  const [windowsLoading, setWindowsLoading] = useState(false);
  const [clipStatus, setClipStatus] = useState<ClipBufferStatus | null>(null);
  const [clipMessage, setClipMessage] = useState<string | null>(null);
  const [clipBusy, setClipBusy] = useState(false);
  const [recordingHealth, setRecordingHealth] = useState<RecordingHealth | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [nextStatus, nextRecordings, nextGames, nextActive] = await Promise.all([
        db.getRecordingStatus(),
        db.listRecordings(),
        db.listGames(),
        db.activeSessions(),
      ]);
      setStatus(nextStatus);
      setRecordings(nextRecordings);
      setGames(nextGames);
      setActiveIds(nextActive);
    } catch (value) {
      setError(errorText(value));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    const wire = async () => {
      const offRecording = await listen("recording-started", () => {
        void refresh();
      });
      if (disposed) {
        offRecording();
        return;
      }
      unlisteners.push(offRecording);

      for (const event of ["recording-stopped", "recording-error"]) {
        const off = await listen(event, () => {
          setRecordingHealth(null);
          void refresh();
        });
        if (disposed) {
          off();
          return;
        }
        unlisteners.push(off);
      }

      const offHealth = await listen<RecordingHealth>("recording-health", (event) => {
        setRecordingHealth(event.payload);
      });
      if (disposed) {
        offHealth();
        return;
      }
      unlisteners.push(offHealth);

      for (const event of ["session-started", "session-ended"]) {
        const off = await listen(event, () => {
          void refresh();
        });
        if (disposed) {
          off();
          return;
        }
        unlisteners.push(off);
      }
    };

    void wire().catch(() => {});

    return () => {
      disposed = true;
      unlisteners.forEach((off) => off());
    };
  }, [refresh]);

  useEffect(() => {
    if (!status?.active) return;
    const timer = setInterval(() => {
      if (document.documentElement.classList.contains("is-suspended")) return;
      setNow(Date.now());
    }, 1000);
    return () => clearInterval(timer);
  }, [status?.active]);

  useEffect(() => {
    if (!preview) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setPreview(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [preview]);

  useEffect(() => {
    if (!windowPickerOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setWindowPickerOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [windowPickerOpen]);

  const activeGames = useMemo(() => {
    const byId = new Map(games.map((game) => [game.id, game]));
    return activeIds.map((id) => byId.get(id)).filter((game): game is Game => Boolean(game));
  }, [activeIds, games]);

  const liveSeconds = useMemo(() => {
    if (!status?.active || !status.startedAt) return status?.durationSeconds ?? 0;
    const started = new Date(status.startedAt).getTime();
    if (Number.isNaN(started)) return status.durationSeconds;
    return Math.max(status.durationSeconds, Math.floor((now - started) / 1000));
  }, [now, status]);

  const startRecording = async (input: Parameters<typeof db.startRecording>[0]): Promise<boolean> => {
    if (busy) return false;
    setBusy(true);
    setError(null);
    try {
      await db.startRecording(input);
      await refresh();
      return true;
    } catch (value) {
      setError(errorText(value));
      await refresh();
      return false;
    } finally {
      setBusy(false);
    }
  };

  const loadCaptureWindows = useCallback(async () => {
    setWindowsLoading(true);
    setError(null);
    try {
      setCaptureWindows(await db.listCaptureWindows());
    } catch (value) {
      setError(errorText(value));
    } finally {
      setWindowsLoading(false);
    }
  }, []);

  const openWindowPicker = () => {
    setWindowPickerOpen(true);
    void loadCaptureWindows();
  };

  const recordWindow = async (window: CaptureWindowInfo) => {
    const ok = await startRecording({
      mode: "window",
      windowHwnd: window.hwnd,
      name: window.title,
      includeAudio,
      includeOverlay,
    });
    if (ok) setWindowPickerOpen(false);
  };

  const stopRecording = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await db.stopRecording();
      await refresh();
    } catch (value) {
      setError(errorText(value));
    } finally {
      setBusy(false);
    }
  };

  const removeRecording = async (recording: Recording) => {
    if (!window.confirm(`Delete "${recordingLabel(recording)}"? The video file is removed from disk.`)) {
      return;
    }
    setError(null);
    try {
      await db.deleteRecording(recording.id);
      await refresh();
    } catch (value) {
      setError(errorText(value));
    }
  };

  const openRecording = async (recording: Recording) => {
    try {
      await db.openRecording(recording.path);
    } catch (value) {
      setError(errorText(value));
    }
  };

  const revealRecording = async (recording: Recording) => {
    try {
      await db.revealRecording(recording.path);
    } catch (value) {
      setError(errorText(value));
    }
  };

  // --- Temporary instant-replay debug controls ---------------------------
  const refreshClipStatus = useCallback(async () => {
    try {
      setClipStatus(await db.clipBufferStatus());
    } catch (value) {
      setClipMessage(errorText(value));
    }
  }, []);

  useEffect(() => {
    void refreshClipStatus();
    const timer = setInterval(() => {
      // Do not poll the backend while the launcher is hidden or minimized.
      if (document.documentElement.classList.contains("is-suspended")) return;
      void refreshClipStatus();
    }, 2000);
    return () => clearInterval(timer);
  }, [refreshClipStatus]);

  const toggleClips = async () => {
    setClipBusy(true);
    setClipMessage(null);
    try {
      const settings = await db.getClipSettings();
      const next = { ...settings, enabled: !settings.enabled };
      const status = await db.setClipSettings(next);
      setClipStatus(status);
      setClipMessage(`Clips ${next.enabled ? "enabled" : "disabled"}.`);
    } catch (value) {
      setClipMessage(errorText(value));
    } finally {
      setClipBusy(false);
    }
  };

  const saveClip = async () => {
    setClipBusy(true);
    setClipMessage(null);
    try {
      const clip: Clip = await db.clipSave();
      setClipMessage(
        `Saved ${clip.path.split(/[\\/]/).pop()} — ${clip.durationS.toFixed(1)}s, ${formatBytes(clip.sizeBytes)}`,
      );
    } catch (value) {
      setClipMessage(errorText(value));
    } finally {
      setClipBusy(false);
    }
  };

  const setReplayLength = async (minutes: number) => {
    setClipBusy(true);
    setClipMessage(null);
    try {
      setClipStatus(await db.clipSetSaveLength(minutes));
    } catch (value) {
      setClipMessage(errorText(value));
    } finally {
      setClipBusy(false);
    }
  };

  return (
    <div className="mx-auto w-full max-w-5xl pb-10">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="font-hud text-[12px] uppercase tracking-[0.3em] text-hud-muted">
            SMOZ // captures
          </p>
          <h1 className="mt-2 font-display text-2xl tracking-[0.12em] text-white">
            Recordings
          </h1>
          <p className="mt-1 font-hud text-[12px] uppercase tracking-[0.18em] text-hud-muted">
            Game window, any window, or whole screen — SMOZ overlay optional
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => setIncludeAudio((value) => !value)}
            aria-pressed={includeAudio}
            className={cn(
              "flex items-center gap-1.5 rounded-[8px] border px-2.5 py-2 font-hud text-[11px] uppercase tracking-[0.14em] transition",
              includeAudio
                ? "border-[color:var(--accent-soft)]/50 text-[color:var(--accent-soft)]"
                : "border-[color:var(--border-gold)] text-hud-muted",
            )}
            title={includeAudio ? "Audio will be captured" : "Recording video only"}
          >
            {includeAudio ? <Mic size={13} /> : <MicOff size={13} />}
            Audio
          </button>
          <button
            type="button"
            onClick={() => setIncludeOverlay((value) => !value)}
            aria-pressed={includeOverlay}
            className={cn(
              "flex items-center gap-1.5 rounded-[8px] border px-2.5 py-2 font-hud text-[11px] uppercase tracking-[0.14em] transition",
              includeOverlay
                ? "border-[color:var(--accent-soft)]/50 text-[color:var(--accent-soft)]"
                : "border-[color:var(--border-gold)] text-hud-muted",
            )}
            title={
              includeOverlay
                ? "The SMOZ overlay will be baked into the recording"
                : "The SMOZ overlay will be left out of the recording"
            }
          >
            <Layers size={13} />
            Overlay
          </button>
          {status?.active ? (
            <Button
              variant="danger"
              icon={<Square size={14} />}
              onClick={() => void stopRecording()}
              disabled={busy}
            >
              Stop recording
            </Button>
          ) : (
            <>
              <Button
                variant="secondary"
                icon={<AppWindow size={14} />}
                onClick={openWindowPicker}
                disabled={busy}
              >
                Record window
              </Button>
              <Button
                icon={busy ? <Loader2 size={14} className="animate-spin" /> : <Circle size={14} />}
                onClick={() =>
                  void startRecording({ mode: "monitor", includeAudio, includeOverlay })
                }
                disabled={busy}
              >
                Record screen
              </Button>
            </>
          )}
        </div>
      </div>

      {error && (
        <p className="mt-4 rounded-[8px] border border-[color:var(--accent-warm)]/40 bg-[color:var(--accent-warm)]/10 px-3 py-2 font-hud text-[12px] text-[#FF8C9A]">
          {error}
        </p>
      )}

      <div className="mt-6 grid gap-4 md:grid-cols-[1.4fr_1fr]">
        <HudFrame label="recorder // status" accent="violet">
          {status?.active ? (
            <div className="flex flex-wrap items-center gap-5">
              <span className="flex items-center gap-2 font-hud text-[12px] uppercase tracking-[0.2em] text-[#FF6B6B]">
                <span className="h-2 w-2 animate-pulse rounded-full bg-[#FF4D4D]" />
                Recording
              </span>
              <div>
                <p className="font-hud text-[11px] uppercase tracking-[0.2em] text-hud-muted">
                  Elapsed
                </p>
                <p className="font-display text-lg tracking-[0.1em] text-white">
                  {formatClock(liveSeconds)}
                </p>
              </div>
              <div>
                <p className="font-hud text-[11px] uppercase tracking-[0.2em] text-hud-muted">
                  Target
                </p>
                <p className="font-hud text-[13px] text-white">
                  {status.mode === "game"
                    ? "Game window"
                    : status.mode === "window"
                      ? "Window"
                      : "Whole screen"}
                  {status.auto ? " · automatic" : ""}
                </p>
              </div>
              <div>
                <p className="font-hud text-[11px] uppercase tracking-[0.2em] text-hud-muted">
                  Encoder
                </p>
                <p className="font-hud text-[13px] text-white">{status.encoder ?? "auto"}</p>
              </div>
              {status.audio && (
                <span className="flex items-center gap-1 rounded-full border border-[color:var(--accent-soft)]/40 px-2 py-0.5 font-hud text-[10px] uppercase tracking-[0.12em] text-[color:var(--accent-soft)]">
                  <Mic size={11} />
                  audio
                </span>
              )}
              <div className="min-w-0 flex-1">
                <p className="font-hud text-[11px] uppercase tracking-[0.2em] text-hud-muted">
                  File
                </p>
                <p className="truncate font-hud text-[12px] text-hud-muted/80" title={status.path ?? ""}>
                  {status.path?.split(/[\\/]/).pop() ?? "Starting..."}
                </p>
              </div>
              {recordingHealth && (
                <span
                  className={cn(
                    "flex items-center gap-1 rounded-full border px-2 py-0.5 font-hud text-[10px] uppercase tracking-[0.12em]",
                    recordingHealth.warning
                      ? "border-[#FF6B6B]/60 bg-[#FF6B6B]/10 text-[#FF8C9A]"
                      : "border-emerald-400/40 text-emerald-300",
                  )}
                  title={
                    recordingHealth.warning ??
                    "Encoder keeps up with real time and is not dropping frames"
                  }
                >
                  {recordingHealth.warning ? <TriangleAlert size={11} /> : null}
                  {recordingHealth.speed.toFixed(2)}x · drop {recordingHealth.drop}
                </span>
              )}
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-3">
              <Video size={18} className="text-[color:var(--accent-soft)]" />
              <p className="font-hud text-[12px] uppercase tracking-[0.16em] text-hud-muted">
                Idle. Record the screen, any window, or an active game below.
              </p>
            </div>
          )}
        </HudFrame>

        <HudFrame label="active games // quick record">
          {activeGames.length === 0 ? (
            <p className="font-hud text-[12px] uppercase tracking-[0.16em] text-hud-muted/70">
              Launch a game from your library to record its window.
            </p>
          ) : (
            <div className="space-y-2">
              {activeGames.map((game) => (
                <div key={game.id} className="flex items-center justify-between gap-3">
                  <span className="flex min-w-0 items-center gap-2 font-hud text-[13px] text-white">
                    <Gamepad2 size={14} className="shrink-0 text-[color:var(--accent-soft)]" />
                    <span className="truncate">{game.name}</span>
                  </span>
                  <Button
                    size="sm"
                    variant="secondary"
                    icon={<Circle size={12} />}
                    disabled={busy || Boolean(status?.active) || game.autoRecord}
                    title={game.autoRecord ? "Auto-record is enabled for this game" : undefined}
                    onClick={() =>
                      void startRecording({
                        mode: "game",
                        gameId: game.id,
                        includeAudio,
                        includeOverlay,
                      })
                    }
                  >
                    Record
                  </Button>
                </div>
              ))}
            </div>
          )}
        </HudFrame>
      </div>

      <HudFrame className="mt-6" label="instant replay // debug (temporary)">
        <div className="flex flex-wrap items-center gap-3">
          <Button
            size="sm"
            variant="secondary"
            icon={<Video size={13} />}
            onClick={() => void toggleClips()}
            disabled={clipBusy}
          >
            {clipStatus?.running ? "Disable clips" : "Enable clips"}
          </Button>
          <div className="flex items-center gap-1" role="radiogroup" aria-label="Save last">
            {[1, 2, 3, 5].map((minutes) => (
              <button
                key={minutes}
                type="button"
                role="radio"
                aria-checked={clipStatus?.saveLengthMinutes === minutes}
                disabled={clipBusy}
                onClick={() => void setReplayLength(minutes)}
                className={`rounded border px-2 py-1 font-hud text-[10px] uppercase tracking-[0.1em] disabled:opacity-50 ${
                  clipStatus?.saveLengthMinutes === minutes
                    ? "border-[color:var(--accent-soft)]/70 text-[color:var(--accent-soft)]"
                    : "border-[color:var(--border-gold)] text-hud-muted"
                }`}
              >
                {minutes}m
              </button>
            ))}
          </div>
          <Button
            size="sm"
            icon={<Circle size={13} />}
            onClick={() => void saveClip()}
            disabled={clipBusy || !clipStatus?.running}
          >
            Save last {clipStatus?.saveLengthMinutes ?? 2} min
          </Button>
          <Button
            size="sm"
            variant="ghost"
            onClick={() => void refreshClipStatus()}
            disabled={clipBusy}
          >
            Refresh status
          </Button>
          <span className="font-hud text-[11px] uppercase tracking-[0.14em] text-hud-muted">
            {clipStatus
              ? `${clipStatus.state} · ${clipStatus.segments} seg · ${clipStatus.bufferedSeconds.toFixed(0)}s · ${formatBytes(clipStatus.bufferedBytes)} · ${clipStatus.encoder ?? "no encoder"}`
              : "loading..."}
          </span>
        </div>
        {clipStatus?.message && (
          <p className="mt-2 font-hud text-[12px] text-[#FF8C9A]">{clipStatus.message}</p>
        )}
        {clipMessage && (
          <p className="mt-2 break-all font-hud text-[12px] text-hud-muted">{clipMessage}</p>
        )}
      </HudFrame>

      <HudFrame className="mt-6" label={`library // ${recordings.length} capture${recordings.length === 1 ? "" : "s"}`}>
        {recordings.length === 0 ? (
          <div className="flex flex-col items-center gap-2 py-8 text-center">
            <Video size={26} className="text-hud-muted/50" />
            <p className="font-hud text-[12px] uppercase tracking-[0.18em] text-hud-muted">
              No recordings yet
            </p>
            <p className="font-hud text-[12px] text-hud-muted/60">
              Captures are saved in your Videos folder under SMOZ Launcher.
            </p>
          </div>
        ) : (
          <div className="space-y-2">
            {recordings.map((recording) => (
              <GlassCard
                key={recording.id}
                className={cn(
                  "flex flex-wrap items-center gap-4 p-3",
                  recording.id === status?.id && status?.active && "border-[#FF6B6B]/50",
                )}
              >
                <RecordingThumb
                  recording={recording}
                  onOpen={() => setPreview(recording)}
                />

                <div className="min-w-0 flex-1">
                  <p className="flex items-center gap-2 truncate font-display text-[14px] tracking-[0.06em] text-white">
                    {recording.mode === "game" ? (
                      <Gamepad2 size={13} className="shrink-0 text-[color:var(--accent-soft)]" />
                    ) : recording.mode === "window" ? (
                      <AppWindow size={13} className="shrink-0 text-[color:var(--accent-soft)]" />
                    ) : (
                      <Monitor size={13} className="shrink-0 text-[color:var(--accent-soft)]" />
                    )}
                    <span className="truncate">
                      {recordingLabel(recording)}
                    </span>
                    {recording.auto && (
                      <span className="rounded-full border border-[color:var(--accent-soft)]/40 px-1.5 py-0.5 font-hud text-[10px] uppercase tracking-[0.12em] text-[color:var(--accent-soft)]">
                        auto
                      </span>
                    )}
                    {recording.audio && (
                      <span
                        className="flex items-center gap-1 rounded-full border border-[color:var(--accent-soft)]/40 px-1.5 py-0.5 font-hud text-[10px] uppercase tracking-[0.12em] text-[color:var(--accent-soft)]"
                        title="Includes an AAC audio track"
                      >
                        <Mic size={9} />
                        audio
                      </span>
                    )}
                  </p>
                  <p className="mt-1 flex flex-wrap items-center gap-3 font-hud text-[11px] uppercase tracking-[0.12em] text-hud-muted">
                    <span className="flex items-center gap-1">
                      <Clock size={11} />
                      {formatClock(recording.durationSeconds)}
                    </span>
                    <span className="flex items-center gap-1">
                      <HardDrive size={11} />
                      {formatBytes(recording.sizeBytes)}
                    </span>
                    <span>{formatDate(recording.createdAt)} · {formatDateTime(recording.createdAt)}</span>
                  </p>                </div>

                <div className="flex items-center gap-1.5">
                  <Button
                    size="icon"
                    variant="ghost"
                    title="Open in media player"
                    onClick={() => void openRecording(recording)}
                  >
                    <Play size={14} />
                  </Button>
                  <Button
                    size="icon"
                    variant="ghost"
                    title="Show in folder"
                    onClick={() => void revealRecording(recording)}
                  >
                    <FolderOpen size={14} />
                  </Button>
                  <Button
                    size="icon"
                    variant="ghost"
                    title="Delete recording"
                    disabled={recording.id === status?.id && status?.active}
                    onClick={() => void removeRecording(recording)}
                  >
                    <Trash2 size={14} />
                  </Button>
                </div>
              </GlassCard>
            ))}
          </div>
        )}
      </HudFrame>

      {windowPickerOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-6 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Choose a window to record"
          onClick={() => setWindowPickerOpen(false)}
        >
          <div className="w-full max-w-xl" onClick={(event) => event.stopPropagation()}>
            <div className="mb-2 flex items-center justify-between gap-4">
              <div>
                <p className="font-display text-[15px] tracking-[0.08em] text-white">
                  Record a window
                </p>
                <p className="font-hud text-[11px] uppercase tracking-[0.14em] text-hud-muted">
                  Pick the window to capture · {includeOverlay ? "overlay baked in" : "no overlay"}
                </p>
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => void loadCaptureWindows()}
                  disabled={windowsLoading}
                  aria-label="Refresh window list"
                  title="Refresh window list"
                  className="grid h-8 w-8 place-items-center rounded-[8px] border border-[color:var(--border-gold)] text-hud-muted transition hover:border-[color:var(--accent-soft)]/50 hover:text-white disabled:opacity-50"
                >
                  <RefreshCw size={14} className={windowsLoading ? "animate-spin" : undefined} />
                </button>
                <button
                  type="button"
                  onClick={() => setWindowPickerOpen(false)}
                  aria-label="Close window picker"
                  className="grid h-8 w-8 place-items-center rounded-[8px] border border-[color:var(--border-gold)] text-hud-muted transition hover:border-[color:var(--accent-soft)]/50 hover:text-white"
                >
                  <X size={15} />
                </button>
              </div>
            </div>
            <div className="max-h-[60vh] space-y-1 overflow-y-auto rounded-[10px] border border-[color:var(--border-gold)] bg-[#0b0b12] p-2">
              {windowsLoading && captureWindows.length === 0 ? (
                <div className="flex items-center justify-center gap-2 py-8 font-hud text-[12px] uppercase tracking-[0.16em] text-hud-muted">
                  <Loader2 size={14} className="animate-spin" />
                  Looking for windows...
                </div>
              ) : captureWindows.length === 0 ? (
                <p className="py-8 text-center font-hud text-[12px] uppercase tracking-[0.16em] text-hud-muted/70">
                  No recordable windows found. Open the app or game you want to capture, then
                  refresh.
                </p>
              ) : (
                captureWindows.map((window) => (
                  <button
                    key={`${window.hwnd}-${window.pid}`}
                    type="button"
                    onClick={() => void recordWindow(window)}
                    disabled={busy}
                    className="flex w-full items-center gap-3 rounded-[8px] border border-transparent px-3 py-2 text-left transition hover:border-[color:var(--border-gold)] hover:bg-white/[0.04] disabled:opacity-50"
                  >
                    <AppWindow size={16} className="shrink-0 text-[color:var(--accent-soft)]" />
                    <span className="min-w-0 flex-1">
                      <span className="block truncate font-hud text-[13px] text-white">
                        {window.title}
                      </span>
                      <span className="block truncate font-hud text-[10px] uppercase tracking-[0.12em] text-hud-muted">
                        {window.processName || `PID ${window.pid}`} · {window.width}×
                        {window.height}
                        {window.isForeground ? " · foreground" : ""}
                      </span>
                    </span>
                  </button>
                ))
              )}
            </div>
          </div>
        </div>
      )}

      {preview && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-6 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          onClick={() => setPreview(null)}
        >
          <div
            className="w-full max-w-3xl"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="mb-2 flex items-center justify-between gap-4">
              <p className="truncate font-display text-[15px] tracking-[0.08em] text-white">
                {recordingLabel(preview)}
              </p>
              <button
                type="button"
                onClick={() => setPreview(null)}
                aria-label="Close preview"
                className="grid h-8 w-8 place-items-center rounded-[8px] border border-[color:var(--border-gold)] text-hud-muted transition hover:border-[color:var(--accent-soft)]/50 hover:text-white"
              >
                <X size={15} />
              </button>
            </div>
            <video
              src={convertFileSrc(preview.path)}
              className="w-full rounded-[10px] border border-[color:var(--border-gold)] bg-black"
              controls
              autoPlay
            />
          </div>
        </div>
      )}
    </div>
  );
}
