import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ClipBufferStatus, ClipSettings, RecordingStatus } from "../lib/db";
import type { OverlaySettings, OverlayStatus } from "../lib/overlay";
import {
  clipOutsideFrame,
  createThunderBolt,
  drawThunderBolts,
  thunderSpawnInterval,
  type ThunderBolt,
} from "./thunder";
import "./settings.css";

const message = document.getElementById("panel-message");
const closeButton = document.getElementById("panel-close");
const settingsPanel = document.getElementById("settings-panel");
const settingsFxCanvas = document.getElementById("settings-fx-canvas") as HTMLCanvasElement | null;
const settingsBorderFlash = document.getElementById("settings-border-flash");
const hudEnabled = document.getElementById("hud-enabled") as HTMLInputElement | null;
const hudStyle = document.getElementById("hud-style") as HTMLSelectElement | null;
const hudScale = document.getElementById("hud-scale") as HTMLInputElement | null;
const hudScaleValue = document.getElementById("hud-scale-value");
const hudOffsetX = document.getElementById("hud-offset-x") as HTMLInputElement | null;
const hudOffsetXValue = document.getElementById("hud-offset-x-value");
const hudOffsetY = document.getElementById("hud-offset-y") as HTMLInputElement | null;
const hudOffsetYValue = document.getElementById("hud-offset-y-value");
const hudLowImpact = document.getElementById("hud-low-impact") as HTMLInputElement | null;
const clipEnabled = document.getElementById("clip-enabled") as HTMLInputElement | null;
const clipLength = document.getElementById("clip-length") as HTMLSelectElement | null;
const saveClipButton = document.getElementById("save-clip") as HTMLButtonElement | null;
const recordStatus = document.getElementById("record-status");
const recordToggle = document.getElementById("record-toggle") as HTMLButtonElement | null;
const settingsFxContext = settingsFxCanvas?.getContext("2d") ?? null;
const reducedMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");

const PANEL_CORNER_RADIUS = 12;
const FRAME_MS = 50;
const FADE_STEP = 0.16;

let overlaySettings: OverlaySettings | null = null;
let clipSettings: ClipSettings | null = null;
let recording: RecordingStatus | null = null;
let activeGameIds: string[] = [];
let actionBusy = false;
let panelBolts: ThunderBolt[] = [];
let panelNextSpawnAt = 0;
let panelFxTimer: number | undefined;

function resizeSettingsFxCanvas() {
  if (!settingsFxCanvas || !settingsFxContext) return;
  const width = settingsFxCanvas.clientWidth;
  const height = settingsFxCanvas.clientHeight;
  if (width <= 0 || height <= 0) return;
  const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
  const pixelWidth = Math.round(width * dpr);
  const pixelHeight = Math.round(height * dpr);
  if (settingsFxCanvas.width !== pixelWidth || settingsFxCanvas.height !== pixelHeight) {
    settingsFxCanvas.width = pixelWidth;
    settingsFxCanvas.height = pixelHeight;
  }
  settingsFxContext.setTransform(dpr, 0, 0, dpr, 0, 0);
}

function clearSettingsFxCanvas() {
  if (!settingsFxCanvas || !settingsFxContext) return;
  settingsFxContext.save();
  settingsFxContext.setTransform(1, 0, 0, 1, 0, 0);
  settingsFxContext.clearRect(0, 0, settingsFxCanvas.width, settingsFxCanvas.height);
  settingsFxContext.restore();
}

function getSettingsPanelRect() {
  if (!settingsPanel || !settingsFxCanvas) return null;
  const panelRect = settingsPanel.getBoundingClientRect();
  const canvasRect = settingsFxCanvas.getBoundingClientRect();
  return {
    x: panelRect.left - canvasRect.left,
    y: panelRect.top - canvasRect.top,
    w: panelRect.width,
    h: panelRect.height,
  };
}

function flashSettingsPanelBorder() {
  settingsBorderFlash?.animate([{ opacity: 0.9 }, { opacity: 0 }], {
    duration: 90,
    easing: "ease-out",
  });
}

function tickSettingsPanelThunder() {
  if (!settingsFxCanvas || !settingsFxContext) return;
  resizeSettingsFxCanvas();
  const rect = getSettingsPanelRect();
  if (!rect || rect.w <= 0 || rect.h <= 0) return;

  const now = performance.now();
  if (now >= panelNextSpawnAt) {
    const count = Math.random() < 0.5 ? 2 : 1;
    for (let i = 0; i < count; i += 1) {
      const bolt = createThunderBolt(rect);
      if (bolt) panelBolts.push(bolt);
    }
    flashSettingsPanelBorder();
    panelNextSpawnAt = now + thunderSpawnInterval("normal");
  }

  for (const bolt of panelBolts) {
    if (bolt.skip > 0) {
      bolt.skip -= 1;
      continue;
    }
    bolt.fade -= FADE_STEP;
  }
  panelBolts = panelBolts.filter((bolt) => bolt.fade > 0);

  clearSettingsFxCanvas();
  settingsFxContext.save();
  clipOutsideFrame(
    settingsFxContext,
    rect,
    settingsFxCanvas.clientWidth,
    settingsFxCanvas.clientHeight,
    PANEL_CORNER_RADIUS,
  );
  drawThunderBolts(settingsFxContext, panelBolts);
  settingsFxContext.restore();
}

function startSettingsPanelThunder() {
  if (
    panelFxTimer !== undefined ||
    !settingsPanelAnimationEnabled()
  ) {
    return;
  }
  resizeSettingsFxCanvas();
  panelNextSpawnAt = performance.now() + thunderSpawnInterval("normal");
  panelFxTimer = window.setInterval(tickSettingsPanelThunder, FRAME_MS);
  tickSettingsPanelThunder();
}

function stopSettingsPanelThunder() {
  if (panelFxTimer !== undefined) {
    window.clearInterval(panelFxTimer);
    panelFxTimer = undefined;
  }
  panelBolts = [];
  clearSettingsFxCanvas();
}

function settingsPanelAnimationEnabled() {
  return (
    !overlaySettings?.lowImpact &&
    (!reducedMotionQuery.matches || overlaySettings?.alwaysAnimate === true)
  );
}

function updateSettingsPanelThunder() {
  if (!document.body.classList.contains("is-open")) return;
  if (settingsPanelAnimationEnabled()) {
    startSettingsPanelThunder();
  } else {
    stopSettingsPanelThunder();
  }
}

function showMessage(text: string, isError = false) {
  if (!message) return;
  message.textContent = text;
  message.classList.toggle("is-error", isError);
}

function setPanelOpen(open: boolean) {
  document.body.classList.toggle("is-open", open);
  if (open) {
    updateSettingsPanelThunder();
  } else {
    stopSettingsPanelThunder();
  }
}

function applyOverlaySettings(settings: OverlaySettings) {
  overlaySettings = settings;
  if (hudEnabled) hudEnabled.checked = settings.enabled;
  if (hudStyle) hudStyle.value = settings.thunderStyle;
  if (hudScale) hudScale.value = String(settings.scale);
  if (hudScaleValue) hudScaleValue.textContent = `${settings.scale}%`;
  if (hudOffsetX) hudOffsetX.value = String(settings.offsetX);
  if (hudOffsetXValue) {
    hudOffsetXValue.textContent = `${settings.offsetX > 0 ? "+" : ""}${settings.offsetX} px`;
  }
  if (hudOffsetY) hudOffsetY.value = String(settings.offsetY);
  if (hudOffsetYValue) {
    hudOffsetYValue.textContent = `${settings.offsetY > 0 ? "+" : ""}${settings.offsetY} px`;
  }
  if (hudLowImpact) hudLowImpact.checked = settings.lowImpact;
  updateSettingsPanelThunder();
}

function applyRecordingStatus(status: RecordingStatus) {
  recording = status;
  if (recordStatus) {
    recordStatus.textContent = status.active ? "Recording in progress" : "Not recording";
  }
  if (recordToggle) recordToggle.textContent = status.active ? "Stop recording" : "Start recording";
}

async function loadPanelState() {
  try {
    const [overlay, clips, currentRecording, gameIds] = await Promise.all([
      invoke<OverlayStatus>("get_overlay_status"),
      invoke<ClipSettings>("get_clip_settings"),
      invoke<RecordingStatus>("get_recording_status"),
      invoke<string[]>("active_sessions"),
    ]);
    applyOverlaySettings(overlay.settings);
    clipSettings = clips;
    if (clipEnabled) clipEnabled.checked = clips.enabled;
    if (clipLength) clipLength.value = String(clips.saveLengthMinutes);
    applyRecordingStatus(currentRecording);
    activeGameIds = gameIds;
    setPanelOpen(overlay.settingsPanelOpen);
    showMessage("");
  } catch (error) {
    console.error("[overlay-settings] failed to load settings", error);
    showMessage(`Could not load settings: ${String(error)}`, true);
  }
}

async function saveOverlaySettings(changes: Partial<OverlaySettings>) {
  try {
    const current =
      overlaySettings ?? (await invoke<OverlayStatus>("get_overlay_status")).settings;
    const updated = await invoke<OverlayStatus>("set_overlay_settings", {
      settings: { ...current, ...changes },
    });
    applyOverlaySettings(updated.settings);
    showMessage("HUD settings saved.");
  } catch (error) {
    console.error("[overlay-settings] failed to save HUD settings", error);
    if (overlaySettings) applyOverlaySettings(overlaySettings);
    showMessage(`Could not save HUD settings: ${String(error)}`, true);
  }
}

async function saveClipSettings(changes: Partial<ClipSettings>) {
  if (!clipSettings) {
    await loadPanelState();
    if (!clipSettings) return;
  }
  try {
    const updatedSettings = { ...clipSettings, ...changes };
    const status = await invoke<ClipBufferStatus>("set_clip_settings", {
      settings: updatedSettings,
    });
    clipSettings = updatedSettings;
    if (clipEnabled) clipEnabled.checked = updatedSettings.enabled;
    if (clipLength) clipLength.value = String(updatedSettings.saveLengthMinutes);
    showMessage(
      status.running ? "Replay buffer is running." : "Replay settings saved; buffer is idle.",
    );
  } catch (error) {
    console.error("[overlay-settings] failed to save replay settings", error);
    if (clipSettings) {
      if (clipEnabled) clipEnabled.checked = clipSettings.enabled;
      if (clipLength) clipLength.value = String(clipSettings.saveLengthMinutes);
    }
    showMessage(`Could not save replay settings: ${String(error)}`, true);
  }
}

async function saveReplay() {
  if (actionBusy || !saveClipButton) return;
  actionBusy = true;
  saveClipButton.disabled = true;
  try {
    await invoke("clip_save", {});
    showMessage("Replay saved.");
  } catch (error) {
    console.error("[overlay-settings] failed to save replay", error);
    showMessage(`Could not save replay: ${String(error)}`, true);
  } finally {
    actionBusy = false;
    saveClipButton.disabled = false;
  }
}

async function toggleRecording() {
  if (actionBusy || !recordToggle) return;
  actionBusy = true;
  recordToggle.disabled = true;
  try {
    let status = recording ?? (await invoke<RecordingStatus>("get_recording_status"));
    if (status.active) {
      status = await invoke<RecordingStatus>("stop_recording");
    } else {
      if (activeGameIds.length === 0) {
        activeGameIds = await invoke<string[]>("active_sessions");
      }
      const gameId = activeGameIds[0];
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
    console.error("[overlay-settings] failed to toggle recording", error);
    showMessage(`Recording action failed: ${String(error)}`, true);
  } finally {
    actionBusy = false;
    recordToggle.disabled = false;
  }
}

async function closePanel() {
  setPanelOpen(false);
  await new Promise((resolve) => window.setTimeout(resolve, 220));
  try {
    await invoke("set_overlay_settings_panel_open", { open: false });
  } catch (error) {
    console.error("[overlay-settings] failed to close panel", error);
    showMessage(`Could not close settings: ${String(error)}`, true);
  }
}

closeButton?.addEventListener("click", () => {
  void closePanel();
});
hudEnabled?.addEventListener("change", () => {
  void saveOverlaySettings({ enabled: hudEnabled.checked });
});
hudStyle?.addEventListener("change", () => {
  void saveOverlaySettings({
    thunderStyle: hudStyle.value as OverlaySettings["thunderStyle"],
  });
});
hudScale?.addEventListener("input", () => {
  if (hudScaleValue) hudScaleValue.textContent = `${hudScale.value}%`;
});
hudScale?.addEventListener("change", () => {
  void saveOverlaySettings({ scale: Number(hudScale.value) });
});
hudOffsetX?.addEventListener("input", () => {
  if (hudOffsetXValue) {
    const value = Number(hudOffsetX.value);
    hudOffsetXValue.textContent = `${value > 0 ? "+" : ""}${value} px`;
  }
});
hudOffsetX?.addEventListener("change", () => {
  void saveOverlaySettings({ offsetX: Number(hudOffsetX.value) });
});
hudOffsetY?.addEventListener("input", () => {
  if (hudOffsetYValue) {
    const value = Number(hudOffsetY.value);
    hudOffsetYValue.textContent = `${value > 0 ? "+" : ""}${value} px`;
  }
});
hudOffsetY?.addEventListener("change", () => {
  void saveOverlaySettings({ offsetY: Number(hudOffsetY.value) });
});
hudLowImpact?.addEventListener("change", () => {
  void saveOverlaySettings({ lowImpact: hudLowImpact.checked });
});
clipEnabled?.addEventListener("change", () => {
  void saveClipSettings({ enabled: clipEnabled.checked });
});
clipLength?.addEventListener("change", () => {
  void saveClipSettings({ saveLengthMinutes: Number(clipLength.value) });
});
saveClipButton?.addEventListener("click", () => void saveReplay());
recordToggle?.addEventListener("click", () => void toggleRecording());
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    void closePanel();
  }
});
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible" && document.body.classList.contains("is-open")) {
    startSettingsPanelThunder();
  } else {
    stopSettingsPanelThunder();
  }
});
reducedMotionQuery.addEventListener("change", updateSettingsPanelThunder);

if (settingsPanel) {
  new ResizeObserver(resizeSettingsFxCanvas).observe(settingsPanel);
}

async function initializePanel() {
  await listen<boolean>("overlay-settings-panel", (event) => {
    setPanelOpen(event.payload);
  });
  await listen<OverlaySettings>("overlay-settings", (event) => {
    applyOverlaySettings(event.payload);
  });
  await listen<RecordingStatus>("recording-started", (event) => {
    applyRecordingStatus(event.payload);
  });
  await listen<RecordingStatus>("recording-stopped", (event) => {
    applyRecordingStatus(event.payload);
  });
  await listen<RecordingStatus>("recording-error", (event) => {
    applyRecordingStatus(event.payload);
    showMessage(event.payload.error ?? "Recording failed.", true);
  });
  await listen<string>("clip-error", (event) => {
    showMessage(event.payload, true);
  });
  await listen("clip-saving", () => showMessage("Saving replay..."));
  await listen("clip-saved-ui", () => showMessage("Replay saved."));
  await loadPanelState();
}

void initializePanel().catch((error: unknown) => {
  console.error("[overlay-settings] failed to initialize panel listeners", error);
  showMessage(`Could not initialize settings: ${String(error)}`, true);
});
