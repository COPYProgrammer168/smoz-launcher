import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AlertTriangle, Archive, Download, Eye, EyeOff, Gamepad2, HardDrive, KeyRound, Monitor, Power, RefreshCw, Upload, Volume2, VolumeX, Zap } from "lucide-react";
import GlowButton from "../components/GlowButton";
import Button from "../components/ui/Button";
import Select from "../components/ui/Select";
import TextInput from "../components/ui/TextInput";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import HotkeyRecorder from "../components/HotkeyRecorder";
import {
  getOverlayStatus,
  setOverlaySettings,
  type OverlayAnchor,
  type OverlaySettings,
  type OverlayStatus,
} from "../lib/overlay";
import {
  db,
  type ClipBufferStatus,
  type ClipSettings,
  type MetricsDiagnostics,
  type MetricsStatus,
  type UpdateInfo,
} from "../lib/db";
import { pickBackupFile, pickBackupSave } from "../lib/dialog";
import {
  getApiKey,
  getLaunchEffect,
  getLaunchSound,
  setApiKey,
  setLaunchEffect,
  setLaunchSound,
  type LaunchEffect,
} from "../lib/settings";
import { configureLaunchFx } from "../lib/launchFx";
import {
  getSplashEffects as readSplashEffects,
  setSplashEffects as saveSplashEffects,
} from "../lib/splashPrefs";

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 MB";
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb.toFixed(2)} GB`;
  return `${(bytes / (1024 * 1024)).toFixed(0)} MB`;
}

const OVERLAY_ANCHORS: Array<{ value: OverlayAnchor; label: string; position: string }> = [  { value: "top_left", label: "Top left", position: "items-start justify-start" },
  { value: "top_center", label: "Top center", position: "items-start justify-center" },
  { value: "top_right", label: "Top right", position: "items-start justify-end" },
  { value: "center_left", label: "Center left", position: "items-center justify-start" },
  { value: "center", label: "Center", position: "items-center justify-center" },
  { value: "center_right", label: "Center right", position: "items-center justify-end" },
  { value: "bottom_left", label: "Bottom left", position: "items-end justify-start" },
  { value: "bottom_center", label: "Bottom center", position: "items-end justify-center" },
  { value: "bottom_right", label: "Bottom right", position: "items-end justify-end" },
];

function OffsetSlider({
  label,
  value,
  onChange,
  disabled,
}: {
  label: string;
  value: number;
  onChange: (value: number) => void;
  disabled?: boolean;
}) {
  return (
    <label className="block min-w-[180px] flex-1">
      <span className="mb-1.5 flex items-center justify-between font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
        <span>{label}</span>
        <span className="text-white/80">{value > 0 ? "+" : ""}{value} px</span>
      </span>
      <input
        type="range"
        min={-4000}
        max={4000}
        step={1}
        value={value}
        disabled={disabled}
        aria-label={label}
        onChange={(event) => onChange(Number(event.target.value))}
        className="h-2 w-full cursor-pointer appearance-none rounded-full bg-white/10 accent-[color:var(--accent-soft)]"
      />
      <span className="mt-1 flex justify-between text-[10px] text-hud-muted">
        <span>-4000 px</span>
        <span>0</span>
        <span>+4000 px</span>
      </span>
    </label>
  );
}

function formatMetricsDiagnostics(d: MetricsDiagnostics | null): string {
  if (!d) return "No metrics sample yet. Start a game with the overlay enabled.";
  const na = (value: string | number | null | undefined) =>
    value === null || value === undefined || value === "" ? "N/A" : String(value);
  const processes = d.trackedProcesses.length
    ? d.trackedProcesses
        .map(
          (p) =>
            `  ${p.isChosen ? ">" : " "} pid=${p.pid} ${p.name} parent=${na(p.parentPid)} root=${p.isRoot} child=${p.isChild} presenting=${p.isPresenting} presents=${p.presentCount}`,
        )
        .join("\n")
    : "  N/A";
  const counters = d.pdhCounters.length
    ? d.pdhCounters
        .filter((c) => c.matchedGame)
        .map(
          (c) =>
            `  pid=${c.pid} luid=0x${c.luidHigh.toString(16)}:${c.luidLow.toString(16)} engine=${c.engineType} raw=${c.rawValue.toFixed(2)} instance=${c.instance}`,
        )
        .join("\n")
    : "  N/A";
  const adapters = d.adapters.length
    ? d.adapters
        .map(
          (a) =>
            `  ${a.isActive ? ">" : " "} ${a.name} luid=0x${a.luidHigh.toString(16)}:${a.luidLow.toString(16)} dxgi=${na(a.dxgiIndex)} nvml=${na(a.nvmlIndex)} nvmlName=${na(a.nvmlName)} util=${na(a.nvmlUtilizationPercent)} vram=${na(a.nvmlVramUsedMb)}/${na(a.nvmlVramTotalMb)}MB temp=${na(a.nvmlTemperatureC)}C integrated=${a.isIntegrated}`,
        )
        .join("\n")
    : "  N/A";
  const pm = d.presentMon;
  return [
    `updated: ${d.updatedAt}`,
    `root: pid=${na(d.rootPid)} ${na(d.rootName)}  target=${na(d.targetProcess)}  chosen: pid=${na(d.chosenPid)} ${na(d.chosenName)}`,
    `process tree:`,
    processes,
    `presentmon: bundled=${pm.bundled} path=${na(pm.path)} running=${pm.running} status=${pm.status} exit=${na(pm.exitCode)} etwOk=${pm.etwPermissionOk} perfLogUsers=${pm.inPerfLogUsers} elevated=${pm.isElevated} requiresSignOut=${pm.requiresSignOut}`,
    `  command: ${na(pm.command)}`,
    `  last output: ${na(pm.lastOutputLine)}`,
    `  stderr: ${na(pm.stderr)}`,
    `  message: ${na(pm.statusMessage)}`,
    `pdh collections: ${d.pdhCollections}`,
    `pdh counters (game):`,
    counters,
    `adapters:`,
    adapters,
    `raw / displayed:`,
    `  FPS: ${na(d.fps.raw)} / ${na(d.fps.displayed)}  source=${d.fps.source}`,
    `  CPU: ${na(d.cpu.raw)} / ${na(d.cpu.displayed)}  source=${d.cpu.source}`,
    `  CPU(game): ${na(d.cpuGame.raw)} / ${na(d.cpuGame.displayed)}  source=${d.cpuGame.source}`,
    `  GPU: ${na(d.gpu.raw)} / ${na(d.gpu.displayed)}  source=${d.gpu.source}`,
    `  GPU(game): ${na(d.gpuGame.raw)} / ${na(d.gpuGame.displayed)}  source=${d.gpuGame.source}`,
  ].join("\n");
}

export default function SettingsPage() {
  const [key, setKey] = useState("");
  const [visible, setVisible] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [discordEnabled, setDiscordEnabled] = useState(false);
  const [discordStatus, setDiscordStatus] = useState<string | null>(null);
  const [splashEffects, setSplashEffectsState] = useState(() => readSplashEffects());
  const [launchEffect, setLaunchEffectState] = useState<LaunchEffect>("full");
  const [launchSound, setLaunchSoundState] = useState(false);
  const [backupStatus, setBackupStatus] = useState<string | null>(null);
  const [backupBusy, setBackupBusy] = useState<"export" | "restore" | null>(null);
  const [updateStatus, setUpdateStatus] = useState<string | null>(null);
  const [updateBusy, setUpdateBusy] = useState(false);
  const [availableUpdate, setAvailableUpdate] = useState<UpdateInfo | null>(null);
  const [overlayStatus, setOverlayStatus] = useState<OverlayStatus | null>(null);
  const [overlayForm, setOverlayForm] = useState<OverlaySettings | null>(null);
  const [overlayBusy, setOverlayBusy] = useState(false);
  const [overlayDirty, setOverlayDirty] = useState(false);
  const [overlayMessage, setOverlayMessage] = useState<string | null>(null);
  const [metricsDiag, setMetricsDiag] = useState<MetricsDiagnostics | null>(null);
  const [metricsStatus, setMetricsStatus] = useState<MetricsStatus | null>(null);
  const [fpsSetupBusy, setFpsSetupBusy] = useState(false);
  const [fpsSetupMessage, setFpsSetupMessage] = useState<string | null>(null);
  const [startupEnabled, setStartupEnabled] = useState(false);
  const [startupBusy, setStartupBusy] = useState(false);
  const [startupMessage, setStartupMessage] = useState<string | null>(null);
  const [clipSettings, setClipSettings] = useState<ClipSettings | null>(null);
  const [clipStatus, setClipStatus] = useState<ClipBufferStatus | null>(null);
  const [clipBusy, setClipBusy] = useState(false);
  const [clipMessage, setClipMessage] = useState<string | null>(null);
  const [clipStorage, setClipStorage] = useState<[number, number]>([0, 0]);
  const overlayDirtyRef = useRef(false);

  useEffect(() => {
    let cancelled = false;
    void getOverlayStatus()
      .then((current) => {
        if (cancelled) return;
        setOverlayStatus(current);
        setOverlayForm(current.settings);
      })
      .catch(() => {
        if (!cancelled) setOverlayMessage("Overlay settings could not be loaded.");
      });
    let unlisten: (() => void) | undefined;
    void listen<OverlayStatus>("overlay-status", (event) => {
      if (cancelled) return;
      setOverlayStatus(event.payload);
      if (!overlayDirtyRef.current) setOverlayForm(event.payload.settings);
    })
      .then((cleanup) => {
        unlisten = cleanup;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      try {
        const [settings, status] = await Promise.all([
          db.getClipSettings(),
          db.clipBufferStatus(),
        ]);
        if (!cancelled) {
          setClipSettings(settings);
          setClipStatus(status);
        }
      } catch {
        // Clip settings are optional; leave the section in its loading state.
      }
    };
    void load();
    const timer = window.setInterval(() => {
      void db.clipBufferStatus().then((status) => {
        if (!cancelled) setClipStatus(status);
      }).catch(() => {});
    }, 3000);
    // Storage usage walks the clips folder, so refresh it far less often.
    const storageTimer = window.setInterval(() => {
      void db.clipStorageUsage().then((usage) => {
        if (!cancelled) setClipStorage(usage);
      }).catch(() => {});
    }, 30_000);
    void db.clipStorageUsage().then((usage) => {
      if (!cancelled) setClipStorage(usage);
    }).catch(() => {});
    return () => {
      cancelled = true;
      window.clearInterval(timer);
      window.clearInterval(storageTimer);
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    const poll = () => {
      void db
        .getMetricsDiagnostics()
        .then((diagnostics) => {
          if (cancelled) return;
          setMetricsDiag(diagnostics);
          console.log("[SMOZ metrics diagnostics]", diagnostics);
        })
        .catch(() => {
          if (!cancelled) setMetricsDiag(null);
        });
      void db
        .getMetricsStatus()
        .then((status) => {
          if (!cancelled) setMetricsStatus(status);
        })
        .catch(() => {});
    };
    poll();
    const timer = window.setInterval(poll, 1000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, []);

  const enableFpsCapture = async () => {
    setFpsSetupBusy(true);
    setFpsSetupMessage(null);
    try {
      const result = await db.enableFpsCapture();
      setFpsSetupMessage(result.message);
      setMetricsStatus(await db.getMetricsStatus());
    } catch (error) {
      setFpsSetupMessage(String(error));
    } finally {
      setFpsSetupBusy(false);
    }
  };

  useEffect(() => {
    void getApiKey()
      .then(setKey)
      .catch(() => setStatus("Local settings could not be loaded."));
    const saved = window.localStorage.getItem("discordPresence");
    setDiscordEnabled(saved === "true");
    void Promise.all([getLaunchEffect(), getLaunchSound()]).then(([effect, sound]) => {
      setLaunchEffectState(effect);
      setLaunchSoundState(sound);
      configureLaunchFx(effect, sound);
    });
    void db
      .getStartupEnabled()
      .then(setStartupEnabled)
      .catch(() => setStartupMessage("Could not read the Windows startup setting."));
  }, []);

  const save = async () => {
    setBusy(true);
    setStatus(null);
    try {
      await setApiKey(key);
      setStatus(key.trim() ? "API key saved locally." : "API key cleared. Artwork search is off.");
    } catch {
      setStatus("Could not save the key locally.");
    } finally {
      setBusy(false);
    }
  };

  const toggleDiscord = async () => {
    const next = !discordEnabled;
    setDiscordStatus(null);
    try {
      await invoke("discord_toggle_presence", { enabled: next });
      setDiscordEnabled(next);
      window.localStorage.setItem("discordPresence", String(next));
      setDiscordStatus(next ? "Discord presence enabled." : "Discord presence disabled.");
    } catch {
      setDiscordStatus("Discord presence could not be changed.");
    }
  };

  const toggleStartup = async () => {
    const next = !startupEnabled;
    setStartupBusy(true);
    setStartupMessage(null);
    try {
      await db.setStartupEnabled(next);
      setStartupEnabled(next);
      setStartupMessage(
        next
          ? "SMOZ Launcher will open when you sign in to Windows."
          : "SMOZ Launcher will no longer open at Windows login.",
      );
    } catch (error) {
      setStartupMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setStartupBusy(false);
    }
  };

  const toggleSplashEffects = () => {
    const next = !splashEffects;
    setSplashEffectsState(next);
    saveSplashEffects(next);
  };

  const changeLaunchEffect = async (value: string) => {
    const next = value as LaunchEffect;
    setLaunchEffectState(next);
    configureLaunchFx(next, launchSound);
    try {
      await setLaunchEffect(next);
      setStatus("Launch effect saved.");
    } catch {
      setStatus("Could not save the launch effect.");
    }
  };

  const toggleLaunchSound = async () => {
    const next = !launchSound;
    setLaunchSoundState(next);
    configureLaunchFx(launchEffect, next);
    try {
      await setLaunchSound(next);
    } catch {
      setStatus("Could not save the sound setting.");
    }
  };

  const changeOverlay = (patch: Partial<OverlaySettings>) => {
    setOverlayForm((current) => (current ? { ...current, ...patch } : current));
    overlayDirtyRef.current = true;
    setOverlayDirty(true);
    setOverlayMessage(null);
  };

  const saveOverlay = async () => {
    if (!overlayForm) return;
    setOverlayBusy(true);
    setOverlayMessage(null);
    try {
      const saved = await setOverlaySettings(overlayForm);
      setOverlayStatus(saved);
      setOverlayForm(saved.settings);
      overlayDirtyRef.current = false;
      setOverlayDirty(false);
      setOverlayMessage("Overlay settings saved.");
    } catch (error) {
      setOverlayMessage(String(error));
      void getOverlayStatus()
        .then((current) => setOverlayStatus(current))
        .catch(() => {});
    } finally {
      setOverlayBusy(false);
    }
  };

  // --- Clips -------------------------------------------------------------
  const saveClipSettings = async (patch: Partial<ClipSettings>) => {
    if (!clipSettings) return;
    const next = { ...clipSettings, ...patch };
    setClipSettings(next);
    setClipBusy(true);
    setClipMessage(null);
    try {
      const status = await db.setClipSettings(next);
      setClipStatus(status);
      void db.clipStorageUsage().then(setClipStorage).catch(() => {});
      if (status.hotkeyError) setClipMessage(status.hotkeyError);
    } catch (error) {
      setClipMessage(String(error));
    } finally {
      setClipBusy(false);
    }
  };

  const testClip = async () => {
    setClipBusy(true);
    setClipMessage(null);
    try {
      const clip = await db.clipSave(15, 0);
      setClipMessage(
        `Saved ${clip.path.split(/[\\/]/).pop()} — ${clip.durationS.toFixed(1)}s, ${formatBytes(clip.sizeBytes)}`,
      );
    } catch (error) {
      setClipMessage(String(error));
    } finally {
      setClipBusy(false);
    }
  };

  const exportBackup = async () => {    setBackupBusy("export");
    setBackupStatus(null);
    try {
      const path = await pickBackupSave();
      if (!path) return;
      setBackupStatus(await db.exportBackup(path));
    } catch (error) {
      setBackupStatus(String(error));
    } finally {
      setBackupBusy(null);
    }
  };

  const restoreBackup = async () => {
    setBackupBusy("restore");
    setBackupStatus(null);
    try {
      const path = await pickBackupFile();
      if (!path) return;
      if (
        !window.confirm(
          "Restore this backup? Games, sessions and collections with the same IDs are updated. Nothing else is deleted.",
        )
      ) {
        return;
      }
      setBackupStatus(await db.importBackup(path));
    } catch (error) {
      setBackupStatus(String(error));
    } finally {
      setBackupBusy(null);
    }
  };

  const checkUpdates = async () => {
    setUpdateBusy(true);
    setUpdateStatus(null);
    try {
      const update = await db.checkForUpdates();
      setAvailableUpdate(update);
      setUpdateStatus(
        update ? `Version ${update.version} is available.` : "You are on the latest version.",
      );
    } catch (error) {
      setUpdateStatus(String(error));
    } finally {
      setUpdateBusy(false);
    }
  };

  const installUpdate = async () => {
    if (!window.confirm("Download and install the update? SMOZ Launcher will restart.")) {
      return;
    }
    setUpdateBusy(true);
    setUpdateStatus("Downloading update...");
    try {
      setUpdateStatus(await db.installUpdate());
    } catch (error) {
      setUpdateStatus(String(error));
      setUpdateBusy(false);
    }
  };

  return (
    <section className="mx-auto flex min-h-full max-w-3xl flex-col justify-center py-6">
      <header>
        <p className="font-hud text-[12px] uppercase tracking-[0.4em] text-[color:var(--accent-soft)]">
          Configuration
        </p>
        <h1 className="mt-2 font-display text-3xl tracking-[0.12em] text-white">Settings</h1>
        <p className="mt-2 font-hud text-sm tracking-[0.16em] text-[color:var(--accent-soft)]">
          Local preferences for SMOZ Launcher
        </p>
      </header>

      <HudFrame label="clips // instant replay" className="mt-5">
        <GlassCard>
          <div className="flex items-start gap-4">
            <Zap size={22} strokeWidth={1.3} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-start justify-between gap-4">
                <div>
                  <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                    Instant replay
                  </p>
                  <p className="mt-1 max-w-xl text-xs leading-relaxed text-hud-muted">
                    Keeps a rolling game buffer while a SMOZ game session is active. The save
                    length can be changed without restarting capture.
                  </p>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-label="Enable instant replay"
                  aria-checked={clipSettings?.enabled ?? false}
                  disabled={!clipSettings || clipBusy}
                  onClick={() => void saveClipSettings({ enabled: !(clipSettings?.enabled ?? false) })}
                  className={`relative h-7 w-14 shrink-0 rounded-full border transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
                    clipSettings?.enabled
                      ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                      : "border-[color:var(--border-gold)] bg-white/[0.04]"
                  }`}
                >
                  <span
                    className={`absolute top-1/2 h-4 w-4 -translate-y-1/2 rounded-full transition-all ${
                      clipSettings?.enabled
                        ? "left-8 bg-[color:var(--accent-soft)]"
                        : "left-1.5 bg-white/50"
                    }`}
                  />
                </button>
              </div>

              {clipSettings && (
                <div className="mt-5 space-y-5 border-t border-[color:var(--border-gold)] pt-4">
                  <div className="grid gap-4 md:grid-cols-2">
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Save selected length hotkey
                      </p>
                      <HotkeyRecorder
                        value={clipSettings.hotkey}
                        onChange={(hotkey) => void saveClipSettings({ hotkey })}
                        disabled={clipBusy}
                        allowClear
                        placeholder="Press a key (e.g. F8)"
                      />
                      <p className="mt-1 text-[11px] leading-relaxed text-hud-muted/80">
                        Default F8. Saves the selected length plus post-roll.
                      </p>
                      {clipStatus?.hotkeyError && (
                        <p className="mt-1 font-hud text-[11px] text-[#FF8C9A]">
                          {clipStatus.hotkeyError}
                        </p>
                      )}
                    </div>
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Save 5 min hotkey (optional)
                      </p>
                      <HotkeyRecorder
                        value={clipSettings.save5MinHotkey}
                        onChange={(save5MinHotkey) =>
                          void saveClipSettings({ save5MinHotkey })
                        }
                        disabled={clipBusy}
                        allowClear
                        placeholder="Unset"
                      />
                    </div>
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Bookmark hotkey
                      </p>
                      <HotkeyRecorder
                        value={clipSettings.bookmarkHotkey}
                        onChange={(bookmarkHotkey) =>
                          void saveClipSettings({ bookmarkHotkey })
                        }
                        disabled={clipBusy}
                        allowClear
                        placeholder="Shift+F8"
                      />
                      <p className="mt-1 text-[11px] leading-relaxed text-hud-muted/80">
                        Adds a marker to the next saved replay.
                      </p>
                    </div>
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Clips folder
                      </p>
                      <TextInput
                        value={clipSettings.clipsFolder}
                        placeholder="Videos\SMOZ Launcher\Clips"
                        onChange={(event) =>
                          setClipSettings({ ...clipSettings, clipsFolder: event.target.value })
                        }
                        onBlur={() => void saveClipSettings({ clipsFolder: clipSettings.clipsFolder })}
                      />
                      <p className="mt-1 text-[11px] leading-relaxed text-hud-muted/80">
                        Leave empty to use your Videos folder.
                      </p>
                    </div>
                  </div>

                  <div className="grid gap-4 md:grid-cols-2">
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Bitrate ({clipSettings.bitrateMbps} Mbps)
                      </p>
                      <input
                        type="range"
                        min={8}
                        max={20}
                        step={1}
                        value={clipSettings.bitrateMbps}
                        onChange={(event) =>
                          setClipSettings({
                            ...clipSettings,
                            bitrateMbps: Number(event.target.value),
                          })
                        }
                        onPointerUp={() =>
                          void saveClipSettings({ bitrateMbps: clipSettings.bitrateMbps })
                        }
                        className="mt-3 w-full accent-[color:var(--accent-soft)]"
                      />
                    </div>
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Save last
                      </p>
                      <div className="flex flex-wrap gap-2" role="radiogroup" aria-label="Save last">
                        {[1, 2, 3, 5].map((minutes) => (
                          <button
                            key={minutes}
                            type="button"
                            role="radio"
                            aria-checked={clipSettings.saveLengthMinutes === minutes}
                            disabled={clipBusy}
                            onClick={() =>
                              void saveClipSettings({ saveLengthMinutes: minutes })
                            }
                            className={`rounded border px-3 py-2 font-hud text-[11px] uppercase tracking-[0.12em] transition disabled:opacity-50 ${
                              clipSettings.saveLengthMinutes === minutes
                                ? "border-[color:var(--accent-soft)]/70 bg-[color:var(--accent-soft)]/15 text-[color:var(--accent-soft)]"
                                : "border-[color:var(--border-gold)] text-hud-muted hover:text-white"
                            }`}
                          >
                            {minutes} min
                          </button>
                        ))}
                      </div>
                      {(() => {
                        const minutes = Math.max(
                          clipSettings.saveLengthMinutes,
                          clipSettings.save5MinHotkey.trim() ? 5 : 0,
                        );
                        const seconds = minutes * 60 + clipSettings.postRollSeconds;
                        const estimate = (clipSettings.bitrateMbps * 1_000_000 * seconds * 1.2) / 8;
                        return (
                          <p className="mt-2 text-[11px] leading-relaxed text-hud-muted/80">
                            Estimated ring use: {formatBytes(estimate)} (includes 20% margin)
                          </p>
                        );
                      })()}
                    </div>
                  </div>

                  <div className="grid gap-4 md:grid-cols-3">
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Clip audio
                      </p>
                      <Select
                        value={clipSettings.audioMode}
                        onChange={(value) =>
                          void saveClipSettings({
                            audioMode: value as ClipSettings["audioMode"],
                          })
                        }
                        options={[
                          { value: "off", label: "No audio" },
                          { value: "system", label: "System audio" },
                          { value: "game_only", label: "Game only" },
                        ]}
                      />
                      <p className="mt-1 text-[10px] leading-relaxed text-hud-muted/70">
                        Game-only uses process loopback (Windows 10 2004+) and falls back to
                        system audio if unavailable.
                      </p>
                    </div>
                    <div className="space-y-2">
                      <label className="flex items-center gap-2 font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted">
                        <input
                          type="checkbox"
                          className="h-4 w-4 accent-[color:var(--accent-soft)]"
                          checked={clipSettings.microphone}
                          onChange={(event) =>
                            void saveClipSettings({ microphone: event.target.checked })
                          }
                        />
                        Microphone track
                      </label>
                      <p className="text-[10px] leading-relaxed text-hud-muted/70">
                        Saved as a separate audio track.
                      </p>
                    </div>
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Mic level ({Math.round(clipSettings.microphoneLevel * 100)}%)
                      </p>
                      <input
                        type="range"
                        min={0}
                        max={2}
                        step={0.05}
                        value={clipSettings.microphoneLevel}
                        disabled={!clipSettings.microphone}
                        onChange={(event) =>
                          setClipSettings({
                            ...clipSettings,
                            microphoneLevel: Number(event.target.value),
                          })
                        }
                        onPointerUp={() =>
                          void saveClipSettings({
                            microphoneLevel: clipSettings.microphoneLevel,
                          })
                        }
                        className="mt-3 w-full accent-[color:var(--accent-soft)] disabled:opacity-40"
                      />
                    </div>
                  </div>

                  <div className="grid gap-4 md:grid-cols-3">
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Hardware H.264 encoder
                      </p>
                      <Select
                        value={clipSettings.encoder}
                        onChange={(value) =>
                          void saveClipSettings({ encoder: value as ClipSettings["encoder"] })
                        }
                        options={[
                          { value: "auto", label: "Auto" },
                          { value: "nvenc", label: "NVIDIA NVENC" },
                          { value: "quick_sync", label: "Intel Quick Sync" },
                          { value: "amf", label: "AMD AMF" },
                        ]}
                      />
                      <p className="mt-1 text-[10px] text-hud-muted/70">
                        Replay output is always 1920×1080 at 60 fps.
                      </p>
                    </div>
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Frame mode
                      </p>
                      <Select
                        value={clipSettings.frameMode}
                        onChange={(value) =>
                          void saveClipSettings({ frameMode: value as ClipSettings["frameMode"] })
                        }
                        options={[
                          { value: "fit", label: "Fit" },
                          { value: "crop", label: "Crop" },
                          { value: "stretch", label: "Stretch (not recommended)" },
                        ]}
                      />
                      <p className="mt-1 text-[10px] text-hud-muted/70">
                        Fit keeps the full game image; Crop fills the canvas.
                      </p>
                    </div>
                    <div className={clipSettings.frameMode === "fit" ? "" : "opacity-50"}>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Fit background
                      </p>
                      <Select
                        value={clipSettings.fitBackground}
                        disabled={clipSettings.frameMode !== "fit"}
                        onChange={(value) =>
                          void saveClipSettings({
                            fitBackground: value as ClipSettings["fitBackground"],
                          })
                        }
                        options={[
                          { value: "blur", label: "Blurred, dimmed copy" },
                          { value: "black", label: "Black bars" },
                        ]}
                      />
                    </div>
                  </div>

                  <div className="grid gap-4 md:grid-cols-3">
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Post-roll ({clipSettings.postRollSeconds}s)
                      </p>
                      <input
                        type="range"
                        min={0}
                        max={10}
                        step={1}
                        value={clipSettings.postRollSeconds}
                        onChange={(event) =>
                          setClipSettings({
                            ...clipSettings,
                            postRollSeconds: Number(event.target.value),
                          })
                        }
                        onPointerUp={() =>
                          void saveClipSettings({ postRollSeconds: clipSettings.postRollSeconds })
                        }
                        className="mt-3 w-full accent-[color:var(--accent-soft)]"
                      />
                    </div>
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Max storage ({clipSettings.maxStorageGb} GB)
                      </p>
                      <input
                        type="range"
                        min={1}
                        max={100}
                        step={1}
                        value={clipSettings.maxStorageGb}
                        onChange={(event) =>
                          setClipSettings({
                            ...clipSettings,
                            maxStorageGb: Number(event.target.value),
                          })
                        }
                        onPointerUp={() =>
                          void saveClipSettings({ maxStorageGb: clipSettings.maxStorageGb })
                        }
                        className="mt-3 w-full accent-[color:var(--accent-soft)]"
                      />
                    </div>
                    <div className="space-y-2">
                      <label className="flex items-center gap-2 font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted">
                        <input
                          type="checkbox"
                          className="h-4 w-4 accent-[color:var(--accent-soft)]"
                          checked={clipSettings.includeOverlay}
                          onChange={(event) =>
                            void saveClipSettings({ includeOverlay: event.target.checked })
                          }
                        />
                        Include HUD overlay in saved clips
                      </label>
                      <p className="font-hud text-[10px] leading-relaxed text-hud-muted/70">
                        The HUD stays visible over the game. When enabled, it is also captured in saved clips.
                      </p>
                      <label className="flex items-center gap-2 font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted">
                        <input
                          type="checkbox"
                          className="h-4 w-4 accent-[color:var(--accent-soft)]"
                          checked={clipSettings.saveSound}
                          onChange={(event) =>
                            void saveClipSettings({ saveSound: event.target.checked })
                          }
                        />
                        Play a sound on save
                      </label>
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-4 border-t border-[color:var(--border-gold)] pt-4">
                    <GlowButton
                      size="sm"
                      disabled={clipBusy || !clipStatus?.running}
                      onClick={() => void testClip()}
                    >
                      {clipBusy ? "Saving..." : "Test clip"}
                    </GlowButton>
                    <span className="font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted">
                      Buffer: {clipStatus?.state ?? "unknown"} · {clipStatus?.segments ?? 0} segments ·{" "}
                      {(clipStatus?.bufferedSeconds ?? 0).toFixed(0)}s ·{" "}
                      {clipStatus?.encoder ?? "no encoder"}
                    </span>
                    <span className="font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted">
                      Disk: {formatBytes(clipStorage[0])} /{" "}
                      {formatBytes(clipStorage[1])}
                    </span>
                  </div>
                  {clipMessage && (
                    <p className="break-words font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted">
                      {clipMessage}
                    </p>
                  )}
                </div>
              )}
            </div>
          </div>
        </GlassCard>
      </HudFrame>

      <HudFrame label="artwork // provider" className="mt-8">
        <GlassCard>
          <div className="flex items-start gap-4">
            <KeyRound size={22} strokeWidth={1.3} className="mt-1 shrink-0 text-[color:var(--accent-soft)]" />
            <div className="flex-1">
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                SteamGridDB API key
              </p>
              <p className="mt-1 text-xs leading-relaxed text-hud-muted">
                Optional. Add a key to search for cover art and banners in Add/Edit Game. The key is
                stored in this app's local settings file. Without it, the launcher works fully
                offline with images you choose yourself.
              </p>
              <div className="mt-4 flex gap-2">
                <TextInput
                  wrapClassName="flex-1"
                  type={visible ? "text" : "password"}
                  value={key}
                  onChange={(event) => setKey(event.target.value)}
                  placeholder="Paste your API key"
                  className="font-mono text-[13px]"
                />
                <Button
                  variant="secondary"
                  size="icon"
                  aria-label={visible ? "Hide key" : "Show key"}
                  onClick={() => setVisible((value) => !value)}
                  className="h-10 w-10 shrink-0"
                  icon={visible ? <EyeOff size={15} /> : <Eye size={15} />}
                />
              </div>
              <div className="mt-4 flex items-center gap-4">
                <GlowButton size="sm" disabled={busy} onClick={() => void save()}>
                  {busy ? "Saving..." : "Save key"}
                </GlowButton>
                {status && (
                  <span className="font-hud text-[12px] uppercase tracking-[0.14em] text-[color:var(--accent-soft)]">
                    {status}
                  </span>
                )}
              </div>
            </div>
          </div>
        </GlassCard>
      </HudFrame>

      <HudFrame label="overlay // in-game hud" className="mt-5">
        <GlassCard>
          <div className="flex items-start gap-4">
            <Monitor size={22} strokeWidth={1.3} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-start justify-between gap-4">
                <div>
                  <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                    In-game overlay
                  </p>
                  <p className="mt-1 max-w-xl text-xs leading-relaxed text-hud-muted">
                    Shows FPS, CPU and GPU over a running game. The overlay is click-through, never
                    takes focus, and hides automatically when the game closes. Use Borderless or
                    Windowed mode; exclusive fullscreen cannot display overlays.
                  </p>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-label="Enable in-game overlay"
                  aria-checked={overlayForm?.enabled ?? false}
                  disabled={!overlayForm}
                  onClick={() => changeOverlay({ enabled: !(overlayForm?.enabled ?? false) })}
                  className={`relative h-7 w-14 shrink-0 rounded-full border transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
                    overlayForm?.enabled
                      ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                      : "border-[color:var(--border-gold)] bg-white/[0.04]"
                  }`}
                >
                  <span
                    className={`absolute top-1/2 h-4 w-4 -translate-y-1/2 rounded-full transition-all ${
                      overlayForm?.enabled
                        ? "left-8 bg-[color:var(--accent-soft)]"
                        : "left-1.5 bg-white/50"
                    }`}
                  />
                </button>
              </div>

              {overlayForm ? (
                <div className="mt-5 border-t border-[color:var(--border-gold)] pt-4">
                  <div className="flex flex-wrap items-center justify-between gap-4">
                    <div>
                      <p className="font-hud text-[12px] uppercase tracking-[0.2em] text-[color:var(--accent-soft)]">
                        Auto-show on game launch
                      </p>
                      <p className="mt-1 text-xs leading-relaxed text-hud-muted">
                        Toggle the HUD automatically whenever a SMOZ session starts.
                      </p>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      aria-label="Auto-show overlay"
                      aria-checked={overlayForm.autoShow}
                      onClick={() => changeOverlay({ autoShow: !overlayForm.autoShow })}
                      className={`relative h-7 w-14 shrink-0 rounded-full border transition-colors ${
                        overlayForm.autoShow
                          ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                          : "border-[color:var(--border-gold)] bg-white/[0.04]"
                      }`}
                    >
                      <span
                        className={`absolute top-1/2 h-4 w-4 -translate-y-1/2 rounded-full transition-all ${
                          overlayForm.autoShow
                            ? "left-8 bg-[color:var(--accent-soft)]"
                            : "left-1.5 bg-white/50"
                        }`}
                      />
                    </button>
                  </div>

                  <div className="mt-5 grid gap-4 md:grid-cols-2">
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Show / hide hotkey
                      </p>
                      <HotkeyRecorder
                        value={overlayForm.hotkey}
                        onChange={(hotkey) => changeOverlay({ hotkey })}
                        disabled={overlayBusy}
                      />
                    </div>
                    <div>
                      <p className="mb-1 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Cycle position hotkey (optional)
                      </p>
                      <HotkeyRecorder
                        value={overlayForm.layoutHotkey}
                        onChange={(layoutHotkey) => changeOverlay({ layoutHotkey })}
                        disabled={overlayBusy}
                        allowClear
                        placeholder="Not set"
                      />
                    </div>
                  </div>

                  <div className="mt-5 flex flex-wrap items-end gap-x-8 gap-y-4">
                    <div>
                      <p className="mb-1.5 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                        Anchor
                      </p>
                      <div className="flex items-center gap-3">
                        <div className="grid grid-cols-3 gap-1">
                          {OVERLAY_ANCHORS.map((option) => {
                            const selected = overlayForm.anchor === option.value;
                            return (
                              <button
                                key={option.value}
                                type="button"
                                aria-label={`Anchor ${option.label}`}
                                aria-pressed={selected}
                                onClick={() => changeOverlay({ anchor: option.value })}
                                className={`h-8 w-8 rounded-[3px] border transition-colors ${
                                  selected
                                    ? "border-[color:var(--accent-soft)]/70 bg-[color:var(--accent-soft)]/10"
                                    : "border-[color:var(--border-gold)] bg-white/[0.03] hover:border-[color:var(--accent-soft)]/40"
                                }`}
                              >
                                <span className={`flex h-full w-full p-1.5 ${option.position}`}>
                                  <span
                                    className={`h-1.5 w-1.5 rounded-full ${
                                      selected ? "bg-[color:var(--accent-soft)]" : "bg-white/25"
                                    }`}
                                  />
                                </span>
                              </button>
                            );
                          })}
                        </div>
                        <span className="font-hud text-[11px] uppercase tracking-[0.13em] text-white/80">
                          {OVERLAY_ANCHORS.find((option) => option.value === overlayForm.anchor)?.label}
                        </span>
                      </div>
                    </div>
                    <div className="grid min-w-[280px] flex-1 grid-cols-1 gap-3 sm:grid-cols-2">
                      <OffsetSlider
                        label="Offset X"
                        value={overlayForm.offsetX}
                        onChange={(offsetX) => changeOverlay({ offsetX })}
                        disabled={overlayBusy}
                      />
                      <OffsetSlider
                        label="Offset Y"
                        value={overlayForm.offsetY}
                        onChange={(offsetY) => changeOverlay({ offsetY })}
                        disabled={overlayBusy}
                      />
                    </div>
                  </div>

                  <div className="mt-5 border-t border-[color:var(--border-gold)] pt-4">
                    <div className="flex flex-wrap items-end gap-x-8 gap-y-4">
                      <div>
                        <p className="mb-1.5 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                          Frame animation
                        </p>
                        <Select
                          label="Frame animation"
                          value={overlayForm.thunderStyle}
                          onChange={(value) =>
                            changeOverlay({ thunderStyle: value as OverlaySettings["thunderStyle"] })
                          }
                          options={[
                            { value: "thunder_loop", label: "Thunder loop" },
                            { value: "neon_pulse", label: "Neon pulse" },
                            { value: "gradient_flow", label: "Gradient flow" },
                            { value: "off", label: "Off" },
                          ]}
                        />
                      </div>
                      <div>
                        <p className="mb-1.5 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                          Thunder speed
                        </p>
                        <Select
                          label="Thunder speed"
                          value={overlayForm.thunderSpeed}
                          onChange={(value) =>
                            changeOverlay({ thunderSpeed: value as OverlaySettings["thunderSpeed"] })
                          }
                          options={[
                            { value: "slow", label: "Slow" },
                            { value: "normal", label: "Normal" },
                            { value: "fast", label: "Fast" },
                          ]}
                          disabled={overlayForm.thunderStyle !== "thunder_loop"}
                        />
                      </div>
                      <div className="min-w-[200px] flex-1">
                        <p className="mb-1.5 flex items-center justify-between font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                          <span>Background opacity</span>
                          <span className="text-white/80">{overlayForm.backgroundOpacity}%</span>
                        </p>
                        <input
                          type="range"
                          min={0}
                          max={100}
                          step={1}
                          value={overlayForm.backgroundOpacity}
                          disabled={overlayBusy}
                          aria-label="Background opacity"
                          onChange={(event) =>
                            changeOverlay({ backgroundOpacity: Number(event.target.value) })
                          }
                          className="h-2 w-full cursor-pointer appearance-none rounded-full bg-white/10 accent-[color:var(--accent-soft)]"
                        />
                        <p className="mt-1 text-[11px] leading-relaxed text-hud-muted">
                          Only the glass background. Text, numbers and the frame stay fully opaque.
                        </p>
                      </div>
                      <div className="min-w-[200px] flex-1">
                        <p className="mb-1.5 flex items-center justify-between font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                          <span>Scale</span>
                          <span className="text-white/80">{overlayForm.scale}%</span>
                        </p>
                        <input
                          type="range"
                          min={50}
                          max={250}
                          step={1}
                          value={overlayForm.scale}
                          disabled={overlayBusy}
                          aria-label="Overlay scale"
                          onChange={(event) =>
                            changeOverlay({ scale: Number(event.target.value) })
                          }
                          className="h-2 w-full cursor-pointer appearance-none rounded-full bg-white/10 accent-[color:var(--accent-soft)]"
                        />
                        <p className="mt-1 text-[11px] leading-relaxed text-hud-muted">
                          Controls the size of the entire HUD. 50% = small, 250% = large.
                        </p>
                      </div>
                    </div>

                    <div className="mt-4 flex flex-wrap items-center justify-between gap-4">
                      <div>
                        <p className="font-hud text-[11px] uppercase tracking-[0.16em] text-white/80">
                          Always animate (ignore Windows reduced-motion)
                        </p>
                        <p className="mt-1 max-w-lg text-[11px] leading-relaxed text-hud-muted">
                          Keeps the frame animation running even when Windows requests reduced
                          motion. Default off; otherwise a static soft glow is shown.
                        </p>
                      </div>
                      <button
                        type="button"
                        role="switch"
                        aria-label="Always animate"
                        aria-checked={overlayForm.alwaysAnimate}
                        onClick={() => changeOverlay({ alwaysAnimate: !overlayForm.alwaysAnimate })}
                        className={`relative h-7 w-14 shrink-0 rounded-full border transition-colors ${
                          overlayForm.alwaysAnimate
                            ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                            : "border-[color:var(--border-gold)] bg-white/[0.04]"
                        }`}
                      >
                        <span
                          className={`absolute top-1/2 h-4 w-4 -translate-y-1/2 rounded-full transition-all ${
                            overlayForm.alwaysAnimate
                              ? "left-8 bg-[color:var(--accent-soft)]"
                              : "left-1.5 bg-white/50"
                          }`}
                        />
                      </button>
                    </div>

                    <div className="mt-4 flex flex-wrap items-center justify-between gap-4">
                      <div>
                        <p className="font-hud text-[11px] uppercase tracking-[0.16em] text-white/80">
                          Low impact mode
                        </p>
                        <p className="mt-1 max-w-lg text-[11px] leading-relaxed text-hud-muted">
                          Disables all frame animation to save power. The overlay itself is
                          unaffected.
                        </p>
                      </div>
                      <button
                        type="button"
                        role="switch"
                        aria-label="Low impact mode"
                        aria-checked={overlayForm.lowImpact}
                        onClick={() => changeOverlay({ lowImpact: !overlayForm.lowImpact })}
                        className={`relative h-7 w-14 shrink-0 rounded-full border transition-colors ${
                          overlayForm.lowImpact
                            ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                            : "border-[color:var(--border-gold)] bg-white/[0.04]"
                        }`}
                      >
                        <span
                          className={`absolute top-1/2 h-4 w-4 -translate-y-1/2 rounded-full transition-all ${
                            overlayForm.lowImpact
                              ? "left-8 bg-[color:var(--accent-soft)]"
                              : "left-1.5 bg-white/50"
                          }`}
                        />
                      </button>
                    </div>
                  </div>

                  <div className="mt-5 flex flex-wrap items-center gap-4">
                    <GlowButton
                      size="sm"
                      disabled={overlayBusy || !overlayDirty}
                      onClick={() => void saveOverlay()}
                    >
                      {overlayBusy ? "Saving..." : "Save overlay settings"}
                    </GlowButton>
                    {overlayDirty && (
                      <span className="font-hud text-[11px] uppercase tracking-[0.13em] text-amber-200/80">
                        Unsaved changes
                      </span>
                    )}
                    {overlayMessage && (
                      <span className="break-words font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted">
                        {overlayMessage}
                      </span>
                    )}
                  </div>

                  <div className="mt-4 flex flex-wrap gap-x-5 gap-y-2 border-t border-[color:var(--border-gold)] pt-3 font-hud text-[10px] uppercase tracking-[0.13em] text-hud-muted">
                    <span>
                      Game:{" "}
                      {overlayStatus?.gameRunning
                        ? overlayStatus.gameWindowFound
                          ? "window found"
                          : "waiting for window"
                        : "not running"}
                    </span>
                    <span>HUD: {overlayStatus?.visible ? "visible" : "hidden"}</span>
                    <span>
                      Auto-size: {overlayStatus ? `${overlayStatus.contentWidth} x ${overlayStatus.contentHeight}` : "--"}
                    </span>
                  </div>

                  {(overlayStatus?.hotkeyError || overlayStatus?.layoutHotkeyError) && (
                    <div className="mt-3 space-y-1">
                      {overlayStatus.hotkeyError && (
                        <p className="break-words font-hud text-[11px] uppercase tracking-[0.12em] text-red-300">
                          {overlayStatus.hotkeyError}
                        </p>
                      )}
                      {overlayStatus.layoutHotkeyError && (
                        <p className="break-words font-hud text-[11px] uppercase tracking-[0.12em] text-red-300">
                          {overlayStatus.layoutHotkeyError}
                        </p>
                      )}
                    </div>
                  )}

                  {overlayStatus?.exclusiveFullscreen && (
                    <div className="mt-3 flex items-start gap-2 rounded-[3px] border border-amber-300/25 bg-amber-300/[0.07] px-3 py-2">
                      <AlertTriangle size={14} className="mt-0.5 shrink-0 text-amber-300" />
                      <p className="font-hud text-[10px] uppercase leading-relaxed tracking-[0.12em] text-amber-100/80">
                        Exclusive fullscreen detected. Switch the game to Borderless or Windowed to
                        see the overlay.
                      </p>
                    </div>
                  )}
                </div>
              ) : (
                <p className="mt-4 font-hud text-[11px] uppercase tracking-[0.14em] text-hud-muted">
                  Loading overlay settings...
                </p>
              )}
            </div>
          </div>
        </GlassCard>
      </HudFrame>

      <HudFrame label="metrics // diagnostics" className="mt-5">
        <GlassCard>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                Metrics diagnostics
              </p>
              <p className="mt-1 text-xs leading-relaxed text-hud-muted">
                Live collection state for the in-game overlay. Also logged to the browser console.
              </p>
            </div>
            <div className="flex items-center gap-2">
              {metricsStatus && !metricsStatus.inPerfLogUsers && !metricsStatus.isElevated && (
                <GlowButton
                  size="sm"
                  variant="violet"
                  disabled={fpsSetupBusy}
                  onClick={() => void enableFpsCapture()}
                >
                  {fpsSetupBusy ? "Requesting..." : "Enable FPS capture"}
                </GlowButton>
              )}
              <GlowButton
                size="sm"
                icon={<RefreshCw size={13} />}
                onClick={() => {
                  void db.getMetricsDiagnostics().then(setMetricsDiag);
                  void db.getMetricsStatus().then(setMetricsStatus);
                }}
              >
                Refresh
              </GlowButton>
            </div>
          </div>
          {metricsStatus && (
            <p className="mt-3 font-hud text-[11px] uppercase tracking-[0.13em] text-hud-muted">
              FPS capture: {metricsStatus.fpsStatus.replace("_", " ")} · elevated:{" "}
              {metricsStatus.isElevated ? "yes" : "no"} · Performance Log Users:{" "}
              {metricsStatus.inPerfLogUsers ? "yes" : "no"} · sampling:{" "}
              {metricsStatus.samplingActive ? "active" : "idle"} · sampler CPU:{" "}
              {metricsStatus.samplerCpuPercent === null
                ? "N/A"
                : `${metricsStatus.samplerCpuPercent.toFixed(2)}%`}
              {metricsStatus.fpsStatusMessage ? ` — ${metricsStatus.fpsStatusMessage}` : ""}
            </p>
          )}
          {fpsSetupMessage && (
            <p className="mt-2 font-hud text-[11px] uppercase leading-relaxed tracking-[0.13em] text-amber-200/80">
              {fpsSetupMessage}
            </p>
          )}
          <pre className="mt-4 max-h-[420px] overflow-auto whitespace-pre-wrap rounded-[6px] border border-[color:var(--border-gold)] bg-black/40 p-3 font-mono text-[11px] leading-relaxed text-hud-muted">
            {formatMetricsDiagnostics(metricsDiag)}
          </pre>
        </GlassCard>
      </HudFrame>

      <HudFrame label="discord // presence" className="mt-5">
        <GlassCard className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-start gap-4">
            <Gamepad2 size={22} strokeWidth={1.3} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
            <div>
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                Discord Rich Presence
              </p>
              <p className="mt-1 text-xs leading-relaxed text-hud-muted">
                Show the game you are playing and your session timer on your Discord profile.
              </p>
              {discordStatus && (
                <p className="mt-2 font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                  {discordStatus}
                </p>
              )}
            </div>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={discordEnabled}
            onClick={() => void toggleDiscord()}
            className={`relative h-7 w-14 shrink-0 rounded-full border transition-colors ${
              discordEnabled
                ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                : "border-[color:var(--border-gold)] bg-white/[0.04]"
            }`}
          >
            <span
              className={`absolute top-1/2 h-4 w-4 -translate-y-1/2 rounded-full transition-all ${
                discordEnabled
                  ? "left-8 bg-[color:var(--accent-soft)]"
                  : "left-1.5 bg-white/50"
              }`}
            />
          </button>
        </GlassCard>
      </HudFrame>

      <HudFrame label="startup // windows" className="mt-5">
        <GlassCard className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-start gap-4">
            <Power size={22} strokeWidth={1.3} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
            <div>
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                Open SMOZ at Windows login
              </p>
              <p className="mt-1 max-w-lg text-xs leading-relaxed text-hud-muted">
                Starts SMOZ Launcher automatically when you sign in to Windows. Turn this off to
                open the launcher manually.
              </p>
              {startupMessage && (
                <p className="mt-2 font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                  {startupMessage}
                </p>
              )}
            </div>
          </div>
          <button
            type="button"
            role="switch"
            aria-label="Open SMOZ at Windows login"
            aria-checked={startupEnabled}
            disabled={startupBusy}
            onClick={() => void toggleStartup()}
            className={`relative h-7 w-14 shrink-0 rounded-full border transition-colors disabled:cursor-wait disabled:opacity-60 ${
              startupEnabled
                ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                : "border-[color:var(--border-gold)] bg-white/[0.04]"
            }`}
          >
            <span
              className={`absolute top-1/2 h-4 w-4 -translate-y-1/2 rounded-full transition-all ${
                startupEnabled
                  ? "left-8 bg-[color:var(--accent-soft)]"
                  : "left-1.5 bg-white/50"
              }`}
            />
          </button>
        </GlassCard>
      </HudFrame>

      <HudFrame label="splash // effects" className="mt-5">
        <GlassCard className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-start gap-4">
            <Zap size={22} strokeWidth={1.3} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
            <div>
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                Startup thunder FX
              </p>
              <p className="mt-1 text-xs leading-relaxed text-hud-muted">
                Lightning strikes, screen flash and the logo slash on the startup screen. Turn off
                for a calm start.
              </p>
              <p className="mt-2 font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                Applied the next time SMOZ starts.
              </p>
            </div>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={splashEffects}
            onClick={toggleSplashEffects}
            className={`relative h-7 w-14 shrink-0 rounded-full border transition-colors ${
              splashEffects
                ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                : "border-[color:var(--border-gold)] bg-white/[0.04]"
            }`}
          >
            <span
              className={`absolute top-1/2 h-4 w-4 -translate-y-1/2 rounded-full transition-all ${
                splashEffects
                  ? "left-8 bg-[color:var(--accent-soft)]"
                  : "left-1.5 bg-white/50"
              }`}
            />
          </button>
        </GlassCard>
      </HudFrame>

      <HudFrame label="launch // effect" className="mt-5">
        <GlassCard>
          <div className="flex flex-wrap items-center justify-between gap-4">
            <div className="flex items-start gap-4">
              <Zap size={22} strokeWidth={1.3} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
              <div>
                <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                  Launch effect
                </p>
                <p className="mt-1 max-w-md text-xs leading-relaxed text-hud-muted">
                  Circular sci-fi HUD with spinning rings and lightning when a game starts. Full
                  adds electric arcs around the ring. Low keeps the rings only. Reduced is a
                  static ring. Off shows a small toast.
                </p>
              </div>
            </div>
            <Select
              label="Launch effect"
              value={launchEffect}
              onChange={(value) => void changeLaunchEffect(value)}
              options={[
                { value: "full", label: "Full" },
                { value: "low", label: "Low" },
                { value: "reduced", label: "Reduced" },
                { value: "off", label: "Off" },
              ]}
            />
          </div>
          <div className="mt-5 flex flex-wrap items-center justify-between gap-4 border-t border-[color:var(--border-gold)] pt-4">
            <div>
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                Launch sound
              </p>
              <p className="mt-1 max-w-md text-xs leading-relaxed text-hud-muted">
                A synthesized whoosh, thunder crack and low rumble synced to the lightning. No
                audio files.
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-label="Launch sound"
              aria-checked={launchSound}
              onClick={() => void toggleLaunchSound()}
              className={`relative h-7 w-14 shrink-0 rounded-full border transition-colors ${
                launchSound
                  ? "border-[color:var(--accent-soft)]/60 bg-[color:var(--accent-soft)]/25"
                  : "border-[color:var(--border-gold)] bg-white/[0.04]"
              }`}
            >
              <span
                className={`absolute top-1/2 grid h-4 w-4 -translate-y-1/2 place-items-center rounded-full ${
                  launchSound
                    ? "left-8 bg-[color:var(--accent-soft)] text-deep"
                    : "left-1.5 bg-white/50 text-deep"
                }`}
              >
                {launchSound ? <Volume2 size={10} /> : <VolumeX size={10} />}
              </span>
            </button>
          </div>
        </GlassCard>
      </HudFrame>

      <HudFrame label="backup // archive" className="mt-5">
        <GlassCard>
          <div className="flex items-start gap-4">
            <Archive size={22} strokeWidth={1.3} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
            <div className="flex-1">
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                Library backup
              </p>
              <p className="mt-1 text-xs leading-relaxed text-hud-muted">
                Export your games, playtime, collections and artwork into one JSON file. Restoring
                merges the backup into the current library without deleting anything.
              </p>
              <div className="mt-4 flex flex-wrap items-center gap-3">
                <GlowButton
                  size="sm"
                  disabled={backupBusy !== null}
                  icon={<Download size={14} />}
                  onClick={() => void exportBackup()}
                >
                  {backupBusy === "export" ? "Exporting..." : "Export backup"}
                </GlowButton>
                <GlowButton
                  size="sm"
                  variant="ghost"
                  disabled={backupBusy !== null}
                  icon={<Upload size={14} />}
                  onClick={() => void restoreBackup()}
                >
                  {backupBusy === "restore" ? "Restoring..." : "Restore backup"}
                </GlowButton>
              </div>
              {backupStatus && (
                <p className="mt-3 break-words font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                  {backupStatus}
                </p>
              )}
            </div>
          </div>
        </GlassCard>
      </HudFrame>

      <HudFrame label="updates // channel" className="mt-5">
        <GlassCard>
          <div className="flex items-start gap-4">
            <RefreshCw size={22} strokeWidth={1.3} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
            <div className="flex-1">
              <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
                Launcher updates
              </p>
              <p className="mt-1 text-xs leading-relaxed text-hud-muted">
                SMOZ Launcher checks GitHub releases automatically when it starts. You can also
                check manually here.
              </p>
              <div className="mt-4 flex flex-wrap items-center gap-3">
                <GlowButton size="sm" icon={<RefreshCw size={14} />} disabled={updateBusy} onClick={() => void checkUpdates()}>
                  {updateBusy && !availableUpdate ? "Checking..." : "Check for updates"}
                </GlowButton>
                {availableUpdate && (
                  <GlowButton size="sm" variant="violet" icon={<Download size={14} />} disabled={updateBusy} onClick={() => void installUpdate()}>
                    {updateBusy ? "Installing..." : `Install v${availableUpdate.version}`}
                  </GlowButton>
                )}
              </div>
              {updateStatus && (
                <p className="mt-3 break-words font-hud text-[12px] uppercase tracking-[0.14em] text-hud-muted">
                  {updateStatus}
                </p>
              )}
            </div>
          </div>
        </GlassCard>
      </HudFrame>

      <HudFrame label="storage // local" className="mt-5">
        <GlassCard className="flex items-start gap-4">
          <HardDrive size={22} strokeWidth={1.3} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
          <div>
            <p className="font-hud text-[12px] uppercase tracking-[0.22em] text-[color:var(--accent-soft)]">
              Your data stays local
            </p>
            <p className="mt-1 text-xs leading-relaxed text-hud-muted">
              The game library, sessions and downloaded artwork live in the app data folder. Nothing
              is uploaded. Playtime is saved periodically, so a crash or forced close won't lose an
              active session.
            </p>
            <p className="mt-3 font-mono text-[12px] text-hud-muted/70">SMOZ Launcher v0.1.6</p>
          </div>
        </GlassCard>
      </HudFrame>
    </section>
  );
}
