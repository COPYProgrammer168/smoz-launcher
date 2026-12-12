import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "@fontsource/rajdhani/latin-500.css";
import "@fontsource/rajdhani/latin-600.css";
import "@fontsource/orbitron/latin-600.css";
import "./overlay.css";

type Metrics = {
  fpsStatus?: string;
  fpsStatusMessage?: string | null;
  fpsCurrent?: number | null;
  cpuTotalPercent?: number | null;
  gpuUtilPercent?: number | null;
  gpuGameUtilPercent?: number | null;
  sessionElapsedSeconds?: number;
};

type ThunderStyle = "thunder_loop" | "neon_pulse" | "gradient_flow" | "off";
type ThunderSpeed = "slow" | "normal" | "fast";

type OverlayVisualSettings = {
  thunderStyle?: ThunderStyle;
  thunderSpeed?: ThunderSpeed;
  backgroundOpacity?: number;
  alwaysAnimate?: boolean;
  lowImpact?: boolean;
  scale?: number;
  scaleBox?: boolean;
};

type OverlayStatus = {
  settings?: OverlayVisualSettings;
  visible: boolean;
  gameRunning: boolean;
};

const FX_MARGIN = 36;
const CORNER_RADIUS = 12;
const FRAME_MS = 50; // 20 fps
const FADE_STEP = 0.16;

const stage = document.getElementById("overlay-stage");
const canvas = document.getElementById("fx-canvas") as HTMLCanvasElement | null;
const flash = document.getElementById("border-flash");
const root = document.getElementById("overlay-root");
const fpsValue = document.getElementById("fps");
const cpuValue = document.getElementById("cpu");
const gpuValue = document.getElementById("gpu");
const modeValue = document.getElementById("mode");
const toast = document.getElementById("toast");
const recBadge = document.getElementById("rec-badge");
const recTime = document.getElementById("rec-time");
const clipBadge = document.getElementById("clip-badge");

const ctx = canvas?.getContext("2d") ?? null;
const reducedMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");

let toastTimer: number | undefined;
let lastWidth = 0;
let lastHeight = 0;

let visual: Required<OverlayVisualSettings> = {
  thunderStyle: "thunder_loop",
  thunderSpeed: "normal",
  backgroundOpacity: 82,
  alwaysAnimate: false,
  lowImpact: false,
  scale: 100,
  scaleBox: true,
};

let overlayVisible = false;
let gameRunning = false;
let lastMetricsAt = 0;
let reducedMotion = reducedMotionQuery.matches;
let frameTime = 0;

let recordingStartedAt: number | null = null;
let recTimer: number | undefined;

function updateRecTime() {
  if (!recTime || recordingStartedAt === null) return;
  const seconds = Math.max(0, Math.floor((Date.now() - recordingStartedAt) / 1000));
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const rest = seconds % 60;
  recTime.textContent =
    hours > 0
      ? `${hours}:${String(minutes).padStart(2, "0")}:${String(rest).padStart(2, "0")}`
      : `${String(minutes).padStart(2, "0")}:${String(rest).padStart(2, "0")}`;
}

function setRecording(active: boolean, startedAt?: string | null) {
  if (!recBadge) return;
  if (active) {
    const parsed = startedAt ? new Date(startedAt).getTime() : NaN;
    recordingStartedAt = Number.isNaN(parsed) ? Date.now() : parsed;
    recBadge.hidden = false;
    updateRecTime();
    if (recTimer === undefined) {
      recTimer = window.setInterval(updateRecTime, 1000);
    }
  } else {
    recBadge.hidden = true;
    recordingStartedAt = null;
    if (recTimer !== undefined) {
      window.clearInterval(recTimer);
      recTimer = undefined;
    }
  }
}

type RecordingStatusPayload = {
  active: boolean;
  startedAt: string | null;
};

type Point = { x: number; y: number };
type Bolt = {
  points: Point[];
  branches: Point[][];
  fade: number;
  skip: number;
};

let bolts: Bolt[] = [];
let nextSpawnAt = 0;
let loopTimer: number | undefined;

function setMetric(
  element: HTMLElement | null,
  value: number | null | undefined,
  unit: string,
  reason?: string | null,
) {
  if (!element) return;
  if (typeof value === "number" && Number.isFinite(value)) {
    element.textContent = `${Math.round(value)}${unit}`;
    element.title = reason ?? "";
    return;
  }
  element.textContent = "N/A";
  element.title = reason ?? "Metric unavailable";
}

function render(metrics: Metrics | null) {
  if (!root) return;
  if (!metrics) {
    root.classList.add("is-idle");
    if (modeValue) modeValue.textContent = "STANDBY";
    setMetric(fpsValue, null, "");
    setMetric(cpuValue, null, "");
    setMetric(gpuValue, null, "");
    return;
  }
  lastMetricsAt = Date.now();
  root.classList.remove("is-idle");
  if (modeValue) modeValue.textContent = "LIVE";
  const fpsReason =
    metrics.fpsStatusMessage ??
    (metrics.fpsStatus === "ok" ? "Frames per second" : "FPS capture unavailable");
  setMetric(fpsValue, metrics.fpsCurrent, "", fpsReason);
  setMetric(
    cpuValue,
    metrics.cpuTotalPercent,
    "%",
    metrics.cpuTotalPercent === null || metrics.cpuTotalPercent === undefined
      ? "CPU total needs two samples"
      : "Total system CPU usage",
  );
  setMetric(
    gpuValue,
    metrics.gpuUtilPercent ?? metrics.gpuGameUtilPercent,
    "%",
    (metrics.gpuUtilPercent == null && metrics.gpuGameUtilPercent == null)
      ? "GPU counters unavailable"
      : "GPU utilization",
  );
}

function showToast(message: string, variant: "info" | "saving" | "saved" | "error" = "info", durationMs = 1000) {
  if (!toast) return;
  toast.textContent = message;
  toast.classList.remove("toast-saving", "toast-saved", "toast-error");
  if (variant === "saving") toast.classList.add("toast-saving");
  if (variant === "saved") toast.classList.add("toast-saved");
  if (variant === "error") toast.classList.add("toast-error");
  toast.classList.add("is-visible");
  if (toastTimer !== undefined) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    toast.classList.remove("is-visible");
    toastTimer = undefined;
  }, durationMs);
}

/** Quick gold flash around the HUD frame when a clip is saved. */
function flashClipFrame() {
  if (!flash) return;
  flash.classList.remove("is-clip-flash");
  // Force a reflow so the animation restarts on rapid saves.
  void flash.offsetWidth;
  flash.classList.add("is-clip-flash");
  window.setTimeout(() => flash.classList.remove("is-clip-flash"), 750);
}

function setClipBuffer(active: boolean) {
  if (!clipBadge) return;
  clipBadge.hidden = !active;
}

/**
 * Short synthesized chime for clip saves. Created on demand so the overlay
 * stays silent (and allocates nothing) unless the setting is enabled.
 */
let audioContext: AudioContext | null = null;
function playClipSound() {
  try {
    audioContext ??= new AudioContext();
    const now = audioContext.currentTime;
    const notes = [880, 1320];
    notes.forEach((frequency, index) => {
      const oscillator = audioContext!.createOscillator();
      const gain = audioContext!.createGain();
      oscillator.type = "sine";
      oscillator.frequency.value = frequency;
      const start = now + index * 0.07;
      gain.gain.setValueAtTime(0.0001, start);
      gain.gain.exponentialRampToValueAtTime(0.12, start + 0.01);
      gain.gain.exponentialRampToValueAtTime(0.0001, start + 0.16);
      oscillator.connect(gain).connect(audioContext!.destination);
      oscillator.start(start);
      oscillator.stop(start + 0.18);
    });
  } catch {
    // Audio is a nicety; never let it break the HUD.
  }
}

function reportSize() {
  if (!stage) return;
  const rect = stage.getBoundingClientRect();
  const width = Math.ceil(rect.width);
  const height = Math.ceil(rect.height);
  if (width <= 0 || height <= 0) return;
  if (width === lastWidth && height === lastHeight) return;
  lastWidth = width;
  lastHeight = height;
  void invoke("overlay_set_content_size", { width, height }).catch(() => {});
}

// ---------------------------------------------------------------------------
// Settings & animation gating
// ---------------------------------------------------------------------------

function applyVisual(next: OverlayVisualSettings | undefined) {
  if (!next) return;
  const scaleChanged =
    (next.scale !== undefined && next.scale !== visual.scale) ||
    (next.scaleBox !== undefined && next.scaleBox !== visual.scaleBox);
  const styleChanged =
    next.thunderStyle !== undefined && next.thunderStyle !== visual.thunderStyle;
  const speedChanged =
    next.thunderSpeed !== undefined && next.thunderSpeed !== visual.thunderSpeed;
  if (next.thunderStyle !== undefined) visual.thunderStyle = next.thunderStyle;
  if (next.thunderSpeed !== undefined) visual.thunderSpeed = next.thunderSpeed;
  if (next.alwaysAnimate !== undefined) visual.alwaysAnimate = next.alwaysAnimate;
  if (next.lowImpact !== undefined) visual.lowImpact = next.lowImpact;
  if (next.backgroundOpacity !== undefined) {
    visual.backgroundOpacity = Math.max(0, Math.min(100, next.backgroundOpacity));
  }
  if (next.scale !== undefined) {
    visual.scale = Math.max(50, Math.min(250, next.scale));
  }
  if (next.scaleBox !== undefined) visual.scaleBox = next.scaleBox;

  if (root) {
    // Background alpha only; text, numbers and the frame stay fully opaque.
    root.style.setProperty(
      "--overlay-bg-alpha",
      String(visual.backgroundOpacity / 100),
    );
    root.classList.toggle("is-transparent", visual.backgroundOpacity <= 0);
    // Box scale drives --s for the WHOLE HUD (frame, padding, gaps, dividers,
    // borders, radius, FX margin). Text-only mode keeps --s at 1 for the box
    // and the HUD auto-fits the (larger) text.
    const boxScale = visual.scaleBox ? visual.scale / 100 : 1;
    const fontScale = visual.scale / 100;
    root.style.setProperty("--s", String(boxScale));
    root.style.setProperty("--font-s", String(fontScale));
  }
  if (styleChanged || speedChanged) {
    bolts = [];
    nextSpawnAt = 0;
  }
  if (scaleChanged) {
    const rect = stage?.getBoundingClientRect() ?? { width: 0, height: 0 };
    console.log(`[overlay] scale applied: ${visual.scale}%, window resized ${Math.ceil(rect.width)}x${Math.ceil(rect.height)}`);
    // Re-measure and resize the window for the new scale.
    resizeCanvas();
    reportSize();
  }
  updateAnimationState();
}

function metricsFresh() {
  return lastMetricsAt > 0 && Date.now() - lastMetricsAt < 3000;
}

function shouldAnimate() {
  return (
    overlayVisible &&
    (gameRunning || metricsFresh()) &&
    !visual.lowImpact &&
    document.visibilityState === "visible" &&
    visual.thunderStyle !== "off" &&
    (!reducedMotion || visual.alwaysAnimate)
  );
}

function shouldShowStaticGlow() {
  return (
    overlayVisible &&
    (gameRunning || metricsFresh()) &&
    !visual.lowImpact &&
    document.visibilityState === "visible" &&
    visual.thunderStyle !== "off" &&
    reducedMotion &&
    !visual.alwaysAnimate
  );
}

function updateAnimationState() {
  if (shouldAnimate()) {
    startLoop();
    return;
  }
  stopLoop();
  if (shouldShowStaticGlow()) {
    drawStaticGlow();
  } else {
    clearCanvas();
  }
}

function startLoop() {
  if (loopTimer !== undefined) return;
  nextSpawnAt = performance.now() + spawnInterval();
  loopTimer = window.setInterval(tick, FRAME_MS);
  tick();
}

function stopLoop() {
  if (loopTimer !== undefined) {
    window.clearInterval(loopTimer);
    loopTimer = undefined;
  }
  bolts = [];
  frameTime = 0;
}

function clearCanvas() {
  if (!ctx || !canvas) return;
  // Clear in device pixels without losing the DPR transform used for drawing.
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  ctx.restore();
}

// ---------------------------------------------------------------------------
// Canvas setup & clipping
// ---------------------------------------------------------------------------

function cssSize() {
  if (!stage) return { width: 0, height: 0 };
  return {
    width: stage.clientWidth,
    height: stage.clientHeight,
  };
}

function resizeCanvas() {
  if (!canvas || !ctx) return;
  const { width, height } = cssSize();
  if (width <= 0 || height <= 0) return;
  // Cap DPR at 1.5 to keep the sampling cost low.
  const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
  const pixelWidth = Math.round(width * dpr);
  const pixelHeight = Math.round(height * dpr);
  if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
    canvas.width = pixelWidth;
    canvas.height = pixelHeight;
  }
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
}

type Rect = { x: number; y: number; w: number; h: number };

function overlayRect(): Rect {
  const { width, height } = cssSize();
  return {
    x: FX_MARGIN,
    y: FX_MARGIN,
    w: Math.max(0, width - FX_MARGIN * 2),
    h: Math.max(0, height - FX_MARGIN * 2),
  };
}

function roundedRectPath(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
) {
  const r = Math.max(0, Math.min(radius, w / 2, h / 2));
  context.moveTo(x + r, y);
  context.lineTo(x + w - r, y);
  context.arcTo(x + w, y, x + w, y + r, r);
  context.lineTo(x + w, y + h - r);
  context.arcTo(x + w, y + h, x + w - r, y + h, r);
  context.lineTo(x + r, y + h);
  context.arcTo(x, y + h, x, y + h - r, r);
  context.lineTo(x, y + r);
  context.arcTo(x, y, x + r, y, r);
  context.closePath();
}

/**
 * Clip to the full canvas MINUS the overlay's rounded rectangle (even-odd),
 * so no effect can ever be drawn over the numbers or labels.
 */
function clipOutsideOverlay(rect: Rect) {
  if (!ctx) return;
  const { width, height } = cssSize();
  ctx.beginPath();
  ctx.rect(0, 0, width, height);
  roundedRectPath(ctx, rect.x, rect.y, rect.w, rect.h, CORNER_RADIUS);
  ctx.clip("evenodd");
}

// ---------------------------------------------------------------------------
// Thunder bolts
// ---------------------------------------------------------------------------

function spawnInterval() {
  const seconds =
    visual.thunderSpeed === "slow" ? 5 : visual.thunderSpeed === "fast" ? 1.5 : 3;
  return seconds * 70 + Math.random() * seconds * 90;
}

/** Midpoint-displacement jagged line between two points. */
function jaggedLine(a: Point, b: Point, amplitude: number, depth: number): Point[] {
  let points: Point[] = [a, b];
  let amp = amplitude;
  for (let d = 0; d < depth; d += 1) {
    const next: Point[] = [points[0]];
    for (let i = 0; i < points.length - 1; i += 1) {
      const p = points[i];
      const q = points[i + 1];
      const dx = q.x - p.x;
      const dy = q.y - p.y;
      const len = Math.hypot(dx, dy) || 1;
      const nx = -dy / len;
      const ny = dx / len;
      const offset = (Math.random() * 2 - 1) * amp;
      next.push({ x: (p.x + q.x) / 2 + nx * offset, y: (p.y + q.y) / 2 + ny * offset });
      next.push(q);
    }
    points = next;
    amp *= 0.5;
  }
  return points;
}

function spawnBolt() {
  const rect = overlayRect();
  if (rect.w <= 0 || rect.h <= 0) return;

  const edge = Math.floor(Math.random() * 4); // 0 top, 1 right, 2 bottom, 3 left
  const fraction = 0.35 + Math.random() * 0.4; // 35..75% of the edge
  const start = Math.random() * (1 - fraction);
  const end = start + fraction;

  let a: Point;
  let b: Point;
  let normal: Point;
  if (edge === 0) {
    const y = rect.y - 3;
    a = { x: rect.x + rect.w * start, y };
    b = { x: rect.x + rect.w * end, y };
    normal = { x: 0, y: -1 };
  } else if (edge === 1) {
    const x = rect.x + rect.w + 3;
    a = { x, y: rect.y + rect.h * start };
    b = { x, y: rect.y + rect.h * end };
    normal = { x: 1, y: 0 };
  } else if (edge === 2) {
    const y = rect.y + rect.h + 3;
    a = { x: rect.x + rect.w * start, y };
    b = { x: rect.x + rect.w * end, y };
    normal = { x: 0, y: 1 };
  } else {
    const x = rect.x - 3;
    a = { x, y: rect.y + rect.h * start };
    b = { x, y: rect.y + rect.h * end };
    normal = { x: -1, y: 0 };
  }

  const points = jaggedLine(a, b, 15, 5);
  const branches: Point[][] = [];
  const branchCount = Math.random() < 0.5 ? 1 : 2;
  for (let i = 0; i < branchCount; i += 1) {
    const anchor = points[2 + Math.floor(Math.random() * Math.max(1, points.length - 4))];
    const distance = 16 + Math.random() * 28; // 16..44px outward
    const jitter = (Math.random() * 2 - 1) * 10;
    const parallel = { x: -normal.y, y: normal.x };
    const tip: Point = {
      x: anchor.x + normal.x * distance + parallel.x * jitter,
      y: anchor.y + normal.y * distance + parallel.y * jitter,
    };
    branches.push(jaggedLine(anchor, tip, 6, 3));
  }

  // Random skipped frame at the start for flicker.
  bolts.push({ points, branches, fade: 1, skip: Math.random() < 0.5 ? 1 : 0 });
}

function strokePolyline(points: Point[]) {
  if (!ctx || points.length < 2) return;
  ctx.beginPath();
  ctx.moveTo(points[0].x, points[0].y);
  for (let i = 1; i < points.length; i += 1) {
    ctx.lineTo(points[i].x, points[i].y);
  }
  ctx.stroke();
}

function drawBolts() {
  if (!ctx) return;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  // Three strokes per bolt, no shadowBlur: wide amber halo, gold body, white core.
  const strokes: Array<[number, string]> = [
    [12, "rgba(255,170,40,0.2)"],
    [5, "rgba(255,212,121,0.55)"],
    [2, "rgba(255,255,255,1)"],
  ];
  for (const bolt of bolts) {
    if (bolt.skip > 0 || bolt.fade <= 0) continue;
    ctx.globalAlpha = Math.max(0, Math.min(1, bolt.fade));
    for (const [width, color] of strokes) {
      ctx.lineWidth = width;
      ctx.strokeStyle = color;
      strokePolyline(bolt.points);
      for (const branch of bolt.branches) {
        strokePolyline(branch);
      }
    }
  }
  ctx.globalAlpha = 1;
}

// ---------------------------------------------------------------------------
// Alternative frame styles
// ---------------------------------------------------------------------------

function strokeFrameRect(rect: Rect, inflate: number, width: number, color: string) {
  if (!ctx) return;
  ctx.beginPath();
  roundedRectPath(
    ctx,
    rect.x - inflate,
    rect.y - inflate,
    rect.w + inflate * 2,
    rect.h + inflate * 2,
    CORNER_RADIUS + inflate,
  );
  ctx.lineWidth = width;
  ctx.strokeStyle = color;
  ctx.stroke();
}

function drawNeonPulse() {
  const rect = overlayRect();
  if (!ctx || rect.w <= 0 || rect.h <= 0) return;
  const pulse = 0.45 + 0.35 * Math.sin(frameTime / 420);
  ctx.lineJoin = "round";
  strokeFrameRect(rect, 6, 10, `rgba(255,170,40,${0.12 * pulse})`);
  strokeFrameRect(rect, 3, 4, `rgba(255,212,121,${0.5 * pulse})`);
  strokeFrameRect(rect, 1.5, 1.5, `rgba(255,255,255,${0.85 * pulse})`);
}

function drawGradientFlow() {
  const rect = overlayRect();
  if (!ctx || rect.w <= 0 || rect.h <= 0) return;
  const angle = frameTime / 1100;
  const cx = rect.x + rect.w / 2;
  const cy = rect.y + rect.h / 2;
  const radius = Math.max(rect.w, rect.h) / 2;
  const gradient = ctx.createLinearGradient(
    cx - Math.cos(angle) * radius,
    cy - Math.sin(angle) * radius,
    cx + Math.cos(angle) * radius,
    cy + Math.sin(angle) * radius,
  );
  gradient.addColorStop(0, "rgba(255,212,121,0)");
  gradient.addColorStop(0.25, "rgba(255,212,121,0.9)");
  gradient.addColorStop(0.55, "rgba(186,130,255,0.7)");
  gradient.addColorStop(0.8, "rgba(255,212,121,0.75)");
  gradient.addColorStop(1, "rgba(255,212,121,0)");
  ctx.lineJoin = "round";
  ctx.beginPath();
  roundedRectPath(
    ctx,
    rect.x - 5,
    rect.y - 5,
    rect.w + 10,
    rect.h + 10,
    CORNER_RADIUS + 5,
  );
  ctx.lineWidth = 11;
  ctx.globalAlpha = 0.35;
  ctx.strokeStyle = gradient;
  ctx.stroke();
  ctx.lineWidth = 3;
  ctx.globalAlpha = 0.95;
  ctx.stroke();
  ctx.globalAlpha = 1;
}

function drawStaticGlow() {
  if (!ctx) return;
  resizeCanvas();
  const rect = overlayRect();
  if (rect.w <= 0 || rect.h <= 0) return;
  clearCanvas();
  ctx.save();
  clipOutsideOverlay(rect);
  ctx.lineJoin = "round";
  strokeFrameRect(rect, 6, 10, "rgba(255,170,40,0.1)");
  strokeFrameRect(rect, 3, 4, "rgba(255,212,121,0.32)");
  strokeFrameRect(rect, 1.5, 1.5, "rgba(255,255,255,0.5)");
  ctx.restore();
}

// ---------------------------------------------------------------------------
// Frame loop
// ---------------------------------------------------------------------------

function triggerBorderFlash() {
  if (!flash) return;
  // Animate ONLY the flash layer's opacity; the HUD text is untouched.
  flash.animate([{ opacity: 0.9 }, { opacity: 0 }], {
    duration: 90,
    easing: "ease-out",
  });
}

function drawFrame() {
  if (!ctx) return;
  clearCanvas();
  const rect = overlayRect();
  if (rect.w <= 0 || rect.h <= 0) return;
  ctx.save();
  clipOutsideOverlay(rect);
  if (visual.thunderStyle === "thunder_loop") {
    drawBolts();
  } else if (visual.thunderStyle === "neon_pulse") {
    drawNeonPulse();
  } else if (visual.thunderStyle === "gradient_flow") {
    drawGradientFlow();
  }
  ctx.restore();
}

function tick() {
  const now = performance.now();

  if (visual.thunderStyle === "thunder_loop") {
    let guard = 0;
    while (now >= nextSpawnAt && guard < 8) {
      const count = Math.random() < 0.5 ? 2 : 1;
      for (let i = 0; i < count; i += 1) spawnBolt();
      triggerBorderFlash();
      nextSpawnAt += spawnInterval();
      guard += 1;
    }
    if (nextSpawnAt < now) nextSpawnAt = now + spawnInterval();

    for (const bolt of bolts) {
      if (bolt.skip > 0) {
        bolt.skip -= 1;
        continue;
      }
      bolt.fade -= FADE_STEP;
    }
    bolts = bolts.filter((bolt) => bolt.fade > 0);
  }

  frameTime += FRAME_MS;
  drawFrame();
}

// ---------------------------------------------------------------------------
// Wiring
// ---------------------------------------------------------------------------

function refreshLayout() {
  resizeCanvas();
  reportSize();
  updateAnimationState();
}

async function start() {
  render(null);
  if (stage) {
    const observer = new ResizeObserver(refreshLayout);
    observer.observe(stage);
  }
  resizeCanvas();
  reportSize();

  // Load current settings and state so the overlay is correct before events.
  try {
    const status = await invoke<OverlayStatus>("get_overlay_status");
    overlayVisible = status.visible;
    gameRunning = status.gameRunning;
    applyVisual(status.settings);
  } catch {
    applyVisual(undefined);
  }

  try {
    const recording = await invoke<RecordingStatusPayload>("get_recording_status");
    setRecording(recording.active, recording.startedAt);
  } catch {
    setRecording(false);
  }

  try {
    await listen<Metrics>("performance-metrics", (event) => {
      render(event.payload);
      updateAnimationState();
    });
    await listen<{ message: string }>("overlay-toast", (event) => {
      if (event.payload?.message) showToast(event.payload.message);
    });
    await listen<OverlayVisualSettings>("overlay-settings", (event) => {
      applyVisual(event.payload);
    });
    await listen<OverlayStatus>("overlay-status", (event) => {
      overlayVisible = event.payload.visible;
      gameRunning = event.payload.gameRunning;
      applyVisual(event.payload.settings);
    });
    await listen<RecordingStatusPayload>("recording-started", (event) => {
      setRecording(true, event.payload?.startedAt ?? null);
    });
    await listen("recording-stopped", () => {
      setRecording(false);
    });
    await listen("recording-error", () => {
      setRecording(false);
      showToast("Recording stopped");
    });

    // --- Instant replay ---------------------------------------------------
    await listen("clip-saving", () => {
      showToast("Saving...", "saving", 2500);
    });
    await listen("clip-bookmarked", () => {
      showToast("⚑ BOOKMARK", "saved", 1400);
    });
    await listen<{ durationS?: number }>("clip-saved-ui", (event) => {
      const seconds = Math.round(event.payload?.durationS ?? 0);
      showToast(seconds > 0 ? `CLIP SAVED - ${seconds}s` : "CLIP SAVED", "saved", 2200);
      flashClipFrame();
    });
    await listen<string>("clip-error", (event) => {
      showToast(event.payload || "Clip could not be saved", "error", 2600);
    });
    await listen("clip-save-sound", () => {
      playClipSound();
    });
    await listen("clip-buffer-stopped", () => {
      setClipBuffer(false);
    });
    await listen<{ running?: boolean }>("clip-buffer-started", (event) => {
      setClipBuffer(Boolean(event.payload?.running ?? true));
    });

    // The HUD is the only clip surface, so poll the buffer state. This is
    // cheap (a lock + folder scan) and keeps the dot correct after restarts.
    const pollClipBuffer = async () => {
      try {
        const status = await invoke<{ running: boolean }>("clip_buffer_status");
        setClipBuffer(status.running);
      } catch {
        setClipBuffer(false);
      }
    };
    void pollClipBuffer();
    window.setInterval(() => void pollClipBuffer(), 3000);
  } catch {
    return;
  }

  try {
    const latest = await invoke<Metrics | null>("get_latest_metrics");
    render(latest);
  } catch {
    render(null);
  }
  updateAnimationState();

  reducedMotionQuery.addEventListener("change", (event) => {
    reducedMotion = event.matches;
    updateAnimationState();
  });
  document.addEventListener("visibilitychange", updateAnimationState);

  // Watchdog: stops/restarts the loop when metrics or visibility change
  // without an event (e.g. a session ends, or the window is hidden).
  window.setInterval(() => {
    if (loopTimer === undefined) updateAnimationState();
  }, 1000);
}

void start();
