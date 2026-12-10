import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "@fontsource/rajdhani/latin-500.css";
import "@fontsource/rajdhani/latin-600.css";
import "@fontsource/orbitron/latin-600.css";
import "./overlay.css";

type Metrics = {
  fpsStatus?: string;
  fpsCurrent?: number | null;
  cpuTotalPercent?: number | null;
  gpuUtilPercent?: number | null;
  gpuGameUtilPercent?: number | null;
  sessionElapsedSeconds?: number;
};

const root = document.getElementById("overlay-root");
const fpsValue = document.getElementById("fps");
const cpuValue = document.getElementById("cpu");
const gpuValue = document.getElementById("gpu");
const modeValue = document.getElementById("mode");
const toast = document.getElementById("toast");

let toastTimer: number | undefined;
let lastWidth = 0;
let lastHeight = 0;

function setMetric(element: HTMLElement | null, value: number | null | undefined, unit: string) {
  if (!element) return;
  element.textContent =
    typeof value === "number" && Number.isFinite(value) ? `${Math.round(value)}${unit}` : "--";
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
  root.classList.remove("is-idle");
  if (modeValue) modeValue.textContent = "LIVE";
  setMetric(fpsValue, metrics.fpsCurrent, "");
  setMetric(cpuValue, metrics.cpuTotalPercent, "%");
  setMetric(gpuValue, metrics.gpuUtilPercent ?? metrics.gpuGameUtilPercent, "%");
  if (fpsValue) {
    fpsValue.title =
      metrics.fpsStatus === "ok"
        ? "Frames per second"
        : "FPS capture needs a one-time Windows setup";
  }
}

function showToast(message: string) {
  if (!toast) return;
  toast.textContent = message;
  toast.classList.add("is-visible");
  if (toastTimer !== undefined) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    toast.classList.remove("is-visible");
    toastTimer = undefined;
  }, 1000);
}

function reportSize() {
  if (!root) return;
  const rect = root.getBoundingClientRect();
  const width = Math.ceil(rect.width);
  const height = Math.ceil(rect.height);
  if (width <= 0 || height <= 0) return;
  if (width === lastWidth && height === lastHeight) return;
  lastWidth = width;
  lastHeight = height;
  void invoke("overlay_set_content_size", { width, height }).catch(() => {});
}

async function start() {
  render(null);
  const observer = new ResizeObserver(reportSize);
  if (root) observer.observe(root);
  reportSize();
  try {
    await listen<Metrics>("performance-metrics", (event) => render(event.payload));
    await listen<{ message: string }>("overlay-toast", (event) => {
      if (event.payload?.message) showToast(event.payload.message);
    });
  } catch {
    return;
  }
  try {
    const latest = await invoke<Metrics | null>("get_latest_metrics");
    render(latest);
  } catch {
    render(null);
  }
}

void start();
