import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AlertTriangle, Archive, Download, Eye, EyeOff, Gamepad2, HardDrive, KeyRound, Monitor, RefreshCw, Upload, Volume2, VolumeX, Zap } from "lucide-react";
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
import { db, type UpdateInfo } from "../lib/db";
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

const OVERLAY_ANCHORS: Array<{ value: OverlayAnchor; label: string; position: string }> = [
  { value: "top_left", label: "Top left", position: "items-start justify-start" },
  { value: "top_center", label: "Top center", position: "items-start justify-center" },
  { value: "top_right", label: "Top right", position: "items-start justify-end" },
  { value: "center_left", label: "Center left", position: "items-center justify-start" },
  { value: "center", label: "Center", position: "items-center justify-center" },
  { value: "center_right", label: "Center right", position: "items-center justify-end" },
  { value: "bottom_left", label: "Bottom left", position: "items-end justify-start" },
  { value: "bottom_center", label: "Bottom center", position: "items-end justify-center" },
  { value: "bottom_right", label: "Bottom right", position: "items-end justify-end" },
];

function OffsetInput({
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
  const [text, setText] = useState(String(value));
  useEffect(() => {
    setText(String(value));
  }, [value]);
  return (
    <label className="block">
      <span className="mb-1 block font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
        {label}
      </span>
      <TextInput
        type="number"
        step={1}
        min={-4000}
        max={4000}
        value={text}
        disabled={disabled}
        onChange={(event) => {
          const raw = event.target.value;
          setText(raw);
          if (raw.trim() === "" || raw === "-") return;
          const parsed = Number(raw);
          if (Number.isFinite(parsed)) onChange(Math.max(-4000, Math.min(4000, Math.trunc(parsed))));
        }}
        onBlur={() => setText(String(value))}
        className="font-mono text-[13px]"
      />
    </label>
  );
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

  const exportBackup = async () => {
    setBackupBusy("export");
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
                    <div className="grid grid-cols-2 gap-3">
                      <OffsetInput
                        label="Offset X"
                        value={overlayForm.offsetX}
                        onChange={(offsetX) => changeOverlay({ offsetX })}
                        disabled={overlayBusy}
                      />
                      <OffsetInput
                        label="Offset Y"
                        value={overlayForm.offsetY}
                        onChange={(offsetY) => changeOverlay({ offsetY })}
                        disabled={overlayBusy}
                      />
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

      <HudFrame label="startup // effects" className="mt-5">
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
            <p className="mt-3 font-mono text-[12px] text-hud-muted/70">SMOZ Launcher v0.1.1</p>
          </div>
        </GlassCard>
      </HudFrame>
    </section>
  );
}
