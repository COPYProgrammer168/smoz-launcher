import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { X } from "lucide-react";
import Button from "../../components/ui/Button";
import RangeSlider from "../../components/ui/RangeSlider";
import SectionHeader from "../../components/ui/SectionHeader";
import Select from "../../components/ui/Select";
import Toggle from "../../components/ui/Toggle";
import type { ClipBufferStatus, ClipSettings, RecordingStatus } from "../../lib/db";
import type { OverlaySettings, OverlayStatus, ThunderStyle } from "../../lib/overlay";
import PanelBorderFx from "./PanelBorderFx";
import { usePanelWindow } from "./usePanelWindow";

const PANEL_LABEL = "overlay-settings";

const FRAME_EFFECTS: { value: ThunderStyle; label: string }[] = [
  { value: "thunder_loop", label: "Thunder" },
  { value: "neon_pulse", label: "Neon pulse" },
  { value: "gradient_flow", label: "Gradient flow" },
  { value: "off", label: "Off" },
];

const CLIP_LENGTHS = [
  { value: "1", label: "1 minute" },
  { value: "2", label: "2 minutes" },
  { value: "3", label: "3 minutes" },
  { value: "5", label: "5 minutes" },
];

function signedPx(value: number): string {
  return `${value > 0 ? "+" : ""}${value} px`;
}

export default function QuickSettingsPanel() {
  const headerRef = useRef<HTMLElement>(null);
  usePanelWindow(PANEL_LABEL, headerRef);

  const [overlaySettings, setOverlaySettings] = useState<OverlaySettings | null>(null);
  const [clipSettings, setClipSettings] = useState<ClipSettings | null>(null);
  const [recording, setRecording] = useState<RecordingStatus | null>(null);
  const [activeGameIds, setActiveGameIds] = useState<string[]>([]);
  const [message, setMessage] = useState("");
  const [isError, setIsError] = useState(false);
  const [busy, setBusy] = useState(false);

  const showMessage = useCallback((text: string, error = false) => {
    setMessage(text);
    setIsError(error);
  }, []);

  const applyOverlaySettings = useCallback((settings: OverlaySettings) => {
    setOverlaySettings(settings);
  }, []);

  const applyRecordingStatus = useCallback((status: RecordingStatus) => {
    setRecording(status);
  }, []);

  useEffect(() => {
    let disposed = false;

    void listen<boolean>("overlay-settings-panel", (event) => {
      if (!event.payload) {
        setMessage("");
      }
    }).then((unlisten) => {
      if (disposed) unlisten();
    });
    void listen<OverlaySettings>("overlay-settings", (event) => {
      if (!disposed) applyOverlaySettings(event.payload);
    }).then((unlisten) => {
      if (disposed) unlisten();
    });
    void listen<RecordingStatus>("recording-started", (event) => {
      if (!disposed) applyRecordingStatus(event.payload);
    }).then((unlisten) => {
      if (disposed) unlisten();
    });
    void listen<RecordingStatus>("recording-stopped", (event) => {
      if (!disposed) applyRecordingStatus(event.payload);
    }).then((unlisten) => {
      if (disposed) unlisten();
    });
    void listen<RecordingStatus>("recording-error", (event) => {
      if (disposed) return;
      applyRecordingStatus(event.payload);
      showMessage(event.payload.error ?? "Recording failed.", true);
    }).then((unlisten) => {
      if (disposed) unlisten();
    });
    void listen<string>("clip-error", (event) => {
      if (!disposed) showMessage(event.payload, true);
    }).then((unlisten) => {
      if (disposed) unlisten();
    });
    void listen("clip-saving", () => {
      if (!disposed) showMessage("Saving replay...");
    }).then((unlisten) => {
      if (disposed) unlisten();
    });
    void listen("clip-saved-ui", () => {
      if (!disposed) showMessage("Replay saved.");
    }).then((unlisten) => {
      if (disposed) unlisten();
    });

    void (async () => {
      try {
        const [overlay, clips, currentRecording, gameIds] = await Promise.all([
          invoke<OverlayStatus>("get_overlay_status"),
          invoke<ClipSettings>("get_clip_settings"),
          invoke<RecordingStatus>("get_recording_status"),
          invoke<string[]>("active_sessions"),
        ]);
        if (disposed) return;
        applyOverlaySettings(overlay.settings);
        setClipSettings(clips);
        applyRecordingStatus(currentRecording);
        setActiveGameIds(gameIds);
      } catch (error) {
        if (!disposed) showMessage(`Could not load settings: ${String(error)}`, true);
      }
    })();

    return () => {
      disposed = true;
    };
  }, [applyOverlaySettings, applyRecordingStatus, showMessage]);

  const saveOverlaySettings = useCallback(
    async (changes: Partial<OverlaySettings>) => {
      try {
        const current =
          overlaySettings ?? (await invoke<OverlayStatus>("get_overlay_status")).settings;
        const updated = await invoke<OverlayStatus>("set_overlay_settings", {
          settings: { ...current, ...changes },
        });
        applyOverlaySettings(updated.settings);
        showMessage("HUD settings saved.");
      } catch (error) {
        showMessage(`Could not save HUD settings: ${String(error)}`, true);
      }
    },
    [applyOverlaySettings, overlaySettings, showMessage],
  );

  /**
   * Slider persistence: keep the local preview in sync while dragging, and
   * only round-trip to Rust when the pointer/key is released. This avoids a
   * save on every pixel and keeps dragging from shifting layout.
   */
  const previewOverlay = useCallback((changes: Partial<OverlaySettings>) => {
    setOverlaySettings((current) => (current ? { ...current, ...changes } : current));
  }, []);

  const saveClipSettings = useCallback(
    async (changes: Partial<ClipSettings>) => {
      if (!clipSettings) return;
      const updatedSettings = { ...clipSettings, ...changes };
      try {
        const status = await invoke<ClipBufferStatus>("set_clip_settings", {
          settings: updatedSettings,
        });
        setClipSettings(updatedSettings);
        showMessage(
          status.running ? "Replay buffer is running." : "Replay settings saved; buffer is idle.",
        );
      } catch (error) {
        showMessage(`Could not save replay settings: ${String(error)}`, true);
      }
    },
    [clipSettings, showMessage],
  );

  const saveReplay = useCallback(async () => {
    if (busy) return;
    setBusy(true);
    try {
      await invoke("clip_save", {});
      showMessage("Replay saved.");
    } catch (error) {
      showMessage(`Could not save replay: ${String(error)}`, true);
    } finally {
      setBusy(false);
    }
  }, [busy, showMessage]);

  const toggleRecording = useCallback(async () => {
    if (busy) return;
    setBusy(true);
    try {
      let status = recording ?? (await invoke<RecordingStatus>("get_recording_status"));
      if (status.active) {
        status = await invoke<RecordingStatus>("stop_recording");
      } else {
        let gameIds = activeGameIds;
        if (gameIds.length === 0) {
          gameIds = await invoke<string[]>("active_sessions");
          setActiveGameIds(gameIds);
        }
        const gameId = gameIds[0];
        if (!gameId) {
          throw new Error("Launch a game through SMOZ before starting a game recording.");
        }
        status = await invoke<RecordingStatus>("start_recording", {
          input: { mode: "game", gameId, auto: false, includeAudio: true },
        });
      }
      applyRecordingStatus(status);
      showMessage(status.active ? "Recording started." : "Recording stopped.");
    } catch (error) {
      showMessage(`Recording action failed: ${String(error)}`, true);
    } finally {
      setBusy(false);
    }
  }, [activeGameIds, applyRecordingStatus, busy, recording, showMessage]);

  const close = useCallback(async () => {
    try {
      await invoke("set_overlay_settings_panel_open", { open: false });
    } catch (error) {
      showMessage(`Could not close settings: ${String(error)}`, true);
    }
  }, [showMessage]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        void close();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [close]);

  const hudScale = overlaySettings?.scale ?? 100;
  const offsetX = overlaySettings?.offsetX ?? 0;
  const offsetY = overlaySettings?.offsetY ?? 0;

  const recordingActive = recording?.active ?? false;

  const recordStatusText = useMemo(
    () => (recordingActive ? "Recording in progress" : "Not recording"),
    [recordingActive],
  );

  return (
    <div className="overlay-panel-shell">
      <PanelBorderFx />
      <main
        className="overlay-panel"
        aria-label="SMOZ quick settings"
        role="dialog"
        aria-modal="false"
      >
        <header className="overlay-panel__header" ref={headerRef}>
          <div>
            <span className="overlay-panel__kicker">SMOZ // OVERLAY</span>
            <h1 className="overlay-panel__title">Quick settings</h1>
          </div>
          <button
            type="button"
            className="ui-icon-button"
            aria-label="Close settings"
            title="Close (Esc)"
            onClick={() => void close()}
          >
            <X size={16} />
          </button>
        </header>

        <div className="overlay-panel__body">
          <p
            className={`overlay-panel__message${isError ? " is-error" : ""}`}
            role="status"
            aria-live="polite"
          >
            {message}
          </p>

          <SectionHeader>HUD</SectionHeader>
          <Toggle
            label="HUD overlay"
            checked={overlaySettings?.enabled ?? false}
            onChange={(checked) => void saveOverlaySettings({ enabled: checked })}
          />
          <div className="overlay-panel__row">
            <span className="overlay-panel__row-label">Frame effect</span>
            <Select
              label="Frame effect"
              value={overlaySettings?.thunderStyle ?? "thunder_loop"}
              options={FRAME_EFFECTS}
              onChange={(value) =>
                void saveOverlaySettings({ thunderStyle: value as ThunderStyle })
              }
            />
          </div>
          <RangeSlider
            label="HUD size"
            value={hudScale}
            min={50}
            max={250}
            step={5}
            defaultValue={100}
            formatValue={(value) => `${value}%`}
            onChange={(value) => previewOverlay({ scale: value })}
            onCommit={(value) => void saveOverlaySettings({ scale: value })}
          />
          <RangeSlider
            label="Position X"
            value={offsetX}
            min={-4000}
            max={4000}
            allowReset={false}
            formatValue={signedPx}
            onChange={(value) => previewOverlay({ offsetX: value })}
            onCommit={(value) => void saveOverlaySettings({ offsetX: value })}
          />
          <RangeSlider
            label="Position Y"
            value={offsetY}
            min={-4000}
            max={4000}
            allowReset={false}
            formatValue={signedPx}
            onChange={(value) => previewOverlay({ offsetY: value })}
            onCommit={(value) => void saveOverlaySettings({ offsetY: value })}
          />
          <Toggle
            label="Low-impact mode"
            checked={overlaySettings?.lowImpact ?? false}
            onChange={(checked) => void saveOverlaySettings({ lowImpact: checked })}
          />
          <Toggle
            label="Hide launcher while playing"
            checked={overlaySettings?.hideLauncherOnGame ?? true}
            onChange={(checked) => void saveOverlaySettings({ hideLauncherOnGame: checked })}
          />

          <SectionHeader>Instant replay</SectionHeader>
          <Toggle
            label="Replay buffer"
            checked={clipSettings?.enabled ?? false}
            onChange={(checked) => void saveClipSettings({ enabled: checked })}
          />
          <Toggle
            label="Include overlay in clips"
            checked={clipSettings?.includeOverlay ?? false}
            onChange={(checked) => void saveClipSettings({ includeOverlay: checked })}
          />
          <div className="overlay-panel__row">
            <span className="overlay-panel__row-label">Save length</span>
            <Select
              label="Save length"
              value={String(clipSettings?.saveLengthMinutes ?? 1)}
              options={CLIP_LENGTHS}
              onChange={(value) =>
                void saveClipSettings({ saveLengthMinutes: Number(value) })
              }
            />
          </div>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void saveReplay()}
            disabled={busy}
          >
            Save replay
          </Button>

          <SectionHeader>Recording</SectionHeader>
          <div className="overlay-panel__row">
            <span className="overlay-panel__hint">{recordStatusText}</span>
            <Button
              variant={recordingActive ? "danger" : "secondary"}
              size="sm"
              onClick={() => void toggleRecording()}
              disabled={busy}
            >
              {recordingActive ? "Stop recording" : "Start recording"}
            </Button>
          </div>
        </div>

        <footer className="overlay-panel__footer">
          <div className="overlay-panel__keys">
            <span>ALT + Z</span>
            <span>OPEN / CLOSE</span>
          </div>
          <span className="overlay-panel__keys">ESC CLOSE</span>
        </footer>
      </main>
    </div>
  );
}
